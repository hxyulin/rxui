//! What `src/tests/library.rs` of `rxui-core` does not test.
use super::testing::page;
use crate::controls::select;
use crate::{Key, Role, Value};

#[test]
fn a_disabled_option_is_left_out() {
    let size = Value::new(1);
    let mut t = page({
        let size = size.clone();
        move |ui| {
            let select = select(&size).option(1, "Ada").option(2, "Alan");
            let select = select.option(3, "Albert").option(4, "Bob").disable(2);
            ui.add(select.placeholder("Name")).width(120.);
        }
    });
    t.click((Role::ComboBox, "Name"));
    t.click((Role::Option, "Alan"));
    assert_eq!((size.get(), t.has(Role::ListBox)), (1, true));
    t.key(Key::Down);
    t.key(Key::Enter);
    assert_eq!(size.get(), 3);
    // The same letter goes through all that start with it.
    t.key(Key::Char('a'));
    assert_eq!(size.get(), 1);
    t.key(Key::Char('A'));
    assert_eq!(size.get(), 3);
    // What starts nothing is a new search.
    t.key(Key::Char('b'));
    assert_eq!(size.get(), 4);
}

#[test]
fn a_select_without_a_choice_starts_at_the_first() {
    let size = Value::new(0);
    let mut t = page({
        let size = size.clone();
        move |ui| {
            let select = select(&size).option(1, "one").option(2, "two");
            ui.add(select).accessibility_label("Size");
        }
    });
    t.key(Key::Tab);
    t.key(Key::Up);
    assert!(t.find((Role::Option, "one")).is_active);
    t.key(Key::End);
    t.key(Key::Enter);
    assert_eq!(size.get(), 2);
}
