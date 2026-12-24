#![doc = include_str!("../README.md")]

use std::{error::Error as StdError, fmt, marker::PhantomData, rc::Rc, sync::Arc};
use winit::window::{Window, WindowId};

#[cfg(all(target_os = "macos", feature = "appkit"))]
#[allow(unsafe_code)]
mod macos;
#[cfg(all(target_os = "macos", feature = "appkit"))]
use macos as platform;
#[cfg(all(target_os = "windows", feature = "win32"))]
#[allow(unsafe_code)]
mod windows;
#[cfg(all(target_os = "windows", feature = "win32"))]
use windows as platform;
#[cfg(not(any(
    all(target_os = "macos", feature = "appkit"),
    all(target_os = "windows", feature = "win32")
)))]
mod unsupported;
#[cfg(not(any(
    all(target_os = "macos", feature = "appkit"),
    all(target_os = "windows", feature = "win32")
)))]
use unsupported as platform;

/// A failure to initialize the platform, register a window or capture the pointer.
#[derive(Debug, Clone)]
pub struct Error(pub(crate) String);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl StdError for Error {}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// Not known: the platform cannot tell, or the query failed.
    Unavailable,
    /// No window is under the pointer.
    NoWindow,
    /// A window decoration, or a window that is not registered.
    Foreign,
    /// The content of a registered window.
    Window {
        /// The registered window.
        window: WindowId,
        /// Position in the window's content, in logical units.
        position: [f64; 2],
    },
}
/// The state of an adapter's primary-button drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureState {
    /// No drag is running.
    Idle,
    /// The button is held after a press in this window.
    Held(WindowId),
    /// The button was released, and the target at that moment was recorded.
    Released(WindowId),
    /// The system cancelled the drag. Do not accept a drop.
    Lost(WindowId),
}
/// An event of a running drag, from [`Adapter::take_signals`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Signal {
    /// The pointer moved, possibly outside the source window.
    Motion {
        /// The window the drag started in.
        source: WindowId,
        /// Position from the source window's content origin, in physical pixels.
        position: [f64; 2],
    },
    /// The primary button was released. [`Adapter::target_at_pointer`] has the drop target.
    Released {
        /// The window the drag started in.
        source: WindowId,
        /// Position from the source window's content origin, in physical pixels.
        position: [f64; 2],
    },
    /// The system cancelled the drag.
    Lost {
        /// The window the drag started in.
        source: WindowId,
    },
}
/// Drags between AppKit (macOS) or Win32 (Windows) windows.
///
/// Create it on the event-loop thread and register windows before input arrives. Start a
/// drag with [`Self::begin_capture`] after the primary press, and take its signals until
/// it ends, even when no other input arrives. The signals describe the drag only. Take
/// other input from winit.
///
/// On Linux, use `X11Adapter` or `WaylandAdapter`.
///
/// An adapter stays on its thread. It is neither `Send` nor `Sync`:
///
/// ```compile_fail
/// fn requires_send<T: Send>() {}
/// requires_send::<draglet::Adapter>();
/// ```
///
/// ```compile_fail
/// fn requires_sync<T: Sync>() {}
/// requires_sync::<draglet::Adapter>();
/// ```
pub struct Adapter {
    inner: platform::Adapter,
    _thread: PhantomData<Rc<()>>,
}
impl Adapter {
    /// Installs the platform hooks. Call it on the event-loop thread.
    ///
    /// # Errors
    ///
    /// Fails on platforms other than macOS and Windows, without the `appkit` or `win32`
    /// feature, and on macOS outside the main thread.
    pub fn new() -> Result<Self, Error> {
        Ok(Self {
            inner: platform::Adapter::new()?,
            _thread: PhantomData,
        })
    }
    /// Makes a window a possible drag source and target. Call it before input arrives.
    pub fn register(&mut self, window: &Arc<Window>) -> Result<(), Error> {
        self.inner.register(window)
    }
    /// Removes a window and cancels its drag. Call it before closing the window.
    pub fn unregister(&mut self, id: WindowId) -> Result<(), Error> {
        self.inner.unregister(id)
    }
    /// Starts a drag after a primary press in a registered window.
    pub fn begin_capture(&mut self, id: WindowId) -> Result<(), Error> {
        self.inner.begin_capture(id)
    }
    /// Ends the drag that started in this window. A newer drag is not affected.
    pub fn end_capture(&mut self, id: WindowId) {
        self.inner.end_capture(id);
    }
    /// The state of the current drag, checked against the system.
    pub fn capture_state(&mut self) -> CaptureState {
        self.inner.capture_state()
    }
    /// Takes the signals since the last call. Call it on the event-loop thread.
    pub fn take_signals(&mut self) -> Vec<Signal> {
        self.inner.take_signals()
    }
    /// What is under the pointer now.
    ///
    /// After the release it is the target at the moment of the release, if that window is
    /// still registered. It is never an earlier hover position.
    pub fn target_at_pointer(&mut self) -> Target {
        self.inner.target_at_pointer()
    }
}

#[cfg(all(test, not(any(target_os = "macos", target_os = "windows"))))]
mod tests {
    #[test]
    fn unsupported_platform_fails_before_installing_hooks() {
        let error = super::Adapter::new()
            .err()
            .expect("unsupported adapter must fail");
        assert!(error.to_string().contains("disabled or unavailable"));
    }
}

/// Compositor-driven same-client Wayland dragging on the application's connection.
#[cfg(all(feature = "wayland", unix, not(target_os = "macos")))]
#[allow(unsafe_code)]
pub mod wayland;
/// Safe X11 protocol backend.
///
/// Must be armed before the initiating press.
#[cfg(all(feature = "x11", unix, not(target_os = "macos")))]
pub mod x11;

/// What an X11 or Wayland adapter can do on the current connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// Can tell which registered window is under the pointer during a drag.
    pub authoritative_targeting: bool,
    /// Can capture the pointer without confining it to a window.
    pub pointer_capture: bool,
    /// Reports when the system cancels a drag.
    pub capture_loss_notification: bool,
}
