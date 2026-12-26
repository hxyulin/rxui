//! Five things that VoiceOver says.
use super::{Check, Checks, check, here};
use rxui::{
    Align, Binding, Control, Entity, Icon, ListValue, Role, Selection, Ui, Value, View, theme,
};

/// A box with a mark and a text, as an application writes a control of its own.
struct Checkbox {
    on: Binding<bool>,
    label: &'static str,
}
impl<V: 'static> Control<V> for Checkbox {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            ui.row()
                .control_height()
                .gap(8.)
                .align(Align::Center)
                .pressable()
                .on_click(|this, _| this.on.propose(!this.on.get()))
                .accessibility_role(Role::CheckBox)
                .accessibility_label(this.label)
                .bind_accessibility_checked(|this| this.on.get())
                .show(|ui| {
                    ui.stack()
                        .width(18.)
                        .height(18.)
                        .radius(theme::RADIUS_SMALL)
                        .border(1.)
                        .border_color(theme::BORDER)
                        .bind_background(|this| match this.on.get() {
                            true => theme::ACCENT,
                            false => theme::INPUT,
                        })
                        .show(|ui| {
                            ui.icon(Icon::CHECK)
                                .size(14.)
                                .align_self(Align::Center, Align::Center)
                                .bind_color(|this| match this.on.get() {
                                    true => theme::ACCENT_TEXT,
                                    false => rxui::Color::NONE,
                                });
                        });
                    ui.label(this.label);
                });
        });
    }
}

pub struct Voice {
    message: Value<String>,
    wraps: Value<bool>,
    name: Value<String>,
    cities: ListValue<&'static str>,
    city: Selection,
    saves: u32,
    on: Check,
    button: Check,
    checkbox: Check,
    input: Check,
    list: Check,
    off: Check,
}
impl Voice {
    pub fn new(checks: &Checks) -> Entity<Self> {
        let page = Self {
            message: Value::default(),
            wraps: Value::new(false),
            name: Value::default(),
            cities: ListValue::from(["Bergen", "Lisbon", "Osaka", "Quito"]),
            city: Selection::new(),
            saves: 0,
            on: checks.judged(
                "on",
                here(
                    "Press Cmd+F5, or fn+Cmd+F5. VoiceOver speaks. Tab goes to the next control, and VoiceOver says the words beside it.",
                    "Press Ctrl+Windows+Enter. The Narrator speaks. Tab goes to the next control, and the Narrator says the words beside it.",
                ),
            ),
            button: checks.seen(
                "button",
                here(
                    "Tab to “Save” and press Space. VoiceOver reads the message that appears.",
                    "Tab to “Save” and press Space. The Narrator reads the message that appears.",
                ),
            ),
            checkbox: checks.seen(
                "checkbox",
                here(
                    "Tab to the checkbox and press Space. VoiceOver says that it is on.",
                    "Tab to the checkbox and press Space. The Narrator says that it is on.",
                ),
            ),
            input: checks.seen(
                "input",
                here(
                    "Tab to the input and write a letter. VoiceOver says it.",
                    "Tab to the input and write a letter. The Narrator says it.",
                ),
            ),
            list: checks.seen(
                "list",
                here(
                    "Tab to the list and press Down a few times. VoiceOver reads each city.",
                    "Tab to the list and press Down a few times. The Narrator reads each city.",
                ),
            ),
            off: checks.judged(
                "off",
                here(
                    "Press Cmd+F5 again. VoiceOver is off.",
                    "Press Ctrl+Windows+Enter again. The Narrator is off.",
                ),
            ),
        };
        let (wraps, name, city) = (page.wraps.clone(), page.name.clone(), page.city.clone());
        let city = rxui::derive(move || city.get());
        let page = Entity::new(page);
        page.update(|_, cx| {
            cx.on_change(&wraps, |this: &mut Self, _, _| {
                this.checkbox.see("the checkbox changed");
            });
            cx.on_change(&name, |this: &mut Self, _, _| {
                this.input.see("a letter came")
            });
            cx.on_change(&city, |this: &mut Self, _, _| {
                this.list.see("a row was chosen")
            });
        });
        page
    }
    pub fn checks(&self) -> Vec<Check> {
        [
            &self.on,
            &self.button,
            &self.checkbox,
            &self.input,
            &self.list,
            &self.off,
        ]
        .map(Check::clone)
        .to_vec()
    }
    fn save(&mut self) {
        self.saves += 1;
        self.message.set(match self.saves {
            1 => "Saved one file".into(),
            n => format!("Saved {n} files"),
        });
        self.button.see("the button was pressed");
    }
}
/// A control, and beside it what VoiceOver should say. VoiceOver leaves that text out.
fn line(ui: &mut Ui<'_, Voice>, words: &str, control: impl FnOnce(&mut Ui<'_, Voice>)) {
    ui.row()
        .fill_width()
        .gap(20.)
        .align(Align::Center)
        .show(|ui| {
            ui.stack().width(220.).show(control);
            ui.label(words)
                .color(theme::TEXT_MUTED)
                .accessibility_hidden(true)
                .wrap()
                .fill_width();
        });
}
impl View for Voice {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().gap(18.).show(|ui| {
            line(ui, "“Save, button”", |ui| {
                ui.button("Save").on_click(|this, _| this.save());
            });
            line(ui, "The message, without a key", |ui| {
                check::live_text(ui, &self.message);
            });
            line(ui, "“Wrap lines, unticked, tick box”", |ui| {
                ui.add(Checkbox {
                    on: (&self.wraps).into(),
                    label: "Wrap lines",
                });
            });
            line(ui, "“Your name, edit text”", |ui| {
                ui.text_input(&self.name)
                    .accessibility_label("Your name")
                    .placeholder("Your name")
                    .fill_width();
            });
            line(ui, "“Cities”, and then the name of each row", |ui| {
                ui.list(&self.cities, theme::ROW_HEIGHT, |ui| {
                    ui.row()
                        .fill_width()
                        .padding_x(8.)
                        .padding_y(3.)
                        .show(|ui| {
                            ui.text(|_, city, out| out.push(city));
                        });
                })
                .selection(&self.city)
                .accessibility_label("Cities")
                .fill_width()
                .height(100.)
                .border(1.)
                .border_color(theme::DIVIDER);
            });
        });
    }
}
