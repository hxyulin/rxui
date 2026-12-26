//! Mistakes that trial applications made with an earlier version of the API. The tests use only
//! what that version had too, so they can show that it fails.
use super::Test;
use crate::{Key, Ui, Value, View};

struct Editor {
    selected: Value<Option<usize>>,
    items: [Value<String>; 2],
}
impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.switch(&self.selected, |this, selected, ui| {
            let Some(selected) = *selected else { return };
            ui.text_input(&this.items[selected]);
        });
    }
}
#[test]
fn an_edit_does_not_land_in_the_next_item() {
    let mut t = Test::new(Editor {
        selected: Value::new(Some(0)),
        items: ["first", "second"].map(|s| Value::new(s.to_owned())),
    });
    t.window.key_pressed(Key::Tab);
    assert!(t.window.text_committed("1"));
    // Something else chooses another item while the user types.
    t.view.read(|v| v.selected.set(Some(1)));
    t.frame();
    t.window.text_committed("2");
    let items = t.view.read(|v| v.items.each_ref().map(Value::get));
    assert_eq!(items, ["first1", "second"]);
}

struct Draft {
    written: Value<u32>,
    discarded: Value<u32>,
}
impl View for Draft {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_key(|this, event, cx| {
                if event.key == Key::Enter {
                    this.written.update(|n| *n += 1);
                    cx.prevent_default();
                }
            })
            .show(|ui| {
                ui.button("Discard")
                    .on_click(|this, _| this.discarded.update(|n| *n += 1));
            });
    }
}
#[test]
fn enter_presses_the_focused_button_and_not_the_form_around_it() {
    let mut t = Test::new(Draft {
        written: Value::new(0),
        discarded: Value::new(0),
    });
    t.window.key_pressed(Key::Tab);
    assert!(t.window.key_pressed(Key::Enter));
    let counts = t.view.read(|v| (v.written.get(), v.discarded.get()));
    assert_eq!(counts, (0, 1));
}
#[test]
fn a_nested_use_says_what_to_do() {
    let says = |f: &dyn Fn()| {
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_err();
        let text = panic.downcast_ref::<String>().cloned();
        text.unwrap_or_else(|| (*panic.downcast_ref::<&str>().unwrap()).into())
    };
    let value = crate::Value::new(1);
    let list = crate::ListValue::from([1]);
    let entity = crate::Entity::new(1);
    let nested = [
        says(&|| value.update(|n| *n += value.get())),
        says(&|| value.with(|n| value.set(n + 1))),
        says(&|| list.with(|_| _ = list.push(2))),
        says(&|| entity.update(|_, _| entity.read(|_| ()))),
        says(&|| entity.read(|_| entity.update(|_, _| ()))),
    ];
    assert!(nested.iter().all(|m| m.starts_with("this ")), "{nested:?}");
    let places = [
        says(&|| _ = list.insert(2, 0)),
        says(&|| list.set_at(1, 0)),
        says(&|| _ = list.remove_at(1)),
        says(&|| list.move_row(0, 1)),
    ];
    assert!(places.iter().all(|m| m.contains("a list with 1 rows")));
}
