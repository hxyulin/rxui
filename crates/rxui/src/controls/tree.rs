//! A list whose rows have other rows inside.
use super::{
    rows::{RowKeys, RowRule, RowSelection, RowText},
    typed::Typed,
};
use crate::{
    Align, Control, Cx, Derived, DerivedList, ElementRef, Icon, Key, KeyEvent, Listener, Listens,
    Modifiers, Role, Row, RowHeight, RowId, RowUi, Ui, Value, derive, theme,
};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    hash::Hash,
    rc::Rc,
};

/// Room at the left for each level.
const INDENT: f32 = 16.;
const NONE: u32 = u32::MAX;

/// Compares only whether it is the same one, because each run makes a new one.
struct Same<T>(Rc<T>);
impl<T> PartialEq for Same<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
/// How the nodes are connected. The numbers are places in the list.
struct Links<K> {
    keys: Vec<K>,
    ids: Vec<RowId>,
    places: HashMap<K, u32>,
    parent: Vec<u32>,
    first_child: Vec<u32>,
    next: Vec<u32>,
    first_root: u32,
    is_branch: Vec<bool>,
}
impl<K: Hash + Eq + Clone> Links<K> {
    fn new<T>(
        nodes: &[Row<T>],
        key: &dyn Fn(&T) -> K,
        parent: &dyn Fn(&T) -> Option<K>,
        is_branch: &dyn Fn(&T) -> bool,
    ) -> Self {
        let keys: Vec<K> = nodes.iter().map(|node| key(node)).collect();
        let places = keys.iter().cloned().zip(0..).collect::<HashMap<K, u32>>();
        let count = nodes.len();
        let mut links = Self {
            parent: vec![NONE; count],
            first_child: vec![NONE; count],
            next: vec![NONE; count],
            first_root: NONE,
            is_branch: nodes.iter().map(|node| is_branch(node)).collect(),
            ids: nodes.iter().map(Row::id).collect(),
            keys,
            places,
        };
        // From the end, so that each one goes before those that follow it in the list.
        for (at, node) in nodes.iter().enumerate().rev() {
            // A node whose parent is missing stands at the top.
            let around = parent(node).and_then(|key| links.places.get(&key).copied());
            let first = match around {
                Some(around) => {
                    links.parent[at] = around;
                    links.is_branch[around as usize] = true;
                    &mut links.first_child[around as usize]
                }
                None => &mut links.first_root,
            };
            links.next[at] = std::mem::replace(first, at as u32);
        }
        links
    }
    fn at(&self, key: &K) -> Option<usize> {
        self.places.get(key).map(|at| *at as usize)
    }
    fn above(&self, at: usize) -> impl Iterator<Item = usize> {
        let up = |at: usize| Some(self.parent[at]).filter(|up| *up != NONE);
        // A wrong parent can close a circle.
        let all = std::iter::successors(up(at), move |at| up(*at as usize));
        all.take(self.parent.len()).map(|at| at as usize)
    }
}
/// What a row shows beside its content.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Node {
    depth: u32,
    /// Whether it is open, or none for a node that has nothing inside.
    is_open: Option<bool>,
}
/// The nodes of which all parents are open.
struct Shown {
    /// Places in the list, in the order of the rows.
    order: Vec<u32>,
    nodes: HashMap<RowId, Node>,
}
impl Shown {
    fn new<K: Hash + Eq>(links: &Links<K>, open: &HashSet<K>) -> Self {
        let mut shown = Self {
            order: Vec::new(),
            nodes: HashMap::new(),
        };
        let mut waiting = vec![(links.first_root, 0)];
        while let Some((at, depth)) = waiting.pop() {
            if at == NONE {
                continue;
            }
            let place = at as usize;
            waiting.push((links.next[place], depth));
            let is_open = links.is_branch[place].then(|| open.contains(&links.keys[place]));
            shown.order.push(at);
            shown
                .nodes
                .insert(links.ids[place], Node { depth, is_open });
            if is_open == Some(true) {
                waiting.push((links.first_child[place], depth + 1));
            }
        }
        shown
    }
}

/// The nodes of a [`tree`], and which of them are open. A field of the view.
///
/// A clone is another handle to the same state. Two states can show one list, each with its own open
/// nodes.
pub struct TreeState<T: 'static, K: 'static> {
    open: Value<HashSet<K>>,
    links: Derived<Same<Links<K>>>,
    shown: Derived<Same<Shown>>,
    rows: DerivedList<T>,
}
impl<T, K> Clone for TreeState<T, K> {
    fn clone(&self) -> Self {
        Self {
            open: self.open.clone(),
            links: self.links.clone(),
            shown: self.shown.clone(),
            rows: self.rows.clone(),
        }
    }
}
impl<T, K> fmt::Debug for TreeState<T, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TreeState")
    }
}
impl<T: 'static, K: Hash + Eq + Clone + 'static> TreeState<T, K> {
    /// Makes a tree from a flat list. `key` names a node, and `parent` gives the key of the node
    /// around it, or none at the top. Nodes with the same parent have the order of the list.
    ///
    /// A node whose parent is not in the list is at the top. One that is inside of itself does not
    /// show. All nodes start closed.
    ///
    /// A change of the list goes through all nodes again. Opening a node only goes through those
    /// that show.
    ///
    /// `nodes` is a [`ListValue`](crate::ListValue) or a [`DerivedList`]. So a filter for the tree is a
    /// [`ListValue::derive_list`](crate::ListValue::derive_list). It keeps the nodes around those that fit, because a node without
    /// its parent moves to the top. [`Self::replace_open`] opens them:
    ///
    /// ```
    /// # use rxui::{ListValue, Row, Value, controls::TreeState};
    /// # use std::collections::HashSet;
    /// struct File {
    ///     path: &'static str,
    ///     parent: Option<&'static str>,
    /// }
    /// let files = ListValue::from([
    ///     File { path: "src", parent: None },
    ///     File { path: "src/a.rs", parent: Some("src") },
    ///     File { path: "docs", parent: None },
    /// ]);
    /// let query = Value::new(String::from("a.rs"));
    /// let fitting = files.derive_list(move |rows| {
    ///     let mut kept = HashSet::new();
    ///     // Here, each node comes after its parent.
    ///     for at in (0..rows.len()).rev() {
    ///         let file = &rows[at];
    ///         if query.with(|query| file.path.contains(&**query)) || kept.contains(file.path) {
    ///             kept.extend(file.parent);
    ///             kept.insert(file.path);
    ///         }
    ///     }
    ///     rows.retain(|file| kept.contains(file.path));
    /// });
    /// let tree = TreeState::new(&fitting, |file| file.path, |file| file.parent);
    /// tree.replace_open(["src"]);
    /// assert_eq!(tree.rows().len(), 2);
    /// ```
    pub fn new(
        nodes: impl Into<DerivedList<T>>,
        key: impl Fn(&T) -> K + 'static,
        parent: impl Fn(&T) -> Option<K> + 'static,
    ) -> Self {
        Self::with_branches(nodes, key, parent, |_| false)
    }
    /// Like [`Self::new`], for nodes that can be open without having something inside, such as an
    /// empty folder or one whose content is not loaded yet. `is_branch` names them.
    pub fn with_branches(
        nodes: impl Into<DerivedList<T>>,
        key: impl Fn(&T) -> K + 'static,
        parent: impl Fn(&T) -> Option<K> + 'static,
        is_branch: impl Fn(&T) -> bool + 'static,
    ) -> Self {
        let nodes = nodes.into();
        let open: Value<HashSet<K>> = Value::new(HashSet::new());
        let links =
            nodes.derive(move |nodes| Same(Rc::new(Links::new(nodes, &key, &parent, &is_branch))));
        let shown = {
            let (open, links) = (open.clone(), links.clone());
            derive(move || {
                let links = links.with(|links| links.0.clone());
                Same(Rc::new(open.with(|open| Shown::new(&links, open))))
            })
        };
        let order = shown.clone();
        let rows = nodes.derive_list(move |rows| {
            let shown = order.with(|shown| shown.0.clone());
            let all = shown.order.iter();
            *rows = all
                .filter_map(|at| rows.get(*at as usize).cloned())
                .collect();
        });
        Self {
            open,
            links,
            shown,
            rows,
        }
    }
    /// Whether a node is open. What runs now follows it.
    pub fn is_open(&self, node: &K) -> bool {
        self.open.with(|open| open.contains(node))
    }
    /// Opens or closes a node.
    pub fn set_open(&self, node: K, is_open: bool) {
        if self.is_open(&node) == is_open {
            return;
        }
        self.open.update(|open| match is_open {
            true => open.insert(node),
            false => open.remove(&node),
        });
    }
    /// The keys of all open nodes, in no certain order, for example to store them. This has those in
    /// closed nodes and those that left the list too.
    pub fn open_nodes(&self) -> Vec<K> {
        self.open.with(|open| open.iter().cloned().collect())
    }
    /// Opens these nodes and closes all others.
    pub fn replace_open(&self, nodes: impl IntoIterator<Item = K>) {
        self.open.set(nodes.into_iter().collect());
    }
    /// Opens all nodes around a node, and returns its row. To select and show it:
    ///
    /// ```ignore
    /// if let Some(row) = self.files.uncover(&path) {
    ///     self.chosen.set(Some(row));
    ///     cx.reveal_row(&self.tree, row);
    /// }
    /// ```
    ///
    /// `self.tree` is the [`ElementRef`] from `ui.add(tree(..)).reference(&self.tree)`.
    pub fn uncover(&self, node: &K) -> Option<RowId> {
        let links = self.links.with(|links| links.0.clone());
        let at = links.at(node)?;
        for above in links.above(at) {
            self.set_open(links.keys[above].clone(), true);
        }
        Some(links.ids[at])
    }
    /// The rows that show now, from top to bottom.
    pub fn rows(&self) -> &DerivedList<T> {
        &self.rows
    }
    fn node(&self, row: RowId) -> Option<Node> {
        self.shown.with(|shown| shown.0.nodes.get(&row).copied())
    }
}

type NodeContent<V, T> = Box<dyn FnOnce(&mut RowUi<'_, V, T>)>;
/// A list whose rows have other rows inside, from [`tree`].
pub struct Tree<V: 'static, T: 'static, K: 'static> {
    state: TreeState<T, K>,
    content: NodeContent<V, T>,
    height: RowHeight<T>,
    selection: Option<RowSelection>,
    propose: Option<Listener<(K, bool)>>,
    open: Option<Listener<RowId>>,
    text: Option<RowText<T>>,
    rule: Option<RowRule<T>>,
}
/// Shows the nodes of a [`TreeState`]. `f` writes the content of a row, to the right of the mark
/// that opens it. Only the rows near the visible ones exist, as in [`Ui::list`].
///
/// With a [`Tree::selection`], Right opens a node and then goes into it, and Left closes it and then
/// goes to the node around it. The other keys are those of a list.
///
/// ```
/// use rxui::{ListValue, Selection, TestUi, Ui, View, controls::*};
///
/// struct Folder {
///     path: &'static str,
///     parent: Option<&'static str>,
/// }
/// struct Files {
///     folders: TreeState<Folder, &'static str>,
///     chosen: Selection,
/// }
/// impl View for Files {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.add(
///             tree(&self.folders, |ui| {
///                 ui.text(|_, folder, out| out.push(folder.path));
///             })
///             .selection(&self.chosen),
///         );
///     }
/// }
/// let folders = ListValue::from([
///     Folder { path: "src", parent: None },
///     Folder { path: "src/host", parent: Some("src") },
/// ]);
/// let folders = TreeState::new(&folders, |f| f.path, |f| f.parent);
/// let mut t = TestUi::new(Files { folders, chosen: Selection::new() }, [400., 300.]);
/// assert!(!t.has("src/host"));
/// t.click("src");
/// t.key(rxui::Key::Right);
/// assert!(t.has("src/host"));
/// ```
pub fn tree<V: 'static, T: 'static, K: Hash + Eq + Clone + 'static>(
    state: &TreeState<T, K>,
    f: impl FnOnce(&mut RowUi<'_, V, T>) + 'static,
) -> Tree<V, T, K> {
    Tree {
        state: state.clone(),
        content: Box::new(f),
        height: theme::ROW_HEIGHT.into(),
        selection: None,
        propose: None,
        open: None,
        text: None,
        rule: None,
    }
}
impl<V: 'static, T: 'static, K: Hash + Eq + Clone + 'static> Tree<V, T, K> {
    /// The height of the rows, [`theme::ROW_HEIGHT`] by default.
    pub fn row_height(mut self, height: impl Into<RowHeight<T>>) -> Self {
        self.height = height.into();
        self
    }
    /// Lets the user choose rows: a [`Selection`](crate::Selection) or a
    /// [`MultiSelection`](crate::MultiSelection), with the rules of
    /// [`Element::selection`](crate::Element::selection).
    ///
    /// Only rows that show can be chosen. If the user closes a node around the chosen row, the node
    /// is chosen instead.
    pub fn selection(mut self, selection: impl Into<RowSelection>) -> Self {
        self.selection = Some(selection.into());
        self
    }
    /// Names the rows that the user can choose, such as all but headings of groups. See
    /// [`RowUi::selectable_by`]. The keys go past the others, so they do not open or close them.
    pub fn selectable_by(mut self, condition: impl Fn(&T) -> bool + 'static) -> Self {
        self.rule = Some(Rc::new(condition));
        self
    }
    /// Gets a node and whether it should open, instead of the state. It calls
    /// [`TreeState::set_open`], or refuses.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, (K, bool), &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.propose = Some(ui.listener(f));
        self
    }
    /// A double click on a row, or Enter with a [`Self::selection`]. Without this, both open and
    /// close a node.
    pub fn on_open<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, RowId, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.open = Some(ui.listener(f));
        self
    }
    /// Typing the start of this text chooses the next row that has it and shows. It needs a
    /// [`Self::selection`].
    pub fn search_by(mut self, f: impl Fn(&T) -> String + 'static) -> Self {
        self.text = Some(Box::new(f));
        self
    }
}

/// What listeners of the rows share.
struct Acts<T: 'static, K: 'static> {
    state: TreeState<T, K>,
    selection: Option<RowSelection>,
    propose: Option<Listener<(K, bool)>>,
    rule: Option<RowRule<T>>,
    list: ElementRef,
}
impl<T: 'static, K: Hash + Eq + Clone + 'static> Acts<T, K> {
    /// Opens a closed node and closes an open one.
    fn toggle(&self, row: RowId) {
        let Some(is_open) = self.state.node(row).and_then(|node| node.is_open) else {
            return;
        };
        let links = self.state.links.with(|links| links.0.clone());
        let Some(at) = links.ids.iter().position(|id| *id == row) else {
            return;
        };
        let key = links.keys[at].clone();
        if let Some(propose) = &self.propose {
            propose.call((key, !is_open));
            return;
        }
        self.state.set_open(key, !is_open);
        let active = self.selection.as_ref().and_then(RowSelection::active);
        let active = active.filter(|_| is_open).and_then(|active| {
            let active = links.ids.iter().position(|id| *id == active)?;
            links.above(active).find(|above| *above == at)
        });
        // The active row is no longer visible. Without this, the list chooses the next one.
        if active.is_some()
            && self
                .state
                .rows
                .get(row)
                .is_some_and(|row| self.can_choose(&row))
        {
            self.select(row);
        }
    }
    fn can_choose(&self, row: &T) -> bool {
        self.rule.as_ref().is_none_or(|rule| rule(row))
    }
    fn select(&self, row: RowId) {
        if let (Some(selection), Some(row)) = (&self.selection, self.state.rows.get(row)) {
            selection.select(&row);
        }
    }
    fn go<V: 'static>(&self, to: usize, cx: &mut Cx<'_, V>) {
        if let Some(row) = self.state.rows.get_at(to) {
            self.select(Row::id(&row));
            cx.reveal_row(&self.list, Row::id(&row));
        }
    }
    /// Returns whether the key means something.
    fn key<V: 'static>(&self, e: &KeyEvent, opens: bool, cx: &mut Cx<'_, V>) -> bool {
        let Some(selection) = &self.selection else {
            return false;
        };
        if e.modifiers != Modifiers::default() {
            return false;
        }
        let is_known = matches!(e.key, Key::Left | Key::Right) || e.key == Key::Enter && !opens;
        let active = selection.active().filter(|_| is_known);
        let Some((row, node)) = active.and_then(|row| Some((row, self.state.node(row)?))) else {
            return false;
        };
        match (e.key, node.is_open) {
            (Key::Right, Some(false)) | (Key::Left, Some(true)) => self.toggle(row),
            (Key::Enter, Some(_)) if !e.is_repeat => self.toggle(row),
            // At a leaf it can press the default button of a dialog.
            (Key::Enter, None) => return false,
            (Key::Right, Some(true)) => {
                let next = self.state.rows.position(row).map(|at| at + 1);
                let inside = self.state.rows.with(|rows| {
                    let from = next?;
                    let is_inside = |row: &&Row<T>| {
                        let next = self.state.node(Row::id(row));
                        next.is_some_and(|next| next.depth > node.depth)
                    };
                    let mut inside = rows[from..].iter().take_while(is_inside);
                    Some(from + inside.position(|row| self.can_choose(row))?)
                });
                if let Some(inside) = inside {
                    self.go(inside, cx);
                }
            }
            (Key::Left, _) if node.depth > 0 => {
                // The node around it is the closest one above that is less deep.
                let around = self.state.rows.with(|rows| {
                    let at = rows.iter().position(|r| Row::id(r) == row)?;
                    let mut depth = node.depth;
                    rows[..at].iter().rposition(|row| {
                        let above = self.state.node(Row::id(row));
                        let is_around = above.is_some_and(|above| above.depth < depth);
                        depth = above
                            .filter(|_| is_around)
                            .map_or(depth, |above| above.depth);
                        is_around && self.can_choose(row)
                    })
                });
                if let Some(around) = around {
                    self.go(around, cx);
                }
            }
            _ => {}
        }
        true
    }
}
impl<V: 'static, T: 'static, K: Hash + Eq + Clone + 'static> Control<V> for Tree<V, T, K> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let list = ui.keep("list", ElementRef::new);
        let keys = RowKeys {
            rows: self.state.rows.clone(),
            selection: self.selection.clone(),
            open: self.open.clone(),
            text: self.text,
            rule: self.rule.clone(),
            typed: ui.keep("typed", Typed::default),
            list: list.clone(),
        };
        let acts = Rc::new(Acts {
            state: self.state.clone(),
            selection: self.selection.clone(),
            propose: self.propose,
            rule: self.rule.clone(),
            list: list.clone(),
        });
        let (state, content, open) = (self.state.clone(), self.content, self.open);
        let by_pointer = acts.clone();
        let (rule, by_reader) = (self.rule, acts.clone());
        let shown = ui.list(&self.state.rows, self.height, |ui| {
            if let Some(rule) = rule {
                ui.selectable_by(move |row| rule(row));
            }
            let node = move |row: &Row<T>| state.node(Row::id(row));
            let [indent, level, expanded, shows, icon] = std::array::from_fn(|_| node.clone());
            let by_mark = by_pointer.clone();
            ui.row()
                .fill_width()
                .padding_right(theme::ROW_PADDING)
                .align(Align::Center)
                .hover_background(theme::ROW_HOVER)
                .on_double_click(move |_, row, _| match &open {
                    Some(open) => open.call(Row::id(row)),
                    None => by_pointer.toggle(Row::id(row)),
                })
                .accessibility_role(Role::TreeItem)
                .bind_accessibility_level(move |_, row| level(row).map_or(1, |n| n.depth + 1))
                .bind_accessibility_expanded(move |_, row| expanded(row).and_then(|n| n.is_open))
                .on_accessibility_expand(move |_, row, _, _| by_reader.toggle(Row::id(row)))
                .show(|ui| {
                    ui.block().bind_width(move |_, row| {
                        indent(row).map_or(0., |n| n.depth as f32 * INDENT)
                    });
                    ui.row().width(20.).fill_height().show(|ui| {
                        ui.when(
                            move |_, row| shows(row).is_some_and(|n| n.is_open.is_some()),
                            move |_, row, ui| {
                                let (id, icon) = (Row::id(row), icon.clone());
                                let (row, acts) = (row.clone(), by_mark.clone());
                                ui.stack()
                                    .fill()
                                    .radius(theme::RADIUS_SMALL)
                                    .hover_background(theme::ROW_HOVER)
                                    .pressed_background(theme::ACCENT_SUBTLE)
                                    .accessibility_hidden(true)
                                    .on_click(move |_, _| acts.toggle(id))
                                    // The row does not open too.
                                    .on_double_click(|_, cx| cx.stop_propagation())
                                    .show(|ui| {
                                        ui.icon(Icon::CHEVRON_RIGHT)
                                            .bind_icon(move |_| {
                                                let node = icon(&row);
                                                match node.and_then(|node| node.is_open) {
                                                    Some(true) => Icon::CHEVRON_DOWN,
                                                    _ => Icon::CHEVRON_RIGHT,
                                                }
                                            })
                                            .size(12.)
                                            .color(theme::TEXT_MUTED)
                                            .align_self(Align::Center, Align::Center);
                                    });
                            },
                        );
                    });
                    content(ui);
                });
        });
        let shown = shown.reference(&list).accessibility_role(Role::Tree);
        let shown = match &self.selection {
            Some(selection) => selection.clone().apply(shown),
            None => shown,
        };
        shown.on_key(move |_, e, cx| {
            if acts.key(e, keys.open.is_some(), cx) || keys.key(e, cx) {
                cx.prevent_default();
            }
        });
    }
}
