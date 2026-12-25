//! Invisible elements over the canvas that tell assistive technology what the view shows.
//!
//! The page's focus stays on the canvas or the hidden text field. Both name the element of the
//! focused control in `aria-activedescendant`, and the canvas owns the mirror, which makes it
//! a group around the view's content.
use super::{
    aria::{Content, Context, Description, describe},
    field::Field,
};
use crate::{
    AccessKitTree, ElementId, Ui, UiError,
    accessibility::{Due, ROOT},
    id::IdMap,
};
use accesskit::{Action, ActionData, ActionRequest, Node, NodeId, Role, TreeId};
use std::cell::Cell;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, Element, HtmlCanvasElement, HtmlElement, HtmlInputElement};

/// Shortest time between updates, except when the focus or its text changes. Scrolling and
/// animation move many elements in each frame, which nobody can follow by ear.
const PAUSE_MS: f64 = 100.;
/// The focused text is updated with each key press up to this many bytes. A longer one
/// takes a noticeable part of a frame: 4 ms for 100,000 bytes on a fast computer.
const LONG_TEXT: usize = 5_000;
/// Undoes what the style sheets of pages commonly do to all elements. `all: initial` would undo
/// everything, but makes the style work of a scrolling list three times as long.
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
}

pub(super) struct Mirror {
    pub tree: AccessKitTree,
    /// Element of the root node. The host listens here.
    pub root: HtmlElement,
    document: Document,
    canvas: HtmlCanvasElement,
    /// Start of all `id` attributes of the mirror.
    prefix: String,
    entries: IdMap<NodeId, Entry>,
    pass: u64,
    /// Nodes that left their parent in this pass.
    orphans: Vec<NodeId>,
    updated_at: f64,
    /// Length of the focused text at the last update.
    text: usize,
    /// The view's focus at the last update.
    pub focus: Option<ElementId>,
    offset: Cell<[f64; 2]>,
    /// Canvas attributes: name, the page's value and ours.
    claimed: Vec<(&'static str, Option<String>, Option<String>)>,
}
impl Mirror {
    pub(super) fn new(canvas: &HtmlCanvasElement, field: &Field) -> Result<Self, JsValue> {
        let document = canvas
            .owner_document()
            .ok_or("the canvas has no document")?;
        let root: HtmlElement = document.create_element("div")?.unchecked_into();
        // Without `left` and `top` it stays where it would be in the page, so it moves with the
        // canvas, and `align` only has to correct the distance. Being invisible does not hide
        // it from assistive technology.
        (root.style()).set_css_text(&format!(
            "{STYLE}opacity:0;user-select:none;contain:strict;"
        ));
        root.style().set_property("-webkit-user-select", "none")?;
        // A translation would change the mirror and not the canvas.
        root.set_attribute("translate", "no")?;
        root.set_class_name("notranslate");
        let prefix = format!("rxui-{}-", canvas.id().replace(char::is_whitespace, "_"));
        root.set_id(&format!("{prefix}{}", ROOT.0));
        field.frame.after_with_node_1(&root)?;
        let mut mirror = Self {
            tree: AccessKitTree::new(),
            root,
            document,
            canvas: canvas.clone(),
            prefix,
            entries: IdMap::default(),
            pass: 0,
            orphans: Vec::new(),
            updated_at: f64::NEG_INFINITY,
            text: 0,
            focus: None,
            offset: Cell::default(),
            claimed: Vec::new(),
        };
        // A role that may own elements and have an active descendant.
        mirror.claim("role", Some("group".into()))?;
        mirror.claim("aria-owns", Some(mirror.root.id()))?;
        Ok(mirror)
    }
    /// Sets an attribute of the canvas until the mirror is dropped.
    fn claim(&mut self, name: &'static str, value: Option<String>) -> Result<(), JsValue> {
        let known = self.claimed.iter().position(|(n, ..)| *n == name);
        let index = known.unwrap_or_else(|| {
            let prior = self.canvas.get_attribute(name);
            self.claimed.push((name, prior.clone(), prior));
            self.claimed.len() - 1
        });
        let ours = &mut self.claimed[index].2;
        if *ours != value {
            write(&self.canvas, name, value.as_deref())?;
            *ours = value;
        }
        Ok(())
    }
    /// Empties the mirror, while the canvas has no pixels. The next update fills it again.
    pub(super) fn clear(&mut self, field: &Field) -> Result<(), JsValue> {
        if self.entries.is_empty() {
            return Ok(());
        }
        self.tree.deactivate();
        self.entries.clear();
        self.root.set_text_content(None);
        self.claim("aria-activedescendant", None)?;
        field.describe(Vec::new())
    }
    /// Brings the page up to date with the prepared view. Returns when to call again if a
    /// change has to wait. `now` waits for nothing.
    pub(super) fn update(
        &mut self,
        ui: &Ui,
        scale: f32,
        time: f64,
        now: bool,
        field: &Field,
    ) -> Result<Option<f64>, MirrorError> {
        match self.tree.due(ui, scale) {
            Due::Never => return Ok(None),
            Due::Now => {}
            Due::Text if self.text <= LONG_TEXT => {}
            _ if !now && time < self.updated_at + PAUSE_MS => {
                return Ok(Some(self.updated_at + PAUSE_MS));
            }
            _ => {}
        }
        self.updated_at = time;
        self.focus = ui.focused_element();
        let Some(update) = self.tree.update(ui, "", scale)? else {
            return Ok(None);
        };
        self.pass += 1;
        // `describe` and the elements need the tree and `self` at once.
        let tree = std::mem::take(&mut self.tree);
        let applied = self.apply(&tree, &update, f64::from(scale), field);
        self.tree = tree;
        if applied.is_err() {
            // What the page has is unknown, so begin again next time.
            self.tree.reset();
            self.entries.clear();
            self.root.set_text_content(None);
        }
        applied?;
        Ok(None)
    }
    fn apply(
        &mut self,
        tree: &AccessKitTree,
        update: &accesskit::TreeUpdate,
        scale: f64,
        field: &Field,
    ) -> Result<(), JsValue> {
        if !self.entries.contains_key(&ROOT) {
            self.entries.insert(
                ROOT,
                Entry {
                    element: self.root.clone(),
                    shown: Description::default(),
                    context: Context::default(),
                    parent: None,
                    pass: 0,
                },
            );
        }
        for (id, _) in &update.nodes {
            // A new node comes with its parent, which knows its place.
            if let Some(entry) = self.entries.get(id)
                && entry.pass != self.pass
            {
                self.visit(tree, *id, entry.context, scale)?;
            }
        }
        while let Some(id) = self.orphans.pop() {
            if self.entries.get(&id).is_some_and(|e| e.parent.is_none())
                && let Some(entry) = self.entries.remove(&id)
            {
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
        self.point(tree, update.focus, field)
    }
    /// Describes a node again and changes its element where the description did.
    fn visit(
        &mut self,
        tree: &AccessKitTree,
        id: NodeId,
        context: Context,
        scale: f64,
    ) -> Result<(), JsValue> {
        let Some(node) = tree.node(id) else {
            return Ok(());
        };
        let nodes = |id| tree.node(id);
        let next = describe(node, context, scale, &nodes, &|id| self.name(id));
        if !self.entries.contains_key(&id) {
            let element = self.create(id, next.range.is_some())?;
            self.entries.insert(
                id,
                Entry {
                    element,
                    shown: Description::default(),
                    context,
                    parent: None,
                    pass: 0,
                },
            );
        }
        let entry = self.entries.get_mut(&id).unwrap();
        (entry.context, entry.pass) = (context, self.pass);
        for content in &next.content {
            if let Content::Node(child) = content
                && self
                    .entries
                    .get(child)
                    .is_none_or(|c| c.context != next.inner)
            {
                self.visit(tree, *child, next.inner, scale)?;
            }
        }
        if id != ROOT && next.range.is_some() != self.entries[&id].element.has_type::<Input>() {
            // The role changed to or from a slider.
            let element = self.create(id, next.range.is_some())?;
            let entry = self.entries.get_mut(&id).unwrap();
            entry.element.replace_with_with_node_1(&element)?;
            entry.element = element;
            // The children stay; `arrange` moves them.
            let old = std::mem::take(&mut entry.shown);
            entry.shown.content = (old.content.into_iter())
                .filter(|c| matches!(c, Content::Node(_)))
                .collect();
        }
        self.arrange(id, &next.content)?;
        let entry = self.entries.get_mut(&id).unwrap();
        let old = std::mem::replace(&mut entry.shown, next);
        let (element, next) = (&entry.element, &entry.shown);
        for (name, value) in &next.attributes {
            if old.attribute(name) != Some(value) {
                element.set_attribute(name, value)?;
            }
        }
        for (name, _) in &old.attributes {
            if next.attribute(name).is_none() {
                element.remove_attribute(name)?;
            }
        }
        if let Some(value) = &next.range
            && (old.range != next.range || old.attributes != next.attributes)
        {
            // After the limits, which the browser applies to it.
            element.unchecked_ref::<HtmlInputElement>().set_value(value);
        }
        let style = element.style();
        for (index, name) in ["left", "top", "width", "height"].into_iter().enumerate() {
            // `align` places the root.
            if old.place[index] != next.place[index] && (id != ROOT || index > 1) {
                style.set_property(name, &format!("{}px", next.place[index]))?;
            }
        }
        if old.clips != next.clips {
            // Unlike `hidden`, nothing can scroll it, which would move the content off its place.
            style.set_property("overflow", if next.clips { "clip" } else { "visible" })?;
        }
        Ok(())
    }
    fn create(&self, id: NodeId, range: bool) -> Result<HtmlElement, JsValue> {
        let tag = if range { "input" } else { "div" };
        let element: HtmlElement = self.document.create_element(tag)?.unchecked_into();
        (element.style()).set_css_text(&format!("{STYLE}{PLACE}"));
        element.set_id(&self.name(id));
        Ok(element)
    }
    /// Puts the content of a node's element in order.
    fn arrange(&mut self, id: NodeId, next: &[Content]) -> Result<(), JsValue> {
        let element = self.entries[&id].element.clone();
        let old = std::mem::take(&mut self.entries.get_mut(&id).unwrap().shown.content);
        let same = |(a, b): (&Content, &Content)| match (a, b) {
            (Content::Text(_), Content::Text(_)) => true,
            (a, b) => a == b,
        };
        let children = element.child_nodes();
        if old.len() == next.len()
            && old.len() == children.length() as usize
            && old.iter().zip(next).all(same)
        {
            for (index, (old, next)) in old.iter().zip(next).enumerate() {
                if let Content::Text(text) = next
                    && old != next
                    && let Some(node) = children.item(index as u32)
                {
                    // Keeps the text node, so a live region announces a change.
                    node.set_node_value(Some(text));
                }
            }
            return Ok(());
        }
        let kept: crate::id::IdSet<_> = (next.iter())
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
        for index in (0..children.length()).rev() {
            if let Some(child) = children.item(index)
                && !child.is_instance_of::<Element>()
            {
                element.remove_child(&child)?;
            }
        }
        let mut at = element.first_child();
        for content in next {
            let child: web_sys::Node = match content {
                Content::Text(text) => self.document.create_text_node(text).into(),
                Content::Node(child) => {
                    let Some(entry) = self.entries.get_mut(child) else {
                        continue;
                    };
                    entry.parent = Some(id);
                    entry.element.clone().into()
                }
            };
            if at.as_ref() == Some(&child) {
                at = child.next_sibling();
            } else {
                element.insert_before(&child, at.as_ref())?;
            }
        }
        Ok(())
    }
    /// Tells the elements that can have the page's focus which control has the view's focus.
    fn point(&mut self, tree: &AccessKitTree, focus: NodeId, field: &Field) -> Result<(), JsValue> {
        let node = tree.node(focus).filter(|_| focus != ROOT);
        // Such as the highlighted option of a list, as platform adapters do.
        let target = node.and_then(Node::active_descendant).unwrap_or(focus);
        let target =
            (node.is_some() && self.entries.contains_key(&target)).then(|| self.name(target));
        self.claim("aria-activedescendant", target.clone())?;

        // The field is the text control for the browser, so it also gets its description.
        // A password field must stay one for screen readers, or they would speak what is
        // typed. An active descendant would take its place.
        let password = node.is_some_and(|n| n.role() == Role::PasswordInput);
        let mut attributes: Vec<(&'static str, String)> = Vec::new();
        self.text = 0;
        if let Some(entry) = self.entries.get(&focus).filter(|_| node.is_some()) {
            let content = entry.shown.content.iter();
            let length = |c: &Content| match c {
                Content::Text(text) => text.len(),
                Content::Node(_) => 0,
            };
            self.text = content.map(length).sum();
            let known = entry.shown.attributes.iter();
            attributes.extend(
                known
                    .filter(|(name, _)| {
                        !matches!(*name, "tabindex" | "aria-live" | "aria-atomic")
                            && !(password && *name == "role")
                    })
                    .cloned(),
            );
        }
        if let Some(target) = target.filter(|_| !password) {
            attributes.push(("aria-activedescendant", target));
        }
        field.describe(attributes)
    }
    fn name(&self, id: NodeId) -> String {
        format!("{}{}", self.prefix, id.0)
    }
    /// Puts the mirror over the canvas. Without a change it only reads two positions.
    pub(super) fn align(&self) -> Result<(), JsValue> {
        // The second pass corrects what is left if the scale below was rounded.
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
    pub(super) fn request(&self, name: &str, event: &web_sys::Event) -> Option<ActionRequest> {
        let mut element = event.target()?.dyn_into::<Element>().ok()?;
        let mut request = |action, data| {
            // Text and unnamed parts of a control stand for the control.
            loop {
                let id = NodeId(element.id().strip_prefix(&self.prefix)?.parse().ok()?);
                if self.tree.node(id)?.supports_action(action) {
                    return Some(ActionRequest {
                        action,
                        target_tree: TreeId::ROOT,
                        target_node: id,
                        data,
                    });
                }
                element = element.parent_element()?;
            }
        };
        match name {
            "click" => request(Action::Click, None),
            "focusin" => request(Action::Focus, None),
            // Browsers send arrow keys to a control that they cannot adjust themselves.
            "keydown" => {
                let key: &web_sys::KeyboardEvent = event.unchecked_ref();
                let action = match key.key().as_str() {
                    "ArrowUp" | "ArrowRight" => Action::Increment,
                    "ArrowDown" | "ArrowLeft" => Action::Decrement,
                    _ => return None,
                };
                request(action, None)
            }
            _ => {
                let input = event.target()?.dyn_into::<HtmlInputElement>().ok()?;
                let value = input.value();
                let shown = self.entry_of(&input)?.shown.range.as_deref();
                // `change` follows `input` with the same value.
                if shown == Some(&value) {
                    return None;
                }
                let value = ActionData::NumericValue(value.parse().ok()?);
                request(Action::SetValue, Some(value))
            }
        }
    }
    fn entry_of(&self, element: &Element) -> Option<&Entry> {
        let id = element.id().strip_prefix(&self.prefix)?.parse().ok()?;
        self.entries.get(&NodeId(id))
    }
    /// Shows the view's value of a slider again, whether or not the view took the new one.
    pub(super) fn settle(&self, event: &web_sys::Event) {
        if let Some(input) = event
            .target()
            .and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
            && let Some(value) = self.entry_of(&input).and_then(|e| e.shown.range.as_ref())
        {
            input.set_value(value);
        }
    }
}
type Input = HtmlInputElement;

fn write(element: &Element, name: &str, value: Option<&str>) -> Result<(), JsValue> {
    match value {
        Some(value) => element.set_attribute(name, value),
        None => element.remove_attribute(name),
    }
}
impl Drop for Mirror {
    fn drop(&mut self) {
        self.root.remove();
        for (name, prior, ours) in &self.claimed {
            // Unless the page has changed it meanwhile.
            if self.canvas.get_attribute(name) == *ours {
                let _ = write(&self.canvas, name, prior.as_deref());
            }
        }
    }
}

pub(super) enum MirrorError {
    Ui(UiError),
    Dom(JsValue),
}
impl From<UiError> for MirrorError {
    fn from(error: UiError) -> Self {
        Self::Ui(error)
    }
}
impl From<JsValue> for MirrorError {
    fn from(error: JsValue) -> Self {
        Self::Dom(error)
    }
}
