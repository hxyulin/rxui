//! Measures what a frame of a running animation costs beside other elements:
//! `cargo run --release -p rxui-slice --example animation_cost`.
//!
//! The numbers are thousands of CPU instructions, the median of all frames: of the core, and then of
//! each backend without the wait for the GPU.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "shared/gpu.rs"]
mod gpu;
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "shared/usage.rs"]
mod usage;

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() {
    measure::main();
}
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {
    println!("this example needs macOS or Linux");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod measure {
    use super::{
        gpu::Gpu,
        usage::{self, instructions},
    };
    use rxui_slice::{Entity, Spring, Ui, Value, View, Window, scene::Paint};
    use std::time::Duration;

    const SIZE: [u32; 2] = [900, 520];
    /// Long enough for all frames of a case.
    const SLOW: Duration = Duration::from_secs(30);

    #[derive(Clone)]
    struct Page {
        around: usize,
        moves: Value<bool>,
        color: Value<bool>,
        fade: Value<f32>,
        width: Value<f32>,
    }
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.row().show(|ui| {
                ui.column().width(200.).show(|ui| {
                    ui.row()
                        .transition(Spring::new(SLOW, 1.))
                        .bind_translate(|this| [if this.moves.get() { 90. } else { 0. }, 0.])
                        .bind_opacity(|this| if this.moves.get() { 0.2 } else { 1. })
                        .show(|ui| {
                            ui.label("transition");
                        });
                    ui.block()
                        .width(80.)
                        .height(20.)
                        .transition(Spring::new(SLOW, 1.))
                        .bind_background(|this| match this.color.get() {
                            true => Paint::rgba(255, 255, 255, 255),
                            false => Paint::rgba(0, 0, 0, 255),
                        });
                    ui.label("value").opacity(&self.fade);
                    ui.block()
                        .width(&self.width)
                        .height(10.)
                        .background(Paint::rgba(9, 99, 9, 255));
                });
                ui.column().fill_width().show(|ui| {
                    for n in 0..self.around {
                        ui.label(format!("element {n}"));
                    }
                });
            });
        }
    }
    type Start = fn(&Page);
    const CASES: [(&str, Start); 5] = [
        ("nothing", |_| ()),
        ("transition of a place", |page| page.moves.set(true)),
        ("transition of a color", |page| page.color.set(true)),
        ("value of an opacity", |page| {
            page.fade.animate_to(0., Spring::new(SLOW, 1.));
        }),
        ("value of a width", |page| {
            page.width.animate_to(190., Spring::new(SLOW, 1.));
        }),
    ];
    fn median(mut all: Vec<u64>) -> f64 {
        all.sort_unstable();
        all[all.len() / 2] as f64 / 1e3
    }
    pub fn main() {
        usage::start();
        let backends = Gpu::names();
        print!("{:<26}{:>8}{:>10}", "", "around", "core");
        backends.iter().for_each(|name| print!("{name:>12}"));
        println!();
        for (name, start) in CASES {
            for around in [1, 1_000] {
                print!("{name:<26}{around:>8}");
                for (at, backend) in backends.iter().enumerate() {
                    let (core, draw) = run(backend, around, start);
                    if at == 0 {
                        print!("{core:>10.1}");
                    }
                    print!("{draw:>12.1}");
                }
                println!();
            }
        }
    }
    fn run(backend: &str, around: usize, start: Start) -> (f64, f64) {
        let page = Page {
            around,
            moves: Value::new(false),
            color: Value::new(false),
            fade: Value::new(1.),
            width: Value::new(10.),
        };
        let mut window = Window::new(&Entity::new(page.clone()), SIZE.map(|v| v as f32), 1.);
        let (mut gpu, mut engine) = (Gpu::new(backend, SIZE), usage::engine());
        let (mut core, mut draw) = (Vec::new(), Vec::new());
        for t in 0..160 {
            let before = instructions();
            window.set_time(Duration::from_millis(16) * t);
            if t == 10 {
                start(&page);
            }
            window.frame(&mut engine);
            let frame = window.scene();
            let between = instructions();
            gpu.set_glyphs(&mut engine);
            gpu.draw(&frame);
            let end = instructions();
            gpu.wait();
            if t >= 40 {
                core.push(between - before);
                draw.push(end - between);
            }
        }
        (median(core), median(draw))
    }
}
