//! Finds the old element of a recorded one among its siblings.
use crate::{
    key::KeyId,
    record::{Node, NodeContent},
    tree::{Kind, NONE, Tree, What},
};
use rustc_hash::{FxHashMap, FxHashSet};

/// What an old element and a recorded one have in common: key, kind and kind of content.
type Want = (Option<KeyId>, Kind, u8);
pub(crate) fn want(node: &Node, content: Option<&NodeContent>) -> Want {
    let content = match content {
        None => 0,
        Some(NodeContent::Build(_)) => 1,
        Some(NodeContent::Part(_)) => 2,
        Some(NodeContent::When(..)) => 3,
        Some(NodeContent::Sized(_)) => 4,
        Some(NodeContent::Canvas(_)) => 5,
        Some(NodeContent::Each(..)) => 6,
        Some(NodeContent::Movable(_)) => 7,
        Some(NodeContent::Popup(spec)) => 8 + u8::from(spec.is_dialog()),
        // Only templates have it.
        Some(NodeContent::Row(_)) => u8::MAX,
    };
    (node.key, node.kind, content)
}
fn want_of(tree: &Tree, e: u32) -> Want {
    let extra = tree.extra(e);
    let content = match extra.and_then(|x| x.scope.as_ref()) {
        None => 0,
        Some(scope) => match &scope.what {
            What::Build(_) => 1,
            What::Part(_) => 2 + u8::from(scope.condition.is_some()),
            What::Sized(_) => 4,
            What::Canvas(..) => 5,
            What::Each(_) => 6,
            What::Movable(_) => 7,
            What::Popup(spec) => 8 + u8::from(spec.is_dialog()),
        },
    };
    let key = extra.and_then(|x| x.key);
    (key, tree.heads[e as usize].kind, content)
}

#[cfg(test)]
thread_local! {
    /// Elements and states that searches went through.
    pub(crate) static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
#[inline(always)]
pub(crate) fn count_steps(steps: usize) {
    #[cfg(test)]
    STEPS.set(STEPS.get() + steps);
    let _ = steps;
}
/// After so many siblings, a search counts as a long one.
const LONG: u32 = 32;
/// So many long searches among the same siblings are cheaper than an index.
const FEW: u32 = 2;

/// The searches of one run. Most runs find each element at once, and need nothing of this.
#[derive(Default)]
pub(crate) struct Searches(FxHashMap<u32, Siblings>);
/// Old siblings that a long search went through.
#[derive(Default)]
struct Siblings {
    long: u32,
    /// Those that no node has yet, with the first one at the end.
    index: Option<FxHashMap<Want, Vec<u32>>>,
    /// Those that were found without the index since it was made.
    used: FxHashSet<u32>,
}
impl Searches {
    /// Finds the first old element from `next` on. All before it are taken already. `at` names the
    /// parent in this run.
    pub fn find(&mut self, tree: &Tree, at: u32, next: u32, want: Want) -> Option<u32> {
        if next == NONE {
            return None;
        }
        if want_of(tree, next) == want {
            if !self.0.is_empty()
                && let Some(siblings) = self.0.get_mut(&at)
            {
                siblings.used.insert(next);
            }
            return Some(next);
        }
        if !self.0.is_empty()
            && let Some(Siblings {
                index: Some(index),
                used,
                ..
            }) = self.0.get_mut(&at)
        {
            let found = index.get_mut(&want)?;
            return std::iter::from_fn(|| found.pop()).find(|e| !used.contains(e));
        }
        let (mut e, mut steps) = (tree.links[next as usize].next, 0);
        while e != NONE && want_of(tree, e) != want {
            e = tree.links[e as usize].next;
            steps += 1;
        }
        count_steps(steps as usize);
        let found = (e != NONE).then_some(e);
        if steps > LONG {
            self.note_long(tree, at, next, found);
        }
        found
    }
    #[cold]
    fn note_long(&mut self, tree: &Tree, at: u32, next: u32, found: Option<u32>) {
        let siblings = self.0.entry(at).or_default();
        siblings.long += 1;
        if siblings.long <= FEW {
            return;
        }
        let mut index: FxHashMap<Want, Vec<u32>> = FxHashMap::default();
        let mut e = next;
        while e != NONE {
            if found != Some(e) {
                index.entry(want_of(tree, e)).or_default().push(e);
            }
            e = tree.links[e as usize].next;
        }
        index.values_mut().for_each(|all| all.reverse());
        siblings.used.clear();
        siblings.index = Some(index);
    }
}
