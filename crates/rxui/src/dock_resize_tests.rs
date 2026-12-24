use crate::FixedMeasure as Measure;
use crate::*;

/// Panes of at least 100 by 80 with 10-unit dividers, 620 wide: 200 for each of three.
struct Row {
    tree: DockTree,
    events: Vec<(DockNodeId, ResizeEvent)>,
}
impl View for Row {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        dock(&self.tree, |key| {
            dock_panel(format!("{key:?}"), label("Content"))
        })
        .min_pane_size(100., 80.)
        .divider_size(10.)
        .on_event(cx.listener(|s, e: &DockEvent, _| {
            if let DockEvent::Resize { split, event } = e {
                s.events.push((*split, *event));
            }
            // The last event of a removed split is stale.
            let _ = s.tree.apply(e);
        }))
    }
}
struct Test {
    r: Runtime,
    e: Entity<Row>,
    ui: Ui,
    size: [f32; 2],
}
impl Test {
    fn new(tree: DockTree) -> Self {
        let mut r = Runtime::new();
        let e = r.update(|cx| {
            cx.new(|_| Row {
                tree,
                events: Vec::new(),
            })
        });
        let ui = Ui::new(&mut r, e.clone()).unwrap();
        let mut test = Self {
            r,
            e,
            ui,
            size: [620., 300.],
        };
        test.prepare();
        test
    }
    fn prepare(&mut self) {
        self.ui
            .prepare(&mut self.r, self.size, &mut Measure)
            .unwrap();
    }
    fn tree(&mut self) -> DockTree {
        self.r.update(|cx| self.e.read(cx).tree.clone())
    }
    fn events(&mut self) -> Vec<(DockNodeId, ResizeEvent)> {
        (self.r).update(|cx| self.e.update(cx, |s, _| std::mem::take(&mut s.events)))
    }
    /// Widths of the panes, from left to right.
    fn widths(&self) -> Vec<f32> {
        let mut lists: Vec<_> = (self.ui.semantics())
            .filter(|n| n.role == SemanticRole::TabList)
            .map(|n| self.ui.element(n.id).unwrap().bounds)
            .collect();
        lists.sort_by(|a, b| a.x.total_cmp(&b.x));
        lists.iter().map(|b| b.width.round()).collect()
    }
    /// Horizontal dividers, from left to right.
    fn dividers(&self) -> Vec<(ElementId, RangeInfo, Bounds)> {
        let mut dividers: Vec<_> = (self.ui.semantics())
            .filter(|n| n.role == SemanticRole::Splitter)
            .map(|n| {
                (
                    n.id,
                    n.range.unwrap(),
                    self.ui.element(n.id).unwrap().bounds,
                )
            })
            .filter(|(_, range, _)| range.axis == Axis::Horizontal)
            .collect();
        dividers.sort_by(|a, b| a.2.x.total_cmp(&b.2.x));
        dividers
    }
    fn press(&mut self, divider: usize) -> [f32; 2] {
        let b = self.dividers()[divider].2;
        let point = [b.x + 5., b.y + b.height * 0.5];
        self.ui
            .pointer(&mut self.r, PointerEvent::Pressed(point))
            .unwrap();
        self.prepare();
        point
    }
    fn drag(&mut self, from: [f32; 2], delta: f32) -> Vec<f32> {
        self.ui
            .pointer(&mut self.r, PointerEvent::Moved([from[0] + delta, from[1]]))
            .unwrap();
        self.prepare();
        self.widths()
    }
    fn key(&mut self, key: KeyboardKey) {
        self.ui
            .key(
                &mut self.r,
                KeyEvent {
                    key,
                    physical_key: Default::default(),
                    modifiers: Modifiers::default(),
                    pressed: true,
                    repeat: false,
                },
            )
            .unwrap();
        self.prepare();
    }
}
/// `a | (b | c)` or `(a | b) | c`, each 200 wide.
fn three(nested_right: bool, pixels: bool) -> DockTree {
    let position = |size: f32, of: f32| {
        if pixels {
            SplitPosition::Pixels(size)
        } else {
            SplitPosition::Fraction(size / of)
        }
    };
    let mut tree = DockTree::from_panels(["a"]).unwrap();
    let a = tree.root().id();
    if nested_right {
        let b = tree
            .split(a, DockSide::Right, "b", position(200., 610.))
            .unwrap();
        tree.split(b, DockSide::Right, "c", position(200., 400.))
            .unwrap();
    } else {
        tree.split(a, DockSide::Right, "c", position(410., 610.))
            .unwrap();
        tree.split(a, DockSide::Right, "b", position(200., 400.))
            .unwrap();
    }
    tree
}
const SHAPES: [(bool, bool); 4] = [(true, false), (true, true), (false, false), (false, true)];

#[test]
fn a_divider_pushes_the_next_pane_and_gives_the_space_back() {
    for (right, pixels) in SHAPES {
        let mut t = Test::new(three(right, pixels));
        let before = t.tree();
        assert_eq!(t.widths(), [200., 200., 200.]);
        // The last divider to the left: b first, then a, then nothing.
        let from = t.press(1);
        assert_eq!(t.drag(from, -60.), [200., 140., 260.]);
        assert_eq!(t.drag(from, -150.), [150., 100., 350.]);
        assert_eq!(t.drag(from, -500.), [100., 100., 400.]);
        assert_eq!(t.drag(from, -110.), [190., 100., 310.]);
        assert_eq!(t.drag(from, -60.), [200., 140., 260.]);
        assert_eq!(t.drag(from, 40.), [200., 240., 160.]);
        assert_eq!(t.drag(from, 0.), [200., 200., 200.]);
        assert_eq!(t.tree(), before, "exactly as at press");
        // Escape, with both splits changed.
        t.drag(from, -170.);
        assert_ne!(t.tree(), before);
        t.key(KeyboardKey::Escape);
        assert_eq!(t.tree(), before);
        assert_eq!(t.widths(), [200., 200., 200.]);
        assert!(t.ui.captured_pointer().is_none());
        assert_eq!(t.drag(from, -90.), [200., 200., 200.]);

        // The first divider to the right, kept after release.
        let from = t.press(0);
        assert_eq!(t.drag(from, 60.), [260., 140., 200.]);
        assert_eq!(t.drag(from, 130.), [330., 100., 170.]);
        t.ui.pointer(&mut t.r, PointerEvent::Released([from[0] + 130., from[1]]))
            .unwrap();
        t.prepare();
        assert_eq!(t.drag(from, 0.), [330., 100., 170.]);
    }
}
#[test]
fn every_pushed_split_reports_a_complete_drag() {
    for escape in [false, true] {
        let mut t = Test::new(three(true, false));
        let outer = t.tree().root().id();
        let from = t.press(1);
        t.drag(from, -50.);
        assert!(t.events().iter().all(|(split, _)| *split != outer));
        t.drag(from, -150.);
        t.drag(from, -160.);
        if escape {
            t.key(KeyboardKey::Escape);
        } else {
            t.ui.pointer(&mut t.r, PointerEvent::Released([from[0] - 160., from[1]]))
                .unwrap();
        }
        let last = if escape {
            ResizePhase::Cancel
        } else {
            ResizePhase::End
        };
        let events = t.events();
        let of = |outer_split: bool| -> Vec<_> {
            (events.iter())
                .filter(|(split, _)| (*split == outer) == outer_split)
                .map(|(_, e)| e.phase)
                .collect()
        };
        let drag = ResizePhase::Drag;
        assert_eq!(of(true), [ResizePhase::Begin, drag, drag, last]);
        assert_eq!(of(false), [drag, drag, last]);
        assert!(events.iter().all(|(_, e)| e.first_size <= e.available));
    }
}
#[test]
fn keys_and_assistive_values_push_too() {
    let mut t = Test::new(three(true, false));
    let (id, range, _) = t.dividers()[1];
    // Along the whole row of panes, not only the innermost split.
    assert_eq!([range.min, range.max].map(f32::round), [210., 510.]);
    assert_eq!(range.value.round(), 410.);
    let set = |t: &mut Test, value| {
        t.ui.semantic_action(
            &mut t.r,
            SemanticAction::SetNumericValue { target: id, value },
            &mut Measure,
        )
        .unwrap();
        t.prepare();
    };
    set(&mut t, 310.);
    assert_eq!(t.widths(), [200., 100., 300.]);
    t.ui.focus(id);
    t.key(KeyboardKey::ArrowLeft);
    assert_eq!(t.widths(), [192., 100., 308.]);
    t.key(KeyboardKey::Home);
    assert_eq!(t.widths(), [100., 100., 400.]);
    t.events();
    t.key(KeyboardKey::ArrowLeft);
    assert!(t.events().is_empty(), "nothing is left to push");
    t.key(KeyboardKey::End);
    assert_eq!(t.widths(), [100., 400., 100.]);
}
#[test]
fn dividers_do_not_push_across_the_other_axis() {
    // a | ((b | c) / d)
    let mut tree = DockTree::from_panels(["a"]).unwrap();
    let half = SplitPosition::Fraction(0.5);
    let a = tree.root().id();
    let b = tree.split(a, DockSide::Right, "b", half).unwrap();
    tree.split(b, DockSide::Bottom, "d", half).unwrap();
    tree.split(b, DockSide::Right, "c", half).unwrap();
    let mut t = Test::new(tree);
    let left = |t: &Test| t.dividers()[0].2.x.round();
    let before = left(&t);
    let from = t.press(1);
    t.drag(from, -400.);
    assert_eq!(left(&t), before);
    let (_, range, _) = t.dividers()[1];
    assert_eq!(range.value.round(), 100.);
}
#[test]
fn a_resized_window_goes_on_from_the_new_sizes() {
    let mut t = Test::new(three(true, false));
    let from = t.press(1);
    t.drag(from, -150.);
    t.size[0] = 720.;
    t.prepare();
    let wide = t.widths();
    // The first motion finds the new sizes and later ones move from there.
    assert_eq!(t.drag(from, -140.), wide);
    let moved = t.drag(from, -130.);
    assert!((moved[2] - wide[2] + 10.).abs() <= 1., "{wide:?} {moved:?}");
    assert!((moved[1] - wide[1] - 10.).abs() <= 1., "{wide:?} {moved:?}");
}
#[test]
fn removing_a_panel_during_a_push_cancels_what_is_left() {
    let mut t = Test::new(three(true, false));
    let from = t.press(1);
    t.drag(from, -150.);
    t.events();
    (t.r).update(|cx| t.e.update(cx, |s, _| s.tree.remove(&Key::from("c"))));
    t.prepare();
    assert!(t.ui.captured_pointer().is_none());
    assert!(
        t.events()
            .iter()
            .all(|(_, e)| e.phase == ResizePhase::Cancel)
    );
    assert_eq!(t.widths().len(), 2);
}
