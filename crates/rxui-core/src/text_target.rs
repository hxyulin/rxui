//! Typed text for an element that keeps its text itself, such as the canvas of an editor.
//!
//! The application has the document. This knows only what an input method composes, asks for the
//! text around the caret, and finds places in the lines that the canvas drew. It is in the
//! [`Access`](crate::access::Access) of an element, so other elements pay nothing for it.
//!
//! There are two ways to count. A position in the document leaves out what is composed. A shown one
//! has it at its place, which is what systems ask for. Only [`Window`] functions for hosts use it.
use crate::{
    access::Placed,
    entity::Cx,
    follow::{self, Follower, Track},
    input::{Data, EventState, Named, On},
    style::Look,
    text_line::{DocumentLine, line_with, position_at},
    tree::Tree,
    view::{Element, Ui},
    window::Window,
};
use std::{
    borrow::Cow,
    cell::RefCell,
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

/// What a keyboard, an input method or a screen reader does with the text of an element. See
/// [`Element::on_text`](crate::Element::on_text).
///
/// All positions are bytes of the document, as the application counts them in
/// [`TextContext`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextEvent {
    /// Replace a part of the document, and put the caret after the new text. This is a typed
    /// letter, the result of an input method, an emoji or a dictated sentence. What was composed
    /// is over.
    Insert {
        /// The new text. It is empty if the system only deletes something.
        text: String,
        /// What it replaces. This is the selection, unless the system chose another part, such as
        /// the letter before the caret that gets an accent. An editor with several carets inserts
        /// at all of them if this is the selection.
        range: Range<usize>,
    },
    /// Show an unfinished text in place of a part of the document, usually with a line below it.
    /// The document stays as it is. Each event replaces the text of the one before, and an empty
    /// text ends it.
    Compose {
        /// The text of the input method.
        text: String,
        /// The part of `text` that the input method works on, or its caret if this is empty.
        selection: Range<usize>,
        /// What it hides. Usually the selection.
        range: Range<usize>,
    },
    /// Select a part of the document. A screen reader or an input method asks for this.
    Select {
        /// The end that stays.
        anchor: usize,
        /// The end with the caret.
        caret: usize,
    },
}

/// Tells the system what is around the caret. See
/// [`Element::text_context`](crate::Element::text_context).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextContext {
    pub(crate) start: usize,
    pub(crate) text: String,
    pub(crate) anchor: usize,
    pub(crate) caret: usize,
    caret_rect: Option<[f32; 4]>,
}
impl TextContext {
    /// A piece of the document with the caret in it, usually its line, and the byte of the
    /// document that it starts with.
    ///
    /// Input methods use it to choose words, and press and hold to replace the letter before the
    /// caret. A few hundred bytes are enough. A long piece costs time with each key.
    pub fn text(&mut self, start: usize, text: &str) -> &mut Self {
        self.start = start;
        self.text.clear();
        self.text.push_str(text);
        self
    }
    /// The ends of the selection in the document. Both are the caret if nothing is selected. The
    /// anchor can be outside of the piece.
    pub fn select(&mut self, anchor: usize, caret: usize) -> &mut Self {
        (self.anchor, self.caret) = (anchor, caret);
        self
    }
    /// Left, top, width and height of the caret from the left top of the element. The window of an
    /// input method is next to it. Without this, it is in the
    /// [document lines](crate::Canvas::document_line) of the canvas.
    pub fn caret_rect(&mut self, rect: [f32; 4]) -> &mut Self {
        self.caret_rect = Some(rect);
        self
    }
    pub(crate) fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
}

/// The unfinished text of an input method.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Composition {
    text: String,
    selection: Range<usize>,
    /// The part of the document that the system chose for it. Otherwise it is at the selection.
    range: Option<Range<usize>>,
}
/// Tells what is around the caret.
type Describe = Rc<dyn Fn(&mut TextContext)>;
/// What an application wrote about the text of an element.
#[derive(Clone, Default)]
pub(crate) struct TextTarget {
    context: Option<Describe>,
    document: Option<Rc<dyn Fn() -> String>>,
    accepts: Option<Rc<dyn Fn() -> bool>>,
    /// It moves along if the element gets other functions.
    composition: Rc<RefCell<Option<Composition>>>,
}
impl TextTarget {
    /// The element got other functions in place of `old`.
    pub fn replaces(&mut self, old: &Self) {
        self.composition = old.composition.clone();
    }
    /// Runs what tells the text, for what it reads.
    pub fn follow(&self) {
        if let Some(run) = &self.context {
            let run = AssertUnwindSafe(|| run(&mut TextContext::default()));
            catch_unwind(run).ok();
        }
    }
    /// Whether it takes text now.
    pub fn accepts(&self) -> bool {
        let Some(accepts) = &self.accepts else {
            return true;
        };
        quietly(|| accepts()).unwrap_or(false)
    }
    #[cfg(feature = "accessibility")]
    pub fn document(&self) -> Option<String> {
        let read = self.document.as_ref()?;
        quietly(|| read())
    }
    pub fn context(&self) -> TextContext {
        let mut context = TextContext::default();
        if let Some(run) = &self.context
            && quietly(|| run(&mut context)).is_none()
        {
            context = TextContext::default();
        }
        context
    }
}
/// Runs a function of the application that nothing follows here.
fn quietly<R>(f: impl FnOnce() -> R) -> Option<R> {
    let nobody = Follower::NOBODY;
    let run = AssertUnwindSafe(|| follow::run(nobody, nobody, Track::Off, f).0);
    let result = catch_unwind(run);
    if result.is_err() {
        log::error!("a function about the text of an element panicked");
    }
    result.ok()
}

/// What the system can know about the text with the focus. Positions are shown ones.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TextState {
    /// The position that `text` starts at.
    pub start: usize,
    pub text: String,
    pub anchor: usize,
    pub caret: usize,
    /// The part that an input method composes.
    pub composition: Option<Range<usize>>,
}
/// The most bytes before and after the caret in a [`TextState`]. Wayland takes 4000 together.
const MOST_AROUND: usize = 1500;
impl TextState {
    /// Leaves out what is far from the caret.
    fn cut(mut self) -> Self {
        let caret = self.caret.saturating_sub(self.start).min(self.text.len());
        let from = self
            .text
            .floor_char_boundary(caret.saturating_sub(MOST_AROUND));
        let to = (self.text).floor_char_boundary(caret.saturating_add(MOST_AROUND));
        self.text.truncate(to);
        self.text.drain(..from);
        self.start += from;
        self
    }
    /// The text as the application has it, with the caret where the composition is. Wayland asks
    /// for this. The ends of the selection are inside of the text.
    #[cfg(any(
        all(target_os = "linux", feature = "native"),
        all(target_arch = "wasm32", feature = "web"),
        test
    ))]
    pub fn without_composition(mut self) -> Self {
        if let Some(range) = self.composition.take() {
            let [from, to] = [range.start, range.end].map(|at| self.inside(at));
            self.text.replace_range(from..to, "");
            (self.anchor, self.caret) = (range.start, range.start);
        }
        [self.anchor, self.caret] =
            [self.anchor, self.caret].map(|at| self.start + self.inside(at));
        self
    }
    /// The selection with some bytes before it and after it.
    #[cfg(any(all(target_os = "linux", feature = "native"), test))]
    pub fn around_selection(&self, [before, after]: [usize; 2]) -> Range<usize> {
        let [first, last] = [self.anchor.min(self.caret), self.anchor.max(self.caret)];
        let from = self.inside(first.saturating_sub(before));
        self.start + from..self.start + self.inside(last.saturating_add(after))
    }
    /// The byte of the text for a position, or the closest one.
    #[cfg(any(
        all(target_os = "linux", feature = "native"),
        all(target_arch = "wasm32", feature = "web"),
        test
    ))]
    fn inside(&self, at: usize) -> usize {
        (self.text).floor_char_boundary(at.saturating_sub(self.start))
    }
}
/// A copy of what the system can ask about the text with the focus. Hosts answer from it, because
/// the system asks at times when nothing can ask the window.
#[derive(Clone, Debug, PartialEq)]
#[cfg(all(target_os = "macos", feature = "native"))]
pub(crate) struct SystemText {
    pub state: TextState,
    /// In the window.
    pub caret: [f32; 4],
    lines: Vec<DocumentLine>,
    /// Where the element of the lines is in the window, and its scale.
    at: [f32; 2],
    scale: f32,
}
#[cfg(all(target_os = "macos", feature = "native"))]
impl SystemText {
    /// Left, top, width and height in the window of the part of a range in its first line. The
    /// caret if no visible line has it.
    pub fn rect(&self, range: Range<usize>) -> [f32; 4] {
        let Some(line) = line_with(&self.lines, range.start) else {
            return self.caret;
        };
        let [x, y, w, h] = line.rect(&range);
        let s = self.scale;
        [self.at[0] + x * s, self.at[1] + y * s, w * s, h * s]
    }
    /// The position that is closest to a place in the window.
    pub fn position(&self, at: [f32; 2]) -> Option<usize> {
        let local = [0, 1].map(|a| (at[a] - self.at[a]) / self.scale);
        position_at(&self.lines, local)
    }
    /// A position in UTF-16 units. What is outside of the known text is at its end.
    pub fn to_units(&self, at: usize) -> usize {
        let TextState { start, text, .. } = &self.state;
        let inside = text.floor_char_boundary(at.saturating_sub(*start));
        start + text[..inside].encode_utf16().count()
    }
    /// The position of a number of UTF-16 units.
    pub fn position_of(&self, units: usize) -> usize {
        let TextState { start, text, .. } = &self.state;
        let mut left = units.saturating_sub(*start);
        for (at, c) in text.char_indices() {
            if left < c.len_utf16() {
                return start + at;
            }
            left -= c.len_utf16();
        }
        start + text.len()
    }
}

/// How shown positions differ from those in the document: `range` has `len` other bytes.
#[derive(Clone, Debug)]
struct Shift {
    range: Range<usize>,
    len: usize,
}
impl Shift {
    fn to_document(&self, at: usize) -> usize {
        let end = self.range.start + self.len;
        match at {
            _ if at <= self.range.start => at,
            _ if at < end => self.range.start,
            _ => at - end + self.range.end,
        }
    }
}

impl Tree {
    pub(crate) fn text_target(&self, e: u32) -> Option<&TextTarget> {
        self.access.written.get(&e)?.text.as_ref()
    }
    /// Whether a canvas drew lines of a document.
    fn drawn_lines(&self, e: u32) -> &[DocumentLine] {
        self.drawing(e).map_or(&[], |drawing| &drawing.lines)
    }
    fn shift(&self, e: u32) -> Option<Shift> {
        let target = self.text_target(e)?;
        let composition = target.composition.borrow().clone()?;
        let range = composition.range;
        Some(Shift {
            range: range.unwrap_or_else(|| target.context().selection()),
            len: composition.text.len(),
        })
    }
    /// The lines of a canvas, which start at shown positions.
    pub(crate) fn shown_lines(&self, e: u32) -> Cow<'_, [DocumentLine]> {
        let lines = self.drawn_lines(e);
        let Some(shift) = self.shift(e).filter(|_| !lines.is_empty()) else {
            return lines.into();
        };
        let mut lines = lines.to_vec();
        for line in &mut lines {
            if line.start > shift.range.start {
                line.start = (line.start + shift.len).saturating_sub(shift.range.len());
            }
        }
        lines.into()
    }
    /// The position in the document that is closest to a place in an element.
    pub(crate) fn document_position(&self, e: u32, at: [f32; 2]) -> Option<usize> {
        if self.drawn_lines(e).is_empty() {
            return None;
        }
        let shown = position_at(&self.shown_lines(e), at)?;
        Some(self.to_document(e, shown))
    }
    /// A shown position of a target as one of the document.
    pub(crate) fn to_document(&self, e: u32, shown: usize) -> usize {
        self.shift(e)
            .map_or(shown, |shift| shift.to_document(shown))
    }
    /// What a target shows, with the composition in it, and how that differs from the document.
    pub(crate) fn target_state(&self, e: u32) -> Option<TextState> {
        let target = self.text_target(e)?;
        let context = target.context();
        let selection = context.selection();
        let mut state = TextState {
            start: context.start,
            text: context.text,
            anchor: context.anchor,
            caret: context.caret,
            composition: None,
        };
        if let Some(composition) = &*target.composition.borrow() {
            let range = composition.range.clone().unwrap_or(selection);
            let from = range.start.saturating_sub(state.start);
            let to = range.end.saturating_sub(state.start);
            let to = state.text.floor_char_boundary(to);
            let from = state.text.floor_char_boundary(from.min(to));
            state.text.replace_range(from..to, &composition.text);
            state.anchor = range.start + composition.selection.start;
            state.caret = range.start + composition.selection.end;
            state.composition = Some(range.start..range.start + composition.text.len());
        }
        Some(state)
    }
}

impl Window {
    /// The element with the focus if it is a target for text that takes some now.
    pub(crate) fn focused_target(&self) -> Option<Named> {
        let e = self.focused()?;
        let target = self.tree.text_target(e)?;
        let is_own = self.tree.input(e).is_none() && !self.tree.is_disabled(e);
        (is_own && target.accepts()).then(|| self.focus[0])
    }
    /// Whether an input method composes in the target with the focus.
    pub(crate) fn target_composes(&self) -> bool {
        let target = self.focused().and_then(|e| self.tree.text_target(e));
        target.is_some_and(|target| target.composition.borrow().is_some())
    }
    fn tell_text(&mut self, named: Named, event: TextEvent) {
        // It also ends what a disabled element shows.
        self.dispatch_to(named, On::Text, &EventState::ending(Data::Text(event)));
    }
    /// Gives a text to the target with the focus. `range` is a part of the document.
    pub(crate) fn insert_in_target(&mut self, range: Option<Range<usize>>, text: &str) -> bool {
        self.check_focus();
        let Some(named) = self.focused_target() else {
            return false;
        };
        let Some(target) = self.tree.text_target(named.0) else {
            return false;
        };
        let composition = target.composition.take();
        let range = range
            .or_else(|| composition.and_then(|c| c.range))
            .unwrap_or_else(|| target.context().selection());
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.tell_text(named, TextEvent::Insert { text, range });
        self.run_requests();
        true
    }
    /// Shows an unfinished text in the target with the focus. `range` is a part of the document.
    pub(crate) fn compose_in_target(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Range<usize>,
    ) -> bool {
        self.check_focus();
        let named = match text.is_empty() {
            // It ends also after the target stopped to take text.
            true => self.focus.first().copied(),
            false => self.focused_target(),
        };
        let Some((e, birth)) = named.filter(|e| self.tree.is_live(e.0, e.1)) else {
            return false;
        };
        let Some(target) = self.tree.text_target(e) else {
            return false;
        };
        let old = target.composition.take();
        if text.is_empty() && old.is_none() {
            return true;
        }
        let chosen = range.or_else(|| old.as_ref()?.range.clone());
        let inside = |at: usize| text.floor_char_boundary(at);
        let selection = inside(selection.start.min(selection.end))..inside(selection.end);
        let new = (!text.is_empty()).then(|| Composition {
            text: text.to_owned(),
            selection: selection.clone(),
            range: chosen.clone(),
        });
        // Wayland repeats it.
        let is_same = new == old;
        *target.composition.borrow_mut() = new;
        if is_same {
            return true;
        }
        let range = chosen.unwrap_or_else(|| target.context().selection());
        self.tree.note(e);
        let text = text.to_owned();
        let event = TextEvent::Compose {
            text,
            selection,
            range,
        };
        self.tell_text((e, birth), event);
        self.run_requests();
        true
    }
    /// A target lost the focus, so what an input method composed there is over.
    pub(crate) fn end_composition(&mut self, e: u32) {
        let Some(target) = self.tree.text_target(e) else {
            return;
        };
        let Some(composition) = target.composition.take() else {
            return;
        };
        let range = composition.range;
        let range = range.unwrap_or_else(|| target.context().selection());
        let event = TextEvent::Compose {
            text: String::new(),
            selection: 0..0,
            range,
        };
        self.tell_text((e, self.tree.heads[e as usize].birth), event);
    }
    /// A press in a target accepts what an input method composes there, as it is.
    pub(crate) fn accept_composition(&mut self, path: &[Named]) {
        let Some(e) = self.focused().filter(|e| path.iter().any(|p| p.0 == *e)) else {
            return;
        };
        let target = self.tree.text_target(e);
        let text = target.and_then(|t| Some(t.composition.borrow().as_ref()?.text.clone()));
        if let Some(text) = text {
            self.insert_in_target(None, &text);
        }
    }
    /// Selects a part of the document of the target with the focus.
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    pub(crate) fn select_in_target(&mut self, anchor: usize, caret: usize) -> bool {
        let Some(named) = self.focused_target() else {
            return false;
        };
        self.tell_text(named, TextEvent::Select { anchor, caret });
        self.run_requests();
        true
    }
    /// Selects a part of the document of any target.
    #[cfg(feature = "accessibility")]
    pub(crate) fn select_document(&mut self, e: u32, anchor: usize, caret: usize) {
        let named = (e, self.tree.heads[e as usize].birth);
        self.tell_text(named, TextEvent::Select { anchor, caret });
        self.run_requests();
    }

    /// The text around the caret of the element that takes text, for the system. None for a
    /// password.
    pub(crate) fn text_state(&self) -> Option<TextState> {
        if let Some((e, _)) = self.focused_target() {
            return self.tree.target_state(e).map(TextState::cut);
        }
        let e = self.focused().filter(|e| !self.tree.is_disabled(*e))?;
        let input = self.tree.input(e).filter(|i| !i.spec.is_password)?;
        let (text, caret, composition) = input.shown(self.tree.texts[e as usize].as_str());
        let anchor = match input.is_composing() {
            true => caret,
            false => input.anchor(),
        };
        // Only what is around the caret is copied.
        let from = text.floor_char_boundary(caret.saturating_sub(MOST_AROUND));
        let to = text.floor_char_boundary(caret.saturating_add(MOST_AROUND));
        Some(TextState {
            start: from,
            text: text[from..to].to_owned(),
            anchor,
            caret,
            composition: input.is_composing().then_some(composition),
        })
    }
    /// What the system can ask, and None if nothing takes text or for a password. It is as of the
    /// last frame where it is about places.
    #[cfg(all(target_os = "macos", feature = "native"))]
    pub(crate) fn system_text(&self) -> Option<SystemText> {
        let state = self.text_state()?;
        let e = self.focused()?;
        let caret = self.caret_place(None);
        let (at, scale) = self.tree.window_place(e);
        Some(SystemText {
            state,
            caret,
            lines: match scale > 0. {
                true => self.tree.shown_lines(e).into_owned(),
                false => Vec::new(),
            },
            at,
            scale,
        })
    }
    /// A shown range as one of the document. None if it touches what is composed, because a new
    /// text replaces that anyway.
    fn chosen(&self, range: Range<usize>) -> Option<Range<usize>> {
        let state = self.text_state()?;
        let Some(composition) = state.composition else {
            return Some(range);
        };
        let overlaps = range.start < composition.end && range.end > composition.start;
        let is_inside = composition.start <= range.start && range.end <= composition.end;
        if overlaps || is_inside {
            return None;
        }
        let e = self.focused()?;
        match self.tree.shift(e) {
            Some(shift) => Some(shift.to_document(range.start)..shift.to_document(range.end)),
            None => {
                let input = self.tree.input(e)?;
                let hidden = input.selection().len();
                let own = |at: usize| match at < composition.start {
                    true => at,
                    false => at - composition.len() + hidden,
                };
                Some(own(range.start)..own(range.end))
            }
        }
    }
    /// Lets the next text replace a part of an input, which is then selected.
    fn choose_in_input(&mut self, range: Option<Range<usize>>) {
        if let Some(range) = range
            && let Some(e) = self.focused()
            && self.tree.input(e).is_some()
        {
            let text = self.tree.texts[e as usize].as_str();
            let [from, to] = [range.start, range.end].map(|at| text.floor_char_boundary(at));
            self.go_to(e, from, to);
        }
    }
    /// The system replaces a shown range with a text, or the selection. Returns whether an element
    /// took it.
    pub(crate) fn replace_shown(&mut self, range: Option<Range<usize>>, text: &str) -> bool {
        let range = range.and_then(|range| self.chosen(range));
        if self.focused_target().is_some() {
            return self.insert_in_target(range, text);
        }
        self.choose_in_input(range);
        self.text_committed(text)
    }
    /// An input method composes in place of a shown range, or where it did before.
    pub(crate) fn compose_shown(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Range<usize>,
    ) -> bool {
        let range = range.and_then(|range| self.chosen(range));
        if self.focused().is_some_and(|e| self.tree.input(e).is_none()) {
            return self.compose_in_target(range, text, selection);
        }
        self.choose_in_input(range);
        self.composition_changed(text, selection.end)
    }
    /// Left, top, width and height in the window of a shown range, or of its part in the line
    /// where it starts. None if no visible line has it.
    pub(crate) fn shown_rect(&self, range: Range<usize>) -> Option<[f32; 4]> {
        let e = self.focused()?;
        if self.tree.input(e).is_some() {
            // Only the caret is known without a layout.
            return self.caret_rect();
        }
        let lines = self.tree.shown_lines(e);
        let rect = line_with(&lines, range.start)?.rect(&range);
        Some(self.rect_in_window(e, rect))
    }
    /// The shown position of the text with the focus that is closest to a place in the window.
    pub(crate) fn shown_position(&self, at: [f32; 2]) -> Option<usize> {
        let e = self.focused()?;
        if let Some(position) = self.input_position(e, at) {
            return Some(position.at);
        }
        let (from, scale) = self.tree.window_place(e);
        let local = [0, 1].map(|a| (at[a] - from[a]) / scale);
        let lines = self.tree.shown_lines(e);
        (scale > 0.).then(|| position_at(&lines, local))?
    }
    /// Where an input method shows its window. A caret that no line has is out of view, or its line
    /// comes with the next frame, so the place before counts. A target without any is at its corner.
    #[cfg(all(
        any(target_os = "macos", target_os = "linux", windows),
        feature = "native"
    ))]
    pub(crate) fn caret_place(&self, before: Option<[f32; 4]>) -> [f32; 4] {
        let corner = || {
            let e = self.focused().unwrap_or_default();
            self.rect_in_window(e, [0., 0., 1., 16.])
        };
        self.caret_rect().or(before).unwrap_or_else(corner)
    }
    fn rect_in_window(&self, e: u32, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let (at, scale) = self.tree.window_place(e);
        [at[0] + x * scale, at[1] + y * scale, w * scale, h * scale]
    }
    /// The caret of the target with the focus, in the window.
    pub(crate) fn target_caret(&self) -> Option<[f32; 4]> {
        let e = self.focused_target()?.0;
        let target = self.tree.text_target(e)?;
        let context = target.context();
        let rect = match context.caret_rect {
            Some(rect) => rect,
            None => {
                let state = self.tree.target_state(e)?;
                let lines = self.tree.shown_lines(e);
                line_with(&lines, state.caret)?.rect(&(state.caret..state.caret))
            }
        };
        Some(self.rect_in_window(e, rect))
    }
}

/// Typed text for an element that keeps its text itself.
impl<V: 'static, K: Placed> Element<'_, Ui<'_, V>, K> {
    fn text_target(&mut self) -> &mut TextTarget {
        self.access().text.get_or_insert_default()
    }
    /// Lets the element take typed text while it has the focus, as a text input does. It keeps the
    /// text itself, so this is for editors and terminals. Usually it is a [`Ui::canvas`]. It can
    /// have the focus by this.
    ///
    /// The view changes its document as the [`TextEvent`] says, and shows it. The system has to
    /// know the text around the caret, see [`Self::text_context`], and where it is on the screen,
    /// see [`Canvas::document_line`](crate::Canvas::document_line). Without them, typing works, but
    /// not everything that input methods do.
    ///
    /// All other keys come to [`Self::on_key`], such as arrows, Enter and Backspace, and commands
    /// as everywhere. `on_key` also gets the key of a letter before its text. After
    /// `cx.prevent_default()`, the text does not come. While an input method composes, its keys do
    /// not come to `on_key`, but to [`Self::on_key_capture`].
    ///
    /// ```
    /// use rxui_core::*;
    ///
    /// struct Note {
    ///     text: Value<String>,
    ///     /// What an input method composes at the end.
    ///     composed: Value<String>,
    /// }
    /// impl Note {
    ///     fn draw(&self, c: &mut Canvas<'_>) {
    ///         let line = c.lay_out(TextStyle::new(13., theme::TEXT), |out| {
    ///             self.text.with(|text| out.push(text))?;
    ///             self.composed.with(|text| out.underline().push(text))
    ///         });
    ///         c.document_line([0., 0.], &line, 0);
    ///         c.fill_rect([line.width(), 0., 1.5, line.height()], 0., theme::TEXT);
    ///     }
    ///     fn edit(&mut self, event: &TextEvent, _: &mut Cx<'_, Self>) {
    ///         match event {
    ///             TextEvent::Insert { text, range } => {
    ///                 self.composed.set(String::new());
    ///                 self.text.update(|all| all.replace_range(range.clone(), text));
    ///             }
    ///             TextEvent::Compose { text, .. } => self.composed.set(text.clone()),
    ///             _ => {}
    ///         }
    ///     }
    /// }
    /// impl View for Note {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.canvas(Self::draw)
    ///             .on_text(Self::edit)
    ///             .text_context(|this, context| {
    ///                 this.text.with(|text| {
    ///                     context.text(0, text).select(text.len(), text.len());
    ///                 });
    ///             })
    ///             .accessibility_label("Note");
    ///     }
    /// }
    ///
    /// let note = Note { text: Value::default(), composed: Value::default() };
    /// let mut t = TestUi::new(note, [400., 300.]);
    /// t.click(Role::TextArea);
    /// t.write("Good ");
    /// t.compose("mor");
    /// t.commit("morning");
    /// assert_eq!(t.read(|note| note.text.get()), "Good morning");
    /// ```
    #[track_caller]
    pub fn on_text(mut self, f: impl Fn(&mut V, &TextEvent, &mut Cx<'_, V>) + 'static) -> Self {
        self.text_target();
        let look = &mut self.node().style.look;
        if look.focusable & Look::TAKES_FOCUS == 0 {
            look.focusable |= 1;
        }
        let entity = self.ui().entity().clone();
        self.listen(
            On::Text,
            false,
            Rc::new(move |event: &EventState| {
                entity.update_for(Some(event), |view, cx| f(view, event.text(), cx));
            }),
        )
    }
    /// Tells the system what is around the caret, for an element with [`Self::on_text`]. `f` runs
    /// when a text comes, and after a frame while the element has the focus.
    ///
    /// Without it, the system knows no text, and the ranges of all events are `0..0`.
    pub fn text_context(mut self, f: impl Fn(&V, &mut TextContext) + 'static) -> Self {
        let entity = self.ui().entity().clone();
        self.text_target().context =
            Some(Rc::new(move |context| entity.read(|view| f(view, context))));
        self
    }
    /// Supplies the complete text of a virtualized editor to assistive technology.
    /// Include unfinished input as displayed and omit inlay hints. Drawn document
    /// lines still supply bounds. Offscreen lines need no shaping.
    ///
    /// The callback runs when building the accessibility tree or resolving a
    /// selection request. Signal edits through [`Self::text_context`] as usual.
    pub fn accessibility_document(mut self, f: impl Fn(&V) -> String + 'static) -> Self {
        let entity = self.ui().entity().clone();
        self.text_target().document = Some(Rc::new(move || entity.read(&f)));
        self
    }
    /// Whether an element with [`Self::on_text`] takes text now. While `f` says no, letters are
    /// only keys, and no input method gets them. An editor with modes needs this where letters are
    /// commands, because an input method would take them before [`Self::on_key`].
    pub fn accepts_text(mut self, f: impl Fn(&V) -> bool + 'static) -> Self {
        let entity = self.ui().entity().clone();
        self.text_target().accepts = Some(Rc::new(move || entity.read(|view| f(view))));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_gets_the_text_without_the_unfinished_part() {
        let state = TextState {
            start: 10,
            text: "one niZ".into(),
            anchor: 15,
            caret: 16,
            composition: Some(14..16),
        };
        let own = state.without_composition();
        assert_eq!(
            (own.text.as_str(), own.anchor, own.caret),
            ("one Z", 14, 14)
        );
        assert_eq!(own.around_selection([2, 1]), 12..15);
        assert_eq!(own.around_selection([90, 90]), 10..15);
        // The other end of a selection can be far away.
        let far = TextState { anchor: 2, ..own };
        assert_eq!(far.without_composition().anchor, 10);
    }
    #[test]
    #[cfg(all(target_os = "macos", feature = "native"))]
    fn macos_counts_utf16_units() {
        let text = SystemText {
            state: TextState {
                start: 100,
                text: "é🦀x".into(),
                ..TextState::default()
            },
            caret: [1., 2., 3., 4.],
            lines: Vec::new(),
            at: [0.; 2],
            scale: 1.,
        };
        // Bytes 100, 102, 106 and 107.
        for (byte, unit) in [(100, 100), (102, 101), (106, 103), (107, 104)] {
            assert_eq!((text.to_units(byte), text.position_of(unit)), (unit, byte));
        }
        // The middle of the crab, and places outside.
        assert_eq!(text.position_of(102), 102);
        assert_eq!((text.position_of(500), text.position_of(0)), (107, 100));
        assert_eq!(text.rect(100..101), text.caret);
    }
}
