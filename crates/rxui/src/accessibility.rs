use crate::{
    ElementId, SemanticAction, SemanticNode, SemanticRole, TextPosition, TextSelection, Ui,
    UiError, View,
    id::{IdMap, IdSet},
    semantics::Base,
};
use accesskit::{
    Action, ActionData, ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate,
};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

/// Cumulative publication counters; warm unchanged snapshots do no node/text work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccessKitStats {
    /// Full tree publications, including reactivation after reset.
    pub full_updates: u64,
    /// Publications of changed nodes/focus after initialization.
    pub delta_updates: u64,
    /// Semantic element nodes encoded during changed snapshot construction.
    pub built_nodes: u64,
    /// New grapheme encodings prepared for changed text snapshots.
    pub prepared_text_runs: u64,
}
/// Description revisions cover application properties and child order. These
/// inputs cover retained interaction/geometry changes that do not re-evaluate views.
#[derive(PartialEq)]
struct NodeVersion {
    base: Base,
    text_scroll_x: f32,
    selection: Option<TextSelection>,
    range: Option<crate::RangeInfo>,
    flags: [bool; 8],
    relationships: [Option<ElementId>; 3],
    link_geometry: [u64; 2],
}
/// Published text of one element: one AccessKit run per paragraph, each ending
/// with its line break, so consumers derive line and paragraph boundaries.
struct TextRun {
    revision: u64,
    /// Value the runs describe.
    value: String,
    /// Paragraph runs in text order.
    runs: Vec<Run>,
}
struct Run {
    id: NodeId,
    node: Arc<Node>,
    /// Byte offset of the paragraph in the value.
    start: usize,
    /// Grapheme boundaries relative to `start`, from zero through the run's length.
    boundaries: Vec<usize>,
}
impl Run {
    fn len(&self) -> usize {
        *self.boundaries.last().unwrap()
    }
}
impl TextRun {
    /// Run and character index of a grapheme boundary byte offset. A boundary
    /// between two runs belongs to the start of the later run.
    fn position(&self, byte_offset: usize) -> Option<accesskit::TextPosition> {
        let run = &self.runs[self
            .runs
            .partition_point(|r| r.start <= byte_offset)
            .checked_sub(1)?];
        let index = run
            .boundaries
            .binary_search(&(byte_offset - run.start))
            .ok()?;
        Some(accesskit::TextPosition {
            node: run.id,
            character_index: index,
        })
    }
    fn byte_offset(&self, position: accesskit::TextPosition) -> Option<usize> {
        let run = self.runs.iter().find(|r| r.id == position.node)?;
        run.boundaries
            .get(position.character_index)
            .map(|b| run.start + b)
    }
}
/// Encodes `value[start..end]` as one run, or None when a grapheme exceeds the u8
/// character length AccessKit allows.
fn encode_run(value: &str, start: usize, end: usize, id: NodeId) -> Option<Run> {
    let text = &value[start..end];
    let mut boundaries: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).collect();
    boundaries.push(text.len());
    if boundaries
        .windows(2)
        .any(|pair| pair[1] - pair[0] > u8::MAX as usize)
    {
        return None;
    }
    let mut node = Node::new(Role::TextRun);
    node.set_value(text);
    node.set_character_lengths(
        boundaries
            .windows(2)
            .map(|p| (p[1] - p[0]) as u8)
            .collect::<Vec<_>>(),
    );
    Some(Run {
        id,
        node: Arc::new(node),
        start,
        boundaries,
    })
}
/// One placement's optional AccessKit translation/publication cache. Use alongside
/// a platform adapter and call update only when accessibility is active. Stable
/// element IDs survive compatible keys; a text run's ID changes whenever its
/// paragraph's text does, so queued selections cannot address replacement text.
/// No window/GPU is owned.
///
/// Bounds and parent-relative transforms compose into physical window coordinates.
/// Scrolling moves content containers without republishing every descendant's position.
/// Text runs expose grapheme selection units, one run per paragraph; character
/// geometry, soft-wrapped visual lines and rich text attributes are not yet exposed.
/// Rich text links are Link children of their label, named by their text, with
/// Focus and Click actions decoded to [`SemanticAction::FocusLink`] and
/// [`SemanticAction::ActivateLink`].
pub struct AccessKitTree {
    placement: Option<u64>,
    next_id: u64,
    ids: IdMap<ElementId, NodeId>,
    reverse: IdMap<NodeId, ElementId>,
    /// Link node identities of rich text elements, by link index.
    link_ids: IdMap<ElementId, Vec<NodeId>>,
    link_reverse: IdMap<NodeId, (ElementId, usize)>,
    runs: IdMap<ElementId, TextRun>,
    value_only_revisions: IdMap<ElementId, u64>,
    nodes: IdMap<NodeId, Arc<Node>>,
    versions: IdMap<ElementId, NodeVersion>,
    /// Published elements in tree order.
    order: Vec<ElementId>,
    modal: Option<ElementId>,
    key: Option<crate::semantics::Key>,
    title: String,
    scale: f32,
    focus: NodeId,
    stats: AccessKitStats,
}
impl Default for AccessKitTree {
    fn default() -> Self {
        Self::new()
    }
}
impl AccessKitTree {
    /// Creates an unbound tree; the first update binds it to one Ui placement.
    pub fn new() -> Self {
        Self {
            placement: None,
            next_id: 1,
            ids: IdMap::default(),
            reverse: IdMap::default(),
            link_ids: IdMap::default(),
            link_reverse: IdMap::default(),
            runs: IdMap::default(),
            value_only_revisions: IdMap::default(),
            nodes: IdMap::default(),
            versions: IdMap::default(),
            order: Vec::new(),
            modal: None,
            key: None,
            title: String::new(),
            scale: 0.,
            focus: NodeId(0),
            stats: AccessKitStats::default(),
        }
    }
    /// Current publication counters.
    pub fn stats(&self) -> AccessKitStats {
        self.stats
    }
    /// Requires the next update to contain a complete tree, for a new activation
    /// request or after deactivation. Retained identity/encoding tables survive.
    pub fn reset(&mut self) {
        self.key = None;
        self.nodes.clear();
        self.versions.clear();
        self.order.clear();
        self.reverse.clear();
        self.link_reverse.clear();
    }
    /// Releases published text/node caches while inactive. Structural identity
    /// remains stable; old text-run identities are retired and never reused.
    pub fn deactivate(&mut self) {
        self.reset();
        self.runs.clear();
        self.value_only_revisions.clear();
    }
    /// Splits a value into paragraph runs, each ending with its line break; a
    /// trailing break leaves an empty final run. Paragraphs unchanged since `old`
    /// keep their run, identity and encoding, so an edit re-encodes only the
    /// paragraphs it touched. A changed paragraph always gets a new identity, so a
    /// queued native selection cannot address replacement text.
    fn encode(&mut self, old: Option<TextRun>, value: &str, revision: u64) -> Option<TextRun> {
        let mut runs = Vec::new();
        let mut suffix_runs = Vec::new();
        let (mut from, mut to) = (0, value.len());
        if let Some(old) = old {
            let (prefix, suffix) = crate::editing::common_ends(&old.value, value);
            let changed_end = old.value.len() - suffix;
            let mut old_runs = old.runs.into_iter().peekable();
            // A paragraph is unchanged when it lies in the common prefix with its
            // line break, or in the common suffix after the break preceding it.
            while let Some(run) = old_runs.next_if(|r| {
                r.len() > 0
                    && r.start + r.len() <= prefix
                    && old.value.as_bytes()[r.start + r.len() - 1] == b'\n'
            }) {
                from = run.start + run.len();
                runs.push(run);
            }
            for mut run in old_runs {
                if run.start > changed_end {
                    run.start = run.start + value.len() - old.value.len();
                    suffix_runs.push(run);
                }
            }
            if let Some(first) = suffix_runs.first() {
                to = first.start;
            }
        }
        let mut start = from;
        while start < to {
            let end = value[start..to].find('\n').map_or(to, |i| start + i + 1);
            let id = self.allocate();
            runs.push(encode_run(value, start, end, id)?);
            start = end;
        }
        runs.append(&mut suffix_runs);
        if runs
            .last()
            .is_none_or(|r| value[r.start..r.start + r.len()].ends_with('\n'))
        {
            let id = self.allocate();
            runs.push(encode_run(value, value.len(), value.len(), id)?);
        }
        Some(TextRun {
            revision,
            value: value.to_owned(),
            runs,
        })
    }
    fn allocate(&mut self) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("RXUI AccessKit identity exhausted");
        id
    }
    /// Builds a complete initial tree or a changed-node update. Returns None when
    /// semantics are unchanged, including hover/capture/caret-blink-only changes.
    /// Requires successfully prepared geometry and a finite positive DPI scale.
    /// A tree cannot be reused for another Ui placement; create a separate cache.
    pub fn update<T: View>(
        &mut self,
        ui: &Ui<T>,
        title: &str,
        scale: f32,
    ) -> Result<Option<TreeUpdate>, UiError> {
        profiling::scope!("rxui::accessibility_update");
        if !ui.is_prepared() || !scale.is_finite() || scale <= 0. {
            return Err(UiError::InvalidGeometry);
        }
        let key = ui.semantic_key();
        if self.placement.is_some_and(|id| id != key.tree) {
            return Err(UiError::InvalidGeometry);
        }
        self.placement = Some(key.tree);
        if self.key.as_ref() == Some(&key) && self.title == title && self.scale == scale {
            return Ok(None);
        }
        let full = self.key.is_none();
        let order = ui.semantic_ids();
        let same_elements = !full && order == self.order;
        if !same_elements {
            self.track(ui, &order);
        }
        let same_scale = self.scale == scale;
        let modal = ui.semantic_modal();
        let same_modal = self.modal == modal;
        let mut changed = Vec::new();
        let mut focused_link = None;
        let root_id = NodeId(0);
        let mut root = Node::new(Role::Window);
        root.set_label(title);
        let size = key.viewport.unwrap_or([0.; 2]);
        root.set_bounds(rect(
            crate::Bounds {
                x: 0.,
                y: 0.,
                width: size[0],
                height: size[1],
            },
            scale,
        ));
        root.set_children(
            order
                .iter()
                .filter(|id| ui.semantic_root(**id))
                .map(|id| self.ids[id])
                .collect::<Vec<_>>(),
        );
        root.set_clips_children();
        publish(&mut self.nodes, &mut changed, root_id, root);
        for &element in &order {
            let base = match ui.semantic_base(element) {
                Ok(base) => base,
                Err(error) => {
                    // Some nodes may be published already; start over next time.
                    self.reset();
                    return Err(error);
                }
            };
            if same_scale
                && same_modal
                && base.plain
                && self.versions.get(&element).is_some_and(|v| v.base == base)
                && (same_elements || self.children_current(ui, element))
            {
                continue;
            }
            let semantic = ui.semantic_node(element).expect("visible element");
            let id = self.ids[&element];
            let origin = base.origin;
            let clipped = base.clipped;
            let relationships = [
                semantic.labelled_by,
                semantic.controls,
                semantic.active_descendant,
            ]
            .map(|target| target.filter(|id| self.published(*id).is_some()));
            let version = NodeVersion {
                base,
                text_scroll_x: semantic.text_scroll_x,
                selection: semantic.selection,
                range: semantic.range,
                flags: [
                    semantic.disabled,
                    semantic.read_only,
                    semantic.focusable,
                    semantic.activatable,
                    semantic.editable,
                    semantic.adjustable,
                    semantic.modal,
                    semantic.invalid,
                ],
                relationships,
                link_geometry: if semantic.links > 0 {
                    [key.geometry, key.layouts]
                } else {
                    [0; 2]
                },
            };
            if same_scale
                && self.versions.get(&element) == Some(&version)
                && self
                    .nodes
                    .get(&id)
                    .is_some_and(|old| old.label() == semantic.label)
                && (same_elements || self.children_current(ui, element))
            {
                continue;
            }
            self.versions.insert(semantic.id, version);
            self.stats.built_nodes += 1;
            let mut node = Node::new(role(semantic.role));
            if let Some(index) = semantic.row_index {
                node.set_row_index(index);
            }
            if let Some(index) = semantic.column_index {
                node.set_column_index(index);
            }
            if let Some(size) = semantic.set_size {
                node.set_size_of_set(size);
            }
            if let Some(index) = semantic.position_in_set {
                node.set_position_in_set(index);
            }
            node.set_bounds(rect(
                crate::Bounds {
                    x: 0.,
                    y: 0.,
                    ..semantic.bounds
                },
                scale,
            ));
            node.set_transform(accesskit::Affine::translate((
                origin[0] * f64::from(scale),
                origin[1] * f64::from(scale),
            )));
            if let Some(label) = semantic.label {
                node.set_label(label);
            }
            if semantic.modal {
                node.set_modal();
            }
            if let Some(selected) = semantic.selected {
                node.set_selected(selected);
            }
            let [labelled_by, controls, active_descendant] =
                relationships.map(|target| target.map(|id| self.ids[&id]));
            if let Some(label) = labelled_by {
                node.set_labelled_by(vec![label]);
            }
            if let Some(target) = controls {
                node.set_controls(vec![target]);
            }
            if let Some(target) = active_descendant {
                node.set_active_descendant(target);
            }
            if let Some(priority) = semantic.live {
                node.set_live(match priority {
                    crate::LivePoliteness::Polite => accesskit::Live::Polite,
                    crate::LivePoliteness::Assertive => accesskit::Live::Assertive,
                });
                node.set_live_atomic();
            }
            if let Some(axis) = semantic.orientation {
                node.set_orientation(if axis == crate::Axis::Horizontal {
                    accesskit::Orientation::Horizontal
                } else {
                    accesskit::Orientation::Vertical
                });
            }
            if let Some(description) = semantic.description {
                node.set_description(description);
            }
            if let Some(shortcut) = semantic.keyboard_shortcut {
                node.set_keyboard_shortcut(shortcut);
            }
            if let Some(level) = semantic.level {
                node.set_level(level);
            } else if semantic.role == SemanticRole::Heading {
                node.set_level(1);
            }
            if let Some(checked) = semantic.checked {
                node.set_toggled(match checked {
                    crate::Checked::False => accesskit::Toggled::False,
                    crate::Checked::True => accesskit::Toggled::True,
                    crate::Checked::Mixed => accesskit::Toggled::Mixed,
                });
            }
            if let Some(expanded) = semantic.expanded {
                node.set_expanded(expanded);
            }
            if let Some(numeric) = semantic.numeric_value {
                node.set_numeric_value(f64::from(numeric.value));
                node.set_min_numeric_value(f64::from(numeric.min));
                node.set_max_numeric_value(f64::from(numeric.max));
                if let Some(step) = numeric.step {
                    node.set_numeric_value_step(f64::from(step));
                }
                if semantic.adjustable {
                    node.add_action(Action::SetValue);
                    node.add_action(Action::Increment);
                    node.add_action(Action::Decrement);
                }
            }
            node.set_children(
                ui.semantic_children(element)
                    .filter_map(|id| self.published(id))
                    .collect::<Vec<_>>(),
            );
            if semantic.disabled {
                node.set_disabled();
            }
            if semantic.read_only {
                node.set_read_only();
            }
            if semantic.invalid {
                node.set_invalid(accesskit::Invalid::True);
            }
            if semantic.clips_children {
                node.set_clips_children();
            }
            if semantic.multiselectable {
                node.set_multiselectable();
            }
            if semantic.focusable {
                node.add_action(Action::Focus);
            }
            if semantic.activatable && semantic.role == SemanticRole::TreeItem {
                match semantic.expanded {
                    Some(true) => node.add_action(Action::Collapse),
                    Some(false) => node.add_action(Action::Expand),
                    None => {}
                }
            }
            if semantic.activatable {
                node.add_action(Action::Click);
            }
            if let Some(range) = semantic.range {
                node.set_numeric_value(f64::from(range.value));
                node.set_min_numeric_value(f64::from(range.min));
                node.set_max_numeric_value(f64::from(range.max));
                node.set_numeric_value_step(f64::from(range.step));
                let horizontal = if semantic.role == SemanticRole::Splitter {
                    range.axis == crate::Axis::Vertical
                } else {
                    range.axis == crate::Axis::Horizontal
                };
                node.set_orientation(if horizontal {
                    accesskit::Orientation::Horizontal
                } else {
                    accesskit::Orientation::Vertical
                });
                if range.read_only {
                    node.set_read_only();
                } else {
                    node.add_action(Action::SetValue);
                    node.add_action(Action::Increment);
                    node.add_action(Action::Decrement);
                }
            }
            if semantic.editable {
                node.add_action(Action::SetValue);
            }
            if clipped {
                node.add_action(Action::ScrollIntoView);
            }
            for axis in 0..2 {
                if semantic.scroll_range[axis] > 0. {
                    node.add_action(Action::SetScrollOffset);
                    let offset = f64::from(semantic.scroll_offset[axis]) * f64::from(scale);
                    let max = f64::from(semantic.scroll_range[axis]) * f64::from(scale);
                    if axis == 0 {
                        node.set_scroll_x(offset);
                        node.set_scroll_x_min(0.);
                        node.set_scroll_x_max(max);
                        node.add_action(Action::ScrollLeft);
                        node.add_action(Action::ScrollRight);
                    } else {
                        node.set_scroll_y(offset);
                        node.set_scroll_y_min(0.);
                        node.set_scroll_y_max(max);
                        node.add_action(Action::ScrollUp);
                        node.add_action(Action::ScrollDown);
                    }
                }
            }
            if let Some(placeholder) = semantic.placeholder {
                node.set_placeholder(placeholder);
            }
            if !has_runs(&semantic) {
                self.runs.remove(&element);
            }
            if let Some(value) = semantic.value {
                if has_runs(&semantic) {
                    let stale = self
                        .runs
                        .get(&semantic.id)
                        .is_none_or(|run| run.revision != semantic.text_revision)
                        && self.value_only_revisions.get(&semantic.id)
                            != Some(&semantic.text_revision);
                    if stale {
                        let old = self.runs.remove(&semantic.id);
                        self.value_only_revisions.remove(&semantic.id);
                        match self.encode(old, value, semantic.text_revision) {
                            Some(run) => {
                                self.runs.insert(semantic.id, run);
                                self.stats.prepared_text_runs += 1;
                            }
                            None => {
                                self.value_only_revisions
                                    .insert(semantic.id, semantic.text_revision);
                            }
                        }
                    }
                    if let Some(run) = self.runs.get(&semantic.id) {
                        node.set_children(run.runs.iter().map(|r| r.id).collect::<Vec<_>>());
                        for run in &run.runs {
                            if self
                                .nodes
                                .get(&run.id)
                                .is_none_or(|old| !Arc::ptr_eq(old, &run.node))
                            {
                                changed.push((run.id, run.node.as_ref().clone()));
                                self.nodes.insert(run.id, run.node.clone());
                            }
                        }
                        if !semantic.disabled
                            && let Some(selection) = semantic.selection
                            && let (Some(anchor), Some(focus)) = (
                                run.position(selection.anchor.byte_offset),
                                run.position(selection.focus.byte_offset),
                            )
                        {
                            node.set_text_selection(accesskit::TextSelection { anchor, focus });
                            node.add_action(Action::SetTextSelection);
                        }
                    } else {
                        node.set_value(value);
                    }
                } else {
                    node.set_value(value);
                }
            }
            if semantic.links > 0 {
                // Link children follow any text runs; their bounds are relative to
                // this node, whose transform positions them.
                let mut children = node.children().to_vec();
                for link in ui.semantic_links(semantic.id) {
                    let known = self.link_ids.get(&semantic.id).map_or(0, Vec::len);
                    for _ in known..=link.index {
                        let id = self.allocate();
                        self.link_ids.entry(semantic.id).or_default().push(id);
                    }
                    let link_id = self.link_ids[&semantic.id][link.index];
                    self.link_reverse.insert(link_id, (semantic.id, link.index));
                    let mut link_node = Node::new(Role::Link);
                    link_node.set_label(link.name);
                    link_node.set_bounds(rect(
                        crate::Bounds {
                            x: link.bounds.x - semantic.bounds.x,
                            y: link.bounds.y - semantic.bounds.y,
                            ..link.bounds
                        },
                        scale,
                    ));
                    if let Some(url) = link.url {
                        link_node.set_url(url);
                    }
                    if let Some(description) = link.description {
                        link_node.set_description(description);
                    }
                    if link.available {
                        link_node.add_action(Action::Focus);
                        link_node.add_action(Action::Click);
                    }
                    if link.focused {
                        focused_link = Some(link_id);
                    }
                    publish(&mut self.nodes, &mut changed, link_id, link_node);
                    children.push(link_id);
                }
                node.set_children(children);
            }
            if let Some(old) = self.nodes.get(&id).cloned() {
                self.drop_children(old.children(), node.children());
            }
            publish(&mut self.nodes, &mut changed, id, node);
        }
        let focused_link = focused_link.or_else(|| {
            key.focus
                .zip(key.link_focus)
                .and_then(|(id, index)| self.link_ids.get(&id)?.get(index).copied())
        });
        let focus = focused_link.unwrap_or_else(|| {
            ui.semantic_focus()
                .and_then(|id| self.published(id))
                .unwrap_or(root_id)
        });
        changed.sort_by_key(|(id, _)| id.0);
        let publish = full || !changed.is_empty() || focus != self.focus;
        self.order = order;
        self.modal = modal;
        self.key = Some(key);
        self.title.clear();
        self.title.push_str(title);
        self.scale = scale;
        self.focus = focus;
        if !publish {
            return Ok(None);
        }
        if full {
            self.stats.full_updates += 1;
        } else {
            self.stats.delta_updates += 1;
        }
        let tree = full.then(|| {
            let mut info = TreeInfo::new(root_id);
            info.toolkit_name = Some("RXUI".into());
            info.toolkit_version = Some(env!("CARGO_PKG_VERSION").into());
            info
        });
        Ok(Some(TreeUpdate {
            nodes: changed,
            tree,
            tree_id: TreeId::ROOT,
            focus,
        }))
    }
    /// Assigns identities to the elements to publish and forgets the others.
    fn track<T: View>(&mut self, ui: &Ui<T>, order: &[ElementId]) {
        let mut reverse = IdMap::with_capacity_and_hasher(order.len(), Default::default());
        for &element in order {
            let id = match self.ids.get(&element) {
                Some(id) => *id,
                None => {
                    let id = self.allocate();
                    self.ids.insert(element, id);
                    id
                }
            };
            reverse.insert(id, element);
        }
        let old = std::mem::replace(&mut self.reverse, reverse);
        for (id, element) in old {
            if !self.reverse.contains_key(&id) {
                self.versions.remove(&element);
                if let Some(node) = self.nodes.remove(&id) {
                    self.drop_children(node.children(), &[]);
                }
            }
        }
        self.ids.retain(|id, _| ui.contains_element(*id));
        self.link_ids.retain(|id, _| ui.contains_element(*id));
        self.runs.retain(|id, _| ui.contains_element(*id));
        self.value_only_revisions
            .retain(|id, _| ui.contains_element(*id));
    }
    /// Node of an element that is part of the published tree.
    fn published(&self, element: ElementId) -> Option<NodeId> {
        let id = *self.ids.get(&element)?;
        self.reverse.contains_key(&id).then_some(id)
    }
    /// Whether the element's last node lists the children it has now. Text runs
    /// replace element children, and links follow them.
    fn children_current<T: View>(&self, ui: &Ui<T>, element: ElementId) -> bool {
        self.runs.contains_key(&element)
            || self.nodes.get(&self.ids[&element]).is_some_and(|old| {
                old.children()
                    .iter()
                    .copied()
                    .take_while(|id| !self.link_reverse.contains_key(id))
                    .eq(ui
                        .semantic_children(element)
                        .filter_map(|id| self.published(id)))
            })
    }
    /// Removes text runs and links that a node no longer lists.
    fn drop_children(&mut self, old: &[NodeId], new: &[NodeId]) {
        let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let (old, new) = (&old[same..], &new[same..]);
        let same = (old.iter().rev().zip(new.iter().rev()))
            .take_while(|(a, b)| a == b)
            .count();
        let new: IdSet<_> = new[..new.len() - same].iter().collect();
        for id in &old[..old.len() - same] {
            if !new.contains(id) && !self.reverse.contains_key(id) {
                self.nodes.remove(id);
                self.link_reverse.remove(id);
            }
        }
    }
    /// Decodes a request from the last published tree into a portable action. Text
    /// runs carry their published revision; Ui::semantic_action checks it against
    /// live controlled state. Unknown/subtree IDs and unsupported payloads are ignored.
    pub fn action(&self, request: ActionRequest) -> Option<SemanticAction> {
        if request.target_tree != TreeId::ROOT {
            return None;
        }
        if let Some(&(target, link)) = self.link_reverse.get(&request.target_node) {
            let node = self.nodes.get(&request.target_node)?;
            if !node.supports_action(request.action) {
                return None;
            }
            return match request.action {
                Action::Focus => Some(SemanticAction::FocusLink { target, link }),
                Action::Click => Some(SemanticAction::ActivateLink { target, link }),
                _ => None,
            };
        }
        let target = *self.reverse.get(&request.target_node)?;
        let node = self.nodes.get(&request.target_node)?;
        if !node.supports_action(request.action) {
            return None;
        }
        Some(match request.action {
            Action::Focus => SemanticAction::Focus(target),
            Action::Click if node.role() == Role::TreeItem => SemanticAction::Select(target),
            Action::Click => SemanticAction::Activate(target),
            Action::Expand => SemanticAction::Expand(target),
            Action::Collapse => SemanticAction::Collapse(target),
            Action::ScrollIntoView => SemanticAction::ScrollIntoView(target),
            Action::Increment | Action::Decrement => {
                let value = node.numeric_value()?
                    + node.numeric_value_step().unwrap_or(1.)
                        * if request.action == Action::Increment {
                            1.
                        } else {
                            -1.
                        };
                SemanticAction::SetNumericValue {
                    target,
                    value: value as f32,
                }
            }
            Action::SetValue => match request.data? {
                ActionData::NumericValue(value) => SemanticAction::SetNumericValue {
                    target,
                    value: value as f32,
                },
                ActionData::Value(value) => SemanticAction::SetValue {
                    target,
                    value: value.into(),
                },
                _ => return None,
            },
            Action::SetTextSelection => {
                let ActionData::SetTextSelection(selection) = request.data? else {
                    return None;
                };
                let run = self.runs.get(&target)?;
                let decode = |p: accesskit::TextPosition| run.byte_offset(p).map(TextPosition::new);
                SemanticAction::SetSelection {
                    target,
                    text_revision: run.revision,
                    selection: TextSelection {
                        anchor: decode(selection.anchor)?,
                        focus: decode(selection.focus)?,
                    },
                }
            }
            Action::SetScrollOffset => {
                let ActionData::SetScrollOffset(point) = request.data? else {
                    return None;
                };
                SemanticAction::Scroll {
                    target,
                    offset: [
                        (point.x / f64::from(self.scale)) as f32,
                        (point.y / f64::from(self.scale)) as f32,
                    ],
                }
            }
            Action::ScrollUp | Action::ScrollDown | Action::ScrollLeft | Action::ScrollRight => {
                let axis = usize::from(matches!(
                    request.action,
                    Action::ScrollUp | Action::ScrollDown
                ));
                let negative = matches!(request.action, Action::ScrollUp | Action::ScrollLeft);
                let bounds = node.bounds()?;
                let step = match request.data {
                    Some(ActionData::ScrollUnit(accesskit::ScrollUnit::Item)) => 40.,
                    None | Some(ActionData::ScrollUnit(accesskit::ScrollUnit::Page)) => {
                        (if axis == 0 {
                            bounds.width()
                        } else {
                            bounds.height()
                        }) / f64::from(self.scale)
                    }
                    _ => return None,
                } as f32;
                let mut offset = [
                    node.scroll_x().unwrap_or(0.) as f32 / self.scale,
                    node.scroll_y().unwrap_or(0.) as f32 / self.scale,
                ];
                offset[axis] += if negative { -step } else { step };
                SemanticAction::Scroll { target, offset }
            }
            _ => return None,
        })
    }
}
/// Whether the value is published as text runs, which support native selection.
fn has_runs(semantic: &SemanticNode<'_>) -> bool {
    semantic.value.is_some()
        && (semantic.selection.is_some()
            || matches!(
                semantic.role,
                SemanticRole::TextInput
                    | SemanticRole::MultilineTextInput
                    | SemanticRole::PasswordInput
                    | SemanticRole::SpinButton
            ))
}
/// Stores a node and queues it for publication if it differs from the last one.
fn publish(
    nodes: &mut IdMap<NodeId, Arc<Node>>,
    changed: &mut Vec<(NodeId, Node)>,
    id: NodeId,
    node: Node,
) {
    if nodes.get(&id).is_none_or(|old| **old != node) {
        changed.push((id, node.clone()));
        nodes.insert(id, Arc::new(node));
    }
}
fn rect(bounds: crate::Bounds, scale: f32) -> accesskit::Rect {
    let scale = f64::from(scale);
    accesskit::Rect::new(
        f64::from(bounds.x) * scale,
        f64::from(bounds.y) * scale,
        f64::from(bounds.x + bounds.width) * scale,
        f64::from(bounds.y + bounds.height) * scale,
    )
}
fn role(role: SemanticRole) -> Role {
    match role {
        SemanticRole::Dialog => Role::Dialog,
        SemanticRole::Menu => Role::Menu,
        SemanticRole::MenuBar => Role::MenuBar,
        SemanticRole::MenuItem => Role::MenuItem,
        SemanticRole::MenuItemCheckBox => Role::MenuItemCheckBox,
        SemanticRole::MenuItemRadio => Role::MenuItemRadio,
        SemanticRole::Tab => Role::Tab,
        SemanticRole::TabList => Role::TabList,
        SemanticRole::TabPanel => Role::TabPanel,
        SemanticRole::Container => Role::GenericContainer,
        SemanticRole::Group => Role::Group,
        SemanticRole::Form => Role::Form,
        SemanticRole::List => Role::List,
        SemanticRole::ListItem => Role::ListItem,
        SemanticRole::Heading => Role::Heading,
        SemanticRole::Label => Role::Label,
        SemanticRole::Image => Role::Image,
        SemanticRole::Button => Role::Button,
        SemanticRole::TextInput => Role::TextInput,
        SemanticRole::MultilineTextInput => Role::MultilineTextInput,
        SemanticRole::PasswordInput => Role::PasswordInput,
        SemanticRole::Scrollbar => Role::ScrollBar,
        // AccessKit, like ARIA's separator, uses one role for both; only the
        // adjustable splitter publishes a value and actions.
        SemanticRole::Splitter | SemanticRole::Separator => Role::Splitter,
        SemanticRole::CheckBox => Role::CheckBox,
        SemanticRole::RadioButton => Role::RadioButton,
        SemanticRole::RadioGroup => Role::RadioGroup,
        SemanticRole::Toolbar => Role::Toolbar,
        SemanticRole::Switch => Role::Switch,
        SemanticRole::Slider => Role::Slider,
        SemanticRole::SpinButton => Role::SpinButton,
        SemanticRole::Status => Role::Status,
        SemanticRole::Alert => Role::Alert,
        SemanticRole::ProgressIndicator => Role::ProgressIndicator,
        SemanticRole::ComboBox => Role::ComboBox,
        SemanticRole::ListBox => Role::ListBox,
        SemanticRole::ListBoxOption => Role::ListBoxOption,
        SemanticRole::Tree => Role::Tree,
        SemanticRole::TreeItem => Role::TreeItem,
        SemanticRole::Table => Role::Table,
        SemanticRole::TableRow => Role::Row,
        SemanticRole::TableCell => Role::Cell,
        SemanticRole::ColumnHeader => Role::ColumnHeader,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn summary(run: &TextRun) -> Vec<(usize, Vec<usize>, Option<String>)> {
        run.runs
            .iter()
            .map(|r| {
                (
                    r.start,
                    r.boundaries.clone(),
                    r.node.value().map(str::to_owned),
                )
            })
            .collect()
    }
    #[test]
    fn incremental_paragraph_runs_match_a_fresh_encoding_and_renew_changed_ids() {
        let mut tree = AccessKitTree::new();
        // Deterministic edits over paragraphs with combining marks, emoji and
        // empty lines, including edits of line breaks themselves.
        let pieces = ["", "a", "e\u{301}", "👩‍👩‍👧‍👦", "\n", "\n\n", "word ", "שלום"];
        let mut value = String::from("one\ntwo\n\nthree e\u{301}\nfour\n");
        let mut current = tree.encode(None, &value, 1).unwrap();
        let mut seed = 7u64;
        for revision in 2..400 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let pick = |n: usize, shift: u32| ((seed >> shift) as usize) % n.max(1);
            let bounds: Vec<_> = value
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain([value.len()])
                .collect();
            let a = bounds[pick(bounds.len(), 8)];
            let b = bounds[pick(bounds.len(), 24)];
            let (a, b) = (a.min(b), a.max(b));
            let b = if pick(3, 40) == 0 { b } else { a };
            value.replace_range(a..b, pieces[pick(pieces.len(), 48)]);
            if value.len() > 400 {
                value.truncate(value.char_indices().nth(200).map_or(0, |(i, _)| i));
            }
            let ids: Vec<_> = current
                .runs
                .iter()
                .map(|r| (r.id, r.node.clone()))
                .collect();
            let next = tree.encode(Some(current), &value, revision).unwrap();
            let fresh = AccessKitTree::new().encode(None, &value, revision).unwrap();
            assert_eq!(summary(&next), summary(&fresh), "{value:?}");
            // A retained identity always carries identical paragraph text.
            for run in &next.runs {
                if let Some((_, node)) = ids.iter().find(|(id, _)| *id == run.id) {
                    assert_eq!(node.value(), run.node.value());
                }
            }
            current = next;
        }
    }
}
