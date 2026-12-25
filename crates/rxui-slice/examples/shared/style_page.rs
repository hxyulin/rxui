//! One page with everything that `docs/design-0.3-style.md` describes.
use rxui_slice::{Align, Entity, Icon, TextRole, Ui, Value, View, theme};

pub struct Page {
    name: Value<String>,
    empty: Value<String>,
}
impl Page {
    pub fn new() -> Entity<Self> {
        Entity::new(Self {
            name: Value::new("Channel 4".to_owned()),
            empty: Value::default(),
        })
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().padding(20.).gap(14.).show(|ui| {
            texts(ui);
            buttons(ui);
            ui.row().gap(8.).align(Align::Center).show(|ui| {
                ui.text_input(&self.name).width(150.);
                ui.text_input(&self.empty).placeholder("Search").width(150.);
                ui.text_input(&self.empty).placeholder("Disabled").width(150.).disabled(true);
            });
            icons(ui);
        });
    }
}
fn texts(ui: &mut Ui<'_, Page>) {
    ui.row().gap(16.).align(Align::End).show(|ui| {
        ui.label("Title").text_role(TextRole::Title);
        ui.label("Heading").text_role(TextRole::Heading);
        ui.label("Subheading").text_role(TextRole::Subheading);
        ui.label("Body text");
        ui.label("Caption").text_role(TextRole::Caption).color(theme::TEXT_MUTED);
    });
}
fn buttons(ui: &mut Ui<'_, Page>) {
    for disabled in [false, true] {
        ui.row().gap(8.).align(Align::Center).disabled(disabled).show(|ui| {
            ui.button("Usual");
            ui.button("Save").primary().leading_icon(Icon::SAVE);
            ui.button("Quiet").quiet();
            ui.button("Delete").danger().leading_icon(Icon::TRASH);
            ui.button("More").trailing_icon(Icon::CHEVRON_DOWN);
            ui.icon_button(Icon::X, "Close");
            ui.icon_button(Icon::SETTINGS, "Settings");
        });
    }
}
fn icons(ui: &mut Ui<'_, Page>) {
    let all: Vec<Icon> = Icon::built_in().collect();
    ui.column().gap(6.).show(|ui| {
        for line in all.chunks(28) {
            ui.row().gap(6.).show(|ui| {
                for icon in line {
                    ui.icon(*icon);
                }
            });
        }
    });
    let states = [
        (Icon::CIRCLE_CHECK, theme::SUCCESS, "Connected"),
        (Icon::TRIANGLE_ALERT, theme::WARNING, "Weak signal"),
        (Icon::CIRCLE_X, theme::DANGER, "No connection"),
    ];
    ui.row().gap(16.).show(|ui| {
        for (icon, color, text) in states {
            ui.label(text).leading_icon(icon).color(color);
        }
        ui.icon(Icon::STAR.fill()).size(24.).color(theme::ACCENT);
    });
}
