//! `TestUi` as an application uses it.
use rxui::{
    Color, Cursor, ElementRef, Entity, Find, Key, KeyCode, ListValue, Movable, PointerLock,
    RawKeyEvent, Role, TestUi, Ui, Value, View, WindowEvent, WindowHandle, WindowId,
    render::engine::Engine, unlock_pointer,
};
use std::{panic::catch_unwind, time::Duration};

#[test]
fn a_generic_helper_can_label_different_element_kinds() {
    use rxui::{AnyUi, Element, kinds::Placed};

    fn name<U: AnyUi, K: Placed>(element: Element<'_, U, K>, label: &str) {
        element.accessibility_label(label);
    }

    struct Form;
    impl View for Form {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().show(|ui| {
                name(ui.text_input(Value::new(String::new())), "Search");
                name(ui.button("+"), "Add");
            });
        }
    }
    let t = TestUi::new(Form, [240., 120.]);
    assert!(t.has((Role::TextInput, "Search")));
    assert!(t.has((Role::Button, "Add")));
}

struct Names {
    names: ListValue<String>,
    text: Value<String>,
    menu: Value<bool>,
    covered: Value<bool>,
    input: ElementRef,
    keys: Value<String>,
}
impl Names {
    fn new() -> Self {
        Self {
            names: ListValue::from_iter((0..40).map(|i| format!("name {i}"))),
            text: Value::default(),
            menu: Value::new(false),
            covered: Value::new(false),
            input: ElementRef::new(),
            keys: Value::default(),
        }
    }
}
impl View for Names {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.stack().show(|ui| {
            ui.column()
                .on_key_capture(|this, e, _| {
                    if let Key::Char(c) = e.key {
                        this.keys.update(|k| k.push(c));
                    }
                })
                .show(|ui| {
                    ui.row().gap(4.).show(|ui| {
                        ui.text_input(&self.text)
                            .width(100.)
                            .placeholder("New name")
                            .reference(&self.input);
                        ui.button("Add")
                            .key("add")
                            .bind_disabled(|this| this.text.with(String::is_empty))
                            .on_click(|this, _| {
                                let name = this.text.update(std::mem::take);
                                this.names.insert(0, name);
                            });
                        ui.button("More").on_click(|this, _| this.menu.set(true));
                        ui.popup(&self.menu, |_, ui| {
                            ui.button("Add").on_click(|this, _| this.menu.set(false));
                        });
                    });
                    ui.list(&self.names, 20., |ui| {
                        ui.text(|_, name, out| out.push(name));
                    })
                    .height(100.);
                    ui.label("quiet").opacity(0.5).color(Color::theme(3));
                });
            ui.when(
                |this| this.covered.get(),
                |_, ui| {
                    ui.block().background(Color::theme(1));
                },
            );
        });
    }
}
fn test() -> TestUi<Names> {
    TestUi::new(Names::new(), [300., 200.])
}
/// The message of a panic.
fn message(f: impl FnOnce(&mut TestUi<Names>) + std::panic::UnwindSafe) -> String {
    let result = catch_unwind(|| f(&mut test()));
    *result.unwrap_err().downcast::<String>().expect("a message")
}

#[test]
fn it_finds_what_is_visible() {
    let mut t = test();
    let input = t.find("New name");
    assert_eq!(
        (input.role, input.rect),
        (Role::TextInput, [0., 0., 100., 28.])
    );
    assert_eq!((&*input.text, &*input.placeholder), ("", "New name"));
    assert!(t.find(Find::key("add")).is_disabled);
    assert_eq!(t.find("quiet").opacity, 0.5);
    assert_eq!(t.find("quiet").color, Color::theme(3));
    assert!(t.has("name 0") && t.has(Role::List) && !t.has("name 9"));
    assert_eq!(
        t.find_all(Find::containing("name").inside(Role::List))
            .len(),
        5
    );
    assert!(t.scroll(Role::List, [0., 90.]));
    let row = t.find("name 4");
    // The upper 10 of its 18 points are above the visible area.
    assert_eq!(row.rect[1] + 10., row.visible[1]);
    assert_eq!(row.visible[3], 8.);
    assert!(!t.has("name 3"));
}
#[test]
fn it_uses_elements_as_a_user() {
    let mut t = test();
    let input = t.read(|v| v.input.clone());
    t.click(&input);
    assert_eq!(t.focused().unwrap().placeholder, "New name");
    t.write("Ann B");
    assert_eq!(t.read(|v| v.keys.get()), "ann b");
    t.key(Key::Backspace);
    t.click("Add");
    assert_eq!(t.read(|v| v.names.get_at(0).unwrap().to_string()), "Ann ");
    assert!(t.has("Ann ") && !t.has("name 4"));
    // Two clicks are not a double click, unless the test asks for one.
    t.click(&input);
    t.write("one two");
    t.click(&input);
    t.click(&input);
    t.write("x");
    assert_eq!(t.read(|v| v.text.get()), "one twxo");
    t.double_click(&input);
    t.write("x");
    assert_eq!(t.read(|v| v.text.get()), "one x");
    // The caret blinks, and then nothing is left to do.
    t.advance(Duration::from_millis(600));
    assert!(!t.window().needs_frame());
    t.update(|v, _| v.text.set("new".into()));
    assert!(t.has((Role::TextInput, "new")));
}
#[test]
fn a_query_must_mean_one_element() {
    let text = message(|t| {
        t.click("More");
        t.click("Add");
    });
    assert!(text.starts_with("2 elements fit element \"Add\""), "{text}");
    let mut t = test();
    t.click("More");
    t.click(Find::text("Add").inside(Role::Popup));
    assert!(!t.has(Role::Popup));
    t.click("More");
    t.click(Find::text("Add").nth(1));
    assert!(!t.has(Role::Popup));

    let text = message(|t| t.click((Role::Button, "Gone")));
    assert!(
        text.starts_with("no Button \"Gone\" is visible. There are:"),
        "{text}"
    );
    assert!(text.contains("TextInput \"New name\" at [0.0, 0.0, 100.0, 28.0]"));
}
#[test]
fn a_click_must_reach_the_element() {
    let text = message(|t| {
        t.update(|v, _| v.covered.set(true));
        t.click("More");
    });
    assert!(text.contains("does not reach element \"More\""), "{text}");
    let text = message(|t| t.write("a"));
    assert!(text.contains("no input has the focus"), "{text}");
}
#[test]
fn it_takes_another_text_engine() {
    let view = rxui::Entity::new(Names::new());
    let t = TestUi::with_engine(&view, [300., 200.], Engine::new());
    // Without fonts, text has no width.
    assert!(!t.has("quiet") && t.has("New name"));
}

/// A panel that can go to another window. It keeps its handle from the start.
struct Panel {
    text: Value<String>,
    handle: Value<Option<WindowHandle>>,
    is_asked: Value<bool>,
    heard: Value<String>,
}
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(|this, cx| this.handle.set(cx.window()));
        ui.column()
            .on_window(|this, change, _| {
                this.heard.update(|heard| {
                    if !heard.is_empty() {
                        heard.push_str(", ");
                    }
                    *heard += &format!("{change:?}");
                });
            })
            .on_raw_key(|this, e, _| {
                let way = if e.is_pressed { "down" } else { "up" };
                this.heard.update(|heard| *heard += way);
            })
            .show(|ui| {
                ui.text_input(&self.text).placeholder("Note");
                ui.button("Steer")
                    .cursor(Cursor::Crosshair)
                    .on_click(|this, _| this.handle.get().unwrap().lock_pointer());
                ui.button("Ask").on_click(|this, _| this.is_asked.set(true));
                ui.dialog(&self.is_asked.derive(|on| on.then_some(())), |_, _, ui| {
                    ui.button("Agree")
                        .on_click(|this, _| this.is_asked.set(false));
                });
            });
    }
}
/// The windows show the panel in turn.
struct Desk {
    number: usize,
    place: Value<Option<usize>>,
    panel: Movable,
    closed: Value<bool>,
}
impl View for Desk {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_unmount(|this, _| {
            this.closed.set(true);
            // Closing a window sends its panels home.
            if this.place.get() == Some(this.number) {
                this.place.set(Some(0));
            }
        });
        let number = self.number;
        ui.label(format!("window {number}"));
        ui.when(
            move |this| this.place.get() == Some(number),
            |this, ui| {
                ui.movable(&this.panel);
            },
        );
    }
}
struct Moving {
    t: TestUi<Desk>,
    ids: [WindowId; 2],
    place: Value<Option<usize>>,
    panel: Entity<Panel>,
    closed: Value<bool>,
}
impl Moving {
    fn new() -> Self {
        let panel = Entity::new(Panel {
            text: Value::default(),
            handle: Value::new(None),
            is_asked: Value::new(false),
            heard: Value::default(),
        });
        let movable = Movable::new(&panel);
        let (place, closed) = (Value::new(Some(0)), Value::new(false));
        let desk = |number| Desk {
            number,
            place: place.clone(),
            panel: movable.clone(),
            closed: closed.clone(),
        };
        let mut t = TestUi::new(desk(0), [400., 300.]);
        let first = t.current();
        let second = t.open(&Entity::new(desk(1)), [300., 200.]);
        Self {
            t,
            ids: [first, second],
            place,
            panel,
            closed,
        }
    }
    fn move_to(&mut self, place: Option<usize>) {
        self.place.set(place);
        self.t.settle();
    }
    fn heard(&self) -> String {
        self.panel.read(|p| p.heard.update(std::mem::take))
    }
    fn handle(&self) -> WindowHandle {
        self.panel.read(|p| p.handle.get()).unwrap()
    }
}

#[test]
fn a_panel_moves_with_its_focus_text_and_dialog() {
    let mut m = Moving::new();
    let [first, second] = m.ids;
    assert_eq!(m.t.windows(), m.ids);
    m.t.click("Note");
    m.t.write("ab");
    m.panel.read(|p| p.is_asked.set(true));
    m.t.settle();
    assert!(m.t.has("Agree"));
    m.move_to(Some(1));
    assert_eq!(m.t.texts(), ["window 0"]);
    m.t.switch_to(second);
    assert!(m.t.has("window 1") && m.t.has("Agree"));
    m.t.click("Agree");
    assert!(m.t.find("ab").has_focus);
    m.t.write("c");
    // The window closes, and the panel goes home.
    m.t.close(second);
    assert!(m.closed.get());
    assert_eq!((m.t.current(), m.t.windows()), (first, vec![first]));
    assert!(m.t.find("abc").has_focus);
}
#[test]
fn a_kept_handle_means_the_window_that_shows_the_panel() {
    let mut m = Moving::new();
    let [first, second] = m.ids;
    m.t.window_event(WindowEvent::Focus(true));
    assert_eq!(m.heard(), "Focus(true)");
    m.t.switch_to(second);
    m.t.window_event(WindowEvent::Fullscreen(true));
    assert!(m.handle().has_focus() && !m.handle().is_fullscreen());
    m.move_to(Some(1));
    // It hears what differs, and no more.
    assert_eq!(m.heard(), "Focus(false), Fullscreen(true)");
    assert!(!m.handle().has_focus() && m.handle().is_fullscreen());
    m.handle().set_cursor_hidden(true);
    m.handle().set_fullscreen(false);
    m.t.settle();
    let wishes = m.t.requested();
    assert!(wishes.is_cursor_hidden && !wishes.is_fullscreen);
    // Without a place, calls do nothing.
    m.move_to(None);
    assert!(!m.t.requested().is_cursor_hidden);
    m.handle().lock_pointer();
    m.t.settle();
    for id in m.ids {
        m.t.switch_to(id);
        assert!(!m.t.requested().wants_pointer_lock);
    }
    assert!(!m.handle().is_fullscreen());
    m.move_to(Some(0));
    m.t.switch_to(first);
    assert!(m.t.requested().is_cursor_hidden);
    assert_eq!(m.heard(), "Focus(true), Fullscreen(false)");
}
#[test]
fn a_lock_ends_when_its_panel_leaves() {
    let mut m = Moving::new();
    let [first, second] = m.ids;
    m.t.click("Steer");
    assert_eq!(m.t.requested().cursor, Cursor::Crosshair);
    assert!(m.t.requested().wants_pointer_lock && m.handle().is_waiting_for_lock());
    assert_eq!(m.heard(), "");
    m.t.window_event(WindowEvent::Lock(PointerLock::Locked));
    assert!(!m.handle().is_waiting_for_lock());
    assert_eq!(m.heard(), "Lock(Locked)");
    m.t.window().raw_key(RawKeyEvent::press(KeyCode::Char('W')));
    m.move_to(Some(1));
    // No key stays held.
    let heard = m.heard();
    assert!(
        heard.contains("Lock(Off)") && heard.ends_with("up"),
        "{heard}"
    );
    assert!(!m.t.requested().wants_pointer_lock);
    // A lock of the window itself does not depend on the panel.
    m.t.switch_to(second);
    m.t.click("Steer");
    m.t.window_event(WindowEvent::LockRefused);
    assert!(!m.t.requested().wants_pointer_lock);
    m.t.switch_to(first);
    assert_eq!(m.t.warnings(), []);
}
#[test]
fn unlocking_at_each_change_does_not_end_the_request() {
    struct Hasty(Value<bool>);
    impl View for Hasty {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column()
                .on_window(|this, change, _| {
                    if !matches!(change, WindowEvent::Lock(PointerLock::Locked)) {
                        unlock_pointer();
                    }
                    this.0.set(matches!(change, WindowEvent::Lock(_)));
                })
                .show(|ui| {
                    ui.button("Steer")
                        .on_click(|_, cx| cx.window().unwrap().lock_pointer());
                });
        }
    }
    let mut t = TestUi::new(Hasty(Value::new(false)), [100., 100.]);
    t.click("Steer");
    assert!(t.requested().wants_pointer_lock);
    t.window_event(WindowEvent::Lock(PointerLock::Locked));
    assert!(t.requested().wants_pointer_lock && t.read(|h| h.0.get()));
    t.window_event(WindowEvent::Focus(false));
    assert!(!t.requested().wants_pointer_lock);
}
#[test]
#[cfg(debug_assertions)]
fn warnings_have_the_place_in_the_code() {
    struct Plain(u32);
    impl View for Plain {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text(|this, out| out.push(if this.0 == 0 { "none" } else { "some" }));
            ui.button("More").on_click(|this, _| this.0 += 1);
        }
    }
    let mut t = TestUi::new(Plain(0), [100., 100.]);
    t.click("More");
    let [warning] = &t.warnings()[..] else {
        panic!("{:?}", t.warnings());
    };
    assert!(warning.place.contains(concat!(file!(), ":")), "{warning}");
    assert!(warning.message.contains("a plain field"));
    // Another test of the same thread starts without it.
    assert_eq!(TestUi::new(Plain(0), [9., 9.]).warnings(), []);
}

/// The method has to exist in release builds too, where nothing is checked.
#[test]
fn checks_can_be_turned_off_in_each_build() {
    struct Page(u32);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text(|this, out| write!(out, "{}", this.0));
        }
    }
    let mut t = TestUi::new(Page(1), [100., 100.]);
    t.window().set_checks(false);
    assert_eq!(t.texts(), ["1"]);
}
