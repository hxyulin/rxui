//! What an application asks of the window around its elements, and what it hears about it.
//!
//! A call only leaves a wish. The host fulfills it after the current listener, see
//! `host/capture.rs`.
use crate::{
    focus::Modifiers,
    input::{Data, EventState, Named, On},
    refs::current_place,
    window::Window,
};
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::{Rc, Weak},
};

/// Whether a window has the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerLock {
    /// The pointer moves freely, also while a request for a lock waits. See
    /// [`WindowHandle::is_waiting_for_lock`].
    #[default]
    Off,
    /// The pointer is hidden and stays in its place.
    Locked,
    /// The pointer is hidden and stays in the window, because the system cannot lock it, as on
    /// X11. Relative motion goes on at the edges.
    Confined,
}
impl PointerLock {
    /// Whether [`crate::Element::on_motion`] gets events.
    pub fn is_active(self) -> bool {
        self != Self::Off
    }
}
/// The mouse moved while the pointer was locked.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct MotionEvent {
    /// To the right and down. On Linux, these are steps of the mouse without acceleration. On
    /// macOS, these are points with the acceleration of the system.
    pub delta: [f64; 2],
    /// When the mouse moved, in seconds on the clock of `host::now`. X11 gives whole milliseconds.
    pub time: f64,
}
impl MotionEvent {
    /// For a host or a test.
    pub fn new(delta: [f64; 2], time: f64) -> Self {
        Self { delta, time }
    }
}
/// Something about the window changed, whoever caused it.
///
/// A panel that moved to another window also hears what differs there, see
/// [`Movable`](crate::Movable).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowChange {
    /// The window got the keyboard focus, or lost it. All held keys and buttons were released
    /// before the loss.
    Focus(bool),
    /// The pointer lock started or ended. When it ends, all held keys and buttons were released
    /// before.
    Lock(PointerLock),
    /// A request for the pointer ended without a lock. The window does not have the focus, the
    /// system can neither lock nor confine the pointer, or something took the request back. So
    /// each request gets one answer: this one or [`Self::Lock`].
    LockRefused,
    /// The window covers the whole screen, or no longer does. On macOS, this comes after the
    /// animation.
    Fullscreen(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wish {
    Lock,
    Unlock,
    Fullscreen(bool),
}
/// What an application can know about a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Known {
    pub has_focus: bool,
    pub lock: PointerLock,
    pub is_fullscreen: bool,
}
#[derive(Default)]
pub(crate) struct Shared {
    wishes: RefCell<Vec<Wish>>,
    known: Cell<Known>,
    /// The system has a request for the pointer, and has not answered.
    pub is_waiting: Cell<bool>,
    /// The place that asked for the pointer last. The lock ends when it leaves the window.
    asked_by: Cell<u16>,
}
/// Where a view is: in a window, or in a movable, which can go to another window.
pub(crate) struct Place {
    /// The number of its queue.
    id: u16,
    /// The window that shows it.
    window: RefCell<Weak<Shared>>,
    hides_cursor: Cell<bool>,
    /// What its listeners know about their window. None before it is in one.
    known: Cell<Option<Known>>,
}
impl Place {
    /// Puts a movable into a window, or takes it out with zero.
    pub fn move_to(&self, window: u16) {
        let found = WINDOWS.with_borrow(|all| {
            let found = all.iter().find(|w| w.0 == window);
            found.map(|w| w.1.clone())
        });
        self.window.replace(found.unwrap_or_default());
    }
}
thread_local! {
    static WINDOWS: RefCell<Vec<(u16, Weak<Shared>)>> = const { RefCell::new(Vec::new()) };
    /// All windows and movables.
    static PLACES: RefCell<Vec<Weak<Place>>> = const { RefCell::new(Vec::new()) };
}
/// Makes what a window shares with its handles.
pub(crate) fn enter(window: u16) -> (Rc<Shared>, Rc<Place>) {
    let shared = Rc::<Shared>::default();
    WINDOWS.with_borrow_mut(|all| {
        all.retain(|w| w.0 != window && w.1.strong_count() > 0);
        all.push((window, Rc::downgrade(&shared)));
    });
    let place = new_place(window);
    place.move_to(window);
    (shared, place)
}
/// Makes a place that is in no window yet.
pub(crate) fn new_place(id: u16) -> Rc<Place> {
    let place = Rc::new(Place {
        id,
        window: RefCell::default(),
        hides_cursor: Cell::new(false),
        known: Cell::new(None),
    });
    PLACES.with_borrow_mut(|all| {
        // The number of one that ended can be used again, while a handle still names it.
        all.retain(|p| p.upgrade().is_some_and(|p| p.id != id));
        all.push(Rc::downgrade(&place));
    });
    place
}

/// Gives the pointer back, whichever window has it. Does nothing if none has it.
///
/// This works from any place on the UI thread, also outside of listeners. The host does it before
/// it handles the next event or sleeps, and releases all held keys and buttons too.
///
/// It also takes back a request that waits.
pub fn unlock_pointer() {
    WINDOWS.with_borrow(|all| {
        for shared in all.iter().filter_map(|w| w.1.upgrade()) {
            shared.wishes.borrow_mut().push(Wish::Unlock);
        }
    });
    #[cfg(target_arch = "wasm32")]
    crate::value::wake();
}

/// The window around some elements.
///
/// It belongs to the place where it was made. In a [`Movable`](crate::Movable), it always means the
/// window that shows the movable, also after a move. So a panel can keep it. While nothing shows
/// the movable, and after the window closed, calls do nothing.
#[derive(Clone)]
pub struct WindowHandle(Rc<Place>);
/// Two handles are equal if they belong to the same place.
impl PartialEq for WindowHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for WindowHandle {}
impl fmt::Debug for WindowHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WindowHandle")
    }
}
impl WindowHandle {
    /// The window whose listener runs now.
    pub(crate) fn current() -> Option<Self> {
        let place = current_place();
        PLACES.with_borrow(|all| {
            let mut all = all.iter().filter_map(Weak::upgrade);
            all.find(|p| p.id == place).map(Self)
        })
    }
    fn shared(&self) -> Option<Rc<Shared>> {
        self.0.window.borrow().upgrade()
    }
    fn known(&self) -> Known {
        self.shared().map_or_else(Known::default, |s| s.known.get())
    }
    fn wish(&self, wish: Wish) {
        if let Some(shared) = self.shared() {
            if wish == Wish::Lock {
                shared.asked_by.set(self.0.id);
            }
            shared.wishes.borrow_mut().push(wish);
        }
        // Any code of a page can call this, and no event loop looks afterwards.
        #[cfg(target_arch = "wasm32")]
        crate::value::wake();
    }
    /// Hides the pointer and keeps it in its place, or in the window where the system has no lock.
    /// [`crate::Element::on_window`] tells the result, and [`crate::Element::on_motion`] gets how
    /// the mouse moves.
    ///
    /// The lock ends with the focus of the window, and does not come back by itself. It also ends
    /// when a movable that asked for it leaves the window. The application has to give the user a
    /// way out, usually with Escape.
    pub fn lock_pointer(&self) {
        self.wish(Wish::Lock);
    }
    /// Gives the pointer back, and releases all held keys and buttons. This also takes back a
    /// request that waits. See also the function [`unlock_pointer`], which needs no handle.
    pub fn unlock_pointer(&self) {
        self.wish(Wish::Unlock);
    }
    /// Covers the whole screen without a border, or ends that. During the animation on macOS, this
    /// waits for its end, and then only the last call counts.
    pub fn set_fullscreen(&self, is_fullscreen: bool) {
        self.wish(Wish::Fullscreen(is_fullscreen));
    }
    /// Hides the pointer above the window without locking it. In a movable, this goes along to
    /// another window, and pauses while nothing shows the movable.
    pub fn set_cursor_hidden(&self, is_hidden: bool) {
        self.0.hides_cursor.set(is_hidden);
        #[cfg(target_arch = "wasm32")]
        crate::value::wake();
    }
    /// Whether the window has the keyboard focus. A part does not follow this.
    pub fn has_focus(&self) -> bool {
        self.known().has_focus
    }
    /// The state of the pointer lock. A part does not follow this.
    pub fn pointer_lock(&self) -> PointerLock {
        self.known().lock
    }
    /// Whether the system has a request for the pointer, but has not locked it yet. On Wayland,
    /// this lasts until the pointer is above the window. A part does not follow this.
    pub fn is_waiting_for_lock(&self) -> bool {
        self.shared().is_some_and(|s| s.is_waiting.get())
    }
    /// Whether the window covers the whole screen. A part does not follow this.
    pub fn is_fullscreen(&self) -> bool {
        self.known().is_fullscreen
    }
}

impl Window {
    /// Takes what the application asked for, in order.
    pub(crate) fn take_wishes(&mut self) -> Vec<Wish> {
        self.native.wishes.take()
    }
    /// What the application knows about the window.
    pub(crate) fn known(&self) -> Known {
        self.native.known.get()
    }
    /// Whether something in the window hides the pointer.
    pub(crate) fn hides_cursor(&self) -> bool {
        self.place.hides_cursor.get()
            || self
                .tree
                .homes
                .places(self.id)
                .any(|p| p.hides_cursor.get())
    }
    /// Ends a lock that something outside of the window asked for.
    pub(crate) fn unlock_for_others(&mut self) {
        let has_lock = self.known().lock.is_active() || self.native.is_waiting.get();
        let owner = self.native.asked_by.get();
        if has_lock && owner != self.id && !self.tree.shows(owner) {
            self.native.asked_by.set(self.id);
            self.native.wishes.borrow_mut().push(Wish::Unlock);
        }
    }
    /// Tells movables that came in what differs from the window where they were.
    pub(crate) fn tell_newcomers(&mut self) {
        let now = self.known();
        let places: Vec<_> = self.tree.homes.places(self.id).cloned().collect();
        for place in places {
            // One that is new can ask its handle, like all other new elements.
            let before = place.known.replace(Some(now)).unwrap_or(now);
            if before == now {
                continue;
            }
            let changes = [
                (before.lock != now.lock).then_some(WindowChange::Lock(now.lock)),
                (before.has_focus != now.has_focus).then_some(WindowChange::Focus(now.has_focus)),
                (before.is_fullscreen != now.is_fullscreen)
                    .then_some(WindowChange::Fullscreen(now.is_fullscreen)),
            ];
            for change in changes.into_iter().flatten() {
                self.tell_change(change, Some(place.id));
            }
        }
    }
    /// Tells all listeners, or those in one place.
    fn tell_change(&mut self, change: WindowChange, place: Option<u16>) {
        // This is rare, so no list of these elements is kept.
        let mut listeners: Vec<Named> = self.tree.listening(On::Window);
        if let Some(place) = place {
            listeners.retain(|e| self.tree.queue_of(e.0) == place);
        }
        for e in listeners {
            self.dispatch_to(e, On::Window, &EventState::new(Data::Window(change)));
        }
    }
    /// The mouse moved while the pointer is locked. The elements get it that also get raw keys.
    pub fn motion(&mut self, event: MotionEvent) {
        let path = self.key_path();
        self.dispatch(&path, On::Motion, &EventState::new(Data::Motion(event)));
    }
    /// Tells all elements that listen, also disabled ones, that something about the window changed.
    pub fn window_changed(&mut self, change: WindowChange) {
        if change == WindowChange::Focus(false) {
            self.dismiss_tooltip();
            self.set_modifiers(Modifiers::default());
        }
        if change == WindowChange::Focus(true) {
            self.make_active();
        }
        let mut known = self.known();
        match change {
            WindowChange::Focus(has_focus) => known.has_focus = has_focus,
            WindowChange::Lock(lock) => known.lock = lock,
            WindowChange::LockRefused => {}
            WindowChange::Fullscreen(is_on) => known.is_fullscreen = is_on,
        }
        if matches!(change, WindowChange::Lock(_) | WindowChange::LockRefused) {
            self.native.is_waiting.set(false);
        }
        self.native.known.set(known);
        for place in self.tree.homes.places(self.id) {
            place.known.set(Some(known));
        }
        self.tell_change(change, None);
        self.run_requests();
    }
}
