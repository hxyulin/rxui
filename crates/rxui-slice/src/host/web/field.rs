//! A hidden text field beside the canvas. Browsers offer input methods and software keyboards
//! only to an element that edits text. So it has the focus of the page while an input has the
//! focus of the window. It is empty except during a composition.
//!
//! This is the field of 0.2 without passwords and texts that cannot change, which the core does
//! not have yet.
use super::translate::{byte_offset, edit_key};
use crate::Key;
use std::cell::{Cell, RefCell};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    CompositionEvent, Event, FocusOptions, HtmlCanvasElement, HtmlElement, HtmlInputElement,
    InputEvent,
};

/// Which element of the host has the focus of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Nothing,
    Canvas,
    Field,
}
/// What the page asks an input to do.
#[derive(Debug)]
pub enum Edit {
    /// A text that is not final, with the caret at a byte of it.
    Compose(String, usize),
    Commit(String),
    /// Presses a key, with the modifier for words.
    Key(Key, bool),
}
/// The input of the window that has the focus.
type Session = Option<(u32, u32)>;

pub struct Field {
    /// The host listens here.
    pub input: HtmlInputElement,
    canvas: HtmlCanvasElement,
    pub holder: Cell<Holder>,
    /// The host itself moves the focus, which is no change for the window.
    pub is_moving: Cell<bool>,
    /// A finger is down. Phones open the keyboard only for a focus that comes on its release.
    pub is_touching: Cell<bool>,
    is_composing: Cell<bool>,
    shown: RefCell<(String, usize)>,
    session: Cell<Session>,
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
        let input: HtmlInputElement = document.create_element("input")?.unchecked_into();
        for (name, value) in [
            ("type", "text"),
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
            ("margin", "0"),
            ("padding", "0"),
            ("border", "0"),
            ("outline", "none"),
            ("opacity", "0"),
            ("pointer-events", "none"),
            // Phones zoom the page into a field with smaller text.
            ("font-size", "16px"),
        ] {
            (input.style()).set_property_with_priority(name, value, "important")?;
        }
        canvas.after_with_node_1(&input)?;
        Ok(Self {
            input,
            canvas: canvas.clone(),
            holder: Cell::new(Holder::Nothing),
            is_moving: Cell::new(false),
            is_touching: Cell::new(false),
            is_composing: Cell::new(false),
            shown: RefCell::default(),
            session: Cell::new(None),
            place: Cell::new([f64::NAN; 3]),
            origin: Cell::default(),
        })
    }
    /// Gives the focus of the page to the element that the window needs, with the caret in CSS
    /// pixels. It stays where it is if it is elsewhere on the page.
    pub fn sync(&self, session: Session, caret: Option<[f32; 4]>) -> Result<(), JsValue> {
        if self.holder.get() == Holder::Nothing || self.is_touching.get() {
            return Ok(());
        }
        if self.session.replace(session) != session && self.is_composing.get() {
            self.clear();
            self.refocus()?;
        }
        if session.is_none() {
            return self.focus(Holder::Canvas);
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
        self.focus(Holder::Field)
    }
    fn move_to(&self, [left, top, height]: [f64; 3]) -> Result<(), JsValue> {
        let style = self.input.style();
        style.set_property("height", &format!("{height}px"))?;
        // The second time only runs if the origin was wrong.
        for _ in 0..2 {
            let [x, y] = self.origin.get();
            style.set_property("left", &format!("{}px", left - x))?;
            style.set_property("top", &format!("{}px", top - y))?;
            let at = self.input.get_bounding_client_rect();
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
        let left = self.input.blur();
        self.is_moving.set(false);
        left?;
        self.holder.set(Holder::Canvas);
        self.focus(Holder::Field)
    }
    fn focus(&self, holder: Holder) -> Result<(), JsValue> {
        if self.holder.replace(holder) == holder {
            return Ok(());
        }
        let element: &HtmlElement = match holder {
            Holder::Field => &self.input,
            _ => &self.canvas,
        };
        let options = FocusOptions::new();
        options.set_prevent_scroll(true);
        self.is_moving.set(true);
        let focused = element.focus_with_options(&options);
        self.is_moving.set(false);
        focused
    }
    /// Forgets the composition. Later events of it do nothing.
    pub fn clear(&self) {
        self.is_composing.set(false);
        self.shown.take();
        self.input.set_value("");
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
                self.clear();
                let event: &CompositionEvent = event.unchecked_ref();
                was_composing.then(|| match event.data() {
                    Some(text) if !text.is_empty() => Edit::Commit(text),
                    _ => Edit::Compose(String::new(), 0),
                })
            }
            // The caret moves after `input`.
            "input" | "selectionchange" if self.is_composing.get() => {
                let text = self.input.value();
                let caret = self.input.selection_end().ok().flatten();
                let caret = caret.map_or(text.len(), |at| byte_offset(&text, at));
                let new = (text, caret);
                if *self.shown.borrow() == new {
                    return None;
                }
                self.shown.replace(new.clone());
                Some(Edit::Compose(new.0, new.1))
            }
            // Text that the browser wrote without asking first, such as dictation.
            "input" => {
                let text = self.input.value();
                self.clear();
                // The page or an extension can write while the field has no focus.
                (!text.is_empty() && self.holder.get() == Holder::Field)
                    .then_some(Edit::Commit(text))
            }
            // Software keyboards tell no usable key, only the edit.
            "beforeinput" if !self.is_composing.get() && event.cancelable() => {
                let input: &InputEvent = event.unchecked_ref();
                let kind = input.input_type();
                let edit = match kind.as_str() {
                    "insertText" => Edit::Commit(input.data().filter(|text| !text.is_empty())?),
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
impl Drop for Field {
    fn drop(&mut self) {
        self.input.remove();
    }
}
