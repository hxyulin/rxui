//! The menu bar in the window, with pointer and keys.
use crate::controls::menu_bar;
use crate::{
    Command, Cx, Key, KeyCode, Menu, MenuBar, MenuItem, RawKeyEvent, Role, TestUi, Ui, Value, View,
    WindowEvent,
};

struct Page {
    log: Value<String>,
    text: Value<String>,
    save: Command,
    /// With the shortcut Alt+H.
    hide: Command,
}
/// What a click on an item writes.
fn write(what: &'static str) -> impl Fn(&mut Page, &mut Cx<'_, Page>) + 'static {
    move |this, _| this.log.update(|log| log.push_str(what))
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(|this, cx| {
            let recent =
                Menu::new("Recent").item(MenuItem::new("Alpha").on_click(cx, write("alpha ")));
            let file = Menu::new("File")
                .item(MenuItem::new("New").on_click(cx, write("new ")))
                .submenu(recent)
                .item(MenuItem::command(&this.save));
            let go = Menu::new("Go").item(MenuItem::new("Back").on_click(cx, write("back ")));
            let help =
                Menu::new("Help").item(MenuItem::command(&this.hide).on_click(cx, write("hide ")));
            let bar = MenuBar::new()
                .app_item(MenuItem::new("Settings…").on_click(cx, write("settings ")));
            cx.set_menus(bar.menu(file).menu(go).menu(help));
        });
        ui.column().show(|ui| {
            ui.add(menu_bar());
            // Only the elements around the input know the command.
            ui.column()
                .on_command(&self.save, |this, _| {
                    this.log.update(|log| log.push_str("save "))
                })
                .show(|ui| {
                    ui.text_input(&self.text).accessibility_label("Text");
                });
            ui.button("Other");
        });
    }
}
fn page() -> TestUi<Page> {
    let mut t = TestUi::new(
        Page {
            log: Value::default(),
            text: Value::default(),
            save: Command::new("Save"),
            hide: Command::new("Hide").with_shortcut(Key::Char('h').with_alt()),
        },
        [500., 400.],
    );
    t.click((Role::TextInput, "Text"));
    t
}
fn alt(t: &mut TestUi<Page>, is_down: bool) {
    t.raw_key(match is_down {
        true => RawKeyEvent::press(KeyCode::AltLeft),
        false => RawKeyEvent::release(KeyCode::AltLeft),
    });
}
fn tap_alt(t: &mut TestUi<Page>) {
    alt(t, true);
    alt(t, false);
}
fn title(name: &str) -> (Role, &str) {
    (Role::MenuItem, name)
}
fn has_focus(t: &TestUi<Page>, name: &str) -> bool {
    t.focused().is_some_and(|e| e.name == name)
}
fn log(t: &TestUi<Page>) -> String {
    t.read(|page| page.log.get())
}

#[test]
fn a_click_opens_a_menu_and_the_pointer_goes_to_the_next() {
    let mut t = page();
    assert_eq!(t.find(Role::MenuBar).role, Role::MenuBar);
    t.click(title("File"));
    assert!(t.has("New"));
    assert_eq!(t.find(title("File")).expanded, Some(true));
    t.hover(title("Go"));
    assert!(!t.has("New"));
    t.click("Back");
    assert_eq!(log(&t), "back ");
    assert!(!t.has("Back"));
    assert!(has_focus(&t, "Text"));
    // A second click closes, and so does a press beside it.
    t.click(title("File"));
    t.click(title("File"));
    assert!(!t.has("New"));
    t.click(title("File"));
    t.click_at([450., 350.]);
    assert!(!t.has("New"));
    // The pointer alone opens nothing.
    t.hover(title("Go"));
    assert!(!t.has("Back"));
}
#[test]
fn a_command_goes_to_the_element_that_had_the_focus() {
    let mut t = page();
    t.click(title("File"));
    t.click("Save");
    assert_eq!(log(&t), "save ");
    // The same with keys only.
    t.key(Key::F(10));
    assert!(has_focus(&t, "File"));
    for key in [
        Key::Right,
        Key::Left,
        Key::Enter,
        Key::Down,
        Key::Down,
        Key::Enter,
    ] {
        t.key(key);
    }
    assert_eq!(log(&t), "save save ");
    assert!(has_focus(&t, "Text"));
}
#[test]
fn alt_alone_goes_to_the_bar_and_back() {
    let mut t = page();
    tap_alt(&mut t);
    assert!(has_focus(&t, "File"));
    tap_alt(&mut t);
    assert!(has_focus(&t, "Text"));
    tap_alt(&mut t);
    t.key(Key::Left);
    assert!(has_focus(&t, "Help"));
    t.key(Key::Escape);
    assert!(has_focus(&t, "Text"));
    // From an open menu, it closes everything.
    tap_alt(&mut t);
    t.key(Key::Down);
    assert!(t.has("New"));
    tap_alt(&mut t);
    assert!(!t.has("New"));
    assert!(has_focus(&t, "Text"));
    // A press while Alt is down means something else.
    alt(&mut t, true);
    t.click_at([450., 350.]);
    alt(&mut t, false);
    assert!(!has_focus(&t, "File"));
}
#[test]
fn a_window_without_the_focus_leaves_the_bar() {
    let mut t = page();
    tap_alt(&mut t);
    t.window_event(WindowEvent::Focus(false));
    assert!(has_focus(&t, "Text"));
    t.window_event(WindowEvent::Focus(true));
    // The system took the release of Alt, as with Alt+Tab.
    alt(&mut t, true);
    t.window_event(WindowEvent::Focus(false));
    alt(&mut t, false);
    assert!(has_focus(&t, "Text"));
}
#[test]
fn arrows_go_through_all_menus() {
    let mut t = page();
    t.click("Other");
    t.key(Key::Char('f').with_alt());
    assert!(t.has("New"));
    // Into the submenu and back, and then to the neighbors.
    t.key(Key::Down);
    t.key(Key::Right);
    assert!(t.has("Alpha"));
    t.key(Key::Left);
    assert!(t.has("New") && !t.has("Alpha"));
    t.key(Key::Left);
    assert!(t.has("Hide"));
    t.key(Key::Right);
    assert!(t.has("New"));
    // From a submenu, Right goes to the next menu.
    t.key(Key::Down);
    t.key(Key::Right);
    t.key(Key::Right);
    assert!(t.has("Back") && !t.has("New"));
    t.key(Key::Enter);
    assert_eq!(log(&t), "back ");
    assert!(has_focus(&t, "Other"));
}
#[test]
fn letters_open_menus_after_the_shortcuts() {
    let mut t = page();
    // On a Mac, Option writes characters into an input.
    t.click("Other");
    assert!(t.key(Key::Char('g').with_alt()));
    assert!(t.has("Back"));
    // From one menu to another.
    t.key(Key::Char('f').with_alt());
    assert!(t.has("New") && !t.has("Back"));
    t.key(Key::Escape);
    assert!(!t.has("New"));
    // The application has this key.
    t.key(Key::Char('h').with_alt());
    assert_eq!(log(&t), "hide ");
    assert!(!t.has("Hide"));
    assert!(!t.key(Key::Char('x').with_alt()));
    // In the bar, a letter needs no Alt.
    t.key(Key::F(10));
    t.key(Key::Char('h'));
    assert!(t.has("Hide"));
}
#[test]
fn desktop_window_actions_use_the_window_that_owns_the_bar() {
    let mut t = page();
    let other = t.open(&t.view().clone(), [500., 400.]);
    let here = t.current();
    let handle = t.window().handle();
    t.update(|_, cx| cx.set_menus(MenuBar::standard()));
    t.click("Other");
    t.key(Key::Char('w').with_alt());
    assert!(t.has(title("Minimize")));
    t.key(Key::Down);
    t.key(Key::Enter);
    assert!(handle.is_maximized());
    assert!(!t.has(Role::Menu));
    assert!(has_focus(&t, "Other"));
    t.click(title("Window"));
    t.click(title("Zoom"));
    assert!(!handle.is_maximized());
    t.click(title("Window"));
    t.click(title("Minimize"));
    assert!(t.requested().is_minimized);
    t.switch_to(other);
    assert!(!t.requested().is_minimized);
    assert!(!t.window().handle().is_maximized());
    handle.focus();
    t.settle();
    t.switch_to(here);
    assert!(!t.requested().is_minimized);
    t.close(here);
    handle.minimize();
    handle.toggle_maximized();
    t.settle();
    assert!(!t.requested().is_minimized);
    assert!(!t.window().handle().is_maximized());
}

#[test]
fn items_of_the_application_are_in_the_first_menu() {
    let mut t = page();
    t.click(title("File"));
    t.click("Settings…");
    assert_eq!(log(&t), "settings ");
}
#[test]
fn tab_does_not_stop_at_the_bar() {
    let mut t = page();
    t.key(Key::Tab);
    assert!(has_focus(&t, "Other"));
    t.key(Key::Tab);
    assert!(has_focus(&t, "Text"));
    assert!(t.unnamed().is_empty());
}
#[test]
fn new_menus_replace_the_old_ones() {
    let mut t = page();
    t.update(|_, cx| cx.set_menus(MenuBar::standard()));
    assert!(!t.has("File") && t.has("Edit") && t.has("Window"));
    t.update(|_, cx| cx.set_menus(MenuBar::new()));
    assert!(!t.has(Role::MenuBar));
    // The keys mean nothing then.
    assert!(!t.key(Key::F(10)));
}

/// The bar is beside the element that handles commands and keys, and not in it.
struct Beside {
    save: Command,
    log: Value<String>,
    /// Something else comes between the bar and the handlers.
    has_toolbar: bool,
}
impl View for Beside {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(|this, cx| {
            let file = Menu::new("File").item(MenuItem::command(&this.save));
            cx.set_menus(MenuBar::new().menu(file));
        });
        let write = |what: &'static str| {
            move |this: &mut Self, _: &mut Cx<'_, Self>| this.log.update(|log| log.push_str(what))
        };
        ui.add(menu_bar());
        if self.has_toolbar {
            ui.row().show(|ui| {
                ui.label("tools");
            });
        }
        ui.column()
            .on_command(&self.save, write("save "))
            .on_shortcut(Key::F(5), write("reload "))
            .on_key(|this, e, _| {
                if e.key == Key::Char('x') {
                    this.log.update(|log| log.push_str("x "));
                }
            })
            .show(|ui| {
                ui.button("Disk").command(&self.save);
            });
    }
}
fn beside(has_toolbar: bool) -> TestUi<Beside> {
    let page = Beside {
        save: Command::new("Save").with_shortcut(Key::Char('s').with_command()),
        log: Value::default(),
        has_toolbar,
    };
    TestUi::new(page, [500., 400.])
}
#[test]
fn keys_and_commands_without_a_focus_go_past_the_bar() {
    let mut t = beside(false);
    assert!(t.has(Role::MenuBar) && t.focused().is_none());
    t.key(Key::Char('s').with_command());
    t.key(Key::F(5));
    t.key(Key::Char('x'));
    t.click("Disk");
    // From the bar itself, with the pointer and with keys.
    t.click((Role::MenuItem, "File"));
    t.click((Role::MenuItem, "Save"));
    for key in [Key::F(10), Key::Down, Key::Enter] {
        t.key(key);
    }
    let log = t.read(|this| this.log.get());
    assert_eq!(log, "save reload x save save save ");
    assert_eq!(t.warnings(), []);
    // The same without menus, as on macOS.
    t.update(|_, cx| cx.set_menus(MenuBar::new()));
    assert!(!t.has(Role::MenuBar));
    t.key(Key::F(5));
    assert!(t.read(|this| this.log.get()).ends_with("save reload "));
}
#[test]
fn only_the_first_element_after_the_bar_gets_keys_without_a_focus() {
    let mut t = beside(true);
    t.key(Key::Char('s').with_command());
    t.key(Key::F(5));
    assert_eq!(t.read(|this| this.log.get()), "");
}
/// In a page, Tab gives the focus to the first title, which then lends it to the next one.
#[cfg(feature = "accessibility")]
#[test]
fn commands_stay_enabled_from_one_title_to_the_next() {
    let mut t = beside(false);
    let save = t.read(|this| this.save.clone());
    t.update(|_, cx| {
        let menu = |name: &str| Menu::new(name).item(MenuItem::new("Item"));
        cx.set_menus(MenuBar::new().menu(menu("File")).menu(menu("Edit")));
    });
    assert!(t.semantic_action(title("File"), crate::SemanticAction::Focus));
    assert!(save.is_enabled());
    t.key(Key::Right);
    assert_eq!(t.focused().unwrap().name, "Edit");
    assert!(save.is_enabled());
}
/// The first item is a command that only the element with the focus knows.
#[test]
fn a_command_stays_enabled_while_the_bar_has_the_focus() {
    let mut t = page();
    let save = t.read(|page| page.save.clone());
    t.update(move |_, cx| {
        cx.set_menus(MenuBar::new().menu(Menu::new("File").item(MenuItem::command(&save))));
    });
    for key in [Key::F(10), Key::Down, Key::Enter] {
        t.key(key);
    }
    assert_eq!(log(&t), "save ");
    assert!(has_focus(&t, "Text"));
}
/// Alt with a letter opens a menu without giving the bar the focus first.
#[test]
fn a_letter_opens_a_new_menu_at_its_first_command() {
    struct Editor {
        save: Command,
        saves: Value<u32>,
    }
    impl View for Editor {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column()
                .on_command(&self.save, |this, _| this.saves.update(|n| *n += 1))
                .show(|ui| {
                    ui.add(menu_bar());
                    // On a Mac, Option writes characters into an input.
                    ui.button("Other");
                });
        }
    }
    let save = Command::new("Save");
    let editor = Editor {
        save: save.clone(),
        saves: Value::default(),
    };
    let mut t = TestUi::new(editor, [500., 400.]);
    t.click("Other");
    t.update(move |_, cx| {
        cx.set_menus(MenuBar::new().menu(Menu::new("File").item(MenuItem::command(&save))));
    });
    assert!(t.key(Key::Char('f').with_alt()));
    t.key(Key::Enter);
    assert_eq!(t.read(|editor| editor.saves.get()), 1);
}
