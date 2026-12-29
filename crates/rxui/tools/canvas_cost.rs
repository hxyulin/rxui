//! Measures frames that change a canvas, on each backend and without a window.
//!
//! ```sh
//! cargo run --release -p rxui --example canvas_cost
//! ```
//!
//! Pass `CAD` to measure a synthetic drawing of 200 parts at two levels of detail.
//! Each frame moves a crosshair, pans the retained drawing, or rebuilds the outlines.
//!
//! The numbers are thousands of instructions per frame, as in `whole_frame`. Each frame waits for
//! the GPU. Times are in microseconds. The last three columns give the median and p95 frame times
//! and the mean GPU time on Metal. An argument selects matching lines. `RXUI_FRAMES` sets the number of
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
    use rxui::{Canvas, Color, Entity, Stroke, Transform, Ui, Value, View, embed::Window};

    struct Cad {
        parts: Vec<Vec<[f32; 2]>>,
        pan: Value<[f32; 2]>,
        angle: Value<f32>,
        cursor: Value<f32>,
    }

    impl Cad {
        fn new(edges: usize) -> Self {
            let parts = (0..200)
                .map(|i| {
                    let x = 27. + (i % 20) as f32 * 54.;
                    let y = 26. + (i / 20) as f32 * 52.;
                    (0..edges)
                        .map(|j| {
                            let t = std::f32::consts::TAU * j as f32 / edges as f32;
                            let r = 20. + 3. * (10. * t).cos();
                            [x + r * t.cos(), y + r * t.sin()]
                        })
                        .collect()
                })
                .collect();
            Self {
                parts,
                pan: Value::default(),
                angle: Value::default(),
                cursor: Value::default(),
            }
        }
        fn outlines(&self, c: &mut Canvas) {
            let stroke = Stroke::new(1.25, Color::hex(0x78cade));
            c.transformed(Transform::rotation(self.angle.get()), |c| {
                for part in &self.parts {
                    c.polygon(part, stroke);
                }
            });
        }
    }

    impl canvas::Shown for Cad {}
    impl View for Cad {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.canvas_layers()
                .fill()
                .translate(&self.pan)
                .layer(Self::outlines)
                .layer(|s, c| {
                    let x = s.cursor.get();
                    let stroke = Stroke::new(1., Color::hex(0xffab32));
                    c.line([x - 9., 260.], [x + 9., 260.], stroke);
                    c.line([x, 251.], [x, 269.], stroke);
                });
        }
    }

    const WARM: usize = 40;
    const SAMPLES: usize = 2000;

    fn measure<V: View + canvas::Shown>(
        name: &str,
        backend: &str,
        scale: f32,
        view: V,
        mut change: impl FnMut(&V, usize),
    ) {
        let frames =
            std::env::var("RXUI_FRAMES").map_or(200, |n| n.parse::<usize>().unwrap().max(1));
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
            "{name:26} {scale} {backend:6} {core:8.1} {all:9.1} {:7.0} {:7.0} {time:7.0}   {counts:?}",
            times[times.len() / 2],
            times[(times.len() * 95).div_ceil(100) - 1]
        );
    }

    usage::start();
    println!(
        "{:26} scale and backend, core and whole frame, µs median, p95 and GPU mean",
        ""
    );
    for backend in gpu::Gpu::names() {
        for scale in [1., 2.] {
            for edges in [50, 500] {
                for action in ["cursor", "pan", "rebuild"] {
                    let name = format!("CAD {}k {action}", edges / 5);
                    if std::env::args()
                        .nth(1)
                        .is_some_and(|part| !name.contains(&part))
                    {
                        continue;
                    }
                    measure(
                        &name,
                        backend,
                        scale,
                        Cad::new(edges),
                        |v, t| match action {
                            "cursor" => v.cursor.set(100. + (t % 900) as f32),
                            "pan" => v.pan.set([(t % 16) as f32, 0.]),
                            _ => v.angle.set((t % 20) as f32 * 0.0005),
                        },
                    );
                }
            }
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
