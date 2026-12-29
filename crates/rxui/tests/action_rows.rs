//! Custom action rows in a menu or toolbar.
use rxui::{Key, KeyEvent, Role, TestUi, Ui, Value, View};

#[derive(Default)]
struct Menu {
    calls: Value<String>,
    locked: Value<bool>,
    removed: Value<bool>,
}

impl View for Menu {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.button("Before");
            ui.column()
                .roving_focus()
                .accessibility_role(Role::Menu)
                .accessibility_label("Capture")
                .show(|ui| {
                    ui.row_button("Record")
                        .accessibility_role(Role::MenuItem)
                        .on_click(|this, _| this.calls.update(|calls| calls.push('R')))
                        .show(|ui| {
                            ui.label("Record");
                            ui.spacer();
                            ui.label("Ctrl+R");
                        });
                    ui.row_button("Locked")
                        .disabled(true)
                        .on_click(|_, _| panic!("disabled"))
                        .show(|ui| {
                            ui.label("Unavailable");
                        });
                    ui.when(
                        |this| !this.removed.get(),
                        |this, ui| {
                            ui.row_button("Export")
                                .disabled(&this.locked)
                                .on_click(|this, _| this.calls.update(|calls| calls.push('E')))
                                .show(|ui| {
                                    ui.label("Export data");
                                });
                        },
                    );
                    ui.button("Mouse only").tab_stop(false);
                    ui.button("Reset");
                });
            ui.button("After");
        });
    }
}

fn back() -> KeyEvent {
    let mut event = KeyEvent::from(Key::Tab);
    event.modifiers.shift = true;
    event
}

#[test]
fn roving_actions_keep_one_tab_stop_and_activate_by_name_or_detail() {
    let mut t = TestUi::new(Menu::default(), [320., 280.]);
    assert!(t.find((Role::Button, "Locked")).is_disabled);
    t.click("Unavailable");
    t.click("Ctrl+R");
    assert_eq!(t.focused().unwrap().role, Role::MenuItem);
    assert_eq!(t.focused().unwrap().name, "Record");
    assert!(t.key(Key::Enter));
    assert!(t.key(Key::Char(' ')));
    assert_eq!(t.read(|this| this.calls.get()), "RRR");
    assert!(t.key(Key::Down));
    assert_eq!(t.focused().unwrap().name, "Export");
    t.key(Key::Enter);
    assert_eq!(t.read(|this| this.calls.get()), "RRRE");
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().name, "After");
    t.key(back());
    assert_eq!(t.focused().unwrap().name, "Export");
    t.key(back());
    assert_eq!(t.focused().unwrap().name, "Before");
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().name, "Export");
    t.key(Key::Down);
    assert_eq!(t.focused().unwrap().name, "Reset");
    t.key(Key::Down);
    assert_eq!(t.focused().unwrap().name, "Record");
    t.key(Key::Up);
    assert_eq!(t.focused().unwrap().name, "Reset");
    t.key(Key::Home);
    assert_eq!(t.focused().unwrap().name, "Record");
    t.key(Key::End);
    assert_eq!(t.focused().unwrap().name, "Reset");
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
}

#[test]
fn a_disabled_or_unmounted_button_does_not_trap_focus() {
    let mut t = TestUi::new(Menu::default(), [320., 280.]);
    t.click("Export data");
    t.update(|this, _| this.locked.set(true));
    t.key(Key::Enter);
    assert_eq!(t.read(|this| this.calls.get()), "E");
    t.key(Key::Down);
    assert_eq!(t.focused().unwrap().name, "Reset");
    t.update(|this, _| this.locked.set(false));
    t.key(Key::Up);
    assert_eq!(t.focused().unwrap().name, "Export");
    t.key(Key::Tab);
    t.update(|this, _| this.removed.set(true));
    t.key(back());
    assert_eq!(t.focused().unwrap().name, "Record");
}

#[test]
fn a_row_keeps_modified_shortcuts_input_keys_and_button_listeners() {
    struct Bar(Value<String>);
    impl View for Bar {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.row().roving_focus().show(|ui| {
                ui.button("A").on_key(|_, e, cx| {
                    if e.key == Key::Right {
                        cx.prevent_default();
                    }
                });
                ui.button("B");
                ui.text_input(&self.0).accessibility_label("Find");
            });
        }
    }
    let mut t = TestUi::new(Bar(Value::default()), [320., 180.]);
    t.key(Key::Tab);
    t.key(Key::Right);
    t.key(Key::Down);
    let mut modified = KeyEvent::from(Key::Left);
    modified.modifiers.alt = true;
    t.key(modified);
    assert_eq!(t.focused().unwrap().name, "A");
    t.key(Key::Left);
    assert_eq!(t.focused().unwrap().name, "B");
    t.key(Key::Tab);
    t.write("ab");
    t.key(Key::Left);
    t.write("x");
    assert_eq!(t.read(|bar| bar.0.get()), "axb");
    t.key(back());
    assert_eq!(t.focused().unwrap().name, "B");
}

#[cfg(feature = "accessibility")]
#[test]
fn assistive_focus_updates_the_group_tab_stop() {
    use rxui::SemanticAction;
    let mut t = TestUi::new(Menu::default(), [320., 280.]);
    assert!(t.semantic_action((Role::Button, "Export"), SemanticAction::Focus));
    assert!(t.semantic_action((Role::Button, "Export"), SemanticAction::Activate));
    assert_eq!(t.read(|this| this.calls.get()), "E");
    assert!(!t.semantic_action((Role::Button, "Locked"), SemanticAction::Activate));
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().name, "After");
    t.key(back());
    assert_eq!(t.focused().unwrap().name, "Export");
}
