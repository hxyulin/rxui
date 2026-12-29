//! Menus in the window, with pointer and keys.
use crate::controls::{context_menu, menu};
use crate::{
    Checked, Command, Cx, Key, Menu, MenuItem, MenuRole, Role, TestUi, Ui, Value, View, WindowEvent,
};
use std::time::Duration;

#[derive(Default)]
struct Page {
    is_open: Value<bool>,
    at: Value<Option<[f32; 2]>>,
    log: Value<String>,
    has_grid: Value<bool>,
    locked: Value<bool>,
    text: Value<String>,
}
struct Commands {
    save: Command,
    print: Command,
}
struct Host(Page, Commands);
impl Host {
    fn menu(&self, ui: &Ui<'_, Self>) -> Menu {
        let log = |what: &'static str| {
            move |this: &mut Self, _: &mut Cx<'_, Self>| {
                this.0.log.update(|log| log.push_str(what));
            }
        };
        let recent = Menu::new("Recent")
            .item(MenuItem::new("Alpha").on_click(ui, log("alpha ")))
            .submenu(Menu::new("Older").item(MenuItem::new("Beta").on_click(ui, log("beta "))));
        Menu::new("File")
            .item(MenuItem::new("New").on_click(ui, log("new ")))
            .item(
                MenuItem::new("Locked")
                    .disabled(&self.0.locked)
                    .on_click(ui, log("locked ")),
            )
            .submenu(recent)
            .separator()
            .item(MenuItem::command(&self.1.save))
            .item(MenuItem::command(&self.1.print))
            .item(
                MenuItem::new("Grid")
                    .checked(&self.0.has_grid)
                    .on_click(ui, log("grid ")),
            )
            .heading("Output")
            .role(MenuRole::SelectAll)
            .role(MenuRole::Zoom)
    }
}
impl View for Host {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let file = self.menu(ui);
        ui.column()
            .on_command(&self.1.save, |this, _| {
                this.0.log.update(|log| log.push_str("save "));
            })
            .on_context_menu(|this, e, _| this.0.at.set(Some(e.position)))
            .show(|ui| {
                ui.row().show(|ui| {
                    ui.button("File")
                        .on_click(|this, _| this.0.is_open.toggle());
                    ui.add(menu(&self.0.is_open, &file));
                    ui.text_input(&self.0.text).accessibility_label("Text");
                });
                ui.block().key("area").width(300.).height(300.);
                ui.add(context_menu(&self.0.at, &file));
            });
    }
}
fn host() -> TestUi<Host> {
    let commands = Commands {
        save: Command::new("Save").with_shortcut(Key::Char('s').with_command()),
        print: Command::new("Print"),
    };
    TestUi::new(Host(Page::default(), commands), [600., 500.])
}
fn log(t: &TestUi<Host>) -> String {
    t.read(|p| p.0.log.update(std::mem::take))
}
/// The items that are lit, from the outermost menu inwards.
fn lit(t: &TestUi<Host>) -> String {
    let all = t.find_all(Role::MenuItem).into_iter();
    let names: Vec<_> = all.filter(|i| i.is_active).map(|i| i.name).collect();
    names.join(" ")
}
fn keys(t: &mut TestUi<Host>, keys: &[Key]) {
    for key in keys {
        assert!(t.key(*key), "nothing used {key:?}");
    }
}

#[test]
fn a_click_chooses_and_closes() {
    let mut t = host();
    t.click("File");
    assert_eq!(t.find_all(Role::MenuItem).len(), 8);
    assert!(t.has("Zoom"));
    t.click("New");
    assert_eq!((log(&t).as_str(), t.has(Role::Menu)), ("new ", false));
    // The trigger closes it too, and so does a press outside.
    t.click("File");
    t.click("File");
    assert!(!t.has(Role::Menu));
    t.click("File");
    t.click_at([500., 480.]);
    assert!(!t.has(Role::Menu));
    t.click("File");
    t.window_event(WindowEvent::Focus(false));
    assert!(!t.has(Role::Menu));
}
#[test]
fn a_heading_is_no_item() {
    let mut t = host();
    t.click("File");
    let heading = t.find((Role::Heading, "Output")).rect;
    assert!(heading[1] < t.find((Role::MenuItem, "Select All")).rect[1]);
    // Neither the pointer nor a letter chooses it.
    t.hover("Output");
    keys(&mut t, &[Key::Char('o')]);
    assert_eq!(lit(&t), "");
    t.click("Output");
    assert_eq!((log(&t).as_str(), t.has(Role::Menu)), ("", true));
}
#[test]
fn keys_move_in_a_circle_and_skip_what_is_disabled() {
    let mut t = host();
    t.update(|p, _| p.0.locked.set(true));
    t.click("File");
    assert_eq!(lit(&t), "");
    keys(&mut t, &[Key::Down]);
    assert_eq!(lit(&t), "New");
    keys(&mut t, &[Key::Down]);
    assert_eq!(lit(&t), "Recent");
    keys(&mut t, &[Key::Down, Key::Down]);
    // Nothing handles "Print".
    assert_eq!(lit(&t), "Grid");
    assert!(t.find((Role::MenuItem, "Print")).is_disabled);
    keys(&mut t, &[Key::End, Key::Down]);
    assert_eq!(lit(&t), "New");
    keys(&mut t, &[Key::Up]);
    assert_eq!(lit(&t), "Zoom");
    keys(&mut t, &[Key::Up]);
    assert_eq!(lit(&t), "Select All");
    keys(&mut t, &[Key::Home, Key::Char('g')]);
    assert_eq!(lit(&t), "Grid");
    // Tab stays, and a key without a meaning goes nowhere else.
    keys(&mut t, &[Key::Tab, Key::Char('x')]);
    assert_eq!(lit(&t), "Grid");
    keys(&mut t, &[Key::Enter]);
    assert_eq!((log(&t).as_str(), t.has(Role::Menu)), ("grid ", false));
    assert!(t.find("File").has_focus);
}
#[test]
fn keys_open_and_close_submenus() {
    let mut t = host();
    t.click("File");
    keys(&mut t, &[Key::Char('r'), Key::Right]);
    assert_eq!(t.find_all(Role::Menu).len(), 2);
    assert_eq!(lit(&t), "Recent Alpha");
    assert_eq!(t.find((Role::MenuItem, "Recent")).expanded, Some(true));
    keys(&mut t, &[Key::Down, Key::Enter]);
    assert_eq!(lit(&t), "Recent Older Beta");
    keys(&mut t, &[Key::Left]);
    assert_eq!(lit(&t), "Recent Older");
    keys(&mut t, &[Key::Escape]);
    assert_eq!(lit(&t), "Recent");
    keys(&mut t, &[Key::Left]);
    assert_eq!(lit(&t), "Recent");
    keys(&mut t, &[Key::Right, Key::End, Key::Right, Key::Char(' ')]);
    assert_eq!((log(&t).as_str(), t.has(Role::Menu)), ("beta ", false));
    assert!(t.find("File").has_focus);
    keys(&mut t, &[Key::Enter]);
    assert_eq!(lit(&t), "");
    keys(&mut t, &[Key::Escape]);
    assert!(!t.has(Role::Menu));
}
#[test]
fn the_pointer_opens_a_submenu_and_can_cross_other_items_on_the_way() {
    let mut t = host();
    t.click("File");
    t.hover((Role::MenuItem, "Recent"));
    assert_eq!((lit(&t).as_str(), t.has("Alpha")), ("Recent", true));
    // The keys still belong to the outer menu.
    keys(&mut t, &[Key::Down]);
    assert_eq!((lit(&t).as_str(), t.has("Alpha")), ("Save", false));
    t.hover((Role::MenuItem, "New"));
    t.hover((Role::MenuItem, "Recent"));
    let recent = t.find((Role::MenuItem, "Recent")).center();
    let save = t.find((Role::MenuItem, "Save")).center();
    t.window().pointer_moved([recent[0] + 50., save[1]]);
    t.settle();
    assert_eq!(lit(&t), "Recent");
    t.advance(Duration::from_millis(400));
    assert_eq!((lit(&t).as_str(), t.has("Alpha")), ("Save", false));
    // Straight down, it goes on at once.
    t.hover((Role::MenuItem, "Recent"));
    t.window().pointer_moved([recent[0], save[1]]);
    t.settle();
    assert_eq!(lit(&t), "Save");
    t.hover((Role::MenuItem, "Recent"));
    t.click("Alpha");
    assert_eq!((log(&t).as_str(), t.has(Role::Menu)), ("alpha ", false));
}
#[test]
fn a_command_and_a_role_go_to_the_element_with_the_former_focus() {
    let mut t = host();
    t.click((Role::TextInput, "Text"));
    t.write("word");
    t.click_at([40., 200.]);
    t.click((Role::TextInput, "Text"));
    t.update(|p, _| p.0.is_open.set(true));
    t.settle();
    let save = t.find((Role::MenuItem, "Save"));
    assert!(!save.is_disabled && save.description.contains('S'));
    t.click("Save");
    assert_eq!(log(&t), "save ");
    assert!(t.find(Role::TextInput).has_focus);
    t.update(|p, _| p.0.is_open.set(true));
    t.settle();
    t.click("Select All");
    t.write("new");
    assert_eq!(t.read(|p| p.0.text.get()), "new");
}
#[test]
fn a_context_menu_is_at_the_pointer_and_moves() {
    let mut t = host();
    let right = |t: &mut TestUi<Host>, at: [f32; 2]| {
        t.window().pointer_moved(at);
        t.window().pointer_pressed(crate::PointerButton::Secondary);
        t.window().pointer_released(crate::PointerButton::Secondary);
        t.settle();
    };
    right(&mut t, [100., 100.]);
    let first = t.find(Role::Menu).rect;
    assert_eq!([first[0], first[1]], [100., 100.]);
    keys(&mut t, &[Key::Down]);
    right(&mut t, [90., 95.]);
    let second = t.find(Role::Menu).rect;
    assert_eq!(
        ([second[0], second[1]], lit(&t)),
        ([90., 95.], String::new())
    );
    assert_eq!(t.find_all(Role::Menu).len(), 1);
    keys(&mut t, &[Key::Escape]);
    assert!(!t.has(Role::Menu) && t.read(|p| p.0.at.get()).is_none());
}
#[test]
fn a_check_mark_follows_its_value() {
    let mut t = host();
    t.click("File");
    let grid = |t: &TestUi<Host>| t.find((Role::MenuItem, "Grid")).checked;
    assert_eq!(grid(&t), Some(Checked::No));
    t.update(|p, _| p.0.has_grid.set(true));
    t.settle();
    assert_eq!(grid(&t), Some(Checked::Yes));
    assert_eq!(t.find((Role::MenuItem, "New")).checked, None);
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
}
