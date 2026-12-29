//! What an application asks of the window around its elements, and what it hears about it.
//!
//! A call only leaves a wish. The host fulfills it after the current listener, see
//! `host/capture.rs`.
use crate::{
    app::{self, Request},
    focus::Modifiers,
    input::{Data, EventState, Named, On},
    refs::{current_place, in_window},
    window::Window,
    windows::WindowId,
};
use std::{
    cell::{Cell, RefCell},
    fmt,
    hash::{Hash, Hasher},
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
    /// Whether [`crate::Element::on_raw_motion`] gets events.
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
    /// When the mouse moved, in seconds on the clock of `embed::now`. X11 gives whole milliseconds.
    pub time: f64,
}
impl MotionEvent {
    /// For a host or a test.
    pub fn new(delta: [f64; 2], time: f64) -> Self {
        Self { delta, time }
    }
}
/// Something happened to the window, whoever caused it.
///
/// A panel that moved to another window also hears what differs there, see
/// [`Movable`](crate::Movable).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowEvent {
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
    Drag,
}
/// What an application can know about a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Known {
    pub has_focus: bool,
    pub lock: PointerLock,
    pub is_fullscreen: bool,
}
pub(crate) struct Shared {
    /// Names the window. No other window ever has it, unlike the number of the queue, which the
    /// next window gets.
    pub id: WindowId,
    /// The title changed to this.
    pub new_title: RefCell<Option<String>>,
    wishes: RefCell<Vec<Wish>>,
    known: Cell<Known>,
    /// See [`WindowHandle::position`].
    pub position: Cell<Option<[f32; 2]>>,
    is_maximized: Cell<bool>,
    /// The system has a request for the pointer, and has not answered.
    pub is_waiting: Cell<bool>,
    /// The place that asked for the pointer last. The lock ends when it leaves the window.
    asked_by: Cell<u16>,
}
/// Where a view is: in a window, or in a movable, which can go to another window.
pub(crate) struct Place {
    /// The number of its queue.
    id: u16,
    /// Number of mounts of each view, including views without a close handler.
    views: RefCell<rustc_hash::FxHashMap<u32, usize>>,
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
    let shared = Rc::new(Shared {
        id: WindowId::new(),
        new_title: RefCell::default(),
        wishes: RefCell::default(),
        known: Cell::default(),
        position: Cell::default(),
        is_maximized: Cell::default(),
        is_waiting: Cell::default(),
        asked_by: Cell::default(),
    });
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
        views: RefCell::default(),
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
impl Hash for WindowHandle {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Rc::as_ptr(&self.0).hash(state);
    }
}
impl Eq for WindowHandle {}
impl fmt::Debug for WindowHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WindowHandle")
    }
}
impl WindowHandle {
    /// The window that is this place.
    pub(crate) fn of(place: &Rc<Place>) -> Self {
        Self(place.clone())
    }
    /// The window that this handle means now, for a request that waits.
    pub(crate) fn target(&self) -> Weak<Shared> {
        self.0.window.borrow().clone()
    }
    /// The window whose listener runs now.
    pub(crate) fn current() -> Option<Self> {
        Self::at(current_place())
    }
    pub(crate) fn at(place: u16) -> Option<Self> {
        PLACES.with_borrow(|all| {
            let mut all = all.iter().filter_map(Weak::upgrade);
            all.find(|p| p.id == place).map(Self)
        })
    }
    pub(crate) fn showing(id: u32) -> Vec<Self> {
        PLACES.with_borrow(|all| {
            all.iter()
                .filter_map(Weak::upgrade)
                .filter(|p| p.views.borrow().contains_key(&id))
                .map(Self)
                .collect()
        })
    }
    pub(crate) fn mount(&self, id: u32) {
        *self.0.views.borrow_mut().entry(id).or_default() += 1;
    }
    pub(crate) fn unmount(&self, id: u32) {
        let mut views = self.0.views.borrow_mut();
        if let Some(count) = views.get_mut(&id) {
            *count -= 1;
            if *count == 0 {
                views.remove(&id);
            }
        }
    }
    /// Runs `f` as a listener of this place.
    pub(crate) fn inside<R>(&self, f: impl FnOnce() -> R) -> R {
        let found = WINDOWS.with_borrow(|all| {
            let window = self.0.window.borrow();
            all.iter().find(|w| w.1.ptr_eq(&window)).map(|w| w.0)
        });
        in_window(found.unwrap_or(0), self.0.id, f)
    }
    pub(crate) fn is_same_window(&self, other: &Self) -> bool {
        self.is_open() && self.0.window.borrow().ptr_eq(&other.0.window.borrow())
    }
    /// The window that this handle means now, also after the movable goes to another one.
    pub(crate) fn pinned(&self) -> Self {
        Self(Rc::new(Place {
            id: self.0.id,
            views: RefCell::default(),
            window: self.0.window.clone(),
            hides_cursor: Cell::new(false),
            known: Cell::new(None),
        }))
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
    /// [`crate::Element::on_window`] tells the result, and [`crate::Element::on_raw_motion`] gets how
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
    /// Moves the window with the pointer until the button is released. A listener for a pressed
    /// button calls this, usually on the title bar of a window
    /// [without a frame](crate::WindowOptions::frame). The system then has the pointer, so the
    /// elements get no release of the button.
    pub fn drag(&self) {
        self.wish(Wish::Drag);
    }
    /// Hides the pointer above the window without locking it. In a movable, this goes along to
    /// another window, and pauses while nothing shows the movable.
    pub fn set_cursor_hidden(&self, is_hidden: bool) {
        self.0.hides_cursor.set(is_hidden);
        #[cfg(target_arch = "wasm32")]
        crate::value::wake();
    }
    /// Whether the window is there. It is also `true` between [`crate::Cx::open_window`] and the
    /// moment when the window appears. A part does not follow this.
    pub fn is_open(&self) -> bool {
        self.shared().is_some()
    }
    fn ask(&self, request: impl FnOnce(Weak<Shared>) -> Request) {
        let window = self.0.window.borrow().clone();
        if window.strong_count() > 0 {
            app::request(request(window));
        }
    }
    /// Closes the window after the current listener, without asking its views.
    pub fn close(&self) {
        self.ask(Request::Close);
    }
    /// Closes the window if no view refuses, like the button in the title bar. See
    /// [`Cx::on_close_request`](crate::Cx::on_close_request).
    pub fn request_close(&self) {
        self.ask(Request::AskToClose);
    }
    /// Asks the desktop to minimize the window. [`Self::focus`] requests its return.
    pub fn minimize(&self) {
        self.ask(Request::Minimize);
    }
    /// Asks the desktop to maximize the window or restore its previous size.
    /// Fullscreen and fixed-size windows ignore this request.
    pub fn toggle_maximized(&self) {
        self.ask(Request::ToggleMaximized);
    }
    /// Brings the window to the front, and gives it the keyboard.
    ///
    /// Wayland decides whether that happens. Often it only marks the window in the task bar.
    pub fn focus(&self) {
        self.ask(Request::BringToFront);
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
    /// Where the top left corner of the frame is, in logical pixels from the top left of the main
    /// screen, as [`WindowOptions::position`](crate::WindowOptions::position) takes it. A part does
    /// not follow this.
    ///
    /// None before the window appears, and where the system does not tell it: on Wayland and in a
    /// browser.
    pub fn position(&self) -> Option<[f32; 2]> {
        self.shared()?.position.get()
    }
    /// Whether the desktop reports this window as maximized. A part does not follow this.
    /// Returns `false` before the window appears, after it closes, and in a browser.
    pub fn is_maximized(&self) -> bool {
        self.shared()
            .is_some_and(|shared| shared.is_maximized.get())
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
    /// The host tells where the window is.
    pub(crate) fn set_placement(&mut self, position: Option<[f32; 2]>, is_maximized: bool) {
        self.native.position.set(position);
        self.native.is_maximized.set(is_maximized);
    }
    /// What the application knows about the window.
    pub(crate) fn known(&self) -> Known {
        self.native.known.get()
    }
    pub(crate) fn cancel_buttons(&mut self) {
        while let Some((button, _)) = self.pointer.held.last() {
            self.pointer_cancelled(*button);
        }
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
                (before.lock != now.lock).then_some(WindowEvent::Lock(now.lock)),
                (before.has_focus != now.has_focus).then_some(WindowEvent::Focus(now.has_focus)),
                (before.is_fullscreen != now.is_fullscreen)
                    .then_some(WindowEvent::Fullscreen(now.is_fullscreen)),
            ];
            for change in changes.into_iter().flatten() {
                self.tell(change, Some(place.id));
            }
        }
    }
    /// Tells all listeners, or those in one place.
    fn tell(&mut self, event: WindowEvent, place: Option<u16>) {
        // This is rare, so no list of these elements is kept.
        let mut listeners: Vec<Named> = self.tree.listening(On::Window);
        if let Some(place) = place {
            listeners.retain(|e| self.tree.queue_of(e.0) == place);
        }
        for e in listeners {
            self.dispatch_to(e, On::Window, &EventState::new(Data::Window(event)));
        }
    }
    /// The handle that [`crate::Cx::window`] gives to a view of this window.
    pub fn handle(&self) -> WindowHandle {
        WindowHandle::of(&self.place)
    }
    /// Whether Cmd+W and Cmd+Q on macOS, and Ctrl+W and Ctrl+Q elsewhere, close the window and quit
    /// the application. They only do so if nothing else used the key. Without a host, nothing can
    /// close the window, so this is off at first.
    pub fn set_shortcuts(&mut self, are_on: bool) {
        self.has_shortcuts = are_on;
    }
    /// The title, if it changed since the last call. Assistive technology gets it too.
    pub(crate) fn take_title(&mut self) -> Option<String> {
        let title = self.native.new_title.take()?;
        #[cfg(feature = "accessibility")]
        self.name_accessibility(&title);
        #[cfg(feature = "devtools")]
        self.title_text.clone_from(&title);
        Some(title)
    }
    /// The mouse moved while the pointer is locked. The elements get it that also get raw keys.
    pub fn motion(&mut self, event: MotionEvent) {
        let path = self.key_path();
        self.dispatch(&path, On::Motion, &EventState::new(Data::Motion(event)));
    }
    /// Tells all elements that listen, also disabled ones, that something about the window changed.
    pub fn window_event(&mut self, event: WindowEvent) {
        if event == WindowEvent::Focus(false) {
            self.dismiss_tooltip();
            self.set_modifiers(Modifiers::default());
            self.forget_alt();
        }
        if event == WindowEvent::Focus(true) {
            self.make_active();
        }
        let mut known = self.known();
        match event {
            WindowEvent::Focus(has_focus) => known.has_focus = has_focus,
            WindowEvent::Lock(lock) => known.lock = lock,
            WindowEvent::LockRefused => {}
            WindowEvent::Fullscreen(is_on) => known.is_fullscreen = is_on,
        }
        if matches!(event, WindowEvent::Lock(_) | WindowEvent::LockRefused) {
            self.native.is_waiting.set(false);
        }
        self.native.known.set(known);
        for place in self.tree.homes.places(self.id) {
            place.known.set(Some(known));
        }
        self.tell(event, None);
        self.run_requests();
    }
}
