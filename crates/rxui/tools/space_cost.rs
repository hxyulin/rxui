//! Measures what a frame costs beside many elements with an opacity, clip or offset of their own:
//! `cargo run --release -p rxui --example space_cost`.
//!
//! The numbers are thousands of CPU instructions, the median of all frames: of the core with
//! layout, and then of each backend without the wait for the GPU. A frame that does not depend
//! on the size of the window has the same number in each line of a case.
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
        gpu::Gpu,
        usage::{self, instructions},
    };
    use rxui::{Align, Color, Entity, ListValue, Ui, Value, View, embed::Window};

    const SIZE: [u32; 2] = [900, 520];
    struct Item {
        name: String,
        on: Value<bool>,
    }
    fn items(count: usize) -> ListValue<Item> {
        ListValue::from_iter((0..count).map(|i| Item {
            name: format!("row {i}"),
            on: Value::new(i % 3 == 0),
        }))
    }
    /// A small list and a label at the left, and many rows at the right.
    #[derive(Clone)]
    struct Page {
        rows: ListValue<Item>,
        few: ListValue<Item>,
        text: Value<String>,
        width: Value<f32>,
        height: Value<f32>,
        fade: Value<f32>,
        /// Whether the many rows have a mark with an opacity.
        marks: bool,
    }
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.row().gap(10.).show(|ui| {
                ui.column().width(300.).show(|ui| {
                    ui.row().height(20.).show(|ui| {
                        ui.label(&self.text);
                        ui.label("beside it");
                    });
                    ui.row().height(20.).show(|ui| {
                        ui.block().width(&self.width).height(10.);
                        ui.block()
                            .width(10.)
                            .height(10.)
                            .background(Color::rgba(9, 99, 9, 255));
                    });
                    ui.label("fades").opacity(&self.fade);
                    ui.list(&self.few, 20., |ui| {
                        ui.row().show(|ui| {
                            ui.text(|_, item, out| out.push(&item.name));
                        });
                    })
                    .height(200.);
                });
                ui.scroll().width(500.).fill_height().show(|ui| {
                    ui.row().height(&self.height);
                    ui.label("the only one").opacity(0.5);
                    if self.marks {
                        ui.each(&self.rows, |ui| {
                            ui.row().height(20.).show(|ui| {
                                ui.label("✓")
                                    .font_size(11.)
                                    .bind_opacity(|_, item| if item.on.get() { 1. } else { 0. });
                                ui.text(|_, item, out| out.push(&item.name));
                            });
                        });
                    } else {
                        ui.each(&self.rows, |ui| {
                            ui.row().height(20.).align(Align::Center).show(|ui| {
                                ui.text(|_, item, out| out.push(&item.name));
                            });
                        });
                    }
                });
            });
        }
    }
    fn median(mut all: Vec<u64>) -> f64 {
        all.sort_unstable();
        all[all.len() / 2] as f64 / 1e3
    }

    type Change = fn(&Page, &mut Window, usize);
    /// The name, whether the rows have marks, and what changes in a frame.
    const CASES: [(&str, bool, Change); 14] = [
        ("nothing", true, |_, _, _| ()),
        ("one opacity of many", true, |page, _, t| {
            let row = page.rows.get(t % 12).expect("a row");
            row.on.update(|on| *on = !*on);
        }),
        ("one opacity beside many", true, |page, _, t| {
            page.fade.set((t % 7) as f32 / 8.);
        }),
        ("a label changes its size", true, |page, _, t| {
            page.text.set("label".repeat(1 + t % 3));
        }),
        ("a box moves", true, |page, _, t| {
            page.width.set(10. + (t % 5) as f32);
        }),
        ("a small list scrolls", true, |_, window, t| {
            window.pointer_moved([50., 100.]);
            window.wheel([0., if t % 40 < 20 { 3. } else { -3. }]);
        }),
        ("a text of many", true, |page, _, t| {
            page.text.set(format!("{:05}", t));
        }),
        ("many scroll", true, |_, window, t| {
            window.pointer_moved([500., 100.]);
            window.wheel([0., if t % 40 < 20 { 3. } else { -3. }]);
        }),
        ("rows and one opacity scroll", false, |_, window, t| {
            window.pointer_moved([500., 100.]);
            window.wheel([0., if t % 40 < 20 { 3. } else { -3. }]);
        }),
        ("many rows move", true, |page, _, t| {
            page.height.set((t % 5) as f32);
        }),
        ("the window grows", true, |_, window, t| {
            window.resize([900., 520. - (t % 5) as f32], 1.);
        }),
        // These still grow, but not because of a space.
        ("a text, pointer over rows", false, |page, window, t| {
            window.pointer_moved([500., 100.]);
            page.text.set(format!("{:05}", t));
        }),
        ("the pointer moves over rows", false, |_, window, t| {
            window.pointer_moved([500., 100. + (t % 9) as f32]);
        }),
        ("a row comes or goes", false, |page, _, t| {
            if t % 2 == 0 {
                let (name, on) = ("another row".into(), Value::new(false));
                page.rows.insert(5, Item { name, on });
            } else {
                page.rows.remove(5);
            }
        }),
    ];

    pub fn main() {
        usage::start();
        let backends = Gpu::names();
        print!("{:<30}{:>8}{:>12}", "", "rows", "core");
        backends.iter().for_each(|name| print!("{name:>12}"));
        println!();
        let chosen = std::env::args().nth(1);
        for (name, marks, change) in CASES {
            if chosen.as_ref().is_some_and(|c| !name.contains(&**c)) {
                continue;
            }
            for count in [100, 1_000, 10_000] {
                print!("{name:<30}{count:>8}");
                for (at, backend) in backends.iter().enumerate() {
                    let (core, draw) = run(backend, count, marks, change);
                    if at == 0 {
                        print!("{core:>12.1}");
                    }
                    print!("{draw:>12.1}");
                }
                println!();
            }
        }
    }
    fn run(backend: &str, count: usize, marks: bool, change: Change) -> (f64, f64) {
        let page = Page {
            rows: items(count),
            few: items(60),
            text: Value::new("label".into()),
            width: Value::new(10.),
            height: Value::new(0.),
            fade: Value::new(1.),
            marks,
        };
        let mut window = Window::new(&Entity::new(page.clone()), SIZE.map(|v| v as f32), 1.);
        let (mut gpu, mut engine) = (Gpu::new(backend, SIZE), usage::engine());
        let (mut core, mut draw) = (Vec::new(), Vec::new());
        for t in 0..160 {
            let start = instructions();
            change(&page, &mut window, t);
            window.frame(&mut engine);
            let frame = window.scene();
            let between = instructions();
            // The pictures have one size, and a frame needs one that fits.
            let frame = rxui::render::scene::Frame {
                size: SIZE,
                ..frame
            };
            gpu.set_glyphs(&mut engine);
            gpu.draw(&frame);
            let end = instructions();
            gpu.wait();
            if t >= 40 {
                core.push(between - start);
                draw.push(end - between);
            }
        }
        (median(core), median(draw))
    }
}
