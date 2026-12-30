//! References to elements, and what listeners ask their window to do.
use crate::{
    MenuRole,
    input::Named,
    list::RowId,
    record::{Site, report},
    seal::identity,
    tree::Tree,
    value::Value,
};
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
pub struct ElementRef(Rc<Inner>);
/// Left, top, width and height in a window, by the number of the window.
type Rects = Vec<(u16, [f32; 4])>;
#[derive(Default)]
struct Inner {
    /// The elements that have the reference, with their windows.
    places: RefCell<Vec<(u16, Named)>>,
    /// Of a measured reference.
    rects: Option<Value<Rects>>,
}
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
    /// Makes a reference that also knows where its element is, for [`Self::rect`]. Each frame of a
    /// window looks at the elements with such a reference, so make one only for that.
    pub fn measured() -> Self {
        Self(Rc::new(Inner {
            rects: Some(Value::new(Vec::new())),
            ..Inner::default()
        }))
    }
    /// Left, top, width and height of the element in its window in logical pixels, for a reference
    /// from [`Self::measured`]. Use it to put something of your own beside an element.
    ///
    /// - It is there from the end of the first frame that shows the element, and None before that
    ///   and after the element goes. While a view is built for the first time, it is None.
    /// - It says where the last layout put the element, with scrolling and
    ///   [`translate`](crate::Element::translate). A listener therefore sees what the user sees.
    /// - A binding or a part that reads it runs again in the frame that moves the element. If the
    ///   element moves because of that, the frame starts again, but only a few times.
    /// - What [`transition`](crate::Element::transition), [`enter_from`](crate::Element::enter_from)
    ///   and [`exit_to`](crate::Element::exit_to) move is only a picture. The place is the one of
    ///   the element itself.
    /// - An element that is scrolled out of view, or below another one, has a place too. A row that
    ///   a [`list`](crate::Ui::list) does not show has none.
    ///
    /// If several elements have the reference, it is the one that [`Cx::focus`](crate::Cx::focus)
    /// would mean.
    #[track_caller]
    pub fn rect(&self) -> Option<[f32; 4]> {
        let Some(rects) = &self.0.rects else {
            report(
                Site::here(),
                "only a reference from `ElementRef::measured()` has a `rect()`",
            );
            return None;
        };
        let here = match CURRENT.get() {
            0 => crate::follow::current_window(),
            window => window,
        };
        rects.with(|all| {
            let found = all.iter().find(|r| r.0 == here).or(all.first());
            found.map(|r| r.1)
        })
    }
    /// Notes where the element of a window is, or that it is gone. Returns whether this is new.
    fn set_rect(&self, window: u16, rect: Option<[f32; 4]>) -> bool {
        let Some(rects) = &self.0.rects else {
            return false;
        };
        let new = rect.map(|rect| (window, rect));
        let mut all = rects.now();
        let is_new = all.iter().find(|r| r.0 == window) != new.as_ref();
        if is_new {
            all.retain(|r| r.0 != window);
            all.extend(new);
            rects.set(all);
        }
        is_new
    }
    pub(crate) fn enter(&self, window: u16, e: Named) {
        self.leave(window, e);
        self.0.places.borrow_mut().push((window, e));
    }
    pub(crate) fn leave(&self, window: u16, e: Named) {
        self.0
            .places
            .borrow_mut()
            .retain(|place| *place != (window, e));
    }
    pub(crate) fn leave_window(&self, window: u16) {
        self.0.places.borrow_mut().retain(|place| place.0 != window);
        self.set_rect(window, None);
    }
    fn place(&self) -> Option<(u16, Named)> {
        let places = self.0.places.borrow();
        let here = places.iter().find(|p| p.0 == CURRENT.get());
        here.or(places.first()).copied()
    }
    /// The element in another window than this one, with that window.
    pub(crate) fn place_outside(&self, window: u16) -> Option<(u16, Named)> {
        let places = self.0.places.borrow();
        places.iter().find(|p| p.0 != window).copied()
    }
    /// The element in one window.
    pub(crate) fn place_in(&self, window: u16) -> Option<Named> {
        let places = self.0.places.borrow();
        places.iter().find(|p| p.0 == window).map(|p| p.1)
    }
}

impl Tree {
    /// An element of this window has a reference.
    pub(crate) fn enter_reference(&mut self, reference: &ElementRef, e: Named) {
        reference.enter(self.window, e);
        if reference.0.rects.is_some() && !self.measured.contains(reference) {
            self.measured.push(reference.clone());
        }
    }
    /// Tells the measured references where their elements are after the layout. Returns whether one
    /// of them moved.
    #[inline(never)]
    pub(crate) fn tell_places(&mut self) -> bool {
        let mut has_moved = false;
        let mut all = std::mem::take(&mut self.measured);
        all.retain(|reference| {
            let place = reference.place_in(self.window);
            has_moved |= reference.set_rect(self.window, place.map(|(e, _)| self.window_rect(e)));
            place.is_some()
        });
        self.measured = all;
        has_moved
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Request {
    Focus(Named),
    Blur,
    FinishCut(Named),
    /// The focus for now, see [`crate::Cx::borrow_focus`].
    Borrow(Named),
    /// The end of that.
    Return,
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
pub(crate) fn request_here(request: Request) {
    let window = match CURRENT.get() {
        0 => crate::commands::active_window(),
        window => window,
    };
    REQUESTS.with_borrow_mut(|r| r.push((window, request)));
}
pub(crate) fn finish_cut(window: u16, input: Named) {
    REQUESTS.with_borrow_mut(|r| r.push((window, Request::FinishCut(input))));
    crate::value::wake();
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
