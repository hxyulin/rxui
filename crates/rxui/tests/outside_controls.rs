//! Controls built only through the public API, as a separate crate would build them.
//! A builder that becomes private again fails to compile here.
#![cfg(feature = "layout")]
use rxui::{
    AccessibleText, CustomElement, CustomMeasure, Dispatch, Element, FixedMeasure, LinePosition,
    NumericValue, OverlayAnchor, PointerEvent, SemanticAction, TestUi, TextWidth, custom, popover,
    prelude::*,
};
use std::{cell::Cell, rc::Rc};

struct LevelEvent {
    value: f32,
}
/// A horizontal slider from 0 to 1 that proposes values.
fn level(value: f32, change: Listener<LevelEvent>) -> Element {
    let at = |e: &PointerInput| LevelEvent {
        value: (e.local_position[0] / e.bounds.width).clamp(0., 1.),
    };
    let (moved, assist) = (change.clone(), change.clone());
    column()
        .size(100., 20.)
        .focusable(true)
        .accessibility_role(SemanticRole::Slider)
        .accessibility_orientation(Axis::Horizontal)
        .accessibility_numeric_value(NumericValue {
            value,
            min: 0.,
            max: 1.,
            step: Some(0.1),
        })
        .on_pointer_down(Listener::new(|e: &PointerInput, _| {
            e.capture_pointer();
            Ok(Dispatch::Unchanged)
        }))
        .on_pointer_down(change.map(at))
        .on_pointer_move(Listener::new(move |e: &PointerInput, cx| {
            if e.press_position.is_none() {
                return Ok(Dispatch::Unchanged);
            }
            moved.dispatch(&at(e), cx)
        }))
        .on_key_down(Listener::new(move |input: &KeyInput, cx| {
            let step = match input.event.key {
                KeyboardKey::ArrowLeft => -0.1,
                KeyboardKey::ArrowRight => 0.1,
                _ => return Ok(Dispatch::Unchanged),
            };
            input.prevent_default();
            let value = (value + step).clamp(0., 1.);
            change.dispatch(&LevelEvent { value }, cx)
        }))
        .on_semantic_action(Listener::new(move |action: &SemanticAction, cx| {
            let SemanticAction::SetNumericValue { value, .. } = *action else {
                return Ok(Dispatch::Unchanged);
            };
            assist.dispatch(&LevelEvent { value }, cx)
        }))
}

/// Reports the pointer over any element, next to the element's own hover listeners.
fn hinted(target: Element, show: &Listener<bool>) -> Element {
    target.on_hover(show.map(|e: &HoverEvent| e.hovered))
}

/// A completion list under an input that keeps its focus.
fn suggestions(anchor: &AnchorHandle, words: &[&str], pick: &Listener<usize>) -> Overlay {
    let options = words.iter().enumerate().map(|(index, word)| {
        let pick = pick.clone();
        label(*word)
            .key(index)
            .accessibility_role(SemanticRole::ListBoxOption)
            .accessibility_position_in_set(index)
            .accessibility_set_size(words.len())
            .on_pointer_down(Listener::new(move |e: &PointerInput, cx| {
                e.prevent_default();
                pick.dispatch(&index, cx)
            }))
    });
    popover(anchor.clone(), column().children(options))
        .key("suggestions")
        .passive()
        .autofocus(false)
        .surface(|surface| {
            surface
                .accessibility_role(SemanticRole::ListBox)
                .accessibility_label("Suggestions")
                .accessibility_multiselectable(true)
        })
}

/// One Tab stop with arrow keys between its buttons. The last one returns to `first`.
fn tools(first: &FocusHandle) -> Element {
    let target = first.clone();
    row()
        .roving_focus(Axis::Horizontal)
        .accessibility_role(SemanticRole::Toolbar)
        .child(button("A").key("a").focus_handle(first.clone()))
        .child(button("B").key("b"))
        .child(
            button("Back")
                .key("back")
                .on_click(Listener::new(move |_: &ClickEvent, cx| {
                    Ok(if target.focus_bound(cx) {
                        Dispatch::Handled
                    } else {
                        Dispatch::Unchanged
                    })
                })),
        )
}

#[derive(Default)]
struct Page {
    level: f32,
    hovers: Vec<&'static str>,
    anchor: AnchorHandle,
    first: FocusHandle,
    picked: Vec<usize>,
    behind: u32,
}
impl View for Page {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let show = cx.listener(|s: &mut Self, on: &bool, _| {
            s.hovers.push(if *on { "crate in" } else { "crate out" });
        });
        let level = level(
            self.level,
            cx.listener(|s, e: &LevelEvent, _| s.level = e.value),
        )
        .key("level")
        .on_hover(cx.listener(|s, e: &HoverEvent, _| {
            s.hovers.push(if e.hovered { "app in" } else { "app out" });
        }));
        column()
            .child(hinted(level, &show))
            .child(tools(&self.first))
            .child(
                text_input("r")
                    .key("input")
                    .size(100., 20.)
                    .anchor_handle(self.anchor.clone()),
            )
            .child(column().height(100.))
            .child(
                button("Behind")
                    .key("behind")
                    .on_click(cx.listener(|s, _, _| s.behind += 1)),
            )
            .child(suggestions(
                &self.anchor,
                &["rust", "rxui"],
                &cx.listener(|s, index: &usize, _| s.picked.push(*index)),
            ))
    }
}
type Test = TestUi<Page, FixedMeasure>;
fn test() -> Test {
    let mut test = TestUi::with_measure([400, 400], Page::default(), FixedMeasure).unwrap();
    test.prepare().unwrap();
    test
}
fn press<T: View>(test: &mut TestUi<T, FixedMeasure>, key: KeyboardKey) {
    test.key(KeyEvent {
        key,
        physical_key: Default::default(),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
    })
    .unwrap();
}
fn focused(test: &mut Test, key: &str) -> bool {
    test.focused_key().unwrap() == Some(&Key::from(key))
}

#[test]
fn a_slider_reports_pointer_key_and_assistive_changes() {
    let mut test = test();
    let element = test.element("level").unwrap().unwrap();
    let (id, b) = (element.id, element.bounds);
    test.pointer(PointerEvent::Down {
        position: [b.x + 25., b.y + 5.],
        button: PointerButton::Primary,
        modifiers: Modifiers::default(),
    })
    .unwrap();
    assert_eq!(test.read(|s| s.level), 0.25);
    // Captured, so the drag continues outside the control.
    test.pointer(PointerEvent::Moved([b.x + 75., b.y + 300.]))
        .unwrap();
    assert_eq!(test.read(|s| s.level), 0.75);
    test.pointer(PointerEvent::Cancelled).unwrap();
    test.semantic_action(SemanticAction::Focus(id)).unwrap();
    test.semantic_action(SemanticAction::SetNumericValue {
        target: id,
        value: 0.5,
    })
    .unwrap();
    press(&mut test, KeyboardKey::ArrowRight);
    assert!((test.read(|s| s.level) - 0.6).abs() < 1e-6);
    let node = test.semantics("level").unwrap().unwrap();
    assert_eq!(node.orientation, Some(Axis::Horizontal));
}

#[test]
fn a_hover_behavior_keeps_the_application_listener() {
    let mut test = test();
    let b = test.element("level").unwrap().unwrap().bounds;
    test.pointer(PointerEvent::Moved([b.x + 5., b.y + 5.]))
        .unwrap();
    test.pointer(PointerEvent::Moved([390., 390.])).unwrap();
    test.read(|s| assert_eq!(s.hovers, ["app in", "crate in", "app out", "crate out"]));
}

#[test]
fn a_passive_list_box_leaves_focus_and_the_window_alone() {
    let mut test = test();
    test.click("input").unwrap();
    test.click(1_usize).unwrap();
    assert!(focused(&mut test, "input"));
    test.click("behind").unwrap();
    test.read(|s| assert_eq!((s.picked.as_slice(), s.behind), (&[1][..], 1)));
    let list = test
        .ui()
        .semantics()
        .find(|n| n.role == SemanticRole::ListBox)
        .unwrap();
    assert!(list.multiselectable);
    assert_eq!(list.label, Some("Suggestions"));
    let option = test.semantics(1_usize).unwrap().unwrap();
    assert_eq!(
        (option.position_in_set, option.set_size),
        (Some(1), Some(2))
    );
}

#[test]
fn a_roving_group_moves_focus_with_arrows_and_from_a_listener() {
    let mut test = test();
    let a = test.element("a").unwrap().unwrap().id;
    test.semantic_action(SemanticAction::Focus(a)).unwrap();
    press(&mut test, KeyboardKey::ArrowRight);
    assert!(focused(&mut test, "b"));
    press(&mut test, KeyboardKey::End);
    assert!(focused(&mut test, "back"));
    test.click("back").unwrap();
    assert!(focused(&mut test, "a"));
}

/// Settings that the application stores and a second listener of each control observes.
#[derive(Default)]
struct Settings {
    volume: f32,
    wrap: bool,
    open: bool,
    log: Vec<&'static str>,
}
impl View for Settings {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let log = |line| cx.listener(move |s: &mut Self, _: &(), _| s.log.push(line));
        let mut root = column()
            .child(
                slider(self.volume)
                    .key("volume")
                    .range(0., 1.)
                    .width(100.)
                    .accessibility_label("Volume")
                    .on_change(cx.listener(|s, e: &SliderEvent, _| s.volume = e.value))
                    .on_change(log("volume").map(|_| ())),
            )
            .child(
                checkbox(self.wrap, "Wrap")
                    .key("wrap")
                    .on_change(cx.listener(|s, e: &ToggleEvent, _| s.wrap = e.checked))
                    .on_change(log("wrap").map(|_| ())),
            );
        if self.open {
            root = root.child(
                modal(button("Inside"))
                    .key("dialog")
                    .on_dismiss(cx.listener(|s, _: &DismissEvent, _| s.open = false))
                    .on_dismiss(log("dismiss").map(|_| ())),
            );
        }
        root
    }
}

#[test]
fn a_second_listener_of_a_control_keeps_the_first() {
    let mut test = TestUi::with_measure([400, 400], Settings::default(), FixedMeasure).unwrap();
    test.click("wrap").unwrap();
    let target = test.element("volume").unwrap().unwrap().id;
    test.semantic_action(SemanticAction::SetNumericValue { target, value: 0.5 })
        .unwrap();
    let settings = test.entity().clone();
    test.runtime()
        .update(|cx| settings.update(cx, |s, _| s.open = true));
    test.prepare().unwrap();
    press(&mut test, KeyboardKey::Escape);
    test.read(|s| {
        assert_eq!((s.volume, s.wrap, s.open), (0.5, true, false));
        assert_eq!(s.log, ["wrap", "volume", "dismiss"]);
    });
}

/// A gauge with its caption's baseline 6 units above its bottom edge.
#[derive(PartialEq)]
struct Gauge;
impl CustomElement for Gauge {
    type State = ();
    fn measure(&self, _: CustomMeasure<'_>) -> [f32; 2] {
        [40., 50.]
    }
    fn baseline(&self, size: [f32; 2], _: CustomMeasure<'_>) -> Option<f32> {
        Some(size[1] - 6.)
    }
}
struct Baselines;
impl View for Baselines {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        row()
            .align_items(rxui::taffy::AlignItems::BASELINE)
            .child(custom(Gauge).key("gauge").padding(3.))
            .child(label("load").key("label"))
            .child(column().key("nested").padding(4.).child(label("%")))
            .child(column().key("box").size(10., 10.))
    }
}

#[test]
fn a_custom_element_shares_a_baseline_with_labels() {
    let mut test = TestUi::with_measure([400, 400], Baselines, FixedMeasure).unwrap();
    let mut top = |key: &str| test.element(key).unwrap().unwrap().bounds.y;
    assert_eq!(top("gauge"), 0.);
    // 3 of padding, then 44 to the baseline. FixedMeasure puts a label's at 15.
    assert_eq!(top("label"), 32.);
    assert_eq!(top("nested"), 28.);
    // Without text, the bottom edge.
    assert_eq!(top("box"), 37.);
}

/// A value with a smaller unit after it, both in the inherited font.
#[derive(PartialEq)]
struct Reading(&'static str);
impl CustomElement for Reading {
    type State = ();
    fn measure(&self, mut request: CustomMeasure<'_>) -> [f32; 2] {
        let value = request.measure_text(self.0, TextWidth::MaxContent).size;
        let size = request.font_size / 2.;
        let unit = request.measure_text_with("V", TextWidth::MaxContent, size, request.text_style);
        [value[0] + unit.size[0], value[1].max(unit.size[1])]
    }
    fn baseline(&self, _: [f32; 2], mut request: CustomMeasure<'_>) -> Option<f32> {
        request.measure_text(self.0, TextWidth::MaxContent).baseline
    }
}
struct Readings;
impl View for Readings {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        row()
            .align_items(rxui::taffy::AlignItems::BASELINE)
            .child(custom(Reading("12.5")).key("reading").padding(6.))
            .child(label("supply").key("label"))
    }
}

#[test]
fn a_custom_element_measures_its_text() {
    let mut test = TestUi::with_measure([400, 400], Readings, FixedMeasure).unwrap();
    let b = test.element("reading").unwrap().unwrap().content_bounds;
    assert_eq!([b.width, b.height], [5. * 8., 20.]);
    assert_eq!(test.element("label").unwrap().unwrap().bounds.y, 6.);
}

/// A log that selects through assistive technology without an editor widget.
struct Log(Vec<String>, Option<[LinePosition; 2]>);
impl AccessibleText for Log {
    fn revision(&self) -> u64 {
        self.0.len() as u64
    }
    fn lines(&self) -> std::ops::Range<usize> {
        0..self.0.len()
    }
    fn line(&self, index: usize) -> std::borrow::Cow<'_, str> {
        self.0[index].as_str().into()
    }
    fn selection(&self) -> Option<[LinePosition; 2]> {
        self.1
    }
    fn read_only(&self) -> bool {
        true
    }
}
struct LogView {
    lines: Vec<String>,
    selection: Option<[LinePosition; 2]>,
}
impl View for LogView {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .key("log")
            .accessibility_text(Rc::new(Log(self.lines.clone(), self.selection)))
            .on_semantic_action(cx.listener(|s, action: &SemanticAction, _| {
                if let SemanticAction::SetLineSelection { anchor, focus, .. } = *action {
                    s.selection = Some([anchor, focus]);
                }
            }))
    }
}

#[test]
fn a_custom_text_takes_a_selection_from_assistive_technology() {
    let log = LogView {
        lines: vec!["one".into(), "two".into()],
        selection: None,
    };
    let mut test = TestUi::with_measure([400, 400], log, FixedMeasure).unwrap();
    let node = test.semantics("log").unwrap().unwrap();
    assert_eq!(node.role, SemanticRole::MultilineTextInput);
    assert!(node.read_only && !node.editable);
    let (target, text_revision) = (node.id, node.text_revision);
    let (anchor, focus) = (LinePosition::new(1, 2), LinePosition::new(0, 1));
    let action = SemanticAction::SetLineSelection {
        target,
        text_revision,
        anchor,
        focus,
    };
    assert!(test.semantic_action(action).unwrap());
    test.read(|s| assert_eq!(s.selection, Some([anchor, focus])));
    let text = test.ui().accessible_text(target).unwrap();
    assert_eq!(text.line(1), "two");
}

/// Boxes on a canvas. They are an entity of their own, so moving the canvas around them
/// evaluates none of them.
struct Boxes {
    evaluated: Rc<Cell<u32>>,
    pressed: usize,
}
impl View for Boxes {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.evaluated.set(self.evaluated.get() + 1);
        let boxes = (0..3).map(|i| {
            let press = cx.listener(move |s, _: &PointerInput, _| s.pressed = i);
            let place = column().key(format!("box {i}")).absolute().size(20., 20.);
            place.left(i as f32 * 100.).top(10.).on_pointer_down(press)
        });
        column().size(300., 40.).children(boxes)
    }
}
struct Canvas {
    offset: [f32; 2],
    zoom: f32,
    gestures: Vec<PinchPhase>,
    boxes: Option<Entity<Boxes>>,
}
impl View for Canvas {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let [x, y] = self.offset;
        let content = column()
            .absolute()
            .left(x)
            .top(y)
            .children(self.boxes.clone());
        column()
            .key("canvas")
            .size(200., 100.)
            .clip()
            .on_wheel(cx.listener(|s, e: &WheelInput, _| {
                e.prevent_default();
                s.offset = [s.offset[0] - e.delta[0], s.offset[1] - e.delta[1]];
            }))
            .on_pinch(cx.listener(|s, e: &PinchInput, _| {
                s.zoom *= 1. + e.delta;
                s.gestures.push(e.gesture);
            }))
            .child(content)
    }
}

#[test]
fn a_canvas_pans_without_evaluating_its_content_and_takes_pinches() {
    let evaluated = Rc::new(Cell::new(0));
    let count = evaluated.clone();
    let canvas = Canvas {
        offset: [0.; 2],
        zoom: 1.,
        gestures: Vec::new(),
        boxes: None,
    };
    let mut test = TestUi::with_measure([400, 400], canvas, FixedMeasure).unwrap();
    let canvas = test.entity().clone();
    test.parts().0.update(|cx| {
        let boxes = cx.new(|_| Boxes {
            evaluated: count,
            pressed: usize::MAX,
        });
        canvas.update(cx, |s, _| s.boxes = Some(boxes));
    });
    test.prepare().unwrap();
    for _ in 0..10 {
        test.wheel([50., 50.], [10., 0.]).unwrap();
        test.prepare().unwrap();
    }
    assert_eq!(evaluated.get(), 1);
    assert_eq!(test.element("box 1").unwrap().unwrap().bounds.x, 0.);

    assert!(test.pinch([50., 50.], 0.5, PinchPhase::Started).unwrap());
    assert!(test.pinch([50., 50.], 1., PinchPhase::Changed).unwrap());
    assert!(!test.pinch([300., 50.], 1., PinchPhase::Changed).unwrap());
    test.read(|s| {
        assert_eq!(s.zoom, 3.);
        assert_eq!(s.gestures, [PinchPhase::Started, PinchPhase::Changed]);
    });
}

/// A guided tour that dims the window, marks one button and lets every click through.
struct Tour {
    clicks: u32,
    skipped: bool,
    /// Whether the overlay has no controls and lets the wheel through too.
    transparent: bool,
}
impl View for Tour {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let [width, height] = cx.window_size();
        let skip = button("Skip").key("skip").absolute().left(100.).top(100.);
        let shade = column()
            .size(width, height)
            .background(ThemeColor::Scrim)
            .child(skip.on_click(cx.listener(|s, _, _| s.skipped = true)));
        let through = if self.transparent {
            PointerEvents::None
        } else {
            PointerEvents::Auto
        };
        let work = button("Work").key("work").size(80., 30.);
        column()
            .key("page")
            .size(width, height)
            .scroll_y()
            .child(work.on_click(cx.listener(|s, _, _| s.clicks += 1)))
            .child(column().height(1000.).flex_shrink(0.))
            .child(
                popover(OverlayAnchor::Point([0.; 2]), shade)
                    .passive()
                    .autofocus(false)
                    .gap(0.)
                    .viewport_margin(0.)
                    .surface(|s| s.padding(0.).border(0., ThemeColor::Border))
                    .surface(|s| s.focusable(false).pointer_events(through)),
            )
    }
}

#[test]
fn a_spotlight_lets_clicks_through_to_the_page() {
    for transparent in [false, true] {
        let tour = Tour {
            clicks: 0,
            skipped: false,
            transparent,
        };
        let mut test = TestUi::with_measure([400, 400], tour, FixedMeasure).unwrap();
        test.prepare().unwrap();
        let at = [20., 15.];
        test.pointer(PointerEvent::Pressed(at)).unwrap();
        test.pointer(PointerEvent::Released(at)).unwrap();
        assert_eq!(test.read(|s| s.clicks), 1);
        // The wheel goes to the topmost element, even one without listeners.
        test.wheel([200., 200.], [0., 30.]).unwrap();
        let scrolled = test.element("page").unwrap().unwrap().scroll_offset[1];
        assert_eq!(scrolled, if transparent { 30. } else { 0. });
        test.pointer(PointerEvent::Pressed([110., 110.])).unwrap();
        test.pointer(PointerEvent::Released([110., 110.])).unwrap();
        assert_eq!(test.read(|s| s.skipped), !transparent);
    }
}
