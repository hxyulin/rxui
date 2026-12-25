//! A hidden text field beside the canvas. Browsers offer input methods and software
//! keyboards only to an element that edits text, so it has the page's focus while text in
//! the view has the view's focus. It stays empty except during a composition.
use super::byte_offset;
use crate::{Bounds, ElementId, TextInputEvent};
use std::cell::{Cell, RefCell};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, FocusOptions, HtmlCanvasElement, HtmlElement, HtmlInputElement, js_sys};

/// What the view's focus needs from the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    /// Key events only, so no input method takes the keys of shortcuts.
    #[default]
    Keys,
    /// Selectable text that takes no input, so no software keyboard opens.
    Read,
    /// Editable text without composition, which would show the secret.
    Password,
    Edit,
}
/// The view's text focus after input or a frame.
#[derive(Clone, Copy, Default)]
pub(super) struct TextFocus {
    pub mode: Mode,
    /// Focused element and [`Ui::ime_reset_revision`](crate::Ui::ime_reset_revision): a
    /// change ends the composition.
    pub session: (Option<ElementId>, u64),
    /// Caret in canvas units, where the browser shows candidates.
    pub caret: Option<Bounds>,
}
/// Which of the host's elements has the page's focus.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Holder {
    Nothing,
    Canvas,
    Field,
}

type Preedit = (String, Option<(usize, usize)>);

pub(super) struct Field {
    /// Holds the input. The host listens here, because the input is replaced.
    pub frame: HtmlElement,
    input: RefCell<HtmlInputElement>,
    canvas: HtmlCanvasElement,
    pub holder: Cell<Holder>,
    /// The host itself moves focus, which is no focus change for the view.
    pub moving: Cell<bool>,
    /// A finger is down. Phones open the keyboard only for a focus change on release.
    pub touching: Cell<bool>,
    composing: Cell<bool>,
    preedit: RefCell<Preedit>,
    mode: Cell<Mode>,
    session: Cell<(Option<ElementId>, u64)>,
    /// What assistive technology is told about the focused text.
    description: RefCell<Vec<(&'static str, String)>>,
    /// Applied position in the window, and height.
    place: Cell<[f64; 3]>,
    /// Where `left: 0; top: 0` is in the window. A transformed ancestor moves it.
    origin: Cell<[f64; 2]>,
}
impl Field {
    /// Adds the field to the page, next to the canvas so it is reachable where that is.
    pub(super) fn new(canvas: &HtmlCanvasElement) -> Result<Self, JsValue> {
        let document = canvas
            .owner_document()
            .ok_or("the canvas has no document")?;
        let frame: HtmlElement = document.create_element("span")?.unchecked_into();
        // No box of its own, so it takes no place in the page's layout.
        frame
            .style()
            .set_property_with_priority("display", "contents", "important")?;
        let input = Self::create_input(&document)?;
        frame.append_child(&input)?;
        canvas.after_with_node_1(&frame)?;
        Ok(Self {
            frame,
            input: RefCell::new(input),
            canvas: canvas.clone(),
            holder: Cell::new(Holder::Nothing),
            moving: Cell::new(false),
            touching: Cell::new(false),
            composing: Cell::new(false),
            preedit: RefCell::default(),
            mode: Cell::default(),
            session: Cell::default(),
            description: RefCell::default(),
            place: Cell::new([f64::NAN; 3]),
            origin: Cell::default(),
        })
    }
    pub(super) fn input(&self) -> HtmlInputElement {
        self.input.borrow().clone()
    }
    fn create_input(document: &Document) -> Result<HtmlInputElement, JsValue> {
        let input: HtmlInputElement = document.create_element("input")?.unchecked_into();
        for (name, value) in [
            ("type", "text"),
            ("tabindex", "-1"),
            ("autocomplete", "off"),
            ("autocapitalize", "off"),
            ("autocorrect", "off"),
            ("spellcheck", "false"),
            ("enterkeyhint", "enter"),
            // Without the focus it is no control of the page.
            ("aria-hidden", "true"),
        ] {
            input.set_attribute(name, value)?;
        }
        let style = input.style();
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
            style.set_property_with_priority(name, value, "important")?;
        }
        Ok(input)
    }
    /// Puts a new input beside the old one, which the caller removes. A password manager keeps
    /// the element it was offered and fills it later, when another control may have the focus.
    fn renew(&self) -> Result<HtmlInputElement, JsValue> {
        let old = self.input();
        let document = old.owner_document().ok_or("the input has no document")?;
        let new = Self::create_input(&document)?;
        for (name, value) in self.description.borrow().iter() {
            new.set_attribute(name, value)?;
        }
        self.frame.append_child(&new)?;
        self.input.replace(new);
        self.mode.take();
        self.place.set([f64::NAN; 3]);
        Ok(old)
    }
    /// Describes the focused control to assistive technology with these attributes.
    pub(super) fn describe(&self, next: Vec<(&'static str, String)>) -> Result<(), JsValue> {
        let input = self.input();
        let mut old = self.description.borrow_mut();
        for (name, _) in old.iter() {
            if !next.iter().any(|(n, _)| n == name) {
                input.remove_attribute(name)?;
            }
        }
        for new in &next {
            if !old.contains(new) {
                input.set_attribute(new.0, &new.1)?;
            }
        }
        *old = next;
        Ok(())
    }
    /// Shows the input to assistive technology, or hides it unless it still has the focus.
    pub(super) fn expose(&self, exposed: bool) -> Result<(), JsValue> {
        if exposed {
            self.input().remove_attribute("aria-hidden")
        } else if self.active(&self.input()) {
            Ok(())
        } else {
            self.input().set_attribute("aria-hidden", "true")
        }
    }
    /// Gives the page's focus to the element that the view's focus needs. Leaves it alone
    /// while it is elsewhere on the page.
    pub(super) fn sync(&self, focus: &TextFocus) -> Result<(), JsValue> {
        if self.holder.get() == Holder::Nothing || self.touching.get() {
            return Ok(());
        }
        let before = self.session.replace(focus.session);
        let password_left = self.mode.get() == Mode::Password
            && (focus.mode != Mode::Password || before.0 != focus.session.0);
        if before != focus.session && self.composing.get() {
            self.clear();
            self.refocus()?;
        }
        if focus.mode == Mode::Keys {
            self.focus(Holder::Canvas)?;
            if password_left {
                self.renew()?.remove();
            }
            return Ok(());
        }
        let old = if password_left {
            let old = self.renew()?;
            // The new input still needs the focus that the old one has.
            if self.holder.get() == Holder::Field {
                self.holder.set(Holder::Canvas);
            }
            Some(old)
        } else {
            None
        };
        if self.mode.replace(focus.mode) != focus.mode {
            self.input().set_read_only(focus.mode == Mode::Read);
            self.input().set_type(if focus.mode == Mode::Password {
                "password"
            } else {
                "text"
            });
        }
        if let Some(caret) = focus.caret {
            let canvas = self.canvas.get_bounding_client_rect();
            let place = [
                canvas.left() + f64::from(caret.x),
                canvas.top() + f64::from(caret.y),
                f64::from(caret.height),
            ];
            if self.place.replace(place) != place {
                self.place(place)?;
            }
        }
        self.focus(Holder::Field)?;
        if let Some(old) = old {
            old.remove();
        }
        Ok(())
    }
    fn place(&self, [left, top, height]: [f64; 3]) -> Result<(), JsValue> {
        let style = self.input().style();
        style.set_property("height", &format!("{height}px"))?;
        // The second pass runs only when the origin was wrong.
        for _ in 0..2 {
            let [x, y] = self.origin.get();
            style.set_property("left", &format!("{}px", left - x))?;
            style.set_property("top", &format!("{}px", top - y))?;
            let at = self.input().get_bounding_client_rect();
            let off = [at.left() - left, at.top() - top];
            if off.iter().all(|off| off.abs() < 0.5) {
                break;
            }
            self.origin.set([x + off[0], y + off[1]]);
        }
        Ok(())
    }
    /// Focuses the field again where it already has focus: a tap opens a software keyboard
    /// that the user has closed.
    pub(super) fn refocus(&self) -> Result<(), JsValue> {
        if self.holder.get() != Holder::Field {
            return Ok(());
        }
        self.moving.set(true);
        let blurred = self.input().blur();
        self.moving.set(false);
        blurred?;
        self.holder.set(Holder::Canvas);
        self.focus(Holder::Field)
    }
    /// Takes the focus back from the mirror, whose elements never keep it.
    pub(super) fn regain(&self) -> Result<(), JsValue> {
        let holder = self.holder.replace(Holder::Nothing);
        self.focus(holder)
    }
    fn focus(&self, holder: Holder) -> Result<(), JsValue> {
        if self.holder.replace(holder) == holder {
            return Ok(());
        }
        let options = FocusOptions::new();
        options.set_prevent_scroll(true);
        self.moving.set(true);
        let focused = if holder == Holder::Field {
            self.expose(true)
                .and_then(|()| self.input().focus_with_options(&options))
        } else {
            (self.canvas.focus_with_options(&options)).and_then(|()| self.expose(false))
        };
        self.moving.set(false);
        focused
    }
    /// Whether the page's focus is on the canvas or the field, also while the window itself
    /// has none, as during a permission prompt.
    pub(super) fn keeps_focus(&self) -> bool {
        self.active(&self.canvas) || self.active(&self.input())
    }
    fn active(&self, element: &HtmlElement) -> bool {
        let root = self.canvas.get_root_node();
        js_sys::Reflect::get(&root, &"activeElement".into())
            .is_ok_and(|active| js_sys::Object::is(&active, element))
    }
    /// Forgets the composition. Later events of it are ignored.
    pub(super) fn clear(&self) {
        self.composing.set(false);
        self.preedit.take();
        self.input().set_value("");
    }
    /// The edit that an event of the field asks for.
    pub(super) fn edit(&self, name: &str, event: &web_sys::Event) -> Option<TextInputEvent> {
        match name {
            "compositionstart" => {
                self.preedit.take();
                self.composing.set(true);
                None
            }
            "compositionend" => {
                let active = self.composing.get();
                self.clear();
                let event: &web_sys::CompositionEvent = event.unchecked_ref();
                active.then(|| match event.data() {
                    Some(text) if !text.is_empty() => TextInputEvent::Commit(text),
                    _ => TextInputEvent::CancelComposition,
                })
            }
            // The caret inside the preedit moves after `input`.
            "input" | "selectionchange" if self.composing.get() => {
                let next = self.read_preedit();
                if *self.preedit.borrow() == next {
                    return None;
                }
                *self.preedit.borrow_mut() = next.clone();
                let (text, cursor) = next;
                Some(TextInputEvent::Preedit { text, cursor })
            }
            // Text the browser wrote without asking first, such as dictation.
            "input" => {
                let text = self.input().value();
                self.clear();
                // The page or an extension may write while the field has no focus.
                (!text.is_empty() && self.holder.get() == Holder::Field)
                    .then_some(TextInputEvent::Insert(text))
            }
            // Software keyboards report no usable key, only the edit. Chromium sends this for a
            // read-only input too, where canceling it would keep Space from scrolling the page.
            "beforeinput"
                if !self.composing.get() && !self.input().read_only() && event.cancelable() =>
            {
                let input: &web_sys::InputEvent = event.unchecked_ref();
                let edit = super::input_edit(&input.input_type(), input.data())?;
                event.prevent_default();
                Some(edit)
            }
            _ => None,
        }
    }
    fn read_preedit(&self) -> Preedit {
        let text = self.input().value();
        // The view refuses control characters, which no input method shows.
        if text.contains(char::is_control) {
            return (text.replace(char::is_control, ""), None);
        }
        let offset = |at: Result<Option<u32>, JsValue>| Some(byte_offset(&text, at.ok()??));
        let start = offset(self.input().selection_start());
        let cursor = start.zip(offset(self.input().selection_end()));
        (text, cursor)
    }
}
impl Drop for Field {
    fn drop(&mut self) {
        self.frame.remove();
    }
}
