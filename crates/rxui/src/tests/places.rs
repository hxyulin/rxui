//! The controls in the rows of a list and in a dialog.
use super::testing::Log;
use crate::controls::{checkbox, combobox, number_field, radio, segmented, select, slider, switch};
use crate::{Find, Key, KeyEvent, ListValue, Role, Row, TestUi, Ui, Value, View};

struct Channel {
    on: Value<bool>,
    gain: Value<f32>,
    mode: Value<u32>,
    size: Value<u32>,
}
struct Channels(ListValue<Channel>);
impl View for Channels {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.0, 32., |ui| {
            ui.row().show(|ui| {
                ui.add(|_, c| switch(&c.on, "On"));
                ui.add(|_, c| slider(&c.gain).step(0.5));
                ui.add(|_, c| segmented(&c.mode).option(0, "A").option(1, "B"));
                ui.add(|_, c| select(&c.mode).option(0, "Wide").option(1, "Narrow"));
                ui.add(|_, c| number_field(&c.size));
            });
        });
    }
}
#[test]
fn each_row_has_its_own_controls() {
    let channels = ListValue::from_iter((0..100).map(|i| Channel {
        on: Value::new(false),
        gain: Value::new(0.),
        mode: Value::new(0),
        size: Value::new(i),
    }));
    let mut t = TestUi::new(Channels(channels.clone()), [800., 320.]);
    let second = |role: Role| Find::from(role).nth(1);
    t.click(second(Role::Switch));
    t.click(second(Role::Slider));
    t.click(Find::from((Role::RadioButton, "B")).nth(1));
    t.click(second(Role::TextInput));
    t.write("7");
    t.key(Key::Up);
    // Only the popup of the second row opens.
    t.click(second(Role::ComboBox));
    assert_eq!(t.find_all(Role::ListBox).len(), 1);
    t.click((Role::Option, "Wide"));
    let now = |at: usize| {
        let row = channels.get_at(at).unwrap();
        (row.on.get(), row.gain.get(), row.mode.get(), row.size.get())
    };
    assert_eq!(now(0), (false, 0., 0, 0));
    assert_eq!(now(1), (true, 0.5, 0, 18));
    assert_eq!(now(2), (false, 0., 0, 2));
    assert_eq!(t.warnings(), []);
}

/// The draft of a number field goes with its key.
struct Sizes {
    order: Value<Vec<u32>>,
    size: Value<u32>,
}
impl View for Sizes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| {
            ui.column().show(|ui| {
                for id in this.order.get() {
                    ui.add_keyed(id, number_field(&this.size).label(format!("{id}")));
                }
            });
        });
    }
}
#[test]
fn a_draft_follows_the_key() {
    let order = Value::new(vec![1, 2]);
    let mut t = TestUi::new(
        Sizes {
            order: order.clone(),
            size: Value::new(5),
        },
        [200., 200.],
    );
    t.click((Role::TextInput, "1"));
    t.write("9");
    let draft = t.find((Role::TextInput, "1")).text;
    order.set(vec![2, 1]);
    t.settle();
    assert_eq!(t.find((Role::TextInput, "1")).text, draft);
    assert_eq!(t.find((Role::TextInput, "2")).text, "5");
    assert_eq!(t.focused().unwrap().name, "1");
}

struct Form {
    open: Value<Option<()>>,
    on: Value<bool>,
    unit: Value<u32>,
    size: Value<f32>,
    names: ListValue<String>,
    log: Log,
}
impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("outside");
        ui.dialog(&self.open, |this, (), ui| {
            ui.column().width(300.).show(|ui| {
                ui.add(checkbox(&this.on, "Wrap"));
                ui.add(radio(&this.unit).option(1, "one").option(2, "two"));
                ui.add(number_field(&this.size).label("Size"));
                ui.add(select(&this.unit).option(1, "first").option(2, "last"));
                let choose = ui.listener(|this, name: Row<String>, _| this.log.add(&*name));
                ui.add(combobox(&this.names, String::clone).on_choose(choose));
                ui.button("Save")
                    .default_button()
                    .on_click(|this, _| this.log.add("saved"));
            });
        });
    }
}
#[test]
fn enter_and_escape_reach_the_dialog_only_if_a_control_does_not_need_them() {
    let (open, log) = (Value::new(Some(())), Log::default());
    let form = Form {
        open: open.clone(),
        on: Value::new(false),
        unit: Value::new(1),
        size: Value::new(1.),
        names: ListValue::from(["Ada".to_owned(), "Grace".to_owned()]),
        log: log.clone(),
    };
    let mut t = TestUi::new(form, [500., 400.]);
    let enter = |t: &mut TestUi<Form>| {
        t.key(Key::Enter);
        log.take()
    };
    t.click("Wrap");
    assert_eq!(enter(&mut t), "saved");
    t.click("two");
    assert_eq!(enter(&mut t), "saved");
    t.click((Role::TextInput, "Size"));
    assert_eq!(enter(&mut t), "saved");
    t.key(KeyEvent::from(Key::Char('a')).with_command());
    t.write("3");
    assert_eq!(enter(&mut t), "");
    assert_eq!(t.read(|form| form.size.get()), 3.);
    t.write("4");
    t.key(Key::Escape);
    assert!(open.get().is_some(), "it dropped the draft");
    // The trigger of a select opens its popup, and Escape closes only that.
    t.click(Find::from(Role::ComboBox).nth(0));
    assert!(t.has(Role::ListBox));
    t.key(Key::Escape);
    assert!(!t.has(Role::ListBox) && open.get().is_some());
    t.click(Find::from(Role::ComboBox).nth(1));
    t.write("gr");
    assert_eq!(enter(&mut t), "Grace");
    t.write("a");
    t.key(Key::Escape);
    assert!(open.get().is_some());
    t.key(Key::Escape);
    assert!(open.get().is_none());
    assert_eq!(t.warnings(), []);
}
