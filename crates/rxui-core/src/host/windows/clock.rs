//! Tells when the window manager starts a new picture of the screen.
//!
//! Windows tells no program by itself, but a thread can wait for it. The thread only waits after a
//! window has drawn, so an application without changes wakes nobody.
#![allow(unsafe_code)]
use super::{native::now, rules};
use crate::host::Message;
use std::{
    sync::{Arc, Condvar, Mutex, PoisonError},
    thread,
    time::Duration,
};
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use winit::event_loop::EventLoopProxy;

#[derive(Default)]
struct Wish {
    /// Seconds between two refreshes, if a window wants the next one.
    interval: Option<f64>,
    is_over: bool,
}
#[derive(Default)]
struct Shared {
    wish: Mutex<Wish>,
    has_news: Condvar,
}
impl Shared {
    fn change(&self, f: impl FnOnce(&mut Wish)) {
        // Nothing here can leave half of a wish.
        f(&mut self.wish.lock().unwrap_or_else(PoisonError::into_inner));
        self.has_news.notify_one();
    }
    /// Sleeps until a window wants a refresh. Returns the time between two of them.
    fn next(&self) -> Option<f64> {
        let mut wish = self.wish.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if wish.is_over {
                return None;
            }
            if let Some(interval) = wish.interval.take() {
                return Some(interval);
            }
            wish = (self.has_news.wait(wish)).unwrap_or_else(PoisonError::into_inner);
        }
    }
}
/// Sends [`Message::Refresh`] for wishes.
pub(super) struct Clock {
    shared: Arc<Shared>,
}
impl Clock {
    /// Returns `None` if the system has no thread for it.
    pub fn new(proxy: EventLoopProxy<Message>) -> Option<Self> {
        let shared = Arc::new(Shared::default());
        let its = shared.clone();
        let thread = thread::Builder::new().name("rxui clock".into());
        let result = thread.spawn(move || {
            let mut last = f64::MIN;
            while let Some(interval) = its.next() {
                wait_for_refresh(interval);
                let rest = rules::rest(last, now(), interval);
                if rest > 0. {
                    thread::sleep(Duration::from_secs_f64(rest));
                }
                last = now();
                if proxy.send_event(Message::Refresh(last)).is_err() {
                    break;
                }
            }
        });
        result
            .inspect_err(|error| log::warn!("no thread follows the display: {error}"))
            .ok()?;
        Some(Self { shared })
    }
    /// Asks for one message at the next refresh. The shortest interval of several windows counts.
    pub fn ask(&self, interval: f64) {
        self.shared.change(|wish| {
            wish.interval = Some(wish.interval.map_or(interval, |other| other.min(interval)));
        });
    }
}
impl Drop for Clock {
    fn drop(&mut self) {
        // The thread can be in the middle of a refresh. Nobody waits for it.
        self.shared.change(|wish| wish.is_over = true);
    }
}
fn wait_for_refresh(interval: f64) {
    // SAFETY: It has no arguments, and any thread can wait.
    let result = unsafe { DwmFlush() };
    if result < 0 {
        // The window manager is starting again.
        thread::sleep(Duration::from_secs_f64(interval));
    }
}
