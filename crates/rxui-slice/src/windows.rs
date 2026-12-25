//! Several windows whose content can move from one to another.
use crate::{
    entity::Entity,
    movable::Store,
    record::Fill,
    view::{View, build},
    window::Window,
};
use std::{
    fmt,
    ops::{Deref, DerefMut},
    rc::Rc,
};

/// Names a window of a [`Windows`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowId(u16);

/// Windows that share their elements, so that a [`Movable`](crate::Movable) can go from one to
/// another.
///
/// After a window took a movable, the other one needs a frame too. Until then, its last picture
/// stays right. The order of the frames does not matter.
#[derive(Default)]
pub struct Windows {
    store: Store,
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
        let mut window = Window::with_store(content, size, scale_factor, &mut self.store);
        window.tree.exchange(&mut self.store);
        let id = WindowId(window.id);
        self.all.push(window);
        id
    }
    /// All windows in the order in which they opened.
    pub fn ids(&self) -> impl Iterator<Item = WindowId> {
        self.all.iter().map(|w| WindowId(w.id))
    }
    /// Gives access to a window, or nothing if it is closed.
    pub fn get(&mut self, id: WindowId) -> Option<OpenWindow<'_>> {
        let window = self.all.iter_mut().find(|w| w.id == id.0)?;
        window.tree.exchange(&mut self.store);
        let mut open = OpenWindow {
            window,
            store: &mut self.store,
        };
        open.come_back();
        Some(open)
    }
    /// Closes a window. Movables in it that have another handle stay, and can be shown in another
    /// window. Everything else ends, and `on_unmount` runs.
    pub fn close(&mut self, id: WindowId) {
        let Some(open) = self.get(id) else {
            return;
        };
        open.window.close();
        drop(open);
        self.all.retain(|w| w.id != id.0);
    }
}
impl Drop for Windows {
    fn drop(&mut self) {
        if self.all.is_empty() && self.store.has_movables() {
            // Only a window can end them.
            self.open_content(Rc::new(|_| ()), [0.; 2], 1.);
        }
        let ids: Vec<_> = self.ids().collect();
        for (at, &id) in ids.iter().enumerate() {
            if at == ids.len() - 1
                && let Some(last) = self.get(id)
            {
                last.window.end_all_movables();
            }
            self.close(id);
        }
    }
}

/// Access to one of several windows.
pub struct OpenWindow<'a> {
    window: &'a mut Window,
    store: &'a mut Store,
}
impl fmt::Debug for OpenWindow<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.window.fmt(f)
    }
}
impl Deref for OpenWindow<'_> {
    type Target = Window;
    fn deref(&self) -> &Window {
        self.window
    }
}
impl DerefMut for OpenWindow<'_> {
    fn deref_mut(&mut self) -> &mut Window {
        self.window
    }
}
impl Drop for OpenWindow<'_> {
    fn drop(&mut self) {
        self.window.tree.exchange(self.store);
    }
}
