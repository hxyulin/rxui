//! One page with the ready-made controls in their states.
use crate::controls::*;
use rxui::*;

pub const SIZE: [f32; 2] = [860., 740.];

pub struct Page {
    on: Value<bool>,
    off: Value<bool>,
    some: Value<Checked>,
    unit: Value<u32>,
    page: Value<u32>,
    gain: Value<f32>,
    zero: Value<f32>,
    size: Value<f64>,
    name: Value<String>,
    mistake: Value<Option<String>>,
    cities: ListValue<&'static str>,
    split: Value<SplitPosition>,
    pub goes_on: Value<bool>,
    pub shows_popups: Value<bool>,
}
impl Default for Page {
    fn default() -> Self {
        Self {
            on: Value::new(true),
            off: Value::new(false),
            some: Value::new(Checked::Mixed),
            unit: Value::new(2),
            page: Value::new(1),
            gain: Value::new(0.6),
            zero: Value::new(0.),
            size: Value::new(12.5),
            name: Value::new("Ada".to_owned()),
            mistake: Value::new(Some("The name is taken".to_owned())),
            cities: ListValue::from([
                "Amsterdam",
                "Berlin",
                "Bern",
                "Canberra",
                "Hannover",
                "Vancouver",
            ]),
            split: Value::new(SplitPosition::Pixels(130.)),
            goes_on: Value::new(true),
            shows_popups: Value::new(false),
        }
    }
}
fn size(chosen: &Value<u32>) -> Select<u32> {
    select(chosen)
        .option(1, "Small")
        .option(2, "Medium")
        .option(3, "Large")
        .option(4, "Sold out")
        .disable(4)
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row().padding(24.).gap(40.).show(|ui| {
            ui.column().width(390.).gap(16.).show(|ui| self.choices(ui));
            ui.column().fill_width().gap(16.).show(|ui| {
                self.fields(ui);
            });
        });
    }
}
impl Page {
    fn choices(&self, ui: &mut Ui<'_, Self>) {
        ui.row().gap(20.).show(|ui| {
            ui.add(checkbox(&self.on, "Wrap lines"));
            ui.add(checkbox(&self.off, "Trim"));
            ui.add(checkbox(&self.some, "All files"));
            ui.add(checkbox(&self.on, "Fixed")).disabled(true);
        });
        ui.row().gap(20.).show(|ui| {
            ui.add(switch(&self.on, "Wi-Fi"));
            ui.add(switch(&self.off, "Bluetooth"));
            ui.add(switch(&self.on, "Fixed")).disabled(true);
            ui.add(switch(&self.off, "Fixed")).disabled(true);
        });
        ui.row().gap(40.).show(|ui| {
            for is_disabled in [false, true] {
                let unit = radio(&self.unit).option(1, "Degrees").option(2, "Radians");
                ui.add(unit.option(3, "Turns").disable(3))
                    .disabled(is_disabled)
                    .accessibility_label("Unit");
            }
        });
        for is_disabled in [false, true] {
            let view = segmented(&self.unit).option(1, "List").option(2, "Columns");
            ui.row().show(|ui| {
                ui.add(view.option(3, "Gallery"))
                    .disabled(is_disabled)
                    .accessibility_label("View");
            });
        }
        ui.row().show(|ui| {
            let view = segmented(&self.unit).option(1, "A").option(2, "Middle");
            ui.add(view.option(3, "Z").disable(3))
                .width(300.)
                .accessibility_label("As wide");
        });
        let strip = tabs(&self.page).tab(1, "Log").tab(2, "Problems");
        ui.add(strip.tab(3, "Off").disable(3));
        let strip = tabs(&self.page).tab(1, "main.rs").tab(2, "lib.rs");
        ui.add(strip.on_close(ui.listener(|_, _, _| {})));
        ui.row().gap(20.).align(Align::Center).show(|ui| {
            ui.add(slider(&self.gain)).accessibility_label("Gain");
            ui.add(slider(&self.gain))
                .width(120.)
                .disabled(true)
                .accessibility_label("Fixed");
        });
        ui.row().gap(20.).align(Align::Center).show(|ui| {
            ui.add(progress(&self.gain))
                .width(120.)
                .accessibility_label("Upload");
            ui.when(
                |this| this.goes_on.get(),
                |_, ui| {
                    ui.add(spinner());
                    ui.add(indeterminate_progress()).width(60.);
                },
            );
            ui.add(slider(&self.zero))
                .width(120.)
                .accessibility_label("Zero");
        });
        ui.add(disclosure(&self.off, "Closed"));
        ui.add(disclosure(&self.on, "Advanced"));
        let [files, text] = ["files", "text"].map(|text| {
            ui.content(move |_, ui| {
                ui.label(text).padding(8.);
            })
        });
        ui.add(split_row(&self.split, files, text))
            .height(40.)
            .background(theme::SURFACE);
    }
    fn fields(&self, ui: &mut Ui<'_, Self>) {
        field("Size").show(ui, |ui| {
            ui.add(size(&self.unit));
        });
        let city = combobox(&self.cities, |city| (*city).to_owned()).detail(|c| c[..2].to_owned());
        field("City").show(ui, |ui| {
            ui.add(city.placeholder("Search")).fill_width();
        });
        ui.when(|this| !this.shows_popups.get(), Self::more_fields);
    }
    fn more_fields(&self, ui: &mut Ui<'_, Self>) {
        let name = field("Name").show(ui, |ui| {
            ui.text_input(&self.name);
        });
        name.fill_width();
        let taken = field("User").help("Others see it").error(&self.mistake);
        taken.show(ui, |ui| {
            ui.text_input(&self.name);
        });
        let points = field("Font size").beside(80.).help("In points");
        points.show(ui, |ui| {
            ui.add(number_field(&self.size).range(6., 72.).step(0.5));
        });
        ui.row().gap(12.).show(|ui| {
            ui.add(number_field(&self.size).label("Fixed").decimals(1))
                .disabled(true);
            ui.add(size(&self.zero_choice()).placeholder("Choose"))
                .width(110.);
            ui.add(size(&self.unit)).width(90.).disabled(true);
        });
        ui.column().fill_width().gap(8.).show(|ui| {
            let close = ui.listener(|_, (), _| {});
            let message = callout(
                Tone::Danger,
                "The disk is full, so the file is only in memory.",
            );
            let message = message
                .title("Not saved")
                .action("Try again", close.clone());
            ui.add(message.on_dismiss(close));
            for (tone, text) in [
                (Tone::Neutral, "Nothing changed since yesterday"),
                (Tone::Accent, "A new version is there"),
                (Tone::Success, "All tests passed"),
                (Tone::Warning, "Two files are large"),
            ] {
                ui.add_keyed(text, callout(tone, text));
            }
        });
    }
    fn zero_choice(&self) -> Value<u32> {
        Value::new(0)
    }
}
