//! A toolbar with pointer and keys, and with too little room.
use crate::controls::toolbar;
use crate::{Checked, Command, Cx, Icon, Key, Menu, MenuItem, Role, TestUi, Ui, Value, View};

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
                    move |this: &mut Self, _: &mut Cx<'_, Self>| {
                        this.log.update(|log| log.push_str(what));
                    }
                };
                bar.item(MenuItem::command(&self.copy).icon(Icon::COPY));
                bar.item(
                    MenuItem::new("Bold")
                        .checked(&self.is_bold)
                        .on_click(ui, log("bold ")),
                );
                bar.separator();
                bar.item(
                    MenuItem::new("Export")
                        .disabled(&self.locked)
                        .on_click(ui, log("export ")),
                );
                bar.menu(
                    Menu::new("View").item(MenuItem::new("Large").on_click(ui, log("large "))),
                );
                bar.content(ui.content(|this: &Self, ui| {
                    ui.text_input(&this.text)
                        .accessibility_label("Find")
                        .width(80.);
                }));
                bar.item(MenuItem::new("Print").on_click(ui, log("print ")));
                bar.item(MenuItem::new("Close").on_click(ui, log("close ")));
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

/// A toolbar whose content has another form in the menu.
struct Filters {
    size: Value<u32>,
    log: Value<String>,
}
impl View for Filters {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.add(toolbar(|bar| {
            let run = MenuItem::new("Run").icon(Icon::PLAY);
            let run = run.on_click(ui, |this, _| this.log.set("run".into()));
            bar.labeled_item(run);
            let sizes = [10, 20].map(|size| {
                let is_chosen = self.size.derive(move |now| *now == size);
                MenuItem::new(format!("{size} px"))
                    .checked(is_chosen)
                    .on_click(ui, move |this, _| this.size.set(size))
            });
            let [small, large] = sizes;
            let menu = Menu::new("Size").item(small).item(large);
            let size = ui.content(|this: &Self, ui| {
                let size = this.size.clone();
                ui.text_input_with(move |_, out| write!(out, "{}", size.get()))
                    .on_propose(|_, _, _| {})
                    .accessibility_label("Size")
                    .width(300.);
            });
            bar.content_or(size, menu);
        }));
    }
}
#[test]
fn content_can_go_into_the_menu_in_another_form() {
    let mut t = TestUi::new(
        Filters {
            size: Value::new(10),
            log: Value::default(),
        },
        [500., 200.],
    );
    // The title is beside the icon, so it needs no tooltip.
    let run = t.find((Role::Button, "Run"));
    assert!(run.rect[2] > 40., "{:?}", run.rect);
    t.click("Run");
    assert_eq!(t.read(|p| p.log.get()), "run");

    t.click((Role::TextInput, "Size"));
    t.resize([340., 200.]);
    assert!(!t.has(Role::TextInput));
    assert_eq!(focused_name(&t), "More");
    t.click((Role::Button, "More"));
    t.click((Role::MenuItem, "Size"));
    t.click((Role::MenuItem, "20 px"));
    assert_eq!(t.read(|p| p.size.get()), 20);
    t.resize([500., 200.]);
    assert_eq!(t.find(Role::TextInput).text, "20");
    assert!(!t.has((Role::Button, "More")));
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
}
fn focused_name(t: &TestUi<Filters>) -> String {
    t.focused().map_or(String::new(), |e| e.name)
}

#[test]
fn a_vertical_toolbar_uses_height_and_vertical_keys() {
    struct Tools;
    impl View for Tools {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.add(
                toolbar(|bar| {
                    bar.menu(
                        Menu::new("File").item(MenuItem::new("Import").on_click(ui, |_, _| {})),
                    );
                    for title in ["New", "Open", "Save", "Close", "Print", "Revert"] {
                        bar.item(MenuItem::new(title).on_click(ui, |_, _| {}));
                    }
                })
                .vertical(),
            )
            .width(100.)
            .fill_height();
        }
    }
    let mut t = TestUi::new(Tools, [150., 400.]);
    assert!(t.find("New").rect[1] < t.find("Open").rect[1]);
    t.key(Key::Tab);
    t.key(Key::Right);
    assert!(t.has("Import"));
    t.key(Key::Escape);
    t.key(Key::Down);
    t.key(Key::Down);
    assert_eq!(t.focused().unwrap().name, "Open");
    t.key(Key::Up);
    assert_eq!(t.focused().unwrap().name, "New");
    t.resize([150., 96.]);
    assert!(t.has((Role::Button, "More")));
    t.resize([150., 400.]);
    assert!(t.has("Revert"));
}
