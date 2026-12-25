use super::testing::page;
use super::{field, number_field, select};
use crate::{Role, Value};

#[test]
fn a_field_names_and_describes_its_control() {
    let (name, wrong) = (Value::new(String::new()), Value::new(None::<&str>));
    let size = Value::new(1);
    let mut t = page({
        let (name, wrong, size) = (name.clone(), wrong.clone(), size.clone());
        move |ui| {
            let input = field("Name", |ui| {
                ui.text_input(&name);
            });
            ui.add(input.help("As on the door").error(&wrong));
            ui.add(field("Size", |ui| {
                ui.add(select(&size).option(1, "one"));
            }));
            ui.add(
                field("Count", |ui| {
                    ui.add(number_field(&size));
                })
                .beside(80.),
            );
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
