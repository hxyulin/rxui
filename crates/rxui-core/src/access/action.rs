//! What assistive technology asks a window to do.
use super::{
    call,
    describe::{paragraphs, starts},
    tree::{Mark, parts, text_id},
};
use crate::{
    each::Each,
    focus::Modifiers,
    input::{Data, EventState, On},
    tree::Kind,
    window::Window,
};
use accesskit::{Action, ActionData, ActionRequest, ScrollUnit};
use std::ops::Range;

/// An action a screen reader can request in [`TestUi::semantic_action`](crate::TestUi::semantic_action).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SemanticAction {
    /// Move keyboard focus to the control.
    Focus,
    /// Press a button or another actionable element.
    Activate,
    /// Open a collapsed element.
    Expand,
    /// Close an expanded element.
    Collapse,
    /// Increase the numeric value by one step.
    Increment,
    /// Decrease the numeric value by one step.
    Decrement,
    /// Propose new text for an editable field.
    SetValue(String),
    /// Propose a number for a slider, splitter or other numeric control.
    SetNumericValue(f64),
    /// Set the horizontal and vertical scroll offsets in logical pixels.
    Scroll([f64; 2]),
}
impl SemanticAction {
    pub(crate) fn dispatch(self, window: &mut Window, element: u32) -> bool {
        let (action, data) = match self {
            Self::Focus => (Action::Focus, None),
            Self::Activate => (Action::Click, None),
            Self::Expand => (Action::Expand, None),
            Self::Collapse => (Action::Collapse, None),
            Self::Increment => (Action::Increment, None),
            Self::Decrement => (Action::Decrement, None),
            Self::SetValue(text) => (Action::SetValue, Some(ActionData::Value(text.into()))),
            Self::SetNumericValue(n) if n.is_finite() => {
                (Action::SetValue, Some(ActionData::NumericValue(n)))
            }
            Self::Scroll([x, y]) if x.is_finite() && y.is_finite() => (
                Action::SetScrollOffset,
                Some(ActionData::SetScrollOffset(accesskit::Point { x, y })),
            ),
            _ => return false,
        };
        let target_node = window.element_id(element);
        let node = window
            .access
            .as_ref()
            .and_then(|tree| tree.node(target_node));
        if !node.is_some_and(|node| node.supports_action(action)) {
            return false;
        }
        window.accessibility_action(&ActionRequest {
            action,
            target_tree: accesskit::TreeId::ROOT,
            target_node,
            data,
        })
    }
}

impl Window {
    /// Does what assistive technology asks for. Call [`Self::frame`] afterwards. Returns whether
    /// the element still exists and can do it.
    pub fn accessibility_action(&mut self, request: &ActionRequest) -> bool {
        let Some(tree) = &self.access else {
            return false;
        };
        if tree.node(request.target_node).is_none() {
            return false;
        }
        let (mark, birth, low) = parts(request.target_node);
        match mark {
            Mark::Item => {
                let owner = tree.owner(birth);
                let Some(e) = owner.filter(|e| self.can_ask(*e, birth)) else {
                    return false;
                };
                self.keep_row(e);
                self.item_action(e, low, request.action)
            }
            Mark::Element if self.can_ask(low, birth) => {
                self.keep_row(low);
                self.element_action(low, request)
            }
            _ => false,
        }
    }
    /// Whether an element is in this window, and no dialog is in front of it.
    fn can_ask(&self, e: u32, birth: u32) -> bool {
        self.tree.is_live(e, birth) && self.tree.is_here(e) && !self.is_behind_dialog(e)
    }
    /// Keeps the row around an element, so that a screen reader does not lose its place when the
    /// row leaves the visible area.
    fn keep_row(&mut self, e: u32) {
        for (row, _) in self.tree.path(e) {
            let Some(record) = self.tree.record(row) else {
                continue;
            };
            let list = self.tree.links[row as usize].parent;
            let each = self.tree.each(list);
            if let Some(Each {
                range: Some(_),
                records,
                ..
            }) = each
            {
                let id = records[record as usize].id;
                let birth = self.tree.heads[list as usize].birth;
                let old = self.kept_row.replace(((list, birth), id));
                if old != self.kept_row {
                    self.tree.note(list);
                    if let Some(((list, birth), _)) = old
                        && self.tree.is_live(list, birth)
                    {
                        self.tree.note(list);
                    }
                }
                return;
            }
        }
    }
    fn item_action(&mut self, e: u32, key: u32, action: Action) -> bool {
        match action {
            Action::ScrollIntoView => self.show_element(e),
            Action::Click if self.tree.has_links(e) => {
                self.open_link(e, key);
                true
            }
            Action::Click if !self.tree.is_disabled(e) => {
                let Some(press) = self.access_of(e).and_then(|a| a.press.clone()) else {
                    return false;
                };
                call(self.id, self.tree.queue_of(e), || press(key));
                self.run_requests();
                true
            }
            _ => false,
        }
    }
    fn show_element(&mut self, e: u32) -> bool {
        let named = (e, self.tree.heads[e as usize].birth);
        self.reveals.push((named, None));
        true
    }
    fn element_action(&mut self, e: u32, request: &ActionRequest) -> bool {
        let is_enabled = !self.tree.is_disabled(e);
        match (request.action, &request.data) {
            (Action::ScrollIntoView, _) => self.show_element(e),
            (Action::Focus, _) if self.tree.is_focusable(e) => {
                self.set_focus(Some(e), true);
                self.run_requests();
                true
            }
            (Action::Blur, _) => {
                self.set_focus(None, false);
                self.run_requests();
                true
            }
            (Action::Click, _) if is_enabled => self.click(e),
            (Action::Expand | Action::Collapse, _) if is_enabled => {
                let node = self
                    .access
                    .as_ref()
                    .and_then(|t| t.node(request.target_node));
                let is_open = node.and_then(|n| n.is_expanded());
                let opens = request.action == Action::Expand;
                if is_open != Some(!opens) {
                    // It has the wanted state already.
                    return false;
                }
                if !self.hears(e, On::Expand) {
                    return self.click(e);
                }
                let named = (e, self.tree.heads[e as usize].birth);
                self.dispatch_to(named, On::Expand, &EventState::new(Data::Inside(opens)));
                self.run_requests();
                true
            }
            (Action::SetValue, Some(ActionData::Value(text))) if is_enabled => {
                self.replace_text(e, text)
            }
            (Action::SetValue, Some(ActionData::NumericValue(number))) if is_enabled => {
                self.change_number(e, |_, _| *number)
            }
            (Action::Increment, _) if is_enabled => self.change_number(e, |now, step| now + step),
            (Action::Decrement, _) if is_enabled => self.change_number(e, |now, step| now - step),
            (Action::SetTextSelection, Some(ActionData::SetTextSelection(selection)))
                if is_enabled =>
            {
                let Some(input) = self.tree.input(e) else {
                    let Some([anchor, caret]) = self.target_selection(e, selection) else {
                        return false;
                    };
                    self.select_document(e, anchor, caret);
                    return true;
                };
                let birth = self.tree.heads[e as usize].birth;
                let own = self.tree.texts[e as usize].as_str();
                let (text, ..) = input.for_access(own);
                // The text can be another one by now.
                let find = |end: accesskit::TextPosition| {
                    let mut all = paragraphs(&text, input.spec.area.is_some()).enumerate();
                    let is_it = |(index, part): &(usize, Range<usize>)| {
                        end.node == text_id(birth, *index, &text[part.clone()])
                    };
                    let (_, part) = all.find(is_it)?;
                    let starts = starts(&text[part.clone()]);
                    let at = part.start + starts.get(end.character_index)?;
                    Some(input.to_own(own, at))
                };
                let ends = [selection.anchor, selection.focus].map(find);
                let [Some(anchor), Some(caret)] = ends else {
                    return false;
                };
                self.select(e, anchor, caret);
                true
            }
            (action, data) => self.scroll_action(e, action, data.as_ref()),
        }
    }
    fn click(&mut self, e: u32) -> bool {
        if self.tree.heads[e as usize].kind == Kind::Input && !self.hears_click(e) {
            self.set_focus(Some(e), true);
            self.run_requests();
            return true;
        }
        let path = self.tree.path(e);
        self.close_popups_outside(&path);
        if !self.dispatch(&path, On::Click, &EventState::new(Data::None)) {
            self.choose_clicked(&path, Modifiers::default());
        }
        true
    }
    fn change_number(&mut self, e: u32, new: impl FnOnce(f64, f64) -> f64) -> bool {
        let Some(access) = self.access_of(e) else {
            return false;
        };
        let (Some([least, most, step]), Some(change)) = (access.range, access.change.clone())
        else {
            return false;
        };
        let node = self
            .access
            .as_ref()
            .and_then(|t| t.node(self.element_id(e)));
        let now = node.and_then(|n| n.numeric_value()).unwrap_or(least);
        let number = new(now, step);
        if number.is_nan() {
            return false;
        }
        // Not `clamp`, because the application can have swapped the limits.
        let number = number.min(most).max(least);
        call(self.id, self.tree.queue_of(e), || change(number));
        self.run_requests();
        true
    }
    fn scroll_action(&mut self, e: u32, action: Action, data: Option<&ActionData>) -> bool {
        if !self.tree.heads[e as usize].kind.scrolls() {
            return false;
        }
        let size = self.tree.view_of(e).map(f64::from);
        let step = |by: f64, axis: usize| match data {
            Some(ActionData::ScrollUnit(ScrollUnit::Item)) => self.tree.line_step(e, by, axis),
            _ => size[axis] * by,
        };
        let delta = match action {
            Action::ScrollLeft => [step(-1., 0), 0.],
            Action::ScrollRight => [step(1., 0), 0.],
            Action::ScrollUp => [0., step(-1., 1)],
            Action::ScrollDown => [0., step(1., 1)],
            Action::SetScrollOffset => {
                let Some(ActionData::SetScrollOffset(to)) = data else {
                    return false;
                };
                let now = self.tree.offset(e);
                let delta = [to.x - now[0], to.y - now[1]];
                if delta.iter().any(|d| d.is_nan()) {
                    return false;
                }
                delta
            }
            _ => return false,
        };
        self.tree.scroll_by(e, delta);
        true
    }
}
