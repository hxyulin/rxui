//! Content above everything, and what is below it.
use crate::{
    Align, Command, ElementRef, Entity, Key, Movable, Role, TestUi, Ui, Value, View, theme,
};

struct Page {
    menu: Value<bool>,
    choices: Value<bool>,
    dialog: Value<Option<u32>>,
    has_overlay: Value<bool>,
    off: Value<bool>,
    log: Value<String>,
    save: Command,
    editor: ElementRef,
}
impl Page {
    fn log(&self, what: &str) {
        self.log.update(|log| log.push_str(what));
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row().disabled(&self.off).show(|ui| {
            ui.button("Menu")
                .on_click(|this, _| this.menu.update(|open| *open = !*open));
            ui.when(
                |this| this.has_overlay.get(),
                |_, ui| {
                    ui.overlay(|this, ui| {
                        ui.button("Status").on_click(|this, _| this.log("status "));
                        ui.button("Choose")
                            .on_click(|this, _| this.choices.set(true));
                        ui.popup(&this.choices, |_, ui| {
                            ui.button("Choice").on_click(|this, _| this.log("choice "));
                        });
                    })
                    .align_self(Align::Center, Align::Center);
                },
            );
            // Next to the button, although an overlay is between them.
            ui.popup(&self.menu, |_, ui| {
                ui.column()
                    .width(400.)
                    .height(250.)
                    .background(theme::RAISED)
                    .show(|ui| {
                        ui.label("in the menu");
                    });
            });
        });
        ui.button("Editor")
            .reference(&self.editor)
            .on_command(&self.save, |this, _| this.log("save "));
        ui.dialog(&self.dialog, |_, _, ui| {
            ui.button("In the dialog");
        });
    }
}
fn state() -> Page {
    Page {
        menu: Value::new(false),
        choices: Value::new(false),
        dialog: Value::new(None),
        has_overlay: Value::new(true),
        off: Value::new(false),
        log: Value::default(),
        save: Command::new("Save").with_shortcut(Key::Char('s').with_command()),
        editor: ElementRef::new(),
    }
}
fn page() -> TestUi<Page> {
    TestUi::new(state(), [400., 300.])
}
fn log(t: &TestUi<Page>) -> String {
    t.read(|p| p.log.update(std::mem::take))
}

#[test]
fn an_overlay_is_above_popups_and_dialogs_that_open_later() {
    let mut t = page();
    t.click("Menu");
    assert_eq!(t.find("in the menu").rect[1], 28.);
    // It covers the menu, and a press on it closes that, as any press outside does.
    t.click("Status");
    assert_eq!((log(&t).as_str(), t.has("in the menu")), ("status ", false));
    t.update(|p, _| p.dialog.set(Some(1)));
    t.settle();
    t.click("Status");
    assert_eq!(log(&t), "status ");
    // A popup in it is above it, also with a dialog.
    t.click("Choose");
    t.click("Choice");
    assert_eq!(log(&t), "choice ");
    // Escape closes that popup, then the dialog, and never the overlay.
    t.key(Key::Escape);
    assert_eq!((t.has("Choice"), t.has(Role::Dialog)), (false, true));
    t.key(Key::Escape);
    assert!(!t.has(Role::Dialog));
    t.key(Key::Escape);
    assert!(t.has("Status"));
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
}
#[test]
fn a_command_in_an_overlay_goes_to_what_had_the_focus() {
    let mut t = page();
    let editor = t.read(|p| p.editor.clone());
    t.update(|_, cx| cx.focus(&editor));
    t.settle();
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().name, "Status");
    let save = t.read(|p| p.save.clone());
    t.update(|_, cx| cx.run_command(&save));
    t.settle();
    assert_eq!(log(&t), "save ");
    t.read(|p| p.has_overlay.set(false));
    t.settle();
    assert_eq!(t.focused().unwrap().name, "Editor");
}
#[test]
fn an_overlay_stays_where_everything_is_disabled() {
    let mut t = page();
    t.read(|p| p.off.set(true));
    t.settle();
    assert!(t.find("Status").is_disabled);
}
#[test]
fn an_overlay_goes_with_its_movable() {
    struct Main(Movable, Value<bool>);
    impl View for Main {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when(
                |this| this.1.get(),
                |this, ui| {
                    ui.movable(&this.0);
                },
            );
        }
    }
    let page = Entity::new(state());
    let movable = Movable::new(&page);
    let mut t = TestUi::new(Main(movable.clone(), Value::new(true)), [400., 300.]);
    assert!(t.has("Status"));
    let second = Entity::new(Main(movable, Value::new(false)));
    let window = t.open(&second, [200., 100.]);
    second.read(|main| main.1.set(true));
    t.settle();
    assert!(!t.has("Status"));
    t.switch_to(window);
    let [x, _, width, _] = t.find("Status").rect;
    assert!(x > 50. && x + width < 150., "{x} {width}");
}
#[test]
fn an_overlay_is_no_popup_for_assistive_technology() {
    let mut t = page();
    t.click("Menu");
    t.click("Menu");
    let button = t.find("Menu");
    assert_eq!(button.expanded, Some(false));
    assert!(!t.has(Role::Popup));
    t.click("Menu");
    assert_eq!(t.find("Menu").expanded, Some(true));
    assert_eq!(t.find_all(Role::Popup).len(), 1);
}
