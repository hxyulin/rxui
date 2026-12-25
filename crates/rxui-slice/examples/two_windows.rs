//! One entity in two windows, with one text engine and one set of glyph textures.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example two_windows
//! ```
//!
//! `--seconds 5` stops after this time and prints how many frames each window drew. Nothing is
//! drawn while the screen is off or locked. `--backend cpu` draws without the GPU. `--every`
//! changes the value with each frame. `--samples FILE` writes the results to a file.
use rxui_slice::{Entity, Ui, Value, View, scene::Paint};

#[path = "shared/backend.rs"]
mod backend;
#[path = "shared/meter.rs"]
mod meter;
#[path = "shared/samples.rs"]
mod samples;
#[path = "shared/usage.rs"]
mod usage;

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use backend::{has, value};
    use rxui_slice::host::{Host, Report, WindowOptions};
    use std::{cell::RefCell, rc::Rc, time::Duration};

    meter::start();
    let seconds = value("--seconds").map(|s| s.parse()).transpose()?;
    let mut host = Host::new(usage::engine(), backend::graphics()?)?;
    let counter = Counter {
        count: Value::new(0),
        seconds: Value::new(0),
    };
    let writer = counter.seconds.writer();
    let every = has("--every").then(|| counter.seconds.clone());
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
    let is_slow = every.is_none();
    let run = seconds.map(|seconds| {
        let frames = frames.clone();
        meter::Run::new(&mut host, seconds, move |report| {
            if let Report::Frame { window, .. } = report {
                frames.borrow_mut()[*window] += 1;
                if let (0, Some(value)) = (window, &every) {
                    value.update(|n| *n += 1);
                }
            }
        })
    });
    std::thread::spawn(move || {
        for second in (1..).take_while(|_| is_slow) {
            std::thread::sleep(Duration::from_secs(1));
            writer.set(second);
        }
    });
    host.run()?;
    if let Some(run) = run {
        run.finish(value("--samples"))?;
        println!("frames of the two windows: {:?}", frames.borrow());
    }
    Ok(())
}
