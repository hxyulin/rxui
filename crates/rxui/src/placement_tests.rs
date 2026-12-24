//! Positions are the same whether unchanged subtrees are skipped or visited.
use super::*;
use crate::testing::{FixedMeasure, TestUi};
use crate::*;

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
    fn one_in(&mut self, chance: usize) -> bool {
        self.below(chance) == 0
    }
}

#[derive(Clone)]
struct Spec {
    key: usize,
    text: usize,
    row: bool,
    /// 0 for none, 1 to clip, 2 to scroll, 3 to clip with the style of none.
    clip: usize,
    radius: usize,
    padding: usize,
    size: Option<[usize; 2]>,
    hidden: bool,
    absolute: bool,
    /// Its children belong to an entity, which can change alone.
    view: Option<Entity<Part>>,
    /// Content of a popover beside it.
    popover: Option<Box<Spec>>,
    children: Vec<Spec>,
}
struct Part(Vec<Spec>);
impl View for Part {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().children(self.0.iter().map(build))
    }
}
fn build(spec: &Spec) -> Element {
    let mut element = if spec.row { row() } else { column() };
    element = element.key(format!("n{}", spec.key));
    if spec.clip == 1 {
        element = element.clip();
    } else if spec.clip == 2 {
        element = element.scroll();
    } else if spec.clip == 3 {
        element = element
            .clip()
            .layout(|style| style.overflow = Style::<String>::default().overflow);
    }
    element = element
        .radius(spec.radius as f32)
        .padding(spec.padding as f32);
    if let Some([width, height]) = spec.size {
        element = element.size(width as f32, height as f32);
    }
    if spec.absolute {
        element = element.absolute().left(spec.text as f32);
    }
    if spec.hidden {
        element.style.display = Display::None;
    }
    if spec.text > 0 {
        element = element.child(label("x".repeat(spec.text)));
    }
    if let Some(content) = &spec.popover {
        let anchor = AnchorHandle::new();
        element = element
            .anchor_handle(anchor.clone())
            .child(popover(anchor, build(content)));
    }
    match &spec.view {
        Some(view) => element.child(view.clone()),
        None => element.children(spec.children.iter().map(build)),
    }
}
fn random_spec(random: &mut Random, next: &mut usize, depth: usize) -> Spec {
    *next += 1;
    let key = *next;
    let count = if depth == 0 { 0 } else { random.below(4) };
    Spec {
        key,
        text: random.below(9),
        row: random.one_in(2),
        clip: random.below(6).saturating_sub(2),
        radius: random.below(3) * 4,
        padding: random.below(3),
        size: (random.one_in(3)).then(|| [random.below(120), random.below(80)]),
        hidden: random.one_in(10),
        absolute: random.one_in(10),
        view: None,
        popover: (depth > 1 && random.one_in(12))
            .then(|| Box::new(random_spec(random, next, depth - 1))),
        children: (0..count)
            .map(|_| random_spec(random, next, depth - 1))
            .collect(),
    }
}
fn count(specs: &[Spec]) -> usize {
    (specs.iter())
        .map(|spec| {
            1 + count(&spec.children)
                + spec
                    .popover
                    .iter()
                    .map(|p| count(std::slice::from_ref(p)))
                    .sum::<usize>()
        })
        .sum()
}
/// Calls `change` with the box number `index` in the tree.
fn at(specs: &mut [Spec], index: &mut usize, change: &mut dyn FnMut(&mut Spec)) {
    for spec in specs {
        if *index == 0 {
            change(spec);
            *index = usize::MAX;
            return;
        }
        *index = index.wrapping_sub(1);
        if let Some(content) = &mut spec.popover {
            at(std::slice::from_mut(content), index, change);
        }
        at(&mut spec.children, index, change);
        if *index == usize::MAX {
            return;
        }
    }
}
fn mutate(random: &mut Random, next: &mut usize, specs: &mut [Spec]) {
    let mut index = random.below(count(specs).max(1));
    at(specs, &mut index, &mut |spec| match random.below(11) {
        0..3 => spec.text = random.below(9),
        3 => spec.clip = random.below(4),
        4 => spec.radius = random.below(3) * 4,
        5 => spec.padding = random.below(3),
        6 => spec.hidden = !spec.hidden,
        7 => spec.absolute = !spec.absolute,
        8 => spec.size = (random.one_in(2)).then(|| [random.below(120), random.below(80)]),
        9 => spec.children.push(random_spec(random, next, 1)),
        _ if spec.children.is_empty() => {}
        _ => {
            let child = random.below(spec.children.len());
            if random.one_in(2) {
                spec.children.remove(child);
            } else {
                spec.children.rotate_left(child);
            }
        }
    });
}

type Position = (
    [Bounds; 3],
    bool,
    [f32; 4],
    [[f32; 2]; 3],
    Option<RoundedClip>,
    Vec<RoundedClip>,
);
fn positions(ui: &Ui) -> HashMap<ElementId, Position> {
    (ui.nodes.iter())
        .map(|(id, node)| {
            let position = (
                [node.bounds, node.content_bounds, node.clip_bounds],
                node.visible,
                node.border,
                [node.scroll_offset, node.scroll_range, node.painted_offset],
                node.rounded_clip,
                node.rounded_clips.to_vec(),
            );
            (*id, position)
        })
        .collect()
}
fn check(ui: &mut Ui, seed: u64, step: usize) {
    let skipped = positions(ui);
    let boxes: Vec<_> = ui.nodes.values().map(|node| node.layout).collect();
    for layout in boxes {
        ui.taffy.mark_moved(layout);
    }
    ui.refresh_geometry().unwrap();
    let visited = positions(ui);
    for (id, position) in &visited {
        assert_eq!(&skipped[id], position, "seed {seed}, step {step}, {id:?}");
    }
}

struct Page {
    specs: Vec<Spec>,
}
impl View for Page {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().children(self.specs.iter().map(build))
    }
}

#[test]
fn skipping_unchanged_subtrees_gives_the_positions_of_a_full_visit() {
    for seed in 1..=150u64 {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut next = 0;
        let specs = (0..4)
            .map(|_| random_spec(&mut random, &mut next, 3))
            .collect();
        let mut test = TestUi::with_measure([300, 200], Page { specs }, FixedMeasure).unwrap();
        let page = test.entity().clone();
        // Some boxes keep their children in an entity of their own.
        let views: Vec<_> = (0..2)
            .map(|_| {
                let part = Part(vec![random_spec(&mut random, &mut next, 2)]);
                test.runtime().update(|cx| cx.new(|_| part))
            })
            .collect();
        test.runtime().update(|cx| {
            page.update(cx, |page, _| {
                for (spec, view) in page.specs.iter_mut().zip(&views) {
                    spec.view = Some(view.clone());
                }
            })
        });
        test.settle().unwrap();
        for step in 0..40 {
            match random.below(6) {
                0..2 => test.runtime().update(|cx| {
                    page.update(cx, |page, _| {
                        mutate(&mut random, &mut next, &mut page.specs)
                    })
                }),
                2 => {
                    let view = &views[random.below(2)];
                    test.runtime().update(|cx| {
                        view.update(cx, |part, _| mutate(&mut random, &mut next, &mut part.0))
                    });
                }
                3 => {
                    let size = [200 + random.below(200), 100 + random.below(200)];
                    test.resize(size.map(|side| side as u32));
                }
                _ => {
                    let scrolls: Vec<_> = (test.ui().nodes.iter())
                        .filter(|(_, node)| node.scroll_range != [0.; 2])
                        .map(|(id, _)| *id)
                        .collect();
                    if !scrolls.is_empty() {
                        let id = scrolls[random.below(scrolls.len())];
                        let offset = [random.below(60) as f32, random.below(60) as f32];
                        test.parts().1.set_scroll_offset(id, offset).unwrap();
                    }
                }
            }
            // Changes can also come together.
            if !random.one_in(3) {
                test.settle().unwrap();
                check(test.parts().1, seed, step);
            }
        }
    }
}

struct Lines {
    first: &'static str,
}
impl View for Lines {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let line = |key: &'static str, text| row().key(key).height(20.).child(label(text));
        column()
            .child(line("first", self.first))
            .child(line("second", "same"))
    }
}

/// A wrong value in a skipped element stays, and a visit corrects it.
#[test]
fn a_change_leaves_the_elements_in_other_rows_alone() {
    let mut test = TestUi::with_measure([200, 100], Lines { first: "a" }, FixedMeasure).unwrap();
    test.settle().unwrap();
    let wrong = [7.; 4];
    let text = |test: &mut TestUi<Lines, FixedMeasure>, key: &'static str| {
        let ui = test.parts().1;
        let row = *(ui.nodes.iter())
            .find(|(_, node)| node.element.key == Some(key.into()))
            .unwrap()
            .0;
        ui.nodes[&row].children[0]
    };
    let ids = ["first", "second"].map(|key| text(&mut test, key));
    for id in ids {
        test.parts().1.nodes.get_mut(&id).unwrap().border = wrong;
    }
    let page = test.entity().clone();
    test.runtime()
        .update(|cx| page.update(cx, |page, _| page.first = "longer"));
    test.settle().unwrap();
    assert_ne!(test.ui().nodes[&ids[0]].border, wrong);
    assert_eq!(test.ui().nodes[&ids[1]].border, wrong);
}

#[test]
fn a_new_radius_alone_reaches_the_descendants() {
    struct Round(f32);
    impl View for Round {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .clip()
                .radius(self.0)
                .size(100., 50.)
                .child(label("inside").key("inside"))
        }
    }
    let mut test = TestUi::with_measure([200, 100], Round(4.), FixedMeasure).unwrap();
    test.settle().unwrap();
    let page = test.entity().clone();
    test.runtime()
        .update(|cx| page.update(cx, |page, _| page.0 = 20.));
    test.settle().unwrap();
    let radius = |test: &TestUi<Round, FixedMeasure>| {
        let nodes = &test.ui().nodes;
        let inside = (nodes.values())
            .find(|node| node.element.key == Some("inside".into()))
            .unwrap();
        inside.rounded_clip.unwrap()
    };
    let changed = radius(&test);
    let mut fresh = TestUi::with_measure([200, 100], Round(20.), FixedMeasure).unwrap();
    fresh.settle().unwrap();
    assert_eq!(changed, radius(&fresh));
}

struct Popover {
    text: &'static str,
    shown: bool,
}
impl View for Popover {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let anchor = AnchorHandle::new();
        let mut target = row().size(20., 20.).anchor_handle(anchor.clone());
        if !self.shown {
            target.style.display = Display::None;
        }
        column()
            .child(label(self.text))
            .child(target)
            .child(popover(
                anchor,
                column().child(label("content").key("content")),
            ))
    }
}

/// Scrolling or changing a page must not repaint an open popover.
#[test]
fn an_open_popover_is_visited_only_if_it_changes() {
    let page = Popover {
        text: "a",
        shown: true,
    };
    let mut test = TestUi::with_measure([200, 200], page, FixedMeasure).unwrap();
    test.settle().unwrap();
    let content = |ui: &Ui| {
        *(ui.nodes.iter())
            .find(|(_, node)| node.element.key == Some("content".into()))
            .unwrap()
            .0
    };
    let id = content(test.ui());
    assert!(test.ui().nodes[&id].visible);
    let wrong = [7.; 4];
    test.parts().1.nodes.get_mut(&id).unwrap().border = wrong;
    let page = test.entity().clone();
    test.runtime()
        .update(|cx| page.update(cx, |page, _| page.text = "b"));
    test.settle().unwrap();
    assert_eq!(test.ui().nodes[&id].border, wrong);
    // It also hides with its anchor, which moves nothing.
    test.runtime()
        .update(|cx| page.update(cx, |page, _| page.shown = false));
    test.settle().unwrap();
    assert!(!test.ui().nodes[&id].visible);
}

#[test]
fn an_error_does_not_leave_old_clips_behind() {
    struct Far(f32, f32);
    impl View for Far {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let inner = column()
                .absolute()
                .left(3e38)
                .child(row().size(5., 5.).key("inside"));
            column()
                .clip()
                .radius(self.0)
                .size(100., 50.)
                .child(column().absolute().left(self.1).child(inner))
        }
    }
    let mut test = TestUi::with_measure([200, 100], Far(4., 0.), FixedMeasure).unwrap();
    test.settle().unwrap();
    let page = test.entity().clone();
    let mut set = |test: &mut TestUi<Far, FixedMeasure>, radius, left| {
        test.runtime()
            .update(|cx| page.update(cx, |page, _| *page = Far(radius, left)));
        test.settle()
    };
    assert!(set(&mut test, 8., 3e38).is_err());
    set(&mut test, 8., 0.).unwrap();
    let nodes = &test.ui().nodes;
    let inside = (nodes.values()).find(|node| node.element.key == Some("inside".into()));
    let mut fresh = TestUi::with_measure([200, 100], Far(8., 0.), FixedMeasure).unwrap();
    fresh.settle().unwrap();
    let nodes = &fresh.ui().nodes;
    let expected = (nodes.values()).find(|node| node.element.key == Some("inside".into()));
    assert_eq!(
        inside.unwrap().rounded_clip.unwrap(),
        expected.unwrap().rounded_clip.unwrap()
    );
}
