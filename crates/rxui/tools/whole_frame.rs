//! Measures whole frames without a window, from a changed value to the end of the GPU.
//!
//! ```sh
//! cargo run --release -p rxui --example whole_frame
//! ```
//!
//! Each line comes from a process of its own. All instructions of the process count, on every
//! thread, and on macOS also in the kernel. As in the measurements of 0.2, each frame waits for
//! the GPU before the next one starts. The targets are those of `docs/design-0.3.md`, which are
//! for macOS.
//!
//! `RXUI_FRAMES` is the number of frames, for example to get a longer run for a profiler.
//! With the `devtools` feature, `RXUI_INSPECTOR=on-demand` measures a closed inspector.
//! `whole_frame start` measures the time until the first frame has ended. `shared/gpu.rs` and
//! `shared/usage.rs` have variables that choose the GPU, the backends and the font.

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[path = "shared/controls.rs"]
mod controls;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[path = "shared/dashboard.rs"]
mod dashboard;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[path = "shared/gpu.rs"]
mod gpu;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[path = "shared/usage.rs"]
mod usage;

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn main() {
    measure::main();
}
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn main() {
    println!("this example needs macOS or Linux");
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod measure {
    use super::{
        controls::{Filtered, combobox},
        dashboard::{Dashboard, wave},
        gpu::Gpu,
        usage::{self, COUNTED, cpu_time, engine, instructions},
    };
    use rxui::{
        Color, Entity, Key, ListValue, Ui, Value, View,
        embed::{FrameCounts, Window},
        render::{
            engine::Engine,
            scene::{Draw, Frame, Nv12},
        },
        video::VideoId,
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
            .border_color(Color::rgba(128, 153, 182, 90))
            .background(Color::rgba(14, 22, 34, 231))
            .shadow(rxui::Shadow::new(Color::rgba(0, 0, 0, 120)).blur(8.))
            .show(|ui| {
                ui.label(health).font_size(22.).font_weight(600).tabular();
                ui.row().gap(3.).show(|ui| {
                    for i in 0..13 {
                        let alpha = if i < 8 { 255 } else { 60 };
                        ui.block()
                            .width(26.)
                            .height(12.)
                            .radius(1.)
                            .background(Color::rgba(91, 160, 255, alpha));
                    }
                });
                ui.row().gap(6.).show(|ui| {
                    for i in 0..5 {
                        ui.stack()
                            .width(66.)
                            .height(30.)
                            .radius(4.)
                            .background(Color::rgba(34, 46, 60, 255))
                            .show(|ui| {
                                ui.label(format!("{}", 400 + i)).font_size(19.);
                            });
                    }
                });
            });
    }

    /// Medians of one kind of frame, if nothing else is said.
    #[derive(Default)]
    struct Result {
        core: f64,
        draw: f64,
        wait: f64,
        whole: f64,
        /// Microseconds of the calling thread before it waits: the median, and what 95% of the
        /// frames need at most.
        time: [f64; 2],
        /// The same until the frame has ended.
        end: [f64; 2],
        /// Microseconds of CPU time on all threads and in the kernel, for the whole frame.
        cpu: f64,
        /// Main memory, and memory of the GPU if it is apart.
        memory: [f64; 2],
        counts: FrameCounts,
    }
    impl Result {
        /// From millions of instructions of the four parts, and the times.
        fn new(parts: [Vec<f64>; 7], counts: FrameCounts) -> Self {
            let [core, draw, wait, whole, time, end, cpu] = parts.map(|mut all| {
                all.sort_unstable_by(f64::total_cmp);
                [all[all.len() / 2], all[all.len() * 95 / 100]]
            });
            Self {
                core: core[0],
                draw: draw[0],
                wait: wait[0],
                whole: whole[0],
                time,
                end,
                cpu: cpu[0],
                memory: usage::memory().map(|v| v as f64 / 1e6),
                counts,
            }
        }
    }

    /// Changes values, or tells the window about keys.
    type Change = Box<dyn FnOnce(&mut Window)>;
    /// Draws frames. `change` runs for each and may change values.
    fn run(
        gpu: &mut Gpu,
        window: &mut Window,
        engine: &mut Engine,
        frames: usize,
        video: Option<(&Nv12<'_>, bool)>,
        mut change: impl FnMut(usize) -> Change,
    ) -> Result {
        if let Some((picture, _)) = video {
            gpu.set_video(picture);
        }
        let frames = std::env::var("RXUI_FRAMES").map_or(frames, |v| v.parse().unwrap());
        let mut parts: [Vec<f64>; 7] = Default::default();
        let mut counts = FrameCounts::default();
        let mut draws = Vec::new();
        for index in 0..WARM + frames {
            // Making new texts is the work of the application.
            let change = change(index);
            let begin = Instant::now();
            let cpu = cpu_time();
            let start = instructions();
            if let Some((picture, true)) = video {
                gpu.set_video(picture);
            }
            let uploaded = instructions();
            change(window);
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
            let core = instructions();
            gpu.set_glyphs(engine);
            gpu.draw(&Frame {
                draws: &draws,
                ..frame
            });
            let drawn = instructions();
            let time = begin.elapsed().as_secs_f64() * 1e6;
            gpu.wait();
            let end = instructions();
            let whole = begin.elapsed().as_secs_f64() * 1e6;
            let cpu = cpu_time() - cpu;
            if index >= WARM {
                let spent = [core - uploaded, drawn - core, end - drawn, end - start];
                for (all, spent) in parts.iter_mut().zip(spent) {
                    all.push(spent as f64 / 1e6);
                }
                for (all, time) in parts[4..].iter_mut().zip([time, whole, cpu]) {
                    all.push(time);
                }
            }
        }
        Result::new(parts, counts)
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
            Box::new(move |_| new.into_iter().for_each(|(cell, text)| cell.set(text)))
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
            Box::new(move |_| {
                if changed {
                    value.set(format!("HP {}", 100 + t % 300));
                }
            })
        })
    }

    /// An input, and a combobox below it.
    struct Form {
        text: Value<String>,
        items: ListValue<String>,
        chosen: Value<String>,
    }
    impl View for Form {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().padding(20.).gap(10.).show(|ui| {
                ui.text_input(&self.text).width(300.);
                let choose = ui.listener(|this, item: String, _| this.chosen.set(item));
                combobox(ui, "items", &self.items, &self.chosen, choose);
            });
        }
    }
    /// Frames of a form, after `tabs` gave the focus to one of its inputs.
    fn form(backend: &str, tabs: usize, change: impl FnMut(usize) -> Change) -> Result {
        let view = Entity::new(Form {
            text: Value::new("some text".into()),
            items: ListValue::from_iter((0..1000).map(|i| format!("item {i}"))),
            chosen: Value::default(),
        });
        let mut window = Window::new(&view, [600., 500.], 1.);
        let mut gpu = Gpu::new(backend, [600, 500]);
        let mut engine = engine();
        for _ in 0..tabs {
            window.frame(&mut engine);
            gpu.draw(&window.scene());
            window.key_pressed(Key::Tab);
        }
        run(&mut gpu, &mut window, &mut engine, 400, None, change)
    }
    /// Writes a character in one frame, and deletes it in the next.
    fn type_and_delete(t: usize) -> Change {
        Box::new(move |window| {
            let used = match t % 2 {
                0 => window.text_committed("9"),
                _ => window.key_pressed(Key::Backspace),
            };
            assert!(used, "the input has the focus");
        })
    }
    fn blink(_: usize) -> Change {
        Box::new(|window| {
            let next = window.wakes_at().expect("the caret blinks");
            window.set_time(next);
        })
    }
    /// Moves within the visible rows, or down through all rows.
    fn arrow(t: usize, scrolls: bool) -> Change {
        Box::new(move |window| {
            let key = if scrolls || (t / 8).is_multiple_of(2) {
                Key::Down
            } else {
                Key::Up
            };
            assert!(window.key_pressed(key));
        })
    }
    fn filter(backend: &str) -> Result {
        let mut window = Window::new(&Entity::new(Filtered::new(10_000)), [600., 800.], 1.);
        let mut gpu = Gpu::new(backend, [600, 800]);
        let mut engine = engine();
        window.frame(&mut engine);
        gpu.draw(&window.scene());
        window.key_pressed(Key::Tab);
        run(
            &mut gpu,
            &mut window,
            &mut engine,
            100,
            None,
            type_and_delete,
        )
    }
    /// All rows exist, also those outside of the visible area.
    struct Rows(ListValue<String>);
    impl View for Rows {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll().fill().show(|ui| {
                ui.each(&self.0, |ui| {
                    ui.row().fill_width().height(20.).show(|ui| {
                        ui.text(|_, row, out| out.push(row)).width(200.);
                    });
                });
            });
        }
    }
    fn insert(backend: &str) -> Result {
        let rows = ListValue::from_iter((0..10_000).map(|i| format!("row {i}")));
        let mut window = Window::new(&Entity::new(Rows(rows.clone())), [600., 800.], 1.);
        let mut gpu = Gpu::new(backend, [600, 800]);
        run(&mut gpu, &mut window, &mut engine(), 100, None, |t| {
            let rows = rows.clone();
            Box::new(move |_| match t % 2 {
                0 => {
                    rows.insert(5000, "new".into());
                }
                _ => {
                    rows.remove_at(5000);
                }
            })
        })
    }
    const SCREEN: [f32; 2] = [1440., 960.];
    fn dashboard(backend: &str, chart: bool) -> Result {
        let view = Entity::new(Dashboard::new(200));
        let mut window = Window::new(&view, SCREEN, 1.);
        let mut gpu = Gpu::new(backend, SCREEN.map(|v| v as u32));
        let (number, line) = view.read(|v| (v.cards[2].number.clone(), v.line.clone()));
        run(&mut gpu, &mut window, &mut engine(), 400, None, |t| {
            let (number, line) = (number.clone(), line.clone());
            Box::new(move |_| match chart {
                true => line.set(wave(96, t)),
                false => number.set(100. + t as f64 * 1.7),
            })
        })
    }
    /// A new window for the same screen in each frame. The engine has the glyphs already.
    fn create(backend: &str) -> Result {
        let mut gpu = Gpu::new(backend, SCREEN.map(|v| v as u32));
        let mut engine = engine();
        let mut all: [Vec<f64>; 7] = Default::default();
        let mut counts = FrameCounts::default();
        for index in 0..30 {
            let view = Entity::new(Dashboard::new(200));
            let begin = Instant::now();
            let cpu = cpu_time();
            let start = instructions();
            let mut window = Window::new(&view, SCREEN, 1.);
            counts = window.frame(&mut engine);
            let core = instructions();
            gpu.draw(&window.scene());
            let drawn = instructions();
            let time = begin.elapsed().as_secs_f64() * 1e6;
            gpu.wait();
            let end = instructions();
            let whole = begin.elapsed().as_secs_f64() * 1e6;
            let cpu = cpu_time() - cpu;
            let spent = [core - start, drawn - core, end - drawn, end - start];
            if index == 0 {
                println!(
                    "  the first one: {:.3} core, {:.3} whole, {time:.0} us",
                    spent[0] as f64 / 1e6,
                    spent[3] as f64 / 1e6
                );
                continue;
            }
            for (all, spent) in all.iter_mut().zip(spent) {
                all.push(spent as f64 / 1e6);
            }
            for (all, time) in all[4..].iter_mut().zip([time, whole, cpu]) {
                all.push(time);
            }
        }
        Result::new(all, counts)
    }

    /// The dashboard with shadows, in a window that can fade.
    struct Faded {
        content: Entity<Dashboard>,
        opacity: Value<f32>,
    }
    impl View for Faded {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.stack().opacity(&self.opacity).show(|ui| {
                ui.view(&self.content);
            });
        }
    }
    #[derive(Clone, Copy)]
    enum Whole {
        /// The number of a card changes.
        Number,
        /// The background changes, so all pixels are drawn.
        Everything,
        /// The opacity of all elements changes.
        Opacity,
    }
    /// The dashboard with shadows in a window with a size in pixels.
    fn large(backend: &str, size: [u32; 2], scale: f32, change: Whole) -> Result {
        let mut content = Dashboard::new(200);
        content.shadow = 10.;
        let number = content.cards[2].number.clone();
        let opacity = Value::new(1.);
        let view = Entity::new(Faded {
            content: Entity::new(content),
            opacity: opacity.clone(),
        });
        let mut window = Window::new(&view, size.map(|v| v as f32 / scale), scale);
        let mut gpu = Gpu::new(backend, size);
        run(&mut gpu, &mut window, &mut engine(), 120, None, |t| {
            let (number, opacity) = (number.clone(), opacity.clone());
            Box::new(move |window| match change {
                Whole::Number => number.set(100. + t as f64 * 1.7),
                Whole::Everything => {
                    window.set_background(Color::rgb(0, 0, (t % 50) as u8));
                }
                Whole::Opacity => opacity.set(0.3 + (t % 60) as f32 / 100.),
            })
        })
    }
    /// A list of texts that fills a window of 2200x1040 pixels.
    struct Log(ListValue<usize>);
    impl View for Log {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.list(&self.0, 20., |ui| {
                ui.row().gap(20.).show(|ui| {
                    for (width, more) in [(150., 3), (250., 77), (250., 7919), (250., 104_729)] {
                        ui.text(move |_, row, out| {
                            out.push("entry with number ")?;
                            out.number((**row * more) as f64, 0)
                        })
                        .width(width);
                    }
                });
            });
        }
    }
    /// A step of zero draws everything instead.
    fn scroll(backend: &str, step: f32) -> Result {
        let view = Entity::new(Log(ListValue::from_iter(0..10_000)));
        let mut window = Window::new(&view, [1100., 520.], 2.);
        let mut gpu = Gpu::new(backend, [2200, 1040]);
        run(&mut gpu, &mut window, &mut engine(), 400, None, |t| {
            Box::new(move |window| {
                if step == 0. {
                    window.set_background(Color::rgb(0, 0, (t % 50) as u8));
                }
                window.pointer_moved([500., 200.]);
                window.wheel([0., step]);
            })
        })
    }

    type Case = (&'static str, Option<f64>, fn(&str) -> Result);
    const CASES: [Case; 33] = [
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
        ("input, one key", None, |b| form(b, 1, type_and_delete)),
        ("input, the caret blinks", None, |b| form(b, 1, blink)),
        ("combobox, one arrow key", None, |b| {
            form(b, 2, |t| arrow(t, false))
        }),
        ("combobox, and it scrolls", None, |b| {
            form(b, 2, |t| arrow(t, true))
        }),
        ("filter of 10000 rows, one key", None, filter),
        ("10000 rows, insert or remove", None, insert),
        ("dashboard, one number", None, |b| dashboard(b, false)),
        ("dashboard, the line chart", None, |b| dashboard(b, true)),
        ("dashboard, creation", None, create),
        ("list, scrolls by 8 pixels", None, |b| scroll(b, 4.)),
        ("list, scrolls by 15 pixels", None, |b| scroll(b, 7.5)),
        ("list, scrolls by 200 pixels", None, |b| scroll(b, 100.)),
        ("list, full redraw 2200x1040", None, |b| scroll(b, 0.)),
        ("shadows 2880x1920, one number", None, |b| {
            large(b, [2880, 1920], 2., Whole::Number)
        }),
        ("full redraw 1100x520", None, |b| {
            large(b, [1100, 520], 1., Whole::Everything)
        }),
        ("full redraw 1920x1080", None, |b| {
            large(b, [1920, 1080], 1., Whole::Everything)
        }),
        ("full redraw 3024x1964 at 2", None, |b| {
            large(b, [3024, 1964], 2., Whole::Everything)
        }),
        ("full redraw 3840x2160 at 2", None, |b| {
            large(b, [3840, 2160], 2., Whole::Everything)
        }),
        ("opacity 1920x1080", None, |b| {
            large(b, [1920, 1080], 1., Whole::Opacity)
        }),
        ("opacity 3024x1964 at 2", None, |b| {
            large(b, [3024, 1964], 2., Whole::Opacity)
        }),
        ("opacity 3840x2160 at 2", None, |b| {
            large(b, [3840, 2160], 2., Whole::Opacity)
        }),
    ];

    fn run_child(case: &str, backend: &str) {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([case, backend])
            .status()
            .unwrap();
        assert!(status.success(), "case {case} failed");
    }
    /// Milliseconds from the start of `main` to the end of the first frame of the dashboard.
    fn first_frame(backend: &str, begin: Instant) {
        let mut gpu = Gpu::new(backend, SCREEN.map(|v| v as u32));
        let created = begin.elapsed();
        let mut engine = engine();
        let mut window = Window::new(&Entity::new(Dashboard::new(200)), SCREEN, 1.);
        window.frame(&mut engine);
        let core = begin.elapsed();
        gpu.set_glyphs(&mut engine);
        gpu.draw(&window.scene());
        gpu.wait();
        let [created, core, all] = [created, core, begin.elapsed()].map(|t| t.as_secs_f64() * 1e3);
        println!(
            "{backend:6} device and pipelines {created:6.1} ms, core {:5.1} ms, draw and wait \
             {:5.1} ms, {:.0} million instructions",
            core - created,
            all - core,
            instructions() as f64 / 1e6
        );
    }

    pub fn main() {
        let begin = Instant::now();
        usage::start();
        #[cfg(feature = "devtools")]
        if std::env::var_os("RXUI_INSPECTOR").is_some_and(|v| v == "on-demand") {
            rxui::inspector::install_on_demand();
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let [start, backend] = &*args
            && start == "start"
        {
            return first_frame(backend, begin);
        }
        if let [index, backend] = &*args {
            let index: usize = index.parse().unwrap();
            let r = CASES[index].2(backend);
            let ok = match CASES[index].1 {
                Some(target) if r.whole <= target => format!("{target:.1} yes"),
                Some(target) => format!("{target:.1} NO"),
                None => "-".to_owned(),
            };
            println!(
                "{:30} {backend:6} {:7.3} {:7.3} {:7.3} {:8.3} {ok:>8} {:6.0} {:6.0} {:6.0} {:6.0} \
                 {:6.0} {:6.0} {:6.0}   {:?}",
                CASES[index].0,
                r.core,
                r.draw,
                r.wait,
                r.whole,
                r.time[0],
                r.time[1],
                r.end[0],
                r.end[1],
                r.cpu,
                r.memory[0],
                r.memory[1],
                r.counts
            );
            return;
        }
        if args == ["start"] {
            for backend in Gpu::names() {
                run_child("start", backend);
            }
            return;
        }
        println!(
            "medians per frame: millions of instructions ({COUNTED}), microseconds before \
             waiting and until the end, each with that of 95% of the frames, and of all CPU \
             time, MB of the process and of the GPU\n\
             {:30} {:6} {:>7} {:>7} {:>7} {:>8} {:>8} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6}",
            "",
            "",
            "core",
            "draw",
            "wait",
            "whole",
            "target",
            "time",
            "95%",
            "end",
            "95%",
            "cpu",
            "memory",
            "gpu"
        );
        for index in 0..CASES.len() {
            for backend in Gpu::names() {
                run_child(&index.to_string(), backend);
            }
        }
    }
}
