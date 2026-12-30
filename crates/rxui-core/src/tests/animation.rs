//! Movements of values and elements.
use super::{docking::Desk, *};
use crate::{
    ListValue, Movable, Pose, Role, Spring, SystemState, TestUi, Theme, Ui, Value,
    scene::{Color, Space},
    theme,
};
use std::time::Duration;

const FRAME: Duration = Duration::from_millis(16);

#[derive(Default)]
struct Page {
    fade: Value<f32>,
    width: Value<f32>,
    by: Value<[f32; 2]>,
    is_on: Value<bool>,
    is_off: Value<bool>,
    shown: Value<bool>,
    rows: ListValue<u32>,
    log: Value<Vec<&'static str>>,
    text: Value<String>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.label("value").opacity(&self.fade).translate(&self.by);
            ui.block()
                .key("wide")
                .width(&self.width)
                .height(10.)
                .background(Color::rgba(1, 2, 3, 255));
            ui.row()
                .key("box")
                .width(50.)
                .height(10.)
                .transition(Spring::default())
                .bind_background(|this| match this.is_on.get() {
                    true => Color::rgba(255, 255, 255, 255),
                    false => Color::theme(0),
                })
                .bind_opacity(|this| if this.is_on.get() { 1. } else { 0.5 })
                .bind_translate(|this| [if this.is_on.get() { 40. } else { 0. }, 0.])
                .bind_disabled(|this| this.is_off.get())
                .show(|ui| {
                    ui.label("in");
                });
            ui.when(
                |this| this.shown.get(),
                |this, ui| {
                    ui.on_unmount(|this, _| this.log.update(|log| log.push("gone")));
                    ui.row()
                        .transition(Spring::default())
                        .enter_from(Pose::FADED.with_offset([0., 8.]))
                        .exit_to(Pose::FADED)
                        .show(|ui| {
                            ui.button("note")
                                .on_click(|this, _| this.log.update(|log| log.push("click")));
                            ui.text_input(&this.text).width(50.);
                        });
                },
            );
            ui.scroll().width(100.).height(50.).show(|ui| {
                ui.each(&self.rows, |ui| {
                    ui.row()
                        .height(20.)
                        .enter_from(Pose::offset([-30., 0.]))
                        .exit_to(Pose::FADED)
                        .show(|ui| {
                            ui.text(|_, row, out| write!(out, "row {}", **row));
                        });
                });
            });
            ui.label("last");
        });
    }
}
fn page() -> TestUi<Page> {
    let page = Page {
        fade: Value::new(1.),
        width: Value::new(10.),
        rows: ListValue::from_iter(0..2),
        text: Value::new("typed".into()),
        ..Page::default()
    };
    TestUi::new(page, [300., 300.])
}
fn element<V: View>(t: &mut TestUi<V>, text: &str) -> u32 {
    let tree = &t.window().tree;
    let mut all = 0..tree.heads.len() as u32;
    let is_it = |e: &u32| tree.texts[*e as usize].as_str() == text && tree.is_here(*e);
    all.find(is_it).expect("an element has the text")
}
fn boxed(t: &mut TestUi<Page>) -> u32 {
    let e = element(t, "in");
    t.window().tree.links[e as usize].parent
}
/// The table entry of the group around an element.
fn space<V: View>(t: &mut TestUi<V>, e: u32) -> Space {
    let tree = &t.window().tree;
    tree.scene.table.spaces[tree.spaces_of(e)[0] as usize]
}
fn left<V: View>(t: &mut TestUi<V>) -> Vec<u32> {
    let tree = &t.window().tree;
    let mut all: Vec<_> = tree.running.keys().copied().collect();
    all.retain(|e| tree.has_left(*e));
    all.sort_unstable();
    all
}
fn is_idle<V: View>(t: &mut TestUi<V>) -> bool {
    let window = t.window();
    window.tree.running.is_empty()
        && window.moves_at().is_none()
        && crate::animation::next().is_none()
        && !window.needs_frame()
}
fn run<V: View>(t: &mut TestUi<V>, frames: u32) {
    for _ in 0..frames {
        t.advance(FRAME);
    }
}

#[test]
fn a_value_moves_with_its_followers_and_stops() {
    let mut t = page();
    let e = element(&mut t, "value");
    t.read(|p| p.fade.animate_to(0., Spring::default()));
    t.settle();
    assert_eq!(space(&mut t, e).opacity, 1.);
    let mut last = 1.;
    for _ in 0..10 {
        t.advance(FRAME);
        let now = space(&mut t, e).opacity;
        assert!(now < last, "{now} after {last}");
        last = now;
    }
    // It turns back without a jump.
    t.read(|p| p.fade.animate_to(1., Spring::default()));
    t.advance(Duration::from_millis(1));
    assert!((space(&mut t, e).opacity - last).abs() < 0.02);
    run(&mut t, 60);
    assert_eq!(space(&mut t, e).opacity, 1.);
    assert!(is_idle(&mut t));
}

#[test]
fn setting_a_value_ends_its_movement() {
    let mut t = page();
    t.read(|p| p.width.animate_to(100., Spring::default()));
    run(&mut t, 4);
    let now = t.read(|p| p.width.get());
    assert!(now > 10. && now < 100., "{now}");
    assert_eq!(t.find(crate::Find::key("wide")).rect[2], now);
    t.update(|p, _| p.width.set(20.));
    run(&mut t, 4);
    assert_eq!(t.read(|p| p.width.get()), 20.);
    assert!(is_idle(&mut t));
}

#[test]
fn springs_reach_their_target_in_each_kind() {
    for damping in [0.2, 0.7, 1., 1.5] {
        let value = Value::new([0_f32, 5.]);
        value.animate_to(
            [100., -5.],
            Spring::new(Duration::from_millis(200), damping),
        );
        let mut most = 0_f32;
        let start = crate::timer::now();
        for n in 1..400 {
            crate::timer::set_now(start + n * FRAME);
            crate::animation::step_values();
            most = most.max(value.get()[0]);
        }
        assert_eq!(value.get(), [100., -5.], "{damping}");
        assert_eq!(most > 101., damping < 1., "{damping}: {most}");
        assert_eq!(crate::animation::next(), None);
    }
    // Without a response, it is there at once.
    let value = Value::new(0_f32);
    value.animate_to(1., Spring::new(Duration::ZERO, 1.));
    crate::timer::set_now(crate::timer::now() + FRAME);
    crate::animation::step_values();
    assert_eq!(value.get(), 1.);
}

#[test]
fn a_transition_moves_the_picture_and_not_the_state() {
    let mut t = page();
    t.window()
        .set_theme(Theme::dark().with_color(theme::BACKGROUND, Color::rgb(0, 0, 0)));
    t.settle();
    let e = boxed(&mut t);
    let color = |t: &mut TestUi<Page>| {
        let tree = &t.window().tree;
        tree.shown_color(e, 0, tree.style(e).look.background)
    };
    assert_eq!(space(&mut t, e).opacity, 0.5);
    let x = space(&mut t, e).offset[0];
    t.update(|p, _| p.is_on.set(true));
    assert_eq!(space(&mut t, e).opacity, 0.5);
    run(&mut t, 5);
    let now = space(&mut t, e);
    assert!(now.opacity > 0.5 && now.opacity < 1., "{now:?}");
    assert!(now.offset[0] > x && now.offset[0] < x + 40., "{now:?}");
    let Color(gray) = color(&mut t);
    assert!((20..240).contains(&(gray & 255)), "{gray:x}");
    // The element is at its new place for the pointer.
    let place = t.find("in").rect;
    assert_eq!(place[0], x + 40.);
    run(&mut t, 60);
    let now = space(&mut t, e);
    assert_eq!((now.opacity, now.offset[0]), (1., x + 40.));
    assert_eq!(color(&mut t), Color::rgba(255, 255, 255, 255));
    assert!(is_idle(&mut t));
    // A disabled element becomes paler with the same transition.
    t.update(|p, _| p.is_off.set(true));
    run(&mut t, 3);
    let now = space(&mut t, e).opacity;
    assert!(now < 1. && now > 0.4, "{now}");
    run(&mut t, 60);
    assert_eq!(space(&mut t, e).opacity, 0.4);
}

#[test]
fn a_running_transition_writes_no_element() {
    let mut t = page();
    let e = boxed(&mut t);
    t.update(|p, _| p.is_off.set(true));
    for _ in 0..5 {
        let before = space(&mut t, e);
        // Without the helper, which draws until nothing is left.
        let time = crate::timer::now() + FRAME;
        t.window().set_time(time);
        let counts = t.window().frame(&mut FakeText::default());
        assert_eq!((counts.bindings, counts.parts, counts.laid_out), (0, 0, 0));
        let frame = t.window().scene();
        assert!(frame.writes.is_empty());
        assert_eq!(frame.changed_spaces.len(), 1);
        assert_ne!(space(&mut t, e), before);
    }
}

#[test]
fn an_element_enters_and_leaves_a_picture() {
    let mut t = page();
    t.update(|p, _| p.shown.set(true));
    let note = element(&mut t, "note");
    let e = t.window().tree.links[note as usize].parent;
    let y = t.find("note").rect[1];
    let first = space(&mut t, e);
    assert_eq!((first.opacity, first.offset[1]), (0., y + 8.));
    // The pointer finds it already.
    t.click("note");
    assert_eq!(t.read(|p| p.log.update(std::mem::take)), ["click"]);
    run(&mut t, 60);
    assert_eq!(
        (space(&mut t, e).opacity, space(&mut t, e).offset[1]),
        (1., y)
    );
    assert!(is_idle(&mut t));

    let last = t.find("last").rect[1];
    t.update(|p, _| p.shown.set(false));
    // It is gone, others take its place, and a picture stays.
    assert_eq!(t.read(|p| p.log.update(std::mem::take)), ["gone"]);
    assert!(!t.has("note") && t.find("last").rect[1] < last);
    let [picture] = left(&mut t)[..] else {
        panic!("there is one picture")
    };
    let start = space(&mut t, picture);
    assert_eq!((start.opacity, start.offset[1]), (1., y));
    let texts = |t: &mut TestUi<Page>| {
        let tree = &t.window().tree;
        let inside = |e: &u32| tree.is_inside(*e, picture);
        let all = (0..tree.heads.len() as u32).filter(inside);
        all.map(|e| tree.texts[e as usize].as_str().to_owned())
            .collect::<String>()
    };
    assert_eq!(texts(&mut t), "notetyped");
    let at = [start.offset[0] + 2., y + 2.];
    let hit = t.window().tree.hit(at);
    assert!(hit.is_none_or(|e| !t.window().tree.is_inside(e, picture)));
    run(&mut t, 5);
    let now = space(&mut t, picture).opacity;
    assert!(now > 0. && now < 1., "{now}");
    run(&mut t, 60);
    assert!(left(&mut t).is_empty() && is_idle(&mut t));
}

#[test]
fn rows_leave_inside_of_their_area_and_leave_no_memory() {
    let mut t = page();
    let area = t.find((Role::Label, "row 0")).rect;
    let size = t.window().tree.heads.len();
    for n in 0..20 {
        t.update(|p, _| {
            p.rows.remove_at(0);
            p.rows.push(n);
        });
        let [picture] = left(&mut t)[..] else {
            panic!("there is one picture")
        };
        let clip = space(&mut t, picture).clip;
        assert_eq!([clip[1], clip[3]], [area[1], area[1] + 50.]);
        run(&mut t, 60);
        assert!(is_idle(&mut t));
        // The first pictures make room for all later ones.
        if n > 1 {
            assert!(t.window().tree.heads.len() <= size + 8);
        }
    }
    // At the start of the window, nothing entered.
    let mut t = page();
    assert!(is_idle(&mut t));
    // A change of the size ends pictures.
    t.update(|p, _| drop(p.rows.remove_at(0)));
    t.resize([200., 200.]);
    assert!(left(&mut t).is_empty());
}

#[test]
fn less_motion_ends_everything_at_once() {
    let mut t = page();
    t.read(|p| p.fade.animate_to(0., Spring::default()));
    t.update(|p, _| p.is_on.set(true));
    run(&mut t, 2);
    t.set_system(SystemState {
        reduce_motion: true,
        ..SystemState::default()
    });
    t.advance(FRAME);
    assert_eq!(t.read(|p| p.fade.get()), 0.);
    assert!(is_idle(&mut t));
    t.read(|p| p.fade.animate_to(1., Spring::default()));
    t.update(|p, _| p.shown.set(true));
    assert_eq!(t.read(|p| p.fade.get()), 1.);
    t.update(|p, _| p.shown.set(false));
    assert!(left(&mut t).is_empty() && is_idle(&mut t));
}

struct Room(Movable, Value<bool>);
impl View for Room {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.1.get(),
            |this, ui| {
                ui.movable(&this.0);
            },
        );
    }
}
#[test]
fn a_transition_goes_on_in_another_window() {
    let page = Entity::new(Page::default());
    let content = Movable::new(&page);
    let rooms = [true, false].map(|on| Entity::new(Room(content.clone(), Value::new(on))));
    let mut desk = Desk::default();
    let ids = [0, 1].map(|i| desk.open(&rooms[i], [300., 300.], 1.));
    let mut time = Duration::from_secs(1);
    let mut advance = |desk: &mut Desk| {
        time += FRAME;
        for id in ids {
            desk.on(id).set_time(time);
        }
        desk.frames(false);
    };
    advance(&mut desk);
    page.update(|p, _| p.is_on.set(true));
    page.update(|p, _| p.shown.set(true));
    advance(&mut desk);
    assert!(!desk.on(ids[0]).tree.running.is_empty());
    rooms[0].update(|r, _| r.1.set(false));
    rooms[1].update(|r, _| r.1.set(true));
    advance(&mut desk);
    // The new window shows the new state.
    assert!(desk.on(ids[0]).tree.running.is_empty());
    page.update(|p, _| p.is_on.set(false));
    advance(&mut desk);
    assert!(!desk.on(ids[1]).tree.running.is_empty());
    for _ in 0..60 {
        advance(&mut desk);
    }
    for id in ids {
        assert!(!desk.on(id).needs_frame() && desk.on(id).tree.running.is_empty());
    }
    desk.check_screens("after all movements");
}

#[test]
fn random_changes_leave_nothing_behind() {
    use super::layout::Random;
    let mut t = page();
    t.window().set_checks(false);
    let mut r = Random(7);
    for step in 0..600 {
        t.read(|p| match r.below(8) {
            0 => p.shown.toggle(),
            1 => p.is_on.toggle(),
            2 => p.is_off.toggle(),
            3 => p
                .fade
                .animate_to(r.below(10) as f32 / 9., Spring::default()),
            4 => p.by.animate_to([r.below(50) as f32, 0.], Spring::default()),
            5 => drop(p.rows.push(step)),
            6 if !p.rows.is_empty() => {
                drop(p.rows.remove_at(r.below(p.rows.len() as u32) as usize))
            }
            _ => {}
        });
        t.settle();
        t.window().tree.check_scene();
        run(&mut t, r.below(4));
        t.window().tree.check_scene();
    }
    run(&mut t, 80);
    assert!(is_idle(&mut t));
    let tree = &t.window().tree;
    let live = tree.heads.iter().enumerate().filter(|(_, h)| h.birth != 0);
    let lost = live.filter(|(e, _)| !tree.is_here(*e as u32)).count();
    assert_eq!(lost, 0);
}

#[test]
fn an_animation_starts_before_the_time_passes() {
    let mut t = page();
    // Nothing shows this change before the time passes.
    t.read(|page| page.shown.set(true));
    t.advance(Duration::from_secs(2));
    let shown = t.picture(1.).pixels;
    t.advance(Duration::from_secs(2));
    assert!(shown == t.picture(1.).pixels, "it still moves");
}

#[test]
fn curves_solve_for_time_and_allow_overshoot() {
    use crate::Easing;
    assert!((Easing::EASE_IN_OUT.sample(0.25) - 0.1291619).abs() < 1e-6);
    assert_eq!(Easing::LINEAR.sample(-1.), 0.);
    assert_eq!(Easing::LINEAR.sample(2.), 1.);
    assert_eq!(Easing::EASE_IN.at(Duration::ZERO, Duration::ZERO), 1.);
    assert!(Easing::cubic_bezier([-0.1, 0.], [1., 1.]).is_none());
    assert!(Easing::cubic_bezier([0., 0.], [1., f32::NAN]).is_none());
    let flat = Easing::cubic_bezier([1., 2.], [0., 2.]).unwrap();
    assert_eq!(flat.sample(0.5), 1.625);
    assert!((flat.sample(0.500001) - 1.63).abs() < 0.001);
}

#[test]
fn timed_values_restart_from_the_current_position_and_stop_on_time() {
    use crate::Easing;
    let mut t = page();
    let fade = t.read(|p| p.fade.clone());
    fade.animate_over(0., FRAME * 4, Easing::LINEAR);
    t.advance(FRAME);
    assert_eq!(fade.get(), 0.75);
    fade.animate_over(1., FRAME * 2, Easing::LINEAR);
    t.advance(FRAME);
    assert_eq!(fade.get(), 0.875);
    t.advance(FRAME);
    assert_eq!(fade.get(), 1.);
    assert!(is_idle(&mut t));
    fade.animate_over(0., FRAME * 4, Easing::EASE_OUT);
    t.advance(FRAME);
    fade.animate_over(0.5, Duration::ZERO, Easing::LINEAR);
    assert_eq!(fade.get(), 0.5);
    t.advance(FRAME * 5);
    assert_eq!(fade.get(), 0.5);
    t.set_system(SystemState {
        reduce_motion: true,
        ..Default::default()
    });
    fade.animate_over(1., FRAME, Easing::LINEAR);
    assert_eq!(fade.get(), 1.);
}

#[test]
fn timed_pose_and_color_finish_together() {
    struct Timed(Value<bool>);
    impl View for Timed {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label("timed")
                .transition_over(FRAME * 2, crate::Easing::LINEAR)
                .bind_opacity(|this| if this.0.get() { 0. } else { 1. })
                .bind_background(|this| Color::rgba(if this.0.get() { 255 } else { 0 }, 0, 0, 255));
        }
    }
    let mut t = TestUi::new(Timed(Value::new(false)), [100., 100.]);
    let e = element(&mut t, "timed");
    t.update(|p, _| p.0.set(true));
    t.advance(FRAME);
    assert_eq!(space(&mut t, e).opacity, 0.5);
    t.advance(FRAME);
    assert_eq!(space(&mut t, e).opacity, 0.);
    assert!(is_idle(&mut t));
}
