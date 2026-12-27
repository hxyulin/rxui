//! The tree for assistive technology: made once, and then updated from a queue.
use super::{CHILDREN, meaning::Facts};
use crate::{
    follow::{self, ACCESS, Follower, SELECTION, Track, new_birth},
    selection::take_found,
    tree::{Kind, NONE},
    window::Window,
};
use accesskit::{Action, Affine, Node, NodeId, Rect, Role as Native, TreeId, TreeInfo, TreeUpdate};
use rustc_hash::{FxHashMap, FxHashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

/// The node of the window.
pub(crate) const WINDOW: NodeId = NodeId(0);

/// What a node stands for. It is in the highest bits of its ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum Mark {
    Element,
    /// Has the place of what an element scrolls or scales, so that scrolling changes one place.
    Content,
    /// Has the children of a scroll area. They are apart from the place, because a node is always
    /// sent with the whole list of its children.
    Inner,
    /// The text of an input. The ID comes from the text, so an old selection cannot hit a new one.
    Text,
    Item,
}
const LOW: u32 = 29;
fn id(mark: Mark, birth: u32, low: u32) -> NodeId {
    assert!(low < 1 << LOW, "there are too many elements");
    NodeId((mark as u64) << 61 | u64::from(birth) << LOW | u64::from(low))
}
/// The mark, the birth number, and the index of the element or the key of the item.
pub(crate) fn parts(id: NodeId) -> (Mark, u32, u32) {
    let mark = match id.0 >> 61 {
        0 => Mark::Element,
        1 => Mark::Content,
        2 => Mark::Inner,
        3 => Mark::Text,
        _ => Mark::Item,
    };
    (mark, (id.0 >> LOW) as u32, (id.0 & ((1 << LOW) - 1)) as u32)
}

struct Entry {
    /// What the adapter has.
    node: Node,
    /// The pass that described it, and the one that also looked at its children.
    made: u32,
    listed: u32,
}
/// What the adapter of the platform has.
pub(crate) struct AccessTree {
    nodes: FxHashMap<NodeId, Entry>,
    /// The element for the birth number in the ID of an item.
    owners: FxHashMap<u32, u32>,
    /// Elements that refer to others which are not next to them.
    far: FxHashSet<u32>,
    /// Elements that the keyboard is at while another one has the focus.
    active: FxHashSet<NodeId>,
    pass: u32,
    title: String,
    scale: f32,
    focus: NodeId,
}
impl AccessTree {
    pub(super) fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id).map(|entry| &entry.node)
    }
    pub(super) fn owner(&self, birth: u32) -> Option<u32> {
        self.owners.get(&birth).copied()
    }
    /// All nodes, for tests.
    #[cfg(test)]
    pub(crate) fn all(&self) -> FxHashMap<NodeId, Node> {
        let nodes = self.nodes.iter();
        nodes.map(|(id, entry)| (*id, entry.node.clone())).collect()
    }
}
/// The work of one update.
#[derive(Default)]
struct Pass {
    /// Elements to describe, like [`super::Changes::queue`].
    work: Vec<u32>,
    made: FxHashMap<NodeId, Node>,
    /// Elements whose relations have to be found again.
    relate: FxHashSet<u32>,
    /// The relations of [`AccessTree::far`] can have changed.
    is_far: bool,
    /// Scroll areas whose content moved or changed.
    areas: FxHashSet<u32>,
}
impl Window {
    /// Makes the tree for assistive technology, and notes all changes from now on. The adapter of
    /// the platform asks for it. This needs a [`Self::frame`] before it. `title` is the name of
    /// the window.
    ///
    /// Without this call, accessibility costs nothing.
    pub fn start_accessibility(&mut self, title: &str) -> TreeUpdate {
        self.tree.access.queue = Some(Vec::new());
        let mut tree = Box::new(AccessTree {
            nodes: FxHashMap::default(),
            owners: FxHashMap::default(),
            far: FxHashSet::default(),
            active: FxHashSet::default(),
            pass: 0,
            title: title.to_owned(),
            scale: self.tree.scene.scale_factor,
            focus: WINDOW,
        });
        let mut pass = Pass::default();
        tree.pass = 1;
        for root in [self.tree.root, self.tree.layer] {
            self.describe_new(&mut tree, &mut pass, root);
        }
        let update = self.finish_update(&mut tree, pass, true);
        // From now on, they need a row more on both sides.
        let kinds = self.tree.heads.iter().enumerate();
        let lists = kinds.filter(|(_, head)| head.birth != 0 && head.kind == Kind::List);
        let lists = lists.map(|(e, _)| e as u32);
        let lists: Vec<_> = lists.filter(|e| self.tree.is_here(*e)).collect();
        self.tree.resized.extend(lists);
        self.access = Some(tree);
        update.expect("the first update has the whole tree")
    }
    /// The window has another title. The next [`Self::accessibility_update`] tells it, also without a
    /// frame.
    pub(crate) fn name_accessibility(&mut self, title: &str) {
        if let Some(tree) = &mut self.access {
            title.clone_into(&mut tree.title);
        }
    }
    /// Forgets the tree, because nobody uses it any more.
    pub fn stop_accessibility(&mut self) {
        self.access = None;
        self.kept_row = None;
        self.tree.access.queue = None;
    }
    /// Whether [`Self::start_accessibility`] was called and nobody stopped it.
    pub fn has_accessibility(&self) -> bool {
        self.access.is_some()
    }
    /// A node that the adapter has.
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    pub(crate) fn accessibility_node(&self, id: NodeId) -> Option<&Node> {
        self.access.as_ref()?.node(id)
    }
    /// The node with the keyboard focus now, among those that the adapter has.
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    pub(crate) fn accessibility_focus(&self) -> NodeId {
        (self.access.as_ref()).map_or(WINDOW, |tree| self.focus_id(tree))
    }
    /// Whether [`Self::accessibility_update`] has something to look at.
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    pub(crate) fn has_accessibility_changes(&self) -> bool {
        let queue = self.tree.access.queue.as_ref();
        queue.is_some_and(|queue| !queue.is_empty())
            || (self.access.as_ref()).is_some_and(|tree| tree.focus != self.focus_id(tree))
    }
    /// Gives what changed for assistive technology until the last [`Self::frame`]. Call it after
    /// each frame. It does nothing while nobody uses it.
    pub fn accessibility_update(&mut self) -> Option<TreeUpdate> {
        let queue = std::mem::take(self.tree.access.queue.as_mut()?);
        let mut tree = self.access.take()?;
        let scale = self.tree.scene.scale_factor;
        let mut pass = Pass {
            work: queue,
            ..Pass::default()
        };
        if std::mem::replace(&mut tree.scale, scale) != scale {
            pass.work.extend([self.tree.root, self.tree.layer]);
        }
        pass.work.sort_unstable();
        pass.work.dedup();
        tree.pass = tree.pass.wrapping_add(1).max(1);
        let update = self.finish_update(&mut tree, pass, false);
        self.access = Some(tree);
        update
    }
    fn finish_update(
        &mut self,
        tree: &mut AccessTree,
        mut pass: Pass,
        is_first: bool,
    ) -> Option<TreeUpdate> {
        while let Some(noted) = pass.work.pop() {
            let (e, children) = (noted & !CHILDREN, noted & CHILDREN != 0);
            // It can be gone, in another window, or be an element that its parent has not shown yet.
            let head = self.tree.heads.get(e as usize);
            let Some(birth) = head.map(|h| h.birth).filter(|b| *b != 0) else {
                continue;
            };
            let Some(entry) = tree.nodes.get(&id(Mark::Element, birth, e)) else {
                continue;
            };
            let is_done = entry.made == tree.pass && (!children || entry.listed == tree.pass);
            if !is_done && self.tree.is_here(e) {
                self.describe(tree, &mut pass, e, children);
            }
        }
        // Both ends of a relation exist only now.
        if pass.is_far {
            pass.relate.extend(&tree.far);
        }
        for e in std::mem::take(&mut pass.relate) {
            let id = self.element_id(e);
            let Some(entry) = tree.nodes.get(&id) else {
                tree.far.remove(&e);
                continue;
            };
            let known = pass.made.remove(&id);
            let mut node = known.unwrap_or_else(|| entry.node.clone());
            self.relate(tree, &pass.made, e, &mut node);
            pass.made.insert(id, node);
        }
        let focus = self.focus_id(tree);
        if tree.focus != focus || pass.made.contains_key(&focus) {
            // The node with the focus is always reachable, and so is the active one in it.
            let old = tree.node(tree.focus);
            let new = pass.made.get(&focus).or_else(|| tree.node(focus));
            let active = [old, new].map(|node| node.and_then(|n| n.active_descendant()));
            let ends = [Some(tree.focus), Some(focus)].into_iter().chain(active);
            for (mark, birth, e) in ends.flatten().map(parts) {
                if mark == Mark::Element && self.tree.is_live(e, birth) {
                    pass.areas.extend(self.area_of(tree, &pass.made, e));
                }
            }
        }
        for area in std::mem::take(&mut pass.areas) {
            if tree.nodes.contains_key(&self.element_id(area)) {
                self.mark_reachable(tree, &mut pass.made, area, focus);
            }
        }
        pass.made.insert(WINDOW, self.window_node(&tree.title));
        let mut nodes = Vec::new();
        for (id, node) in pass.made {
            let entry = tree.nodes.entry(id).or_insert_with(empty);
            if entry.node != node {
                entry.node = node.clone();
                nodes.push((id, node));
            }
        }
        nodes.sort_unstable_by_key(|(id, _)| id.0);
        if std::mem::replace(&mut tree.focus, focus) == focus && nodes.is_empty() {
            return None;
        }
        let info = is_first.then(|| {
            let mut info = TreeInfo::new(WINDOW);
            info.toolkit_name = Some("RXUI".into());
            info.toolkit_version = Some(env!("CARGO_PKG_VERSION").into());
            info
        });
        Some(TreeUpdate {
            nodes,
            tree: info,
            tree_id: TreeId::ROOT,
            focus,
        })
    }
    fn window_node(&self, title: &str) -> Node {
        let mut node = Node::new(Native::Window);
        node.set_label(title);
        let scale = f64::from(self.tree.scene.scale_factor);
        let [width, height] = self.tree.scene.size.map(|v| f64::from(v) * scale);
        node.set_bounds(Rect::new(0., 0., width, height));
        let roots = [self.tree.root, self.tree.layer];
        node.set_children(roots.map(|e| self.element_id(e)).to_vec());
        node
    }
    /// The closest node around the element with the keyboard focus.
    fn focus_id(&self, tree: &AccessTree) -> NodeId {
        let live = |&&(e, birth): &&(u32, u32)| self.tree.is_live(e, birth);
        let mut ids = (self.focus.iter().filter(live)).map(|f| id(Mark::Element, f.1, f.0));
        let shown = ids.find(|id| tree.nodes.contains_key(id));
        shown
            .filter(|id| *id != self.element_id(self.tree.root))
            .unwrap_or(WINDOW)
    }
    pub(crate) fn element_id(&self, e: u32) -> NodeId {
        id(Mark::Element, self.tree.heads[e as usize].birth, e)
    }

    fn describe_new(&mut self, tree: &mut AccessTree, pass: &mut Pass, e: u32) {
        tree.nodes.insert(self.element_id(e), empty());
        self.describe(tree, pass, e, true);
    }
    /// Describes an element, and with `children` also compares those with the ones that the
    /// adapter has.
    fn describe(&mut self, tree: &mut AccessTree, pass: &mut Pass, e: u32, children: bool) {
        let own = self.element_id(e);
        let birth = self.tree.heads[e as usize].birth;
        let kind = self.tree.heads[e as usize].kind;
        let mut facts = self.read_facts(e);
        self.add_links(e, &mut facts.items);
        let mut node = self.element_node(e, &facts);
        let was_active = match facts.active {
            true => !tree.active.insert(own),
            false => tree.active.remove(&own),
        };
        let is_active_new = was_active != facts.active;
        pass.is_far |= is_active_new;
        let holder = match kind {
            Kind::Scroll | Kind::List => id(Mark::Inner, birth, e),
            Kind::Fit => id(Mark::Content, birth, e),
            _ => own,
        };
        let known = |tree: &AccessTree| {
            let known = tree.node(holder);
            known.map_or_else(Vec::new, |node| node.children().to_vec())
        };
        let mut extra = Vec::new();
        if kind == Kind::Input {
            extra.extend(self.text_runs(e, &mut node, birth));
        }
        let access = self.access_of(e);
        let has_items = access.is_some_and(|a| a.items.is_some());
        let is_target = kind != Kind::Input && access.is_some_and(|a| a.text.is_some());
        let mut updated = Vec::new();
        let runs = if is_target {
            self.target_runs(e, &mut node, birth, tree, &mut updated)
        } else {
            Vec::new()
        };
        for item in &facts.items.all {
            let id = id(Mark::Item, birth, item.key);
            if !extra.iter().any(|(known, _)| *known == id) {
                extra.push((id, self.item_node(e, item)));
            }
        }
        if !facts.items.all.is_empty() {
            tree.owners.insert(birth, e);
        }
        if let Some(active) = facts.items.active.map(|key| id(Mark::Item, birth, key))
            && extra.iter().any(|(id, _)| *id == active)
        {
            node.set_active_descendant(active);
        }
        // The children of an input or of something that draws itself are described with it.
        let has_items = has_items || tree.owners.contains_key(&birth);
        let has_own = has_items || kind == Kind::Input || is_target;
        let mut shown = match children || has_own {
            true => self.shown_children(e),
            false => known(tree),
        };
        shown.extend(runs);
        shown.extend(extra.iter().map(|(id, _)| *id));
        if children || has_own {
            let old = known(tree);
            if old != shown {
                let new: FxHashSet<_> = shown.iter().copied().collect();
                for gone in old.into_iter().filter(|id| !new.contains(id)) {
                    self.forget(tree, pass, gone);
                }
                pass.is_far = true;
                // A popup can have another anchor now.
                let has_anchor_changed = |id: &NodeId| {
                    let is_anchor = tree.node(*id).map(|n| n.is_expanded().is_some());
                    let (mark, _, e) = parts(*id);
                    mark == Mark::Element
                        && is_anchor.is_some_and(|is| is != self.has_open_popup(e).is_some())
                };
                let changed = shown.iter().filter(|id| has_anchor_changed(id));
                pass.work.extend(changed.map(|id| parts(*id).2));
            }
            for (id, node) in extra.into_iter().chain(updated) {
                tree.nodes.entry(id).or_insert_with(empty);
                pass.made.insert(id, node);
            }
            for &child in &shown {
                if !tree.nodes.contains_key(&child) {
                    self.describe_new(tree, pass, parts(child).2);
                }
                self.relate_field(pass, child);
            }
        }
        match kind {
            Kind::Scroll | Kind::List => {
                let content = id(Mark::Content, birth, e);
                node.set_children(vec![content]);
                let scroll = self.tree.extra(e).map_or([0.; 2], |x| x.scroll);
                let mut outer = Node::new(Native::GenericContainer);
                outer.set_transform(Affine::translate((
                    -f64::from(scroll[0]),
                    -f64::from(scroll[1]),
                )));
                outer.set_children(vec![holder]);
                tree.nodes.entry(content).or_insert_with(empty);
                pass.made.insert(content, outer);
                if children {
                    let mut inner = Node::new(Native::GenericContainer);
                    inner.set_children(shown);
                    tree.nodes.entry(holder).or_insert_with(empty);
                    pass.made.insert(holder, inner);
                }
            }
            Kind::Fit => {
                let size = self.tree.geometry[e as usize].size;
                let (at, scale) = self.tree.canvas_place(e, size);
                let mut content = Node::new(Native::GenericContainer);
                content.set_transform(
                    Affine::translate((f64::from(at[0]), f64::from(at[1])))
                        * Affine::scale(f64::from(scale)),
                );
                content.set_children(shown);
                node.set_children(vec![holder]);
                tree.nodes.entry(holder).or_insert_with(empty);
                pass.made.insert(holder, content);
            }
            _ => node.set_children(shown),
        }
        if e == self.tree.layer && children {
            // A dialog hides what is below it.
            pass.work.push(self.tree.root);
            let mut popup = self.tree.links[e as usize].first;
            while popup != NONE {
                pass.work.push(popup);
                popup = self.tree.links[popup as usize].next;
            }
        }
        if self.access_of(e).is_some_and(|a| a.is_modal) {
            pass.work.push(self.tree.layer | CHILDREN);
        }
        if let Some(list) = self.list_around(e)
            && (node.is_selected().is_some() || is_active_new)
        {
            // The list, or an element that controls it, reads this row.
            pass.relate.insert(list);
            pass.is_far = true;
        }
        if self.is_related(e) {
            pass.relate.insert(e);
        }
        match self.is_far(e) {
            true => tree.far.insert(e),
            false => tree.far.remove(&e),
        };
        pass.made.insert(own, node);
        if kind.scrolls() {
            pass.areas.insert(e);
        }
        pass.areas.extend(self.area_of(tree, &pass.made, e));
        let entry = tree.nodes.entry(own).or_insert_with(empty);
        entry.made = tree.pass;
        if children {
            entry.listed = tree.pass;
        }
    }
    /// The label before a field can be another one now. The field can also be the first element of
    /// `child`.
    fn relate_field(&self, pass: &mut Pass, child: NodeId) {
        let (Mark::Element, _, e) = parts(child) else {
            return;
        };
        let first = match self.tree.heads[e as usize].kind {
            Kind::Input => e,
            Kind::Row | Kind::Column | Kind::Wrap | Kind::Stack => self.tree.first_child(e),
            _ => return,
        };
        if first != NONE && self.tree.heads[first as usize].kind == Kind::Input {
            pass.relate.insert(first);
        }
    }
    /// Forgets a node with all that is inside.
    fn forget(&mut self, tree: &mut AccessTree, pass: &mut Pass, gone: NodeId) {
        if let (Mark::Element, birth, e) = parts(gone)
            && self.tree.is_live(e, birth)
            && self.is_shown(e)
            && self.tree.is_here(e)
        {
            // It moved to another parent, which lists it in this update.
            return;
        }
        let Some(entry) = tree.nodes.remove(&gone) else {
            return;
        };
        pass.made.remove(&gone);
        for &child in entry.node.children() {
            self.forget(tree, pass, child);
        }
        if let (Mark::Element, birth, _) = parts(gone) {
            tree.owners.remove(&birth);
            tree.active.remove(&gone);
        }
    }
    fn shown_children(&self, e: u32) -> Vec<NodeId> {
        let mut all = Vec::new();
        let mut child = self.tree.first_child(e);
        while child != NONE {
            if self.is_shown(child) && !self.tree.has_left(child) {
                all.push(self.element_id(child));
            }
            child = self.tree.next_child(child, e);
        }
        all
    }

    /// Runs what an application wrote for an element, and adds what its list knows.
    fn read_facts(&mut self, e: u32) -> Facts {
        let mut facts = self.ask_facts(e);
        self.add_choice(e, &mut facts);
        facts
    }
    /// Runs what an application wrote for an element, and follows what it reads.
    fn ask_facts(&mut self, e: u32) -> Facts {
        let Some(asker) = self.asker(e).filter(|a| a.has_functions()) else {
            return Facts::default();
        };
        let list = self.tree.row_of(e).map(|row| row.0);
        let selection = list.and_then(|list| {
            Some(Follower {
                element: list,
                binding: SELECTION,
                ..self.tree.each(list)?.me
            })
        });
        let selection = selection.unwrap_or(Follower::NOBODY);
        let window = self.tree.queue_of(e);
        let run = |birth, track| {
            let me = Follower {
                element: e,
                binding: ACCESS,
                window,
                birth,
            };
            follow::run(me, selection, track, || asker.ask())
        };
        if let Some(&(birth, known)) = self.tree.access.signatures.get(&e) {
            let (facts, reads) = run(birth, Track::Signature(known));
            if reads.signature == known {
                return facts;
            }
        }
        // They read other values. The old followers die with the old birth number.
        let birth = new_birth();
        let (facts, reads) = run(birth, Track::Fresh);
        let found = take_found();
        if let Some(list) = list
            && !found.is_empty()
        {
            self.with_each(list, |_, each| {
                let all = found.into_iter().map(|selection| {
                    let seen = selection.seen();
                    (selection, seen)
                });
                each.selections.extend(all);
            });
        }
        let new = (birth, reads.signature);
        self.tree.access.signatures.insert(e, new);
        facts
    }
    /// Sets the relations of a node. Only nodes that exist count, because the adapters stop the
    /// program otherwise.
    fn relate(&self, tree: &AccessTree, made: &FxHashMap<NodeId, Node>, e: u32, node: &mut Node) {
        let shown = |e: u32| Some(self.element_id(e)).filter(|id| tree.nodes.contains_key(id));
        let has_name = match self.tree.input(e) {
            Some(_) => self.has_own_name(e),
            None => node.label().is_some(),
        };
        let labels = self.labels_of(e, has_name).into_iter();
        let labels: Vec<_> = labels.filter_map(shown).collect();
        if let Some(input) = self.tree.input(e)
            && !input.spec.placeholder.is_empty()
            && !has_name
        {
            // Not both, or a screen reader says it twice.
            let placeholder = input.spec.placeholder.as_str();
            if labels.is_empty() {
                node.set_label(placeholder);
                node.clear_placeholder();
            } else {
                node.clear_label();
                node.set_placeholder(placeholder);
            }
        }
        match labels.is_empty() {
            true => node.clear_labelled_by(),
            false => node.set_labelled_by(labels),
        }
        let controlled = self.controlled(e);
        match controlled.and_then(shown) {
            Some(id) => node.set_controls(vec![id]),
            None => node.clear_controls(),
        }
        let target = match self.tree.heads[e as usize].kind {
            Kind::List => Some(e).filter(|e| self.tree.takes_focus(*e)),
            _ => controlled,
        };
        if let Some(target) = target {
            match self.active_in(tree, made, target) {
                Some(id) => node.set_active_descendant(id),
                None => node.clear_active_descendant(),
            }
        } else if controlled.is_none() && self.access_of(e).is_none_or(|a| a.items.is_none()) {
            node.clear_active_descendant();
        }
    }
    /// What the keyboard is at in something, while an element outside or the list itself has the
    /// focus. In a list, this can also be the selected row.
    fn active_in(
        &self,
        tree: &AccessTree,
        made: &FxHashMap<NodeId, Node>,
        around: u32,
    ) -> Option<NodeId> {
        let is_inside = |id: &NodeId| {
            let (_, birth, e) = parts(*id);
            self.tree.is_live(e, birth) && self.tree.is_here(e) && self.tree.is_inside(e, around)
        };
        let marked = tree.active.iter().copied().filter(is_inside);
        // If there are several, it is always the same one.
        let marked = marked.min_by_key(|id| id.0);
        marked.or_else(|| {
            if self.tree.heads[around as usize].kind != Kind::List {
                return None;
            }
            let mut rows = self.shown_children(around).into_iter();
            rows.find(|id| {
                let node = made.get(id).or_else(|| tree.node(*id));
                node.is_some_and(|n| n.is_selected() == Some(true))
            })
        })
    }
}

/// What a screen reader can reach in a scroll area.
///
/// AccessKit leaves out what is outside of an area that clips, but for one node at each end, so
/// that somebody who follows the nodes can scroll on. It decides that again with each question.
/// The adapter for Linux, however, only looks at nodes in an update when it makes the objects that
/// others can call. While an area scrolls, only its own place is in the update. So a node changes
/// when it becomes reachable or stops being it: only then it can scroll into view.
impl Window {
    /// The scroll area that clips an element, if AccessKit sees nothing between them.
    fn area_of(
        &self,
        tree: &AccessTree,
        made: &FxHashMap<NodeId, Node>,
        mut e: u32,
    ) -> Option<u32> {
        loop {
            e = self.tree.parent(e);
            if e == NONE {
                return None;
            }
            if self.tree.heads[e as usize].kind.scrolls() {
                return Some(e);
            }
            let id = self.element_id(e);
            let node = made.get(&id).or_else(|| tree.node(id))?;
            // A new parent comes here itself when it is ready.
            if !matches!(node.role(), Native::GenericContainer) {
                return None;
            }
        }
    }
    fn mark_reachable(
        &self,
        tree: &AccessTree,
        made: &mut FxHashMap<NodeId, Node>,
        area: u32,
        focus: NodeId,
    ) {
        let mut all = Vec::new();
        let scroll = self.tree.extra(area).map_or([0.; 2], |x| x.scroll);
        let start = scroll.map(|v| -f64::from(v));
        self.collect_places(tree, made, area, (start, 1.), &mut all);
        let size = self.tree.geometry[area as usize].size.map(f64::from);
        let is_visible = |[x, y, width, height]: [f64; 4]| {
            let inside = |at: f64, extent: f64, size: f64| (at + extent).min(size) > at.max(0.);
            inside(x, width, size[0]) && inside(y, height, size[1])
        };
        let visible: Vec<_> = all.iter().map(|(_, rect)| is_visible(*rect)).collect();
        let node = made.get(&focus).or_else(|| tree.node(focus));
        let active = node.and_then(|n| n.active_descendant());
        for (i, (e, _)) in all.into_iter().enumerate() {
            let id = self.element_id(e);
            let around = i.saturating_sub(1)..(i + 2).min(visible.len());
            let is_reachable = visible[around].contains(&true)
                || id == focus
                || Some(id) == active
                || self.is_kept(e);
            let node = made.get(&id).or_else(|| tree.node(id));
            let Some(node) =
                node.filter(|n| n.supports_action(Action::ScrollIntoView) != is_reachable)
            else {
                continue;
            };
            let mut node = node.clone();
            match is_reachable {
                true => node.add_action(Action::ScrollIntoView),
                false => node.remove_action(Action::ScrollIntoView),
            }
            made.insert(id, node);
        }
    }
    /// The nodes that AccessKit sees as children, with their places in the area.
    fn collect_places(
        &self,
        tree: &AccessTree,
        made: &FxHashMap<NodeId, Node>,
        parent: u32,
        (at, scale): ([f64; 2], f64),
        all: &mut Vec<(u32, [f64; 4])>,
    ) {
        let mut child = self.tree.first_child(parent);
        while child != NONE {
            let e = child;
            child = self.tree.next_child(child, parent);
            let id = self.element_id(e);
            let Some(node) = made.get(&id).or_else(|| tree.node(id)) else {
                continue;
            };
            if node.is_hidden() {
                continue;
            }
            let g = &self.tree.geometry[e as usize];
            let by = self.tree.style(e).look.translate;
            let at = [0, 1].map(|a| at[a] + f64::from(g.place[a] + by[a]) * scale);
            if node.role() != Native::GenericContainer {
                let [width, height] = g.size.map(|v| f64::from(v) * scale);
                all.push((e, [at[0], at[1], width, height]));
            } else if self.tree.heads[e as usize].kind == Kind::Fit {
                let (rest, more) = self.tree.canvas_place(e, g.size);
                let at = [0, 1].map(|a| at[a] + f64::from(rest[a]) * scale);
                let place = (at, scale * f64::from(more));
                self.collect_places(tree, made, e, place, all);
            } else {
                self.collect_places(tree, made, e, (at, scale), all);
            }
        }
    }
    /// Whether an element is the row that assistive technology used last.
    pub(crate) fn is_kept(&self, e: u32) -> bool {
        let Some(((list, birth), row)) = self.kept_row else {
            return false;
        };
        self.tree.links[e as usize].parent == list
            && self.tree.is_live(list, birth)
            && self.tree.record(e).is_some_and(|record| {
                let each = self.tree.each(list);
                each.is_some_and(|each| each.records[record as usize].id == row)
            })
    }
}

/// An ID that belongs to one paragraph of one element and to its text.
pub(super) fn text_id(birth: u32, index: usize, text: &str) -> NodeId {
    let mut hasher = DefaultHasher::new();
    (birth, index, text).hash(&mut hasher);
    NodeId((Mark::Text as u64) << 61 | hasher.finish() >> 3)
}
/// A node that nobody has seen yet.
fn empty() -> Entry {
    Entry {
        node: Node::new(Native::Unknown),
        made: 0,
        listed: 0,
    }
}
