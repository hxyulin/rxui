//! A dialog that changes a copy of the settings, and keeps it only with "Save".
use rxui::{
    controls::{DialogButtonRole, checkbox, dialog_buttons},
    *,
};

#[derive(Clone, Debug, PartialEq)]
struct Settings {
    name: String,
    size: i32,
    wraps: bool,
}

/// What the dialog edits.
struct Draft {
    name: Value<String>,
    size: Value<i32>,
    wraps: Value<bool>,
}

struct Page {
    settings: Value<Settings>,
    draft: Value<Option<Entity<Draft>>>,
}

impl Page {
    fn new() -> Self {
        let settings = Settings {
            name: "Untitled".into(),
            size: 13,
            wraps: true,
        };
        Self {
            settings: Value::new(settings),
            draft: Value::new(None),
        }
    }
    fn open(&mut self) {
        let draft = self.settings.with(|now| Draft {
            name: Value::new(now.name.clone()),
            size: Value::new(now.size),
            wraps: Value::new(now.wraps),
        });
        self.draft.set(Some(Entity::new(draft)));
    }
    fn save(&mut self) {
        if let Some(draft) = self.draft.get() {
            self.settings.set(draft.read(|draft| Settings {
                name: draft.name.get(),
                size: draft.size.get(),
                wraps: draft.wraps.get(),
            }));
        }
        self.draft.set(None);
    }
}

impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .padding(16.)
            .gap(8.)
            .align(Align::Start)
            .show(|ui| {
                ui.text(|this, out| {
                    this.settings
                        .with(|now| write!(out, "{} at {} points", now.name, now.size))
                });
                ui.button("Settings…").on_click(|this, _| this.open());
            });
        ui.dialog(&self.draft, |_, draft, ui| {
            ui.column()
                .raised()
                .width(320.)
                .padding(20.)
                .gap(16.)
                .show(|ui| {
                    ui.label("Settings").text_role(TextRole::Heading);
                    ui.view(draft);
                    dialog_buttons().show(ui, |ui, role| match role {
                        DialogButtonRole::Affirmative => {
                            ui.button("Save")
                                .primary()
                                .default_button()
                                .on_click(|this, _| this.save());
                        }
                        DialogButtonRole::Alternative => {}
                        DialogButtonRole::Cancel => {
                            ui.button("Cancel").on_click(|this, _| this.draft.set(None));
                        }
                    });
                });
        })
        .backdrop(theme::SCRIM);
    }
}

impl View for Draft {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().gap(12.).show(|ui| {
            ui.text_input(&self.name).placeholder("Name");
            ui.add(stepper(&self.size, "Font size", [8, 40]));
            ui.add(checkbox(&self.wraps, "Wrap long lines"));
        });
    }
}

/// A number with two buttons, as an example of an own control.
struct Stepper {
    value: Binding<i32>,
    name: Text,
    range: [i32; 2],
}

fn stepper(value: impl Into<Binding<i32>>, name: impl Into<Text>, range: [i32; 2]) -> Stepper {
    Stepper {
        value: value.into(),
        name: name.into(),
        range,
    }
}

impl Stepper {
    fn step(&self, by: i32) {
        let [least, most] = self.range;
        self.value
            .propose((self.value.get() + by).clamp(least, most));
    }
}

impl<V: 'static> Control<V> for Stepper {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            ui.row().gap(8.).align(Align::Center).show(|ui| {
                ui.label(&this.name).fill_width();
                ui.icon_button(Icon::MINUS, "Less")
                    .on_click(|this, _| this.step(-1));
                ui.text(|this, out| write!(out, "{}", this.value.get()))
                    .tabular();
                ui.icon_button(Icon::PLUS, "More")
                    .on_click(|this, _| this.step(1));
            });
        });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.settings").run(|cx| {
        cx.open_window(
            WindowOptions::new("Settings").size([480., 360.]),
            &Entity::new(Page::new()),
        );
    })
}

#[test]
fn only_save_keeps_the_changes() {
    let mut t = TestUi::new(Page::new(), [480., 360.]);
    t.click("Settings…");
    t.click((Role::Button, "More"));
    t.click((Role::CheckBox, "Wrap long lines"));
    t.click("Cancel");
    assert_eq!(t.read(|this| this.settings.get().size), 13);
    t.click("Settings…");
    assert_eq!(t.find(Role::CheckBox).checked, Some(Checked::Yes));
    t.click((Role::Button, "More"));
    // The click does not take Enter from the default button.
    t.key(Key::Enter);
    assert!(!t.has(Role::Dialog));
    t.find("Untitled at 14 points");
    assert_eq!(t.warnings(), []);
}
