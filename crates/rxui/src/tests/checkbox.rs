use super::testing::{Log, page};
use crate::controls::{checkbox, disclosure, progress, spinner, switch};
use crate::{Checked, Find, Key, Role, Value};
use std::time::Duration;

#[test]
fn a_press_on_a_mixed_box_turns_it_on() {
    let some = Value::new(Checked::Mixed);
    let mut t = page({
        let some = some.clone();
        move |ui| {
            ui.add(checkbox(&some, "All files"));
        }
    });
    assert_eq!(
        t.find((Role::CheckBox, "All files")).checked,
        Some(Checked::Mixed)
    );
    t.click("All files");
    assert_eq!(some.get(), Checked::Yes);
    t.click("All files");
    assert_eq!(some.get(), Checked::No);
    some.set(Checked::Mixed);
    t.settle();
    assert_eq!(t.find(Role::CheckBox).checked, Some(Checked::Mixed));
}

#[test]
fn a_switch_takes_a_click_and_space() {
    let (on, may, log) = (Value::new(false), Value::new(true), Log::default());
    let mut t = page({
        let (on, may, log) = (on.clone(), may.clone(), log.clone());
        move |ui| {
            let (set, may, log) = (on.clone(), may.clone(), log.clone());
            let ask = ui.listener(move |_, new, _| {
                log.add(new);
                if may.get() {
                    set.set(new);
                }
            });
            ui.add(switch(&on, "Wi-Fi").on_propose(ask));
        }
    });
    t.click((Role::Switch, "Wi-Fi"));
    assert_eq!(t.find(Role::Switch).checked, Some(Checked::Yes));
    // Enter is for the default button of a dialog.
    assert!(!t.key(Key::Enter));
    t.key(Key::Char(' '));
    assert_eq!((on.get(), log.take().as_str()), (false, "true false"));
    may.set(false);
    t.click("Wi-Fi");
    assert_eq!((on.get(), log.take().as_str()), (false, "true"));
}

#[test]
fn a_disclosure_says_whether_it_is_open() {
    let open = Value::new(false);
    let mut t = page({
        let open = open.clone();
        move |ui| {
            ui.add(disclosure(&open, "Advanced"));
            let open = open.clone();
            ui.when(
                move |_| open.get(),
                |_, ui| {
                    ui.label("inside");
                },
            );
        }
    });
    let expanded = |t: &crate::TestUi<_>| t.find((Role::Button, "Advanced")).expanded;
    assert_eq!((expanded(&t), t.has("inside")), (Some(false), false));
    t.click("Advanced");
    assert_eq!((expanded(&t), t.has("inside")), (Some(true), true));
    assert!(t.key(Key::Enter));
    assert!(!t.has("inside"));
}

#[test]
fn a_progress_stays_in_its_limits() {
    let part = Value::new(0.25);
    let mut t = page({
        let part = part.clone();
        move |ui| {
            ui.add(progress(&part)).accessibility_label("Upload");
        }
    });
    for (now, shown) in [(0.25, 0.25), (7., 1.), (-1., 0.), (f32::NAN, 0.)] {
        part.set(now);
        t.settle();
        let bar = t.find((Role::Progress, "Upload"));
        assert_eq!(bar.number, Some(shown));
    }
}

#[test]
fn a_spinner_turns_only_while_it_exists() {
    let busy = Value::new(true);
    let mut t = page({
        let busy = busy.clone();
        move |ui| {
            let busy = busy.clone();
            ui.when(
                move |_| busy.get(),
                |_, ui| {
                    ui.add(spinner());
                },
            );
        }
    });
    let before = t.picture(1.);
    t.advance(Duration::from_millis(350));
    let same = (0..400 * 400).all(|i| {
        let at = [i % 400, i / 400];
        before.pixel(at) == t.picture(1.).pixel(at)
    });
    assert!(!same);
    assert!(t.has(Find::from((Role::Progress, "Loading"))));
    busy.set(false);
    t.settle();
    assert!(!t.has(Role::Progress));
}
