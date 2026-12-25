//! What a window shows only while the user does something: chosen rows, scroll bars, selected text,
//! a tooltip, popups, and a drag above a dock.
use super::dock::{Axis, Dock, DockArea, Layout};
use rxui_slice::{
    Align, Entity, ListValue, Movable, MultiSelection, RowSelection, ScrollBars, Selection, Ui,
    Value, View, theme,
};
use std::rc::Rc;

const NAMES: [&str; 12] = [
    "Antenna", "Battery", "Camera", "Display", "Encoder", "Filter", "Gimbal", "Heater", "Input",
    "Joystick", "Keypad", "Lamp",
];

pub struct States {
    rows: ListValue<&'static str>,
    one: Selection,
    many: MultiSelection,
    pub card: Value<bool>,
    dock: Movable,
}
struct Panel(&'static str);
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label(self.0).padding(10.);
    }
}
impl States {
    pub fn new() -> Entity<Self> {
        let rows = ListValue::new(NAMES);
        let (one, many) = (Selection::new(), MultiSelection::new());
        one.select(&rows.get(1).unwrap());
        for at in [1, 2, 4] {
            many.toggle(&rows.get(at).unwrap());
        }
        let dock = Rc::new(Dock::default());
        for name in ["Files", "Search", "Preview"] {
            dock.add(name, name, &Entity::new(Panel(name)), true);
        }
        let area = dock.add_area(Layout::split(
            Axis::Row,
            0.4,
            Layout::tabs(&["Files", "Search"]),
            Layout::tabs(&["Preview"]),
        ));
        Entity::new(Self {
            rows,
            one,
            many,
            card: Value::new(false),
            dock: Movable::new(&Entity::new(DockArea::new(&dock, area))),
        })
    }
    fn list(&self, selection: &impl RowSelection, ui: &mut Ui<'_, Self>) {
        ui.list(&self.rows, theme::ROW_HEIGHT, |ui| {
            ui.row()
                .fill_height()
                .align(Align::Center)
                .paddings([
                    theme::ROW_PADDING,
                    0.0.into(),
                    theme::ROW_PADDING,
                    0.0.into(),
                ])
                .radius(theme::RADIUS)
                .hover_background(theme::ROW_HOVER)
                .show(|ui| {
                    ui.text(|_, row, out| out.push(row));
                });
        })
        .selection(selection)
        .bars(ScrollBars::Always)
        .width(180.)
        .height(140.)
        .background(theme::SURFACE);
    }
}
impl View for States {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().padding(20.).gap(16.).show(|ui| {
            ui.label("This text is selected up to its middle")
                .selectable();
            ui.row().gap(16.).show(|ui| {
                self.list(&self.many, ui);
                self.list(&self.one, ui);
                ui.column().gap(60.).show(|ui| {
                    ui.button("Tooltip").tooltip("Saves all files");
                    ui.button("Card");
                    ui.popup(&self.card, rxui_slice::Place::default(), |_, ui| {
                        ui.label("Above the content")
                            .padding(10.)
                            .radius(theme::RADIUS)
                            .background(theme::RAISED)
                            .border(1.)
                            .border_color(theme::RAISED_BORDER)
                            .shadow(theme::POPOVER_SHADOW);
                    });
                });
            });
            ui.stack().fill_width().height(150.).show(|ui| {
                ui.movable(&self.dock);
            });
        });
    }
}
