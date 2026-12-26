//! The focus, the pointer lock and fullscreen of one window.
//!
//! One rule matters most: no key stays held and the pointer does not stay locked, whatever happens.
//! [`Input::let_go`] ends both. It runs when the window loses the focus or closes, when the lock
//! ends for any reason, and after a panic of a listener. It gives the pointer back to the system
//! before it calls any listener.
use super::input::Input;
use crate::{Modifiers, MotionEvent, PointerLock, RawKeyEvent, Window, WindowEvent, native::Wish};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Seconds until the host looks at the window itself, if the system does not tell the end of a
/// change of fullscreen.
const LONGEST_CHANGE: f64 = 3.;
/// How often listeners can ask for something new in answer to a change.
const MOST_ROUNDS: u32 = 8;

/// What the system did with the pointer. The application only knows a [`PointerLock`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Lock {
    #[default]
    Off,
    /// The system has the request, and answers later.
    #[cfg_attr(
        any(target_os = "macos", windows),
        allow(dead_code, reason = "these answer at once")
    )]
    Waiting,
    #[cfg_attr(
        target_os = "linux",
        allow(dead_code, reason = "only macOS answers so")
    )]
    Locked,
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "only X11 does this")
    )]
    Confined,
}
impl Lock {
    /// What the application hears. A request that waits is no lock, so that nobody ends it by
    /// mistake while reacting to a change.
    pub fn told(self) -> PointerLock {
        match self {
            Self::Off | Self::Waiting => PointerLock::Off,
            Self::Locked => PointerLock::Locked,
            Self::Confined => PointerLock::Confined,
        }
    }
}

/// A window of the system.
pub(super) trait Native {
    /// Locks the pointer, or confines it. Returns what it became. `is_inside` says whether the
    /// pointer is above the window.
    fn lock(&mut self, is_inside: bool) -> Result<Lock, String>;
    /// Gives the pointer back. This has to work at any time.
    fn unlock(&mut self);
    fn set_cursor_visible(&mut self, is_visible: bool);
    fn set_fullscreen(&mut self, is_fullscreen: bool);
    /// Moves the window with the pointer, whose button is down.
    fn drag(&mut self) -> Result<(), String> {
        Err("this window cannot move".into())
    }
}

/// Changes of fullscreen, one after the other.
#[derive(Debug, Default)]
pub(super) struct Fullscreen {
    /// The system animates a change, and loses others until its end.
    is_animated: bool,
    is_on: bool,
    /// When a running change should be over.
    until: Option<f64>,
    /// The last wish during a change.
    next: Option<bool>,
}
impl Fullscreen {
    /// The application asks for a change. Returns what the system has to do now.
    fn wish(&mut self, is_on: bool, now: f64) -> Option<bool> {
        if self.until.is_some() {
            self.next = Some(is_on);
            return None;
        }
        // Without an animation, the last change can still be on its way.
        if self.is_animated && is_on == self.is_on {
            return None;
        }
        self.started(now);
        Some(is_on)
    }
    /// A change started, whoever asked for it.
    fn started(&mut self, now: f64) {
        if self.is_animated {
            self.until = Some(now + LONGEST_CHANGE);
        }
    }
    /// A change is over. Returns what the system has to do next.
    fn finished(&mut self, is_on: bool, now: f64) -> Option<bool> {
        self.until = None;
        self.is_on = is_on;
        let next = self.next.take()?;
        self.wish(next, now)
    }
}

/// What the host remembers for one window beside keys and buttons.
#[derive(Debug, Default)]
pub(super) struct Capture {
    lock: Lock,
    /// The application asked for a lock and got no answer.
    owes_answer: bool,
    /// When the lock was asked for.
    asked_at: f64,
    /// The application hides the pointer.
    hides_cursor: bool,
    is_cursor_hidden: bool,
    fullscreen: Fullscreen,
}
impl Capture {
    pub fn new(is_animated: bool) -> Self {
        Self {
            fullscreen: Fullscreen {
                is_animated,
                ..Fullscreen::default()
            },
            ..Self::default()
        }
    }
    pub fn lock(&self) -> PointerLock {
        self.lock.told()
    }
    fn show_cursor(&mut self, native: &mut impl Native) {
        let is_hidden = self.hides_cursor || self.lock().is_active();
        if self.is_cursor_hidden != is_hidden {
            self.is_cursor_hidden = is_hidden;
            native.set_cursor_visible(!is_hidden);
        }
    }
    /// When the host has to look again although nothing wakes it.
    pub fn wakes_at(&self, now: f64) -> Option<f64> {
        // winit does not wake the thread for the answer of a Wayland compositor alone.
        let lock = match self.lock {
            Lock::Waiting if now - self.asked_at < 0.25 => Some(now + 0.005),
            Lock::Waiting => Some(now + 0.1),
            Lock::Locked if cfg!(target_os = "linux") => Some(now + 0.25),
            _ => None,
        };
        let ends = [lock, self.fullscreen.until].into_iter().flatten();
        ends.min_by(f64::total_cmp)
    }
    /// Whether the system did not tell the end of a change in time.
    #[cfg(any(target_os = "macos", test))]
    pub fn is_overdue(&self, now: f64) -> bool {
        self.fullscreen.until.is_some_and(|until| until <= now)
    }
    /// The system started to change fullscreen.
    #[cfg(any(target_os = "macos", test))]
    pub fn fullscreen_started(&mut self, now: f64) {
        self.fullscreen.started(now);
    }
}

impl Input {
    /// Tells the application what it does not know yet. A panic of a listener leaves the rest to
    /// the next call.
    fn tell(&mut self, window: &mut Window) {
        window
            .native
            .is_waiting
            .set(self.capture.lock == Lock::Waiting);
        let lock = self.capture.lock();
        if window.known().lock != lock {
            self.capture.owes_answer = false;
            window.window_event(WindowEvent::Lock(lock));
        } else if self.capture.lock == Lock::Off && std::mem::take(&mut self.capture.owes_answer) {
            window.window_event(WindowEvent::LockRefused);
        }
        if window.known().has_focus != self.keyboard.is_active {
            window.window_event(WindowEvent::Focus(self.keyboard.is_active));
        }
    }
    /// Ends the lock and releases all keys and buttons.
    pub fn let_go(&mut self, window: &mut Window, native: &mut impl Native) {
        if std::mem::take(&mut self.capture.lock) != Lock::Off {
            native.unlock();
        }
        self.capture.show_cursor(native);
        window.forget_alt();
        while let Some((_, code)) = self.keyboard.down.pop() {
            window.raw_key(RawKeyEvent {
                code,
                is_pressed: false,
                is_repeat: false,
            });
        }
        while let Some(button) = self.buttons.pop() {
            window.pointer_cancelled(button);
        }
        if self.has_left {
            window.pointer_left();
        }
        self.tell(window);
    }
    /// Does the same after a panic of a listener. Others can panic too, and all keys still get
    /// their release.
    pub fn let_go_after_panic(&mut self, window: &mut Window, native: &mut impl Native) {
        // Each panic takes away a key, a button or a change that the application had to know.
        while catch_unwind(AssertUnwindSafe(|| self.let_go(window, native))).is_err() {}
    }
    /// The window got the keyboard, or lost it. A window that closes loses it too.
    pub fn focus(&mut self, has_focus: bool, window: &mut Window, native: &mut impl Native) {
        self.keyboard.set_active(has_focus);
        if !has_focus {
            window.set_modifiers(Modifiers::default());
        }
        match has_focus {
            true => self.tell(window),
            false => self.let_go(window, native),
        }
    }
    /// The system locked the pointer some time after [`Native::lock`].
    #[cfg(any(target_os = "linux", target_arch = "wasm32", test))]
    pub fn lock_started(&mut self, window: &mut Window, native: &mut impl Native) {
        if self.capture.lock == Lock::Waiting {
            self.capture.lock = Lock::Locked;
            self.capture.show_cursor(native);
            self.tell(window);
        }
    }
    /// The system refused the pointer some time after [`Native::lock`].
    #[cfg(target_arch = "wasm32")]
    pub fn lock_refused(&mut self, window: &mut Window, native: &mut impl Native) {
        if self.capture.lock == Lock::Waiting {
            self.capture.lock = Lock::Off;
            self.capture.show_cursor(native);
            self.tell(window);
        }
    }
    /// The mouse moved. This only matters while the pointer is locked.
    pub fn motion(&mut self, window: &mut Window, event: MotionEvent) {
        if self.capture.lock().is_active() {
            self.since.get_or_insert(event.time);
            window.motion(event);
        }
    }
    /// A change of fullscreen is over, whoever asked for it.
    pub fn fullscreen_ended(
        &mut self,
        is_on: bool,
        window: &mut Window,
        native: &mut impl Native,
        now: f64,
    ) {
        if let Some(next) = self.capture.fullscreen.finished(is_on, now) {
            native.set_fullscreen(next);
        }
        if window.known().is_fullscreen != is_on {
            window.window_event(WindowEvent::Fullscreen(is_on));
        }
    }
    /// Does what the application asked for. Returns whether it asked for anything.
    pub fn fulfill(&mut self, window: &mut Window, native: &mut impl Native, now: f64) -> bool {
        for round in 0..MOST_ROUNDS {
            self.capture.hides_cursor = window.hides_cursor();
            self.capture.show_cursor(native);
            let wishes = window.take_wishes();
            if wishes.is_empty() {
                return round > 0;
            }
            for wish in wishes {
                self.fulfill_one(wish, window, native, now);
            }
        }
        log::warn!("listeners for the window ask again and again for something new");
        if window.take_wishes().contains(&Wish::Unlock) {
            self.let_go(window, native);
        }
        true
    }
    fn fulfill_one(&mut self, wish: Wish, window: &mut Window, native: &mut impl Native, now: f64) {
        match wish {
            Wish::Unlock if self.capture.lock != Lock::Off => self.let_go(window, native),
            Wish::Unlock => {}
            Wish::Lock if self.capture.lock != Lock::Off => {}
            Wish::Lock => {
                let result = match self.keyboard.is_active {
                    true => native.lock(!self.has_left),
                    false => Err("the window does not have the focus".into()),
                };
                self.capture.owes_answer = true;
                match result {
                    Ok(lock) => {
                        self.capture.lock = lock;
                        self.capture.asked_at = now;
                        self.capture.show_cursor(native);
                    }
                    Err(error) => log::warn!("the pointer was not locked: {error}"),
                }
                self.tell(window);
            }
            Wish::Drag => {
                // Its release does not come.
                self.buttons.clear();
                window.cancel_buttons();
                if let Err(error) = native.drag() {
                    log::warn!("the window does not move: {error}");
                }
            }
            Wish::Fullscreen(is_on) => {
                if let Some(is_on) = self.capture.fullscreen.wish(is_on, now) {
                    native.set_fullscreen(is_on);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
