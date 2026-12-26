//! Measures what a frame of a running animation costs beside other elements:
//! `cargo run --release -p rxui --example animation_cost`.
//!
//! The numbers are thousands of CPU instructions, the median of all frames: of the core, and then of
//! each backend without the wait for the GPU.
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
    use rxui::{Color, Entity, Spring, Ui, Value, View, embed::Window};
    use std::time::Duration;

    const SIZE: [u32; 2] = [900, 520];
    /// Everything turns back after this many frames, so each frame shows a change.
    const TURN: u32 = 20;
    fn spring() -> Spring {
        Spring::new(Duration::from_millis(800), 1.)
    }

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
                        .transition(spring())
                        .bind_translate(|this| [if this.moves.get() { 90. } else { 0. }, 0.])
                        .bind_opacity(|this| if this.moves.get() { 0.2 } else { 1. })
                        .show(|ui| {
                            ui.label("transition");
                        });
                    ui.block()
                        .width(80.)
                        .height(20.)
                        .transition(spring())
                        .bind_background(|this| match this.color.get() {
                            true => Color::rgba(255, 255, 255, 255),
                            false => Color::rgba(0, 0, 0, 255),
                        });
                    ui.label("value").opacity(&self.fade);
                    ui.block()
                        .width(&self.width)
                        .height(10.)
                        .background(Color::rgba(9, 99, 9, 255));
                });
                ui.column().fill_width().show(|ui| {
                    for n in 0..self.around {
                        ui.label(format!("element {n}"));
                    }
                });
            });
        }
    }
    type Turn = fn(&Page, bool);
    const CASES: [(&str, Turn); 5] = [
        ("nothing", |_, _| ()),
        ("transition of a place", |page, on| page.moves.set(on)),
        ("transition of a color", |page, on| page.color.set(on)),
        ("value of an opacity", |page, on| {
            page.fade.animate_to(if on { 0. } else { 1. }, spring());
        }),
        ("value of a width", |page, on| {
            page.width.animate_to(if on { 190. } else { 10. }, spring());
        }),
    ];
    fn median(mut all: Vec<u64>) -> f64 {
        all.sort_unstable();
        all[all.len() / 2] as f64 / 1e3
    }
    pub fn main() {
        usage::start();
        // The clock belongs to the thread and never goes back, so all cases share it.
        let mut now = Duration::ZERO;
        let backends = Gpu::names();
        print!("{:<26}{:>8}{:>10}{:>10}", "", "around", "changed", "core");
        backends.iter().for_each(|name| print!("{name:>12}"));
        println!();
        for (name, turn) in CASES {
            for around in [1, 1_000] {
                print!("{name:<26}{around:>8}");
                for (at, backend) in backends.iter().enumerate() {
                    let (core, draw, changed) = run(backend, around, turn, &mut now);
                    if at == 0 {
                        print!("{changed:>10}{core:>10.1}");
                    }
                    print!("{draw:>12.1}");
                }
                println!();
            }
        }
    }
    fn run(backend: &str, around: usize, turn: Turn, now: &mut Duration) -> (f64, f64, u32) {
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
        let mut changed = 0;
        for t in 0..160 {
            let before = instructions();
            *now += Duration::from_millis(16);
            window.set_time(*now);
            if t % TURN == 0 {
                turn(&page, (t / TURN).is_multiple_of(2));
            }
            window.frame(&mut engine);
            let frame = window.scene();
            let between = instructions();
            let shows = !frame.data.is_empty() || !frame.changed_spaces.is_empty();
            gpu.set_glyphs(&mut engine);
            gpu.draw(&frame);
            let end = instructions();
            gpu.wait();
            if t >= 40 {
                changed += u32::from(shows);
                core.push(between - before);
                draw.push(end - between);
            }
        }
        // Else the median would tell the cost of a frame that shows nothing new.
        assert!(
            changed == 0 || changed > 110,
            "{changed} of 120 frames changed"
        );
        (median(core), median(draw), changed)
    }
}
