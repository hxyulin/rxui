//! A hidden text field beside the canvas. Browsers offer input methods and software keyboards
//! only to an element that edits text. So it has the focus of the page while an input has the
//! focus of the window.
//!
//! For assistive technology it is that input: it has the same text and selection, so a screen
//! reader can read it by character. The mirror describes it and keeps them up to date. Without the
//! mirror it is empty except during a composition, and so it is for a password.
use super::{
    mirror::describe_element,
    translate::{byte_offset, edit_key, replaced, utf16_offset},
};
use crate::Key;
use std::{
    cell::{Cell, RefCell},
    ops::Range,
};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    CompositionEvent, Document, Event, FocusOptions, HtmlCanvasElement, HtmlElement,
    HtmlInputElement, InputEvent,
};

/// Which element of the host has the focus of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Nothing,
    Canvas,
    Field,
}
/// What the page asks an input to do. Ranges are bytes of [`Field::text`]. None is the selection of
/// the window, which can be newer than that of the field.
#[derive(Debug, PartialEq)]
pub enum Edit {
    /// A text that is not final in place of a range, with the caret at a byte of it.
    Compose(Option<Range<usize>>, String, usize),
    Commit(Option<Range<usize>>, String),
    /// Presses a key, with the modifier for words.
    Key(Key, bool),
    /// Somebody else than the user moved the selection. The caret is the second one.
    Select([usize; 2]),
}
/// Which element an input needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Line,
    Area,
    /// The browser then offers no composition, which would show it, and a password manager can
    /// fill it.
    Password,
}
/// The input of the window that has the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub input: (u32, u32),
    pub kind: Kind,
    /// No software keyboard opens then.
    pub is_read_only: bool,
}
type Attributes = Vec<(&'static str, String)>;

pub struct Field {
    /// Holds the input. The host listens here, because the input is replaced.
    pub frame: HtmlElement,
    /// A `<textarea>` for several lines. All that the host calls exists in both.
    input: RefCell<HtmlInputElement>,
    canvas: HtmlCanvasElement,
    pub holder: Cell<Holder>,
    /// The host itself moves the focus, which is no change for the window.
    pub is_moving: Cell<bool>,
    /// A finger is down. Phones open the keyboard only for a focus that comes on its release.
    pub is_touching: Cell<bool>,
    is_composing: Cell<bool>,
    shown: RefCell<Option<Edit>>,
    session: Cell<Option<Session>>,
    kind: Cell<Kind>,
    /// What the input contains between two edits, and both ends of the selection. The caret is the
    /// second one.
    text: RefCell<(String, [usize; 2])>,
    /// The byte of the document that `text` starts at, if an element has the focus that keeps its
    /// text itself. The field then has the part around the caret.
    piece: Cell<Option<usize>>,
    /// What assistive technology hears about the input. None hides it.
    description: RefCell<Option<Attributes>>,
    /// The element that it reads while the input has the focus.
    active: RefCell<Option<String>>,
    /// Left, top and height in the window of the browser.
    place: Cell<[f64; 3]>,
    /// Where zero is there. An element around the field that is transformed moves it.
    origin: Cell<[f64; 2]>,
}
impl Field {
    /// Adds the field to the page, next to the canvas so that it is reachable where that is.
    pub fn new(canvas: &HtmlCanvasElement) -> Result<Self, JsValue> {
        let document = canvas
            .owner_document()
            .ok_or("the canvas has no document")?;
        let frame: HtmlElement = document.create_element("span")?.unchecked_into();
        // Without a box of its own, it takes no place in the page.
        (frame.style()).set_property_with_priority("display", "contents", "important")?;
        let input = create(&document, Kind::Line)?;
        frame.append_child(&input)?;
        canvas.after_with_node_1(&frame)?;
        Ok(Self {
            frame,
            input: RefCell::new(input),
            canvas: canvas.clone(),
            holder: Cell::new(Holder::Nothing),
            is_moving: Cell::new(false),
            is_touching: Cell::new(false),
            is_composing: Cell::new(false),
            shown: RefCell::default(),
            session: Cell::new(None),
            kind: Cell::default(),
            text: RefCell::default(),
            piece: Cell::new(None),
            description: RefCell::default(),
            active: RefCell::default(),
            place: Cell::new([f64::NAN; 3]),
            origin: Cell::default(),
        })
    }
    pub fn input(&self) -> HtmlInputElement {
        self.input.borrow().clone()
    }
    /// The text that ranges of an [`Edit`] belong to.
    pub fn text(&self) -> String {
        self.text.borrow().0.clone()
    }
    /// Puts a new input beside the old one, which the caller removes. A password manager keeps the
    /// element that it saw and fills it later, when another control can have the focus.
    fn renew(&self, kind: Kind) -> Result<HtmlInputElement, JsValue> {
        let old = self.input();
        let document = old.owner_document().ok_or("the input has no document")?;
        let new = create(&document, kind)?;
        if let Some(description) = &*self.description.borrow() {
            old.remove_attribute("id")?;
            describe_element(&new, &[], description)?;
            new.remove_attribute("aria-hidden")?;
        }
        if let Some(active) = &*self.active.borrow() {
            new.set_attribute("aria-activedescendant", active)?;
        }
        self.frame.append_child(&new)?;
        self.input.replace(new);
        self.kind.set(kind);
        self.place.set([f64::NAN; 3]);
        self.reset();
        Ok(old)
    }
    /// Describes the input to assistive technology with these attributes, or hides and empties it.
    pub fn describe(&self, new: Option<Attributes>) -> Result<(), JsValue> {
        let input = self.input();
        let old = self.description.replace(new);
        let new = self.description.borrow();
        let slice = |all: &Option<Attributes>| all.clone().unwrap_or_default();
        describe_element(&input, &slice(&old), &slice(&new))?;
        match (old.is_some(), new.is_some()) {
            (false, true) => {
                // The text comes now, and the one of another input has to go.
                self.text.take();
                self.reset();
                input.remove_attribute("aria-hidden")
            }
            (true, false) => {
                self.text.take();
                self.clear();
                input.set_attribute("aria-hidden", "true")
            }
            _ => Ok(()),
        }
    }
    /// Names the element that assistive technology reads while the input has the focus.
    pub fn point_at(&self, active: Option<String>) -> Result<(), JsValue> {
        if *self.active.borrow() == active {
            return Ok(());
        }
        let input = self.input();
        match &active {
            Some(name) => input.set_attribute("aria-activedescendant", name)?,
            None => input.remove_attribute("aria-activedescendant")?,
        }
        self.active.replace(active);
        Ok(())
    }
    /// Where the text starts in the document of an element that keeps it itself.
    pub fn piece(&self) -> Option<usize> {
        self.piece.get()
    }
    /// Shows the part of a document around the caret, with the byte that it starts at, or nothing
    /// if no element with a document has the focus.
    pub fn fill_piece(&self, new: Option<(usize, String, [usize; 2])>) -> Result<(), JsValue> {
        match new {
            Some(_) if self.is_composing.get() => Ok(()),
            Some((start, text, selection)) => {
                self.piece.set(Some(start));
                self.fill(&text, selection)
            }
            None => {
                // Only the mirror gives the text of an input.
                if self.piece.take().is_some() && self.description.borrow().is_none() {
                    self.text.take();
                    self.clear();
                }
                Ok(())
            }
        }
    }
    /// Shows the text of the window with both ends of its selection. A composition goes on.
    pub fn fill(&self, text: &str, selection: [usize; 2]) -> Result<(), JsValue> {
        if self.is_composing.get() {
            return Ok(());
        }
        let is_same = self.text.borrow().0 == text;
        if !is_same {
            self.input().set_value(text);
            self.text.borrow_mut().0 = text.to_owned();
        }
        let old = std::mem::replace(&mut self.text.borrow_mut().1, selection);
        if !is_same || old != selection {
            self.select()?;
        }
        Ok(())
    }
    /// Selects what the window has selected. Safari would move the focus here without the first
    /// question.
    fn select(&self) -> Result<(), JsValue> {
        if self.holder.get() != Holder::Field {
            return Ok(());
        }
        let (text, ends) = &*self.text.borrow();
        let [anchor, caret] = ends.map(|at| utf16_offset(text, at));
        let direction = if caret < anchor {
            "backward"
        } else {
            "forward"
        };
        self.input().set_selection_range_with_direction(
            anchor.min(caret),
            anchor.max(caret),
            direction,
        )
    }
    /// Gives the focus of the page to the element that the window needs, with the caret in CSS
    /// pixels. It stays where it is if it is elsewhere on the page.
    pub fn sync(&self, session: Option<Session>, caret: Option<[f32; 4]>) -> Result<(), JsValue> {
        if self.holder.get() == Holder::Nothing || self.is_touching.get() {
            return Ok(());
        }
        let before = self.session.replace(session);
        if before != session && self.is_composing.get() {
            self.clear();
            self.refocus()?;
        }
        let was_password = self.kind.get() == Kind::Password && before != session;
        let Some(session) = session else {
            self.focus(Holder::Canvas)?;
            if was_password {
                self.renew(Kind::Line)?.remove();
            }
            return Ok(());
        };
        let old = if was_password || session.kind != self.kind.get() {
            let old = self.renew(session.kind)?;
            // The new one still needs the focus that the old one has.
            if self.holder.get() == Holder::Field {
                self.holder.set(Holder::Canvas);
            }
            Some(old)
        } else {
            None
        };
        let input = self.input();
        if input.read_only() != session.is_read_only {
            input.set_read_only(session.is_read_only);
        }
        if let Some([x, y, _, height]) = caret {
            let canvas = self.canvas.get_bounding_client_rect();
            let place = [
                canvas.left() + f64::from(x),
                canvas.top() + f64::from(y),
                f64::from(height),
            ];
            if self.place.replace(place) != place {
                self.move_to(place)?;
            }
        }
        self.focus(Holder::Field)?;
        if let Some(old) = old {
            old.remove();
        }
        Ok(())
    }
    fn move_to(&self, [left, top, height]: [f64; 3]) -> Result<(), JsValue> {
        let input = self.input();
        let style = input.style();
        style.set_property("height", &format!("{height}px"))?;
        // The second time only runs if the origin was wrong.
        for _ in 0..2 {
            let [x, y] = self.origin.get();
            style.set_property("left", &format!("{}px", left - x))?;
            style.set_property("top", &format!("{}px", top - y))?;
            let at = input.get_bounding_client_rect();
            let off = [at.left() - left, at.top() - top];
            if off.iter().all(|off| off.abs() < 0.5) {
                break;
            }
            self.origin.set([x + off[0], y + off[1]]);
        }
        Ok(())
    }
    /// Focuses the field again: a tap opens a software keyboard that the user has closed.
    pub fn refocus(&self) -> Result<(), JsValue> {
        if self.holder.get() != Holder::Field {
            return Ok(());
        }
        self.is_moving.set(true);
        let left = self.input().blur();
        self.is_moving.set(false);
        left?;
        self.holder.set(Holder::Canvas);
        self.focus(Holder::Field)
    }
    /// Takes the focus back from the mirror, whose elements never keep it.
    pub fn regain(&self) -> Result<(), JsValue> {
        let holder = self.holder.replace(Holder::Nothing);
        self.focus(holder)
    }
    /// Whether the canvas or the field has the focus of the page.
    pub fn has_page_focus(&self) -> bool {
        let root = self.canvas.get_root_node();
        let active = web_sys::js_sys::Reflect::get(&root, &"activeElement".into());
        active.is_ok_and(|active| {
            let is = |element: &HtmlElement| web_sys::js_sys::Object::is(&active, element);
            is(&self.canvas) || is(&self.input())
        })
    }
    fn focus(&self, holder: Holder) -> Result<(), JsValue> {
        if self.holder.replace(holder) == holder {
            return Ok(());
        }
        let input = self.input();
        let element: &HtmlElement = match holder {
            Holder::Field => &input,
            _ => &self.canvas,
        };
        let options = FocusOptions::new();
        options.set_prevent_scroll(true);
        self.is_moving.set(true);
        let focused = element.focus_with_options(&options);
        self.is_moving.set(false);
        focused?;
        self.select()
    }
    /// Forgets the composition. Later events of it do nothing.
    pub fn clear(&self) {
        self.is_composing.set(false);
        self.shown.take();
        self.reset();
    }
    /// Takes back what the browser wrote. The window writes the new text.
    fn reset(&self) {
        self.input().set_value(&self.text.borrow().0);
        // A browser that refuses this only reads the caret at another place.
        self.select().ok();
    }
    /// What the browser changed, and the caret in the new part.
    fn change(&self) -> (Option<Range<usize>>, String, usize) {
        let (old, [a, b]) = &*self.text.borrow();
        let input = self.input();
        let new = input.value();
        let selected = *a.min(b)..*a.max(b);
        let (range, part) = replaced(old, selected.clone(), &new);
        let caret = input.selection_end().ok().flatten();
        let caret = caret.map_or(new.len(), |at| byte_offset(&new, at));
        let caret = caret.saturating_sub(range.start).min(part.len());
        ((range != selected).then_some(range), part.to_owned(), caret)
    }
    /// The edit that an event of the field asks for.
    pub fn edit(&self, name: &str, event: &Event) -> Option<Edit> {
        match name {
            "compositionstart" => {
                self.shown.take();
                self.is_composing.set(true);
                None
            }
            "compositionend" => {
                let was_composing = self.is_composing.get();
                let (range, text, _) = self.change();
                self.clear();
                let event: &CompositionEvent = event.unchecked_ref();
                let text = match text.is_empty() {
                    // The browser has not written it yet.
                    true => event.data().unwrap_or_default(),
                    false => text,
                };
                was_composing.then(|| match text.is_empty() {
                    true => Edit::Compose(range, String::new(), 0),
                    false => Edit::Commit(range, text),
                })
            }
            // The caret moves after `input`.
            "input" | "selectionchange" if self.is_composing.get() => {
                let (range, text, caret) = self.change();
                let new = || Edit::Compose(range.clone(), text.clone(), caret);
                if self.shown.borrow().as_ref() == Some(&new()) {
                    return None;
                }
                self.shown.replace(Some(new()));
                Some(new())
            }
            // Text that the browser wrote without asking first, such as dictation, a corrected
            // word, or what assistive technology sets.
            "input" => {
                if self.input().value() == self.text.borrow().0 {
                    return None;
                }
                let (range, text, _) = self.change();
                self.reset();
                // The page or an extension can write while the field has no focus.
                (self.holder.get() == Holder::Field).then_some(Edit::Commit(range, text))
            }
            "selectionchange" if self.holder.get() == Holder::Field => {
                let input = self.input();
                let (text, ours) = &*self.text.borrow();
                let at = |at: Result<Option<u32>, JsValue>| Some(byte_offset(text, at.ok()??));
                let mut ends = [at(input.selection_start())?, at(input.selection_end())?];
                if ends == [ours[0].min(ours[1]), ours[0].max(ours[1])] || input.value() != *text {
                    return None;
                }
                if input.selection_direction().ok().flatten().as_deref() == Some("backward") {
                    ends.reverse();
                }
                Some(Edit::Select(ends))
            }
            // Software keyboards tell no usable key, only the edit.
            "beforeinput" if !self.is_composing.get() && event.cancelable() => {
                let input: &InputEvent = event.unchecked_ref();
                let kind = input.input_type();
                let edit = match kind.as_str() {
                    "insertText" => {
                        Edit::Commit(None, input.data().filter(|text| !text.is_empty())?)
                    }
                    kind => {
                        let (key, by_word) = edit_key(kind)?;
                        Edit::Key(key, by_word)
                    }
                };
                event.prevent_default();
                Some(edit)
            }
            _ => None,
        }
    }
}
fn create(document: &Document, kind: Kind) -> Result<HtmlInputElement, JsValue> {
    let tag = if kind == Kind::Area {
        "textarea"
    } else {
        "input"
    };
    let input: HtmlInputElement = document.create_element(tag)?.unchecked_into();
    match kind {
        Kind::Line => input.set_attribute("type", "text")?,
        Kind::Password => input.set_attribute("type", "password")?,
        // Without this, a long text in a narrow field is slow.
        Kind::Area => input.set_attribute("wrap", "off")?,
    }
    for (name, value) in [
        ("tabindex", "-1"),
        ("autocomplete", "off"),
        ("autocapitalize", "off"),
        ("autocorrect", "off"),
        ("spellcheck", "false"),
        // Not a field of the form around the canvas.
        ("form", ""),
        ("aria-hidden", "true"),
    ] {
        input.set_attribute(name, value)?;
    }
    for (name, value) in [
        ("position", "fixed"),
        ("width", "1px"),
        ("min-width", "0"),
        ("min-height", "0"),
        ("margin", "0"),
        ("padding", "0"),
        ("border", "0"),
        ("outline", "none"),
        ("opacity", "0"),
        ("pointer-events", "none"),
        ("resize", "none"),
        ("overflow", "hidden"),
        // Phones zoom the page into a field with smaller text.
        ("font-size", "16px"),
    ] {
        (input.style()).set_property_with_priority(name, value, "important")?;
    }
    Ok(input)
}
impl Drop for Field {
    fn drop(&mut self) {
        self.frame.remove();
    }
}
