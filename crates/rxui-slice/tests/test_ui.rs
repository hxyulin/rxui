//! `TestUi` as an application uses it.
use rxui_slice::{
    ElementRef, Find, Key, ListValue, Place, Role, TestUi, Ui, Value, View, engine::Engine,
    scene::Paint,
};
use std::{panic::catch_unwind, time::Duration};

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
            names: ListValue::new((0..40).map(|i| format!("name {i}"))),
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
                        ui.popup(&self.menu, Place::default(), |_, ui| {
                            ui.button("Add").on_click(|this, _| this.menu.set(false));
                        });
                    });
                    ui.list(&self.names, 20., |ui| {
                        ui.text(|_, name, out| out.push(name));
                    })
                    .height(100.);
                    ui.label("quiet").opacity(0.5).color(Paint::theme(3));
                });
            ui.when(
                |this| this.covered.get(),
                |_, ui| {
                    ui.block().background(Paint::theme(1));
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
    assert_eq!(t.find("quiet").color, Paint::theme(3));
    assert!(t.has("name 0") && t.has(Role::List) && !t.has("name 9"));
    assert_eq!(
        t.find_all(Find::containing("name").inside(Role::List))
            .len(),
        5
    );
    assert!(t.scroll(Role::List, [0., 90.]));
    let row = t.find("name 4");
    // Half of it is above the visible area.
    assert_eq!(row.rect[1] + 10., row.visible[1]);
    assert_eq!(row.visible[3], 10.);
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
    assert_eq!(t.read(|v| v.names.get(0).unwrap().to_string()), "Ann ");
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
    let view = rxui_slice::Entity::new(Names::new());
    let t = TestUi::with_engine(&view, [300., 200.], Engine::new());
    // Without fonts, text has no width.
    assert!(!t.has("quiet") && t.has("New name"));
}
