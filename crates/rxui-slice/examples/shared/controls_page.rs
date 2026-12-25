//! The first window of `controls_window`.
use super::controls;
use rxui_slice::{Entity, ListValue, Ui, Value, View, scene::Color};

pub struct Controls {
    name: Value<String>,
    port: Value<String>,
    cities: ListValue<String>,
    city: Value<String>,
    count: Value<i32>,
    filtered: Entity<controls::Filtered>,
}
impl Controls {
    pub fn new() -> Self {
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
        Self {
            name: Value::default(),
            port: Value::new("8080".into()),
            cities: ListValue::from_iter(cities.map(str::to_owned)),
            city: Value::new("Kyoto".into()),
            count: Value::new(3),
            filtered: Entity::new(controls::Filtered::new(10_000)),
        }
    }
}
impl View for Controls {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let line = Color::rgba(70, 76, 90, 255);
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
                    .on_propose(|this, text, _| {
                        let digits = text.chars().filter(char::is_ascii_digit);
                        this.port.set(digits.take(4).collect());
                    });
                ui.label("Combobox");
                let choose = ui.listener(|this, city, _| this.city.set(city));
                controls::combobox(ui, "city", &self.cities, &self.city, choose);
                ui.label(self.city.derive(|city| format!("Chosen: {city}")));
                ui.label("Stepper of the view, and one with its own number");
                let step = ui.listener(|this, n, _| this.count.set(n));
                ui.row().accessibility_label("Of the view").show(|ui| {
                    controls::stepper(ui, "outside", Some(&self.count), step);
                });
                let ignore = ui.listener(|_, _, _| ());
                ui.row().accessibility_label("Own number").show(|ui| {
                    controls::stepper(ui, "own", None, ignore);
                });
            });
            ui.stack().width(320.).show(|ui| {
                ui.view(&self.filtered);
            });
        });
    }
}
