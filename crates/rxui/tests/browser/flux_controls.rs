//! Style samples for the experimental Flux host. No application data is captured.
use rxui::{
    controls::{checkbox, field},
    *,
};

/// Samples the Flux control styles in the caller's theme.
#[derive(Default)]
pub struct Controls {
    draft: Value<String>,
    open: Value<Option<String>>,
    checked: Value<bool>,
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
            ui.button("quiet").quiet().on_click(|_, _| {});
            ui.icon_button(Icon::FOLDER_OPEN, "icon-button")
                .on_click(|_, _| {});
            ui.icon_button(Icon::DOWNLOAD, "icon-primary")
                .primary()
                .on_click(|_, _| {});
            ui.icon_button(Icon::SEARCH, "search").on_click(|_, _| {});
            ui.icon_button(Icon::FILE_TEXT, "file-text")
                .on_click(|_, _| {});
            ui.icon_button(Icon::CHEVRON_UP, "chevron-up")
                .on_click(|_, _| {});
            ui.icon_button(Icon::CHEVRON_DOWN, "chevron-down")
                .on_click(|_, _| {});
            ui.icon_button(Icon::X, "x").on_click(|_, _| {});
            ui.label("background").background(theme::BACKGROUND);
            ui.label("surface").background(theme::SURFACE);
            ui.label("accent").color(theme::ACCENT);
            ui.button("primary").primary().on_click(|_, _| {});
            ui.text_input(&self.draft).accessibility_label("Sample");
            ui.text_area(&self.draft).accessibility_label("Area");
            ui.column().raised().show(|_| {});
            ui.button("danger").danger().on_click(|_, _| {});
            ui.button("folder")
                .leading_icon(Icon::FOLDER_OPEN)
                .on_click(|_, _| {});
            ui.button("download")
                .leading_icon(Icon::DOWNLOAD)
                .on_click(|_, _| {});
            ui.label("muted").color(theme::TEXT_MUTED);
            ui.label("focus").color(theme::FOCUS);
            ui.label("danger-text").color(theme::DANGER);
            ui.add(checkbox(&self.checked, "checked"));
            field("field")
                .error(Value::new(Some("error")))
                .show(ui, |ui| {
                    ui.text_input(&self.draft);
                });
        });
        ui.dialog(&self.open, |_, _, _| {}).backdrop(theme::SCRIM);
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
