use crate::*;
use std::time::Duration;

struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, r: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([r.text.len() as f32 * 7., 18.])
    }
}
struct Trace(&'static str);
struct Tab(u32);

/// Sources in the top row, 100 units each; targets below, 200 units each.
#[derive(Default)]
struct Board {
    log: Vec<String>,
    dragging: Option<&'static str>,
    refuse_start: bool,
    source_gone: bool,
    dialog: bool,
    views: std::cell::Cell<usize>,
}
impl View for Board {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.views.set(self.views.get() + 1);
        let end = cx.listener(|s: &mut Self, e: &DragEndEvent, _| {
            s.dragging = None;
            s.log.push(format!("end {}", e.dropped));
        });
        let trace = button("Trace")
            .key("trace")
            .size(100., 40.)
            .on_click(cx.listener(|s, _, _| s.log.push("click".into())))
            .on_drag_start(cx.listener(|s, e: &DragStartEvent, _| {
                if s.refuse_start {
                    return;
                }
                s.dragging = Some("Trace");
                s.log.push(format!("start {:?}", e.position));
                e.start(Trace("speed"));
            }))
            .on_drag_end(end.clone());
        let tab = column()
            .key("tab")
            .size(100., 40.)
            .on_drag_start(cx.listener(|_, e: &DragStartEvent, _| e.start(Tab(3))))
            .on_drag_end(end)
            .child(text_input("name").key("rename").size(50., 40.));
        let chart = column()
            .key("chart")
            .size(200., 100.)
            .on_drag_over(cx.listener(|s, e: &DragEvent<Trace>, _| {
                let reject = e.local_position[0] >= 100.;
                if reject {
                    e.reject();
                }
                s.log.push(format!(
                    "over {} {}{}",
                    e.payload.0,
                    if reject { "no" } else { "yes" },
                    if e.modifiers.alt { " copy" } else { "" }
                ));
            }))
            .on_drag_leave(cx.listener(|s, _: &DragLeaveEvent, _| s.log.push("leave".into())))
            .on_drop(cx.listener(|s, e: &DragEvent<Trace>, _| {
                s.log
                    .push(format!("drop {} {:?}", e.payload.0, e.local_position))
            }))
            .on_drop(cx.listener(|s, e: &DragEvent<Tab>, _| {
                e.reject();
                s.log.push(format!("drop tab {}", e.payload.0))
            }));
        let strip = column()
            .key("strip")
            .size(200., 100.)
            .on_hover(
                cx.listener(|s, e: &HoverEvent, _| s.log.push(format!("hover {}", e.hovered))),
            )
            .on_drop(
                cx.listener(|s, e: &DragEvent<Tab>, _| s.log.push(format!("tab {}", e.payload.0))),
            );
        let mut sources = row();
        if !self.source_gone {
            sources = sources.child(trace);
        }
        let mut root = column()
            .size(400., 300.)
            .child(sources.height(40.).child(tab))
            .child(row().child(chart).child(strip))
            .children(self.dragging.map(|name| {
                drag_preview(label(name).key("name"))
                    .padding(0.)
                    .key("preview")
            }));
        if self.dialog {
            root = root.child(modal(button("OK")).key("dialog"));
        }
        root
    }
}
struct Fixture {
    runtime: Runtime,
    root: Entity<Board>,
    ui: Ui,
}
impl Fixture {
    fn new() -> Self {
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| cx.new(|_| Board::default()));
        let ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut f = Self { runtime, root, ui };
        f.prepare();
        f
    }
    fn prepare(&mut self) {
        self.ui
            .prepare(&mut self.runtime, [400., 300.], &mut Measure)
            .unwrap();
    }
    fn pointer(&mut self, event: PointerEvent) -> bool {
        let changed = self.ui.pointer(&mut self.runtime, event).unwrap();
        self.prepare();
        changed
    }
    /// Presses at `from` and moves to `to` with two motions.
    fn drag(&mut self, from: [f32; 2], to: [f32; 2]) {
        self.pointer(PointerEvent::Pressed(from));
        self.pointer(PointerEvent::Moved([from[0] + 8., from[1]]));
        self.pointer(PointerEvent::Moved(to));
    }
    fn key(&mut self, key: KeyboardKey, pressed: bool) -> InputResult {
        let result = self
            .ui
            .key(
                &mut self.runtime,
                KeyEvent {
                    key,
                    physical_key: PhysicalKey::Unidentified,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::default(),
                },
            )
            .unwrap();
        self.prepare();
        result
    }
    fn update(&mut self, change: impl FnOnce(&mut Board)) {
        let root = self.root.clone();
        self.runtime.update(|cx| root.update(cx, |s, _| change(s)));
        self.prepare();
    }
    fn log(&mut self) -> Vec<String> {
        let root = self.root.clone();
        self.runtime
            .update(|cx| root.update(cx, |s, _| std::mem::take(&mut s.log)))
    }
    fn views(&mut self) -> usize {
        let root = self.root.clone();
        self.runtime.update(|cx| root.read(cx).views.get())
    }
    /// Bounds of the preview's text while it shows.
    fn preview(&self) -> Option<Bounds> {
        self.ui
            .elements()
            .find(|e| e.key == Some(&Key::from("name")))
            .map(|e| e.bounds)
    }
}
const TRACE: [f32; 2] = [20., 20.];
const TAB: [f32; 2] = [180., 20.];

#[test]
fn a_typed_payload_moves_from_its_source_to_a_target() {
    let mut f = Fixture::new();
    f.drag(TRACE, [30., 90.]);
    assert_eq!(f.log(), ["start [20.0, 20.0]", "over speed yes"]);
    assert_eq!(f.ui.cursor(), Cursor::Grabbing);
    f.pointer(PointerEvent::Released([40., 90.]));
    assert_eq!(
        f.log(),
        [
            "over speed yes",
            "drop speed [40.0, 50.0]",
            "leave",
            "end true"
        ]
    );
    assert_eq!(f.ui.cursor(), Cursor::Default);
    // The gesture is over: motion reports nothing.
    f.pointer(PointerEvent::Moved([30., 90.]));
    assert!(f.log().is_empty());
}

#[test]
fn a_press_that_barely_moves_still_clicks() {
    let mut f = Fixture::new();
    f.pointer(PointerEvent::Pressed(TRACE));
    f.pointer(PointerEvent::Moved([24., 22.]));
    f.pointer(PointerEvent::Released([24., 22.]));
    assert_eq!(f.log(), ["click"]);
    // A source that starts nothing leaves the press alone too.
    f.update(|s| s.refuse_start = true);
    f.drag(TRACE, [60., 20.]);
    f.pointer(PointerEvent::Released([60., 20.]));
    assert_eq!(f.log(), ["click"]);
}

#[test]
fn targets_reject_by_position_and_type() {
    let mut f = Fixture::new();
    f.drag(TRACE, [150., 90.]);
    assert_eq!(f.log(), ["start [20.0, 20.0]", "over speed no"]);
    assert_eq!(f.ui.cursor(), Cursor::NoDrop);
    f.pointer(PointerEvent::Released([150., 90.]));
    assert_eq!(f.log(), ["over speed no", "leave", "end false"]);
    // The strip takes only tabs, and hover stays quiet during a drag.
    f.drag(TRACE, [250., 90.]);
    assert_eq!(f.log(), ["start [20.0, 20.0]"]);
    assert_eq!(f.ui.cursor(), Cursor::Grabbing);
    f.pointer(PointerEvent::Released([250., 90.]));
    assert_eq!(f.log(), ["end false", "hover true"]);
    f.drag(TAB, [250., 90.]);
    f.pointer(PointerEvent::Released([250., 90.]));
    assert_eq!(f.log(), ["hover false", "tab 3", "end true", "hover true"]);
    // A drop listener can still refuse.
    f.drag(TAB, [50., 90.]);
    f.pointer(PointerEvent::Released([50., 90.]));
    assert_eq!(f.log(), ["hover false", "drop tab 3", "leave", "end false"]);
}

#[test]
fn escape_deactivation_and_host_cancellation_end_the_drag() {
    for way in 0..4 {
        let mut f = Fixture::new();
        f.drag(TRACE, [30., 90.]);
        f.log();
        match way {
            0 => assert!(f.key(KeyboardKey::Escape, true).default_prevented),
            1 => {
                f.ui.set_active(false);
                f.prepare();
                f.ui.set_active(true);
            }
            2 => {
                f.pointer(PointerEvent::Cancelled);
            }
            _ => {
                f.pointer(PointerEvent::CancelledUp {
                    position: [30., 90.],
                    button: PointerButton::Primary,
                    modifiers: Modifiers::default(),
                });
            }
        }
        assert_eq!(f.log(), ["leave", "end false"], "way {way}");
        assert!(f.preview().is_none());
        f.pointer(PointerEvent::Released([30., 90.]));
        assert!(f.log().is_empty(), "way {way}");
    }
    // Before the drag starts, Escape only disarms it.
    let mut f = Fixture::new();
    f.pointer(PointerEvent::Pressed(TRACE));
    assert!(!f.key(KeyboardKey::Escape, true).default_prevented);
    f.pointer(PointerEvent::Moved([30., 90.]));
    assert!(f.log().is_empty());
}

#[test]
fn modifiers_ask_the_target_again_without_motion() {
    let mut f = Fixture::new();
    f.drag(TRACE, [30., 90.]);
    f.log();
    f.key(KeyboardKey::Alt, true);
    assert_eq!(f.log(), ["over speed yes copy"]);
    f.key(KeyboardKey::Alt, true);
    assert!(f.log().is_empty());
    f.key(KeyboardKey::Alt, false);
    assert_eq!(f.log(), ["over speed yes"]);
}

#[test]
fn the_preview_follows_the_pointer_without_evaluating_the_view() {
    let mut f = Fixture::new();
    // Without a drag there is no pointer to follow.
    f.update(|s| s.dragging = Some("Trace"));
    assert!(f.preview().is_none());
    f.update(|s| s.dragging = None);
    f.drag(TRACE, [250., 90.]);
    // 12 right of and 16 below the pointer, inside the surface's border.
    let before = f.preview().unwrap();
    assert_eq!([before.x, before.y], [263., 107.]);
    let views = f.views();
    assert!(f.pointer(PointerEvent::Moved([260., 100.])));
    let after = f.preview().unwrap();
    assert_eq!([after.x, after.y], [273., 117.]);
    assert_eq!(f.views(), views);
    // Focus stays, and the preview is not a hit target or an accessible node.
    assert!(f.ui.focused_element().is_some());
    f.pointer(PointerEvent::Left);
    assert!(f.preview().is_none());
    assert_eq!(f.ui.cursor(), Cursor::Grabbing);
    f.pointer(PointerEvent::Moved([30., 90.]));
    f.pointer(PointerEvent::Released([30., 90.]));
    assert!(f.log().contains(&"end true".into()));
}

#[test]
fn the_drag_outlives_its_source_but_not_a_dialog_over_the_target() {
    let mut f = Fixture::new();
    f.drag(TRACE, [30., 90.]);
    f.update(|s| s.source_gone = true);
    f.log();
    f.pointer(PointerEvent::Released([30., 90.]));
    assert_eq!(f.log().last().unwrap(), "end true");
    f.update(|s| s.source_gone = false);
    f.drag(TRACE, [30., 90.]);
    f.update(|s| s.dialog = true);
    f.log();
    f.pointer(PointerEvent::Released([30., 90.]));
    assert_eq!(f.log(), ["leave", "end false"]);
}

#[test]
fn controls_inside_a_source_keep_their_own_gesture() {
    let mut f = Fixture::new();
    f.drag([110., 20.], [250., 90.]);
    f.pointer(PointerEvent::Released([250., 90.]));
    assert!(
        !f.log()
            .iter()
            .any(|l| l.starts_with("tab") || l.starts_with("end"))
    );
}

/// A long list in a 100-unit tall scroll area.
#[derive(Default)]
struct List {
    over: Option<usize>,
    dropped: Option<usize>,
}
impl View for List {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .key("list")
            .size(100., 100.)
            .scroll_y()
            .children((0..20).map(|i| {
                column()
                    .key(i)
                    .size(100., 20.)
                    .flex_shrink(0.)
                    .on_drag_start(cx.listener(move |_, e: &DragStartEvent, _| e.start(i)))
                    .on_drag_over(cx.listener(move |s, _: &DragEvent<usize>, _| s.over = Some(i)))
                    .on_drop(cx.listener(move |s, _: &DragEvent<usize>, _| s.dropped = Some(i)))
            }))
    }
}
#[test]
fn a_drag_held_near_an_edge_scrolls_and_stops_at_the_end() {
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| cx.new(|_| List::default()));
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    let mut time = 0;
    let mut frame = |runtime: &mut Runtime, ui: &mut Ui| {
        time += 16;
        runtime.begin_frame(Duration::from_millis(time));
        ui.prepare(runtime, [100., 100.], &mut Measure).unwrap();
    };
    frame(&mut runtime, &mut ui);
    for event in [
        PointerEvent::Pressed([50., 50.]),
        PointerEvent::Moved([50., 60.]),
    ] {
        ui.pointer(&mut runtime, event).unwrap();
    }
    frame(&mut runtime, &mut ui);
    assert!(!ui.is_animating(), "nothing scrolls away from the edges");
    ui.pointer(&mut runtime, PointerEvent::Moved([50., 95.]))
        .unwrap();
    assert!(ui.is_animating() && runtime.animation_frame_requested());
    assert_eq!(runtime.update(|cx| root.read(cx).over), Some(4));
    for _ in 0..10 {
        frame(&mut runtime, &mut ui);
    }
    let over = runtime.update(|cx| root.read(cx).over).unwrap();
    assert!((8..14).contains(&over), "row {over} after 160 ms");
    for _ in 0..60 {
        frame(&mut runtime, &mut ui);
    }
    assert!(!ui.is_animating(), "scrolling stops at the end");
    assert_eq!(runtime.update(|cx| root.read(cx).over), Some(19));
    ui.pointer(&mut runtime, PointerEvent::Released([50., 95.]))
        .unwrap();
    assert_eq!(runtime.update(|cx| root.read(cx).dropped), Some(19));
    assert!(!runtime.animation_frame_requested());
}
#[test]
fn repeated_drop_listeners_for_one_type_all_run_and_any_can_reject() {
    #[derive(Default)]
    struct Drops {
        log: Vec<&'static str>,
        reject: bool,
    }
    impl View for Drops {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let source = column()
                .size(100., 40.)
                .on_drag_start(cx.listener(|_, e: &DragStartEvent, _| e.start(Tab(1))))
                .on_drag_end(cx.listener(|s, e: &DragEndEvent, _| {
                    s.log.push(if e.dropped { "dropped" } else { "refused" });
                }));
            let target = column()
                .size(100., 40.)
                .on_drop(cx.listener(|s, e: &DragEvent<Tab>, _| {
                    s.log.push("first");
                    if s.reject {
                        e.reject();
                    }
                }))
                .on_drop(cx.listener(|s, _: &DragEvent<Tab>, _| s.log.push("second")))
                .on_drop(Listener::new(|_: &DragEvent<Tab>, _| {
                    Ok(Dispatch::TargetGone)
                }));
            column().child(source).child(target)
        }
    }
    for (reject, end) in [(false, "dropped"), (true, "refused")] {
        let root = Drops {
            reject,
            ..Default::default()
        };
        let mut test = TestUi::with_measure([200, 100], root, Measure).unwrap();
        let (button, modifiers) = (PointerButton::Primary, Modifiers::default());
        test.pointer(PointerEvent::Down {
            position: [10., 10.],
            button,
            modifiers,
        })
        .unwrap();
        test.pointer(PointerEvent::Moved([10., 60.])).unwrap();
        test.pointer(PointerEvent::Up {
            position: [10., 60.],
            button,
            modifiers,
        })
        .unwrap();
        test.read(|s| assert_eq!(s.log, ["first", "second", end]));
    }
}
