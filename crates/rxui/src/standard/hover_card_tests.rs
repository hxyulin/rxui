use crate::*;
use std::time::Duration;

struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, r: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([r.text.len() as f32 * 8., 20.])
    }
    fn text_hit_test(
        &mut self,
        _: ElementId,
        r: TextRequest<'_>,
        point: [f32; 2],
    ) -> Result<Option<TextPosition>, UiError> {
        let byte = (point[0].max(0.) / 8.).round() as usize;
        Ok(Some(TextPosition::new(byte.min(r.text.len()))))
    }
    fn text_range_rects(
        &mut self,
        _: ElementId,
        _: TextRequest<'_>,
        range: std::ops::Range<usize>,
    ) -> Result<Option<Vec<Bounds>>, UiError> {
        Ok(Some(vec![Bounds {
            x: range.start as f32 * 8.,
            y: 0.,
            width: range.len() as f32 * 8.,
            height: 20.,
        }]))
    }
}
const SIZE: [f32; 2] = [400., 300.];
const OPEN: u64 = HOVER_OPEN_DELAY.as_millis() as u64;
const CLOSE: u64 = HOVER_CLOSE_DELAY.as_millis() as u64;

/// A button with a card, and a strip of 40-unit tokens with a card each.
#[derive(Default)]
struct Page {
    clicks: usize,
    links: usize,
    behind: usize,
    built: std::cell::Cell<usize>,
}
impl View for Page {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let open_link = |card: &OpenCard| {
            let card = card.clone();
            cx.listener(move |s: &mut Self, _: &LinkEvent, cx| {
                s.links += 1;
                card.close(cx);
            })
        };
        let signal = hover_card(
            cx,
            button("speed")
                .key("target")
                .size(80., 30.)
                .on_click(cx.listener(|s, _, _| s.clicks += 1)),
            |card| {
                self.built.set(self.built.get() + 1);
                column()
                    .width(160.)
                    .child(label("motor speed").key("text").selectable(true))
                    .child(rich_text([link("docs", open_link(card))]).key("link"))
                    .child(
                        column()
                            .key("scroll")
                            .height(40.)
                            .scroll_y()
                            .child(column().height(200.).flex_shrink(0.)),
                    )
                    .child(button("Pin").key("pin"))
            },
        );
        let editor = hover_card_at(
            cx,
            column()
                .key("editor")
                .size(200., 60.)
                .margin(5.)
                .focusable(true),
            |_, [x, y]| {
                let index = (x / 40.) as i64;
                (y < 20. && index < 4).then(|| HoverArea {
                    key: index.into(),
                    bounds: Bounds {
                        x: index as f32 * 40.,
                        y: 0.,
                        width: 40.,
                        height: 20.,
                    },
                })
            },
            |key, _| label(format!("{key:?}")).key("type"),
        )
        .placement(PopoverPlacement::TopStart)
        .accessibility_label("Type");
        column()
            .size(400., 300.)
            .child(signal)
            .child(
                button("Behind")
                    .key("behind")
                    .absolute()
                    .left(300.)
                    .top(0.)
                    .size(90., 30.)
                    .on_click(cx.listener(|s, _, _| s.behind += 1)),
            )
            .child(row().height(120.))
            .child(editor)
    }
}

struct Harness {
    r: Runtime,
    page: Entity<Page>,
    ui: Ui<Page>,
    now: u64,
}
impl Harness {
    fn new() -> Self {
        let mut r = Runtime::new();
        r.set_reduce_motion(true);
        r.begin_frame(Duration::ZERO);
        let page = r.update(|cx| cx.new(|_| Page::default()));
        let mut ui = Ui::new(&mut r, page.clone()).unwrap();
        ui.prepare(&mut r, SIZE, &mut Measure).unwrap();
        let now = 0;
        Self { r, page, ui, now }
    }
    fn prepare(&mut self) {
        self.ui.prepare(&mut self.r, SIZE, &mut Measure).unwrap();
    }
    /// Advances the clock, preparing one frame at its end.
    fn wait(&mut self, millis: u64) {
        self.now += millis;
        self.r.begin_frame(Duration::from_millis(self.now));
        self.prepare();
    }
    /// The frame after an event, then `millis`.
    fn rest(&mut self, millis: u64) {
        self.wait(16);
        self.wait(millis);
    }
    fn event(&mut self, event: PointerEvent) {
        self.ui
            .pointer_with_text(&mut self.r, event, &mut Measure, false)
            .unwrap();
        self.prepare();
    }
    fn to(&mut self, at: [f32; 2]) {
        self.event(PointerEvent::Moved(at));
    }
    fn click(&mut self, at: [f32; 2]) {
        self.to(at);
        self.event(PointerEvent::Pressed(at));
        self.event(PointerEvent::Released(at));
    }
    fn key(&mut self, key: KeyboardKey) -> bool {
        let event = KeyEvent {
            key,
            physical_key: Default::default(),
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let result = self.ui.key(&mut self.r, event).unwrap();
        self.prepare();
        result.default_prevented
    }
    fn find(&self, key: &str) -> Option<ElementInfo<'_>> {
        self.ui
            .elements()
            .find(|e| e.key == Some(&Key::from(key)) && !e.inert)
    }
    fn id(&self, key: &str) -> ElementId {
        self.find(key).unwrap_or_else(|| panic!("no {key}")).id
    }
    fn bounds(&self, key: &str) -> Bounds {
        self.find(key).unwrap_or_else(|| panic!("no {key}")).bounds
    }
    fn center(&self, key: &str) -> [f32; 2] {
        let b = self.bounds(key);
        [b.x + b.width / 2., b.y + b.height / 2.]
    }
    /// Bounds of the open card's surface.
    fn card(&self) -> Bounds {
        let root = self.id("hover-card");
        let surface = self.ui.elements().find(|e| e.parent == Some(root));
        surface.unwrap().bounds
    }
    fn open(&self) -> bool {
        self.find("hover-card").is_some()
    }
    fn read<R>(&mut self, f: impl FnOnce(&Page) -> R) -> R {
        let page = self.page.clone();
        self.r.update(|cx| f(&page.read(cx)))
    }
    /// Opens the button's card with the pointer.
    fn show(&mut self) {
        self.to([20., 15.]);
        self.rest(OPEN);
        assert!(self.open());
    }
}

#[test]
fn a_card_opens_after_the_delay_and_is_idle_and_unbuilt_otherwise() {
    let mut h = Harness::new();
    h.to([20., 15.]);
    h.wait(16);
    assert_eq!(
        h.r.next_wakeup(),
        Some(Duration::from_millis(16) + HOVER_OPEN_DELAY)
    );
    h.wait(OPEN - 1);
    assert!(!h.open());
    assert_eq!(h.read(|p| p.built.get()), 0);
    h.wait(1);
    assert!(h.open());
    // An open card at rest requests no frames, wakeups or evaluations.
    let evaluations = h.ui.stats().component_evaluations;
    h.wait(5_000);
    assert!(h.open());
    assert_eq!(h.ui.stats().component_evaluations, evaluations);
    assert_eq!(h.r.next_wakeup(), None);
    assert!(!h.r.animation_frame_requested() && !h.ui.is_animating());
    h.to([390., 290.]);
    h.rest(CLOSE - 1);
    assert!(h.open());
    h.wait(1);
    assert!(!h.open());
    assert_eq!(h.r.next_wakeup(), None);
    assert!(!h.r.animation_frame_requested());
}

#[test]
fn the_pointer_can_cross_the_gap_into_the_card_and_back() {
    let mut h = Harness::new();
    h.show();
    let card = h.card();
    assert_eq!(card.y, 34.);
    // In the gap, the card survives for the close delay.
    h.to([20., 32.]);
    h.rest(CLOSE / 2);
    h.to([20., card.y + 5.]);
    h.rest(5_000);
    assert!(h.open());
    assert_eq!(h.r.next_wakeup(), None);
    h.to([20., 15.]);
    h.rest(5_000);
    assert!(h.open());
    h.to([20., 32.]);
    h.rest(CLOSE);
    assert!(!h.open());
}

#[test]
fn content_scrolls_selects_and_takes_presses_without_closing() {
    let mut h = Harness::new();
    h.show();
    let at = h.center("scroll");
    h.to(at);
    h.ui.wheel(&mut h.r, at, [0., 30.], Modifiers::default())
        .unwrap();
    h.prepare();
    assert_eq!(h.find("scroll").unwrap().scroll_offset, [0., 30.]);

    // Select text, dragging out of the card. Focus inside holds it open.
    let text = h.bounds("text");
    h.event(PointerEvent::Pressed([text.x, text.y + 5.]));
    h.to([text.x + 300., text.y + 5.]);
    h.rest(5_000);
    h.event(PointerEvent::Released([text.x + 300., text.y + 5.]));
    assert_eq!(h.ui.selected_text(), Some("motor speed"));
    h.key(KeyboardKey::Control);
    h.rest(5_000);
    assert!(h.open());

    // A press outside reaches what it hits, and closes the card by moving focus.
    h.click(h.center("behind"));
    assert_eq!(h.read(|p| p.behind), 1);
    h.rest(CLOSE);
    assert!(!h.open());
}

#[test]
fn a_link_can_close_its_card() {
    let mut h = Harness::new();
    h.show();
    let link = h.bounds("link");
    h.to([link.x + 4., link.y + 4.]);
    h.click([link.x + 4., link.y + 4.]);
    assert_eq!(h.read(|p| p.links), 1);
    assert!(!h.open());
    h.rest(5_000);
    assert!(!h.open());
}

#[test]
fn a_press_or_key_on_the_target_closes_until_the_pointer_returns() {
    let mut h = Harness::new();
    h.show();
    h.click([20., 15.]);
    assert_eq!(h.read(|p| p.clicks), 1);
    h.rest(5_000);
    assert!(!h.open());
    h.to([390., 290.]);
    h.show();
    h.key(KeyboardKey::Character("a".into()));
    assert!(!h.open());
    h.to([390., 290.]);
    h.show();
    // Escape works without focus, and is consumed.
    h.ui.focus(h.id("behind"));
    h.prepare();
    assert!(h.key(KeyboardKey::Escape));
    assert!(!h.open());
    assert!(!h.key(KeyboardKey::Escape));
}

#[test]
fn keyboard_focus_opens_the_card_and_tab_enters_and_leaves_it() {
    let mut h = Harness::new();
    h.ui.focus_next(false);
    assert_eq!(h.ui.focused_element(), Some(h.id("target")));
    h.prepare();
    h.rest(OPEN);
    assert!(h.open());
    assert_eq!(h.ui.focused_element(), Some(h.id("target")));
    // As the native host does: route the key, then move focus.
    let tab = |h: &mut Harness| {
        assert!(!h.key(KeyboardKey::Tab));
        h.ui.focus_next(false);
        h.prepare();
    };
    tab(&mut h);
    assert_eq!(h.ui.focused_element(), Some(h.id("link")));
    h.rest(5_000);
    assert!(h.open());
    // Escape returns focus to the target, and does not reopen the card.
    assert!(h.key(KeyboardKey::Escape));
    assert!(!h.open());
    assert_eq!(h.ui.focused_element(), Some(h.id("target")));
    h.rest(5_000);
    assert!(!h.open());

    h.ui.focus(h.id("behind"));
    h.prepare();
    h.ui.focus(h.id("target"));
    h.prepare();
    h.rest(OPEN);
    tab(&mut h);
    tab(&mut h);
    assert_eq!(h.ui.focused_element(), Some(h.id("pin")));
    tab(&mut h);
    assert_eq!(h.ui.focused_element(), Some(h.id("behind")));
    h.rest(CLOSE);
    assert!(!h.open());
}

#[test]
fn the_target_controls_and_names_the_card() {
    let mut h = Harness::new();
    let controls = |h: &Harness| h.ui.semantic_node(h.id("target")).unwrap().controls;
    assert_eq!(controls(&h), None);
    h.show();
    let surface = controls(&h).unwrap();
    let node = h.ui.semantic_node(surface).unwrap();
    assert_eq!(node.role, SemanticRole::Group);
    assert_eq!(node.labelled_by, Some(h.id("target")));
    assert!(h.ui.semantic_node(h.id("text")).is_some());
}

#[test]
fn area_cards_follow_the_area_under_the_pointer() {
    let mut h = Harness::new();
    let editor = h.bounds("editor");
    let at = |i: f32, y: f32| [editor.x + i * 40. + 20., editor.y + y];
    h.to(at(0., 40.));
    h.rest(5_000);
    assert!(!h.open(), "no area there");
    h.to(at(1., 10.));
    h.rest(OPEN);
    let card = h.card();
    // Above the token, aligned with it.
    assert_eq!(card.x, editor.x + 40.);
    assert_eq!(card.y + card.height, editor.y - 4.);
    let shown = |h: &Harness| h.find("type").unwrap().text.unwrap().to_owned();
    let first = shown(&h);
    // Motion within the token costs nothing.
    let evaluations = h.ui.stats().component_evaluations;
    h.to([editor.x + 41., editor.y + 3.]);
    assert_eq!(h.ui.stats().component_evaluations, evaluations);

    // Crossing a neighbor on the way in keeps the card and its content.
    h.to(at(2., 5.));
    h.rest(CLOSE / 2);
    h.to([card.x + 5., card.y + 5.]);
    h.rest(5_000);
    assert_eq!(shown(&h), first);
    // Resting on the neighbor shows its card.
    h.to(at(2., 5.));
    h.rest(CLOSE);
    assert_ne!(shown(&h), first);
    assert_eq!(h.card().x, editor.x + 80.);
    let label = h.ui.semantics().find(|n| n.label == Some("Type"));
    assert_eq!(label.unwrap().role, SemanticRole::Group);

    // Scrolling closes it, and the next motion starts over.
    h.ui.wheel(&mut h.r, at(2., 5.), [0., 10.], Modifiers::default())
        .unwrap();
    h.prepare();
    assert!(!h.open());
    h.to(at(2., 6.));
    h.rest(OPEN);
    assert!(h.open());

    // Typing hides it over this token, not over the next one.
    h.ui.focus(h.id("editor"));
    h.prepare();
    h.key(KeyboardKey::Character("a".into()));
    h.to(at(2., 7.));
    h.rest(OPEN);
    assert!(!h.open());
    h.to(at(3., 7.));
    h.rest(OPEN);
    assert!(h.open());
}

#[test]
fn a_drag_does_not_open_area_cards() {
    let mut h = Harness::new();
    let editor = h.bounds("editor");
    h.event(PointerEvent::Pressed([editor.x + 5., editor.y + 5.]));
    h.to([editor.x + 60., editor.y + 5.]);
    h.rest(OPEN);
    assert!(!h.open());
}

/// A card whose target scrolls, inside a popover.
#[derive(Default)]
struct Nested {
    dismissed: usize,
}
impl View for Nested {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let card = hover_card(cx, button("target").key("target").height(30.), |_| {
            button("Inside").key("inside").size(300., 60.)
        });
        stack().size(400., 300.).child(
            popover([10., 10.], card)
                .width(100.)
                .on_dismiss(cx.listener(|s, _: &DismissEvent, _| s.dismissed += 1)),
        )
    }
}
#[test]
fn a_press_in_a_card_is_not_outside_the_popover_it_belongs_to() {
    let mut r = Runtime::new();
    r.begin_frame(Duration::ZERO);
    let page = r.update(|cx| cx.new(|_| Nested::default()));
    let mut ui = Ui::new(&mut r, page.clone()).unwrap();
    let frame = |ui: &mut Ui<Nested>, r: &mut Runtime, ms| {
        r.begin_frame(Duration::from_millis(ms));
        ui.prepare(r, SIZE, &mut Measure).unwrap();
    };
    frame(&mut ui, &mut r, 1);
    let find = |ui: &Ui<Nested>, key: &str| {
        let found = ui.elements().find(|e| e.key == Some(&Key::from(key)));
        found.unwrap().bounds
    };
    let target = find(&ui, "target");
    ui.pointer(&mut r, PointerEvent::Moved([target.x + 5., target.y + 5.]))
        .unwrap();
    frame(&mut ui, &mut r, 16);
    frame(&mut ui, &mut r, 16 + OPEN);
    let inside = find(&ui, "inside");
    let at = [inside.x + 250., inside.y + 20.];
    ui.pointer(&mut r, PointerEvent::Moved(at)).unwrap();
    ui.pointer(&mut r, PointerEvent::Pressed(at)).unwrap();
    assert_eq!(r.update(|cx| page.read(cx).dismissed), 0);
    ui.pointer(&mut r, PointerEvent::Released(at)).unwrap();
    ui.pointer(&mut r, PointerEvent::Pressed([390., 290.]))
        .unwrap();
    assert_eq!(r.update(|cx| page.read(cx).dismissed), 1);
}
