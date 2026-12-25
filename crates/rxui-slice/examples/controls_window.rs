//! Controls in a real window: inputs, a combobox, a long list with a filter, and a dashboard.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example controls_window
//! ```
//!
//! `--backend cpu` draws without the GPU. `--seconds` stops after this time and prints the
//! results, or writes them to the file of `--samples`. In this time, one number of the dashboard
//! changes with each frame, and its chart moves ten times a second. With `--list`, there is only
//! one window with the list, which scrolls by 8 pixels with each frame. `--fullscreen` lets it
//! cover the screen.
use rxui_slice::{Entity, ListValue, Ui, Value, View, scene::Paint};

#[path = "shared/backend.rs"]
mod backend;
#[path = "shared/controls.rs"]
mod controls;
#[path = "shared/dashboard.rs"]
mod dashboard;
#[path = "shared/meter.rs"]
mod meter;
#[path = "shared/samples.rs"]
mod samples;
#[path = "shared/usage.rs"]
mod usage;

struct Controls {
    name: Value<String>,
    port: Value<String>,
    cities: ListValue<String>,
    city: Value<String>,
    count: Value<i32>,
    filtered: Entity<controls::Filtered>,
}
impl View for Controls {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let line = Paint::rgba(70, 76, 90, 255);
        ui.row().padding(16.).gap(24.).show(|ui| {
            ui.column().width(260.).gap(10.).show(|ui| {
                ui.label("Any text");
                ui.text_input(&self.name)
                    .padding(6.)
                    .border(1.)
                    .border_color(line);
                ui.label("Up to four digits");
                ui.text_input(&self.port)
                    .padding(6.)
                    .border(1.)
                    .border_color(line)
                    .on_change(|this, e, _| {
                        let digits = e.value.chars().filter(char::is_ascii_digit);
                        this.port.set(digits.take(4).collect());
                    });
                ui.label("Combobox");
                let choose = ui.handler(|this, city, _| this.city.set(city));
                controls::combobox(ui, "city", &self.cities, &self.city, choose);
                ui.label(self.city.derive(|city| format!("Chosen: {city}")));
                ui.label("Stepper of the view, and one with its own number");
                let step = ui.handler(|this, n, _| this.count.set(n));
                controls::stepper(ui, "outside", Some(&self.count), step);
                let ignore = ui.handler(|_, _, _| ());
                controls::stepper(ui, "own", None, ignore);
            });
            ui.stack().width(320.).show(|ui| {
                ui.view(&self.filtered);
            });
        });
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use backend::{has, value};
    use rxui_slice::host::{Host, Report, TestInput, WindowOptions, now};

    meter::start();
    let seconds = value("--seconds").map(|s| s.parse()).transpose()?;
    let mut host = Host::new(usage::engine(), backend::graphics()?)?;
    let cities = [
        "Amsterdam",
        "Berlin",
        "Bern",
        "Cairo",
        "Dakar",
        "Delhi",
        "Hanoi",
        "Kyoto",
        "Lagos",
        "Lima",
        "London",
        "Madrid",
        "Mumbai",
        "Nairobi",
        "Oslo",
        "Paris",
        "Quito",
        "Rome",
        "Seoul",
        "Tokyo",
        "Vienna",
        "Warsaw",
        "Zürich",
    ];
    let options = |title: &str, size| WindowOptions {
        title: title.into(),
        size,
        background: [0.09, 0.1, 0.13, 1.],
        is_fullscreen: has("--fullscreen"),
        ..WindowOptions::default()
    };
    if has("--list") {
        let list = Entity::new(controls::Filtered::new(10_000));
        host.open(options("List", [1100., 520.]), &list);
        let tester = host.tester();
        let run = seconds.map(|seconds| {
            tester.send(0, TestInput::Move([200., 200.]));
            meter::Run::new(&mut host, seconds, move |report| {
                if let Report::Frame { .. } = report {
                    tester.send(0, TestInput::Wheel([0., 8.]));
                }
            })
        });
        host.run()?;
        return Ok(run.map_or(Ok(()), |run| run.finish(value("--samples")))?);
    }
    let controls = Controls {
        name: Value::default(),
        port: Value::new("8080".into()),
        cities: ListValue::new(cities.map(str::to_owned)),
        city: Value::new("Kyoto".into()),
        count: Value::new(3),
        filtered: Entity::new(controls::Filtered::new(10_000)),
    };
    host.open(options("Controls", [680., 460.]), &Entity::new(controls));
    let dashboard = dashboard::Dashboard::new(40);
    let number = dashboard.cards[0].number.clone();
    let line = dashboard.line.clone();
    host.open(options("Dashboard", [1280., 800.]), &Entity::new(dashboard));
    let run = seconds.map(|seconds| {
        let mut chart = 0;
        meter::Run::new(&mut host, seconds, move |report| {
            if let Report::Frame {
                window: 1, frame, ..
            } = report
            {
                number.set(*frame as f64);
                let next = (now() * 10.) as usize;
                if std::mem::replace(&mut chart, next) != next {
                    let count = line.with(Vec::len);
                    line.set(dashboard::wave(count, next % 1000));
                }
            }
        })
    });
    host.run()?;
    Ok(run.map_or(Ok(()), |run| run.finish(value("--samples")))?)
}
