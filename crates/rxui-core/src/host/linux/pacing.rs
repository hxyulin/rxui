//! When a frame starts.
//!
//! Wayland tells with a frame callback that the compositor took the last frame and wants
//! another one. So a frame starts at once if no callback is due, and otherwise with the
//! callback. A compositor sends none for a window that nobody can see.
//!
//! X11 has no such signal. A timer with the rate of the screen takes its place.
//!
//! This is only the policy, without a window system, so tests can run it.
use crate::host::Refresh;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Start {
    Now,
    At(f64),
    /// With the next callback.
    Later,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Signal {
    Callback { is_due: bool },
    Timer { next: f64 },
}
/// Decides for one window.
#[derive(Debug)]
pub(super) struct Pace {
    signal: Signal,
    /// Seconds between two refreshes.
    interval: f64,
    /// The last callback.
    call: Option<f64>,
    /// The start of the last frame.
    last: f64,
}
/// Seconds without a callback after which nobody can see the window.
const UNSEEN: f64 = 0.25;
impl Pace {
    #[cfg(feature = "devtools")]
    pub fn interval(&self) -> f64 {
        self.interval
    }
    pub fn with_callbacks(interval: f64) -> Self {
        Self::new(Signal::Callback { is_due: false }, interval)
    }
    pub fn with_timer(interval: f64) -> Self {
        Self::new(Signal::Timer { next: 0. }, interval)
    }
    fn new(signal: Signal, interval: f64) -> Self {
        Self {
            signal,
            interval,
            call: None,
            last: 0.,
        }
    }
    /// A compositor can withhold the callback for the old output indefinitely.
    /// Allow one frame on its replacement, then wait for callbacks as usual.
    #[cfg(target_os = "linux")]
    pub fn replaced_output(&mut self) {
        if let Signal::Callback { is_due } = &mut self.signal {
            *is_due = false;
            self.call = None;
        }
    }
    /// The compositor told the time between two refreshes.
    pub fn set_interval(&mut self, seconds: f64) {
        self.interval = seconds;
    }
    /// The compositor wants the next frame. Returns whether a callback was due.
    pub fn called(&mut self, now: f64) -> bool {
        match &mut self.signal {
            Signal::Callback { is_due } if *is_due => {
                *is_due = false;
                self.call = Some(now);
                true
            }
            _ => false,
        }
    }
    /// Whether the compositor still has to answer the last frame.
    pub fn is_waiting(&self) -> bool {
        self.signal == Signal::Callback { is_due: true }
    }
    /// Whether the compositor does not show the window now, as far as callbacks tell.
    pub fn is_unseen(&self, now: f64) -> bool {
        self.is_waiting() && now > self.last + UNSEEN
    }
    pub fn start(&self, now: f64) -> Start {
        match self.signal {
            Signal::Callback { is_due: true } => Start::Later,
            Signal::Timer { next } if now < next => Start::At(next),
            _ => Start::Now,
        }
    }
    /// A frame that started at a time went to the window system.
    pub fn drew(&mut self, start: f64) {
        self.last = start;
        match &mut self.signal {
            Signal::Callback { is_due } => *is_due = true,
            // The thread wakes a little late. This must not add up.
            Signal::Timer { next } if start < *next + self.interval / 2. => *next += self.interval,
            Signal::Timer { next } => *next = start + self.interval,
        }
    }
    /// The refresh that a frame belongs to, if a callback started it.
    pub fn refresh(&self, start: f64) -> Option<Refresh> {
        let call = self.call.filter(|call| start < call + self.interval)?;
        Some(Refresh {
            call,
            target: call + self.interval,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f64 = 1. / 60.;

    #[test]
    fn a_frame_waits_for_the_callback_of_the_last_one() {
        let mut pace = Pace::with_callbacks(STEP);
        assert_eq!(pace.start(1.), Start::Now);
        assert_eq!(pace.refresh(1.), None);
        pace.drew(1.);
        // A window that nobody can see gets no callback, and draws nothing.
        assert_eq!((pace.start(100.), pace.is_waiting()), (Start::Later, true));
        assert!(pace.is_unseen(100.));
        assert!(pace.called(100.) && !pace.called(100.));
        assert_eq!(pace.start(100.), Start::Now);
        assert_eq!(pace.refresh(100.001).unwrap().target, 100. + STEP);
        // A change after a pause does not belong to an old refresh.
        assert_eq!(pace.refresh(101.), None);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn a_replacement_draws_once_without_a_callback_for_the_old_output() {
        let mut pace = Pace::with_callbacks(STEP);
        pace.drew(1.);
        assert_eq!(pace.start(2.), Start::Later);
        pace.replaced_output();
        assert_eq!(pace.start(2.), Start::Now);
        assert_eq!(pace.refresh(2.), None);
        pace.drew(2.);
        assert_eq!(pace.start(3.), Start::Later);
    }

    #[test]
    fn a_timer_keeps_the_rate_although_the_thread_wakes_late() {
        let mut pace = Pace::with_timer(STEP);
        assert_eq!(pace.start(5.), Start::Now);
        pace.drew(5.);
        let mut now = 5.;
        for _ in 0..600 {
            let Start::At(next) = pace.start(now) else {
                panic!("two frames in one refresh");
            };
            now = next + 0.0002;
            assert_eq!(pace.start(now), Start::Now);
            pace.drew(now);
        }
        assert!((now - 15.).abs() < 0.001, "{now}");
        // After a pause, it starts again.
        pace.drew(20.);
        assert_eq!(pace.start(20.), Start::At(20. + STEP));
    }
}
