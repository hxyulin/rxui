use crate::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

fn prepare<T: View>(runtime: &mut Runtime, ui: &mut Ui<T>, size: [f32; 2]) {
    ui.prepare(runtime, size, &mut FixedMeasure).unwrap();
}
fn find<'a, T: View>(ui: &'a Ui<T>, key: &str) -> Option<ElementInfo<'a>> {
    ui.elements().find(|e| e.key == Some(&Key::from(key)))
}
fn width<T: View>(ui: &Ui<T>, key: &str) -> f32 {
    find(ui, key)
        .unwrap_or_else(|| panic!("no element {key}"))
        .bounds
        .width
}

struct HalfWindow(Rc<Cell<usize>>);
impl View for HalfWindow {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.0.set(self.0.get() + 1);
        let [width, height] = cx.window_size();
        column().key("half").size(width / 2., height / 2.)
    }
}
struct Parent {
    evaluations: Rc<Cell<usize>>,
    child: Entity<HalfWindow>,
}
impl View for Parent {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.evaluations.set(self.evaluations.get() + 1);
        column().child(self.child.clone())
    }
}
#[test]
fn only_views_that_read_the_window_size_follow_it() {
    let (reader, parent) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut runtime = Runtime::new();
    let child = runtime.update(|cx| cx.new(|_| HalfWindow(reader.clone())));
    let root = runtime.update(|cx| {
        cx.new(|_| Parent {
            evaluations: parent.clone(),
            child: child.clone(),
        })
    });
    let mut ui = Ui::new(&mut runtime, root).unwrap();
    for (size, evaluations) in [
        ([800., 600.], 1),
        ([800., 600.], 1),
        ([500., 600.], 2),
        ([500., 300.], 3),
        ([500., 300.], 3),
    ] {
        prepare(&mut runtime, &mut ui, size);
        let half = find(&ui, "half").unwrap().bounds;
        assert_eq!([half.width, half.height], size.map(|v| v / 2.));
        assert_eq!((reader.get(), parent.get()), (evaluations, 1));
    }
    // Another placement of the same entity sees its own size, also as a root view.
    let mut second = Ui::new(&mut runtime, child).unwrap();
    prepare(&mut runtime, &mut second, [200., 100.]);
    prepare(&mut runtime, &mut second, [300., 100.]);
    assert_eq!(width(&second, "half"), 150.);
    prepare(&mut runtime, &mut ui, [500., 300.]);
    assert_eq!(width(&ui, "half"), 250.);
}

#[test]
fn test_ui_reports_its_size_as_the_window_size() {
    let mut test =
        TestUi::with_measure([200, 80], HalfWindow(Rc::default()), FixedMeasure).unwrap();
    assert_eq!(test.element("half").unwrap().unwrap().bounds.width, 100.);
    test.resize([300, 80]);
    assert_eq!(test.element("half").unwrap().unwrap().bounds.width, 150.);
}

/// State shared by the container tests; `describe` is the view under test.
struct Fixture {
    describe: fn(&Fixture, &mut ViewContext<'_, Fixture>) -> Element,
    /// Every value a container was built for, in order.
    built: Rc<RefCell<Vec<String>>>,
    pane: f32,
    text: String,
    selected: usize,
    shown: bool,
    scroll: ScrollHandle,
    rows: VirtualRows,
}
type Cx<'a> = ViewContext<'a, Fixture>;
struct Harness {
    runtime: Runtime,
    root: Entity<Fixture>,
    ui: Ui<Fixture>,
    size: [f32; 2],
}
impl Harness {
    fn new(describe: fn(&Fixture, &mut Cx<'_>) -> Element, size: [f32; 2]) -> Self {
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            cx.new(|_| Fixture {
                describe,
                built: Rc::default(),
                pane: 200.,
                text: String::new(),
                selected: 0,
                shown: false,
                scroll: ScrollHandle::new(),
                rows: (0..500u64).map(|i| (i, 30.)).collect(),
            })
        });
        let ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut harness = Self {
            runtime,
            root,
            ui,
            size,
        };
        harness.prepare();
        harness
    }
    fn prepare(&mut self) {
        // Measured lists may refine poor estimates over more frames; each is right.
        for _ in 0..5 {
            prepare(&mut self.runtime, &mut self.ui, self.size);
            self.check_rows();
            if !self.ui.needs_prepare(&self.runtime).unwrap() {
                return;
            }
        }
        panic!("preparation does not settle");
    }
    fn resize(&mut self, size: [f32; 2]) {
        self.size = size;
        self.prepare();
    }
    fn update(&mut self, f: impl FnOnce(&mut Fixture)) {
        let root = self.root.clone();
        self.runtime.update(|cx| root.update(cx, |s, _| f(s)));
    }
    /// Values built since the last call.
    fn built(&mut self) -> Vec<String> {
        let root = self.root.clone();
        self.runtime
            .update(|cx| root.read(cx).built.borrow_mut().drain(..).collect())
    }
    fn height(&self, key: &str) -> f32 {
        find(&self.ui, key).unwrap().bounds.height
    }
    /// Checks every visible `row` against its own width; returns how many there are.
    fn check_rows(&self) -> usize {
        let mut count = 0;
        for row in self.ui.elements() {
            if row.key == Some(&"compact".into()) || row.key == Some(&"full".into()) {
                let compact = row.key == Some(&"compact".into());
                assert_eq!(compact, row.bounds.width < 300., "{:?}", row.bounds);
                count += 1;
            }
        }
        count
    }
}
impl View for Fixture {
    fn view(&self, cx: &mut Cx<'_>) -> impl IntoElement {
        (self.describe)(self, cx)
    }
}
/// A row that is 60 high below a width of 300 and 20 high from there.
fn adaptive(cx: &Cx<'_>) -> Element {
    cx.container_width(
        |width| width < 300.,
        |this: &Fixture, compact, _| {
            let name = if *compact { "compact" } else { "full" };
            this.built.borrow_mut().push(name.into());
            column()
                .key(name)
                .fill_width()
                .height(if *compact { 60. } else { 20. })
        },
    )
}

#[test]
fn first_frame_is_built_once_for_its_width_and_follows_only_the_breakpoint() {
    let mut h = Harness::new(
        |_, cx| column().fill_width().child(adaptive(cx).key("row")),
        [400., 300.],
    );
    assert_eq!(h.built(), ["full"]);
    assert_eq!((h.check_rows(), h.height("row")), (1, 20.));
    let stats = h.ui.stats();
    h.prepare();
    assert_eq!(h.ui.stats(), stats);
    for width in [390., 350., 301., 300.] {
        h.resize([width, 300.]);
    }
    assert_eq!(h.built(), [""; 0]);
    h.resize([299., 300.]);
    assert_eq!(h.built(), ["compact"]);
    assert_eq!((h.check_rows(), h.height("row")), (1, 60.));
    h.resize([200., 300.]);
    assert_eq!(h.built(), [""; 0]);
    h.resize([640., 300.]);
    assert_eq!(h.built(), ["full"]);
    assert_eq!((h.check_rows(), h.height("row")), (1, 20.));
}

#[test]
fn state_and_width_changes_in_one_frame_build_once_for_the_final_width() {
    fn view(s: &Fixture, cx: &mut Cx<'_>) -> Element {
        row()
            .fill_width()
            .child(column().width(s.pane).height(10.))
            .child(adaptive(cx).key("row").flex_grow(1.).flex_basis(0.))
    }
    let mut h = Harness::new(view, [600., 300.]);
    assert_eq!(h.built(), ["full"]);
    // A splitter drag in the owner: one build per step, never for the old width.
    for (pane, expected) in [(250., "full"), (350., "compact"), (400., "compact")] {
        h.update(|s| s.pane = pane);
        h.prepare();
        assert_eq!(h.built(), [expected]);
        assert_eq!(width(&h.ui, "row"), 600. - pane);
        h.check_rows();
    }
}

#[test]
fn content_never_contributes_its_width_and_size_containers_ignore_its_height() {
    fn view(s: &Fixture, cx: &mut Cx<'_>) -> Element {
        let wide = || column().key("wide").size(900., 70.).flex_shrink(0.);
        row()
            .fill_height()
            .child(
                // Sized by its label, not by the container's wider content.
                column()
                    .key("fit")
                    .padding(5.)
                    .child(label("0123456789"))
                    .child(
                        cx.container_width(
                            |w| w,
                            move |_, w, _| wide().accessibility_label(w.to_string()),
                        )
                        .key("width"),
                    ),
            )
            .child(
                cx.container_size(
                    |size| size,
                    |_, size, _| {
                        column()
                            .key("fill")
                            .fill_height()
                            .accessibility_label(format!("{size:?}"))
                            .child(column().size(10., 2000.).flex_shrink(0.))
                    },
                )
                .key("size")
                .padding(10.)
                .width(s.pane),
            )
    }
    let mut h = Harness::new(view, [600., 300.]);
    let bounds = |h: &Harness, key: &str| {
        let b = find(&h.ui, key).unwrap().bounds;
        [b.width, b.height]
    };
    assert_eq!(bounds(&h, "fit"), [90., 300.]);
    assert_eq!(bounds(&h, "width"), [80., 70.]);
    assert_eq!(bounds(&h, "size"), [200., 300.]);
    assert_eq!(bounds(&h, "fill"), [180., 280.]);
    h.update(|s| s.pane = 120.);
    h.resize([600., 200.]);
    assert_eq!(bounds(&h, "fill"), [100., 180.]);
    let id = find(&h.ui, "fill").unwrap().id;
    let label = h.ui.semantic_node(id).unwrap().label.map(str::to_owned);
    assert_eq!(label.as_deref(), Some("[100.0, 180.0]"));
}

#[test]
fn width_containers_take_a_definite_height() {
    fn view(_: &Fixture, cx: &mut Cx<'_>) -> Element {
        let content = |key: &'static str| {
            move |_: &Fixture, _: &bool, _: &mut Cx<'_>| {
                column().key(key).fill_width().fill_height()
            }
        };
        column()
            .fill_height()
            .child(column().height(40.))
            .child(
                cx.container_width(|w| w < 300., content("grown"))
                    .flex_grow(1.)
                    .flex_basis(0.),
            )
            .child(
                cx.container_width(|w| w < 300., content("fixed"))
                    .height(50.),
            )
    }
    let h = Harness::new(view, [400., 300.]);
    assert_eq!((h.height("grown"), h.height("fixed")), (210., 50.));
}

#[test]
fn nested_containers_build_from_the_outside_in() {
    fn view(_: &Fixture, cx: &mut Cx<'_>) -> Element {
        cx.container_width(
            |width| width < 500.,
            |this, narrow, cx| {
                this.built.borrow_mut().push(format!("outer {narrow}"));
                let inner = adaptive(cx).key("inner");
                if *narrow {
                    column().child(inner)
                } else {
                    row().child(column().width(250.)).child(inner.width(250.))
                }
            },
        )
    }
    let mut h = Harness::new(view, [400., 300.]);
    assert_eq!(h.built(), ["outer true", "full"]);
    h.check_rows();
    // Both change: the inner container is built once, for its final width.
    h.resize([600., 300.]);
    assert_eq!(h.built(), ["outer false", "compact"]);
    assert_eq!(h.check_rows(), 1);
    h.resize([610., 300.]);
    assert_eq!(h.built(), [""; 0]);
    h.resize([200., 300.]);
    assert_eq!(h.built(), ["outer true", "compact"]);
    assert_eq!(h.check_rows(), 1);
}

#[test]
fn feedback_from_height_to_width_is_bounded_and_stable_when_idle() {
    fn view(_: &Fixture, cx: &mut Cx<'_>) -> Element {
        // Full content is tall enough to wrap the column into two lines, which
        // halves the container; compact content unwraps it again.
        column()
            .size(400., 100.)
            .layout(|s| s.flex_wrap = taffy::style::FlexWrap::Wrap)
            .child(
                cx.container_width(
                    |width| width < 300.,
                    |this, compact, _| {
                        this.built.borrow_mut().push(compact.to_string());
                        column().height(if *compact { 40. } else { 90. })
                    },
                )
                .layout(|s| s.size.width = taffy::prelude::auto()),
            )
            .child(column().height(40.))
    }
    let mut h = Harness::new(view, [400., 300.]);
    assert_eq!(h.built(), ["false", "true", "false"]);
    let stats = h.ui.stats();
    h.prepare();
    h.prepare();
    assert_eq!(h.ui.stats(), stats);
}

#[test]
fn virtual_and_measured_lists_show_settled_rows() {
    fn fixed(s: &Fixture, cx: &mut Cx<'_>) -> Element {
        virtual_list(500, 60., &s.scroll, cx, |_| adaptive(cx))
            .fill_height()
            .into_element()
    }
    fn measured(s: &Fixture, cx: &mut Cx<'_>) -> Element {
        variable_list(&s.rows, &s.scroll, cx, |_| adaptive(cx))
            .measured()
            .fill_height()
            .into_element()
    }
    for (view, rows) in [
        (fixed as fn(&Fixture, &mut Cx<'_>) -> Element, [5, 5]),
        (measured, [15, 5]),
    ] {
        let mut h = Harness::new(view, [500., 300.]);
        assert!(h.check_rows() >= rows[0], "{}", h.check_rows());
        h.resize([250., 300.]);
        assert!(h.check_rows() >= rows[1]);
        h.built();
        let point = [50., 50.];
        assert!(h.ui.scroll(point, [0., 1000.]).unwrap());
        h.prepare();
        assert!(h.check_rows() >= rows[1]);
        // Only the rows that scrolling mounted or described are built.
        assert!(h.built().iter().all(|b| b == "compact"));
        h.resize([500., 300.]);
        assert!(h.check_rows() >= rows[0]);
    }
}

#[test]
fn scroll_offsets_survive_the_layouts_between_builds() {
    fn view(s: &Fixture, cx: &mut Cx<'_>) -> Element {
        column()
            .key("scroll")
            .fill_width()
            .fill_height()
            .scroll_y()
            .scroll_handle(s.scroll.clone())
            .child(
                cx.container_width(
                    |width| (width / 100.) as u32,
                    |_, step, _| {
                        // Rows replaced at every step, so none is laid out before.
                        column().key(*step).height(2000. + *step as f32)
                    },
                )
                .key("content"),
            )
    }
    let mut h = Harness::new(view, [500., 300.]);
    h.ui.scroll([10., 10.], [0., 1700.]).unwrap();
    for size in [450., 350., 550.] {
        h.resize([size, 300.]);
        let offset = find(&h.ui, "scroll").unwrap().scroll_offset[1];
        assert_eq!(offset, 1700.);
    }
    assert_eq!(h.height("content"), 2005.);
}

#[test]
fn split_panes_docks_and_overlays_contain_their_own_widths() {
    fn split(s: &Fixture, cx: &mut Cx<'_>) -> Element {
        split_row(adaptive(cx).key("a"), adaptive(cx).key("b"))
            .position(SplitPosition::Pixels(s.pane))
            .into_element()
    }
    fn docked(_: &Fixture, cx: &mut Cx<'_>) -> Element {
        let mut tree = DockTree::from_panels(["a"]).unwrap();
        tree.split(
            tree.root().id(),
            DockSide::Right,
            "b",
            SplitPosition::Pixels(200.),
        )
        .unwrap();
        dock(&tree, |_| dock_panel("Panel", adaptive(cx))).into_element()
    }
    fn overlay(_: &Fixture, cx: &mut Cx<'_>) -> Element {
        column()
            .fill_width()
            .child(adaptive(cx))
            .child(popover([5., 5.], adaptive(cx)).width(250.))
    }
    for view in [
        split as fn(&Fixture, &mut Cx<'_>) -> Element,
        docked,
        overlay,
    ] {
        let mut h = Harness::new(view, [600., 300.]);
        assert_eq!(h.check_rows(), 2);
        let mut built = h.built();
        built.sort();
        assert_eq!(built, ["compact", "full"]);
        h.resize([450., 300.]);
        h.resize([280., 300.]);
        assert_eq!(h.check_rows(), 2);
    }
    let mut h = Harness::new(split, [600., 300.]);
    h.update(|s| s.pane = 400.);
    h.prepare();
    assert_eq!(h.check_rows(), 2);
}

#[test]
fn an_overlay_opened_by_a_container_is_laid_out_in_the_same_frame() {
    fn view(_: &Fixture, cx: &mut Cx<'_>) -> Element {
        cx.container_width(
            |width| width < 300.,
            |_, compact, cx| {
                let root = column();
                if *compact {
                    root.child(popover([5., 5.], adaptive(cx)).width(220.))
                } else {
                    root
                }
            },
        )
    }
    let mut h = Harness::new(view, [400., 300.]);
    assert_eq!(h.check_rows(), 0);
    h.resize([280., 300.]);
    assert_eq!(h.check_rows(), 1);
    h.resize([400., 300.]);
    assert_eq!(h.check_rows(), 0);
}

#[test]
fn every_animation_frame_shows_content_for_its_width() {
    fn view(s: &Fixture, cx: &mut Cx<'_>) -> Element {
        let width = cx.animate(
            "pane",
            s.pane,
            Transition::linear(Duration::from_millis(100)),
        );
        column().child(adaptive(cx).key("row").width(width))
    }
    let mut h = Harness::new(view, [600., 300.]);
    h.runtime.begin_frame(Duration::ZERO);
    h.prepare();
    h.update(|s| s.pane = 400.);
    let mut widths = Vec::new();
    for frame in 0..12 {
        h.runtime.begin_frame(Duration::from_millis(frame * 10));
        h.prepare();
        assert_eq!(h.check_rows(), 1);
        widths.push(width(&h.ui, "row"));
    }
    assert!(widths.iter().any(|w| *w > 200. && *w < 300.), "{widths:?}");
    assert!(widths.iter().any(|w| *w > 300. && *w < 400.), "{widths:?}");
    assert_eq!(widths.last(), Some(&400.));
    assert!(!h.runtime.animation_frame_requested());
}

#[test]
fn hidden_containers_wait_and_are_right_when_shown() {
    fn view(s: &Fixture, cx: &mut Cx<'_>) -> Element {
        tabs()
            .selected(s.selected)
            .content_policy(TabContentPolicy::KeepMounted)
            .tab(tab(0usize, "A", column()))
            .tab(tab(1usize, "B", adaptive(cx)))
            .into_element()
    }
    let mut h = Harness::new(view, [600., 300.]);
    h.resize([500., 300.]);
    h.update(|s| s.text.push('a'));
    h.prepare();
    assert_eq!(h.built(), [""; 0]);
    h.update(|s| s.selected = 1);
    h.prepare();
    assert_eq!((h.check_rows(), h.built()), (1, vec!["full".into()]));
    h.update(|s| s.selected = 0);
    h.prepare();
    h.resize([280., 300.]);
    h.built();
    h.update(|s| s.selected = 1);
    h.prepare();
    assert_eq!((h.check_rows(), h.built()), (1, vec!["compact".into()]));
}

#[test]
fn content_has_its_own_state_listeners_and_dependencies() {
    fn view(s: &Fixture, cx: &mut Cx<'_>) -> Element {
        s.built.borrow_mut().push("view".into());
        cx.container_width(
            |width| width < 300.,
            |this, _, cx| {
                this.built.borrow_mut().push("content".into());
                let open = cx.use_state(|_| false);
                let toggle = open.clone();
                column()
                    .child(
                        button(open.read(cx).to_string())
                            .key("toggle")
                            .on_click(cx.listener(move |_, _, cx| {
                                cx.unchanged();
                                toggle.update(cx, |open, _| *open = !*open);
                            })),
                    )
                    .child(
                        text_input(this.text.clone())
                            .key("input")
                            .on_change(cx.listener(|this, edit: &TextChangeEvent, _| {
                                this.text = edit.value.clone();
                            })),
                    )
            },
        )
    }
    let mut h = Harness::new(view, [400., 300.]);
    assert_eq!(h.built(), ["view", "content"]);
    let toggle = find(&h.ui, "toggle").unwrap().id;
    h.ui.focus(toggle);
    h.ui.activate_focused(&mut h.runtime).unwrap();
    h.prepare();
    // Local state rebuilds the content alone, and survives a breakpoint change.
    assert_eq!(h.built(), ["content"]);
    h.resize([200., 300.]);
    assert_eq!(h.built(), ["content"]);
    assert_eq!(h.ui.element(toggle).unwrap().text, Some("true"));
    // Text events between frames see the text of the event before.
    let input = find(&h.ui, "input").unwrap().id;
    h.ui.focus(input);
    for text in ["a", "b", "c"] {
        let event = TextInputEvent::Insert(text.into());
        h.ui.text_input(&mut h.runtime, event, &mut FixedMeasure)
            .unwrap();
    }
    assert_eq!(h.runtime.update(|cx| h.root.read(cx).text.clone()), "abc");
    h.prepare();
    assert_eq!(h.ui.element(input).unwrap().text, Some("abc"));
}

#[test]
fn content_can_read_the_window_and_theme_and_place_the_same_view_only_elsewhere() {
    fn view(_: &Fixture, cx: &mut Cx<'_>) -> Element {
        cx.container_width(
            |_| (),
            |this, _, cx| {
                this.built.borrow_mut().push("content".into());
                let height = cx.window_size()[1] / 2.;
                column()
                    .key("half")
                    .height(height)
                    .background(cx.theme().palette().text)
            },
        )
    }
    let mut h = Harness::new(view, [400., 300.]);
    h.resize([400., 200.]);
    assert_eq!((h.built().len(), h.height("half")), (2, 100.));
    h.resize([300., 200.]);
    assert_eq!(h.built().len(), 1);
    h.ui.set_theme(Theme::light()).unwrap();
    h.prepare();
    assert_eq!(h.built().len(), 1);

    struct Recursive(Option<Entity<Recursive>>);
    impl View for Recursive {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            cx.container_width(|_| (), |this, _, _| column().child(this.0.clone().unwrap()))
        }
    }
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| cx.new(|_| Recursive(None)));
    runtime.update(|cx| root.update(cx, |s, _| s.0 = Some(root.clone())));
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    assert!(matches!(
        ui.prepare(&mut runtime, [400., 300.], &mut FixedMeasure),
        Err(UiError::RecursiveComponent(_))
    ));
    runtime.update(|cx| root.update(cx, |s, _| s.0 = None));
}

#[test]
fn a_failed_build_is_retried() {
    fn view(_: &Fixture, cx: &mut Cx<'_>) -> Element {
        column().fill_width().child(cx.container_width(
            |width| width < 300.,
            |this, compact, _| {
                let bad = *compact && !this.shown;
                column().key("row").height(if bad { f32::NAN } else { 20. })
            },
        ))
    }
    let mut h = Harness::new(view, [400., 300.]);
    let error =
        h.ui.prepare(&mut h.runtime, [200., 300.], &mut FixedMeasure);
    assert!(matches!(error, Err(UiError::InvalidStyle)));
    assert!(!h.ui.is_prepared());
    h.update(|s| s.shown = true);
    h.resize([200., 300.]);
    assert_eq!(width(&h.ui, "row"), 200.);
}

#[cfg(debug_assertions)]
thread_local! {
    static WARNINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
#[cfg(debug_assertions)]
#[test]
fn containers_without_a_size_warn_once_while_they_hide_content() {
    struct Logger;
    impl log::Log for Logger {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            if record.target().starts_with("rxui::") {
                WARNINGS.with_borrow_mut(|warnings| warnings.push(record.args().to_string()));
            }
        }
        fn flush(&self) {}
    }
    log::set_logger(&Logger).unwrap();
    log::set_max_level(log::LevelFilter::Warn);

    /// `shown` shows the content, `selected` picks the case, `pane` is a pane's width.
    fn view(s: &Fixture, cx: &mut Cx<'_>) -> Element {
        let shown = s.shown;
        let content = move || if shown { label("text") } else { column() };
        let wide = cx.container_width(|_| (), move |_, _, _| column().child(content()));
        let tall = cx.container_size(|_| (), move |_, _, _| column().child(content()));
        let (wide, tall) = (wide.key("wide"), tall.key("tall"));
        let shrunk = |child: Element| row().child(column().child(child));
        match s.selected {
            0 => shrunk(wide),
            1 => column().fill_width().child(tall),
            // Hidden, closed or opening, holding only an overlay, and with a size.
            2 => shrunk(wide).layout(|s| s.display = taffy::Display::None),
            3 => column().width(s.pane).child(wide),
            4 => split_row(wide, column())
                .position(SplitPosition::Pixels(s.pane))
                .min_first(0.)
                .into_element(),
            5 => shrunk(cx.container_width(
                |_| (),
                move |_, _, _| column().child(popover([5., 5.], content()).width(50.)),
            )),
            6 => column().fill_width().child(wide).child(tall.height(50.)),
            // Only the outer container is reported.
            _ => shrunk(
                cx.container_width(
                    |_| (),
                    |_, _, cx| {
                        cx.container_width(|_| (), |_, _, _| label("text"))
                            .key("inner")
                    },
                )
                .key("outer"),
            ),
        }
    }
    let warnings = |case, size| {
        let mut h = Harness::new(view, size);
        h.update(|s| (s.selected, s.pane) = (case, 0.));
        h.prepare();
        assert_eq!(WARNINGS.take(), [""; 0], "without content, case {case}");
        h.update(|s| s.shown = true);
        h.prepare();
        h.resize([size[0] + 1., size[1]]);
        WARNINGS.take()
    };
    for (case, key, axis) in [(0, "wide", "width"), (1, "tall", "height")] {
        let warnings = warnings(case, [400., 300.]);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        for part in [key, axis, "Fixture"] {
            assert!(warnings[0].contains(part), "{warnings:?}");
        }
    }
    for case in 2..=6 {
        assert_eq!(warnings(case, [400., 300.]), [""; 0], "case {case}");
    }
    assert_eq!(warnings(1, [400., 0.]), [""; 0], "no window");
    let mut h = Harness::new(view, [400., 300.]);
    h.update(|s| s.selected = 7);
    h.prepare();
    let warnings = WARNINGS.take();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("outer"), "{warnings:?}");
}
