//! Several windows whose content can move from one to another.
use crate::{
    entity::Entity,
    movable::Store,
    native::{Place, Shared},
    record::Fill,
    view::{View, build},
    window::Window,
};
use std::{fmt, rc::Rc};

/// Names a window of a [`Windows`]. It never means another window, also after this one closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowId(u64);

impl WindowId {
    pub(crate) fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(
            NEXT.try_update(Relaxed, Relaxed, |id| id.checked_add(1))
                .expect("window IDs exhausted"),
        )
    }
}

#[cfg(feature = "devtools")]
impl WindowId {
    pub(crate) fn number(self) -> u64 {
        self.0
    }
}

/// Windows that share their elements, so that a [`Movable`](crate::Movable) can go from one to
/// another.
///
/// After a window took a movable, the other one needs a frame too. Until then, its last picture
/// stays right. The order of the frames does not matter.
#[derive(Default)]
pub struct Windows {
    /// Empty while a window has the elements.
    store: Store,
    /// The place in `all` of the window that has the elements. It keeps them until another one
    /// needs them, so a single window never gives them back.
    lent: Option<usize>,
    all: Vec<Window>,
}
impl fmt::Debug for Windows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.ids()).finish()
    }
}
impl Windows {
    /// Makes a set without windows.
    pub fn new() -> Self {
        Self::default()
    }
    /// Shows a view in a new window. See [`Window::new`].
    pub fn open<V: View>(
        &mut self,
        view: &Entity<V>,
        size: [f32; 2],
        scale_factor: f32,
    ) -> WindowId {
        self.open_content(build(view), size, scale_factor)
    }
    fn open_content(&mut self, content: Fill, size: [f32; 2], scale_factor: f32) -> WindowId {
        self.open_with(Window::parts(), content, size, scale_factor)
    }
    pub(crate) fn open_with(
        &mut self,
        parts: (u16, Rc<Shared>, Rc<Place>),
        content: Fill,
        size: [f32; 2],
        scale_factor: f32,
    ) -> WindowId {
        self.take_back();
        let window = Window::with_store(parts, content, size, scale_factor, &mut self.store);
        let id = window.identity;
        self.lent = Some(self.all.len());
        self.all.push(window);
        id
    }
    /// All windows in the order in which they opened.
    pub fn ids(&self) -> impl Iterator<Item = WindowId> {
        self.all.iter().map(|w| w.identity)
    }
    /// Gives access to a window, or nothing if it is closed.
    pub fn get(&mut self, id: WindowId) -> Option<&mut Window> {
        let at = self.all.iter().position(|w| w.identity == id)?;
        if self.lent != Some(at) {
            self.take_back();
            self.all[at].tree.exchange(&mut self.store);
            self.lent = Some(at);
        }
        let window = &mut self.all[at];
        window.come_back();
        Some(window)
    }
    /// Whether a window is open, beside that of the inspector.
    #[cfg(not(feature = "devtools"))]
    pub(crate) fn has_app_window(&self) -> bool {
        !self.all.is_empty()
    }
    /// Whether a window is open, beside that of the inspector.
    #[cfg(feature = "devtools")]
    pub(crate) fn has_app_window(&self) -> bool {
        self.all.iter().any(|window| !window.is_tool)
    }
    /// The window from the last [`Self::get`] or [`Self::open`], if it is still open.
    pub(crate) fn last(&self) -> Option<&Window> {
        self.lent.map(|at| &self.all[at])
    }
    fn take_back(&mut self) {
        if let Some(at) = self.lent.take() {
            self.all[at].tree.exchange(&mut self.store);
        }
    }
    /// Closes a window. Movables in it that have another handle stay, and can be shown in another
    /// window. Everything else ends, and `on_unmount` runs.
    pub fn close(&mut self, id: WindowId) {
        let Some(window) = self.get(id) else {
            return;
        };
        window.close();
        self.take_back();
        let at = self.all.iter().position(|w| w.identity == id);
        // `on_unmount` runs when this is dropped, and can use this thread's windows.
        drop(at.map(|at| self.all.remove(at)));
    }
}
impl Drop for Windows {
    fn drop(&mut self) {
        self.take_back();
        if self.all.is_empty() && self.store.has_movables() {
            // Only a window can end them.
            self.open_content(Rc::new(|_| ()), [0.; 2], 1.);
        }
        let ids: Vec<_> = self.ids().collect();
        for (at, &id) in ids.iter().enumerate() {
            if at == ids.len() - 1
                && let Some(last) = self.get(id)
            {
                last.end_all_movables();
            }
            self.close(id);
        }
    }
}
