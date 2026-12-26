//! The pointer lock and relative motion on Wayland.
//!
//! winit has both, but it drops the time of a motion, and the events that say whether the
//! compositor locked the pointer or ended the lock. So the host has a pointer object of its own.
//! It uses the first seat.
use super::display::{Display, Events};
use crate::{
    MotionEvent,
    host::{
        capture::{Lock, Native},
        now,
    },
};
use std::sync::Arc;
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_pointer::WlPointer,
        wl_seat::{self, WlSeat},
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::{
    pointer_constraints::zv1::client::{
        zwp_locked_pointer_v1::{self, ZwpLockedPointerV1},
        zwp_pointer_constraints_v1::{Lifetime, ZwpPointerConstraintsV1},
    },
    relative_pointer::zv1::client::{
        zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1,
        zwp_relative_pointer_v1::{self, ZwpRelativePointerV1},
    },
};
use winit::window::{Fullscreen, Window};

/// What the compositor told, in its order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum News {
    Motion(MotionEvent),
    /// A lock with this number started.
    Locked(u32),
    /// The compositor ended it.
    Unlocked(u32),
}
/// The mouse of the first seat. It comes and goes with the device.
#[derive(Debug, Default)]
pub(in crate::host) struct Mouse {
    pub manager: Option<ZwpRelativePointerManagerV1>,
    pointer: Option<(WlPointer, ZwpRelativePointerV1)>,
    pub(super) news: Vec<News>,
    /// The number of the last lock.
    locks: u32,
}
impl Mouse {
    fn free(&mut self) {
        if let Some((pointer, relative)) = self.pointer.take() {
            relative.destroy();
            if pointer.version() >= 3 {
                pointer.release();
            }
        }
    }
}

/// Seconds on the clock of [`now`]. The protocol does not name its clock, so a time that cannot be
/// right becomes the time of arrival.
fn seconds(utime: u64, now: f64) -> f64 {
    let time = utime as f64 / 1e6;
    match now - time {
        -0.001..1. => time.min(now),
        _ => now,
    }
}

impl Dispatch<WlSeat, ()> for Events {
    fn event(
        this: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        (): &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        else {
            return;
        };
        this.capabilities = Some(capabilities);
        let mouse = &mut this.mouse;
        if !capabilities.contains(wl_seat::Capability::Pointer) {
            mouse.free();
        } else if let (None, Some(manager)) = (&mouse.pointer, &mouse.manager) {
            let pointer = seat.get_pointer(handle, ());
            let relative = manager.get_relative_pointer(&pointer, handle, ());
            mouse.pointer = Some((pointer, relative));
        }
    }
}
impl Dispatch<ZwpRelativePointerV1, ()> for Events {
    fn event(
        this: &mut Self,
        _: &ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion {
            utime_hi,
            utime_lo,
            dx_unaccel,
            dy_unaccel,
            ..
        } = event
        {
            let utime = u64::from(utime_hi) << 32 | u64::from(utime_lo);
            this.mouse.news.push(News::Motion(MotionEvent {
                delta: [dx_unaccel, dy_unaccel],
                time: seconds(utime, now()),
            }));
        }
    }
}
/// The data is the number of the lock.
impl Dispatch<ZwpLockedPointerV1, u32> for Events {
    fn event(
        this: &mut Self,
        _: &ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        number: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_locked_pointer_v1::Event::Locked => this.mouse.news.push(News::Locked(*number)),
            zwp_locked_pointer_v1::Event::Unlocked => {
                this.mouse.news.push(News::Unlocked(*number));
            }
            _ => {}
        }
    }
}
delegate_noop!(Events: ignore WlPointer);
delegate_noop!(Events: ignore ZwpPointerConstraintsV1);
delegate_noop!(Events: ignore ZwpRelativePointerManagerV1);

/// A window on Wayland.
pub(super) struct WaylandWindow {
    pub display: Arc<Display>,
    pub surface: WlSurface,
    pub native: Arc<Window>,
    lock: Option<(ZwpLockedPointerV1, u32)>,
}
impl WaylandWindow {
    pub fn new(display: Arc<Display>, surface: WlSurface, native: Arc<Window>) -> Self {
        Self {
            display,
            surface,
            native,
            lock: None,
        }
    }
    /// Whether this window made the lock with this number, and did not end it.
    pub fn has_lock(&self, number: u32) -> bool {
        self.lock.as_ref().is_some_and(|lock| lock.1 == number)
    }
}
impl Native for WaylandWindow {
    fn lock(&mut self, _: bool) -> Result<Lock, String> {
        let constraints = (self.display.constraints.as_ref())
            .ok_or("the compositor does not know pointer constraints")?;
        let mut queue = self.display.dispatch();
        let mouse = &mut queue.1.mouse;
        let (pointer, _) = (mouse.pointer.as_ref())
            .ok_or("there is no mouse, or the compositor does not know relative motion")?;
        // It ends with the focus, and does not come back by itself.
        let lifetime = Lifetime::Oneshot;
        let number = mouse.locks + 1;
        let handle = &self.display.handle;
        let lock = constraints.lock_pointer(&self.surface, pointer, None, lifetime, handle, number);
        mouse.locks = number;
        drop(queue);
        self.lock = Some((lock, number));
        self.display.flush();
        Ok(Lock::Waiting)
    }
    fn unlock(&mut self) {
        if let Some((lock, _)) = self.lock.take() {
            lock.destroy();
            self.display.flush();
        }
    }
    fn set_cursor_visible(&mut self, is_visible: bool) {
        self.native.set_cursor_visible(is_visible);
    }
    fn set_fullscreen(&mut self, is_fullscreen: bool) {
        (self.native).set_fullscreen(is_fullscreen.then_some(Fullscreen::Borderless(None)));
    }
    fn drag(&mut self) -> Result<(), String> {
        self.native.drag_window().map_err(|error| error.to_string())
    }
}
impl Drop for WaylandWindow {
    fn drop(&mut self) {
        self.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_of_another_clock_is_not_used() {
        assert_eq!(seconds(99_500_000, 100.), 99.5);
        // The compositor and the application read the clock one after the other.
        assert_eq!(seconds(100_000_500, 100.), 100.);
        assert_eq!(seconds(5_000_000, 100.), 100.);
        assert_eq!(seconds(1_700_000_000_000_000, 100.), 100.);
    }
}
