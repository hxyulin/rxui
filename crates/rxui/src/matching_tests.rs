//! Children keep the elements that a simple reference gives them.
use super::*;
use crate::testing::FixedMeasure;
use crate::*;

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Label,
    Row,
    Column,
    /// A view that contains itself, which fails once it is reached.
    Broken,
}
#[derive(Clone, Debug)]
struct Spec {
    key: Option<usize>,
    kind: Kind,
    children: Vec<Spec>,
}
struct Broken(WeakEntity<Self>);
impl View for Broken {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.0.upgrade().unwrap()
    }
}
struct Root {
    children: Vec<Spec>,
    broken: Entity<Broken>,
}
impl Root {
    fn build(&self, specs: &[Spec]) -> Vec<Element> {
        let build = |spec: &Spec| {
            let element = match spec.kind {
                Kind::Label => label("text"),
                Kind::Row => row(),
                Kind::Column => column(),
                Kind::Broken => self.broken.clone().into_element(),
            };
            let element = element.children(self.build(&spec.children));
            match spec.key {
                // Both domains, so that a string never matches an integer.
                Some(key) if key % 2 == 0 => element.key(key),
                Some(key) => element.key(key.to_string()),
                None => element,
            }
        };
        specs.iter().map(build).collect()
    }
}
impl View for Root {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().children(self.build(&self.children))
    }
}

fn random_spec(random: &mut Random, key: Option<usize>, depth: usize) -> Spec {
    let kind = match random.below(40) {
        0 => Kind::Broken,
        1..14 => Kind::Label,
        14..27 => Kind::Row,
        _ => Kind::Column,
    };
    let nests = depth > 0 && matches!(kind, Kind::Row | Kind::Column);
    Spec {
        key,
        kind,
        children: if nests {
            random_specs(random, depth - 1)
        } else {
            Vec::new()
        },
    }
}
fn random_specs(random: &mut Random, depth: usize) -> Vec<Spec> {
    let mut specs = Vec::new();
    for _ in 0..random.below(6) {
        insert(random, &mut specs, depth);
    }
    specs
}
/// Inserts a child, which has a key unless its random key is taken.
fn insert(random: &mut Random, specs: &mut Vec<Spec>, depth: usize) {
    let key = Some(random.below(10)).filter(|key| specs.iter().all(|s| s.key != Some(*key)));
    let index = random.below(specs.len() + 1);
    let spec = random_spec(random, key, depth);
    specs.insert(index, spec);
}
fn change(random: &mut Random, specs: &mut Vec<Spec>, depth: usize) {
    if random.below(12) == 0 {
        *specs = random_specs(random, depth);
    }
    for _ in 0..random.below(3) {
        if specs.is_empty() || random.below(3) == 0 {
            insert(random, specs, depth);
            continue;
        }
        let index = random.below(specs.len());
        match random.below(4) {
            0 => drop(specs.remove(index)),
            1 => {
                let spec = specs.remove(index);
                let index = random.below(specs.len() + 1);
                specs.insert(index, spec);
            }
            2 => specs[index] = random_spec(random, specs[index].key, depth),
            _ if depth > 0 && matches!(specs[index].kind, Kind::Row | Kind::Column) => {
                change(random, &mut specs[index].children, depth - 1);
            }
            _ => {}
        }
    }
    // A broken view stays until something replaces it, so that errors repeat.
    if random.below(2) == 0 {
        specs.retain(|spec| spec.kind != Kind::Broken);
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Retained {
    serial: u64,
    key: Option<usize>,
    kind: Kind,
    children: Vec<Retained>,
}
/// Matches `specs` to `children` in order. A keyed child takes the old one with its key,
/// an unkeyed child the next old one without a key. A child of another kind replaces it.
/// After an error, the remaining old children stay, followed by the created ones.
fn reference(children: &mut Vec<Retained>, specs: &[Spec], next: &mut u64) -> Result<(), ()> {
    let mut unkeyed = children.clone().into_iter().filter(|c| c.key.is_none());
    let mut matched = Vec::new();
    for spec in specs {
        let candidate = match spec.key {
            Some(_) => children.iter().find(|c| c.key == spec.key).cloned(),
            None => unkeyed.next(),
        };
        let serial = match candidate {
            Some(old) if old.kind == spec.kind => old.serial,
            candidate => {
                children.retain(|c| Some(c.serial) != candidate.as_ref().map(|c| c.serial));
                children.push(Retained {
                    serial: *next,
                    key: spec.key,
                    kind: spec.kind,
                    children: Vec::new(),
                });
                *next += 1;
                *next - 1
            }
        };
        if spec.kind == Kind::Broken {
            return Err(());
        }
        let child = children.iter_mut().find(|c| c.serial == serial).unwrap();
        reference(&mut child.children, &spec.children, next)?;
        matched.push(child.clone());
    }
    *children = matched;
    Ok(())
}
fn retained(ui: &Ui, id: ElementId, broken: &Entity<Broken>) -> Retained {
    let node = &ui.nodes[&id];
    Retained {
        serial: id.serial,
        key: node.element.key.as_ref().map(|key| match key {
            Key::Integer(key) => *key as usize,
            Key::String(key) => key.parse().unwrap(),
        }),
        kind: match &node.element.kind {
            ElementKind::Label(_) => Kind::Label,
            ElementKind::Row => Kind::Row,
            ElementKind::Column => Kind::Column,
            ElementKind::Component(c) if c.entity_id() == broken.id() => Kind::Broken,
            _ => unreachable!(),
        },
        children: node
            .children
            .iter()
            .map(|child| {
                assert_eq!(ui.nodes[child].parent, Some(id));
                retained(ui, *child, broken)
            })
            .collect(),
    }
}
/// Layout and the drawing order follow the children of every element.
fn assert_order(ui: &Ui) {
    let mut order = Vec::new();
    let mut waiting = vec![ui.root.unwrap()];
    while let Some(id) = waiting.pop() {
        let node = &ui.nodes[&id];
        let layouts: Vec<_> = node.children.iter().map(|c| ui.nodes[c].layout).collect();
        assert_eq!(ui.taffy.children(node.layout), layouts);
        waiting.extend(node.children.iter().rev());
        order.push(id);
    }
    assert_eq!(ui.order, order);
}
fn count(children: &[Retained]) -> usize {
    children.iter().map(|c| 1 + count(&c.children)).sum()
}

#[test]
fn children_match_as_in_a_simple_reference() {
    let (mut kept, mut created, mut failed) = (0, 0, 0);
    for seed in 1..=60 {
        let mut random = Random(seed * 0x9e37_79b9);
        let mut runtime = Runtime::new();
        let (root, broken) = runtime.update(|cx| {
            let broken = cx.new(|cx| Broken(cx.entity()));
            let children = Vec::new();
            let view = broken.clone();
            (
                cx.new(|_| Root {
                    children,
                    broken: view,
                }),
                broken,
            )
        });
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        ui.prepare(&mut runtime, [400.; 2], &mut FixedMeasure)
            .unwrap();
        let mut specs = Vec::new();
        let mut expected = Vec::new();
        for step in 0..60 {
            change(&mut random, &mut specs, 2);
            runtime.update(|cx| root.update(cx, |root, _| root.children = specs.clone()));
            let mut next = ui.next_node;
            let before = next;
            let result = reference(&mut expected, &specs, &mut next);
            let prepared = ui.prepare(&mut runtime, [400.; 2], &mut FixedMeasure);
            match prepared {
                Ok(()) => assert!(result.is_ok()),
                Err(UiError::RecursiveComponent(_)) => assert!(result.is_err()),
                Err(error) => panic!("{error}"),
            }
            let actual = retained(&ui, ui.root.unwrap(), &broken).children;
            assert_eq!(actual, expected, "seed {seed}, step {step}: {specs:#?}");
            assert_eq!(ui.nodes.len(), 1 + count(&expected));
            assert_eq!(ui.next_node, next);
            if result.is_ok() {
                assert_order(&ui);
            }
            created += next - before;
            kept += count(&expected) as u64 - (next - before).min(count(&expected) as u64);
            failed += u64::from(result.is_err());
        }
    }
    // The random lists reach every case often enough to mean something.
    assert!(
        kept > 5_000 && created > 2_000 && failed > 200,
        "{kept} {created} {failed}"
    );
}

struct Items {
    keys: Vec<usize>,
    held: Option<std::rc::Rc<()>>,
}
impl View for Items {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut root = column().children(self.keys.iter().map(|key| label("text").key(*key)));
        if let Some(held) = self.held.clone() {
            root = root
                .opacity(0.5)
                .accessibility_label("Held")
                .on_pointer_down(cx.listener(move |_, _, _| drop(held.clone())));
        }
        root
    }
}
#[test]
fn duplicate_keys_are_found_in_short_and_long_lists() {
    for len in [2, 16, 17, 40] {
        let mut runtime = Runtime::new();
        let keys: Vec<_> = (0..len - 1).chain([0]).collect();
        let root = runtime.update(|cx| cx.new(|_| Items { keys, held: None }));
        let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
        assert!(matches!(
            ui.prepare(&mut runtime, [400.; 2], &mut FixedMeasure),
            Err(UiError::DuplicateKey(Key::Integer(0)))
        ));
        runtime.update(|cx| root.update(cx, |root, _| root.keys = (0..len).collect()));
        ui.prepare(&mut runtime, [400.; 2], &mut FixedMeasure)
            .unwrap();
    }
}
#[test]
fn replaced_descriptions_release_their_content() {
    let held = std::rc::Rc::new(());
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| {
        cx.new(|_| Items {
            keys: vec![1, 2],
            held: Some(held.clone()),
        })
    });
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    ui.prepare(&mut runtime, [400.; 2], &mut FixedMeasure)
        .unwrap();
    runtime.update(|cx| root.update(cx, |root, _| root.held = None));
    ui.prepare(&mut runtime, [400.; 2], &mut FixedMeasure)
        .unwrap();
    // Only this test still holds it: neither the tree nor a kept allocation does.
    assert_eq!(std::rc::Rc::strong_count(&held), 1);
    // Elements start blank, also in a kept allocation.
    let ElementData {
        key,
        children,
        opacity,
        semantics,
        input,
        ..
    } = *column().0;
    assert!(key.is_none() && children.is_empty() && semantics.is_none() && input.is_none());
    assert_eq!(opacity, 1.);
}
