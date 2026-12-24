//! Controlled, fixed-height trees. Domain data and accepted state belong to the app.
use crate::selection::{
    OpenEvent, Selection, SelectionMode, SelectionRows, TypeAhead, open_with_key, open_with_pointer,
};
use crate::standard::root_builders;
use crate::{
    AccessibilityHandle, AppContext, Element, IntoElement, Key, KeyboardKey, Listener, Modifiers,
    ReadContext, ScrollError, ScrollHandle, ScrollState, SemanticAction, SemanticRole, column,
    virtual_list::virtual_list_in,
};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// One domain node.
///
/// Parents must precede their children in [`TreeData::new`].
#[derive(Clone, Debug)]
pub struct TreeNode {
    /// Stable identity, unique across the entire data set (including hidden nodes).
    pub key: Key,
    /// Parent identity, or `None` for a root.
    pub parent: Option<Key>,
    /// Accessible name and type-ahead text.
    pub label: String,
    /// A branch may have zero children; a leaf cannot have children.
    pub branch: bool,
}
/// Invalid domain hierarchy.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TreeDataError {
    /// Duplicate identity anywhere in the data, even under a collapsed branch.
    DuplicateKey(Key),
    /// Parent is absent, occurs later, or is a leaf. Cycles are rejected too.
    InvalidParent(Key),
}
impl std::fmt::Display for TreeDataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for TreeDataError {}
struct Data {
    nodes: Vec<TreeNode>,
    indices: HashMap<Key, usize>,
    children: Vec<Vec<usize>>,
    roots: Vec<usize>,
}
/// Immutable, cheaply cloned domain hierarchy, independent of UI placements.
#[derive(Clone)]
pub struct TreeData(Rc<Data>);
impl TreeData {
    /// Validates every key and parent in O(n); input order determines sibling order.
    /// No I/O or lazy loading is owned by this type.
    pub fn new(nodes: Vec<TreeNode>) -> Result<Self, TreeDataError> {
        let mut indices: HashMap<Key, usize> = HashMap::with_capacity(nodes.len());
        let mut children = vec![Vec::new(); nodes.len()];
        let mut roots = Vec::new();
        for (i, node) in nodes.iter().enumerate() {
            if indices.contains_key(&node.key) {
                return Err(TreeDataError::DuplicateKey(node.key.clone()));
            }
            if let Some(parent) = &node.parent {
                let p = *indices
                    .get(parent)
                    .ok_or_else(|| TreeDataError::InvalidParent(node.key.clone()))?;
                if !nodes[p].branch {
                    return Err(TreeDataError::InvalidParent(node.key.clone()));
                }
                children[p].push(i);
            } else {
                roots.push(i);
            }
            indices.insert(node.key.clone(), i);
        }
        Ok(Self(Rc::new(Data {
            nodes,
            indices,
            children,
            roots,
        })))
    }
    /// Full domain membership, including collapsed descendants.
    pub fn contains(&self, key: &Key) -> bool {
        self.0.indices.contains_key(key)
    }
    /// Domain node by stable key, including hidden nodes.
    pub fn node(&self, key: &Key) -> Option<&TreeNode> {
        self.0.indices.get(key).map(|&i| &self.0.nodes[i])
    }
}
/// One row in the cached visible preorder projection.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TreeRow {
    node_index: usize,
    /// Hierarchy level starting at one.
    pub level: usize,
    /// Zero-based position among all siblings, including unmounted siblings.
    pub position_in_set: usize,
    /// Total number of siblings.
    pub set_size: usize,
}
#[derive(Clone)]
struct State {
    data: TreeData,
    expanded: HashSet<Key>,
    selection: Selection,
    rows: Rc<Vec<TreeRow>>,
    visible: Rc<HashMap<Key, usize>>,
    typeahead: TypeAhead,
    input_origin: Instant,
}
/// The state of a tree: its data, selection and expanded branches.
///
/// The application stores it. Cloning takes constant time. Two trees can share one
/// [`TreeData`] and have separate states.
#[derive(Clone)]
pub struct TreeState(Rc<State>);
impl TreeState {
    /// Starts with collapsed branches, no selection, and the first root active.
    pub fn new(data: TreeData, mode: SelectionMode) -> Self {
        let mut state = State {
            data,
            expanded: HashSet::new(),
            selection: Selection::new(mode),
            rows: Rc::new(Vec::new()),
            visible: Rc::new(HashMap::new()),
            typeahead: TypeAhead::default(),
            input_origin: Instant::now(),
        };
        state.project();
        Self(Rc::new(state))
    }
    /// Current visible preorder. Reused across scroll-only descriptions.
    pub fn rows(&self) -> &[TreeRow] {
        &self.0.rows
    }
    /// Domain node for a visible row index.
    pub fn node(&self, index: usize) -> &TreeNode {
        &self.0.data.0.nodes[self.0.rows[index].node_index]
    }
    /// Full domain hierarchy.
    pub fn data(&self) -> &TreeData {
        &self.0.data
    }
    /// Accepted logical active key, always visible when nonempty.
    pub fn active(&self) -> Option<&Key> {
        self.0.selection.active.as_ref()
    }
    /// Accepted selected keys, including collapsed descendants.
    pub fn selected(&self) -> &HashSet<Key> {
        &self.0.selection.selected
    }
    /// Range anchor. Hidden anchors survive collapse; deleted anchors are cleared.
    pub fn anchor(&self) -> Option<&Key> {
        self.0.selection.anchor.as_ref()
    }
    /// Whether a branch is expanded.
    pub fn expanded(&self, key: &Key) -> bool {
        self.0.expanded.contains(key)
    }
    /// Replaces domain data and rebuilds the projection. Invalidates outstanding proposals.
    /// Hidden selection/anchor survive; deleted keys are removed. Hidden activity moves
    /// to its closest visible ancestor, then the first root if the key was deleted.
    pub fn set_data(&mut self, data: TreeData) {
        let mut next = (*self.0).clone();
        next.data = data;
        next.project();
        self.0 = Rc::new(next);
    }
    /// Controlled expansion update. Unknown keys and leaves are ignored.
    /// Invalidates outstanding proposals, even when the expansion set is unchanged.
    pub fn set_expanded(&mut self, keys: impl IntoIterator<Item = Key>) {
        let mut next = (*self.0).clone();
        next.expanded = keys.into_iter().collect();
        next.project();
        self.0 = Rc::new(next);
    }
    /// Replaces controlled selection/activity. Deleted selected keys and anchors are
    /// discarded; collapsed selected keys and anchors survive. Hidden activity moves
    /// to its closest visible ancestor. Single mode keeps only the first valid key.
    pub fn set_selection(
        &mut self,
        selected: impl IntoIterator<Item = Key>,
        active: Option<Key>,
        anchor: Option<Key>,
    ) {
        let mut next = (*self.0).clone();
        let selection = &mut next.selection;
        selection.selected = selected
            .into_iter()
            .filter(|k| next.data.contains(k))
            .take(if selection.mode == SelectionMode::Single {
                1
            } else {
                usize::MAX
            })
            .collect();
        selection.active = active;
        while let Some(key) = &selection.active {
            if next.visible.contains_key(key) {
                break;
            }
            selection.active = next.data.node(key).and_then(|n| n.parent.clone());
        }
        if selection.active.is_none() {
            selection.active = next
                .rows
                .first()
                .map(|r| next.data.0.nodes[r.node_index].key.clone());
        }
        selection.anchor = anchor.filter(|k| next.data.contains(k));
        next.typeahead.clear();
        self.0 = Rc::new(next);
    }
    /// Accepts a proposal only if it was made against this exact accepted snapshot.
    /// Rejection is simply not calling this method; no optimistic state is retained.
    pub fn apply(&mut self, proposal: &TreeProposal) -> bool {
        if !Rc::ptr_eq(&self.0, &proposal.base.0) {
            return false;
        }
        self.0 = proposal.next.0.clone();
        true
    }
    /// Reveals a visible key in the event's scroll placement. Hidden/deleted keys
    /// return `Ok(false)`; this does not expand ancestors or change selection.
    pub fn reveal(
        &self,
        key: &Key,
        scroll: &ScrollHandle,
        height: f32,
        cx: &mut AppContext<'_>,
    ) -> Result<bool, ScrollError> {
        let Some(&index) = self.0.visible.get(key) else {
            return Ok(false);
        };
        scroll.reveal_row(cx, index, height)?;
        Ok(true)
    }
    /// Monotonic elapsed input time, independent of frames. Custom event adapters
    /// mixed with [`virtual_tree`] can use this same time base; deterministic
    /// tests may pass their own consistent timestamps to [`Self::propose`].
    pub fn input_time(&self) -> Duration {
        self.0.input_origin.elapsed()
    }
    /// Makes a proposal for a command using a browser-safe, caller-supplied monotonic
    /// timestamp. No wall clock, local task, or `Instant::now` is used.
    pub fn propose(
        &self,
        command: TreeCommand,
        modifiers: Modifiers,
        page_rows: usize,
        time: Duration,
    ) -> Option<TreeProposal> {
        if matches!(&command, TreeCommand::Key(_))
            && (modifiers.alt
                || if crate::input::apple() {
                    modifiers.control
                } else {
                    modifiers.meta
                })
        {
            return None;
        }
        let character_search = matches!(&command, TreeCommand::Key(KeyboardKey::Character(_)));
        let reveal = !matches!(&command, TreeCommand::Expand(_, _));
        let activate = matches!(
            &command,
            TreeCommand::Select(_) | TreeCommand::Key(KeyboardKey::Space)
        );
        let mut next = (*self.0).clone();
        if !matches!(&command, TreeCommand::Key(KeyboardKey::Character(_))) {
            next.typeahead.clear();
        }
        let index = self.active().and_then(|k| self.0.visible.get(k)).copied()?;
        let mut destination = None;
        match command {
            TreeCommand::Select(key) => {
                destination = Some(*self.0.visible.get(&key)?);
            }
            TreeCommand::Expand(key, expanded) => {
                let node = next.data.node(&key)?;
                if !node.branch || !next.visible.contains_key(&key) {
                    return None;
                }
                if expanded {
                    next.expanded.insert(key);
                } else {
                    next.expanded.remove(&key);
                }
                next.project();
            }
            TreeCommand::Key(key) => match key {
                KeyboardKey::ArrowDown => destination = Some((index + 1).min(next.rows.len() - 1)),
                KeyboardKey::ArrowUp => destination = Some(index.saturating_sub(1)),
                KeyboardKey::Home => destination = Some(0),
                KeyboardKey::End => destination = Some(next.rows.len() - 1),
                KeyboardKey::PageDown => {
                    destination = Some(
                        index
                            .saturating_add(page_rows.max(1))
                            .min(next.rows.len() - 1),
                    )
                }
                KeyboardKey::PageUp => destination = Some(index.saturating_sub(page_rows.max(1))),
                KeyboardKey::ArrowRight => {
                    let node = self.node(index);
                    if node.branch && !self.expanded(&node.key) {
                        next.expanded.insert(node.key.clone());
                        next.project();
                    } else if node.branch
                        && index + 1 < next.rows.len()
                        && self.node(index + 1).parent.as_ref() == Some(&node.key)
                    {
                        destination = Some(index + 1);
                    }
                }
                KeyboardKey::ArrowLeft => {
                    let node = self.node(index);
                    if self.expanded(&node.key) {
                        next.expanded.remove(&node.key);
                        next.project();
                    } else {
                        destination = node
                            .parent
                            .as_ref()
                            .and_then(|p| next.visible.get(p))
                            .copied();
                    }
                }
                KeyboardKey::Space => destination = Some(index),
                KeyboardKey::Character(text)
                    if !modifiers.control
                        && !modifiers.meta
                        && !modifiers.alt
                        && !text.chars().any(char::is_control)
                        && !text.is_empty() =>
                {
                    destination = next.typeahead.find(&*self.0, index, &text, time);
                }
                _ => return None,
            },
        }
        if let Some(i) = destination {
            next.selection
                .move_to(&*self.0, index, i, modifiers, activate, !character_search);
        }
        Some(TreeProposal {
            base: self.clone(),
            reveal: reveal || self.0.selection.active != next.selection.active,
            next: Self(Rc::new(next)),
        })
    }
}
impl State {
    fn project(&mut self) {
        self.expanded
            .retain(|key| self.data.node(key).is_some_and(|n| n.branch));
        let selection = &mut self.selection;
        selection.selected.retain(|key| self.data.contains(key));
        if selection
            .anchor
            .as_ref()
            .is_some_and(|k| !self.data.contains(k))
        {
            selection.anchor = None;
        }
        let mut rows = Vec::new();
        let mut visible = HashMap::new();
        let mut stack = vec![(&self.data.0.roots[..], 0, 1)];
        while let Some((siblings, position, level)) = stack.pop() {
            if let Some(&node_index) = siblings.get(position) {
                stack.push((siblings, position + 1, level));
                let node = &self.data.0.nodes[node_index];
                visible.insert(node.key.clone(), rows.len());
                rows.push(TreeRow {
                    node_index,
                    level,
                    position_in_set: position,
                    set_size: siblings.len(),
                });
                if self.expanded.contains(&node.key) {
                    stack.push((&self.data.0.children[node_index], 0, level + 1));
                }
            }
        }
        let mut active = self.selection.active.clone();
        while let Some(key) = &active {
            if visible.contains_key(key) {
                break;
            }
            active = self.data.node(key).and_then(|n| n.parent.clone());
        }
        self.selection.active = active.or_else(|| {
            rows.first()
                .map(|r| self.data.0.nodes[r.node_index].key.clone())
        });
        self.rows = Rc::new(rows);
        self.visible = Rc::new(visible);
        self.typeahead.clear();
    }
}
impl SelectionRows for State {
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn key(&self, index: usize) -> &Key {
        &self.data.0.nodes[self.rows[index].node_index].key
    }
    fn index(&self, key: &Key) -> Option<usize> {
        self.visible.get(key).copied()
    }
    fn label(&self, index: usize) -> &str {
        &self.data.0.nodes[self.rows[index].node_index].label
    }
}
/// Application intent, interpreted against a particular accepted projection.
#[derive(Clone, Debug)]
pub enum TreeCommand {
    /// Pointer/assistive selection of a visible key.
    Select(Key),
    /// Explicit expansion/collapse of a visible branch.
    Expand(Key, bool),
    /// Logical keyboard input.
    Key(KeyboardKey),
}
/// A proposed tree state. It changes nothing until [`Self::accept`].
#[derive(Clone)]
pub struct TreeProposal {
    base: TreeState,
    next: TreeState,
    reveal: bool,
}
impl TreeProposal {
    /// Proposed state, useful for validation before acceptance.
    pub fn proposed(&self) -> &TreeState {
        &self.next
    }
    /// Accepts if current, then reveals accepted activity in the source placement.
    /// Rejected/stale proposals queue no scroll. Geometry errors are returned after
    /// acceptance; valid geometry is the same requirement as [`crate::virtual_list`].
    pub fn accept(
        &self,
        state: &mut TreeState,
        scroll: &ScrollHandle,
        height: f32,
        cx: &mut AppContext<'_>,
    ) -> Result<bool, ScrollError> {
        if !state.apply(self) {
            return Ok(false);
        }
        if self.reveal
            && let Some(key) = state.active()
        {
            state.reveal(key, scroll, height, cx)?;
        }
        Ok(true)
    }
}

type RenderRow<'a> = Box<dyn FnMut(usize, &TreeNode, &TreeRow) -> Element + 'a>;

/// Builder for a tree with rows of one height. Create it with [`virtual_tree`].
///
/// Rows show labels and decoration only. They cannot contain controls, focusable elements
/// or input listeners: the tree handles the input and keeps the focus. Rows paint as
/// [`Element::list_row`]s. Each level is indented by 16 units, and the disclosure control
/// takes 20 units before the content.
///
/// Pressing the disclosure control proposes to expand the branch, and pressing the rest
/// selects the row. Enter or a double click opens a row through [`Self::on_open`]. Typing
/// moves to the next row that starts with the text.
///
/// Only the visible rows and two more on each side are rendered. Assistive technology sees
/// only those rows.
#[must_use = "attach the tree to a parent or return it from View::view"]
pub struct VirtualTree<'a> {
    root: Element,
    state: TreeState,
    row_height: f32,
    scroll: ScrollHandle,
    metrics: Option<ScrollState>,
    change: Listener<TreeProposal>,
    open: Option<Listener<OpenEvent>>,
    render: RenderRow<'a>,
}

/// Shows `state` as a tree and renders each visible row with `render`.
///
/// The application owns the state. Call [`TreeProposal::accept`] in `on_change` to accept a
/// proposal and scroll to the active row. Give the tree a bounded height or `fill_height()`.
///
/// ```
/// use rxui::prelude::*;
/// struct Files { state: TreeState, scroll: ScrollHandle }
/// impl View for Files {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         let height = cx.theme().sizes().row_height;
///         let change = cx.listener(move |s, proposal: &TreeProposal, cx| {
///             proposal.accept(&mut s.state, &s.scroll, height, cx).unwrap();
///         });
///         virtual_tree(&self.state, height, &self.scroll, cx, change, |_, node, _| {
///             label(node.label.clone())
///         })
///         .accessibility_label("Files")
///         .fill_height()
///     }
/// }
/// ```
pub fn virtual_tree<'a, F, E>(
    state: &TreeState,
    row_height: f32,
    scroll: &ScrollHandle,
    cx: &impl ReadContext,
    on_change: Listener<TreeProposal>,
    mut render: F,
) -> VirtualTree<'a>
where
    F: FnMut(usize, &TreeNode, &TreeRow) -> E + 'a,
    E: IntoElement,
{
    VirtualTree {
        root: column(),
        state: state.clone(),
        row_height,
        scroll: scroll.clone(),
        metrics: scroll.window_state(cx),
        change: on_change,
        open: None,
        render: Box::new(move |index, node, row| render(index, node, row).into_element()),
    }
}

impl VirtualTree<'_> {
    /// Asks the application to open a node, such as a file: Enter opens the active
    /// row, and a double click the row under it, outside its disclosure. Branches are
    /// reported too; [`TreeState::data`] tells them apart. A single click only selects,
    /// and neither opens with a modifier held or repeats while Enter is held. Without
    /// a listener the tree leaves Enter to its ancestors.
    pub fn on_open(mut self, listener: Listener<OpenEvent>) -> Self {
        Listener::append(&mut self.open, listener);
        self
    }
    /// Fixed logical height.
    pub fn height(mut self, height: f32) -> Self {
        self.root = self.root.height(height);
        self
    }
    /// Fills the parent's content height.
    pub fn fill_height(mut self) -> Self {
        self.root = self.root.fill_height();
        self
    }
}
root_builders!(VirtualTree<'_>);

impl IntoElement for VirtualTree<'_> {
    fn into_element(self) -> Element {
        let Self {
            root,
            state,
            row_height,
            scroll,
            metrics,
            change: on_change,
            open: on_open,
            mut render,
        } = self;
        let page = metrics.map_or(1, |m| (m.viewport[1] / row_height).floor().max(1.) as usize);
        let root_focus = crate::FocusHandle::new();
        let active_handle = AccessibilityHandle::new();
        let key_state = state.clone();
        let key_change = on_change.clone();
        let key_open = on_open.clone();
        let key_listener = Listener::new(move |event: &crate::KeyInput, cx| {
            if let Some(opened) = open_with_key(event, key_state.active(), key_open.as_ref(), cx) {
                return opened;
            }
            let time = key_state.input_time();
            if let Some(proposal) = key_state.propose(
                TreeCommand::Key(event.event.key.clone()),
                event.event.modifiers,
                page,
                time,
            ) {
                event.prevent_default();
                event.stop_propagation();
                key_change.dispatch(&proposal, cx)
            } else {
                Ok(crate::Dispatch::Unchanged)
            }
        });
        let mut rows = virtual_list_in(state.rows().len(), row_height, &scroll, metrics, |index| {
            let node = state.node(index);
            let info = &state.rows()[index];
            let branch = node.branch;
            let expanded = state.expanded(&node.key);
            let indent = (info.level - 1) as f32 * 16.;
            // The row selects; a branch's disclosure, which stops propagation, toggles.
            let pointer = |disclosure: bool| {
                let pointer_state = state.clone();
                let pointer_key = node.key.clone();
                let pointer_change = on_change.clone();
                let pointer_open = on_open.clone().filter(|_| !disclosure);
                let focus = root_focus.clone();
                Listener::new(move |event: &crate::PointerInput, cx| {
                    if event.button != Some(crate::PointerButton::Primary) {
                        return Ok(crate::Dispatch::Unchanged);
                    }
                    event.prevent_default();
                    event.stop_propagation();
                    focus.focus_bound(cx);
                    let command = if disclosure {
                        TreeCommand::Expand(pointer_key.clone(), !expanded)
                    } else {
                        TreeCommand::Select(pointer_key.clone())
                    };
                    let proposal =
                        pointer_state.propose(command, event.modifiers, page, Duration::ZERO);
                    let changed = match proposal {
                        Some(mut proposal) => {
                            // Scrolling would move a pressed row from under a double click.
                            proposal.reveal &= disclosure;
                            pointer_change.dispatch(&proposal, cx)?
                        }
                        None => crate::Dispatch::Unchanged,
                    };
                    let opened = open_with_pointer(event, &pointer_key, pointer_open.as_ref(), cx)?;
                    Ok(changed.merge(opened))
                })
            };
            let semantic_state = state.clone();
            let semantic_key = node.key.clone();
            let semantic_change = on_change.clone();
            let semantic = Listener::new(move |event: &SemanticAction, cx| {
                let command = match event {
                    SemanticAction::Activate(_) | SemanticAction::Select(_) => {
                        TreeCommand::Select(semantic_key.clone())
                    }
                    SemanticAction::Expand(_) => TreeCommand::Expand(semantic_key.clone(), true),
                    SemanticAction::Collapse(_) => TreeCommand::Expand(semantic_key.clone(), false),
                    _ => return Ok(crate::Dispatch::Unchanged),
                };
                if let Some(proposal) =
                    semantic_state.propose(command, Modifiers::default(), page, Duration::ZERO)
                {
                    semantic_change.dispatch(&proposal, cx)
                } else {
                    Ok(crate::Dispatch::Unchanged)
                }
            });
            let mut row = column()
                .key(node.key.clone())
                .accessibility_role(SemanticRole::TreeItem)
                .accessibility_label(node.label.clone())
                .accessibility_level(info.level)
                .accessibility_selected(state.selected().contains(&node.key))
                .list_row(state.selected().contains(&node.key))
                .on_pointer_down(pointer(false))
                .on_semantic_action(semantic)
                .child(
                    crate::row()
                    .fill_width()
                    .fill_height()
                    .padding_left(indent)
                    // Center text lines in rows taller than them.
                    .align_items(taffy::AlignItems::CENTER)
                    .child({
                        // The chevron centers in the disclosure region.
                        let disclosure = if node.branch {
                            crate::icon(if expanded {
                                crate::Icon::CHEVRON_DOWN
                            } else {
                                crate::Icon::CHEVRON_RIGHT
                            })
                        } else {
                            crate::row()
                        }
                        .width(20.);
                        if branch {
                            disclosure.on_pointer_down(pointer(true))
                        } else {
                            disclosure
                        }
                    })
                    .child(
                        render(index, node, info)
                            .flex_grow(1.)
                            .min_width(0.),
                    ),
                );
            if node.branch {
                row = row.accessibility_expanded(state.expanded(&node.key));
            }
            if state.active() == Some(&node.key) {
                row = row.accessibility_handle(active_handle.clone());
            }
            row.accessibility_set_size(info.set_size)
                .accessibility_position_in_set(info.position_in_set)
        })
        .plain()
        .fill_width()
        .fill_height()
        .into_element();
        // The tree handles keyboard scrolling.
        unfocus_bars(&mut rows);
        let focus = root_focus.clone();
        let root_pointer = Listener::new(move |_: &crate::PointerInput, cx| {
            focus.focus_bound(cx);
            Ok(crate::Dispatch::Unchanged)
        });
        root.focusable(true)
            .focus_handle(root_focus)
            .accessibility_role(SemanticRole::Tree)
            .accessibility_active_descendant(active_handle)
            .on_key_down(key_listener)
            .on_pointer_down(root_pointer)
            .accessibility_multiselectable(state.0.selection.mode == SelectionMode::Multiple)
            .child(rows)
    }
}
/// Keeps a list's built-in scrollbars out of Tab traversal and group focus
/// restoration, while preserving pointer and range input, for lists whose root
/// handles keyboard scrolling.
pub(crate) fn unfocus_bars(element: &mut Element) {
    if matches!(element.0.kind, crate::element::ElementKind::Scrollbar(_)) {
        element
            .0
            .input
            .get_or_insert_with(Default::default)
            .focusable = Some(false);
    }
    for child in &mut element.0.children {
        unfocus_bars(child);
    }
}
