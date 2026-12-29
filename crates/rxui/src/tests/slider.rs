use super::testing::{Log, Page, page};
use crate::controls::{Slider, slider};
use crate::{Find, Key, KeyEvent, PointerButton, Role, TestUi, Ui, Value};

/// A slider with all listeners.
fn logged(
    value: &Value<f32>,
    log: &Log,
    set: impl Fn(Slider<f32>) -> Slider<f32> + 'static,
) -> TestUi<Page> {
    let (value, log) = (value.clone(), log.clone());
    page(move |ui: &mut Ui<'_, Page>| {
        let (now, asked, done) = (value.clone(), log.clone(), log.clone());
        let slider = set(slider(&value))
            .on_propose(ui, move |_, new, _| {
                asked.add(new);
                now.set(new);
            })
            .on_commit(ui, move |_, new, _| done.add(format!("={new}")));
        ui.add(slider)
            .width(116.)
            .accessibility_label("Gain")
            .key("gain");
    })
}

#[test]
fn a_press_jumps_and_a_drag_goes_on() {
    let (value, log) = (Value::new(0.), Log::default());
    let mut t = logged(&value, &log, |s| s.range(0., 10.).step(1.));
    let [x, y, ..] = t.find(Find::key("gain")).rect;
    // The way of the thumb is 100 pixels long and starts at 8.
    t.click_at([x + 8. + 52., y + 10.]);
    assert_eq!(log.take(), "5 =5");
    // A press at the thumb moves nothing, also at its edge.
    t.click_at([x + 8. + 56., y + 10.]);
    assert_eq!(log.take(), "=5");
    t.drag(Find::key("gain"), [20., 0.]);
    assert_eq!(value.get(), 7.);
    assert!(log.take().ends_with("7 =7"));
    t.drag(Find::key("gain"), [500., 0.]);
    assert_eq!(value.get(), 10.);
}

#[test]
fn escape_brings_the_number_back() {
    let (value, log) = (Value::new(0.5), Log::default());
    let mut t = logged(&value, &log, |s| s);
    let [x, y] = t.find(Find::key("gain")).center();
    t.window().pointer_moved([x, y]);
    t.window().pointer_pressed(PointerButton::Primary);
    t.window().pointer_moved([x + 30., y]);
    t.settle();
    assert!(value.get() > 0.7);
    t.key(Key::Escape);
    assert_eq!(value.get(), 0.5);
    t.window().pointer_moved([x + 40., y]);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(value.get(), 0.5);
    assert!(!log.take().contains('='));
}

#[test]
fn cancelling_a_drag_restores_the_number_without_committing() {
    let (value, log) = (Value::new(0.5), Log::default());
    let mut t = logged(&value, &log, |s| s);
    let [x, y] = t.find(Find::key("gain")).center();
    t.window().pointer_moved([x + 30., y]);
    t.window().pointer_pressed(PointerButton::Primary);
    t.settle();
    assert_ne!(value.get(), 0.5);
    t.window().pointer_cancelled(PointerButton::Primary);
    t.settle();
    assert_eq!(value.get(), 0.5);
    assert!(!log.take().contains('='));
}

#[test]
fn keys_move_by_steps() {
    let (value, log) = (Value::new(0.), Log::default());
    let mut t = logged(&value, &log, |s| s.range(-1., 1.).step(0.1));
    t.key(Key::Tab);
    for (key, now) in [
        (Key::Right, 0.1),
        (Key::Up, 0.2),
        (Key::Up, 0.3),
        (Key::Left, 0.2),
        (Key::Down, 0.1),
        (Key::PageUp, 0.3),
        (Key::PageDown, 0.1),
        (Key::Home, -1.),
        (Key::End, 1.),
        (Key::Right, 1.),
    ] {
        assert!(t.key(key));
        assert_eq!(value.get(), now, "{key:?}");
    }
    assert!(log.take().starts_with("0.1 =0.1 0.2 =0.2"));
    let mut with_alt = KeyEvent::from(Key::Left);
    with_alt.modifiers.alt = true;
    assert!(!t.key(with_alt));
    assert_eq!(t.find(Role::Slider).number, Some(1.));
}

#[test]
fn it_works_with_integers_and_strange_ranges() {
    let (count, off) = (Value::new(250_u8), Value::new(5.));
    let mut t = page({
        let (count, off) = (count.clone(), off.clone());
        move |ui| {
            ui.add(slider(&count).range(0, 255)).key("count");
            // The last step ends before the limit.
            ui.add(slider(&off).range(0., 1.).step(0.3_f64)).key("off");
        }
    });
    t.key(Key::Tab);
    t.key(Key::End);
    assert_eq!(count.get(), 255);
    t.key(Key::Left);
    assert!(count.get() < 254);
    t.key(Key::Tab);
    assert_eq!(t.find_all(Role::Slider)[1].number, Some(1.));
    t.key(Key::End);
    assert_eq!(off.get(), 0.9);
}

#[test]
fn a_disabled_slider_stays() {
    let value = Value::new(0.5);
    let mut t = page({
        let value = value.clone();
        move |ui| {
            ui.add(slider(&value)).disabled(true).key("gain");
        }
    });
    t.drag(Find::key("gain"), [60., 0.]);
    t.key(Key::Tab);
    t.key(Key::Right);
    assert_eq!(value.get(), 0.5);
}
