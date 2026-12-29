use super::testing::{Log, Page, page};
use crate::controls::{NumberField, number_field};
use crate::{Key, Role, TestUi, Ui, Value};
use std::time::Duration;

fn logged(
    value: &Value<f64>,
    log: &Log,
    set: impl Fn(NumberField<f64>) -> NumberField<f64> + 'static,
) -> TestUi<Page> {
    let (value, log) = (value.clone(), log.clone());
    page(move |ui: &mut Ui<'_, Page>| {
        let (now, asked, done) = (value.clone(), log.clone(), log.clone());
        ui.label("Size");
        ui.add(
            set(number_field(&value))
                .on_propose(ui, move |_, new, _| {
                    asked.add(new);
                    now.set(new);
                })
                .on_commit(ui, move |_, new, _| done.add(format!("={new}"))),
        )
        .key("size");
        ui.button("next");
    })
}
fn text(t: &TestUi<Page>) -> String {
    t.find((Role::TextInput, "Size")).text.clone()
}
/// Writes in place of what is there.
fn write(t: &mut TestUi<Page>, new: &str) {
    t.click((Role::TextInput, "Size"));
    t.key(crate::KeyEvent::from(Key::Char('a')).with_command());
    t.write(new);
}

#[test]
fn a_float_keeps_fractions_without_a_step_or_precision() {
    let value = Value::new(0.25);
    let mut t = logged(&value, &Log::default(), |f| f.range(0., 1.));
    assert_eq!(text(&t), "0.25");
    write(&mut t, "0.4");
    t.key(Key::Enter);
    assert_eq!(value.get(), 0.4);
    assert_eq!(text(&t), "0.4");
    write(&mut t, "1.2");
    t.key(Key::Tab);
    assert_eq!(value.get(), 1.);
}

#[test]
fn the_upper_limit_also_contributes_to_step_precision() {
    let value = Value::new(0.75);
    let t = logged(&value, &Log::default(), |f| f.range(0., 0.75).step(0.1));
    assert_eq!(text(&t), "0.75");
}

#[test]
fn an_explicit_precision_still_rounds_the_draft() {
    let value = Value::new(0.);
    let mut t = logged(&value, &Log::default(), |f| f.decimals(2));
    write(&mut t, "0.123");
    t.key(Key::Enter);
    assert_eq!(value.get(), 0.12);
    assert_eq!(text(&t), "0.12");
}

#[test]
fn what_the_user_writes_is_a_draft() {
    let (value, log) = (Value::new(12.), Log::default());
    let mut t = logged(&value, &log, |f| f.range(6., 72.).step(0.5));
    assert_eq!(text(&t), "12.0");
    write(&mut t, "20.26");
    assert_eq!((text(&t).as_str(), log.take().as_str()), ("20.26", ""));
    assert!(t.key(Key::Enter));
    assert_eq!(
        (text(&t).as_str(), log.take().as_str()),
        ("20.3", "20.3 =20.3")
    );
    // Without a draft, Enter and Escape are for the dialog around.
    assert!(!t.key(Key::Enter) && !t.key(Key::Escape));
    write(&mut t, "1000");
    t.key(Key::Tab);
    assert_eq!((text(&t).as_str(), log.take().as_str()), ("72.0", "72 =72"));
    write(&mut t, "many");
    t.key(Key::Enter);
    assert_eq!((text(&t).as_str(), log.take().as_str()), ("72.0", ""));
    write(&mut t, "8");
    assert!(t.key(Key::Escape));
    assert_eq!((text(&t).as_str(), log.take().as_str()), ("72.0", ""));
}

#[test]
fn keys_step_from_the_draft() {
    let (value, log) = (Value::new(0.), Log::default());
    let mut t = logged(&value, &log, |f| f.step(0.1));
    write(&mut t, "2");
    t.key(Key::Up);
    assert_eq!(log.take(), "2.1 =2.1");
    t.key(Key::PageDown);
    t.key(Key::PageDown);
    t.key(Key::PageDown);
    t.key(Key::Up);
    assert_eq!(text(&t), "-0.8");
    value.set(0.1);
    t.key(Key::Down);
    // No negative zero.
    assert_eq!(
        (text(&t).as_str(), value.get().is_sign_negative()),
        ("0.0", false)
    );
}

#[test]
fn a_held_button_repeats_and_keeps_the_focus() {
    let (value, log) = (Value::new(1.), Log::default());
    let mut t = logged(&value, &log, |f| f);
    t.click("next");
    let [x, y, width, height] = t.find(crate::Find::key("size")).rect;
    let up = [x + width - 8., y + height * 0.25];
    t.window().pointer_moved(up);
    t.window().pointer_pressed(crate::PointerButton::Primary);
    t.settle();
    assert_eq!(log.take(), "2");
    t.advance(Duration::from_millis(390));
    assert_eq!(log.take(), "");
    t.advance(Duration::from_millis(20));
    t.advance(Duration::from_millis(60));
    t.advance(Duration::from_millis(60));
    assert_eq!(log.take(), "3 4 5");
    t.window().pointer_released(crate::PointerButton::Primary);
    t.settle();
    assert_eq!(log.take(), "=5");
    t.advance(Duration::from_secs(1));
    assert_eq!(log.take(), "");
    assert_eq!(t.focused().unwrap().text, "next");
    t.click_at([up[0], y + height * 0.75]);
    assert_eq!(value.get(), 4.);
}

#[test]
fn integers_have_no_decimals() {
    let port = Value::new(8080_u16);
    let mut t = page({
        let port = port.clone();
        move |ui| {
            ui.add(number_field(&port).label("Port"));
        }
    });
    t.click((Role::TextInput, "Port"));
    t.key(crate::KeyEvent::from(Key::Char('a')).with_command());
    t.write("99999");
    t.key(Key::Enter);
    assert_eq!(port.get(), u16::MAX);
    assert_eq!(t.find(Role::TextInput).number, Some(65535.));
    t.click((Role::TextInput, "Port"));
    t.key(crate::KeyEvent::from(Key::Char('a')).with_command());
    t.write("80.6");
    t.key(Key::Enter);
    assert_eq!(port.get(), 81);
}
