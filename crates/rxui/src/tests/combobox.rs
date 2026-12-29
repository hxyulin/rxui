use super::testing::{Log, Page, page};
use crate::controls::{PassthroughMatcher, SubstringMatcher, combobox};
use crate::{Key, KeyEvent, ListValue, Role, TestUi, Value};

const CITIES: [&str; 6] = ["Amsterdam", "Berlin", "Bern", "Cairo", "Dakar", "Lima"];
fn cities(city: &Value<String>) -> TestUi<Page> {
    let (all, city) = (ListValue::from(CITIES), city.clone());
    page(move |ui| {
        let set = city.clone();
        ui.add(
            combobox(&all, |city| (*city).to_owned())
                .value(&city)
                .placeholder("City")
                .on_choose(ui, move |_, row, _| set.set((*row).to_owned())),
        );
        ui.button("next");
    })
}
/// The lit row, and all rows.
fn rows(t: &TestUi<Page>) -> (String, String) {
    let all = t.find_all(Role::Option);
    let lit = all.iter().find(|e| e.is_active);
    let names = all.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    (
        lit.map(|e| e.name.clone()).unwrap_or_default(),
        names.join(" "),
    )
}

#[test]
fn typing_searches_and_enter_chooses() {
    let city = Value::new(String::new());
    let mut t = cities(&city);
    t.click(Role::ComboBox);
    assert!(t.find_all(Role::Option).is_empty());
    t.write("ber");
    assert_eq!(rows(&t), ("Bern".into(), "Bern Berlin".into()));
    // At the end, it starts again.
    t.key(Key::Down);
    assert_eq!(rows(&t).0, "Berlin");
    t.key(Key::Down);
    assert_eq!(rows(&t).0, "Bern");
    t.key(Key::Up);
    assert!(t.key(Key::Enter));
    assert_eq!(city.get(), "Berlin");
    assert!(t.find_all(Role::Option).is_empty());
    assert_eq!(t.find(Role::ComboBox).text, "Berlin");
    // Enter is for the dialog now.
    assert!(!t.key(Key::Enter));
}

#[test]
fn the_pointer_chooses_and_the_focus_stays() {
    let city = Value::new("Lima".to_owned());
    let mut t = cities(&city);
    t.key(Key::Tab);
    t.key(Key::Down);
    assert_eq!(rows(&t), ("Amsterdam".into(), CITIES.join(" ")));
    t.hover((Role::Option, "Cairo"));
    assert_eq!(rows(&t).0, "Cairo");
    t.click((Role::Option, "Dakar"));
    assert_eq!(city.get(), "Dakar");
    assert_eq!(t.focused().unwrap().role, Role::ComboBox);
}

#[test]
fn escape_and_leaving_change_nothing() {
    let city = Value::new("Lima".to_owned());
    let mut t = cities(&city);
    t.key(Key::Tab);
    t.write("x");
    assert!(t.has("No results"));
    assert!(t.key(Key::Enter), "a dialog must not get it");
    assert!(t.key(Key::Escape));
    assert!(!t.has("No results"));
    assert_eq!(t.find(Role::ComboBox).text, "Lima");
    assert!(!t.key(Key::Escape));
    t.write("a");
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().text, "next");
    assert!(t.find_all(Role::Option).is_empty());
    assert_eq!(city.get(), "Lima");
}

#[test]
fn long_lists_go_by_pages() {
    let log = Log::default();
    let mut t = page({
        let (all, log) = (ListValue::from_iter(0..1000), log.clone());
        move |ui| {
            let log = log.clone();
            let matching = combobox(&all, |n| format!("item {n}")).matcher(SubstringMatcher);
            ui.add(matching.on_choose(ui, move |_, row, _| log.add(*row)));
        }
    });
    t.key(Key::Tab);
    t.key(Key::Down);
    t.key(Key::PageDown);
    t.key(Key::PageDown);
    assert_eq!(rows(&t).0, "item 20");
    t.key(Key::PageUp);
    t.key(Key::Enter);
    t.key(Key::Down);
    t.key(KeyEvent::from(Key::End).with_command());
    assert_eq!(rows(&t).0, "item 999");
    // Alone, it moves the caret.
    t.key(Key::Home);
    assert_eq!(rows(&t).0, "item 999");
    t.key(Key::Enter);
    assert_eq!(log.take(), "10 999");
}

#[test]
fn an_application_can_search_itself() {
    let (found, log) = (ListValue::<String>::default(), Log::default());
    let mut t = page({
        let (found, log) = (found.clone(), log.clone());
        move |ui| {
            let (results, log) = (found.clone(), log.clone());
            ui.add(
                combobox(&found, String::clone)
                    .matcher(PassthroughMatcher)
                    .on_query(ui, move |_, query, _| {
                        log.add(&query);
                        results.clear();
                        results.push(format!("about {query}"));
                        results.push("something else".to_owned());
                    }),
            );
        }
    });
    t.key(Key::Tab);
    t.write("a");
    t.write("b");
    assert_eq!(log.take(), "a ab");
    assert_eq!(
        rows(&t),
        ("about ab".into(), "about ab something else".into())
    );
}

#[test]
fn the_empty_result_follows_its_label_while_open() {
    let empty = Value::new("No matches".to_owned());
    let mut t = page({
        let all = ListValue::from(CITIES);
        let empty = empty.clone();
        move |ui| {
            ui.add(combobox(&all, |city| (*city).to_owned()).empty_text(&empty));
        }
    });
    t.click(Role::ComboBox);
    t.write("x");
    assert!(t.has("No matches"));
    empty.set("Try another city".into());
    t.settle();
    assert!(t.has("Try another city"));
}
