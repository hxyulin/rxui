use crate::{
    AccessibleText, ElementId, LineGeometry, LinePosition, SemanticAction, SemanticNode,
    SemanticRole, TextPosition, TextSelection, Ui, UiError,
    id::{IdMap, IdSet},
    semantics::{Base, TextVersion},
};
use accesskit::{
    Action, ActionData, ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate,
};
use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
    sync::Arc,
};
use unicode_segmentation::UnicodeSegmentation;

/// Cumulative publication counters; warm unchanged snapshots do no node/text work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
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
    text: Option<TextVersion>,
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
    /// Length without a line break at the end.
    fn text_len(&self) -> usize {
        self.len() - usize::from(self.node.value().is_some_and(|v| v.ends_with('\n')))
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
    Some(run_node(text, start, boundaries, id))
}
fn run_node(text: &str, start: usize, boundaries: Vec<usize>, id: NodeId) -> Run {
    let mut node = Node::new(Role::TextRun);
    node.set_value(text);
    node.set_character_lengths(
        boundaries
            .windows(2)
            .map(|p| (p[1] - p[0]) as u8)
            .collect::<Vec<_>>(),
    );
    Run {
        id,
        node: Arc::new(node),
        start,
        boundaries,
    }
}
/// Published lines of an [`AccessibleText`], one run each. All but the last published
/// line end with a line break.
struct LineRuns {
    revision: u64,
    lines: Range<usize>,
    runs: Vec<Run>,
}
impl LineRuns {
    /// Both ends of a selection. An end outside the lines moves to the nearest one,
    /// unless the whole selection is on that side.
    fn selection(&self, [anchor, focus]: [LinePosition; 2]) -> Option<accesskit::TextSelection> {
        let above = |p: LinePosition| p.line < self.lines.start;
        let below = |p: LinePosition| p.line >= self.lines.end;
        if (above(anchor) && above(focus)) || (below(anchor) && below(focus)) {
            return None;
        }
        Some(accesskit::TextSelection {
            anchor: self.position(anchor)?,
            focus: self.position(focus)?,
        })
    }
    fn position(&self, position: LinePosition) -> Option<accesskit::TextPosition> {
        let (run, byte) = if position.line < self.lines.start {
            (self.runs.first()?, 0)
        } else {
            match self.runs.get(position.line - self.lines.start) {
                Some(run) => (run, position.byte.min(run.text_len())),
                None => (self.runs.last()?, usize::MAX),
            }
        };
        Some(accesskit::TextPosition {
            node: run.id,
            // The boundary at or before the byte.
            character_index: run.boundaries.partition_point(|b| *b <= byte) - 1,
        })
    }
    fn line_position(&self, position: accesskit::TextPosition) -> Option<LinePosition> {
        let index = self.runs.iter().position(|r| r.id == position.node)?;
        let run = &self.runs[index];
        let byte = *run.boundaries.get(position.character_index)?;
        let line = self.lines.start + index;
        // The end of the line break is the start of the next line.
        Some(if byte > run.text_len() {
            LinePosition::new(line + 1, 0)
        } else {
            LinePosition::new(line, byte)
        })
    }
}
/// Run of one line. A grapheme longer than AccessKit allows is split between characters.
fn encode_line(line: &str, id: NodeId) -> Run {
    if let Some(run) = encode_run(line, 0, line.len(), id) {
        return run;
    }
    let mut boundaries = vec![0];
    for (start, grapheme) in line.grapheme_indices(true) {
        for (i, c) in grapheme.char_indices() {
            if start + i + c.len_utf8() - boundaries.last().unwrap() > u8::MAX as usize {
                boundaries.push(start + i);
            }
        }
        boundaries.push(start + grapheme.len());
    }
    run_node(line, 0, boundaries, id)
}
/// Sets where a line's run is, in the coordinates of its element.
fn place_run(run: &mut Run, geometry: Option<LineGeometry>, scale: f32) {
    let mut node = run.node.as_ref().clone();
    node.clear_bounds();
    node.clear_character_positions();
    node.clear_character_widths();
    node.clear_text_direction();
    if let Some(LineGeometry { bounds, boundaries }) = geometry {
        node.set_bounds(rect(bounds, scale));
        let breaks = usize::from(run.len() > run.text_len());
        if boundaries.len() + breaks == run.boundaries.len() {
            let (start, end) = (boundaries[0], boundaries[boundaries.len() - 1]);
            let rtl = end < start;
            // AccessKit measures from the edge where the line starts.
            let position = |a: f32, b: f32| {
                scale
                    * if rtl {
                        bounds.width - a.max(b)
                    } else {
                        a.min(b)
                    }
            };
            let ends = boundaries.windows(2).map(|b| (b[0], b[1]));
            let characters = ends.chain((breaks > 0).then_some((end, end)));
            let (positions, widths): (Vec<_>, Vec<_>) = characters
                .map(|(a, b)| (position(a, b), scale * (b - a).abs()))
                .unzip();
            node.set_character_positions(positions);
            node.set_character_widths(widths);
            node.set_text_direction(if rtl {
                accesskit::TextDirection::RightToLeft
            } else {
                accesskit::TextDirection::LeftToRight
            });
        }
    }
    if node != *run.node {
        run.node = Arc::new(node);
    }
}
/// Translates one [`Ui`] into AccessKit tree updates.
///
/// Use it with a platform adapter, and call [`Self::update`] only while accessibility is
/// active. An element keeps its node ID while its key stays compatible. The ID of a text run
/// changes with its paragraph's text, so a queued selection cannot apply to newer text.
///
/// Bounds and parent-relative transforms compose into physical window coordinates.
/// Scrolling moves content containers without republishing every descendant's position.
/// Text runs expose grapheme selection units, one run per paragraph, or per line of an
/// [`AccessibleText`], which can add character geometry. Character geometry of built-in
/// text, soft-wrapped visual lines and rich text attributes are not exposed.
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
    line_runs: IdMap<ElementId, LineRuns>,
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
            line_runs: IdMap::default(),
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
        self.line_runs.clear();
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
    /// Reads the lines to publish. A line with the same text as before keeps its run and
    /// identity, in order, so an edit or a scroll encodes only lines that are new.
    fn encode_lines(
        &mut self,
        old: Option<LineRuns>,
        text: &dyn AccessibleText,
        version: &TextVersion,
    ) -> LineRuns {
        let lines = version.lines.clone();
        let mut runs = Vec::with_capacity(lines.len());
        let (mut old_runs, old_lines, same_text) = match old {
            Some(old) => (
                old.runs.into_iter().map(Some).collect::<Vec<_>>(),
                old.lines,
                old.revision == version.revision,
            ),
            None => (Vec::new(), 0..0, false),
        };
        // Outside `old_runs`, so that taking a run leaves the keys alone.
        let nodes: Vec<_> = (old_runs.iter().flatten().map(|r| r.node.clone())).collect();
        let mut by_text: HashMap<&str, VecDeque<usize>> = HashMap::new();
        if !same_text {
            for (index, node) in nodes.iter().enumerate() {
                let text = node.value().unwrap_or_default();
                by_text.entry(text).or_default().push_back(index);
            }
        }
        let mut next = 0;
        for index in lines.clone() {
            let breaks = index + 1 < lines.end;
            if same_text && old_lines.contains(&index) && breaks == (index + 1 < old_lines.end) {
                runs.extend(old_runs[index - old_lines.start].take());
                continue;
            }
            let mut line = text.line(index).into_owned();
            line.truncate(line.trim_end_matches(['\n', '\r']).len());
            if breaks {
                line.push('\n');
            }
            let found = by_text.get_mut(line.as_str()).and_then(|found| {
                while found.front().is_some_and(|i| *i < next) {
                    found.pop_front();
                }
                found.pop_front()
            });
            if let Some(found) = found {
                next = found + 1;
                runs.extend(old_runs[found].take());
            } else {
                self.stats.prepared_text_runs += 1;
                let id = self.allocate();
                runs.push(encode_line(&line, id));
            }
        }
        LineRuns {
            revision: version.revision,
            lines,
            runs,
        }
    }
    /// A published node.
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    pub(crate) fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id).map(Arc::as_ref)
    }
    /// Whether [`Self::update`] could publish something, and whether that can wait.
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    pub(crate) fn due(&self, ui: &Ui, scale: f32) -> Due {
        let next = ui.semantic_key();
        let Some(key) = &self.key else {
            return Due::Now;
        };
        if *key == next && self.scale == scale {
            Due::Never
        } else if (key.focus, key.link_focus) != (next.focus, next.link_focus)
            || self.conceals_text(ui)
        {
            Due::Now
        } else if (key.text_revision, key.composing) != (next.text_revision, next.composing) {
            Due::Text
        } else {
            Due::Later
        }
    }
    /// Whether text that was published belongs to a field that is a password field now, or gone.
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    fn conceals_text(&self, ui: &Ui) -> bool {
        let fields = self.runs.keys().chain(self.value_only_revisions.keys());
        fields.into_iter().any(|id| {
            let role = self.published(*id).and_then(|id| self.nodes.get(&id));
            // Selectable labels come and go while a list scrolls.
            role.is_some_and(|n| !matches!(n.role(), Role::Label | Role::PasswordInput))
                && ui
                    .semantic_node(*id)
                    .is_none_or(|n| n.role == SemanticRole::PasswordInput)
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
    pub fn update(
        &mut self,
        ui: &Ui,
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
        let modal = ui.semantic_modal();
        let mut pass = Pass {
            ui,
            scale,
            same_scale: self.scale == scale,
            same_modal: self.modal == modal,
            same_elements,
            link_geometry: [key.geometry, key.layouts],
            changed: Vec::new(),
            focused_link: None,
        };
        let root = self.window_node(&pass, title, key.viewport, &order);
        publish(&mut self.nodes, &mut pass.changed, ROOT, root);
        for &element in &order {
            let base = match ui.semantic_base(element) {
                Ok(base) => base,
                Err(error) => {
                    // Some nodes may be published already; start over next time.
                    self.reset();
                    return Err(error);
                }
            };
            if self.base_current(&pass, element, &base) {
                continue;
            }
            let semantic = ui.semantic_node(element).expect("visible element");
            let version = self.version(&pass, base, &semantic);
            if self.version_current(&pass, &version, &semantic) {
                continue;
            }
            self.stats.built_nodes += 1;
            let node = self.build_node(&mut pass, &semantic, &version);
            self.versions.insert(element, version);
            let id = self.ids[&element];
            if let Some(old) = self.nodes.get(&id).cloned() {
                self.drop_children(old.children(), node.children());
            }
            publish(&mut self.nodes, &mut pass.changed, id, node);
        }
        let Pass {
            mut changed,
            focused_link,
            ..
        } = pass;
        let focused_link = focused_link.or_else(|| {
            key.focus
                .zip(key.link_focus)
                .and_then(|(id, index)| self.link_ids.get(&id)?.get(index).copied())
        });
        let focus = focused_link.unwrap_or_else(|| {
            ui.semantic_focus()
                .and_then(|id| self.published(id))
                .unwrap_or(ROOT)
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
            let mut info = TreeInfo::new(ROOT);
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
    /// The root node, which stands for the window.
    fn window_node(
        &self,
        pass: &Pass<'_>,
        title: &str,
        viewport: Option<[f32; 2]>,
        order: &[ElementId],
    ) -> Node {
        let mut root = Node::new(Role::Window);
        root.set_label(title);
        let size = viewport.unwrap_or([0.; 2]);
        root.set_bounds(rect(
            crate::Bounds {
                x: 0.,
                y: 0.,
                width: size[0],
                height: size[1],
            },
            pass.scale,
        ));
        root.set_children(
            order
                .iter()
                .filter(|id| pass.ui.semantic_root(**id))
                .map(|id| self.ids[id])
                .collect::<Vec<_>>(),
        );
        root.set_clips_children();
        root
    }
    /// Whether the last node of a plain element is still right, judged without
    /// collecting its semantics.
    #[inline]
    fn base_current(&self, pass: &Pass<'_>, element: ElementId, base: &Base) -> bool {
        pass.same_scale
            && pass.same_modal
            && base.plain
            && self.versions.get(&element).is_some_and(|v| v.base == *base)
            && (pass.same_elements || self.children_current(pass.ui, element))
    }
    /// Everything besides children and label that the element's node depends on.
    fn version(&self, pass: &Pass<'_>, base: Base, semantic: &SemanticNode<'_>) -> NodeVersion {
        NodeVersion {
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
            relationships: [
                semantic.labelled_by,
                semantic.controls,
                semantic.active_descendant,
            ]
            .map(|target| target.filter(|id| self.published(*id).is_some())),
            link_geometry: if semantic.links > 0 {
                pass.link_geometry
            } else {
                [0; 2]
            },
            text: pass.ui.text_version(semantic.id),
        }
    }
    fn version_current(
        &self,
        pass: &Pass<'_>,
        version: &NodeVersion,
        semantic: &SemanticNode<'_>,
    ) -> bool {
        let element = semantic.id;
        pass.same_scale
            && self.versions.get(&element) == Some(version)
            && self
                .nodes
                .get(&self.ids[&element])
                .is_some_and(|old| old.label() == semantic.label)
            && (pass.same_elements || self.children_current(pass.ui, element))
    }
    /// Builds an element's node, and publishes the text runs and links below it.
    fn build_node(
        &mut self,
        pass: &mut Pass<'_>,
        semantic: &SemanticNode<'_>,
        version: &NodeVersion,
    ) -> Node {
        let mut node = Node::new(role(semantic.role));
        let scale = pass.scale;
        node.set_bounds(rect(
            crate::Bounds {
                x: 0.,
                y: 0.,
                ..semantic.bounds
            },
            scale,
        ));
        let origin = version.base.origin;
        node.set_transform(accesskit::Affine::translate((
            origin[0] * f64::from(scale),
            origin[1] * f64::from(scale),
        )));
        describe(&mut node, semantic);
        let [labelled_by, controls, active_descendant] = version
            .relationships
            .map(|target| target.map(|id| self.ids[&id]));
        if let Some(label) = labelled_by {
            node.set_labelled_by(vec![label]);
        }
        if let Some(target) = controls {
            node.set_controls(vec![target]);
        }
        if let Some(target) = active_descendant {
            node.set_active_descendant(target);
        }
        node.set_children(
            pass.ui
                .semantic_children(semantic.id)
                .filter_map(|id| self.published(id))
                .collect::<Vec<_>>(),
        );
        set_state_and_actions(&mut node, semantic);
        set_numeric_range(&mut node, semantic);
        if version.base.clipped {
            node.add_action(Action::ScrollIntoView);
        }
        set_scrolling(&mut node, semantic, scale);
        self.publish_lines(pass, &mut node, semantic, version.text.as_ref());
        if let Some(value) = semantic.value {
            self.publish_value(pass, &mut node, semantic, value);
        }
        if semantic.links > 0 {
            self.publish_links(pass, &mut node, semantic);
        }
        node
    }
    /// Publishes the lines of an [`AccessibleText`] as the node's first children, and
    /// forgets the text runs that the element no longer has.
    fn publish_lines(
        &mut self,
        pass: &mut Pass<'_>,
        node: &mut Node,
        semantic: &SemanticNode<'_>,
        version: Option<&TextVersion>,
    ) {
        let element = semantic.id;
        if !has_runs(semantic) {
            self.runs.remove(&element);
        }
        let old_lines = self.line_runs.remove(&element);
        if let Some(text) = pass.ui.accessible_text(element)
            && let Some(version) = version
        {
            let mut lines = self.encode_lines(old_lines, text, version);
            for (run, line) in lines.runs.iter_mut().zip(lines.lines.clone()) {
                place_run(run, text.line_geometry(line), pass.scale);
            }
            let mut children: Vec<_> = lines.runs.iter().map(|r| r.id).collect();
            children.extend_from_slice(node.children());
            node.set_children(children);
            publish_runs(&mut self.nodes, &mut pass.changed, &lines.runs);
            if let Some(selection) = version.selection.and_then(|s| lines.selection(s)) {
                node.set_text_selection(selection);
            }
            if semantic.activatable {
                node.add_action(Action::SetTextSelection);
            }
            self.line_runs.insert(element, lines);
        }
    }
    /// Publishes a value as text runs where native selection needs them, and otherwise
    /// on the node.
    fn publish_value(
        &mut self,
        pass: &mut Pass<'_>,
        node: &mut Node,
        semantic: &SemanticNode<'_>,
        value: &str,
    ) {
        if !has_runs(semantic) {
            node.set_value(value);
            return;
        }
        self.refresh_runs(semantic, value);
        let Some(run) = self.runs.get(&semantic.id) else {
            node.set_value(value);
            return;
        };
        node.set_children(run.runs.iter().map(|r| r.id).collect::<Vec<_>>());
        publish_runs(&mut self.nodes, &mut pass.changed, &run.runs);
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
    }
    /// Encodes the value's runs if its text changed. A value that runs cannot express
    /// is remembered by its revision and gets none.
    fn refresh_runs(&mut self, semantic: &SemanticNode<'_>, value: &str) {
        let stale = self
            .runs
            .get(&semantic.id)
            .is_none_or(|run| run.revision != semantic.text_revision)
            && self.value_only_revisions.get(&semantic.id) != Some(&semantic.text_revision);
        if !stale {
            return;
        }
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
    /// Publishes a node per link. Link children follow any text runs; their bounds are
    /// relative to the element's node, whose transform positions them.
    fn publish_links(&mut self, pass: &mut Pass<'_>, node: &mut Node, semantic: &SemanticNode<'_>) {
        let mut children = node.children().to_vec();
        for link in pass.ui.semantic_links(semantic.id) {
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
                pass.scale,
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
                pass.focused_link = Some(link_id);
            }
            publish(&mut self.nodes, &mut pass.changed, link_id, link_node);
            children.push(link_id);
        }
        node.set_children(children);
    }
    /// Assigns identities to the elements to publish and forgets the others.
    fn track(&mut self, ui: &Ui, order: &[ElementId]) {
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
        self.line_runs.retain(|id, _| ui.contains_element(*id));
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
    fn children_current(&self, ui: &Ui, element: ElementId) -> bool {
        self.runs.contains_key(&element)
            || self.nodes.get(&self.ids[&element]).is_some_and(|old| {
                let lines = self.line_runs.get(&element).map_or(0, |l| l.runs.len());
                old.children()
                    .iter()
                    .copied()
                    .skip(lines)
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
                if let Some(lines) = self.line_runs.get(&target) {
                    return Some(SemanticAction::SetLineSelection {
                        target,
                        text_revision: lines.revision,
                        anchor: lines.line_position(selection.anchor)?,
                        focus: lines.line_position(selection.focus)?,
                    });
                }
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
/// When a tree has to be updated.
#[cfg(all(feature = "web", target_arch = "wasm32"))]
pub(crate) enum Due {
    /// Nothing has changed.
    Never,
    Later,
    /// The focused text has changed.
    Text,
    /// The focus has changed, or text has become a secret.
    Now,
}
/// Identity of the window's node.
pub(crate) const ROOT: NodeId = NodeId(0);
/// What one update compares nodes against, and what it has to publish.
struct Pass<'a> {
    ui: &'a Ui,
    scale: f32,
    /// Whether these are the same as in the last update.
    same_scale: bool,
    same_modal: bool,
    same_elements: bool,
    /// Revisions that link bounds depend on.
    link_geometry: [u64; 2],
    changed: Vec<(NodeId, Node)>,
    focused_link: Option<NodeId>,
}
/// Copies the properties an element describes itself with.
fn describe(node: &mut Node, semantic: &SemanticNode<'_>) {
    if let Some(index) = semantic.row_index {
        node.set_row_index(index);
    }
    if let Some(index) = semantic.column_index {
        node.set_column_index(index);
    }
    if let Some(count) = semantic.row_count {
        node.set_row_count(count);
    }
    if let Some(count) = semantic.column_count {
        node.set_column_count(count);
    }
    if let Some(direction) = semantic.sort_direction {
        node.set_sort_direction(match direction {
            crate::SortDirection::Ascending => accesskit::SortDirection::Ascending,
            crate::SortDirection::Descending => accesskit::SortDirection::Descending,
        });
    }
    if let Some(size) = semantic.set_size {
        node.set_size_of_set(size);
    }
    if let Some(index) = semantic.position_in_set {
        node.set_position_in_set(index);
    }
    if let Some(label) = semantic.label {
        node.set_label(label);
    }
    if let Some(description) = semantic.description {
        node.set_description(description);
    }
    if let Some(shortcut) = semantic.keyboard_shortcut {
        node.set_keyboard_shortcut(shortcut);
    }
    if let Some(placeholder) = semantic.placeholder {
        node.set_placeholder(placeholder);
    }
    if let Some(priority) = semantic.live {
        node.set_live(match priority {
            crate::LivePoliteness::Polite => accesskit::Live::Polite,
            crate::LivePoliteness::Assertive => accesskit::Live::Assertive,
        });
        node.set_live_atomic();
    }
    if let Some(axis) = semantic.orientation {
        node.set_orientation(orientation(axis));
    }
    if let Some(level) = semantic.level {
        node.set_level(level);
    } else if semantic.role == SemanticRole::Heading {
        node.set_level(1);
    }
}
/// Sets the interaction state, and the actions that need no other property.
fn set_state_and_actions(node: &mut Node, semantic: &SemanticNode<'_>) {
    if semantic.modal {
        node.set_modal();
    }
    if let Some(selected) = semantic.selected {
        node.set_selected(selected);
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
    if semantic.activatable {
        match semantic.expanded {
            Some(true) => node.add_action(Action::Collapse),
            Some(false) => node.add_action(Action::Expand),
            None => {}
        }
        node.add_action(Action::Click);
    }
    if semantic.editable {
        node.add_action(Action::SetValue);
    }
}
/// Sets a described numeric value, then the range of a slider, scrollbar or splitter,
/// which takes precedence.
fn set_numeric_range(node: &mut Node, semantic: &SemanticNode<'_>) {
    let mut adjustable = false;
    if let Some(numeric) = semantic.numeric_value {
        node.set_numeric_value(f64::from(numeric.value));
        node.set_min_numeric_value(f64::from(numeric.min));
        node.set_max_numeric_value(f64::from(numeric.max));
        if let Some(step) = numeric.step {
            node.set_numeric_value_step(f64::from(step));
        }
        adjustable = semantic.adjustable;
    }
    if let Some(range) = semantic.range {
        node.set_numeric_value(f64::from(range.value));
        node.set_min_numeric_value(f64::from(range.min));
        node.set_max_numeric_value(f64::from(range.max));
        node.set_numeric_value_step(f64::from(range.step));
        // A splitter's range runs across its line.
        node.set_orientation(orientation(match (semantic.role, range.axis) {
            (SemanticRole::Splitter, crate::Axis::Horizontal) => crate::Axis::Vertical,
            (SemanticRole::Splitter, crate::Axis::Vertical) => crate::Axis::Horizontal,
            (_, axis) => axis,
        }));
        if range.read_only {
            node.set_read_only();
        } else {
            adjustable = true;
        }
    }
    if adjustable {
        node.add_action(Action::SetValue);
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
    }
}
fn orientation(axis: crate::Axis) -> accesskit::Orientation {
    match axis {
        crate::Axis::Horizontal => accesskit::Orientation::Horizontal,
        crate::Axis::Vertical => accesskit::Orientation::Vertical,
    }
}
/// Sets the offset, limits and actions of each axis that can scroll.
fn set_scrolling(node: &mut Node, semantic: &SemanticNode<'_>, scale: f32) {
    let limits = |axis: usize| {
        (semantic.scroll_range[axis] > 0.).then(|| {
            let offset = f64::from(semantic.scroll_offset[axis]) * f64::from(scale);
            let max = f64::from(semantic.scroll_range[axis]) * f64::from(scale);
            (offset, max)
        })
    };
    if let Some((offset, max)) = limits(0) {
        node.add_action(Action::SetScrollOffset);
        node.set_scroll_x(offset);
        node.set_scroll_x_min(0.);
        node.set_scroll_x_max(max);
        node.add_action(Action::ScrollLeft);
        node.add_action(Action::ScrollRight);
    }
    if let Some((offset, max)) = limits(1) {
        node.add_action(Action::SetScrollOffset);
        node.set_scroll_y(offset);
        node.set_scroll_y_min(0.);
        node.set_scroll_y_max(max);
        node.add_action(Action::ScrollUp);
        node.add_action(Action::ScrollDown);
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
/// Stores text runs and queues the ones that are not published yet.
fn publish_runs(
    nodes: &mut IdMap<NodeId, Arc<Node>>,
    changed: &mut Vec<(NodeId, Node)>,
    runs: &[Run],
) {
    for run in runs {
        let old = nodes.get(&run.id);
        if old.is_none_or(|old| !Arc::ptr_eq(old, &run.node)) {
            changed.push((run.id, run.node.as_ref().clone()));
            nodes.insert(run.id, run.node.clone());
        }
    }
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
