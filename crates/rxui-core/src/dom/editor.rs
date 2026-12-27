//! Keep the browser's selection and undo stack intact when it already displays an edit.
use super::{Item, text};
use crate::{Cx, Element, Ui, Value, edit::InputSpec, kinds, record::TextSource, words::Words};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::{Rc, Weak},
};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/dom/host.js")]
extern "C" {
    fn replace(el: &JsValue, start: usize, end: usize, inserted: &str) -> bool;
}

/// One committed browser edit. Offsets count UTF-16 code units, like `selectionStart`.
#[derive(Debug)]
pub struct TextEdit {
    /// The part of the previous text to replace.
    pub range: Range<usize>,
    /// The replacement, with LF line endings. Empty for a deletion.
    pub text: String,
}

/// A handle to one WebDom text area backed by an application document, such as a rope.
/// Keep one per mounted editor. For ordinary strings use [`Ui::text_area`].
#[derive(Clone, Default, Debug)]
pub struct TextArea(Rc<RefCell<Mount>>);

#[derive(Debug, Default)]
enum Mount {
    #[default]
    Empty,
    // Only the view mounting path should pull in the Drop implementation of
    // Item and its entire reactive graph. External editors never own an Item.
    View {
        item: Weak<Item>,
        element: fn(&Weak<Item>) -> Option<web_sys::Element>,
    },
    External(web_sys::HtmlTextAreaElement),
}

impl TextArea {
    /// Attach to a text area mounted by a JavaScript host. The host owns input
    /// dispatch and the viewport observer. Release this handle on unmount.
    pub fn from_element(element: web_sys::HtmlTextAreaElement) -> Self {
        Self(Rc::new(RefCell::new(Mount::External(element))))
    }

    /// Mount an editor. `read` supplies the LF-normalized document on mount and after a rejected
    /// edit. Return true from `apply` if the document accepted the exact change. Report changes
    /// initiated by the application through [`Self::replace`] or [`Self::reset`].
    pub fn show<'a, 'u, V: 'static>(
        &self,
        ui: &'a mut Ui<'u, V>,
        read: impl Fn(&V) -> String + 'static,
        apply: impl Fn(&mut V, TextEdit, &mut Cx<'_, V>) -> bool + 'static,
    ) -> Element<'a, Ui<'u, V>, kinds::TextArea> {
        let reader = ui.entity().clone();
        let writer = reader.clone();
        let document = Document {
            area: self.clone(),
            read: Box::new(move || reader.peek(&read)),
            apply: Box::new(move |edit| writer.update_for(None, |view, cx| apply(view, edit, cx))),
        };
        ui.area_element(
            TextSource::Fixed(Words::EMPTY),
            InputSpec {
                dom: Some(Rc::new(document)),
                ..InputSpec::default()
            },
        )
    }

    /// The mounted HTML text area, for browser-specific shortcuts and selection.
    pub fn element(&self) -> Option<web_sys::Element> {
        match &*self.0.borrow() {
            Mount::Empty => None,
            Mount::View { item, element } => element(item),
            Mount::External(el) => Some(el.clone().into()),
        }
    }

    /// Show a new LF-normalized document.
    pub fn reset(&self, value: &str) {
        if let Some(el) = self.element() {
            text(&el, value);
        }
    }

    /// Mirror a change such as undo without emitting an input event. Use UTF-16 offsets
    /// in the previous document. If the browser is composing or out of sync, returns false
    /// so the application can [reset](Self::reset) it from the current document.
    pub fn replace(&self, range: Range<usize>, inserted: &str) -> bool {
        self.element()
            .is_some_and(|el| replace(&el, range.start, range.end, inserted))
    }
}

struct Document {
    area: TextArea,
    read: Box<dyn Fn() -> String>,
    apply: Box<dyn Fn(TextEdit) -> bool>,
}

// Keep the String editing machinery out of apps that only mount a document or no inputs.
pub(crate) trait Editor {
    fn mount(&self, _item: &Rc<Item>) {}
    fn sync(&self, _el: &JsValue) {}
    fn edit(&self, el: &JsValue, edit: TextEdit);
}

impl Editor for Document {
    fn mount(&self, item: &Rc<Item>) {
        *self.area.0.borrow_mut() = Mount::View {
            item: Rc::downgrade(item),
            element: |weak| weak.upgrade().map(|item| item.el.clone().unchecked_into()),
        };
        text(&item.el, &(self.read)());
    }
    fn edit(&self, el: &JsValue, edit: TextEdit) {
        if !(self.apply)(edit) {
            text(el, &(self.read)());
        }
    }
}

pub(crate) fn string_editor(value: Value<String>) -> Rc<dyn Editor> {
    Rc::new(StringEditor {
        value,
        displayed: Cell::new(None),
        anchor: Cell::new((0, 0)),
    })
}

struct StringEditor {
    value: Value<String>,
    displayed: Cell<Option<u32>>,
    // UTF-16 units and UTF-8 bytes at the last edit. Nearby keystrokes skip the prefix.
    anchor: Cell<(usize, usize)>,
}

impl Editor for StringEditor {
    fn sync(&self, el: &JsValue) {
        let value = &self.value;
        value.with(|s| {
            let revision = value.changes();
            if self.displayed.replace(Some(revision)) != Some(revision) {
                self.anchor.set((0, 0));
                text(el, s);
            }
        });
    }

    fn edit(&self, el: &JsValue, edit: TextEdit) {
        let value = &self.value;
        // A second field or a callback may have changed the value before the page flushed.
        let range = value.with(|s| {
            if self.displayed.get() != Some(value.changes()) || edit.range.start > edit.range.end {
                return None;
            }
            let start = byte_at(s, self.anchor.get(), edit.range.start)?;
            let end = byte_at(s, (edit.range.start, start), edit.range.end)?;
            Some(start..end)
        });
        let Some(range) = range else {
            self.displayed.set(None);
            self.sync(el);
            return;
        };
        self.anchor.set((
            edit.range.start + edit.text.encode_utf16().count(),
            range.start + edit.text.len(),
        ));
        value.update(|s| s.replace_range(range, &edit.text));
        self.displayed.set(Some(value.changes()));
    }
}

fn byte_at(text: &str, (units, byte): (usize, usize), target: usize) -> Option<usize> {
    let mut left = units.abs_diff(target);
    let mut at = byte;
    if target < units {
        if target < left {
            return byte_at(text, (0, 0), target);
        }
        for c in text.get(..byte)?.chars().rev() {
            if left == 0 {
                break;
            }
            left = left.checked_sub(c.len_utf16())?;
            at -= c.len_utf8();
        }
    } else {
        for c in text.get(byte..)?.chars() {
            if left == 0 {
                break;
            }
            left = left.checked_sub(c.len_utf16())?;
            at += c.len_utf8();
        }
    }
    (left == 0).then_some(at)
}

#[wasm_bindgen(module = "/src/dom/viewport.js")]
extern "C" {
    fn watch(el: &JsValue, on_scroll: JsValue);
    fn position(
        el: &JsValue,
        first: usize,
        end: usize,
        total: usize,
        current: usize,
        anchor: usize,
        head: usize,
        reveal: bool,
        labels: &[u32],
    );
    fn highlight(el: &JsValue, spans: &[u32]);
}

impl TextArea {
    /// Enable windowed display after mounting this text area as the only child of
    /// a dedicated, sized row. Use a fixed line height and zero padding and border.
    /// The callback receives the first visible row and viewport height in rows.
    /// Feed both to [TextWindow::scroll](crate::TextWindow::scroll).
    pub fn watch_window(&self, on_scroll: impl Fn(usize, usize) + 'static) {
        if let Some(el) = self.element() {
            let f = Closure::<dyn Fn(usize, usize)>::new(on_scroll);
            watch(&el, f.into_js_value());
        }
    }

    /// Position a [window](crate::TextWindow) and show its line numbers. Call
    /// [reset](Self::reset) with the projected slice first when the window moves.
    /// `current` is the caret row in the document. The selection is a directed
    /// pair of UTF-16 offsets in the displayed text. `reveal` focuses the field
    /// and scrolls the caret row into view.
    pub fn show_window(
        &self,
        window: &crate::TextWindow,
        current: usize,
        selection: [usize; 2],
        reveal: bool,
    ) {
        let Some(el) = self.element() else { return };
        let rows = window.mounted();
        let labels = if window.start(rows.end).0 != rows.end {
            rows.clone()
                .map(|row| {
                    let (line, column) = window.start(row);
                    if column == 0 { line as u32 + 1 } else { 0 }
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        position(
            &el,
            rows.start,
            rows.end,
            window.total_rows(),
            current,
            selection[0],
            selection[1],
            reveal,
            &labels,
        );
    }

    /// Color sorted, non-overlapping ranges of the mounted text. Each pair is
    /// a local UTF-16 range and an sRGB foreground. Empty input clears colors.
    /// Call after [watch_window](Self::watch_window). The browser draws native
    /// text during composition and in forced colors mode.
    pub fn highlight(&self, colors: impl IntoIterator<Item = (Range<usize>, [u8; 3])>) {
        let mut spans = Highlights::default();
        for (range, color) in colors {
            spans.push(range, color);
        }
        self.set_highlights(&spans);
    }

    /// Apply prepared spans, leaving the buffer available for the next frame.
    pub fn set_highlights(&self, spans: &Highlights) {
        if let Some(el) = self.element() {
            highlight(&el, &spans.0);
        }
    }
}

/// Reusable foreground spans for [TextArea::set_highlights].
#[derive(Default, Debug)]
pub struct Highlights(Vec<u32>);

impl Highlights {
    /// Remove all spans while retaining their storage.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Append a nonempty, sorted UTF-16 range and its sRGB foreground.
    /// Empty, out-of-order and overlapping spans are ignored.
    pub fn push(&mut self, range: Range<usize>, [r, g, b]: [u8; 3]) {
        let last = self.0.last_chunk::<3>().map_or(0, |span| span[1]);
        if range.start >= last as usize && !range.is_empty() && range.end <= u32::MAX as usize {
            self.0.extend([
                range.start as u32,
                range.end as u32,
                u32::from_be_bytes([0, r, g, b]),
            ]);
        }
    }
}
