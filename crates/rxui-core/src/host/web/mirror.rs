//! Invisible elements over the canvas that tell assistive technology what the view shows.
//!
//! The focus of the page stays on the canvas or on the hidden field. The canvas owns the mirror,
//! which makes it a group around the content, and names the element with the focus of the view in
//! `aria-activedescendant`. An input with the focus is the hidden field itself: its element in the
//! mirror is then only the place that owns the field.
use super::{
    aria::{Content, Context, Description, describe},
    field::Field,
};
use crate::{Window, access::tree::WINDOW};
use accesskit::{Action, ActionData, ActionRequest, Node, NodeId, Point, Role, TreeId, TreeUpdate};
use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::Cell;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, Element, Event, HtmlCanvasElement, HtmlElement, HtmlInputElement};

/// The least seconds between two updates that nobody waits for. Scrolling and animations move many
/// elements in each frame, which nobody can follow by ear.
const PAUSE: f64 = 0.1;
/// The most seconds without an update while each frame asks for another one.
const PATIENCE: f64 = 0.3;
/// Up to this many bytes, each key updates the text of an input. A longer one takes a noticeable
/// part of a frame.
const LONG_TEXT: usize = 5_000;
/// Undoes what the style sheets of pages commonly do to all elements. `all: initial` would undo
/// everything, but makes the style work of a list that scrolls three times as long.
const STYLE: &str = "display:block;position:absolute;box-sizing:border-box;margin:0;padding:0;\
    border:0;min-width:0;min-height:0;max-width:none;max-height:none;transform:none;\
    transition:none;animation:none;appearance:none;pointer-events:none;white-space:pre-wrap;\
    font-size:12px;line-height:1;";
const PLACE: &str = "left:0;top:0;width:0;height:0;";

struct Entry {
    element: HtmlElement,
    shown: Description,
    context: Context,
    parent: Option<NodeId>,
    /// The last [`Mirror::pass`] that described it.
    pass: u64,
    /// The one that made it.
    made: u64,
    /// Where the browser has scrolled it.
    scrolled: [f64; 2],
}

pub struct Mirror {
    /// The element of the window. The host listens here.
    pub root: HtmlElement,
    document: Document,
    canvas: HtmlCanvasElement,
    /// Start of the `id` attributes.
    prefix: String,
    entries: FxHashMap<NodeId, Entry>,
    pass: u64,
    /// Elements without a parent, which another one can still take.
    orphans: Vec<NodeId>,
    /// Elements that scroll. The browser forgets where, when an element around them moves.
    areas: FxHashSet<NodeId>,
    has_moved: bool,
    updated_at: f64,
    /// The first picture was drawn, so the tree can start.
    is_ready: bool,
    /// Somebody waits for the next update.
    pub is_urgent: Cell<bool>,
    /// The focus of the view that the page shows, and whether it is the hidden field.
    focus: Option<(NodeId, bool)>,
    /// Bytes of the text in the hidden field.
    text: usize,
    /// Correction of the place in CSS pixels.
    offset: Cell<[f64; 2]>,
    /// Attributes of the canvas: name, the value of the page and ours.
    claimed: Vec<(&'static str, Option<String>, Option<String>)>,
}
impl Mirror {
    pub fn new(canvas: &HtmlCanvasElement, field: &Field, time: f64) -> Result<Self, JsValue> {
        let document = canvas
            .owner_document()
            .ok_or("the canvas has no document")?;
        let root: HtmlElement = document.create_element("div")?.unchecked_into();
        // Without `left` and `top` it stays where it would be in the page, so it moves with the
        // canvas, and `align` only has to correct the distance. Being invisible does not hide it
        // from assistive technology.
        (root.style()).set_css_text(&format!(
            "{STYLE}opacity:0;user-select:none;contain:strict;"
        ));
        root.style().set_property("-webkit-user-select", "none")?;
        // A translation would change the mirror and not the canvas.
        root.set_attribute("translate", "no")?;
        root.set_class_name("notranslate");
        let prefix = format!("rxui-{}-", canvas.id().replace(char::is_whitespace, "_"));
        root.set_id(&format!("{prefix}{}", WINDOW.0));
        field.frame.after_with_node_1(&root)?;
        let mut mirror = Self {
            root,
            document,
            canvas: canvas.clone(),
            prefix,
            entries: FxHashMap::default(),
            pass: 0,
            orphans: Vec::new(),
            areas: FxHashSet::default(),
            has_moved: false,
            updated_at: time,
            is_ready: false,
            is_urgent: Cell::new(false),
            focus: None,
            text: 0,
            offset: Cell::default(),
            claimed: Vec::new(),
        };
        // A role that can own elements and have an active descendant.
        mirror.claim("role", Some("group".into()))?;
        mirror.claim("aria-owns", Some(mirror.root.id()))?;
        Ok(mirror)
    }
    /// Sets an attribute of the canvas until the mirror is dropped.
    fn claim(&mut self, name: &'static str, value: Option<String>) -> Result<(), JsValue> {
        let known = self.claimed.iter().position(|(n, ..)| *n == name);
        let index = known.unwrap_or_else(|| {
            let before = self.canvas.get_attribute(name);
            self.claimed.push((name, before.clone(), before));
            self.claimed.len() - 1
        });
        let ours = &mut self.claimed[index].2;
        if *ours != value {
            write(&self.canvas, name, value.as_deref())?;
            *ours = value;
        }
        Ok(())
    }
    /// Empties the mirror while the canvas has no size. The next update fills it again.
    pub fn clear(&mut self, window: &mut Window, field: &Field) -> Result<(), JsValue> {
        window.stop_accessibility();
        self.forget();
        self.claim("aria-activedescendant", None)?;
        field.describe(None)
    }
    fn forget(&mut self) {
        self.entries.clear();
        self.areas.clear();
        self.orphans.clear();
        self.focus = None;
        self.root.set_text_content(None);
    }
    /// Brings the page up to date with the last frame of the view. Returns when to call it again,
    /// if a change has to wait. `has_page_focus` is whether the canvas or its field has the focus.
    pub fn update(
        &mut self,
        window: &mut Window,
        field: &Field,
        scale: f64,
        time: f64,
        has_page_focus: bool,
    ) -> Result<Option<f64>, JsValue> {
        if !std::mem::replace(&mut self.is_ready, true) {
            // The first picture comes before this.
            return Ok(Some(time));
        }
        let update = if window.has_accessibility() {
            if !window.has_accessibility_changes() {
                return Ok(None);
            }
            let is_urgent = self.is_urgent.get() && self.text <= LONG_TEXT;
            let next = self.updated_at + PAUSE;
            if !is_urgent && time < next {
                return Ok(Some(next));
            }
            window.accessibility_update()
        } else {
            Some(window.start_accessibility(""))
        };
        self.is_urgent.set(false);
        self.updated_at = time;
        let Some(update) = update else {
            return Ok(None);
        };
        let applied = self
            .apply(window, &update, scale, field)
            .and_then(|()| self.point(window, field, has_page_focus))
            .and_then(|()| self.align());
        if applied.is_err() {
            // Nobody knows what the page has, so this begins again next time.
            window.stop_accessibility();
            self.forget();
        }
        applied.map(|()| None)
    }
    /// Whether an update can wait until the view rests.
    pub fn can_wait(&self, time: f64) -> bool {
        time < self.updated_at + PATIENCE
    }
    fn apply(
        &mut self,
        window: &Window,
        update: &TreeUpdate,
        scale: f64,
        field: &Field,
    ) -> Result<(), JsValue> {
        self.pass += 1;
        let of_window = Context::window(scale);
        if let Some(entry) = self.entries.get_mut(&WINDOW) {
            entry.context = of_window;
        } else {
            let entry = Entry::new(self.root.clone(), of_window, self.pass);
            self.entries.insert(WINDOW, entry);
        }
        for (id, _) in &update.nodes {
            // A new node comes with its parent, which knows its place.
            if let Some(entry) = self.entries.get(id)
                && entry.pass != self.pass
            {
                self.visit(window, *id, entry.context, field)?;
            }
        }
        while let Some(id) = self.orphans.pop() {
            if self.entries.get(&id).is_some_and(|e| e.parent.is_none())
                && let Some(entry) = self.entries.remove(&id)
            {
                self.areas.remove(&id);
                entry.element.remove();
                for child in entry.shown.content {
                    if let Content::Node(child) = child
                        && let Some(entry) = self.entries.get_mut(&child)
                        && entry.parent == Some(id)
                    {
                        entry.parent = None;
                        self.orphans.push(child);
                    }
                }
            }
        }
        let has_moved = std::mem::take(&mut self.has_moved);
        for id in &self.areas {
            if let Some(entry) = self.entries.get_mut(id)
                && (has_moved || entry.pass == self.pass)
            {
                entry.place_scroll(has_moved);
            }
        }
        Ok(())
    }
    /// Describes a node again and changes its element where the description did.
    fn visit(
        &mut self,
        window: &Window,
        id: NodeId,
        context: Context,
        field: &Field,
    ) -> Result<(), JsValue> {
        let Some(node) = window.accessibility_node(id) else {
            return Ok(());
        };
        let nodes = |id| window.accessibility_node(id);
        let mut next = describe(id, node, context, &nodes, &|id| self.name(id));
        if self.focus == Some((id, true)) {
            // The field is the input, so this is only its place.
            self.lend(&mut next, node, window, field)?;
        }
        if !self.entries.contains_key(&id) {
            let element = self.create(id, next.range.is_some())?;
            let entry = Entry::new(element, context, self.pass);
            self.entries.insert(id, entry);
        }
        if next.scroll.is_some() {
            self.areas.insert(id);
        }
        let entry = self.entries.get_mut(&id).expect("it was just added");
        (entry.context, entry.pass) = (context, self.pass);
        for content in &next.content {
            if let Content::Node(child) = content
                && self
                    .entries
                    .get(child)
                    .is_none_or(|c| c.context != next.inner)
            {
                self.visit(window, *child, next.inner, field)?;
            }
        }
        if id != WINDOW
            && next.range.is_some() != self.entries[&id].element.has_type::<HtmlInputElement>()
        {
            // The role changed to or from a slider.
            let element = self.create(id, next.range.is_some())?;
            let entry = self.entries.get_mut(&id).expect("it was found above");
            entry.element.replace_with_with_node_1(&element)?;
            entry.element = element;
            // The children stay, and `arrange` moves them.
            let old = std::mem::take(&mut entry.shown);
            entry.shown.content = (old.content.into_iter())
                .filter(|c| matches!(c, Content::Node(_)))
                .collect();
        }
        self.arrange(id, &next.content)?;
        let entry = self.entries.get_mut(&id).expect("it was found above");
        let old = std::mem::replace(&mut entry.shown, next);
        let (element, next) = (&entry.element, &entry.shown);
        describe_element(element, &old.attributes, &next.attributes)?;
        if let Some(value) = &next.range
            && (old.range != next.range || old.attributes != next.attributes)
        {
            // After the limits, which the browser applies to it.
            element.unchecked_ref::<HtmlInputElement>().set_value(value);
        }
        let style = element.style();
        for (index, name) in ["left", "top", "width", "height"].into_iter().enumerate() {
            // `align` places the root.
            if old.place[index] != next.place[index] && (id != WINDOW || index > 1) {
                style.set_property(name, &format!("{}px", next.place[index]))?;
            }
        }
        if old.zoom != next.zoom {
            style.set_property("transform-origin", "0 0")?;
            style.set_property("transform", &format!("scale({})", next.zoom))?;
        }
        if old.scroll.is_some() != next.scroll.is_some() {
            // Nobody can scroll it by hand, but assistive technology can.
            let overflow = if next.scroll.is_some() {
                "hidden"
            } else {
                "visible"
            };
            style.set_property("overflow", overflow)?;
        }
        Ok(())
    }
    /// Gives the description and the text of an input to the field, which takes its place.
    fn lend(
        &mut self,
        next: &mut Description,
        node: &Node,
        window: &Window,
        field: &Field,
    ) -> Result<(), JsValue> {
        let is_password = node.role() == Role::PasswordInput;
        let mut attributes = std::mem::take(&mut next.attributes);
        attributes.retain(|(name, _)| {
            !matches!(*name, "tabindex" | "aria-live" | "aria-atomic")
                // With a role, it would be no password field for a screen reader, which would then
                // say what somebody types.
                && !(is_password && *name == "role")
        });
        let name = format!("{}field", self.prefix);
        next.attributes = vec![("aria-owns", name.clone())];
        next.content.clear();
        attributes.push(("id", name));
        field.describe(Some(attributes))?;
        self.text = 0;
        let input = window.focused_input();
        if let Some(e) = input.map(|(e, _)| e).filter(|_| !is_password)
            && let Some(input) = window.tree.input(e)
        {
            let (text, selection, _) = input.for_access(window.tree.texts[e as usize].as_str());
            self.text = text.len();
            field.fill(&text, selection)?;
        }
        Ok(())
    }
    fn create(&self, id: NodeId, is_range: bool) -> Result<HtmlElement, JsValue> {
        let tag = if is_range { "input" } else { "div" };
        let element: HtmlElement = self.document.create_element(tag)?.unchecked_into();
        (element.style()).set_css_text(&format!("{STYLE}{PLACE}"));
        element.set_id(&self.name(id));
        Ok(element)
    }
    /// Puts the content of the element of a node in order.
    fn arrange(&mut self, id: NodeId, next: &[Content]) -> Result<(), JsValue> {
        let entry = self.entries.get_mut(&id).expect("`visit` made it");
        let element = entry.element.clone();
        let old = std::mem::take(&mut entry.shown.content);
        let same = |(a, b): (&Content, &Content)| match (a, b) {
            (Content::Text(_), Content::Text(_)) => true,
            (a, b) => a == b,
        };
        if old.len() == next.len() && old.iter().zip(next).all(same) {
            let changed = old.iter().zip(next).enumerate();
            for (index, (_, next)) in changed.filter(|(_, (old, next))| old != next) {
                if let Content::Text(text) = next
                    && let Some(node) = element.child_nodes().item(index as u32)
                {
                    // The same node, so that a live region announces the change.
                    node.set_node_value(Some(text));
                }
            }
            return Ok(());
        }
        let kept: FxHashSet<_> = (next.iter())
            .filter_map(|c| match c {
                Content::Node(id) => Some(*id),
                Content::Text(_) => None,
            })
            .collect();
        for content in &old {
            if let Content::Node(child) = content
                && !kept.contains(child)
                && let Some(entry) = self.entries.get_mut(child)
                && entry.parent == Some(id)
            {
                entry.parent = None;
                entry.element.remove();
                self.orphans.push(*child);
            }
        }
        if old.iter().any(|c| matches!(c, Content::Text(_))) {
            let children = element.child_nodes();
            for index in (0..children.length()).rev() {
                if let Some(child) = children.item(index)
                    && !child.is_instance_of::<Element>()
                {
                    element.remove_child(&child)?;
                }
            }
        }
        let mut at = element.first_child();
        for content in next {
            let mut is_known = false;
            let child: web_sys::Node = match content {
                Content::Text(text) => self.document.create_text_node(text).into(),
                Content::Node(child) => {
                    let Some(entry) = self.entries.get_mut(child) else {
                        continue;
                    };
                    entry.parent = Some(id);
                    is_known = entry.made != self.pass;
                    entry.element.clone().into()
                }
            };
            if at.as_ref() == Some(&child) {
                at = child.next_sibling();
            } else {
                self.has_moved |= is_known;
                element.insert_before(&child, at.as_ref())?;
            }
        }
        Ok(())
    }
    /// Tells the page which control has the focus of the view, if that is another one than before.
    pub fn follow(
        &mut self,
        window: &Window,
        field: &Field,
        has_page_focus: bool,
    ) -> Result<(), JsValue> {
        let Some((focus, is_field)) = self.focus else {
            return Ok(());
        };
        let new = window.accessibility_focus();
        if new != focus || is_field != (has_page_focus && is_input(window, new)) {
            self.point(window, field, has_page_focus)?;
        }
        Ok(())
    }
    fn point(
        &mut self,
        window: &Window,
        field: &Field,
        has_page_focus: bool,
    ) -> Result<(), JsValue> {
        let focus = window.accessibility_focus();
        let is_field = has_page_focus && is_input(window, focus);
        let old = self.focus.replace((focus, is_field));
        if old != self.focus {
            // One of them gets its input back, and the other one gives it to the field.
            let lent = [old, self.focus].into_iter().flatten();
            for (id, _) in lent.filter(|(_, is_field)| *is_field) {
                if let Some(entry) = self.entries.get(&id) {
                    self.visit(window, id, entry.context, field)?;
                }
            }
            if !is_field {
                self.text = 0;
                field.describe(None)?;
            }
        }
        let node = window.accessibility_node(focus);
        // Such as the chosen option of a radio group, or the lit entry of a combobox.
        let active = node.and_then(Node::active_descendant);
        let name = |id: Option<NodeId>| {
            let id = id.filter(|id| *id != WINDOW && self.entries.contains_key(id));
            id.map(|id| self.name(id))
        };
        let (of_canvas, of_field) = match is_field {
            true => (None, name(active)),
            false => (name(active.or(Some(focus))), None),
        };
        field.point_at(of_field)?;
        self.claim("aria-activedescendant", of_canvas)
    }
    fn name(&self, id: NodeId) -> String {
        format!("{}{}", self.prefix, id.0)
    }
    /// Puts the mirror over the canvas. Without a change it only reads two places.
    pub fn align(&self) -> Result<(), JsValue> {
        // The second time corrects what is left if the scale below was rounded.
        for _ in 0..2 {
            let canvas = self.canvas.get_bounding_client_rect();
            let root = self.root.get_bounding_client_rect();
            let off = [canvas.left() - root.left(), canvas.top() - root.top()];
            if off.iter().all(|off| off.abs() < 0.5) {
                break;
            }
            // A transform of the page scales the margin too.
            let scale = |drawn: f64, laid_out: i32| {
                let scale = drawn / f64::from(laid_out);
                if scale.is_finite() && scale > 0. {
                    scale
                } else {
                    1.
                }
            };
            let [x, y] = self.offset.get();
            let next = [
                x + off[0] / scale(root.width(), self.root.offset_width()),
                y + off[1] / scale(root.height(), self.root.offset_height()),
            ];
            self.offset.set(next);
            let style = self.root.style();
            style.set_property("margin-left", &format!("{}px", next[0]))?;
            style.set_property("margin-top", &format!("{}px", next[1]))?;
        }
        Ok(())
    }
    /// The request of an event that assistive technology sent to an element of the mirror.
    pub fn request(&self, window: &Window, name: &str, event: &Event) -> Option<ActionRequest> {
        let mut element = event.target()?.dyn_into::<Element>().ok()?;
        let of = |id, action, data| ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: id,
            data,
        };
        // Text and parts without a name stand for the control around them.
        let mut request = |actions: &[Action], data: Option<ActionData>| loop {
            let id = self.id_of(&element)?;
            let node = window.accessibility_node(id)?;
            if let Some(action) = actions.iter().find(|a| node.supports_action(**a)) {
                return Some(of(id, *action, data));
            }
            element = element.parent_element()?;
        };
        match name {
            "click" => request(&[Action::Click, Action::Expand, Action::Collapse], None),
            "focusin" => request(&[Action::Focus], None),
            // Browsers send arrow keys to a control that they cannot adjust themselves.
            "keydown" => {
                let key: &web_sys::KeyboardEvent = event.unchecked_ref();
                let actions = match key.key().as_str() {
                    "ArrowUp" => &[Action::Increment][..],
                    "ArrowRight" => &[Action::Increment, Action::Expand],
                    "ArrowDown" => &[Action::Decrement],
                    "ArrowLeft" => &[Action::Decrement, Action::Collapse],
                    _ => return None,
                };
                request(actions, None)
            }
            // Something came into view, such as the next row of a list.
            "scroll" => {
                let id = self.id_of(&element)?;
                let node = window.accessibility_node(id)?;
                let entry = self.entries.get(&id)?;
                let now = entry.now_scrolled();
                let by = [0, 1].map(|a| now[a] - entry.scrolled[a]);
                if by.iter().all(|by| by.abs() < 1.) {
                    return None;
                }
                let to = Point {
                    x: node.scroll_x().unwrap_or(0.) + by[0],
                    y: node.scroll_y().unwrap_or(0.) + by[1],
                };
                Some(of(
                    id,
                    Action::SetScrollOffset,
                    Some(ActionData::SetScrollOffset(to)),
                ))
            }
            _ => {
                let input = event.target()?.dyn_into::<HtmlInputElement>().ok()?;
                let id = self.id_of(&input)?;
                let value = input.value();
                // `change` follows `input` with the same value.
                if self.entries.get(&id)?.shown.range.as_ref() == Some(&value) {
                    return None;
                }
                let value = ActionData::NumericValue(value.parse().ok()?);
                Some(of(id, Action::SetValue, Some(value)))
            }
        }
    }
    fn id_of(&self, element: &Element) -> Option<NodeId> {
        let id = element.id().strip_prefix(&self.prefix)?.parse().ok()?;
        Some(NodeId(id))
    }
    /// Shows the value or the scroll offset of the view again, whether or not it took the new one.
    pub fn settle(&mut self, event: &Event) {
        let Some(element) = event.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
            return;
        };
        let id = self.id_of(&element);
        let Some(entry) = id.and_then(|id| self.entries.get_mut(&id)) else {
            return;
        };
        if let Some(value) = &entry.shown.range {
            element.unchecked_ref::<HtmlInputElement>().set_value(value);
        }
        entry.place_scroll(true);
    }
}
impl Entry {
    fn new(element: HtmlElement, context: Context, made: u64) -> Self {
        Self {
            element,
            shown: Description::default(),
            context,
            parent: None,
            pass: 0,
            made,
            scrolled: [0.; 2],
        }
    }
    fn now_scrolled(&self) -> [f64; 2] {
        [self.element.scroll_left(), self.element.scroll_top()].map(f64::from)
    }
    /// Scrolls the element as the view is. `is_moved` is whether the browser can have scrolled it.
    fn place_scroll(&mut self, is_moved: bool) {
        let Some(scroll) = self.shown.scroll else {
            return;
        };
        if is_moved {
            self.scrolled = self.now_scrolled();
        }
        // Browsers round it to whole pixels here.
        let scroll = scroll.map(f64::round);
        if self.scrolled != scroll {
            self.element.set_scroll_left(scroll[0] as i32);
            self.element.set_scroll_top(scroll[1] as i32);
            // It stops at the ends.
            self.scrolled = self.now_scrolled();
        }
    }
}
/// Whether a node is the input that gets text.
fn is_input(window: &Window, id: NodeId) -> bool {
    let input = window.focused_input();
    input.is_some_and(|(e, _)| window.element_id(e) == id)
}
fn write(element: &Element, name: &str, value: Option<&str>) -> Result<(), JsValue> {
    match value {
        Some(value) => element.set_attribute(name, value),
        None => element.remove_attribute(name),
    }
}
/// Changes the attributes that differ.
pub fn describe_element(
    element: &Element,
    old: &[(&'static str, String)],
    new: &[(&'static str, String)],
) -> Result<(), JsValue> {
    for (name, _) in old {
        if !new.iter().any(|(n, _)| n == name) {
            element.remove_attribute(name)?;
        }
    }
    for attribute in new {
        if !old.contains(attribute) {
            element.set_attribute(attribute.0, &attribute.1)?;
        }
    }
    Ok(())
}
impl Drop for Mirror {
    fn drop(&mut self) {
        self.root.remove();
        for (name, before, ours) in &self.claimed {
            // Unless the page has changed it meanwhile.
            if self.canvas.get_attribute(name) == *ours {
                write(&self.canvas, name, before.as_deref()).ok();
            }
        }
    }
}
