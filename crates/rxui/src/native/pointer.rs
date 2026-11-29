//! Window-owned cursor visibility and native pointer grab state.
use rxui_host::winit::{
    error::ExternalError,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{CursorGrabMode, Window},
};

/// Native grab selected by [`super::WindowHandle::set_pointer_lock`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerLock {
    /// Unbounded relative motion; the cursor stays in place.
    Locked,
    /// Cursor confined to the window, used when locking is unavailable.
    Confined,
}

/// What RXUI can observe about its current native pointer-grab request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PointerLockState {
    /// RXUI has no outstanding request. Automatic release errors are reported separately.
    #[default]
    Released,
    /// The backend synchronously confirmed the grab when requested.
    Confirmed(PointerLock),
    /// The backend accepted the request and exposes no activation or revocation feedback.
    /// On Wayland, the compositor may defer, deny, or revoke the grab.
    Unobservable(PointerLock),
}

impl PointerLockState {
    /// Grab mode selected for the outstanding request, regardless of confirmation.
    pub fn requested_mode(self) -> Option<PointerLock> {
        match self {
            Self::Released => None,
            Self::Confirmed(mode) | Self::Unobservable(mode) => Some(mode),
        }
    }
}

fn grab_is_synchronous(handle: RawWindowHandle) -> bool {
    matches!(
        handle,
        RawWindowHandle::AppKit(_)
            | RawWindowHandle::Win32(_)
            | RawWindowHandle::Xlib(_)
            | RawWindowHandle::Xcb(_)
    )
}

#[derive(Default)]
pub(super) struct State {
    pub hidden: bool,
    pub lock: PointerLockState,
    pub error: Option<String>,
    release_pending: bool,
    visible: Option<bool>,
    hovered_hidden: bool,
}
impl State {
    pub fn set_lock(
        &mut self,
        window: &Window,
        locked: bool,
    ) -> Result<Option<PointerLock>, ExternalError> {
        if locked && !window.has_focus() {
            return Err(ExternalError::Ignored);
        }
        let synchronous = window
            .window_handle()
            .is_ok_and(|handle| grab_is_synchronous(handle.as_raw()));
        self.request(locked, synchronous, |mode| window.set_cursor_grab(mode))?;
        self.visibility(window, self.hovered_hidden);
        Ok(self.lock.requested_mode())
    }

    fn request(
        &mut self,
        locked: bool,
        synchronous: bool,
        mut set_grab: impl FnMut(CursorGrabMode) -> Result<(), ExternalError>,
    ) -> Result<(), ExternalError> {
        let lock = if locked {
            match set_grab(CursorGrabMode::Locked) {
                Ok(()) => Some(PointerLock::Locked),
                Err(_) => {
                    set_grab(CursorGrabMode::Confined)?;
                    Some(PointerLock::Confined)
                }
            }
        } else {
            set_grab(CursorGrabMode::None)?;
            None
        };
        self.lock = match lock {
            Some(mode) if synchronous => PointerLockState::Confirmed(mode),
            Some(mode) => PointerLockState::Unobservable(mode),
            None => PointerLockState::Released,
        };
        self.release_pending = false;
        self.error = None;
        Ok(())
    }

    pub fn deactivate(&mut self) {
        self.release_pending |= std::mem::take(&mut self.lock) != PointerLockState::Released;
    }

    pub fn release_on_deactivation(&mut self, window: &Window) {
        self.deactivate();
        self.sync(window, self.hovered_hidden);
    }
    pub fn visibility(&mut self, window: &Window, hovered_hidden: bool) {
        self.hovered_hidden = hovered_hidden;
        let visible = !(self.hidden || self.lock.requested_mode().is_some() || hovered_hidden);
        if self.visible != Some(visible) {
            window.set_cursor_visible(visible);
            self.visible = Some(visible);
        }
    }
    pub fn sync(&mut self, window: &Window, hovered_hidden: bool) {
        self.release(|mode| window.set_cursor_grab(mode));
        self.visibility(window, hovered_hidden);
    }

    fn release(&mut self, set_grab: impl FnOnce(CursorGrabMode) -> Result<(), ExternalError>) {
        if std::mem::take(&mut self.release_pending)
            && let Err(error) = set_grab(CursorGrabMode::None)
        {
            // Keep failure observable without turning deactivation into a fatal
            // runner error. Logical capture always ends and never re-arms itself.
            self.error = Some(error.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rxui_host::winit::raw_window_handle::{WaylandWindowHandle, XlibWindowHandle};

    #[test]
    fn wayland_grab_request_has_no_confirmation_and_focus_loss_releases_it() {
        let handle = WaylandWindowHandle::new(std::ptr::NonNull::dangling());
        let mut state = State::default();
        state
            .request(true, grab_is_synchronous(handle.into()), |mode| {
                assert_eq!(mode, CursorGrabMode::Locked);
                Ok(())
            })
            .unwrap();
        assert_eq!(
            state.lock,
            PointerLockState::Unobservable(PointerLock::Locked)
        );
        assert_eq!(state.lock.requested_mode(), Some(PointerLock::Locked));

        state.deactivate();
        assert_eq!(state.lock, PointerLockState::Released);
        state.release(|mode| {
            assert_eq!(mode, CursorGrabMode::None);
            Err(ExternalError::Ignored)
        });
        assert!(state.error.is_some());
        state.release(|_| panic!("focus loss should release only once"));
        assert_eq!(state.lock.requested_mode(), None);
    }

    #[test]
    fn x11_confirms_fallback_and_failed_requests_do_not_replace_state() {
        let synchronous = grab_is_synchronous(XlibWindowHandle::new(1).into());
        let mut state = State::default();
        let mut attempts = Vec::new();
        state
            .request(true, synchronous, |mode| {
                attempts.push(mode);
                if mode == CursorGrabMode::Confined {
                    Ok(())
                } else {
                    Err(ExternalError::Ignored)
                }
            })
            .unwrap();
        assert_eq!(attempts, [CursorGrabMode::Locked, CursorGrabMode::Confined]);
        let confirmed = PointerLockState::Confirmed(PointerLock::Confined);
        assert_eq!(state.lock, confirmed);
        assert!(
            state
                .request(true, synchronous, |_| Err(ExternalError::Ignored))
                .is_err()
        );
        assert_eq!(state.lock, confirmed);
        state.request(false, synchronous, |_| Ok(())).unwrap();
        assert_eq!(state.lock, PointerLockState::Released);
    }
}
