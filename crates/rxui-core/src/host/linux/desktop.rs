//! The window manager and the mouse on X11, on a connection of its own.
//!
//! winit only knows the changes of fullscreen that it asked for itself. While it confines the
//! pointer, the server sends it each motion twice, because it is the client with the grab. It does
//! not give the time either, so nothing could tell the copies apart. This connection has no grab.
use crate::{
    MotionEvent,
    host::{
        capture::{Lock, Native},
        now,
    },
};
use std::{rc::Rc, sync::Arc};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{CursorGrabMode, Window},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xinput::{self, ConnectionExt as _, RawMotionEvent, XIEventMask},
        xproto::{Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask},
    },
    rust_connection::RustConnection,
};

type Error = Box<dyn std::error::Error>;

/// Each device that moves the pointer, and not again the mice behind it.
const ALL_MASTER_DEVICES: u16 = 1;

/// The steps to the right and down, without acceleration.
fn delta(event: &RawMotionEvent) -> [f64; 2] {
    let mut delta = [0.; 2];
    let words = event.valuator_mask.iter().enumerate();
    let axes = words.flat_map(|(at, word)| {
        (0..32)
            .filter(move |bit| word & 1 << bit != 0)
            .map(move |bit| at * 32 + bit)
    });
    for (axis, value) in axes.zip(&event.axisvalues_raw) {
        if let Some(delta) = delta.get_mut(axis) {
            *delta = f64::from(value.integral) + f64::from(value.frac) / 2f64.powi(32);
        }
    }
    delta
}
/// Seconds on the clock of [`now`]. The server counts milliseconds on the same clock, and starts
/// again after 49 days. A time that cannot be right becomes the time of arrival.
fn seconds(time: u32, now: f64) -> f64 {
    let age = ((now * 1e3) as u64 as u32).wrapping_sub(time);
    if age < 1000 {
        now - f64::from(age) / 1e3
    } else {
        now
    }
}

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
        connection.xinput_xi_query_version(2, 2)?.reply()?;
        Ok(Self {
            state: atom(b"_NET_WM_STATE")?,
            fullscreen: atom(b"_NET_WM_STATE_FULLSCREEN")?,
            root: connection.setup().roots[screen].root,
            connection,
        })
    }
    /// Starts or ends the events for [`Self::motion`].
    fn follow_motion(&self, is_on: bool) -> Result<(), Error> {
        let mask = match is_on {
            true => XIEventMask::RAW_MOTION,
            false => XIEventMask::default(),
        };
        let masks = [xinput::EventMask {
            deviceid: ALL_MASTER_DEVICES,
            mask: vec![mask],
        }];
        (self.connection.xinput_xi_select_events(self.root, &masks)?).check()?;
        // These are from before.
        while self.connection.poll_for_event()?.is_some() {}
        Ok(())
    }
    /// The next motion that has arrived. It never waits.
    pub fn motion(&self) -> Option<MotionEvent> {
        loop {
            let event = self.connection.poll_for_event();
            let event = event.inspect_err(|error| log::error!("no motion from X11: {error}"));
            if let Event::XinputRawMotion(event) = event.ok()?? {
                let delta = delta(&event);
                // A wheel has axes too.
                if delta != [0.; 2] {
                    let time = seconds(event.time, now());
                    return Some(MotionEvent { delta, time });
                }
            }
        }
    }
    /// The first window on the way from the root to the pointer that `is_ours`, and the place in it
    /// in physical pixels.
    pub fn window_at_pointer(
        &self,
        is_ours: impl Fn(u32) -> bool,
    ) -> Result<Option<(u32, [f32; 2])>, Error> {
        let pointer = self.connection.query_pointer(self.root)?.reply()?;
        let (x, y) = (pointer.root_x, pointer.root_y);
        let mut window = self.root;
        loop {
            let place = self
                .connection
                .translate_coordinates(self.root, window, x, y)?
                .reply()?;
            if is_ours(window) {
                return Ok(Some((window, [place.dst_x, place.dst_y].map(f32::from))));
            }
            if place.child == 0 {
                return Ok(None);
            }
            window = place.child;
        }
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
    /// The width of the border at the left, and the height of the title bar.
    fn frame(&self, window: u32) -> Result<[i32; 2], Error> {
        let name = self.connection.intern_atom(true, b"_NET_FRAME_EXTENTS")?;
        let name = name.reply()?.atom;
        let kind = AtomEnum::CARDINAL;
        let sides = self
            .connection
            .get_property(false, window, name, kind, 0, 4)?
            .reply()?;
        let sides: Vec<_> = sides.value32().into_iter().flatten().collect();
        Ok(match sides[..] {
            [left, _, top, _] => [left as i32, top as i32],
            _ => [0; 2],
        })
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
    /// Where the frame of the window is. The answer of winit can be from the time before the window
    /// had a frame. This asks the server.
    pub fn position(&self) -> Option<[f64; 2]> {
        let inner = self.native.inner_position().ok()?;
        let (desktop, window) = self.desktop.as_ref()?;
        let [left, top] = desktop
            .frame(*window)
            .inspect_err(|error| log::warn!("the frame of a window is unknown: {error}"))
            .ok()?;
        Some([inner.x - left, inner.y - top].map(f64::from))
    }
    pub fn desktop(&self) -> Option<&Desktop> {
        self.desktop.as_ref().map(|(desktop, _)| &**desktop)
    }
    pub fn number(&self) -> Option<u32> {
        self.desktop.as_ref().map(|(_, number)| *number)
    }
    /// Where the pointer is, in physical pixels from the top left.
    pub fn pointer(&self) -> Option<[f32; 2]> {
        let (desktop, number) = self.desktop.as_ref()?;
        let place = desktop
            .connection
            .query_pointer(*number)
            .ok()?
            .reply()
            .ok()?;
        Some([place.win_x, place.win_y].map(f32::from))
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
    fn lock(&mut self, _: bool) -> Result<Lock, String> {
        let (desktop, _) = (self.desktop.as_ref()).ok_or("the mouse cannot be followed")?;
        desktop
            .follow_motion(true)
            .map_err(|error| error.to_string())?;
        // X11 has no lock. Relative motion comes from the device, so it does not stop at the edge.
        let result = self.native.set_cursor_grab(CursorGrabMode::Confined);
        result.map_err(|error| error.to_string())?;
        Ok(Lock::Confined)
    }
    fn unlock(&mut self) {
        if let Some((desktop, _)) = &self.desktop
            && let Err(error) = desktop.follow_motion(false)
        {
            log::warn!("the mouse is still followed: {error}");
        }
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
    fn drag(&mut self) -> Result<(), String> {
        self.native.drag_window().map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use x11rb::protocol::xinput::Fp3232;

    #[test]
    fn axes_that_did_not_move_are_left_out() {
        let value = |integral, frac| Fp3232 { integral, frac };
        let mut event = RawMotionEvent {
            valuator_mask: vec![0b11],
            axisvalues_raw: vec![value(-2, 1 << 31), value(3, 0)],
            ..RawMotionEvent::default()
        };
        assert_eq!(delta(&event), [-1.5, 3.]);
        // Down, and the wheel.
        event.valuator_mask = vec![0b1010];
        assert_eq!(delta(&event), [0., -1.5]);
    }
    #[test]
    fn the_server_starts_to_count_again() {
        assert_eq!(seconds(99_990, 100.), 99.99);
        let wrap = f64::from(u32::MAX) / 1e3;
        assert!((seconds(u32::MAX - 9, wrap + 0.01) - wrap).abs() < 0.011);
        assert_eq!(seconds(5, 100.), 100.);
        // The clock of the server was read later.
        assert_eq!(seconds(100_001, 100.), 100.);
    }
}
