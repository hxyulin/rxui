//! What an element is, from its kind, its state and what the application wrote.
use super::{
    Access, Checked, Fact, Item, Live, Role,
    tree::{Facts, text_id},
};
use crate::{
    input::On,
    refs::ElementRef,
    tree::{Kind, LAYER, NONE, ROOT, What},
    window::Window,
};
use accesskit::{Action, Affine, Node, NodeId, Rect, Role as Native, TextDirection, Toggled};
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

fn rect(at: [f32; 2], size: [f32; 2]) -> Rect {
    let [x, y, width, height] = [at[0], at[1], size[0], size[1]].map(f64::from);
    Rect::new(x, y, x + width, y + height)
}
/// Where the characters of a text start, and its end.
pub(super) fn starts(text: &str) -> Vec<usize> {
    let starts = text.grapheme_indices(true).map(|(at, _)| at);
    starts.chain([text.len()]).collect()
}
fn native(role: Role) -> Native {
    match role {
        Role::Group => Native::Group,
        Role::Form => Native::Form,
        Role::Heading => Native::Heading,
        Role::Label => Native::Label,
        Role::Image => Native::Image,
        Role::Button => Native::Button,
        Role::CheckBox => Native::CheckBox,
        Role::Switch => Native::Switch,
        Role::RadioButton => Native::RadioButton,
        Role::RadioGroup => Native::RadioGroup,
        Role::Slider => Native::Slider,
        Role::Splitter => Native::Splitter,
        Role::Progress => Native::ProgressIndicator,
        Role::TextInput => Native::TextInput,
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
        Role::Menu => Native::Menu,
        Role::MenuItem => Native::MenuItem,
        Role::Dialog => Native::Dialog,
        Role::Status => Native::Status,
        Role::Alert => Native::Alert,
    }
}

impl Window {
    /// What the application wrote for an element.
    pub(super) fn access_of(&self, e: u32) -> Option<&Rc<Access>> {
        if let Some(access) = self.tree.access.written.get(&e) {
            return Some(access);
        }
        let (list, _, part) = self.tree.row_of(e)?;
        self.tree.each(list)?.nodes[part as usize].access.as_ref()
    }
    /// The list of a row of `ui.list`, and the place of the row in it.
    pub(super) fn list_row(&self, e: u32) -> Option<(u32, usize)> {
        let list = self.tree.links[e as usize].parent;
        if list == NONE || self.tree.heads[list as usize].kind != Kind::List {
            return None;
        }
        let record = self.tree.record(e)?;
        let each = self.tree.each(list)?;
        let at = each.order.iter().position(|r| *r == record)?;
        Some((list, each.places().nth(at)?))
    }
    pub(super) fn hears_click(&self, e: u32) -> bool {
        let extra = self.tree.extra(e);
        extra.is_some_and(|x| x.listeners.iter().any(|l| l.on == On::Click))
            || self.tree.row_of(e).is_some_and(|(list, _, part)| {
                let mut listeners = self.tree.each(list).into_iter().flat_map(|x| &x.listeners);
                listeners.any(|l| l.0 == part && l.1.on == On::Click)
            })
    }
    /// Whether an element is more than decoration.
    pub(super) fn is_shown(&self, e: u32) -> bool {
        match self.tree.heads[e as usize].kind {
            Kind::Row | Kind::Column | Kind::Stack | Kind::Spacer | Kind::Video | Kind::Sized => {
                self.tree.first_child(e) != NONE
                    || self.access_of(e).is_some()
                    || self.hears_click(e)
                    || self.tree.takes_focus(e)
            }
            _ => true,
        }
    }
    /// The group that holds the popup next to an element, open or not. This is the other
    /// direction of [`crate::tree::Tree::anchor`].
    fn holder_at(&self, e: u32) -> Option<u32> {
        let inside = self.tree.links[e as usize].first;
        self.holder_from(inside).or_else(|| {
            let next = self.after_group(e);
            self.holder_from(next)
        })
    }
    /// What follows, also after the end of the groups around it.
    fn after_group(&self, mut e: u32) -> u32 {
        loop {
            let link = &self.tree.links[e as usize];
            let parent = link.parent;
            if link.next != NONE || parent == NONE {
                return link.next;
            }
            if self.tree.heads[parent as usize].kind != Kind::Group {
                return NONE;
            }
            e = parent;
        }
    }
    fn holder_from(&self, mut at: u32) -> Option<u32> {
        while at != NONE && self.tree.heads[at as usize].kind == Kind::Group {
            let scope = self.tree.extra(at).and_then(|x| x.scope.as_ref());
            if scope.is_some_and(|scope| matches!(scope.what, What::Popup(_))) {
                return Some(at);
            }
            at = match self.tree.links[at as usize].first {
                NONE => self.after_group(at),
                first => first,
            };
        }
        None
    }
    /// Whether the popup next to an element is open. None if there is no popup.
    fn has_open_popup(&self, e: u32) -> Option<bool> {
        self.holder_at(e).map(|h| self.tree.popup_of(h).is_some())
    }
    /// Whether a dialog above hides the content, or a popup.
    fn is_below_dialog(&self, e: u32) -> bool {
        let mut popup = match e {
            ROOT => self.tree.links[LAYER as usize].first,
            _ if self.tree.links[e as usize].parent == LAYER => self.tree.links[e as usize].next,
            _ => return false,
        };
        while popup != NONE {
            let first = self.tree.first_child(popup);
            if first != NONE && self.access_of(first).is_some_and(|a| a.is_modal) {
                return true;
            }
            popup = self.tree.links[popup as usize].next;
        }
        false
    }
    fn role(&self, e: u32, access: Option<&Access>) -> Native {
        if let Some(role) = access.and_then(|a| a.role) {
            return native(role);
        }
        let row = self.list_row(e);
        let is_selectable = |list: u32| {
            let each = self.tree.each(list);
            let row = each.and_then(|each| each.nodes.first()?.access.as_ref());
            row.is_some_and(|access| access.is_selectable())
        };
        match self.tree.heads[e as usize].kind {
            _ if row.is_some_and(|row| is_selectable(row.0)) => Native::ListBoxOption,
            _ if row.is_some() => Native::ListItem,
            Kind::Label => Native::Label,
            Kind::Button => Native::Button,
            Kind::Input if self.has_open_popup(e).is_some() => Native::EditableComboBox,
            Kind::Input => Native::TextInput,
            Kind::Scroll => Native::ScrollView,
            Kind::List if is_selectable(e) => Native::ListBox,
            Kind::List => Native::List,
            Kind::Popup => Native::Group,
            Kind::Video if access.is_some() => Native::Video,
            _ if self.hears_click(e) => match self.tree.takes_focus(e) {
                true => Native::Button,
                // It can contain other controls, which a button would hide.
                false => Native::Group,
            },
            // A name or a state needs something that has it.
            _ if access.is_some() => Native::Group,
            _ => Native::GenericContainer,
        }
    }
    /// Describes an element without its children and relations.
    pub(super) fn element_node(&self, e: u32, facts: &Facts) -> Node {
        let i = e as usize;
        let kind = self.tree.heads[i].kind;
        let access = self.access_of(e).map(Rc::as_ref);
        let role = self.role(e, access);
        let mut node = Node::new(role);
        let geometry = &self.tree.geometry[i];
        node.set_bounds(rect([0.; 2], geometry.size));
        if e == ROOT || e == LAYER {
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
            let count = self.tree.extra(e).map_or(0, |x| x.rows[1] as usize);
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
        let can_click = self.hears_click(e) || self.tree.heads[e as usize].kind == Kind::Button;
        let takes_focus = self.tree.takes_focus(e);
        let is_disabled = (can_click || takes_focus || self.tree.style(e).look.disabled != 0)
            && self.tree.is_disabled(e);
        if is_disabled {
            node.set_disabled();
        }
        let mut expanded = self.has_open_popup(e).filter(|_| can_click || takes_focus);
        for fact in &facts.states {
            match *fact {
                Fact::Label | Fact::Description | Fact::Value => {}
                Fact::Checked(checked) => node.set_toggled(match checked {
                    Checked::No => Toggled::False,
                    Checked::Yes => Toggled::True,
                    Checked::Mixed => Toggled::Mixed,
                }),
                Fact::Selected(selected) => node.set_selected(selected),
                Fact::Expanded(is_open) => expanded = Some(is_open),
                Fact::Number(number) => node.set_numeric_value(number),
                Fact::Invalid(true) => node.set_invalid(accesskit::Invalid::True),
                Fact::Hidden(true) => node.set_hidden(),
                Fact::Invalid(false) | Fact::Hidden(false) => {}
            }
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
                match expanded {
                    Some(true) => node.add_action(Action::Collapse),
                    Some(false) => node.add_action(Action::Expand),
                    None => {}
                }
            }
        }
        let Some(access) = access else {
            return;
        };
        match (access.level, node.role()) {
            (Some(level), _) => node.set_level(level as usize),
            (None, Native::Heading) => node.set_level(1),
            _ => {}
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
        let Some(extra) = self.tree.extra(e) else {
            return;
        };
        let size = self.tree.geometry[e as usize].size;
        let range = [0, 1].map(|a| f64::from((extra.content_size[a] - size[a]).max(0.)));
        let scroll = extra.scroll.map(f64::from);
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
    /// Describes the text of an input, and sets what the input itself has to say about it.
    pub(super) fn text_run(&self, e: u32, node: &mut Node, birth: u32) -> Option<(NodeId, Node)> {
        let input = self.tree.input(e)?;
        let (text, selection, carets) = input.for_access(self.tree.texts[e as usize].as_str());
        if input.spec.is_read_only() {
            node.set_read_only();
        }
        let placeholder = &input.spec.placeholder;
        if !placeholder.is_empty() {
            node.set_placeholder(placeholder.as_str());
        }
        let can_edit = !node.is_disabled();
        if can_edit && !input.spec.is_read_only() {
            node.add_action(Action::SetValue);
        }
        let starts = starts(&text);
        let lengths: Option<Vec<u8>> = (starts.windows(2))
            .map(|pair| u8::try_from(pair[1] - pair[0]).ok())
            .collect();
        let Some(lengths) = lengths else {
            // AccessKit cannot express such a long character, so there is only the whole text.
            node.set_value(&*text);
            return None;
        };
        let id = text_id(birth, &text);
        let mut run = Node::new(Native::TextRun);
        run.set_value(&*text);
        run.set_character_lengths(lengths);
        let layout = &self.tree.style(e).layout;
        let at = [layout.padding[0] - input.scroll, layout.padding[1]];
        let is_known = carets.iter().map(|c| c.0).eq(starts.iter().copied())
            && carets.windows(2).all(|pair| pair[0].1 <= pair[1].1);
        let width = carets.last().map_or(0., |c| c.1);
        run.set_bounds(rect(at, [width, layout.line_height]));
        if is_known {
            run.set_text_direction(TextDirection::LeftToRight);
            run.set_character_positions(
                carets[..carets.len() - 1]
                    .iter()
                    .map(|c| c.1)
                    .collect::<Vec<_>>(),
            );
            let widths = carets.windows(2).map(|pair| pair[1].1 - pair[0].1);
            run.set_character_widths(widths.collect::<Vec<_>>());
        }
        {
            let [anchor, focus] = selection.map(|end| accesskit::TextPosition {
                node: id,
                character_index: starts.partition_point(|at| *at <= end) - 1,
            });
            node.set_text_selection(accesskit::TextSelection { anchor, focus });
            if can_edit {
                node.add_action(Action::SetTextSelection);
            }
        }
        Some((id, run))
    }
    pub(super) fn item_node(&self, e: u32, item: &Item) -> Node {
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

    fn referred(&self, reference: &ElementRef) -> Option<u32> {
        let (e, birth) = reference.place_in(self.id)?;
        self.tree.is_live(e, birth).then_some(e)
    }
    /// Whether an element has relations.
    pub(super) fn is_related(&self, e: u32) -> bool {
        let kind = self.tree.heads[e as usize].kind;
        matches!(kind, Kind::Input | Kind::List) || self.list_row(e).is_some() || self.is_far(e)
    }
    /// Whether the relations of an element can change without a change next to it.
    pub(super) fn is_far(&self, e: u32) -> bool {
        let access = self.access_of(e);
        self.tree.heads[e as usize].kind == Kind::Popup
            || self.has_open_popup(e).is_some()
            || access.is_some_and(|a| a.labelled_by.is_some() || a.controls.is_some())
            || self.is_pressed_area(e)
    }
    fn is_pressed_area(&self, e: u32) -> bool {
        !matches!(
            self.tree.heads[e as usize].kind,
            Kind::Label | Kind::Button | Kind::Input
        ) && self.list_row(e).is_none()
            && self.hears_click(e)
    }
    /// The elements whose text names another one. `has_name` is whether it has a name already.
    pub(super) fn labels_of(&self, e: u32, has_name: bool) -> Vec<u32> {
        let access = self.access_of(e);
        if let Some(label) = access.and_then(|a| a.labelled_by.as_ref()) {
            return self.referred(label).into_iter().collect();
        }
        if has_name {
            return Vec::new();
        }
        match self.tree.heads[e as usize].kind {
            Kind::Input => self.label_before(e).into_iter().collect(),
            Kind::Popup => {
                let popup = self.tree.popups.iter().find(|p| p.element == e);
                popup
                    .map(|p| self.tree.anchor(p.holder))
                    .into_iter()
                    .collect()
            }
            _ if self.list_row(e).is_some() || self.is_pressed_area(e) => {
                let mut labels = Vec::new();
                self.collect_labels(e, &mut labels);
                labels
            }
            _ => Vec::new(),
        }
    }
    /// The label before a field, or before the container that the field is the first in.
    fn label_before(&self, e: u32) -> Option<u32> {
        let before = |mut e: u32| loop {
            let parent = self.tree.parent(e);
            e = self.tree.anchor(e);
            if e == NONE || e == parent {
                return None;
            }
            if self.is_shown(e) {
                return Some(e);
            }
        };
        let found = before(e).or_else(|| before(self.tree.parent(e)));
        found.filter(|e| self.tree.heads[*e as usize].kind == Kind::Label)
    }
    fn collect_labels(&self, e: u32, labels: &mut Vec<u32>) {
        let mut child = self.tree.first_child(e);
        while child != NONE {
            match self.tree.heads[child as usize].kind {
                Kind::Label => labels.push(child),
                Kind::Row | Kind::Column | Kind::Stack if !self.hears_click(child) => {
                    self.collect_labels(child, labels);
                }
                _ => {}
            }
            child = self.tree.next_child(child, e);
        }
    }
    /// What an element controls: what the application says, or its open popup.
    pub(super) fn controlled(&self, e: u32) -> Option<u32> {
        let controls = self.access_of(e).and_then(|a| a.controls.as_ref());
        if let Some(e) = controls.and_then(|other| self.referred(other)) {
            return Some(e);
        }
        self.tree.popup_of(self.holder_at(e)?)
    }
}
