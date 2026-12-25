//! One entity in two windows, with one text engine and one set of glyph textures.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example two_windows
//! ```
//!
//! `--seconds 5` stops after this time and prints how many frames each window drew. Nothing is
//! drawn while the screen is off or locked. `--pacing view` chooses when frames start, as in
//! `hud_window`.
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]
use rxui_slice::{Entity, Ui, Value, View, engine::Engine, scene::Paint};

struct Counter {
    count: Value<i32>,
    seconds: Value<u32>,
}
impl View for Counter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(20.).gap(12.).show(|ui| {
            ui.label("Both windows show the same state.");
            ui.label(
                self.seconds
                    .map(|s| format!("Seconds from another thread: {s}")),
            );
            ui.row().gap(12.).show(|ui| {
                ui.button("Increase")
                    .padding(8.)
                    .radius(6.)
                    .background(Paint::rgba(50, 90, 170, 255))
                    .hover_background(Paint::rgba(70, 115, 205, 255))
                    .on_click(|this, _| this.count.update(|n| *n += 1));
                ui.label(&self.count).font_size(24.).width(80.);
            });
            ui.scroll().height(150.).width(300.).show(|ui| {
                for i in 0..40 {
                    ui.label(format!("Each window scrolls alone, row {i}"));
                }
            });
        });
    }
}

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rxui_slice::host::{Host, Pacing, Report, WindowOptions};
    use std::{cell::RefCell, rc::Rc, time::Duration};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let seconds = (args.iter().position(|a| a == "--seconds"))
        .and_then(|at| args.get(at + 1))
        .map(|s| s.parse::<u32>())
        .transpose()?;
    let mut engine = Engine::new();
    engine.load_font(std::fs::read("/System/Library/Fonts/SFNS.ttf")?)?;
    engine.set_family("System Font");

    let mut host = Host::new(engine)?;
    if let Some(at) = args.iter().position(|a| a == "--pacing") {
        let name = args.get(at + 1).map(String::as_str);
        let found = Pacing::ALL.iter().find(|(n, _)| Some(*n) == name);
        host.set_pacing(found.ok_or("no pacing has this name")?.1);
    }
    let counter = Counter {
        count: Value::new(0),
        seconds: Value::new(0),
    };
    let writer = counter.seconds.writer();
    let view = Entity::new(counter);
    for (title, size) in [("First", [420., 340.]), ("Second", [520., 380.])] {
        let options = WindowOptions {
            title: title.into(),
            size,
            background: [0.09, 0.1, 0.13, 1.],
            ..WindowOptions::default()
        };
        host.open(options, &view);
    }
    let frames = Rc::new(RefCell::new([0; 2]));
    if seconds.is_some() {
        let frames = frames.clone();
        host.on_report(move |report| {
            if let Report::Frame { window, .. } = report {
                frames.borrow_mut()[window] += 1;
            }
        });
    }
    let stopper = host.stopper();
    std::thread::spawn(move || {
        for second in 1.. {
            std::thread::sleep(Duration::from_secs(1));
            if seconds.is_some_and(|s| second > s) {
                stopper.stop();
                return;
            }
            writer.set(second);
        }
    });
    host.run()?;
    if seconds.is_some() {
        println!("frames of the two windows: {:?}", frames.borrow());
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("this example needs macOS");
}
