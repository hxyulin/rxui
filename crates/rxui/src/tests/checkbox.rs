use super::testing::{Log, Page, page};
use crate::controls::{checkbox, disclosure, indeterminate_progress, progress, spinner, switch};
use crate::{Checked, Find, Key, Role, SystemState, TestUi, Value};
use std::time::Duration;

#[test]
fn only_enabled_controls_light_up_under_the_pointer() {
    let mut t = page(|ui| {
        ui.column().padding(12.).gap(8.).show(|ui| {
            let on = Value::new(false);
            ui.add(checkbox(&on, "Wrap"));
            ui.add(switch(&on, "Sync"));
            ui.add(checkbox(&on, "Locked")).disabled(true);
        });
    });
    let rest = t.picture(1.);
    for name in ["Wrap", "Sync", "Locked"] {
        let item = t.find(name);
        t.window().pointer_moved(item.center());
        t.settle();
        assert_eq!(
            t.picture(1.).pixels == rest.pixels,
            name == "Locked",
            "{name}"
        );
    }
}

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
            ui.add(switch(&on, "Wi-Fi").on_propose(ui, move |_, new, _| {
                log.add(new);
                if may.get() {
                    set.set(new);
                }
            }));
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

/// The first pixel of the part that moves, in a bar at the top left of the page.
fn part_of_bar(t: &mut TestUi<Page>) -> u32 {
    let picture = t.picture(1.);
    // In the middle of the end of the bar, the part is not there while it is in the middle.
    let accent = (0..200).filter(|x| {
        let [r, _, b, _] = picture.pixel([*x, 3]);
        b > r + 60
    });
    accent.min().expect("the part is in the bar")
}
#[test]
fn a_bar_without_a_number_moves_unless_the_user_wants_no_motion() {
    let busy = Value::new(true);
    let mut t = page({
        let busy = busy.clone();
        move |ui| {
            let busy = busy.clone();
            ui.when(
                move |_| busy.get(),
                |_, ui| {
                    ui.add(indeterminate_progress());
                },
            );
        }
    });
    let bar = t.find((Role::Progress, "Loading"));
    assert_eq!((bar.rect[2], bar.rect[3], bar.number), (200., 6., None));
    let mut places = Vec::new();
    for _ in 0..8 {
        t.advance(Duration::from_millis(500));
        places.push(part_of_bar(&mut t));
    }
    let [least, most] = [places.iter().min(), places.iter().max()].map(|p| *p.unwrap());
    assert!(least < 40 && most > 100 && most <= 140, "{places:?}");
    t.set_system(SystemState {
        reduce_motion: true,
        ..SystemState::default()
    });
    t.advance(Duration::from_millis(2500));
    assert_eq!(part_of_bar(&mut t), 70);
    t.advance(Duration::from_millis(400));
    assert_eq!(part_of_bar(&mut t), 70);
    busy.set(false);
    t.settle();
    assert!(!t.has(Role::Progress));
}
