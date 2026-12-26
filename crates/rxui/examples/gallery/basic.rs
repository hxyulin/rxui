//! The page with the small controls.
use rxui::{controls::*, *};

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Degrees,
    Radians,
    Turns,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Build,
    Test,
    Publish,
}

pub(crate) struct Basic {
    clicks: Value<u32>,
    wraps: Value<bool>,
    all: Value<Checked>,
    is_online: Value<bool>,
    unit: Value<Unit>,
    step: Value<Step>,
    gain: Value<f32>,
    size: Value<f64>,
    name: Value<String>,
    mistake: Derived<Option<&'static str>>,
    secret: Value<String>,
    notes: Value<String>,
    city: Value<String>,
    cities: ListValue<&'static str>,
    is_open: Value<bool>,
    has_popup: Value<bool>,
    has_menu: Value<bool>,
    question: Value<Option<()>>,
    messages: ListValue<Toast>,
}

impl Basic {
    pub fn new() -> Self {
        let name = Value::new(String::new());
        let mistake = name.derive(|name: &String| (name == "ada").then_some("The name is taken"));
        Self {
            clicks: Value::new(0),
            wraps: Value::new(true),
            all: Value::new(Checked::Mixed),
            is_online: Value::new(true),
            unit: Value::new(Unit::Degrees),
            step: Value::new(Step::Build),
            gain: Value::new(0.6),
            size: Value::new(12.5),
            name,
            mistake,
            secret: Value::new("secret".into()),
            notes: Value::new("Several lines\nof text".into()),
            city: Value::default(),
            cities: ListValue::from(["Amsterdam", "Berlin", "Bern", "Hannover", "Vancouver"]),
            is_open: Value::new(true),
            has_popup: Value::new(false),
            has_menu: Value::new(false),
            question: Value::new(None),
            messages: ListValue::new(),
        }
    }
    fn buttons(&self, ui: &mut Ui<'_, Self>) {
        let count = |this: &mut Self, _: &mut Cx<'_, Self>| this.clicks.update(|n| *n += 1);
        ui.wrap().gap(8.).show(|ui| {
            ui.button("Save")
                .leading_icon(Icon::SAVE)
                .primary()
                .on_click(count);
            ui.button("Open").on_click(count);
            ui.button("Cancel").quiet().on_click(count);
            ui.button("Delete").danger().on_click(count);
            ui.button("Disabled").disabled(true);
        });
        ui.row().gap(8.).align(Align::Center).show(|ui| {
            ui.button("Download")
                .leading_icon(Icon::DOWNLOAD)
                .on_click(count);
            ui.icon_button(Icon::REFRESH_CW, "Refresh")
                .tooltip("Refresh")
                .on_click(count);
            ui.text(|this, out| write!(out, "{} clicks", this.clicks.get()))
                .tabular()
                .color(theme::TEXT_MUTED);
        });
    }
    fn choices(&self, ui: &mut Ui<'_, Self>) {
        ui.row().gap(20.).show(|ui| {
            ui.add(checkbox(&self.wraps, "Wrap lines"));
            ui.add(checkbox(&self.all, "All files"));
            ui.add(switch(&self.is_online, "Online"));
            ui.add(switch(&self.is_online, "Disabled")).disabled(true);
        });
        let unit = radio(&self.unit)
            .option(Unit::Degrees, "Degrees")
            .option(Unit::Radians, "Radians")
            .option(Unit::Turns, "Turns");
        ui.add(unit.in_row()).accessibility_label("Unit");
        ui.row().show(|ui| {
            let step = segmented(&self.step)
                .option(Step::Build, "Build")
                .option(Step::Test, "Test")
                .option(Step::Publish, "Publish")
                .disable(Step::Publish);
            ui.add(step).accessibility_label("Step");
        });
    }
    fn numbers(&self, ui: &mut Ui<'_, Self>) {
        ui.row().gap(12.).align(Align::Center).show(|ui| {
            ui.add(slider(&self.gain).step(0.01))
                .fill_width()
                .accessibility_label("Gain");
            ui.text(|this, out| write!(out, "{:.0} %", this.gain.get() * 100.))
                .width(40.)
                .text_align(Align::End)
                .tabular();
        });
        ui.row().gap(12.).align(Align::Center).show(|ui| {
            ui.add(progress(&self.gain))
                .fill_width()
                .accessibility_label("Upload");
            ui.add(spinner()).accessibility_label("Upload runs");
        });
        field("Font size").beside(80.).show(ui, |ui| {
            ui.add(number_field(&self.size).range(6., 72.).step(0.5));
        });
    }
    fn fields(&self, ui: &mut Ui<'_, Self>) {
        let name = field("User name").error(&self.mistake);
        name.help("“ada” is taken").show(ui, |ui| {
            ui.text_input(&self.name).placeholder("Name");
        });
        field("Password").show(ui, |ui| {
            ui.text_input(&self.secret).password();
        });
        ui.grid(2).gap(12.).show(|ui| {
            field("Unit")
                .show(ui, |ui| {
                    let unit = select(&self.unit)
                        .option(Unit::Degrees, "Degrees")
                        .option(Unit::Radians, "Radians")
                        .option(Unit::Turns, "Turns");
                    ui.add(unit).fill_width();
                })
                .fill_width();
            field("City")
                .show(ui, |ui| {
                    let city = combobox(&self.cities, |city| (*city).to_owned());
                    ui.add(city.value(&self.city).placeholder("Search"))
                        .fill_width();
                })
                .fill_width();
        });
        field("Notes").show(ui, |ui| {
            ui.text_area(&self.notes).min_lines(2).max_lines(4);
        });
    }
    fn messages(&self, ui: &mut Ui<'_, Self>) {
        let failed = callout(Tone::Danger, "The disk is full.")
            .title("Not saved")
            .action("Try again", ui, |_, _| {});
        ui.add(failed);
        ui.add(callout(Tone::Warning, "Two files are large"));
        ui.add(callout(Tone::Success, "All tests passed"));
        ui.add(callout(Tone::Accent, "An update is available"));
    }
    fn popups(&self, ui: &mut Ui<'_, Self>) {
        ui.wrap().gap(8.).show(|ui| {
            ui.button("Menu")
                .trailing_icon(Icon::CHEVRON_DOWN)
                .on_click(|this, _| this.has_menu.set(true));
            let online = self.is_online.clone();
            let recent = Menu::new("Open recent")
                .item(MenuItem::new("notes.txt"))
                .item(MenuItem::new("plan.txt"));
            let items = Menu::new("More")
                .item(
                    MenuItem::new("Copy")
                        .icon(Icon::COPY)
                        .on_click(ui, |_, cx| {
                            cx.write_clipboard("Gallery");
                        }),
                )
                .item(
                    MenuItem::new("Online")
                        .checked(&self.is_online)
                        .on_click(ui, move |_, _| online.toggle()),
                )
                .submenu(recent)
                .separator()
                .item(MenuItem::new("Paste").disabled(true));
            ui.add(menu(&self.has_menu, &items));

            ui.button("Popup")
                .on_click(|this, _| this.has_popup.set(true));
            ui.popup(&self.has_popup, |_, ui| {
                ui.column().raised().padding(12.).show(|ui| {
                    ui.label("Escape or a press outside closes it");
                });
            });

            ui.button("Hover card");
            ui.hover_card(|_, ui| {
                ui.column().raised().padding(12.).show(|ui| {
                    ui.label("Shown while the pointer is here");
                });
            });

            ui.button("Toast").on_click(|this, cx| {
                let toast = Toast::new("Moved to the trash").action("Undo", cx, |_, _| {});
                this.messages.push(toast);
            });

            ui.button("Empty the list…")
                .on_click(|this, _| this.question.set(Some(())));
        });
        ui.dialog(&self.question, |_, (), ui| {
            ui.column()
                .raised()
                .width(320.)
                .padding(20.)
                .gap(12.)
                .show(|ui| {
                    ui.label("Empty the list?").text_role(TextRole::Heading);
                    ui.label("This removes every name from the list.").wrap();
                    ui.add(
                        dialog_buttons(ui)
                            .cancel(|ui| {
                                ui.button("Cancel")
                                    .on_click(|this, _| this.question.set(None));
                            })
                            .affirmative(|ui| {
                                ui.button("Empty").danger().on_click(|this, _| {
                                    this.question.set(None);
                                    let done = Toast::new("The list is empty").tone(Tone::Success);
                                    this.messages.push(done);
                                });
                            }),
                    );
                });
        })
        .backdrop(theme::SCRIM);
        ui.add(toasts(&self.messages));
    }
}

/// A heading with the controls of one kind.
fn section<V: 'static>(ui: &mut Ui<'_, V>, title: &str, show: impl FnOnce(&mut Ui<'_, V>)) {
    ui.column().gap(12.).show(|ui| {
        ui.label(title).text_role(TextRole::Subheading);
        show(ui);
    });
}

impl View for Basic {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.sized(|this, [width, _], ui| {
            let columns = if width < 960. { 1 } else { 2 };
            ui.scroll().fill().show(|ui| {
                ui.grid(columns).padding(20.).gap(20.).show(|ui| {
                    panel(ui, |ui| {
                        section(ui, "Buttons", |ui| this.buttons(ui));
                        ui.divider();
                        section(ui, "Choices", |ui| this.choices(ui));
                        ui.divider();
                        section(ui, "Numbers", |ui| this.numbers(ui));
                        ui.divider();
                        section(ui, "Menus and dialogs", |ui| this.popups(ui));
                        ui.column().gap(8.).show(|ui| {
                            ui.add(disclosure(&this.is_open, "Background activity"));
                            ui.when(
                                |this| this.is_open.get(),
                                |_, ui| {
                                    ui.add(indeterminate_progress())
                                        .fill_width()
                                        .margin_left(24.)
                                        .accessibility_label("Loading");
                                },
                            );
                        });
                    });
                    panel(ui, |ui| {
                        section(ui, "Fields", |ui| this.fields(ui));
                        ui.divider();
                        section(ui, "Messages", |ui| this.messages(ui));
                    });
                });
            });
        });
    }
}

fn panel(ui: &mut Ui<'_, Basic>, show: impl FnOnce(&mut Ui<'_, Basic>)) {
    ui.column()
        .fill_width()
        .gap(16.)
        .padding(20.)
        .background(theme::SURFACE)
        .radius(theme::RADIUS_LARGE)
        .border(1.)
        .border_color(theme::DIVIDER)
        .show(show);
}
