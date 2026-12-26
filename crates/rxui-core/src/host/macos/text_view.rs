//! What the view of a window tells the text system of macOS, and what that changes in a text.
//!
//! The view of winit takes letters and compositions. But it has no answer to what is around the
//! caret, and it ignores a text that replaces something else than the composition. So press and
//! hold, the emoji picker and dictation do nothing. This gives the view a class of its own below
//! that of winit, with methods that answer from a copy of the text with the focus. Edits wait here
//! until the host takes them.
//!
//! All numbers of the system count UTF-16 units. [`Answers`] knows the bytes.
#![allow(unsafe_code)]
use objc2::{
    AnyThread, Message,
    ffi::object_setClass,
    msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, ClassBuilder, Sel},
    sel,
};
use objc2_app_kit::{NSEvent, NSView};
use objc2_foundation::{
    NSAttributedString, NSNotFound, NSPoint, NSRange, NSRect, NSSize, NSString,
};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

/// Where there is no range.
const NOWHERE: NSRange = NSRange {
    location: NSNotFound as usize,
    length: 0,
};
fn range_of(range: NSRange) -> Option<Range<usize>> {
    let end = range.location.checked_add(range.length)?;
    (range.location != NOWHERE.location).then_some(range.location..end)
}
fn native(range: Range<usize>) -> NSRange {
    NSRange::new(range.start, range.end.saturating_sub(range.start))
}

/// A copy of the text with the focus. Ranges and positions count UTF-16 units, unless they are bytes.
/// Places are in logical pixels from the left top of the view.
pub(super) trait Answers {
    fn selection(&self) -> Range<usize>;
    fn composition(&self) -> Option<Range<usize>>;
    /// The text of the known part of a range, and that part.
    fn text(&self, range: Range<usize>) -> Option<(String, Range<usize>)>;
    fn rect(&self, range: Range<usize>) -> [f64; 4];
    fn position(&self, at: [f64; 2]) -> Option<usize>;
    fn bytes(&self, range: Range<usize>) -> Range<usize>;
}
/// What the system wants to change. Ranges are bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    /// A text replaces a range, or the selection with what is composed.
    Insert(Option<Range<usize>>, String),
    /// The next composition replaces this range.
    ComposeAt(Range<usize>),
}

struct Shared {
    known: RefCell<Option<Box<dyn Answers>>>,
    edits: RefCell<Vec<Edit>>,
    /// The unfinished text that the system gave last.
    marked: RefCell<String>,
    /// The view handles a press of a key now.
    in_key: Cell<bool>,
    /// The text system has said what this key means.
    is_heard: Cell<bool>,
    /// The key chose something, such as an accent, so it means nothing else.
    is_used: Cell<bool>,
    wake: Box<dyn Fn()>,
}
thread_local! {
    /// The views that have a [`TextView`].
    static VIEWS: RefCell<Vec<(*const AnyObject, Rc<Shared>)>> = const { RefCell::new(Vec::new()) };
}
/// Gives the view of a window its answers, until this is dropped.
pub(super) struct TextView {
    /// Keeps the address from being used again.
    view: Retained<AnyObject>,
    shared: Rc<Shared>,
}
impl TextView {
    /// `view` is that of a window of winit. `wake` runs when an edit waits outside of an event.
    pub fn new(view: &NSView, wake: impl Fn() + 'static) -> Self {
        let view: &AnyObject = view.as_ref();
        let shared = Rc::new(Shared {
            known: RefCell::default(),
            edits: RefCell::default(),
            marked: RefCell::default(),
            in_key: Cell::new(false),
            is_heard: Cell::new(false),
            is_used: Cell::new(false),
            wake: Box::new(wake),
        });
        let class = class_below(view.class());
        VIEWS.with_borrow_mut(|views| views.push((view, shared.clone())));
        // SAFETY: The view lives. The new class is a subclass of its class that adds no variables,
        // so the object has the size that the class needs.
        unsafe { object_setClass(std::ptr::from_ref(view).cast_mut(), class) };
        Self {
            view: view.retain(),
            shared,
        }
    }
    /// Says what the text with the focus is now. None if nothing takes text.
    pub fn set(&self, known: Option<Box<dyn Answers>>) {
        *self.shared.known.borrow_mut() = known;
    }
    pub fn take_edits(&self) -> Vec<Edit> {
        self.shared.edits.take()
    }
    /// Whether the key that the view tells now is not for the application. `repeats` is whether it
    /// is held. Press and hold shows its list then, and the system says nothing.
    pub fn keeps_key(&self, repeats: bool) -> bool {
        let shared = &self.shared;
        let is_silent = shared.known.borrow().is_some() && !shared.is_heard.get();
        shared.in_key.get() && (shared.is_used.get() || repeats && is_silent)
    }
    /// The unfinished text is gone, and the system knows it.
    pub fn forget_composition(&self) {
        self.shared.marked.take();
    }
}
impl Drop for TextView {
    fn drop(&mut self) {
        let view = Retained::as_ptr(&self.view);
        VIEWS.with_borrow_mut(|views| views.retain(|v| v.0 != view));
    }
}

const NAME: &std::ffi::CStr = c"RxuiTextView";
/// The class with the methods of this module.
fn class_below(class: &'static AnyClass) -> &'static AnyClass {
    if let Some(known) = AnyClass::get(NAME) {
        return known;
    }
    let mut new = ClassBuilder::new(NAME, class).expect("the name is free");
    // SAFETY: The types are those of the methods in `NSResponder` and `NSTextInputClient`.
    unsafe {
        new.add_method(
            sel!(keyDown:),
            key_down as unsafe extern "C-unwind" fn(_, _, _),
        );
        new.add_method(
            sel!(insertText:replacementRange:),
            insert_text as unsafe extern "C-unwind" fn(_, _, _, _),
        );
        new.add_method(
            sel!(setMarkedText:selectedRange:replacementRange:),
            set_marked_text as unsafe extern "C-unwind" fn(_, _, _, _, _),
        );
        new.add_method(
            sel!(unmarkText),
            unmark_text as unsafe extern "C-unwind" fn(_, _),
        );
        new.add_method(
            sel!(doCommandBySelector:),
            do_command as unsafe extern "C-unwind" fn(_, _, _),
        );
        new.add_method(
            sel!(selectedRange),
            selected_range as unsafe extern "C-unwind" fn(_, _) -> _,
        );
        new.add_method(
            sel!(markedRange),
            marked_range as unsafe extern "C-unwind" fn(_, _) -> _,
        );
        new.add_method(
            sel!(attributedSubstringForProposedRange:actualRange:),
            substring as unsafe extern "C-unwind" fn(_, _, _, _) -> _,
        );
        new.add_method(
            sel!(characterIndexForPoint:),
            index_at as unsafe extern "C-unwind" fn(_, _, _) -> _,
        );
        new.add_method(
            sel!(firstRectForCharacterRange:actualRange:),
            first_rect as unsafe extern "C-unwind" fn(_, _, _, _) -> _,
        );
    }
    new.register()
}
fn shared(view: &NSView) -> Option<Rc<Shared>> {
    let view: *const AnyObject = AsRef::<AnyObject>::as_ref(view);
    VIEWS.with_borrow(|views| views.iter().find(|v| v.0 == view).map(|v| v.1.clone()))
}
/// The class of winit.
fn above() -> &'static AnyClass {
    let own = AnyClass::get(NAME).expect("its methods run");
    own.superclass().expect("it was made with one")
}
/// The text of an `NSString` or an `NSAttributedString`.
fn text_of(text: &AnyObject) -> String {
    if let Some(text) = text.downcast_ref::<NSAttributedString>() {
        return text.string().to_string();
    }
    let text = text.downcast_ref::<NSString>();
    text.map_or_else(String::new, ToString::to_string)
}
/// Runs `f` with the answers, if something takes text.
fn ask<R>(view: &NSView, f: impl FnOnce(&dyn Answers) -> R) -> Option<R> {
    let shared = shared(view)?;
    let known = shared.known.borrow();
    known.as_ref().map(|known| f(&**known))
}

// SAFETY of all methods below: AppKit calls them on the main thread with live objects of these types,
// as the class was built with them. `super` is the class of winit, which has all of them.
unsafe extern "C-unwind" fn key_down(view: &NSView, _: Sel, event: &NSEvent) {
    let shared = shared(view);
    if let Some(shared) = &shared {
        shared.in_key.set(true);
        shared.is_heard.set(false);
        shared.is_used.set(false);
    }
    // SAFETY: See above.
    let _: () = unsafe { msg_send![super(view, above()), keyDown: event] };
    if let Some(shared) = &shared {
        shared.in_key.set(false);
    }
}
unsafe extern "C-unwind" fn insert_text(view: &NSView, _: Sel, text: &AnyObject, range: NSRange) {
    let shared = shared(view);
    let known = shared.filter(|shared| shared.known.borrow().is_some());
    if let Some(shared) = known {
        shared.is_heard.set(true);
        let is_composed = !shared.marked.take().is_empty();
        let in_key = shared.in_key.get();
        let chosen = {
            let known = shared.known.borrow();
            let known = known.as_ref().expect("it is there");
            let range = range_of(range).filter(|range| *range != known.selection());
            range.map(|range| known.bytes(range))
        };
        // winit takes what a key writes, and the end of a composition.
        if !is_composed && (chosen.is_some() || !in_key) {
            let edit = Edit::Insert(chosen, text_of(text));
            shared.edits.borrow_mut().push(edit);
            shared.is_used.set(in_key);
            (shared.wake)();
            return;
        }
    }
    // SAFETY: See above.
    unsafe { msg_send![super(view, above()), insertText: text, replacementRange: range] }
}
unsafe extern "C-unwind" fn set_marked_text(
    view: &NSView,
    _: Sel,
    text: &AnyObject,
    selection: NSRange,
    range: NSRange,
) {
    if let Some(shared) = shared(view) {
        shared.is_heard.set(true);
        let is_new = shared.marked.replace(text_of(text)).is_empty();
        if let Some(range) = range_of(range).filter(|_| is_new)
            && let Some(known) = &*shared.known.borrow()
            && range != known.selection()
        {
            let edit = Edit::ComposeAt(known.bytes(range));
            shared.edits.borrow_mut().push(edit);
        }
    }
    // SAFETY: See above.
    unsafe {
        msg_send![
            super(view, above()),
            setMarkedText: text,
            selectedRange: selection,
            replacementRange: range,
        ]
    }
}
/// The unfinished text stays as it is.
unsafe extern "C-unwind" fn unmark_text(view: &NSView, _: Sel) {
    if let Some(shared) = shared(view) {
        shared.is_heard.set(true);
        let marked = shared.marked.take();
        if !marked.is_empty() && shared.known.borrow().is_some() {
            shared.edits.borrow_mut().push(Edit::Insert(None, marked));
            (shared.wake)();
        }
    }
    // SAFETY: See above.
    unsafe { msg_send![super(view, above()), unmarkText] }
}
unsafe extern "C-unwind" fn do_command(view: &NSView, _: Sel, command: Sel) {
    if let Some(shared) = shared(view) {
        shared.is_heard.set(true);
    }
    // SAFETY: See above.
    unsafe { msg_send![super(view, above()), doCommandBySelector: command] }
}
unsafe extern "C-unwind" fn selected_range(view: &NSView, _: Sel) -> NSRange {
    ask(view, |known| native(known.selection())).unwrap_or(NOWHERE)
}
unsafe extern "C-unwind" fn marked_range(view: &NSView, _: Sel) -> NSRange {
    let known = ask(view, |known| known.composition()).flatten();
    // SAFETY: See above.
    known.map_or_else(
        || unsafe { msg_send![super(view, above()), markedRange] },
        native,
    )
}
unsafe extern "C-unwind" fn substring(
    view: &NSView,
    _: Sel,
    range: NSRange,
    actual: *mut NSRange,
) -> *mut NSAttributedString {
    let found = range_of(range);
    let found = found.and_then(|range| ask(view, |known| known.text(range)).flatten());
    let Some((text, range)) = found else {
        return std::ptr::null_mut();
    };
    if !actual.is_null() {
        // SAFETY: The caller gives a place for a range, or null.
        unsafe { actual.write(native(range)) };
    }
    let text = NSString::from_str(&text);
    let text = NSAttributedString::initWithString(NSAttributedString::alloc(), &text);
    Retained::autorelease_return(text)
}
unsafe extern "C-unwind" fn index_at(view: &NSView, _: Sel, at: NSPoint) -> usize {
    let Some(window) = view.window() else {
        return NOWHERE.location;
    };
    let at = view.convertPoint_fromView(window.convertPointFromScreen(at), None);
    let found = ask(view, |known| known.position([at.x, at.y])).flatten();
    found.unwrap_or(NOWHERE.location)
}
unsafe extern "C-unwind" fn first_rect(
    view: &NSView,
    _: Sel,
    range: NSRange,
    actual: *mut NSRange,
) -> NSRect {
    let found = range_of(range);
    let found = found.and_then(|range| ask(view, |known| known.rect(range)));
    let (Some([x, y, width, height]), Some(window)) = (found, view.window()) else {
        // SAFETY: See above.
        return unsafe {
            msg_send![
                super(view, above()),
                firstRectForCharacterRange: range,
                actualRange: actual,
            ]
        };
    };
    if !actual.is_null() {
        // SAFETY: The caller gives a place for a range, or null.
        unsafe { actual.write(range) };
    }
    let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
    window.convertRectToScreen(view.convertRect_toView(rect, None))
}
