//! Measures frames that change a canvas, on each backend and without a window.
//!
//! ```sh
//! cargo run --release -p rxui --example canvas_cost
//! ```
//!
//! The numbers are thousands of instructions per frame, as in `whole_frame`. Each frame waits for
//! the GPU. Then come the median time of a frame in microseconds and, for Metal, that of the GPU. An
//! argument chooses the lines that contain it, and `RXUI_FRAMES` the number of
//! frames. The chart has four lines of 2,000 samples in a window of 1100 by 520.

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[path = "shared/canvas.rs"]
mod canvas;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[path = "shared/gpu.rs"]
mod gpu;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[path = "shared/usage.rs"]
mod usage;

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn main() {
    println!("this example needs macOS or Linux");
}
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn main() {
    use canvas::{Chart, Charts, Hud};
    use rxui::{Entity, View, embed::Window};

    const WARM: usize = 40;
    const SAMPLES: usize = 2000;

    fn measure<V: View + canvas::Shown>(
        name: &str,
        backend: &str,
        scale: f32,
        view: V,
        mut change: impl FnMut(&V, usize),
    ) {
        let frames = std::env::var("RXUI_FRAMES").map_or(200, |n| n.parse().unwrap());
        if std::env::args()
            .nth(1)
            .is_some_and(|part| !name.contains(&part))
        {
            return;
        }
        let size = view.window();
        let view = Entity::new(view);
        let mut engine = usage::engine();
        let mut window = Window::new(&view, size, scale);
        let mut gpu = gpu::Gpu::new(backend, size.map(|v| (v * scale) as u32));
        let (mut core, mut all) = (0, 0);
        let mut counts = Default::default();
        let mut gpu_before = 0.;
        let mut times = Vec::new();
        for t in 0..WARM + frames {
            if t == WARM {
                gpu_before = gpu.gpu_seconds();
            }
            let clock = std::time::Instant::now();
            let start = usage::instructions();
            view.read(|v| change(v, t));
            counts = window.frame(&mut engine);
            let middle = usage::instructions();
            gpu.set_glyphs(&mut engine);
            gpu.draw(&window.scene());
            gpu.wait();
            if t >= WARM {
                core += middle - start;
                all += usage::instructions() - start;
                times.push(clock.elapsed().as_secs_f64() * 1e6);
            }
        }
        let each = |sum: u64| sum as f64 / frames as f64 / 1000.;
        let (core, all) = (each(core), each(all));
        times.sort_by(f64::total_cmp);
        let time = (gpu.gpu_seconds() - gpu_before) * 1e6 / frames as f64;
        println!(
            "{name:26} {scale} {backend:6} {core:8.1} {all:9.1} {:7.0} {time:7.0}   {counts:?}",
            times[times.len() / 2]
        );
    }

    usage::start();
    println!(
        "{:26} scale and backend, core and whole frame, µs of the frame and the GPU",
        ""
    );
    for backend in gpu::Gpu::names() {
        for scale in [1., 2.] {
            // Half of the samples, so that the line does not scroll.
            measure(
                "chart, nothing",
                backend,
                scale,
                Chart::new(SAMPLES, 1000),
                |_, _| {},
            );
            measure(
                "chart, a sample",
                backend,
                scale,
                Chart::new(SAMPLES, 1000),
                |v, t| {
                    v.lines[0].push(50. + (t % 9) as f32);
                },
            );
            measure(
                "chart, a sample per line",
                backend,
                scale,
                Chart::new(SAMPLES, 1000),
                |v, t| {
                    v.push(1000 + t);
                },
            );
            measure(
                "chart, it scrolls",
                backend,
                scale,
                Chart::new(SAMPLES, SAMPLES),
                |v, t| {
                    v.push(SAMPLES + t);
                },
            );
            let jumping = Chart {
                jump: 100,
                ..Chart::new(SAMPLES, SAMPLES)
            };
            measure(
                "chart, it scrolls by 100",
                backend,
                scale,
                jumping,
                |v, t| {
                    v.push(SAMPLES + t);
                },
            );
            measure(
                "chart, another scale",
                backend,
                scale,
                Chart::new(SAMPLES, SAMPLES),
                |v, t| {
                    v.high.set(100. + (t % 7) as f32);
                },
            );
            measure(
                "four charts, 8 samples",
                backend,
                scale,
                Charts::new(),
                |v, t| {
                    (0..8).for_each(|i| v.push(t * 8 + i));
                },
            );
            measure("hud, one arc", backend, scale, Hud::new(), |v, t| {
                v.heat.set(0.3 + (t % 20) as f32 * 0.02);
            });
            measure("hud, it turns", backend, scale, Hud::new(), |v, t| {
                v.yaw.set(t as f32 * 0.01);
            });
        }
    }
}
