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

#[test]
fn standard_string_labels_survive_their_source() {
    use std::borrow::Cow;

    let mut t = page(|ui| {
        let city = String::from("Bern");
        let names = [
            (1, Cow::Borrowed(city.as_str())),
            (2, Cow::Owned("Lima".to_owned())),
        ];
        let menu = select(Value::new(1))
            .options(names)
            .option(3, Box::<str>::from("Cairo"))
            .option(4, 'π');
        ui.add(menu).accessibility_label("City");
    });
    assert_eq!(t.find(Role::ComboBox).value, "Bern");
    t.click((Role::ComboBox, "City"));
    for label in ["Bern", "Lima", "Cairo", "π"] {
        assert!(t.has((Role::Option, label)));
    }
}

#[test]
fn the_popup_type_ahead_and_accessibility_follow_the_same_label() {
    let selected = Value::new(0);
    let prompt = Value::new("Name".to_owned());
    let city = Value::new("Lima".to_owned());
    let mut t = page({
        let (selected, prompt, city) = (selected.clone(), prompt.clone(), city.clone());
        move |ui| {
            let menu = select(&selected)
                .placeholder(&prompt)
                .option(1, "Berlin")
                .disable(1)
                .options([(2, &city)]);
            ui.add(menu).width(120.);
        }
    });
    prompt.set("City".into());
    t.settle();
    t.click((Role::ComboBox, "City"));
    city.set("Bern".into());
    t.settle();
    assert!(t.has((Role::Option, "Bern")));
    t.key(Key::Escape);
    t.key(Key::Char('b'));
    assert_eq!(selected.get(), 2);
    assert_eq!(t.find(Role::ComboBox).value, "Bern");
    city.set("Cairo".into());
    t.settle();
    assert_eq!(t.find(Role::ComboBox).value, "Cairo");
}

#[test]
fn arrows_skip_disabled_options_and_stop_at_the_popup_edges() {
    let city = Value::new(2);
    let mut t = page(move |ui| {
        ui.add(
            select(&city)
                .options([(1, "Lima"), (2, "Cairo"), (3, "Bern")])
                .disable(2),
        );
    });
    t.click(Role::ComboBox);
    for (key, label) in [
        (Key::Up, "Lima"),
        (Key::Down, "Bern"),
        (Key::Down, "Bern"),
        (Key::Up, "Lima"),
    ] {
        t.key(key);
        assert!(t.find((Role::Option, label)).is_active);
    }
}
