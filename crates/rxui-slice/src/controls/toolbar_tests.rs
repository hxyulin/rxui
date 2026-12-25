//! A toolbar with pointer and keys, and with too little room.
use super::toolbar;
use crate::{Checked, Command, Icon, Key, Menu, MenuItem, Role, TestUi, Ui, Value, View};

struct Page {
    log: Value<String>,
    is_bold: Value<bool>,
    locked: Value<bool>,
    text: Value<String>,
    copy: Command,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().gap(8.).show(|ui| {
            ui.add(toolbar(|bar| {
                let log = |what: &'static str| {
                    ui.listener(move |this: &mut Self, (), _| {
                        this.log.update(|log| log.push_str(what));
                    })
                };
                bar.item(MenuItem::command(&self.copy).icon(Icon::COPY));
                bar.item(
                    MenuItem::new("Bold")
                        .checked(&self.is_bold)
                        .on_click(log("bold ")),
                );
                bar.separator();
                bar.item(
                    MenuItem::new("Export")
                        .disabled(&self.locked)
                        .on_click(log("export ")),
                );
                bar.menu(Menu::new("View").item(MenuItem::new("Large").on_click(log("large "))));
                bar.content(ui.content(|this: &Self, ui| {
                    ui.text_input(&this.text)
                        .accessibility_label("Find")
                        .width(80.);
                }));
                bar.item(MenuItem::new("Print").on_click(log("print ")));
                bar.item(MenuItem::new("Close").on_click(log("close ")));
            }));
            ui.text_input(&self.text)
                .accessibility_label("Editor")
                .on_command(&self.copy, |this, _| {
                    this.log.update(|log| log.push_str("copy "));
                });
        });
    }
}
fn page(width: f32) -> TestUi<Page> {
    let page = Page {
        log: Value::default(),
        is_bold: Value::new(false),
        locked: Value::new(false),
        text: Value::default(),
        copy: Command::new("Copy").with_shortcut(Key::Char('c').with_command()),
    };
    TestUi::new(page, [width, 300.])
}
fn log(t: &TestUi<Page>) -> String {
    t.read(|p| p.log.update(std::mem::take))
}
fn buttons(t: &TestUi<Page>) -> String {
    let all = t.find_all(Role::Button).into_iter();
    all.map(|b| b.name).collect::<Vec<_>>().join(" ")
}
fn focused(t: &TestUi<Page>) -> String {
    t.focused().map_or(String::new(), |e| e.name)
}

#[test]
fn buttons_run_items_and_leave_the_focus() {
    let mut t = page(600.);
    assert_eq!(buttons(&t), "Copy Bold Export View Print Close");
    assert!(t.find((Role::Button, "Copy")).is_disabled);
    t.click((Role::TextInput, "Editor"));
    assert!(!t.find((Role::Button, "Copy")).is_disabled);
    t.click((Role::Button, "Copy"));
    t.click("Bold");
    assert_eq!(
        (log(&t), focused(&t)),
        ("copy bold ".into(), "Editor".into())
    );
    t.update(|p, _| p.is_bold.set(true));
    t.settle();
    assert_eq!(t.find((Role::Button, "Bold")).checked, Some(Checked::Yes));
    t.click("View");
    t.click("Large");
    assert_eq!((log(&t), focused(&t)), ("large ".into(), "Editor".into()));
}
#[test]
fn the_keyboard_moves_in_it_and_tab_leaves_it() {
    let mut t = page(600.);
    t.update(|p, _| p.locked.set(true));
    t.settle();
    let mut go = |key: crate::KeyEvent| {
        t.key(key);
        focused(&t)
    };
    // Nothing handles "Copy", and "Export" is disabled.
    assert_eq!(go(Key::Tab.into()), "Bold");
    assert_eq!(go(Key::Right.into()), "View");
    assert_eq!(go(Key::Right.into()), "Print");
    assert_eq!(go(Key::Home.into()), "Bold");
    // The input is a stop of its own, and the arrow keys are for its text.
    assert_eq!(go(Key::Tab.into()), "Find");
    assert_eq!(go(Key::Left.into()), "Find");
    assert_eq!(go(Key::Tab.into()), "Print");
    assert_eq!(go(Key::Right.into()), "Close");
    assert_eq!(go(Key::Tab.with_shift()), "Find");
    // It comes back to the last button, from both sides.
    assert_eq!(go(Key::Tab.into()), "Close");
    assert_eq!(go(Key::Left.into()), "Print");
    assert_eq!(go(Key::Tab.into()), "Editor");
    assert_eq!(go(Key::Tab.with_shift()), "Print");
    assert_eq!(go(Key::Home.into()), "Bold");
    assert_eq!(go(Key::Right.into()), "View");
    assert_eq!(go(Key::Down.into()), "View");
    t.key(Key::Down);
    t.key(Key::Enter);
    assert_eq!((log(&t), focused(&t)), ("large ".into(), "View".into()));
}
#[test]
fn what_does_not_fit_is_in_a_menu() {
    let mut t = page(600.);
    t.resize([300., 300.]);
    let before = buttons(&t);
    assert!(
        before.ends_with("More") && !before.contains("Close"),
        "{before}"
    );
    let more = t.find((Role::Button, "More")).rect;
    assert!(more[0] + more[2] <= 296., "{more:?}");
    t.click((Role::Button, "More"));
    t.click((Role::MenuItem, "Close"));
    assert_eq!(log(&t), "close ");
    t.resize([190., 300.]);
    // Content stays, and the menu has the order of the toolbar.
    assert!(t.has((Role::TextInput, "Find")));
    t.click((Role::Button, "More"));
    let items = t.find_all(Role::MenuItem).into_iter();
    let items: Vec<_> = items.map(|i| i.name).collect();
    assert!(
        items.ends_with(&["View", "Print", "Close"].map(String::from)),
        "{items:?}"
    );
    t.key(Key::Escape);
    t.resize([600., 300.]);
    assert_eq!(buttons(&t), "Copy Bold Export View Print Close");
}
#[test]
fn the_focus_goes_with_a_button_that_moves() {
    let mut t = page(600.);
    t.click((Role::TextInput, "Editor"));
    t.key(Key::Tab.with_shift());
    assert_eq!(focused(&t), "Close");
    t.resize([300., 300.]);
    assert_eq!(focused(&t), "More");
    t.resize([600., 300.]);
    assert_eq!(focused(&t), "Close");
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
}
