//! Controls in a real window: inputs, a combobox, a long list with a filter, and a dashboard.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example controls_window
//! ```
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]
use rxui_slice::{Entity, ListValue, TextChange, Ui, Value, View, engine::Engine, scene::Paint};

#[path = "shared/controls.rs"]
mod controls;
#[path = "shared/dashboard.rs"]
mod dashboard;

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
        ui.row()
            .fill_width()
            .fill_height()
            .padding(16.)
            .gap(24.)
            .show(|ui| {
                ui.column().width(260.).gap(10.).show(|ui| {
                    ui.label("Any text");
                    ui.text_input(&self.name)
                        .fill_width()
                        .padding(6.)
                        .border(1.)
                        .border_color(line);
                    ui.label("Up to four digits");
                    ui.text_input(&self.port)
                        .fill_width()
                        .padding(6.)
                        .border(1.)
                        .border_color(line)
                        .on_change(|this, e: &TextChange, _| {
                            let digits = e.value.chars().filter(char::is_ascii_digit);
                            this.port.set(digits.take(4).collect());
                        });
                    ui.label("Combobox");
                    let choose = ui.handler(|this, city, _| this.city.set(city));
                    controls::combobox(ui, "city", &self.cities, &self.city, choose);
                    ui.label(self.city.map(|city| format!("Chosen: {city}")));
                    ui.label("Stepper of the view, and one with its own number");
                    let step = ui.handler(|this, n, _| this.count.set(n));
                    controls::stepper(ui, "outside", Some(&self.count), step);
                    let ignore = ui.handler(|_, _, _| ());
                    controls::stepper(ui, "own", None, ignore);
                });
                ui.stack().width(320.).fill_height().show(|ui| {
                    ui.view(&self.filtered);
                });
            });
    }
}

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rxui_slice::host::{Host, WindowOptions};

    let mut engine = Engine::new();
    engine.load_font(std::fs::read("/System/Library/Fonts/SFNS.ttf")?)?;
    engine.set_family("System Font");
    let mut host = Host::new(engine)?;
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
        ..WindowOptions::default()
    };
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
    host.open(options("Dashboard", [1280., 800.]), &Entity::new(dashboard));
    host.run()?;
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn main() {
    println!("this example needs macOS");
}
