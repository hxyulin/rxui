//! What an element is, from its kind, its state and what the application wrote.
use super::{Access, AccessibilityItem, Checked, Live, Role, meaning::Facts, tree::text_id};
use crate::text_line::DocumentLine;
use crate::{
    input::On,
    tree::{Kind, NONE},
    window::Window,
};
use accesskit::{Action, Affine, Node, NodeId, Rect, Role as Native, TextDirection, Toggled};
use std::{borrow::Cow, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

fn rect(at: [f32; 2], size: [f32; 2]) -> Rect {
    let [x, y, width, height] = [at[0], at[1], size[0], size[1]].map(f64::from);
    Rect::new(x, y, x + width, y + height)
}
/// The paragraphs of a text with their line breaks.
pub(super) fn paragraphs(text: &str, is_area: bool) -> impl Iterator<Item = Range<usize>> {
    let mut start = 0;
    text.split_inclusive(move |c| is_area && c == '\n')
        .map(Some)
        .chain([None])
        .filter_map(move |part| match part {
            Some(part) => {
                start += part.len();
                Some(start - part.len()..start)
            }
            None => {
                let has_empty_end = text.is_empty() || is_area && text.ends_with('\n');
                has_empty_end.then_some(text.len()..text.len())
            }
        })
}
/// Where the characters of a text start, and its end.
pub(super) fn starts(text: &str) -> Vec<usize> {
    let starts = text.grapheme_indices(true).map(|(at, _)| at);
    starts.chain([text.len()]).collect()
}

struct Run<'a> {
    key: usize,
    start: usize,
    text: Cow<'a, str>,
    drawn: Option<&'a DocumentLine>,
}

// The same source and offsets must be used when producing and resolving IDs.
fn document_runs<'a>(
    lines: &'a [DocumentLine],
    document: Option<&'a str>,
) -> impl Iterator<Item = Run<'a>> {
    let drawn = lines.iter().enumerate().map(move |(n, line)| {
        let mut text = Cow::Borrowed(line.line.text());
        if lines.get(n + 1).is_some_and(|next| next.start > line.end()) {
            text.to_mut().push('\n');
        }
        Run {
            key: line.start,
            start: line.start,
            text,
            drawn: Some(line),
        }
    });
    let all = document.into_iter().flat_map(move |doc| {
        // Use the paragraph index so typing near the beginning does not
        // change the ID of every later paragraph when byte offsets shift.
        paragraphs(doc, true).enumerate().map(move |(key, range)| {
            let start = range.start;
            let index = lines.partition_point(|line| line.start < start);
            let text = &doc[range];
            let shown = text.strip_suffix('\n').unwrap_or(text);
            let drawn = lines.get(index).filter(|line| {
                shown.get(line.start - start..line.end() - start) == Some(line.line.text())
            });
            Run {
                key,
                start,
                text: Cow::Borrowed(text),
                drawn,
            }
        })
    });
    all.chain(drawn.take(if document.is_some() { 0 } else { lines.len() }))
}
// The adapter for macOS gives a heading a role that the system does not know, and a scroll area the
// one for unknown elements. These two arrive as a heading and as a group.
const HEADING: Native = match cfg!(target_os = "macos") {
    true => Native::DocSubtitle,
    false => Native::Heading,
};
const SCROLL_AREA: Native = match cfg!(target_os = "macos") {
    true => Native::Section,
    false => Native::ScrollView,
};
fn native(role: Role) -> Native {
    match role {
        Role::Container => Native::GenericContainer,
        Role::Group | Role::Popup => Native::Group,
        Role::Form => Native::Form,
        Role::Heading => HEADING,
        Role::Label => Native::Label,
        Role::Link => Native::Link,
        Role::Image => Native::Image,
        Role::Video => Native::Video,
        Role::Canvas => Native::Canvas,
        Role::ScrollArea => SCROLL_AREA,
        Role::Button => Native::Button,
        Role::CheckBox => Native::CheckBox,
        Role::Switch => Native::Switch,
        Role::RadioButton => Native::RadioButton,
        Role::RadioGroup => Native::RadioGroup,
        Role::Slider => Native::Slider,
        Role::Splitter => Native::Splitter,
        Role::Progress => Native::ProgressIndicator,
        Role::TextInput => Native::TextInput,
        Role::TextArea => Native::MultilineTextInput,
        Role::PasswordInput => Native::PasswordInput,
        Role::ComboBox => Native::EditableComboBox,
        Role::List => Native::List,
        Role::ListItem => Native::ListItem,
        Role::ListBox => Native::ListBox,
        Role::Option => Native::ListBoxOption,
        Role::Tree => Native::Tree,
        Role::TreeItem => Native::TreeItem,
        Role::Table => Native::Table,
        Role::TableRow => Native::Row,
        Role::TableCell => Native::Cell,
        Role::ColumnHeader => Native::ColumnHeader,
        Role::TabList => Native::TabList,
        Role::Tab => Native::Tab,
        Role::TabPanel => Native::TabPanel,
        Role::Toolbar => Native::Toolbar,
        Role::MenuBar => Native::MenuBar,
        Role::Menu => Native::Menu,
        Role::MenuItem => Native::MenuItem,
        Role::Dialog => Native::Dialog,
        Role::Status => Native::Status,
        Role::Alert => Native::Alert,
    }
}

impl Window {
    /// The list of a row of `ui.list`, and the place of the row in it.
    fn list_row(&self, e: u32) -> Option<(u32, usize)> {
        let list = self.list_around(e)?;
        let record = self.tree.record(e)?;
        let each = self.tree.each(list)?;
        let at = each.order.iter().position(|r| *r == record)?;
        Some((list, each.places().nth(at)?))
    }
    /// Whether the user has to finish the popup first.
    pub(super) fn is_modal(&self, popup: u32) -> bool {
        let is_marked = |e: u32| self.access_of(e).is_some_and(|a| a.is_modal);
        let first = self.tree.first_child(popup);
        self.tree.heads[popup as usize].kind == Kind::Dialog
            || is_marked(popup)
            || first != NONE && is_marked(first)
    }
    /// Whether a dialog above hides the content, or a popup.
    fn is_below_dialog(&self, e: u32) -> bool {
        let (root, layer) = (self.tree.root, self.tree.layer);
        let mut popup = match e {
            _ if e == root => self.tree.links[layer as usize].first,
            _ if self.tree.links[e as usize].parent == layer => self.tree.links[e as usize].next,
            _ => return false,
        };
        while popup != NONE {
            if self.is_modal(popup) {
                return true;
            }
            popup = self.tree.links[popup as usize].next;
        }
        false
    }
    /// Whether a dialog hides an element, wherever that is.
    pub(super) fn is_behind_dialog(&self, e: u32) -> bool {
        let top = self.tree.popup_around(e).unwrap_or(self.tree.root);
        self.is_below_dialog(top)
    }
    /// Describes an element without its children and relations.
    pub(super) fn element_node(&self, e: u32, facts: &Facts) -> Node {
        let i = e as usize;
        let kind = self.tree.heads[i].kind;
        let access = self.access_of(e).map(AsRef::as_ref);
        let role = native(self.role(e));
        let mut node = Node::new(role);
        if matches!(
            role,
            Native::Toolbar | Native::Menu | Native::MenuBar | Native::TabList
        ) && self.tree.style(e).look.focusable & crate::style::Look::ROVING != 0
        {
            node.set_orientation(if kind == Kind::Row {
                accesskit::Orientation::Horizontal
            } else {
                accesskit::Orientation::Vertical
            });
        }
        let geometry = &self.tree.geometry[i];
        node.set_bounds(rect([0.; 2], geometry.size));
        if e == self.tree.root || e == self.tree.layer {
            // All places inside are in logical pixels.
            node.set_transform(Affine::scale(f64::from(self.tree.scene.scale_factor)));
        } else {
            let by = self.tree.style(e).look.translate;
            let at = [0, 1].map(|a| f64::from(geometry.place[a] + by[a]));
            if at != [0.; 2] {
                node.set_transform(Affine::translate((at[0], at[1])));
            }
        }
        if self.is_below_dialog(e) {
            node.set_hidden();
        }
        // Other elements that clip do not move what is in them. See `mark_reachable`.
        if kind.scrolls() {
            node.set_clips_children();
        }
        if kind == Kind::Dialog {
            node.set_modal();
        }
        self.set_name(e, &mut node, facts);
        self.set_state(e, &mut node, access, facts);
        self.set_scrolling(e, &mut node);
        if let Some((_, place)) = self.list_row(e) {
            node.set_position_in_set(place);
            if role == Native::Row {
                node.set_row_index(place);
            }
        }
        if kind == Kind::List {
            let count = self.tree.extra(e).map_or(0, |x| x.rows as usize);
            node.set_size_of_set(count);
            if role == Native::Table {
                node.set_row_count(count);
            }
        }
        node
    }
    fn set_name(&self, e: u32, node: &mut Node, facts: &Facts) {
        let own = match self.tree.heads[e as usize].kind {
            Kind::Label | Kind::Button => Some(self.tree.texts[e as usize].as_str()),
            _ => None,
        };
        if let Some(name) = facts.label.as_deref().or(own) {
            match node.role() {
                Native::Label => node.set_value(name),
                _ => node.set_label(name),
            }
        }
        if let Some(description) = &facts.description {
            node.set_description(description.as_str());
        }
        if let Some(value) = &facts.value {
            node.set_value(value.as_str());
        }
    }
    fn set_state(&self, e: u32, node: &mut Node, access: Option<&Access>, facts: &Facts) {
        let can_click = self.can_click(e);
        let takes_focus = self.tree.takes_focus(e);
        let is_disabled = (can_click || takes_focus || self.tree.style(e).look.disabled != 0)
            && self.tree.is_disabled(e);
        if is_disabled && self.tree.looks_disabled(e) {
            node.set_disabled();
        }
        let popup = || self.has_open_popup(e).filter(|_| can_click || takes_focus);
        let expanded = facts.expanded.or_else(popup);
        if let Some(checked) = facts.checked {
            node.set_toggled(match checked {
                Checked::No => Toggled::False,
                Checked::Yes => Toggled::True,
                Checked::Mixed => Toggled::Mixed,
            });
        }
        if self.choice_of(e).is_some_and(|c| c.is_many())
            && self.tree.heads[e as usize].kind == Kind::List
        {
            node.set_multiselectable();
        }
        if let Some(selected) = facts.selected {
            node.set_selected(selected);
        }
        if let Some(number) = facts.number {
            node.set_numeric_value(number);
        }
        if facts.is_invalid {
            node.set_invalid(accesskit::Invalid::True);
        }
        if facts.is_hidden {
            node.set_hidden();
        }
        if let Some(is_open) = expanded {
            node.set_expanded(is_open);
        }
        if node.role() != Native::GenericContainer {
            node.add_action(Action::ScrollIntoView);
        }
        if !is_disabled {
            if takes_focus {
                node.add_action(Action::Focus);
            }
            if can_click {
                node.add_action(Action::Click);
            }
            match expanded.filter(|_| can_click || self.hears(e, On::Expand)) {
                Some(true) => node.add_action(Action::Collapse),
                Some(false) => node.add_action(Action::Expand),
                None => {}
            }
        }
        if let Some(level) = facts.level {
            node.set_level(level as usize);
        }
        let Some(access) = access else {
            return;
        };
        match (access.level, node.role()) {
            (Some(level), _) => node.set_level(level as usize),
            (None, HEADING) => node.set_level(1),
            _ => {}
        }
        if cfg!(target_os = "macos") && node.role() == HEADING {
            // The system reads the level there.
            node.set_numeric_value(f64::from(access.level.unwrap_or(1)));
        }
        if let Some(live) = access.live {
            node.set_live(match live {
                Live::Polite => accesskit::Live::Polite,
                Live::Assertive => accesskit::Live::Assertive,
            });
            node.set_live_atomic();
        }
        if access.is_modal {
            node.set_modal();
        }
        if let Some([least, most, step]) = access.range {
            node.set_min_numeric_value(least);
            node.set_max_numeric_value(most);
            node.set_numeric_value_step(step);
            if access.change.is_some() && !is_disabled {
                node.add_action(Action::SetValue);
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
            }
        }
    }
    fn set_scrolling(&self, e: u32, node: &mut Node) {
        if !self.tree.heads[e as usize].kind.scrolls() {
            return;
        }
        let (range, scroll) = (self.tree.most_scroll(e), self.tree.offset(e));
        if range[0] > 0. {
            node.set_scroll_x(scroll[0]);
            node.set_scroll_x_min(0.);
            node.set_scroll_x_max(range[0]);
            node.add_action(Action::ScrollLeft);
            node.add_action(Action::ScrollRight);
        }
        if range[1] > 0. {
            node.set_scroll_y(scroll[1]);
            node.set_scroll_y_min(0.);
            node.set_scroll_y_max(range[1]);
            node.add_action(Action::ScrollUp);
            node.add_action(Action::ScrollDown);
        }
        if range != [0.; 2] {
            node.add_action(Action::SetScrollOffset);
        }
    }
    /// Describes the text of an input, one run for each paragraph, and sets what the input itself
    /// has to say about it.
    pub(super) fn text_runs(&self, e: u32, node: &mut Node, birth: u32) -> Vec<(NodeId, Node)> {
        let Some(input) = self.tree.input(e) else {
            return Vec::new();
        };
        let (text, selection, lines) = input.for_access(self.tree.texts[e as usize].as_str());
        if input.spec.is_read_only() {
            node.set_read_only();
        }
        let placeholder = &input.spec.placeholder;
        if !placeholder.is_empty() {
            node.set_placeholder(placeholder.as_str());
        }
        let can_edit = !self.tree.is_disabled(e);
        if can_edit && !input.spec.is_read_only() {
            node.add_action(Action::SetValue);
        }
        let layout = &self.tree.style(e).layout;
        let (scroll, top) = match input.spec.area {
            Some(_) => ([0., input.scroll], layout.padding[1]),
            // One line is in the middle.
            None => {
                let height = self.tree.geometry[e as usize].size[1];
                ([input.scroll, 0.], (height - layout.line()) / 2.)
            }
        };
        let mut runs = Vec::new();
        let mut ends = [None; 2];
        for (index, part) in paragraphs(&text, input.spec.area.is_some()).enumerate() {
            let first = part.start;
            let part = &text[part];
            let starts = starts(part);
            let lengths: Option<Vec<u8>> = (starts.windows(2))
                .map(|pair| u8::try_from(pair[1] - pair[0]).ok())
                .collect();
            let Some(lengths) = lengths else {
                // AccessKit cannot express such a long character, so there is only the whole text.
                node.set_value(&*text);
                return Vec::new();
            };
            let id = text_id(birth, index, part);
            let mut run = Node::new(Native::TextRun);
            run.set_value(part);
            run.set_character_lengths(lengths);
            let (line, count) = lines.place_of(first).unwrap_or((index, 1));
            let at = [
                layout.input_padding()[0] - scroll[0],
                top - scroll[1] + line as f32 * layout.line(),
            ];
            let height = count as f32 * layout.line();
            // The place of a line break is the end of the line.
            let carets = lines.only_line(first).map_or(&[][..], |line| &line.carets);
            let shown = part.strip_suffix('\n').map_or(part.len(), str::len);
            let places = starts.iter().filter(|at| **at <= shown);
            let is_known = carets.iter().map(|c| c.at).eq(places.copied())
                && carets.windows(2).all(|pair| pair[0].x <= pair[1].x);
            let width = carets.last().map_or(0., |c| c.x);
            run.set_bounds(rect(at, [width, height]));
            if is_known {
                run.set_text_direction(TextDirection::LeftToRight);
                let count = starts.len() - 1;
                let x = |n: usize| carets[n.min(carets.len() - 1)].x;
                run.set_character_positions((0..count).map(x).collect::<Vec<_>>());
                run.set_character_widths((0..count).map(|n| x(n + 1) - x(n)).collect::<Vec<_>>());
            }
            for (end, at) in ends.iter_mut().zip(selection) {
                if end.is_none() && at <= first + shown {
                    *end = Some(accesskit::TextPosition {
                        node: id,
                        character_index: starts.partition_point(|s| first + s <= at).max(1) - 1,
                    });
                }
            }
            runs.push((id, run));
        }
        if let [Some(anchor), Some(focus)] = ends {
            node.set_text_selection(accesskit::TextSelection { anchor, focus });
            if can_edit {
                node.add_action(Action::SetTextSelection);
            }
        }
        runs
    }
    /// Describes the lines that the canvas of a target shows, one run for each, and the selection
    /// in them.
    #[cold]
    #[inline(never)]
    pub(super) fn target_runs(
        &self,
        e: u32,
        node: &mut Node,
        birth: u32,
        tree: &super::tree::AccessTree,
        updated: &mut Vec<(NodeId, Node)>,
    ) -> Vec<NodeId> {
        let lines = self.tree.shown_lines(e);
        let Some(state) = self.tree.target_state(e) else {
            return Vec::new();
        };
        let document = self
            .tree
            .text_target(e)
            .and_then(|target| target.document());
        let mut runs = Vec::new();
        let mut ids = rustc_hash::FxHashSet::default();
        let mut found = [None; 2];
        let (first, last) = match &document {
            Some(text) => (0, text.len()),
            None => match (lines.first(), lines.last()) {
                (Some(first), Some(last)) => (first.start, last.end()),
                _ => return runs,
            },
        };
        let ends = [state.anchor.clamp(first, last), state.caret];
        for Run {
            key,
            start,
            text,
            drawn,
        } in document_runs(&lines, document.as_deref())
        {
            let id = text_id(birth, key, &text);
            if !ids.insert(id) {
                continue;
            }
            // An unmeasured paragraph has no geometry. Its ID already
            // includes its exact text. Only the selection needs offsets.
            if drawn.is_none()
                && !ends
                    .iter()
                    .any(|at| (start..=start + text.len()).contains(at))
                && tree
                    .node(id)
                    .is_some_and(|old| old.role() == Native::TextRun && old.bounds().is_none())
            {
                runs.push(id);
                continue;
            }
            let starts = starts(&text);
            let lengths = starts
                .windows(2)
                .map(|pair| u8::try_from(pair[1] - pair[0]));
            let Ok(lengths) = lengths.collect::<Result<Vec<u8>, _>>() else {
                // AccessKit cannot express such a long character.
                continue;
            };
            let mut run = Node::new(Native::TextRun);
            run.set_character_lengths(lengths);
            if let Some(line) = drawn {
                let [x, y, width, height] = line.rect(&(line.start..line.end()));
                run.set_bounds(rect([x, y], [width, height]));
                // A horizontal window can omit either end. Collapse the missing
                // characters onto its edges and preserve the visible glyph positions.
                let carets = line.line.carets();
                let first = starts.partition_point(|at| start + at < line.start);
                let shown = starts[first..]
                    .iter()
                    .take_while(|at| start + **at <= line.end());
                let is_known = !carets.is_empty()
                    && carets
                        .iter()
                        .map(|c| line.start + c.at)
                        .eq(shown.map(|at| start + at))
                    && carets.windows(2).all(|pair| pair[0].x <= pair[1].x);
                if is_known {
                    let x = |n: usize| {
                        carets[n.saturating_sub(first).min(carets.len() - 1)].x * line.scale
                    };
                    let count = starts.len() - 1;
                    run.set_text_direction(TextDirection::LeftToRight);
                    run.set_character_positions((0..count).map(x).collect::<Vec<_>>());
                    run.set_character_widths(
                        (0..count).map(|n| x(n + 1) - x(n)).collect::<Vec<_>>(),
                    );
                }
            }
            for (end, at) in found.iter_mut().zip(ends) {
                if (start..=start + text.len()).contains(&at) {
                    let inside = starts.partition_point(|s| start + s <= at);
                    *end = Some(accesskit::TextPosition {
                        node: id,
                        character_index: inside.max(1) - 1,
                    });
                }
            }
            run.set_value(text.into_owned());
            runs.push(id);
            updated.push((id, run));
        }
        if let [Some(anchor), Some(focus)] = found {
            node.set_text_selection(accesskit::TextSelection { anchor, focus });
        }
        if !self.tree.is_disabled(e) {
            node.add_action(Action::SetTextSelection);
        }
        runs
    }
    /// Resolve both ends from one snapshot, even when a line is offscreen.
    pub(super) fn target_selection(
        &self,
        e: u32,
        selection: &accesskit::TextSelection,
    ) -> Option<[usize; 2]> {
        let birth = self.tree.heads[e as usize].birth;
        let document = self.tree.text_target(e)?.document();
        let lines = self.tree.shown_lines(e);
        let mut found = [None; 2];
        for run in document_runs(&lines, document.as_deref()) {
            let id = text_id(birth, run.key, &run.text);
            for (at, end) in found.iter_mut().zip([selection.anchor, selection.focus]) {
                if id == end.node {
                    let position = run.start + starts(&run.text).get(end.character_index)?;
                    *at = Some(self.tree.to_document(e, position));
                }
            }
            if let [Some(anchor), Some(caret)] = found {
                return Some([anchor, caret]);
            }
        }
        None
    }
    pub(super) fn item_node(&self, e: u32, item: &AccessibilityItem) -> Node {
        let mut node = Node::new(native(item.role));
        let [x, y, width, height] = item.rect;
        node.set_bounds(rect([x, y], [width, height]));
        node.set_label(item.label.as_str());
        if !item.value.is_empty() {
            node.set_value(item.value.as_str());
        }
        if let Some(selected) = item.selected {
            node.set_selected(selected);
        }
        node.add_action(Action::ScrollIntoView);
        if item.can_press && !self.tree.is_disabled(e) {
            node.add_action(Action::Click);
        }
        node
    }

    /// Whether an element has relations.
    pub(super) fn is_related(&self, e: u32) -> bool {
        let kind = self.tree.heads[e as usize].kind;
        matches!(kind, Kind::Input | Kind::List) || self.list_around(e).is_some() || self.is_far(e)
    }
    /// Whether the relations of an element can change without a change next to it.
    pub(super) fn is_far(&self, e: u32) -> bool {
        let access = self.access_of(e);
        matches!(self.tree.heads[e as usize].kind, Kind::Popup | Kind::Dialog)
            || self.has_open_popup(e).is_some()
            || access.is_some_and(|a| a.labelled_by.is_some() || a.controls.is_some())
            || self.is_pressed_area(e)
            || self.popup_with(e).is_some()
    }
}
