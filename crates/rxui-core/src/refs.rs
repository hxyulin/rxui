//! References to elements, and what listeners ask their window to do.
use crate::{MenuRole, input::Named, list::RowId, seal::identity};
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

/// Names an element for [`crate::Cx::focus`] and similar functions.
///
/// If a view is shown in several places, it means the element in the window that the current
/// event came from.
///
/// ```
/// use rxui_core::*;
///
/// struct Page {
///     name: Value<String>,
///     input: ElementRef,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.text_input(&self.name).reference(&self.input);
///         ui.button("Rename").on_click(|this, cx| cx.focus(&this.input));
///     }
/// }
/// ```
#[derive(Clone, Default)]
pub struct ElementRef(Rc<RefCell<Vec<(u16, Named)>>>);
identity! {
    <> ElementRef: |r: &Self| Rc::as_ptr(&r.0);
}
impl fmt::Debug for ElementRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ElementRef")
    }
}
impl ElementRef {
    /// Makes a reference that names nothing until an element gets it.
    pub fn new() -> Self {
        Self::default()
    }
    pub(crate) fn enter(&self, window: u16, e: Named) {
        self.leave(window, e);
        self.0.borrow_mut().push((window, e));
    }
    pub(crate) fn leave(&self, window: u16, e: Named) {
        self.0.borrow_mut().retain(|place| *place != (window, e));
    }
    pub(crate) fn leave_window(&self, window: u16) {
        self.0.borrow_mut().retain(|place| place.0 != window);
    }
    fn place(&self) -> Option<(u16, Named)> {
        let places = self.0.borrow();
        let here = places.iter().find(|p| p.0 == CURRENT.get());
        here.or(places.first()).copied()
    }
    /// The element in another window than this one, with that window.
    pub(crate) fn place_outside(&self, window: u16) -> Option<(u16, Named)> {
        let places = self.0.borrow();
        places.iter().find(|p| p.0 != window).copied()
    }
    /// The element in one window.
    pub(crate) fn place_in(&self, window: u16) -> Option<Named> {
        let places = self.0.borrow();
        places.iter().find(|p| p.0 == window).map(|p| p.1)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Request {
    Focus(Named),
    Blur,
    /// An element, or one row of a virtual list.
    Reveal(Named, Option<RowId>),
    /// Runs a command by its number.
    Command(u32),
    /// Does something for the element that had the focus before a menu.
    Role(MenuRole),
}
thread_local! {
    /// The window whose listener runs now, or zero.
    static CURRENT: Cell<u16> = const { Cell::new(0) };
    /// The number of the queue of the window or the movable that the listener is in, or zero.
    static PLACE: Cell<u16> = const { Cell::new(0) };
    /// Requests for elements that did not exist yet, with the window, or zero for any.
    static WAITING: RefCell<Vec<Waiting>> = const { RefCell::new(Vec::new()) };
    static REQUESTS: RefCell<Vec<(u16, Request)>> = const { RefCell::new(Vec::new()) };
}
struct Waiting {
    window: u16,
    element: ElementRef,
    make: Box<dyn Fn(Named) -> Request>,
}
/// The window or the movable whose listener runs now, or zero.
pub(crate) fn current_place() -> u16 {
    PLACE.get()
}
/// Runs listeners of a window. `place` is the window itself or one of its movables.
pub(crate) fn in_window<R>(window: u16, place: u16, f: impl FnOnce() -> R) -> R {
    struct Restore([u16; 2]);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT.set(self.0[0]);
            PLACE.set(self.0[1]);
        }
    }
    let _restore = Restore([CURRENT.replace(window), PLACE.replace(place)]);
    f()
}
/// Asks for something with an element. If it does not exist yet, the next frame can create it.
pub(crate) fn request(element: &ElementRef, make: impl Fn(Named) -> Request + 'static) {
    match element.place() {
        Some((window, e)) => REQUESTS.with_borrow_mut(|r| r.push((window, make(e)))),
        None => WAITING.with_borrow_mut(|w| {
            w.push(Waiting {
                window: CURRENT.get(),
                element: element.clone(),
                make: Box::new(make),
            });
        }),
    }
}
/// Goes on with requests whose elements exist by now. With `is_last`, the others end.
pub(crate) fn resolve_waiting(window: u16, is_last: bool) {
    WAITING.with_borrow_mut(|all| {
        if all.is_empty() {
            return;
        }
        all.retain(|w| {
            if w.window != window && w.window != 0 {
                return true;
            }
            if let Some(e) = w.element.place_in(window) {
                REQUESTS.with_borrow_mut(|r| r.push((window, (w.make)(e))));
                return false;
            }
            if is_last {
                log::warn!(
                    "the focus or scrolling was asked for an element that is not shown. Ask in \
                     `ui.on_mount` if it appears later"
                );
            }
            !is_last
        });
    });
}
/// Asks the window of the current listener, or the one that the user used last.
pub(crate) fn request_command(id: u32) {
    request_here(Request::Command(id));
}
pub(crate) fn request_role(role: MenuRole) {
    request_here(Request::Role(role));
}
fn request_here(request: Request) {
    let window = match CURRENT.get() {
        0 => crate::commands::active_window(),
        window => window,
    };
    REQUESTS.with_borrow_mut(|r| r.push((window, request)));
}
pub(crate) fn request_blur() {
    let window = CURRENT.get();
    if window == 0 {
        log::warn!("`cx.blur()` does nothing outside of a listener, because no window is meant");
        return;
    }
    REQUESTS.with_borrow_mut(|r| r.push((window, Request::Blur)));
}
#[cfg(test)]
pub(crate) fn request_count() -> usize {
    REQUESTS.with_borrow(Vec::len)
}
#[inline]
pub(crate) fn take_requests(window: u16) -> Vec<Request> {
    resolve_waiting(window, false);
    REQUESTS.with_borrow_mut(|all| match all.is_empty() {
        true => Vec::new(),
        false => all.extract_if(.., |r| r.0 == window).map(|r| r.1).collect(),
    })
}
pub(crate) fn has_requests(window: u16) -> bool {
    REQUESTS.with_borrow(|r| r.iter().any(|r| r.0 == window))
        || WAITING.with_borrow(|w| w.iter().any(|w| w.window == window || w.window == 0))
}
