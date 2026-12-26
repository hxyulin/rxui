#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use rxui::*;

#[derive(Default)]
struct Counter {
    count: Value<i32>,
}

impl View for Counter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row()
            .fill()
            .align(Align::Center)
            .justify(Justify::Center)
            .gap(16.)
            .show(|ui| {
                ui.button("Less")
                    .on_click(|this, _| this.count.update(|n| *n -= 1));
                ui.text(|this, out| write!(out, "{}", this.count.get()));
                ui.button("More")
                    .primary()
                    .on_click(|this, _| this.count.update(|n| *n += 1));
            });
    }
}

fn main() -> Result<(), AppError> {
    let window = WindowOptions::new(env!("CARGO_PKG_NAME"))
        .size([360., 180.])
        .min_size([260., 120.])
        .saved_as("main");
    App::new("APP_ID").run_window(window, Counter::default())
}

#[test]
fn buttons_update_the_count() {
    let mut ui = TestUi::new(Counter::default(), [260., 120.]);
    ui.click("More");
    ui.find("1");
    ui.click("Less");
    ui.find("0");
    assert!(ui.unnamed().is_empty());
    assert!(ui.warnings().is_empty());
}
