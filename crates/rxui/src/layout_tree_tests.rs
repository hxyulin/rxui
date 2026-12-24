//! Random trees get the same layout as from `TaffyTree`.
use super::*;

struct Random(u64);
impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
    fn one_in(&mut self, chance: u64) -> bool {
        self.below(chance) == 0
    }
    fn size(&mut self, limit: u64) -> f32 {
        self.below(limit * 10) as f32 / 10.
    }
}

#[derive(Clone, Copy, Debug)]
enum Leaf {
    Empty,
    /// Wraps into lines of 10 points.
    Text(f32),
    /// Keeps its proportions.
    Image([f32; 2]),
}
#[derive(Clone, Debug)]
struct Spec {
    style: Style,
    leaf: Leaf,
    children: Vec<Spec>,
}

/// `unusual` is how rarely a box has a style that only Taffy handles.
fn style(random: &mut Random, unusual: u64) -> Style {
    let mut style = Style::<String> {
        flex_shrink: random.below(2) as f32,
        position: if random.one_in(4) {
            Position::Static
        } else {
            Position::Relative
        },
        ..Style::default()
    };
    if random.one_in(2) {
        style.flex_direction = FlexDirection::Column;
    }
    if random.one_in(3) {
        style.size.width = length(random.size(120));
    }
    if random.one_in(3) {
        style.size.height = length(random.size(60));
    }
    if random.one_in(3) {
        style.gap = Size {
            width: length(random.size(8)),
            height: length(random.size(8)),
        };
    }
    if random.one_in(3) {
        style.padding = Rect {
            left: length(random.size(9)),
            right: length(random.size(9)),
            top: length(random.size(9)),
            bottom: length(random.size(9)),
        };
    }
    if random.one_in(5) {
        style.border = length(random.size(3));
    }
    let align = |random: &mut Random| {
        [
            AlignItems::STRETCH,
            AlignItems::START,
            AlignItems::CENTER,
            AlignItems::FLEX_START,
            AlignItems::END,
            AlignItems::BASELINE,
        ][random.below(6) as usize]
    };
    if random.one_in(3) {
        style.align_items = align(random);
    }
    if random.one_in(6) {
        style.align_self = Some(align(random));
    }
    if random.one_in(unusual) {
        match random.below(12) {
            0 => style.flex_grow = 1.,
            1 => style.flex_wrap = FlexWrap::Wrap,
            2 => style.size.width = percent(random.size(1)),
            3 => style.size.height = percent(random.size(1)),
            4 => style.max_size.width = length(random.size(60)),
            5 => style.max_size.height = percent(random.size(1)),
            6 => style.min_size.width = length(random.size(60)),
            7 => style.margin.left = length(random.size(9)),
            8 => style.display = Display::None,
            9 => style.position = Position::Absolute,
            10 => style.overflow.y = Overflow::Scroll,
            _ => style.justify_content = JustifyContent::SPACE_BETWEEN,
        }
    }
    style
}
fn spec(random: &mut Random, depth: u32, unusual: u64) -> Spec {
    let count = if depth == 0 { 0 } else { random.below(5) };
    Spec {
        style: style(random, unusual),
        leaf: match random.below(5) {
            0 => Leaf::Empty,
            1 => Leaf::Image([random.size(50) + 1., random.size(50) + 1.]),
            _ => Leaf::Text(random.size(90)),
        },
        children: (0..count)
            .map(|_| spec(random, depth - 1, unusual))
            .collect(),
    }
}

fn measure(leaf: Leaf, input: LayoutInput, style: &Style) -> LayoutOutput {
    let mut output = compute_leaf_layout(
        input,
        style,
        |_, _| 0.,
        |known, available| {
            let content = Size {
                width: known.width.and(available.width.into_option()),
                height: known.height.and(available.height.into_option()),
            }
            .map(|size| size.map(|size| size.max(0.)));
            let natural = match leaf {
                Leaf::Empty => Size::ZERO,
                Leaf::Text(natural) => {
                    let limit = content.width.unwrap_or(match available.width {
                        AvailableSpace::Definite(width) => width,
                        AvailableSpace::MinContent => 0.,
                        AvailableSpace::MaxContent => f32::INFINITY,
                    });
                    // Words of 15 points.
                    let width = natural.min((limit / 15.).floor().max(1.) * 15.);
                    let lines = if natural > 0. {
                        (natural / width).ceil()
                    } else {
                        1.
                    };
                    Size {
                        width,
                        height: lines * 10.,
                    }
                }
                Leaf::Image([w, h]) => match (content.width, content.height) {
                    (Some(width), None) => Size {
                        width,
                        height: width * h / w,
                    },
                    (None, Some(height)) => Size {
                        width: height * w / h,
                        height,
                    },
                    _ => Size {
                        width: w,
                        height: h,
                    },
                },
            };
            content.unwrap_or(natural)
        },
    );
    if matches!(leaf, Leaf::Text(_)) {
        output.baselines.first = Some(7.);
    }
    output
}

fn id(serial: usize) -> ElementId {
    ElementId {
        tree: 0,
        serial: serial as u64,
    }
}
fn build(tree: &mut LayoutTree, spec: &Spec, leaves: &mut Vec<Leaf>) -> NodeId {
    let node = tree.insert(
        spec.style.clone(),
        id(leaves.len()),
        matches!(spec.leaf, Leaf::Image(_)),
    );
    leaves.push(spec.leaf);
    let children: Vec<_> = spec
        .children
        .iter()
        .map(|child| build(tree, child, leaves))
        .collect();
    tree.set_children(node, &children);
    node
}
fn build_taffy(tree: &mut TaffyTree<Leaf>, spec: &Spec) -> NodeId {
    let children: Vec<_> = spec
        .children
        .iter()
        .map(|child| build_taffy(tree, child))
        .collect();
    let node = tree
        .new_with_children(spec.style.clone(), &children)
        .unwrap();
    tree.set_node_context(node, Some(spec.leaf)).unwrap();
    node
}
fn available(random: &mut Random) -> Size<AvailableSpace> {
    let mut side = || match random.below(4) {
        0 => AvailableSpace::MaxContent,
        1 => AvailableSpace::MinContent,
        _ => AvailableSpace::Definite(random.size(400)),
    };
    Size {
        width: side(),
        height: side(),
    }
}
/// Lays the tree out and counts the measurements.
fn compute(
    tree: &mut LayoutTree,
    root: NodeId,
    available: Size<AvailableSpace>,
    leaves: &[Leaf],
) -> usize {
    let mut measured = 0;
    tree.compute(root, available, &mut |input, id, style| {
        measured += 1;
        measure(leaves[id.serial as usize], input, style)
    });
    measured
}
fn numbers(layout: &Layout) -> Vec<f32> {
    let edges = |rect: Rect<f32>| [rect.left, rect.right, rect.top, rect.bottom];
    [
        [
            layout.location.x,
            layout.location.y,
            layout.size.width,
            layout.size.height,
        ],
        edges(layout.scrollable_overflow_rect.rect()),
        edges(layout.padding),
        edges(layout.border),
        edges(layout.margin),
        [
            layout.order as f32,
            layout.scrollbar_size.width,
            layout.scrollbar_size.height,
            0.,
        ],
    ]
    .concat()
}
fn difference(a: &Layout, b: &Layout) -> Option<String> {
    let (a, b) = (numbers(a), numbers(b));
    (a.iter().zip(&b).any(|(a, b)| (a - b).abs() > 0.01)).then(|| format!("{a:?}\n{b:?}"))
}

/// Compares with `TaffyTree`. Returns the measurements of both, or how they differ.
fn compare(spec: &Spec, available: Size<AvailableSpace>) -> Result<[usize; 2], String> {
    let mut leaves = Vec::new();
    let mut tree = LayoutTree::default();
    let root = build(&mut tree, spec, &mut leaves);
    let ours = compute(&mut tree, root, available, &leaves);

    let mut taffy = TaffyTree::new();
    taffy.disable_rounding();
    let taffy_root = build_taffy(&mut taffy, spec);
    let mut theirs = 0;
    taffy
        .compute_layout_with_measure(taffy_root, available, |input, _, leaf, style| {
            theirs += 1;
            measure(*leaf.unwrap(), input, style)
        })
        .unwrap();

    let mut pairs = vec![(root, taffy_root)];
    while let Some((node, other)) = pairs.pop() {
        if let Some(difference) = difference(tree.layout(node), taffy.layout(other).unwrap()) {
            return Err(format!("{difference}\n{available:?}\n{spec:#?}"));
        }
        let others = taffy.children(other).unwrap();
        pairs.extend(tree.children(node).iter().copied().zip(others));
    }
    Ok([ours, theirs])
}

#[test]
fn random_trees_have_the_layout_of_taffy() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..4_000 {
        let spec = spec(&mut random, 4, u64::MAX);
        compare(&spec, available(&mut random)).unwrap();
    }
    // With percentages and the like, some answers of Taffy's cache depend on the order of
    // the questions (see `LayoutTree::compute`), which is not the same here.
    let different = (0..4_000)
        .filter_map(|_| {
            let spec = spec(&mut random, 4, 5);
            compare(&spec, available(&mut random)).err()
        })
        .collect::<Vec<_>>();
    assert!(
        different.len() <= 4,
        "{} trees, such as\n{}",
        different.len(),
        different[0]
    );
}

#[test]
fn rows_of_labels_measure_less_than_taffy() {
    let boxed = |flex_direction, children| Spec {
        style: Style {
            flex_direction,
            position: Position::Relative,
            gap: length(2.),
            ..Style::default()
        },
        leaf: Leaf::Empty,
        children,
    };
    let labels = |count| {
        vec![
            Spec {
                leaf: Leaf::Text(20.),
                ..boxed(FlexDirection::Row, Vec::new())
            };
            count
        ]
    };
    let rows = vec![boxed(FlexDirection::Row, labels(5)); 4];
    let spec = boxed(FlexDirection::Column, rows);
    let space = Size {
        width: AvailableSpace::Definite(400.),
        height: AvailableSpace::Definite(300.),
    };
    let [ours, theirs] = compare(&spec, space).unwrap();
    // 20 labels, asked for a length, two breadths and the final layout.
    assert!(ours <= 80 && ours * 2 < theirs, "{ours} of {theirs}");
}

#[test]
fn a_changed_tree_has_the_layout_of_a_new_one() {
    let mut random = Random(0xd1b5_4a32_d192_ed03);
    for _ in 0..1_000 {
        let spec = spec(&mut random, 4, u64::MAX);
        // The size stays: Taffy can keep a stale one after a change (see `LayoutTree::compute`).
        let available = available(&mut random);
        let mut leaves = Vec::new();
        let mut tree = LayoutTree::default();
        let root = build(&mut tree, &spec, &mut leaves);
        for _ in 0..4 {
            compute(&mut tree, root, available, &leaves);
            // Ids follow the order of insertion.
            let node = NodeId::from(random.below(leaves.len() as u64) as usize);
            if random.one_in(2) {
                leaves[usize::from(node)] = Leaf::Text(random.size(90));
                tree.mark_dirty(node);
            } else {
                tree.set_style(node, style(&mut random, u64::MAX));
            }
            compute(&mut tree, root, available, &leaves);

            let mut fresh = LayoutTree::default();
            for item in tree.items.iter().flatten() {
                fresh.insert(item.style.clone(), item.element, item.proportional);
            }
            for index in 0..leaves.len() {
                fresh.set_children(index.into(), tree.children(index.into()));
            }
            compute(&mut fresh, root, available, &leaves);
            for index in 0..leaves.len() {
                let (kept, new) = (tree.layout(index.into()), fresh.layout(index.into()));
                if let Some(difference) = difference(kept, new) {
                    panic!("box {index}\n{difference}\n{available:?}\n{spec:#?}");
                }
            }
        }
    }
}

#[test]
fn boxes_move_and_leave() {
    let mut tree = LayoutTree::default();
    let [a, b, child] = [0, 1, 2].map(|serial| tree.insert(Style::default(), id(serial), false));
    tree.set_children(a, &[child]);
    tree.set_children(b, &[child]);
    assert_eq!(tree.parent(child), Some(b));
    assert!(tree.children(a).is_empty());

    compute(&mut tree, b, Size::MAX_CONTENT, &[Leaf::Empty; 3]);
    assert!(!tree.dirty(b));
    tree.remove(child);
    assert!(tree.dirty(b) && tree.children(b).is_empty());

    // The next box takes the free place and nothing else of the old one.
    tree.set_children(a, &[b]);
    tree.remove(a);
    assert_eq!(tree.parent(b), None);
    let next = tree.insert(Style::default(), id(3), false);
    assert_eq!(next, a);
    assert!(tree.children(next).is_empty() && tree.dirty(next));
}

#[test]
fn a_box_changed_while_hidden_has_the_layout_of_a_new_one() {
    let leaves = [
        Leaf::Empty,
        Leaf::Text(86.),
        Leaf::Image([60., 10.]),
        Leaf::Empty,
        Leaf::Empty,
        Leaf::Empty,
        Leaf::Empty,
    ];
    let style = |flex_direction, display| Style {
        flex_direction,
        display,
        flex_shrink: 1.,
        ..Style::default()
    };
    let (row, column) = (FlexDirection::Row, FlexDirection::Column);
    let space = Size {
        width: AvailableSpace::Definite(47.),
        height: AvailableSpace::Definite(100.),
    };
    let build = |tree: &mut LayoutTree| {
        let nodes = [column, row, row, row, column, column, row].map(|direction| {
            let serial = tree.items.len();
            let image = matches!(leaves[serial], Leaf::Image(_));
            tree.insert(style(direction, Display::Flex), id(serial), image)
        });
        let [empty, label, _, inner, middle, panel, root] = nodes;
        tree.set_children(inner, &[empty, label]);
        tree.set_children(middle, &[inner]);
        tree.set_children(panel, &[middle]);
        tree.set_children(root, &[panel]);
        nodes
    };

    let mut tree = LayoutTree::default();
    let nodes = build(&mut tree);
    let [empty, label, image, inner, middle, panel, root] = nodes;
    compute(&mut tree, root, space, &leaves);
    tree.set_style(panel, style(column, Display::None));
    compute(&mut tree, root, space, &leaves);
    tree.set_children(inner, &[empty, label, image]);
    tree.set_style(panel, style(column, Display::Flex));
    tree.mark_dirty(middle);
    compute(&mut tree, root, space, &leaves);

    let mut new = LayoutTree::default();
    build(&mut new);
    new.set_children(inner, &[empty, label, image]);
    compute(&mut new, root, space, &leaves);
    for node in nodes {
        assert_eq!(difference(tree.layout(node), new.layout(node)), None);
    }
}
