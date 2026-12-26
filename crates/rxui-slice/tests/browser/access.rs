//! Views for the check of what assistive technology gets.
use rxui_slice::{
    Color, ElementRef, Entity, ListValue, Live, Role, Selection, Ui, Value, View, controls::*,
};

/// What the ready-made controls do not have.
pub struct Parts {
    pub name: Value<String>,
    pub secret: Value<String>,
    pub notes: Value<String>,
    pub saves: Value<u32>,
    pub links: Value<u32>,
    pub has_old: Value<bool>,
    pub gain: Value<f32>,
    pub is_locked: Value<bool>,
    pub asks: Value<Option<()>>,
    pub bar: Value<Option<u32>>,
    pub rows: ListValue<String>,
    pub chosen: Selection,
    pub list: ElementRef,
}
impl Parts {
    pub fn new() -> Self {
        Self {
            name: Value::new("first text".to_owned()),
            secret: Value::default(),
            notes: Value::new("one\ntwo".to_owned()),
            saves: Value::default(),
            links: Value::default(),
            has_old: Value::new(true),
            gain: Value::default(),
            is_locked: Value::default(),
            asks: Value::default(),
            bar: Value::default(),
            rows: ListValue::from_iter((0..10_000).map(|i| format!("Row {i}"))),
            chosen: Selection::new(),
            list: ElementRef::default(),
        }
    }
}
impl View for Parts {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(10.).gap(6.).show(|ui| {
            ui.label("Settings").accessibility_role(Role::Heading);
            ui.text(|_, out| {
                out.push("Read the ")?;
                out.link(1).push("manual")?;
                out.push(" first.")
            })
            .on_link(|this, _, _| this.links.update(|n| *n += 1));
            ui.button("Save")
                .tooltip("Writes the file")
                .on_click(|this, _| this.saves.update(|n| *n += 1));
            ui.text(|this, out| write!(out, "Saved {} times", this.saves.get()))
                .accessibility_live(Live::Polite);
            ui.label("Name");
            ui.text_input(&self.name).height(24.);
            ui.label("Secret");
            ui.text_input(&self.secret).height(24.).password();
            ui.label("Notes");
            ui.text_area(&self.notes);
            let volume = ui.listener(|this: &mut Self, gain, _| {
                if !this.is_locked.get() {
                    this.gain.set(gain);
                }
            });
            ui.add(
                slider(&self.gain)
                    .range(0., 10.)
                    .step(1.)
                    .on_propose(volume),
            )
            .accessibility_label("Volume");
            ui.when(
                |this| this.has_old.get(),
                |_, ui| {
                    ui.button("Old").on_click(|this, _| this.has_old.set(false));
                },
            );
            ui.button("Ask").on_click(|this, _| this.asks.set(Some(())));
            ui.canvas(|_, c| c.fill_rect([0., 0., 40., 20.], 0., Color::rgb(200, 0, 0)))
                .width(40.)
                .height(20.)
                .accessibility_label("Days")
                .accessibility_items(|this, items| {
                    for (i, name) in ["Monday", "Tuesday"].into_iter().enumerate() {
                        let i = i as u32;
                        let bar = items.add(i, Role::Button, [i as f32 * 20., 0., 20., 20.]);
                        bar.label(name).pressable();
                        bar.selected(this.bar.get() == Some(i));
                    }
                })
                .on_accessibility_press(|this, key, _| this.bar.set(Some(key)));
            ui.list(&self.rows, 20., |ui| {
                ui.row().show(|ui| {
                    ui.text(|_, row, out| out.push(row));
                });
            })
            .height(100.)
            .reference(&self.list)
            .selection(&self.chosen)
            .accessibility_label("Items");
        });
        ui.dialog(&self.asks, |_, _, ui| {
            ui.column().padding(20.).show(|ui| {
                ui.label("Really?");
                ui.button("No").on_click(|this, _| this.asks.set(None));
            });
        });
    }
}

pub struct Text(&'static str);
impl View for Text {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label(self.0);
    }
}
/// Two groups of panels.
pub struct Docks(DockState);
impl Docks {
    pub fn new() -> Self {
        let files = DockNode::tabs(["Files", "Search"]);
        let editors = DockNode::tabs(["lib.rs", "menu.rs"]);
        let dock = DockState::new(DockNode::row(SplitPosition::Pixels(200.), files, editors));
        for name in ["Files", "Search", "lib.rs", "menu.rs"] {
            let panel = DockPanel::new(name, &Entity::new(Text(name)));
            dock.add(name, panel.modified(name == "menu.rs"));
        }
        Self(dock)
    }
}
impl View for Docks {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().show(|ui| {
            ui.add(dock(&self.0));
        });
    }
}

/// As many labels as a full page, for measurements.
pub struct Many(pub Vec<Value<String>>);
impl View for Many {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            for row in self.0.chunks(25) {
                ui.row().gap(2.).show(|ui| {
                    for cell in row {
                        ui.label(cell).width(40.).height(12.);
                    }
                });
            }
        });
    }
}
