//! Handles, axes, bars and gestures of scroll areas and lists.
use super::{Test, logged};
use crate::{
    DragEvent, Element, Entity, Find, ListValue, Modifiers, Movable, PointerButton, Pose,
    RowHeight, ScrollAxes, ScrollBars, ScrollHandle, Spring, TestUi, Ui, Value, View, WheelPhase,
    scene::Color, theme, timer, tree::Kind, view::kinds,
};
use std::time::Duration;

const LEFT: PointerButton = PointerButton::Primary;

/// A log above a label that tells where the log is.
struct Log {
    lines: ListValue<u32>,
    scroll: ScrollHandle,
    shows: Value<bool>,
    stays: bool,
}
impl Log {
    fn new(count: u32, stays: bool) -> Self {
        Self {
            lines: ListValue::from_iter(0..count),
            scroll: ScrollHandle::new(),
            shows: Value::new(true),
            stays,
        }
    }
}
impl View for Log {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.shows.get(),
            |this, ui| {
                ui.scroll()
                    .height(100.)
                    .stay_at_end(this.stays)
                    .scroll_handle(&this.scroll)
                    .show(|ui| {
                        ui.each(&this.lines, |ui| {
                            ui.row().height(20.).show(|ui| {
                                ui.text(|_, line, out| out.push(&line.to_string()));
                            });
                        });
                    });
            },
        );
        ui.text(|this, out| {
            let state = match this.scroll.is_at_end() {
                true => "end",
                false => "more",
            };
            out.push(state)
        });
        ui.text(|this, out| out.push(&format!("at{}", this.scroll.offset()[1])));
    }
}
fn log(count: u32, stays: bool) -> (Test<Log>, ScrollHandle, ListValue<u32>) {
    let t = Test::new(Log::new(count, stays));
    let (scroll, lines) = t.view.peek(|v| (v.scroll.clone(), v.lines.clone()));
    (t, scroll, lines)
}
/// The visible bars.
fn shown_bars<V: View>(t: &Test<V>) -> Vec<[f32; 4]> {
    let all = t.screen.shown().into_iter();
    let bars = all.filter(|s| [theme::SCROLL_BAR, theme::SCROLL_BAR_HELD].contains(&s.color));
    bars.map(|s| s.rect).collect()
}

#[test]
fn a_handle_tells_and_moves() {
    let (mut t, scroll, lines) = log(20, false);
    // The first frame shows the sizes of its own layout.
    assert_eq!(scroll.area_size(), [400., 100.]);
    assert_eq!(scroll.content_size(), [400., 400.]);
    assert!(!scroll.is_at_end());
    assert!(t.screen.text().ends_with("more at0"));

    t.window.pointer_moved([5., 5.]);
    t.window.wheel([0., 30.]);
    let frame = t.frame();
    // Only the text with the offset runs.
    assert_eq!((frame.bindings, scroll.offset()), (1, [0., 30.]));
    assert!(t.screen.text().ends_with("more at30"));

    scroll.set_offset([0., 1000.]);
    assert!(t.text().ends_with("end at300"));
    assert!(scroll.is_at_end());
    scroll.set_offset([0., -5.]);
    assert!(t.text().ends_with("more at0"));
    // What the same frame adds counts for the end.
    lines.push(20);
    scroll.scroll_to_end();
    lines.push(21);
    assert!(t.text().ends_with("end at340"));
    // It does not stay there.
    lines.push(22);
    assert!(t.text().ends_with("more at340"));
    assert_eq!(t.frame().bindings, 0);
}
#[test]
fn a_handle_keeps_the_offset_without_an_area() {
    let (mut t, scroll, _) = log(20, false);
    let shows = t.view.peek(|v| v.shows.clone());
    scroll.set_offset([0., 70.]);
    t.frame();
    shows.set(false);
    t.frame();
    assert_eq!(scroll.offset(), [0., 70.]);
    shows.set(true);
    assert!(t.text().ends_with("more at70"));
    // A jump without an area waits for the next one.
    shows.set(false);
    t.frame();
    scroll.set_offset([0., 110.]);
    t.frame();
    shows.set(true);
    assert!(t.text().ends_with("more at110"));

    // A new window restores a position that was set before it exists.
    let log = Log::new(20, true);
    log.scroll.set_offset([0., 40.]);
    assert!(Test::new(log).text().ends_with("more at40"));
}
#[test]
fn a_log_stays_at_its_end_until_the_user_scrolls_up() {
    let (mut t, scroll, lines) = log(20, true);
    assert!(t.screen.text().ends_with("end at300"));
    lines.push(20);
    let frame = t.frame();
    assert_eq!(scroll.offset(), [0., 320.]);
    // The number of the row and the offset, but not the answer of `is_at_end`.
    assert_eq!(frame.bindings, 2);
    assert_eq!(shown_bars(&t).len(), 0, "following the end shows no bar");

    t.window.pointer_moved([5., 5.]);
    t.window.wheel([0., -10.]);
    t.frame();
    lines.push(21);
    assert!(t.text().ends_with("more at310"));
    t.window.wheel([0., 1000.]);
    t.frame();
    lines.push(22);
    assert!(t.text().ends_with("end at360"));
    // Less content is not a scroll of the user.
    (10..lines.len()).for_each(|_| drop(lines.remove_at(10)));
    assert!(t.text().ends_with("end at100"));
    (2..lines.len()).for_each(|_| drop(lines.remove_at(2)));
    assert!(t.text().ends_with("end at0"));
    (0..10).for_each(|line| _ = lines.push(line));
    assert!(t.text().ends_with("end at140"));
    // An area that leaves at the end comes back at the end.
    let shows = t.view.peek(|v| v.shows.clone());
    shows.set(false);
    t.frame();
    lines.push(1);
    shows.set(true);
    assert!(t.text().ends_with("end at160"));
}
#[test]
fn a_second_area_does_not_take_the_handle() {
    struct Two(ScrollHandle, Value<bool>);
    impl Two {
        fn area(&self, ui: &mut Ui<'_, Self>, height: f32) {
            (ui.scroll().height(50.).scroll_handle(&self.0)).show(|ui| {
                ui.row().height(height).show(|_| {});
            });
        }
    }
    impl View for Two {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.when(|this| this.1.get(), |this, ui| this.area(ui, 200.));
            self.area(ui, 300.);
        }
    }
    logged();
    let scroll = ScrollHandle::new();
    let first = Value::new(true);
    let mut t = Test::new(Two(scroll.clone(), first.clone()));
    let owner = scroll.content_size()[1];
    if cfg!(debug_assertions) {
        assert_eq!(logged().len(), 1);
    }
    t.window
        .pointer_moved([5., if owner == 200. { 60. } else { 5. }]);
    t.window.wheel([0., 20.]);
    t.frame();
    assert_eq!(scroll.offset(), [0.; 2]);
    first.set(false);
    t.frame();
    assert_eq!(scroll.content_size(), [400., 300.]);
}

/// One area whose content is a box.
struct Pane {
    content: [f32; 2],
    axes: ScrollAxes,
    bars: ScrollBars,
    scroll: ScrollHandle,
    clicks: Value<u32>,
}
impl Pane {
    fn new(content: [f32; 2], axes: ScrollAxes, bars: ScrollBars) -> Test<Self> {
        Test::new(Self {
            content,
            axes,
            bars,
            scroll: ScrollHandle::new(),
            clicks: Value::new(0),
        })
    }
}
impl View for Pane {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let area: Element<'_, _, kinds::Scroll> = ui.scroll();
        area.axes(self.axes)
            .bars(self.bars)
            .scroll_handle(&self.scroll)
            .width(200.)
            .height(100.)
            .show(|ui| {
                ui.row()
                    .width(self.content[0])
                    .height(self.content[1])
                    .background(Color::theme(1))
                    .on_click(|this, _| this.clicks.update(|c| *c += 1))
                    .show(|_| {});
            });
    }
}
fn handle(t: &Test<Pane>) -> ScrollHandle {
    t.view.peek(|v| v.scroll.clone())
}

#[test]
fn both_axes_and_shift() {
    let mut t = Pane::new([600., 400.], ScrollAxes::Both, ScrollBars::Overlay);
    let scroll = handle(&t);
    assert_eq!(scroll.content_size(), [600., 400.]);
    t.window.pointer_moved([5., 5.]);
    assert!(t.window.wheel([30., 20.]));
    t.frame();
    assert_eq!(scroll.offset(), [30., 20.]);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    t.window.set_modifiers(shift);
    t.window.wheel([0., 50.]);
    // The system of a Mac changes the axis itself.
    t.window.wheel([10., 0.]);
    t.window.set_modifiers(Modifiers::default());
    t.frame();
    assert_eq!(scroll.offset(), [90., 20.]);
    t.window.wheel([5000., 5000.]);
    t.frame();
    assert_eq!(scroll.offset(), [400., 300.]);
}
#[test]
fn one_axis_leaves_the_other_alone() {
    let mut t = Pane::new([600., 50.], ScrollAxes::Horizontal, ScrollBars::Overlay);
    let scroll = handle(&t);
    t.window.pointer_moved([5., 5.]);
    assert!(!t.window.wheel([0., 20.]), "the page around it can scroll");
    assert!(t.window.wheel([20., 0.]));
    t.frame();
    assert_eq!(scroll.offset(), [20., 0.]);
    assert!(!scroll.is_at_end());
    scroll.scroll_to_end();
    t.frame();
    assert_eq!(scroll.offset(), [400., 0.]);
}
#[test]
fn a_wide_child_fills_an_area_that_scrolls_sideways() {
    struct Fill(f32);
    impl View for Fill {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll()
                .axes(ScrollAxes::Both)
                .width(200.)
                .height(100.)
                .show(|ui| {
                    ui.label("line").fill_width();
                    ui.row().width(self.0).height(10.).show(|_| {});
                });
        }
    }
    for (content, wanted) in [(500., 500.), (50., 200.)] {
        let t = Test::new(Fill(content));
        assert_eq!(t.rect(t.find("line"))[2], wanted, "content of {content}");
    }
}

#[test]
fn overlay_bars_show_and_hide() {
    timer::set_now(Duration::from_secs(1));
    let mut t = Pane::new([100., 400.], ScrollAxes::Vertical, ScrollBars::Overlay);
    let scroll = handle(&t);
    assert_eq!(shown_bars(&t), [[0.; 4]; 0]);
    t.window.pointer_moved([5., 5.]);
    t.frame();
    let [[x, y, w, h]] = shown_bars(&t)[..] else {
        panic!("one bar shows while the pointer is in the area");
    };
    assert_eq!((x, y, w), (191., 3., 6.));
    assert!(
        (23. ..25.).contains(&h),
        "a quarter of the track, but not too short: {h}"
    );
    t.window.pointer_left();
    t.frame();
    assert_eq!(shown_bars(&t).len(), 0);
    assert_eq!(t.window.bars_hide_at(), None);
    // A jump shows it for a second.
    scroll.scroll_to_end();
    t.frame();
    assert_eq!(shown_bars(&t)[0][1] + shown_bars(&t)[0][3], 97.);
    assert_eq!(t.window.bars_hide_at(), Some(Duration::from_secs(2)));
    timer::set_now(Duration::from_millis(1990));
    assert!(!t.window.needs_frame());
    timer::set_now(Duration::from_secs(2));
    assert!(t.window.needs_frame());
    t.frame();
    assert_eq!((shown_bars(&t).len(), t.window.bars_hide_at()), (0, None));
    // Content that fits needs none.
    let mut t = Pane::new([100., 90.], ScrollAxes::Both, ScrollBars::Overlay);
    t.window.pointer_moved([5., 5.]);
    t.frame();
    assert_eq!(shown_bars(&t).len(), 0);
}
#[test]
fn a_thumb_can_be_dragged() {
    let mut t = Pane::new([100., 400.], ScrollAxes::Vertical, ScrollBars::Overlay);
    let (scroll, clicks) = (handle(&t), t.view.peek(|v| v.clicks.clone()));
    t.window.pointer_moved([195., 10.]);
    t.frame();
    t.window.pointer_pressed(LEFT);
    // The pointer can leave the bar while it drags.
    t.window.pointer_moved([20., 45.]);
    t.frame();
    let track = 94. - shown_bars(&t)[0][3];
    assert!((scroll.offset()[1] - f64::from(35. / track) * 300.).abs() < 0.01);
    t.window.pointer_moved([20., 900.]);
    t.frame();
    assert_eq!(scroll.offset(), [0., 300.]);
    t.window.pointer_released(LEFT);
    t.window.pointer_moved([20., 20.]);
    t.frame();
    assert_eq!(scroll.offset(), [0., 300.]);
    // Beside the thumb it moves by a page.
    t.window.pointer_moved([195., 5.]);
    t.window.pointer_pressed(LEFT);
    t.window.pointer_released(LEFT);
    t.frame();
    assert_eq!(scroll.offset(), [0., 200.]);
    assert_eq!(clicks.get(), 0);
}
#[test]
fn a_hidden_bar_takes_no_clicks() {
    for (bars, clicked) in [(ScrollBars::None, 1), (ScrollBars::Overlay, 0)] {
        let mut t = Pane::new([200., 400.], ScrollAxes::Vertical, bars);
        t.window.pointer_moved([195., 80.]);
        t.frame();
        t.window.pointer_pressed(LEFT);
        t.window.pointer_released(LEFT);
        t.frame();
        assert_eq!(t.view.peek(|v| v.clicks.get()), clicked, "{bars:?}");
    }
    // The press comes before a frame could show the bar.
    let t = &mut Pane::new([200., 400.], ScrollAxes::Vertical, ScrollBars::Overlay);
    t.window.pointer_moved([195., 80.]);
    t.window.pointer_pressed(LEFT);
    t.window.pointer_released(LEFT);
    assert_eq!(t.view.peek(|v| v.clicks.get()), 1);
}
#[test]
fn bars_can_have_their_own_room() {
    let mut t = Pane::new([600., 400.], ScrollAxes::Both, ScrollBars::Always);
    let scroll = handle(&t);
    assert_eq!(scroll.area_size(), [188., 88.]);
    assert_eq!(shown_bars(&t).len(), 2);
    scroll.set_offset([9999., 9999.]);
    t.frame();
    assert_eq!(scroll.offset(), [412., 312.]);
    // Content below the room of a bar takes no clicks.
    t.window.pointer_moved([195., 95.]);
    t.window.pointer_pressed(LEFT);
    t.window.pointer_released(LEFT);
    assert_eq!(t.view.peek(|v| v.clicks.get()), 0);
    // The room stays without a bar, so that content does not jump.
    let t = Pane::new([20., 20.], ScrollAxes::Vertical, ScrollBars::Always);
    assert_eq!(
        (handle(&t).area_size(), shown_bars(&t).len()),
        ([188., 100.], 0)
    );
}

/// An area in an area. The inner one has 100 pixels to go, the outer one more.
struct Nested(ScrollHandle, ScrollHandle);
impl View for Nested {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.scroll().height(200.).scroll_handle(&self.0).show(|ui| {
            ui.scroll().height(100.).scroll_handle(&self.1).show(|ui| {
                ui.row().height(200.).show(|_| {});
            });
            ui.row().height(900.).show(|_| {});
        });
    }
}
#[test]
fn a_gesture_stays_in_its_area() {
    let ms = Duration::from_millis;
    let (outer, inner) = (ScrollHandle::new(), ScrollHandle::new());
    let at = || (outer.offset()[1], inner.offset()[1]);
    let mut now = Duration::from_secs(10);
    timer::set_now(now);
    let mut t = Test::new(Nested(outer.clone(), inner.clone()));
    let mut step = |t: &mut Test<Nested>, wait: u64, by: f32| {
        now += ms(wait);
        timer::set_now(now);
        let used = t.window.wheel([0., by]);
        t.frame();
        used
    };
    t.window.pointer_moved([5., 50.]);
    for _ in 0..5 {
        // At its end it still uses the steps, so the page around the window does not move.
        assert!(step(&mut t, 100, 40.));
    }
    assert_eq!(at(), (0., 100.));
    step(&mut t, 150, 40.);
    assert_eq!(
        at(),
        (40., 100.),
        "after a pause, the outer one gets the next gesture"
    );
    // The other direction within the same gesture.
    step(&mut t, 100, -10.);
    assert_eq!(at(), (30., 100.));
    // A small move of the pointer is not a new gesture, a larger one is.
    t.window.pointer_moved([7., 51.]);
    step(&mut t, 100, -10.);
    assert_eq!(at(), (20., 100.));
    t.window.pointer_moved([17., 51.]);
    step(&mut t, 100, -10.);
    assert_eq!(at(), (20., 90.));
    // Fingers that rest on a touchpad.
    t.window.wheel_held(true);
    step(&mut t, 10, 50.);
    step(&mut t, 2000, 50.);
    assert_eq!(at(), (20., 100.));
    t.window.wheel_held(false);
    step(&mut t, 20, 50.);
    assert_eq!(at(), (20., 100.), "momentum still belongs to it");
    t.window.end_wheel();
    step(&mut t, 20, 50.);
    assert_eq!(at(), (70., 100.));
}
#[test]
fn the_area_of_a_gesture_can_leave() {
    let (mut t, _, _) = log(20, false);
    let shows = t.view.peek(|v| v.shows.clone());
    t.window.pointer_moved([5., 5.]);
    t.window.wheel([0., 30.]);
    shows.set(false);
    t.frame();
    assert!(!t.window.wheel([0., 30.]));
    let list = t
        .elements()
        .into_iter()
        .any(|e| t.window.tree.heads[e as usize].kind == Kind::Scroll);
    assert!(!list);
}

/// Areas together with text areas, drags and pictures of what left.
struct Mix {
    text: Value<String>,
    rows: ListValue<u32>,
    scroll: ScrollHandle,
    shown: Value<bool>,
    dropped: Value<Option<(u32, u32)>>,
}
impl View for Mix {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.scroll().key("page").height(200.).show(|ui| {
            ui.text_area(&self.text)
                .key("text")
                .width(200.)
                .max_lines(3);
            ui.when(
                |this| this.shown.get(),
                |this, ui| {
                    ui.list(&this.rows, RowHeight::measured(20.), |ui| {
                        ui.row()
                            .height(20.)
                            .on_drag_start(|_, row, _, cx| {
                                cx.start_drag(**row, |_, ui| {
                                    ui.label("dragged");
                                });
                            })
                            .on_drop(|this, row, e: &DragEvent<u32>, _| {
                                this.dropped.set(Some((*e.payload, **row)));
                            })
                            .show(|ui| {
                                ui.text(|_, row, out| out.push(&format!("row {}", **row)));
                            });
                    })
                    .key("list")
                    .height(100.)
                    .scroll_handle(&this.scroll)
                    .transition(Spring::default())
                    .exit_to(Pose::FADED);
                },
            );
            ui.block().height(500.);
        });
    }
}
fn mix() -> (TestUi<Mix>, ScrollHandle) {
    let scroll = ScrollHandle::new();
    let mix = Mix {
        text: Value::new("line\n".repeat(20)),
        rows: ListValue::from_iter(0..100_000),
        scroll: scroll.clone(),
        shown: Value::new(true),
        dropped: Value::new(None),
    };
    (TestUi::new(mix, [300., 300.]), scroll)
}
#[test]
fn a_gesture_stays_in_a_text_area() {
    let (mut t, _) = mix();
    let top = |t: &TestUi<Mix>| t.find(Find::key("text")).rect[1];
    let start = top(&t);
    t.hover(Find::key("text"));
    t.window().wheel([0., 5000.]);
    t.frame();
    assert_eq!(top(&t), start, "the first step goes to the text");
    t.window().wheel([0., 50.]);
    t.frame();
    assert_eq!(
        top(&t),
        start,
        "the text is at its end and keeps the gesture"
    );
    t.window().end_wheel();
    t.window().wheel([0., 50.]);
    t.frame();
    assert_eq!(top(&t), start - 50.);
}
#[test]
fn a_drag_scrolls_far_down_in_a_long_list() {
    let (mut t, scroll) = mix();
    scroll.set_offset([0., 1_000_000.]);
    t.settle();
    t.grab("row 50000");
    let [x, y, _, height] = t.find(Find::key("list")).rect;
    t.window().pointer_moved([x + 20., y + height - 2.]);
    for _ in 0..40 {
        t.advance(Duration::from_millis(16));
    }
    let offset = scroll.offset()[1];
    assert!(offset > 1_000_100., "{offset}");
    t.window().pointer_released(LEFT);
    t.settle();
    let below = ((offset + 98.) / 20.) as u32;
    assert_eq!(t.read(|m| m.dropped.get()), Some((50_000, below)));
}
#[test]
fn the_picture_of_a_list_shows_the_rows_that_were_visible() {
    let (mut t, scroll) = mix();
    scroll.set_offset([0., 1_000_010.]);
    t.settle();
    let place = |t: &TestUi<Mix>| t.find("row 50001").rect;
    let row = place(&t);
    t.update(|m, _| m.shown.set(false));
    t.advance(Duration::from_millis(16));
    assert!(!t.has("row 50001"), "the picture is no element");
    let window = t.window();
    let tree = &window.tree;
    let all = 0..tree.heads.len() as u32;
    let e = all
        .filter(|&e| tree.texts[e as usize].as_str() == "row 50001")
        .find(|&e| tree.is_here(e))
        .expect("a picture of the row stays");
    assert_eq!(tree.window_rect(e)[1], row[1]);
}
#[test]
fn a_listener_hears_the_phases_of_a_gesture() {
    use WheelPhase::{Began, Changed, Ended, Momentum, MomentumEnded, None};
    #[derive(Default)]
    struct Zoom {
        heard: Value<Vec<(WheelPhase, f32)>>,
        area: ScrollHandle,
    }
    impl View for Zoom {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll()
                .scroll_handle(&self.area)
                .key("area")
                .height(100.)
                .on_wheel(|this, e, _| this.heard.update(|all| all.push((e.phase, e.delta[1]))))
                .show(|ui| {
                    ui.block().height(500.);
                });
        }
    }
    let mut t = TestUi::new(Zoom::default(), [100., 100.]);
    let steps = [
        (Began, 0.),
        (Changed, 10.),
        (Ended, 0.),
        (Momentum, 5.),
        (MomentumEnded, 0.),
        (None, 40.),
    ];
    for (phase, by) in steps {
        let moved = t.scroll_in(Find::key("area"), phase, [0., by]);
        // What moves nothing is no scroll, but a listener gets it.
        assert_eq!(moved, by > 0., "{phase:?}");
    }
    assert_eq!(t.read(|v| v.heard.get()), steps);
    assert_eq!(t.read(|v| v.area.offset()[1]), 55.);
}

/// Shows the height of an area in a text beside it.
struct Tells(ScrollHandle);
impl View for Tells {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text(|this, out| write!(out, "{}", this.0.area_size()[1]));
        ui.scroll().fill_height().scroll_handle(&self.0).show(|ui| {
            ui.block().height(900.);
        });
    }
}
struct Moves(Movable);
impl View for Moves {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.movable(&self.0);
    }
}
#[test]
fn a_binding_in_a_movable_follows_an_area_in_the_same_frame() {
    let inner = Entity::new(Tells(ScrollHandle::new()));
    let mut t = TestUi::new(Moves(Movable::new(&inner)), [300., 220.]);
    t.window().resize([300., 320.], 1.);
    t.frame();
    let height = inner.read(|v| v.0.area_size()[1]);
    assert!(height > 220.);
    t.find(height.to_string().as_str());
    assert_eq!(t.warnings(), []);
}
