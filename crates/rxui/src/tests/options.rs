//! Radio buttons, segments and tabs, which share their keys.
use super::testing::{Log, page};
use crate::controls::{radio, segmented, select, tabs};
use crate::{Checked, Find, Key, Role, TestUi, Value};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    Degrees,
    Radians,
    Turns,
}
use Unit::{Degrees, Radians, Turns};

/// The chosen and the active options.
fn state<V: crate::View>(t: &TestUi<V>, role: Role) -> [Vec<String>; 2] {
    let all = t.find_all(role);
    let names = |f: fn(&crate::TestElement) -> bool| {
        let found = all.iter().filter(|e| f(e));
        found.map(|e| e.name.clone()).collect()
    };
    [
        names(|e| e.checked == Some(Checked::Yes) || e.selected == Some(true)),
        names(|e| e.is_active),
    ]
}

#[test]
fn a_radio_is_one_tab_stop() {
    let unit = Value::new(Radians);
    let mut t = page({
        let unit = unit.clone();
        move |ui| {
            ui.button("before");
            ui.add(
                radio(&unit)
                    .option(Degrees, "Degrees")
                    .option(Radians, "Radians")
                    .option(Turns, "Turns"),
            )
            .accessibility_label("Unit");
            ui.button("after");
        }
    });
    t.key(Key::Tab);
    t.key(Key::Tab);
    let group = t.focused().unwrap();
    assert_eq!((group.role, &*group.name), (Role::RadioGroup, "Unit"));
    let expect = |t: &TestUi<_>, name: &str| {
        let [chosen, active] = state(t, Role::RadioButton);
        assert_eq!((chosen, active), (vec![name.into()], vec![name.into()]));
    };
    expect(&t, "Radians");
    for (key, name) in [
        (Key::Down, "Turns"),
        (Key::Right, "Degrees"),
        (Key::Up, "Turns"),
        (Key::Left, "Radians"),
        (Key::Home, "Degrees"),
        (Key::End, "Turns"),
    ] {
        assert!(t.key(key));
        expect(&t, name);
    }
    // Enter is for the default button of a dialog.
    assert!(!t.key(Key::Enter));
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().text, "after");
    t.click("Degrees");
    assert_eq!(unit.get(), Degrees);
}

#[test]
fn a_radio_without_a_choice_starts_with_the_first_option() {
    let size = Value::new(0);
    let mut t = page({
        let size = size.clone();
        move |ui| {
            ui.add(
                radio(&size)
                    .option(1, "one")
                    .option(2, "two")
                    .option(3, "three")
                    .disable(1),
            );
        }
    });
    t.key(Key::Tab);
    assert_eq!(
        state(&t, Role::RadioButton),
        [vec![], vec!["two".to_owned()]]
    );
    t.key(Key::Down);
    assert_eq!(size.get(), 2);
    // It goes past the option that is disabled.
    t.key(Key::Down);
    t.key(Key::Down);
    assert_eq!(size.get(), 2);
    t.click("one");
    assert_eq!(size.get(), 2);
}

#[test]
fn segments_leave_the_key_at_the_end_to_what_is_around() {
    let (size, log) = (Value::new(1), Log::default());
    let mut t = page({
        let (size, log) = (size.clone(), log.clone());
        move |ui| {
            let (size, log) = (size.clone(), log.clone());
            ui.row()
                .on_key(move |_, e, _| log.add(format!("{:?}", e.key)))
                .show(|ui| {
                    ui.add(segmented(&size).option(1, "one").option(2, "two"));
                });
        }
    });
    t.key(Key::Tab);
    assert!(t.key(Key::Right));
    assert_eq!((size.get(), log.take().as_str()), (2, ""));
    assert!(!t.key(Key::Right));
    assert_eq!((size.get(), log.take().as_str()), (2, "Right"));
    assert!(!t.key(Key::Up));
    t.click("one");
    assert_eq!(size.get(), 1);
}

#[test]
fn an_application_can_refuse_a_choice() {
    let (size, log) = (Value::new(1), Log::default());
    let mut t = page({
        let (size, log) = (size.clone(), log.clone());
        move |ui| {
            let log = log.clone();
            ui.add(
                segmented(&size)
                    .option(1, "one")
                    .option(2, "two")
                    .on_propose(ui, move |_, new, _| log.add(new)),
            );
        }
    });
    t.click("two");
    t.key(Key::Right);
    assert_eq!((size.get(), log.take().as_str()), (1, "2 2"));
    assert_eq!(state(&t, Role::RadioButton)[0], ["one"]);
}

#[test]
fn tabs_choose_and_close_with_keys() {
    let (page_now, log) = (Value::new(1), Log::default());
    let mut t = page({
        let (now, log) = (page_now.clone(), log.clone());
        move |ui| {
            let log = log.clone();
            let strip = tabs(&now).tab(1, "Log").tab(2, "Files").tab(3, "Help");
            ui.add(
                strip
                    .disable(2)
                    .on_close(ui, move |_, page, _| log.add(page)),
            );
            ui.button("after");
        }
    });
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().role, Role::TabList);
    t.key(Key::Right);
    assert_eq!(page_now.get(), 3);
    t.key(Key::Right);
    assert_eq!(page_now.get(), 1);
    t.key(Key::Delete);
    assert_eq!(log.take(), "1");
    // The button to close does not choose the tab, and is no Tab stop.
    t.click(crate::Find::from((Role::Button, "Close")).nth(2));
    assert_eq!((page_now.get(), log.take().as_str()), (1, "3"));
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().text, "after");
}

#[test]
fn a_disabled_group_gets_no_input() {
    let size = Value::new(1);
    let mut t = page({
        let size = size.clone();
        move |ui| {
            ui.add(radio(&size).option(1, "one").option(2, "two"))
                .disabled(true);
        }
    });
    t.click("two");
    t.key(Key::Tab);
    assert!(t.focused().is_none());
    assert_eq!(size.get(), 1);
}

#[test]
fn options_come_from_data() {
    let sizes = [(1, "Small"), (2, "Large")];
    let size = Value::new(2);
    let mut t = page({
        let size = size.clone();
        move |ui| {
            ui.add(radio(&size).options(sizes));
            ui.add(segmented(&size).options(sizes));
            ui.add(tabs(&size).tabs(sizes));
            ui.add(select(&size).options(sizes)).width(90.);
        }
    });
    assert_eq!(t.texts().iter().filter(|text| *text == "Small").count(), 3);
    t.click(Role::ComboBox);
    t.click(Find::text("Small").inside(Role::ListBox));
    assert_eq!(size.get(), 1);
}

#[test]
fn wrapping_never_proposes_the_only_enabled_option_again() {
    let size = Value::new(2);
    let mut t = page(move |ui| {
        ui.add(
            radio(&size)
                .options([(1, "one"), (2, "two"), (3, "three")])
                .disable(1)
                .disable(3)
                .on_propose(ui, |_, _, _| panic!("there is no other choice")),
        );
    });
    t.key(Key::Tab);
    assert!(!t.key(Key::Left));
    assert!(!t.key(Key::Right));
}
