use super::testing::page;
use crate::controls::{field, number_field, select};
use crate::{Role, Value};

#[test]
fn a_field_names_and_describes_its_control() {
    let (name, wrong) = (Value::new(String::new()), Value::new(None::<&str>));
    let size = Value::new(1);
    let mut t = page({
        let (name, wrong, size) = (name.clone(), wrong.clone(), size.clone());
        move |ui| {
            let input = field("Name").help("As on the door").error(&wrong);
            input.show(ui, |ui| {
                ui.text_input(&name);
            });
            field("Size").show(ui, |ui| {
                ui.add(select(&size).option(1, "one"));
            });
            field("Count").beside(80.).show(ui, |ui| {
                ui.add(number_field(&size));
            });
        }
    });
    let input = t.find((Role::TextInput, "Name"));
    assert!(!input.is_invalid && t.has("As on the door"));
    assert!(t.has((Role::ComboBox, "Size")));
    assert!(t.has((Role::TextInput, "Count")));
    wrong.set(Some("Enter a name"));
    t.settle();
    let input = t.find((Role::TextInput, "Name"));
    assert!(input.is_invalid && t.has("Enter a name") && !t.has("As on the door"));
    assert_eq!(input.description, "Enter a name");
    t.click((Role::TextInput, "Name"));
    t.write("Ada");
    assert_eq!(name.get(), "Ada");
    // The label beside a control starts at its left.
    let (label, count) = (t.find("Count"), t.find((Role::TextInput, "Count")));
    assert_eq!(count.rect[0] - label.rect[0], 92.);
}

#[test]
fn a_mistake_is_at_the_input_inside_of_a_control() {
    let (size, wrong) = (Value::new(1), Value::new(None::<&str>));
    let mut t = page({
        let (size, wrong) = (size.clone(), wrong.clone());
        move |ui| {
            let size_field = field("Size").help("In points").error(&wrong);
            size_field.show(ui, |ui| {
                ui.add(number_field(&size));
            });
            let choice = field("Choice").error(&wrong);
            choice.show(ui, |ui| {
                ui.add(select(&size).option(1, "one"));
            });
            // Without a field.
            let mistake = wrong.clone();
            ui.add(number_field(&size).label("Alone"))
                .bind_accessibility_invalid(move |_| mistake.with(Option::is_some));
        }
    });
    let all = [
        (Role::TextInput, "Size"),
        (Role::ComboBox, "Choice"),
        (Role::TextInput, "Alone"),
    ];
    assert!(all.iter().all(|what| !t.find(*what).is_invalid));
    wrong.set(Some("Too small"));
    t.settle();
    for what in all {
        assert!(t.find(what).is_invalid, "{what:?}");
    }
    assert_eq!(t.find(all[0]).description, "Too small");
    // The frame around it says nothing, so nobody hears it twice.
    let count = t.find_all("Too small").len();
    assert_eq!(count, 2);
    wrong.set(None);
    t.settle();
    assert!(all.iter().all(|what| !t.find(*what).is_invalid));
}
