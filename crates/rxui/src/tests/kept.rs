//! Behavior of the controls of RXUI 0.2 that stays and that no other test covers.
use super::testing::{Page, page};
use crate::controls::{
    SplitPosition, Width, checkbox, combobox, context_menu, field, number_field, radio, segmented,
    select, slider, split_row, switch, table, toolbar,
};
use crate::{
    Align, Density, Find, Key, ListValue, Menu, MenuItem, Role, Selection, TestUi, Value, theme,
};
use std::time::Duration;

#[test]
fn an_error_shows_at_each_kind_of_control() {
    let wrong = Value::new(None::<&str>);
    let mut t = page({
        let (wrong, size) = (wrong.clone(), Value::new(1));
        move |ui| {
            field("Choice").error(&wrong).show(ui, |ui| {
                ui.add(select(&size).option(1, "one"));
            });
            field("Count").error(&wrong).show(ui, |ui| {
                ui.add(number_field(&size)).key("count");
            });
        }
    });
    // The frame of a number field shows the error, and its input says it.
    let choice = Find::from((Role::ComboBox, "Choice"));
    let all = [
        (choice.clone(), choice),
        (Find::from((Role::TextInput, "Count")), Find::key("count")),
    ];
    let state = |t: &TestUi<Page>| {
        all.each_ref().map(|(value, frame)| {
            let (value, frame) = (t.find(value.clone()), t.find(frame.clone()));
            (value.is_invalid, frame.border_color)
        })
    };
    let right = [(false, theme::INPUT_BORDER); 2];
    assert_eq!(state(&t), right);
    wrong.set(Some("Wrong"));
    t.settle();
    assert_eq!(state(&t), [(true, theme::DANGER); 2]);
    wrong.set(None);
    t.settle();
    assert_eq!(state(&t), right);
}

#[test]
fn controls_follow_the_density() {
    let mut t = page(|ui| {
        let (on, size) = (
            ui.keep("on", || Value::new(false)),
            ui.keep("n", || Value::new(1)),
        );
        ui.add(checkbox(&on, "Wrap")).key("checkbox");
        ui.add(switch(&on, "Wi-Fi")).key("switch");
        ui.add(select(&size).option(1, "one")).key("select");
        ui.add(number_field(&size)).key("number");
        ui.add(slider(&size)).key("slider");
        ui.add(segmented(&size).option(1, "a").option(2, "b"))
            .key("segmented");
        ui.add(radio(&size).option(1, "a").option(2, "b"))
            .key("radio");
    });
    let all = [
        "checkbox",
        "switch",
        "select",
        "number",
        "slider",
        "segmented",
        "radio",
    ];
    let heights = |t: &TestUi<Page>| all.map(|key| t.find(Find::key(key)).rect[3]);
    let usual = heights(&t);
    t.update(|_, cx| cx.set_density(Density::Compact));
    t.settle();
    let compact = heights(&t);
    for ((name, usual), compact) in all.into_iter().zip(usual).zip(compact) {
        assert!(compact < usual, "{name}: {usual} and {compact}");
    }
    t.update(|_, cx| cx.set_density(Density::Balanced));
    t.settle();
    assert_eq!(heights(&t), usual);
}

#[test]
fn a_table_can_have_no_rows_and_no_columns() {
    let rows = ListValue::<u32>::default();
    let chosen = Selection::new();
    let mut t = page({
        let rows = rows.clone();
        move |ui| {
            let some = table(&rows, 20.).column("n", "Number", Width::fill(50.), |_, n, out| {
                write!(out, "{}", **n)
            });
            ui.add(some.selection(&chosen)).height(100.).key("some");
            ui.add(table::<Page, _, &str>(&rows, 20.)).height(100.);
        }
    });
    assert!(t.has((Role::ColumnHeader, "Number")));
    t.key(Key::Tab);
    t.key(Key::Down);
    t.key(Key::End);
    rows.push(7);
    t.settle();
    assert!(t.has((Role::TableCell, "7")));
    rows.clear();
    t.settle();
    assert!(!t.has(Role::TableCell));
}

#[test]
fn a_select_opens_at_its_choice() {
    let size = Value::new(80);
    let mut t = page({
        let size = size.clone();
        move |ui| {
            let mut all = select(&size);
            for n in 0..100 {
                all = all.option(n, format!("item {n}"));
            }
            ui.add(all).key("select");
        }
    });
    for by_key in [false, true] {
        match by_key {
            true => assert!(t.key(Key::Down)),
            false => t.click(Find::key("select")),
        }
        let lit = t.find((Role::Option, "item 80"));
        assert_eq!((lit.rect, lit.is_active), (lit.visible, true));
        t.key(Key::Escape);
        assert!(!t.has(Role::Option));
    }
}

#[test]
fn a_toolbar_makes_room_again_when_its_items_change() {
    let last = Value::new("Run");
    let mut t = page({
        let last = last.clone();
        move |ui| {
            let last = last.clone();
            ui.part(move |_, ui| {
                let last = last.get();
                ui.add(toolbar(|bar| {
                    for name in ["New", "Find", "Wrap", "Delete", last] {
                        bar.item(MenuItem::new(name));
                    }
                }));
            });
        }
    });
    let shown = |t: &TestUi<Page>| {
        let all = t.find_all(Role::Button).into_iter().map(|b| b.name);
        all.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(shown(&t), "New Find Wrap Delete Run");
    last.set("Run all the tests of the whole workspace again");
    t.settle();
    assert_eq!(shown(&t), "New Find Wrap Delete More");
    last.set("Run");
    t.settle();
    assert_eq!(shown(&t), "New Find Wrap Delete Run");
}

/// Whether an element is in the window as a whole.
fn is_inside(t: &TestUi<Page>, what: impl Into<Find>) -> bool {
    let e = t.find(what);
    let [x, y, w, h] = e.rect;
    e.rect == e.visible && x >= 0. && y >= 0. && x + w <= 400. && y + h <= 400.
}

#[test]
fn menus_and_tooltips_stay_in_the_window() {
    let at = Value::new(None);
    let mut t = page({
        let at = at.clone();
        move |ui| {
            let sub = Menu::new("Recent").item(MenuItem::new("notes.txt"));
            let file = Menu::new("File").item(MenuItem::new("Save")).submenu(sub);
            ui.add(context_menu(&at, &file));
            ui.stack().fill_height().show(|ui| {
                ui.button("corner")
                    .tooltip("A text that is much wider than its button")
                    .align_self(Align::End, Align::End);
            });
        }
    });
    t.hover("corner");
    t.advance(Duration::from_secs(1));
    assert!(is_inside(&t, "A text that is much wider than its button"));
    at.set(Some([395., 395.]));
    t.settle();
    assert!(is_inside(&t, (Role::MenuItem, "Save")));
    t.click((Role::MenuItem, "Recent"));
    assert!(is_inside(&t, (Role::MenuItem, "notes.txt")));
}

#[test]
fn the_lit_row_of_a_combobox_stays_when_others_come_and_go() {
    let cities = ListValue::from(["Amsterdam", "Berlin", "Cairo", "Dakar"]);
    let mut t = page({
        let cities = cities.clone();
        move |ui| {
            ui.add(combobox(&cities, |city| (*city).to_owned()));
        }
    });
    let lit = |t: &TestUi<Page>| {
        let all = t.find_all(Role::Option);
        let lit = all.into_iter().find(|o| o.is_active);
        lit.map(|o| o.name).unwrap_or_default()
    };
    t.key(Key::Tab);
    for _ in 0..3 {
        t.key(Key::Down);
    }
    assert_eq!(lit(&t), "Cairo");
    cities.insert(0, "Aachen");
    t.settle();
    assert_eq!(lit(&t), "Cairo");
    cities.clear();
    t.settle();
    assert_eq!(lit(&t), "");
    cities.push("Lima");
    t.settle();
    t.key(Key::Down);
    assert_eq!(lit(&t), "Lima");
}

#[test]
fn a_draft_stays_when_the_number_changes_elsewhere() {
    let size = Value::new(5);
    let mut t = page({
        let size = size.clone();
        move |ui| {
            ui.add(number_field(&size).label("Size"));
        }
    });
    t.click((Role::TextInput, "Size"));
    t.write("7");
    let draft = t.find((Role::TextInput, "Size")).text;
    size.set(9);
    t.settle();
    assert_eq!(t.find((Role::TextInput, "Size")).text, draft);
    t.key(Key::Escape);
    assert_eq!(t.find((Role::TextInput, "Size")).text, "9");
}

#[test]
fn a_split_in_too_little_room_gives_it_back() {
    let at = Value::new(SplitPosition::Pixels(250.));
    let mut t = page({
        let at = at.clone();
        move |ui| {
            let [left, right] = ["left", "right"].map(|name| {
                ui.content(move |_, ui| {
                    ui.label(name);
                })
            });
            let split = split_row(&at, left, right);
            ui.add(split.min(100., 120.)).height(100.);
        }
    });
    let bar = |t: &TestUi<Page>| t.find(Role::Splitter).rect[0];
    let before = bar(&t);
    for width in [300., 150., 10., 0.] {
        t.resize([width, 400.]);
    }
    t.resize([400., 400.]);
    assert_eq!(bar(&t), before);
    assert_eq!(at.get(), SplitPosition::Pixels(250.));
}
