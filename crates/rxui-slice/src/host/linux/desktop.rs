//! The window manager on X11.
//!
//! winit only knows the changes of fullscreen that it asked for itself. So the host asks and looks
//! on a connection of its own.
use crate::{PointerLock, host::capture::Native};
use std::{rc::Rc, sync::Arc};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{CursorGrabMode, Window},
};
use x11rb::{
    connection::Connection,
    protocol::xproto::{Atom, AtomEnum, ClientMessageEvent, ConnectionExt, EventMask},
    rust_connection::RustConnection,
};

type Error = Box<dyn std::error::Error>;

#[derive(Debug)]
pub(super) struct Desktop {
    connection: RustConnection,
    root: u32,
    state: Atom,
    fullscreen: Atom,
}
impl Desktop {
    pub fn new() -> Result<Self, Error> {
        let (connection, screen) = x11rb::connect(None)?;
        let atom = |name: &[u8]| -> Result<Atom, Error> {
            Ok(connection.intern_atom(false, name)?.reply()?.atom)
        };
        Ok(Self {
            state: atom(b"_NET_WM_STATE")?,
            fullscreen: atom(b"_NET_WM_STATE_FULLSCREEN")?,
            root: connection.setup().roots[screen].root,
            connection,
        })
    }
    fn is_fullscreen(&self, window: u32) -> Result<bool, Error> {
        let kind = AtomEnum::ATOM;
        let states = self
            .connection
            .get_property(false, window, self.state, kind, 0, 64)?
            .reply()?;
        let mut states = states.value32().into_iter().flatten();
        Ok(states.any(|state| state == self.fullscreen))
    }
    fn set_fullscreen(&self, window: u32, is_on: bool) -> Result<(), Error> {
        // The last number says that this is an application.
        let data = [u32::from(is_on), self.fullscreen, 0, 1, 0];
        let message = ClientMessageEvent::new(32, window, self.state, data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.connection
            .send_event(false, self.root, mask, message)?;
        Ok(self.connection.flush()?)
    }
}

/// A window on X11.
pub(super) struct X11Window {
    pub native: Arc<Window>,
    desktop: Option<(Rc<Desktop>, u32)>,
}
impl X11Window {
    pub fn new(native: Arc<Window>, desktop: Option<Rc<Desktop>>) -> Self {
        let number = match native.window_handle().map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Xlib(raw)) => Some(raw.window as u32),
            Ok(RawWindowHandle::Xcb(raw)) => Some(raw.window.get()),
            _ => None,
        };
        Self {
            desktop: desktop.zip(number),
            native,
        }
    }
    /// Asks the server, so this is only for events that a change of fullscreen causes.
    pub fn is_fullscreen(&self) -> bool {
        self.desktop.as_ref().is_some_and(|(desktop, window)| {
            desktop.is_fullscreen(*window).unwrap_or_else(|error| {
                log::warn!("the state of a window is unknown: {error}");
                false
            })
        })
    }
}
impl Native for X11Window {
    fn lock(&mut self, _: bool) -> Result<PointerLock, String> {
        // X11 has no lock. Relative motion comes from the device, so it does not stop at the edge.
        let result = self.native.set_cursor_grab(CursorGrabMode::Confined);
        result.map_err(|error| error.to_string())?;
        Ok(PointerLock::Confined)
    }
    fn unlock(&mut self) {
        if let Err(error) = self.native.set_cursor_grab(CursorGrabMode::None) {
            log::error!("the pointer stays confined: {error}");
        }
    }
    fn set_cursor_visible(&mut self, is_visible: bool) {
        self.native.set_cursor_visible(is_visible);
    }
    fn set_fullscreen(&mut self, is_fullscreen: bool) {
        if let Some((desktop, window)) = &self.desktop
            && let Err(error) = desktop.set_fullscreen(*window, is_fullscreen)
        {
            log::warn!("fullscreen did not change: {error}");
        }
    }
}
