//! Style samples for the experimental Flux host. No application data is captured.
use rxui::*;

#[derive(Default)]
struct Controls {
    draft: Value<String>,
}

impl View for Controls {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.row().show(|_| {});
            ui.stack().show(|_| {});
            ui.scroll().show(|_| {});
            ui.spacer();
            ui.part(|_, _| {});
            ui.label("label");
            ui.label("caption").text_role(TextRole::Caption);
            ui.label("subheading").text_role(TextRole::Subheading);
            ui.label("heading").text_role(TextRole::Heading);
            ui.label("title").text_role(TextRole::Title);
            ui.button("button").on_click(|_, _| {});
            ui.button("primary").primary().on_click(|_, _| {});
            ui.text_input(&self.draft).accessibility_label("Sample");
        });
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    rxui::dom::WebDom::new("app").spawn(Entity::new(Controls::default()));
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let _ = Controls::default();
}
