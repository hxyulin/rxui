//! Commands, shortcuts, double clicks and context menus.
use super::*;
use crate::{Command, Key, KeyEvent, PointerButton, TestUi, Ui, Value};

#[test]
fn prevention_stops_the_next_key_step_and_forwarding() {
    struct Parent(crate::ElementRef, Command, Value<usize>);
    impl View for Parent {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.row()
                .reference(&self.0)
                .on_command(&self.1, |this, _| this.2.update(|n| *n += 1))
                .show(|_| {});
        }
    }
    struct Child(Value<usize>);
    impl View for Child {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column()
                .on_key_capture(|_, e, cx| {
                    if e.key == Key::F(1) {
                        cx.prevent_default();
                    }
                })
                .on_key(|_, e, cx| {
                    if e.key == Key::F(2) {
                        cx.prevent_default();
                    }
                })
                .show(|ui| {
                    ui.button("Focused")
                        .on_key(|this, _, _| this.0.update(|n| *n += 1))
                        .on_shortcut(Key::F(1), |this, _| this.0.update(|n| *n += 10));
                });
        }
    }
    let outer = crate::ElementRef::new();
    let commands = Value::new(0);
    let keys = Value::new(0);
    let command = Command::new("Parent").with_shortcut(Key::F(2));
    let mut t = TestUi::new(Parent(outer.clone(), command, commands.clone()), [200.; 2]);
    let child = t.open(&Entity::new(Child(keys.clone())), [200.; 2]);
    t.switch_to(child);
    t.window().outer = Some(outer);
    t.click("Focused");
    assert!(t.key(Key::F(1)));
    assert_eq!(keys.get(), 0);
    assert!(t.key(Key::F(2)));
    assert_eq!((keys.get(), commands.get()), (1, 0));
    assert!(t.window().outer_command_key(Key::F(2).into()));
    assert_eq!(commands.get(), 1);
}

struct Page {
    save: Command,
    help: Command,
    is_changed: Value<bool>,
    is_open: Value<bool>,
    seen: Vec<&'static str>,
}
fn page() -> Page {
    Page {
        save: Command::new("Save").with_shortcut(Key::Char('s').with_command()),
        help: Command::new("Help").with_shortcut(Key::F(1)),
        is_changed: Value::new(true),
        is_open: Value::new(false),
        seen: Vec::new(),
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_command(&self.save, |this, _| this.seen.push("save all"))
            .on_command(&self.help, |this, _| this.seen.push("help"))
            .show(|ui| {
                ui.row().show(|ui| {
                    ui.button("Disk").command(&self.save);
                    ui.button("Menu")
                        .on_click(|this, _| this.is_open.set(!this.is_open.get()));
                    ui.popup(&self.is_open, |_, ui| {
                        for name in ["save", "help"] {
                            ui.part(move |this: &Self, ui| {
                                let command = if name == "save" {
                                    &this.save
                                } else {
                                    &this.help
                                };
                                let key = command.shortcut().map(|k| k.to_string());
                                let run = command.clone();
                                ui.button(format_args!("{name} {}", key.unwrap_or_default()))
                                    .disabled(!command.is_enabled())
                                    .on_click(move |this, cx| {
                                        this.is_open.set(false);
                                        cx.run_command(&run);
                                    });
                            });
                        }
                    });
                });
                ui.row()
                    .on_command_when(
                        &self.save,
                        |this| this.is_changed.get(),
                        |this, _| {
                            this.seen.push("save");
                            this.is_changed.set(false);
                        },
                    )
                    .show(|ui| {
                        ui.button("Editor");
                    });
                ui.button("Other");
            });
    }
}
fn seen(t: &mut TestUi<Page>) -> Vec<&'static str> {
    t.update(|p, _| std::mem::take(&mut p.seen))
}

#[test]
fn the_focus_decides_which_element_gets_a_command() {
    let mut t = TestUi::new(page(), [500., 300.]);
    let save = Key::Char('s').with_command();
    t.click("Editor");
    assert!(t.key(save));
    assert_eq!(seen(&mut t), ["save"]);
    // It is disabled there now, and nobody else gets it.
    assert!(t.key(save));
    assert_eq!(seen(&mut t), [""; 0]);
    t.click("Other");
    assert!(t.key(save));
    assert!(t.key(Key::F(1)));
    assert_eq!(seen(&mut t), ["save all", "help"]);
    // Other modifiers are another key, and a held key counts once.
    assert!(!t.key(save.with_shift()));
    assert!(!t.key(save.with_alt()));
    assert!(!t.key(Key::Char('s')));
    assert!(t.key(KeyEvent {
        is_repeat: true,
        ..save
    }));
    assert_eq!(seen(&mut t), [""; 0]);
    // The user chose another key.
    t.read(|p| p.save.set_shortcut(Some(Key::F(2).into())));
    assert!(!t.key(save));
    assert!(t.key(Key::F(2)));
    assert_eq!(seen(&mut t), ["save all"]);
}
#[test]
fn a_button_of_a_toolbar_leaves_the_focus() {
    let mut t = TestUi::new(page(), [500., 300.]);
    t.click("Editor");
    t.settle();
    assert!(!t.find("Disk").is_disabled);
    t.click("Disk");
    assert_eq!(t.focused().unwrap().text, "Editor");
    assert_eq!(seen(&mut t), ["save"]);
    assert!(t.find("Disk").is_disabled);
    // Its state follows the condition and the focus.
    t.read(|p| p.is_changed.set(true));
    t.settle();
    assert!(!t.find("Disk").is_disabled);
    t.read(|p| p.is_changed.set(false));
    t.click("Other");
    t.settle();
    assert!(!t.find("Disk").is_disabled);
    assert!(!t.window().needs_frame());
}
#[test]
fn a_menu_runs_commands_for_the_former_focus() {
    let mut t = TestUi::new(page(), [500., 300.]);
    t.click("Editor");
    // The menu opens by a key that leaves the focus in the editor.
    t.read(|p| p.is_open.set(true));
    t.settle();
    let key = Key::Char('s').with_command();
    let save = format!("save {key}");
    assert!(!t.find(save.as_str()).is_disabled);
    t.click(save.as_str());
    assert_eq!(seen(&mut t), ["save"]);
    t.read(|p| p.is_open.set(true));
    t.settle();
    assert!(t.find(save.as_str()).is_disabled);
    t.click("help F1");
    assert_eq!(seen(&mut t), ["help"]);
}
#[test]
fn a_disabled_part_handles_no_command() {
    struct Off(Command, Vec<u8>);
    impl View for Off {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column()
                .on_command(&self.0, |this, _| this.1.push(1))
                .show(|ui| {
                    ui.column()
                        .disabled(true)
                        .on_command(&self.0, |this, _| this.1.push(2))
                        .show(|ui| {
                            ui.button("In");
                        });
                });
        }
    }
    let command = Command::new("X");
    let mut t = TestUi::new(Off(command.clone(), Vec::new()), [200., 100.]);
    assert!(t.window().run_command(&command));
    assert_eq!(t.read(|v| v.1.clone()), [1]);
}
#[test]
fn a_dialog_can_list_commands_of_the_page_behind_it() {
    struct Palette {
        command: Command,
        open: Value<Option<u8>>,
        ran: u32,
    }
    impl View for Palette {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().show(|ui| {
                ui.column()
                    .on_command(&self.command, |this, _| this.ran += 1)
                    .show(|ui| {
                        ui.button("Page");
                    });
                ui.dialog(&self.open, |this, _, ui| {
                    ui.button("Run").command(&this.command);
                });
            });
        }
    }
    let command = Command::new("Go").with_shortcut(Key::Char('g').with_command());
    let mut t = TestUi::new(
        Palette {
            command,
            open: Value::new(None),
            ran: 0,
        },
        [300., 200.],
    );
    t.click("Page");
    t.read(|p| p.open.set(Some(1)));
    t.settle();
    // Keys do not go behind a dialog.
    t.key(Key::Char('g').with_command());
    assert_eq!(t.read(|p| p.ran), 0);
    t.click("Run");
    assert_eq!(t.read(|p| p.ran), 1);
}
#[test]
fn a_shortcut_has_a_text() {
    let key = Key::Char('s').with_command().with_shift();
    let expected = if cfg!(target_os = "macos") {
        "⇧⌘S"
    } else {
        "Ctrl+Shift+S"
    };
    assert_eq!(key.to_string(), expected);
    assert_eq!(KeyEvent::from(Key::F(12)).to_string(), "F12");
}

#[derive(Default)]
struct Rows {
    names: crate::ListValue<&'static str>,
    seen: Vec<String>,
}
impl View for Rows {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_context_menu(|this, _, _| this.seen.push("menu".into()))
            .on_double_click(|this, _| this.seen.push("double".into()))
            .on_shortcut(Key::Char('d').with_command(), |this, cx| {
                this.seen
                    .push(format!("key {}", cx.modifiers().command() as u8));
            })
            .show(|ui| {
                ui.each(&self.names, |ui| {
                    ui.row()
                        .height(20.)
                        .focusable(true)
                        .on_double_click(|this, row, _| {
                            let name = format!("open {}", **row);
                            this.seen.push(name);
                        })
                        .on_context_menu(|this, row, e, _| {
                            let text = format!("menu {} {:?}", **row, e.position);
                            this.seen.push(text);
                        })
                        .on_shortcut(Key::Delete, |this, row, _| {
                            this.seen.push(format!("delete {}", **row));
                        })
                        .show(|ui| {
                            ui.text(|_, row, out| write!(out, "{}", **row));
                            ui.button("x")
                                .on_click(|this, _, cx| {
                                    let held = cx.modifiers().shift;
                                    this.seen.push(format!("x {held}"));
                                })
                                .on_context_menu(|this, _, _, _| this.seen.push("x menu".into()));
                        });
                });
                ui.label("End").width(200.);
            });
    }
}
fn rows() -> TestUi<Rows> {
    let page = Rows::default();
    page.names.push("a");
    TestUi::new(page, [300., 200.])
}
fn told(t: &mut TestUi<Rows>) -> Vec<String> {
    t.update(|p, _| std::mem::take(&mut p.seen))
}
#[test]
fn a_double_click_comes_after_both_clicks() {
    let mut t = rows();
    t.click("a");
    t.click("a");
    assert_eq!(told(&mut t), [""; 0]);
    t.double_click("a");
    assert_eq!(told(&mut t), ["open a", "double"]);
    // A button keeps it.
    t.double_click("x");
    assert_eq!(told(&mut t), ["x false", "x false"]);
}
#[test]
fn a_context_menu_belongs_to_the_closest_element() {
    let mut t = rows();
    let second = |t: &mut TestUi<Rows>, name: &str| {
        t.hover(name);
        t.window().pointer_pressed(PointerButton::Secondary);
        t.window().pointer_released(PointerButton::Secondary);
        t.settle();
    };
    let at = t.find("a").center();
    second(&mut t, "a");
    second(&mut t, "x");
    second(&mut t, "End");
    let expected = [format!("menu a {at:?}"), "x menu".into(), "menu".into()];
    assert_eq!(told(&mut t), expected);
    // By key, it is below the element with the focus.
    t.click("a");
    assert!(t.key(Key::Menu));
    assert!(t.key(Key::F(10).with_shift()));
    let expected = "menu a [0.0, 20.0]";
    assert_eq!(told(&mut t), [expected, expected]);
    if cfg!(target_os = "macos") {
        let control = crate::Modifiers {
            control: true,
            ..Default::default()
        };
        t.window().set_modifiers(control);
        t.click("x");
        assert_eq!(told(&mut t), ["x menu"]);
    }
}
#[test]
fn a_shortcut_needs_exactly_its_modifiers() {
    let mut t = rows();
    let key = Key::Char('d').with_command();
    assert!(t.key(key));
    assert_eq!(told(&mut t), ["key 1"]);
    for other in [key.with_shift(), key.with_alt(), Key::Char('d').into()] {
        assert!(!t.key(other));
    }
    t.click("a");
    assert!(t.key(Key::Delete));
    assert_eq!(told(&mut t), ["delete a"]);
    t.window().set_modifiers(Key::Tab.with_shift().modifiers);
    t.click("x");
    assert_eq!(told(&mut t), ["x true"]);
}
#[test]
fn enter_presses_the_default_button_after_a_click_on_another_one() {
    #[derive(Default)]
    struct Form {
        open: Value<Option<u8>>,
        seen: Vec<&'static str>,
    }
    impl View for Form {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.dialog(&self.open, |_, _, ui| {
                ui.button("+").on_click(|this, _| this.seen.push("+"));
                ui.button("Save")
                    .default_button()
                    .on_click(|this, _| this.seen.push("save"));
            });
        }
    }
    let form = Form::default();
    form.open.set(Some(1));
    let mut t = TestUi::new(form, [300., 200.]);
    t.click("+");
    t.key(Key::Enter);
    t.key(Key::Char(' '));
    assert_eq!(t.read(|f| f.seen.clone()), ["+", "save", "+"]);
    // From Tab, Enter presses it.
    t.key(Key::Tab);
    t.key(Key::Tab.with_shift());
    assert_eq!(t.focused().unwrap().text, "+");
    t.key(Key::Enter);
    assert_eq!(t.read(|f| f.seen.last().copied()), Some("+"));
}

struct Panes(Command, Command);
impl View for Panes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.row().on_command(&self.0, |_, _| {}).show(|ui| {
                ui.button("Left");
            });
            ui.row().on_command(&self.1, |_, _| {}).show(|ui| {
                ui.button("Run").on_click(|_, _| {});
            });
        });
    }
}
#[test]
#[cfg(debug_assertions)]
fn a_command_that_needs_a_focus_says_so() {
    let save = Command::new("Save").with_shortcut(Key::Char('s').with_command());
    let run = Command::new("Run");
    let mut t = TestUi::new(Panes(save, run.clone()), [300., 200.]);
    t.key(Key::Char('x').with_command());
    assert_eq!(t.warnings().len(), 0);
    for _ in 0..2 {
        assert!(!t.key(Key::Char('s').with_command()));
    }
    let warnings = t.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].message.contains("nothing has the focus"));
    assert!(warnings[0].place.contains("commands.rs"));
    assert!(!t.window().run_command(&run));
    assert_eq!(t.warnings().len(), 2);
}

/// The dialog is beside the outermost element, as most views write it.
struct Beside {
    save: Command,
    question: Value<Option<()>>,
    saves: u32,
}
impl View for Beside {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_command(&self.save, |this, _| this.saves += 1)
            .show(|ui| {
                ui.label("Page");
            });
        ui.dialog(&self.question, |this, (), ui| {
            ui.button("Save").command(&this.save);
            let save = this.save.clone();
            ui.button("Save and close").on_click(move |this, cx| {
                this.question.set(None);
                cx.run_command(&save);
            });
        });
    }
}
#[test]
fn a_command_of_a_dialog_reaches_the_outermost_element() {
    let mut t = TestUi::new(
        Beside {
            save: Command::new("Save"),
            question: Value::new(Some(())),
            saves: 0,
        },
        [300., 200.],
    );
    // Nothing had the focus before the dialog.
    t.click("Save");
    assert_eq!(t.read(|this| this.saves), 1);
    t.click("Save and close");
    assert_eq!(t.read(|this| this.saves), 2);
    assert_eq!(t.warnings(), []);
}

/// A bar in an inner element, and one beside an element with a popup.
struct Bars {
    close: Command,
    save: Command,
    is_inside: bool,
    bar: crate::ElementRef,
    editor: crate::ElementRef,
    input: crate::ElementRef,
    is_open: Value<bool>,
    log: Vec<&'static str>,
}
impl Bars {
    fn new(is_inside: bool) -> Self {
        Self {
            close: Command::new("Close"),
            save: Command::new("Save").with_shortcut(Key::F(2)),
            is_inside,
            bar: crate::ElementRef::new(),
            editor: crate::ElementRef::new(),
            input: crate::ElementRef::new(),
            is_open: Value::new(false),
            log: Vec::new(),
        }
    }
    fn bar(&self, ui: &mut Ui<'_, Self>) {
        ui.row()
            .accessibility_role(crate::Role::MenuBar)
            .show(|ui| {
                ui.button("File").reference(&self.bar);
            });
    }
}
impl View for Bars {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        if !self.is_inside {
            self.bar(ui);
        }
        ui.column()
            .on_command(&self.close, |this, _| this.log.push("window"))
            .on_command(&self.save, |this, _| this.log.push("save"))
            .show(|ui| {
                if self.is_inside {
                    ui.column()
                        .on_command(&self.close, |this, _| this.log.push("tab"))
                        .show(|ui| self.bar(ui));
                }
                ui.button("Editor")
                    .reference(&self.editor)
                    .on_command(&self.close, |this, _| this.log.push("editor"));
                ui.popup(&self.is_open, |this, ui| {
                    ui.button("Input").reference(&this.input);
                });
            });
    }
}
#[test]
fn the_closest_element_around_a_menu_bar_gets_its_command() {
    let mut t = TestUi::new(Bars::new(true), [300., 200.]);
    let close = t.read(|this| this.close.clone());
    t.update(|this, cx| cx.borrow_focus(&this.bar));
    t.window().run_command(&close);
    t.settle();
    assert_eq!(t.read(|this| this.log.clone()), ["tab"]);
}
#[test]
fn a_menu_bar_reaches_what_had_the_focus_before_a_popup() {
    let mut t = TestUi::new(Bars::new(false), [300., 200.]);
    let close = t.read(|this| this.close.clone());
    t.update(|this, cx| cx.focus(&this.editor));
    t.update(|this, cx| {
        this.is_open.set(true);
        cx.focus(&this.input);
    });
    t.update(|this, cx| cx.borrow_focus(&this.bar));
    t.window().run_command(&close);
    t.settle();
    assert_eq!(t.read(|this| this.log.clone()), ["editor"]);
}
#[test]
fn a_shortcut_in_a_menu_bar_gives_no_wrong_advice() {
    let mut t = TestUi::new(Bars::new(false), [300., 200.]);
    t.update(|this, cx| cx.borrow_focus(&this.bar));
    t.key(Key::F(2));
    assert_eq!(t.warnings(), []);
}
