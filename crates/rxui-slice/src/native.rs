//! What an application asks of the window around its elements, and what it hears about it.
//!
//! A call only leaves a wish. The host fulfills it after the current listener, see
//! `host/capture.rs`.
use crate::{
    input::{Data, EventState, Named, On},
    refs::current_window,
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
    /// The pointer moves freely.
    #[default]
    Off,
    /// The system has the request, but has not locked the pointer yet. On Wayland, this lasts
    /// until the pointer is above the window.
    Waiting,
    /// The pointer is hidden and stays in its place.
    Locked,
    /// The pointer is hidden and stays in the window, because the system cannot lock it, as on
    /// X11. Relative motion goes on at the edges.
    Confined,
}
impl PointerLock {
    /// Whether [`crate::Element::on_motion`] gets events.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Locked | Self::Confined)
    }
}
/// The mouse moved while the pointer was locked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionEvent {
    /// To the right and down. On Linux, these are steps of the mouse without acceleration. On
    /// macOS, these are points with the acceleration of the system.
    pub delta: [f64; 2],
    /// When the mouse moved, in seconds on the clock of `host::now`. X11 gives whole milliseconds.
    pub time: f64,
}
/// Something about the window changed, whoever caused it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowChange {
    /// The window got the keyboard focus, or lost it. All held keys and buttons were released
    /// before the loss.
    Focus(bool),
    /// The state of the pointer lock. When it ends, all held keys and buttons were released
    /// before.
    Lock(PointerLock),
    /// The window does not have the focus, or the system can neither lock nor confine the pointer.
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
    CursorHidden(bool),
}
#[derive(Default)]
pub(crate) struct Shared {
    wishes: RefCell<Vec<Wish>>,
    has_focus: Cell<bool>,
    lock: Cell<PointerLock>,
    is_fullscreen: Cell<bool>,
}
thread_local! {
    static WINDOWS: RefCell<Vec<(u16, Weak<Shared>)>> = const { RefCell::new(Vec::new()) };
}
/// Makes what a window shares with its handles.
pub(crate) fn enter(window: u16) -> Rc<Shared> {
    let shared = Rc::<Shared>::default();
    WINDOWS.with_borrow_mut(|all| {
        all.retain(|w| w.0 != window && w.1.strong_count() > 0);
        all.push((window, Rc::downgrade(&shared)));
    });
    shared
}

/// Gives the pointer back, whichever window has it. Does nothing if none has it.
///
/// This works from any place on the UI thread, also outside of listeners. The host does it before
/// it handles the next event or sleeps, and releases all held keys and buttons too.
pub fn unlock_pointer() {
    WINDOWS.with_borrow(|all| {
        for shared in all.iter().filter_map(|w| w.1.upgrade()) {
            shared.wishes.borrow_mut().push(Wish::Unlock);
        }
    });
    #[cfg(target_arch = "wasm32")]
    crate::value::wake();
}

/// The window around some elements. Calls do nothing after it closed.
#[derive(Clone)]
pub struct WindowHandle(Rc<Shared>);
impl fmt::Debug for WindowHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WindowHandle")
    }
}
impl WindowHandle {
    /// The window whose listener runs now.
    pub(crate) fn current() -> Option<Self> {
        let window = current_window();
        WINDOWS.with_borrow(|all| {
            let found = all.iter().find(|w| w.0 == window)?;
            found.1.upgrade().map(Self)
        })
    }
    fn wish(&self, wish: Wish) {
        self.0.wishes.borrow_mut().push(wish);
        // Any code of a page can call this, and no event loop looks afterwards.
        #[cfg(target_arch = "wasm32")]
        crate::value::wake();
    }
    /// Hides the pointer and keeps it in its place, or in the window where the system has no lock.
    /// [`crate::Element::on_window`] tells the result, and [`crate::Element::on_motion`] gets how
    /// the mouse moves.
    ///
    /// The lock ends with the focus of the window, and does not come back by itself. The
    /// application has to give the user a way out, usually with Escape.
    pub fn lock_pointer(&self) {
        self.wish(Wish::Lock);
    }
    /// Gives the pointer back, and releases all held keys and buttons. See also the function
    /// [`unlock_pointer`], which needs no handle.
    pub fn unlock_pointer(&self) {
        self.wish(Wish::Unlock);
    }
    /// Covers the whole screen without a border, or ends that. During the animation on macOS, this
    /// waits for its end, and then only the last call counts.
    pub fn set_fullscreen(&self, is_fullscreen: bool) {
        self.wish(Wish::Fullscreen(is_fullscreen));
    }
    /// Hides the pointer above the window without locking it.
    pub fn set_cursor_hidden(&self, is_hidden: bool) {
        self.wish(Wish::CursorHidden(is_hidden));
    }
    /// Whether the window has the keyboard focus. A part does not follow this.
    pub fn has_focus(&self) -> bool {
        self.0.has_focus.get()
    }
    /// The state of the pointer lock. A part does not follow this.
    pub fn pointer_lock(&self) -> PointerLock {
        self.0.lock.get()
    }
    /// Whether the window covers the whole screen. A part does not follow this.
    pub fn is_fullscreen(&self) -> bool {
        self.0.is_fullscreen.get()
    }
}

#[cfg_attr(
    not(any(feature = "window", all(target_arch = "wasm32", feature = "web"))),
    expect(dead_code, reason = "only the host needs it")
)]
impl Window {
    /// Takes what the application asked for, in order.
    pub(crate) fn take_wishes(&mut self) -> Vec<Wish> {
        self.native.wishes.take()
    }
    /// What the application knows about the pointer lock.
    pub(crate) fn known_lock(&self) -> PointerLock {
        self.native.lock.get()
    }
    /// Whether the application thinks that the window has the focus.
    pub(crate) fn known_focus(&self) -> bool {
        self.native.has_focus.get()
    }
    /// Whether the application thinks that the window covers the screen.
    pub(crate) fn known_fullscreen(&self) -> bool {
        self.native.is_fullscreen.get()
    }
}
impl Window {
    /// The mouse moved while the pointer is locked. The elements get it that also get raw keys.
    pub fn motion(&mut self, event: MotionEvent) {
        let path = self.key_path();
        self.dispatch(&path, On::Motion, &EventState::new(Data::Motion(event)));
    }
    /// Tells all elements that listen, also disabled ones, that something about the window changed.
    pub fn window_changed(&mut self, change: WindowChange) {
        let shared = &self.native;
        match change {
            WindowChange::Focus(has_focus) => shared.has_focus.set(has_focus),
            WindowChange::Lock(lock) => shared.lock.set(lock),
            WindowChange::LockRefused => {}
            WindowChange::Fullscreen(is_on) => shared.is_fullscreen.set(is_on),
        }
        // This is rare, so no list of these elements is kept.
        let listeners: Vec<Named> = self.tree.listening(On::Window);
        for e in listeners {
            self.dispatch_to(e, On::Window, &EventState::new(Data::Window(change)));
        }
        self.run_requests();
    }
}
