//! References to elements, and what listeners ask their window to do.
use crate::input::Named;
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

/// Names an element for [`crate::Cx::focus`] and similar functions.
///
/// If a view is shown in several places, it means the element in the window that the current
/// event came from.
#[derive(Clone, Default)]
pub struct ElementRef(Rc<RefCell<Vec<(u16, Named)>>>);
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
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Request {
    Focus(Named),
    Blur,
    /// An element, or one row of a virtual list.
    Reveal(Named, Option<usize>),
}
thread_local! {
    /// The window whose listener runs now, or zero.
    static CURRENT: Cell<u16> = const { Cell::new(0) };
    static REQUESTS: RefCell<Vec<(u16, Request)>> = const { RefCell::new(Vec::new()) };
}
/// Runs listeners of a window.
pub(crate) fn in_window<R>(window: u16, f: impl FnOnce() -> R) -> R {
    struct Restore(u16);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT.set(self.0);
        }
    }
    let _restore = Restore(CURRENT.replace(window));
    f()
}
pub(crate) fn request(element: &ElementRef, make: impl FnOnce(Named) -> Request) {
    match element.place() {
        Some((window, e)) => REQUESTS.with_borrow_mut(|r| r.push((window, make(e)))),
        None => log::debug!("a reference names no element that is shown"),
    }
}
pub(crate) fn request_blur() {
    REQUESTS.with_borrow_mut(|r| r.push((CURRENT.get(), Request::Blur)));
}
pub(crate) fn take_requests(window: u16) -> Vec<Request> {
    REQUESTS.with_borrow_mut(|all| all.extract_if(.., |r| r.0 == window).map(|r| r.1).collect())
}
pub(crate) fn has_requests(window: u16) -> bool {
    REQUESTS.with_borrow(|r| r.iter().any(|r| r.0 == window))
}
