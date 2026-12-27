//! A browser-native component attached to a compiled view.
use rxui::{dom, *};
#[derive(Default)]
struct Meter {
    tile: dom::Host,
    label: Value<String>,
}
impl View for Meter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.button("Advance")
                .on_click(|this, _| this.tile.send("step", &["5"]));
            ui.stack()
                .height(32.)
                .attach(&self.tile, "meter", |this, _, text, _| {
                    this.label.set(text.to_owned());
                });
            ui.label(&self.label);
        });
    }
}
