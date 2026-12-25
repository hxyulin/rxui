//! Measures whole frames without a window, from a changed value to the end of the GPU, on macOS.
//!
//! ```sh
//! cargo run --release -p rxui-slice --example whole_frame
//! ```
//!
//! Each line comes from a process of its own. All instructions of the process count, on every
//! thread and in the kernel. As in the measurements of 0.2, each frame waits for the GPU before
//! the next one starts. The targets are those of `docs/design-0.3.md`.

#[cfg(all(target_os = "macos", feature = "wgpu"))]
#[path = "shared/gpu.rs"]
mod gpu;

#[cfg(all(target_os = "macos", feature = "wgpu"))]
fn main() {
    measure::main();
}
#[cfg(not(all(target_os = "macos", feature = "wgpu")))]
fn main() {
    println!("this example needs macOS and the feature `wgpu`");
}

#[cfg(all(target_os = "macos", feature = "wgpu"))]
mod measure {
    use super::gpu::{Gpu, usage};
    use rxui_slice::{
        Entity, FrameCounts, Ui, Value, View, Window,
        engine::Engine,
        scene::{Draw, Frame, Nv12, Paint, VideoId},
    };
    use std::time::Instant;

    const WARM: usize = 60;

    /// Rows of 20 labels, as in the test of 0.2.
    struct Grid {
        cells: Vec<Value<String>>,
        resize: bool,
    }
    impl View for Grid {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let many = self.cells.len() > 400;
            let height = match many {
                true => 520. / (self.cells.len() as f32 / 20.),
                false => 20.,
            };
            ui.column()
                .padding(10.)
                .gap(if many { 0.2 } else { 5. })
                .show(|ui| {
                    for row in self.cells.chunks(20) {
                        ui.row().gap(2.).show(|ui| {
                            for cell in row {
                                let label = ui.label(cell);
                                if !self.resize {
                                    label.width(52.).height(height);
                                }
                            }
                        });
                    }
                });
        }
    }
    /// A text that differs in each frame, and in its width if `resize` is set.
    fn text(t: usize, i: usize, resize: bool) -> String {
        let n = (t * 401 + i * 7919) % 100_000;
        let more = if resize { (t + t / 400 + i) % 4 } else { 0 };
        format!("{}.{:02}{}", n / 100, n % 100, &"..."[..more])
    }

    /// Eight panels with a shadow, a bar of 13 cells and six numbers, as in the test of 0.2.
    struct Hud {
        health: Vec<Value<String>>,
    }
    impl View for Hud {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().padding(30.).gap(750.).show(|ui| {
                for panels in self.health.chunks(4) {
                    ui.row().gap(60.).show(|ui| {
                        for health in panels {
                            panel(ui, health);
                        }
                    });
                }
            });
        }
    }
    fn panel(ui: &mut Ui<'_, Hud>, health: &Value<String>) {
        ui.column()
            .width(400.)
            .height(120.)
            .padding(10.)
            .gap(8.)
            .radius(8.)
            .border(0.75)
            .border_color(Paint::rgba(128, 153, 182, 90))
            .background(Paint::rgba(14, 22, 34, 231))
            .shadow(4., Paint::rgba(0, 0, 0, 120))
            .show(|ui| {
                ui.label(health).font_size(22.).weight(600).tabular();
                ui.row().gap(3.).show(|ui| {
                    for i in 0..13 {
                        let alpha = if i < 8 { 255 } else { 60 };
                        ui.block()
                            .width(26.)
                            .height(12.)
                            .radius(1.)
                            .background(Paint::rgba(91, 160, 255, alpha));
                    }
                });
                ui.row().gap(6.).show(|ui| {
                    for i in 0..5 {
                        ui.stack()
                            .width(66.)
                            .height(30.)
                            .radius(4.)
                            .background(Paint::rgba(34, 46, 60, 255))
                            .show(|ui| {
                                ui.label(format!("{}", 400 + i)).font_size(19.);
                            });
                    }
                });
            });
    }

    fn engine() -> Engine {
        let mut engine = Engine::new();
        let font = std::fs::read("/System/Library/Fonts/SFNS.ttf").unwrap();
        engine.load_font(font).unwrap();
        engine.set_family("System Font");
        engine
    }

    /// Medians of one kind of frame.
    #[derive(Default)]
    struct Result {
        core: f64,
        draw: f64,
        wait: f64,
        whole: f64,
        /// Microseconds of the calling thread before it waits.
        time: f64,
        memory: f64,
        counts: FrameCounts,
    }
    fn median(mut all: Vec<f64>) -> f64 {
        all.sort_unstable_by(f64::total_cmp);
        all[all.len() / 2]
    }

    /// Draws frames. `change` runs for each and may change values.
    fn run(
        gpu: &mut Gpu,
        window: &mut Window,
        engine: &mut Engine,
        frames: usize,
        video: Option<(&Nv12<'_>, bool)>,
        mut change: impl FnMut(usize) -> Box<dyn FnOnce()>,
    ) -> Result {
        if let Some((picture, _)) = video {
            gpu.set_video(picture);
        }
        let mut parts: [Vec<f64>; 5] = Default::default();
        let mut counts = FrameCounts::default();
        let mut draws = Vec::new();
        for index in 0..WARM + frames {
            // Making new texts is the work of the application.
            let change = change(index);
            let time = Instant::now();
            let start = usage().0;
            if let Some((picture, true)) = video {
                gpu.set_video(picture);
            }
            let uploaded = usage().0;
            change();
            counts = window.frame(engine);
            let frame = window.scene();
            draws.clear();
            if video.is_some() {
                draws.push(Draw::Video {
                    video: VideoId(1),
                    rect: [0., 0., 1920., 1080.],
                    space: 0,
                });
            }
            draws.extend_from_slice(frame.draws);
            let core = usage().0;
            gpu.set_glyphs(engine);
            gpu.draw(&Frame {
                draws: &draws,
                ..frame
            });
            let drawn = usage().0;
            let time = time.elapsed().as_secs_f64() * 1e6;
            gpu.wait();
            let end = usage().0;
            if index >= WARM {
                let spent = [core - uploaded, drawn - core, end - drawn, end - start];
                for (all, spent) in parts.iter_mut().zip(spent) {
                    all.push(spent as f64 / 1e6);
                }
                parts[4].push(time);
            }
        }
        let [core, draw, wait, whole, time] = parts.map(median);
        Result {
            core,
            draw,
            wait,
            whole,
            time,
            memory: usage().1 as f64 / 1e6,
            counts,
        }
    }

    fn labels(backend: &str, count: usize, changed: usize, resize: bool) -> Result {
        let cells: Vec<_> = (0..count).map(|i| Value::new(text(0, i, resize))).collect();
        let view = Entity::new(Grid {
            cells: cells.clone(),
            resize,
        });
        let mut window = Window::new(&view, [1100., 520.], 1.);
        let frames = if changed > 400 { 60 } else { 400 };
        let mut gpu = Gpu::new(backend, [1100, 520]);
        run(&mut gpu, &mut window, &mut engine(), frames, None, |t| {
            let t = t + 1;
            let new: Vec<_> = (0..changed)
                .map(|i| (i + t * changed) % count)
                .map(|i| (cells[i].clone(), text(t, i, resize)))
                .collect();
            Box::new(move || new.into_iter().for_each(|(cell, text)| cell.set(text)))
        })
    }
    fn hud(backend: &str, upload: bool, changed: bool) -> Result {
        let health: Vec<_> = (0..8).map(|i| Value::new(format!("HP {i}"))).collect();
        let view = Entity::new(Hud {
            health: health.clone(),
        });
        let mut window = Window::new(&view, [1920., 1080.], 1.);
        let (luma, chroma) = (vec![120; 1920 * 1080], vec![128; 1920 * 540]);
        let picture = Nv12 {
            size: [1920, 1080],
            luma: &luma,
            chroma: &chroma,
        };
        let mut gpu = Gpu::new(backend, [1920, 1080]);
        let video = Some((&picture, upload));
        run(&mut gpu, &mut window, &mut engine(), 400, video, |t| {
            let value = health[t % 8].clone();
            Box::new(move || {
                if changed {
                    value.set(format!("HP {}", 100 + t % 300));
                }
            })
        })
    }

    type Case = (&'static str, Option<f64>, fn(&str) -> Result);
    const CASES: [Case; 12] = [
        ("400 labels, none changes", None, |b| {
            labels(b, 400, 0, false)
        }),
        ("400 labels, one changes", Some(0.5), |b| {
            labels(b, 400, 1, false)
        }),
        ("400 labels, all change", Some(3.), |b| {
            labels(b, 400, 400, false)
        }),
        ("400 labels, one other width", Some(0.6), |b| {
            labels(b, 400, 1, true)
        }),
        ("400 labels, all other width", None, |b| {
            labels(b, 400, 400, true)
        }),
        ("25600 labels, none changes", None, |b| {
            labels(b, 25_600, 0, false)
        }),
        ("25600 labels, one changes", Some(0.6), |b| {
            labels(b, 25_600, 1, false)
        }),
        ("25600 labels, all change", None, |b| {
            labels(b, 25_600, 25_600, false)
        }),
        ("25600 labels, one other width", None, |b| {
            labels(b, 25_600, 1, true)
        }),
        ("HUD, new video frame", Some(0.6), |b| hud(b, false, false)),
        ("HUD, and one label changes", None, |b| hud(b, false, true)),
        ("HUD, and the upload", None, |b| hud(b, true, false)),
    ];

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let [index, backend] = &*args {
            let index: usize = index.parse().unwrap();
            let r = CASES[index].2(backend);
            let ok = match CASES[index].1 {
                Some(target) if r.whole <= target => format!("{target:.1} yes"),
                Some(target) => format!("{target:.1} NO"),
                None => "-".to_owned(),
            };
            println!(
                "{:30} {backend:6} {:7.3} {:7.3} {:7.3} {:8.3} {ok:>8} {:6.0} {:7.0}   {:?}",
                CASES[index].0, r.core, r.draw, r.wait, r.whole, r.time, r.memory, r.counts
            );
            return;
        }
        println!(
            "medians per frame: millions of instructions, microseconds before waiting, MB\n\
             {:30} {:6} {:>7} {:>7} {:>7} {:>8} {:>8} {:>6} {:>7}",
            "", "", "core", "draw", "wait", "whole", "target", "time", "memory"
        );
        for (index, (name, ..)) in CASES.iter().enumerate() {
            for backend in ["Metal", "wgpu"] {
                let status = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([&*index.to_string(), backend])
                    .status()
                    .unwrap();
                assert!(status.success(), "{name} failed");
            }
        }
    }
}
