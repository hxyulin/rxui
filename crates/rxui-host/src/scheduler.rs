use crate::RedrawMode;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Handler time for application messages between two chances to redraw.
pub(crate) const MESSAGE_BUDGET: Duration = Duration::from_millis(4);

/// Messages waiting for a later event-loop turn. Winit keeps delivering messages
/// until its channel is empty, before it redraws, so a steady sender would
/// otherwise hold back every frame.
pub(crate) struct Messages<M> {
    queued: VecDeque<M>,
    spent: Duration,
}
impl<M> Messages<M> {
    pub(crate) fn new() -> Self {
        Self {
            queued: VecDeque::new(),
            spent: Duration::ZERO,
        }
    }
    /// Returns the message to handle now, or keeps it in order for a later turn.
    pub(crate) fn receive(&mut self, message: M) -> Option<M> {
        self.queued.push_back(message);
        self.next()
    }
    /// Next message, while this turn has handler time left.
    pub(crate) fn next(&mut self) -> Option<M> {
        (self.spent < MESSAGE_BUDGET)
            .then(|| self.queued.pop_front())
            .flatten()
    }
    pub(crate) fn spend(&mut self, time: Duration) {
        self.spent += time;
    }
    pub(crate) fn begin_turn(&mut self) {
        self.spent = Duration::ZERO;
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.queued.is_empty()
    }
}

/// Longest wait for a display tick. A display that is off or detached never ticks.
const TICK_TIMEOUT: Duration = Duration::from_millis(50);

/// Taking a free image needs less time than this. Longer means that all were in use.
const QUEUE_WAIT: Duration = Duration::from_micros(250);
/// Consecutive waits that show a full queue rather than one slow frame.
const FULL_QUEUE_FRAMES: u8 = 3;
/// Shortest time between two skipped refreshes. It doubles each time, because waits
/// that come back have another cause and skipping would only make motion uneven.
const DRAIN_PAUSE: Duration = Duration::from_secs(1);

/// Pure per-window scheduling state. Native requests are emitted by the driver.
pub(crate) struct Schedule {
    pub(crate) mode: RedrawMode,
    dirty: bool,
    pub(super) invalidations: u64,
    queued: bool,
    deadline: Option<Instant>,
    retry: Option<Instant>,
    blocked: bool,
    pub(super) recoveries: u32,
    /// Start of the last frame, while the next one waits for a display tick.
    held: Option<Instant>,
    /// Consecutive frames that waited for a presentation image.
    waits: u8,
    /// Last refresh skipped to drain the queue, and the pause before the next one.
    drained: Option<(Instant, Duration)>,
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            mode: RedrawMode::OnDemand,
            dirty: true,
            invalidations: 0,
            queued: false,
            deadline: None,
            retry: None,
            blocked: false,
            recoveries: 0,
            held: None,
            waits: 0,
            drained: None,
        }
    }
}
impl Schedule {
    pub(crate) fn invalidate(&mut self) {
        self.invalidations = self.invalidations.wrapping_add(1);
        self.dirty = true;
        self.blocked = false;
    }
    pub(crate) fn availability_changed(&mut self) {
        self.invalidate();
        self.queued = false;
        self.retry = None;
        self.held = None;
    }
    pub(crate) fn at(&mut self, at: Instant) {
        self.deadline = Some(self.deadline.map_or(at, |old| old.min(at)));
    }
    pub(crate) fn cancel_deadline(&mut self) {
        self.deadline = None;
    }
    pub(crate) fn mode(&mut self, mode: RedrawMode) {
        if self.mode != mode {
            self.mode = mode;
            self.invalidate();
        }
    }
    // Consume before callbacks; any callback invalidation belongs to the next draw.
    pub(crate) fn begin_redraw(&mut self) {
        self.queued = false;
        self.dirty = false;
        self.retry = None;
        self.blocked = false;
    }
    /// Whether the driver requested the native redraw that is due.
    pub(crate) fn queued(&self) -> bool {
        self.queued
    }
    pub(crate) fn unavailable(&mut self) {
        self.dirty = true;
        self.queued = false;
    }
    pub(crate) fn suspended(&mut self) {
        self.unavailable();
        self.blocked = true;
        self.retry = None;
    }
    pub(crate) fn retry(&mut self, now: Instant, delay: Duration) {
        self.unavailable();
        self.retry = now.checked_add(delay);
    }
    pub(crate) fn lost(&mut self, limit: u32) -> bool {
        let Some(next) = self.recoveries.checked_add(1) else {
            return false;
        };
        self.recoveries = next;
        self.recoveries <= limit
    }
    pub(crate) fn recovery_delay(&self, delay: Duration, fast_attempts: u32) -> Duration {
        let shift = self.recoveries.saturating_sub(fast_attempts).min(16);
        delay
            .saturating_mul(1 << shift)
            .min(delay.max(Duration::from_secs(1)))
    }
    pub(crate) fn submitted(&mut self) {
        self.recoveries = 0;
        if self.mode == RedrawMode::Continuous {
            self.dirty = true;
        }
    }
    /// Makes the next frame wait for a display tick, given when this one started.
    /// Without this, frames that follow each other fill the presentation queue, and
    /// each then shows state that is one or two refreshes older than it needs to be.
    pub(crate) fn hold(&mut self, started: Instant) {
        self.held = Some(started);
    }
    /// Records how long a frame waited for its presentation image.
    pub(crate) fn acquired(&mut self, wait: Duration) {
        if wait < QUEUE_WAIT {
            self.waits = 0;
        } else {
            self.waits = self.waits.saturating_add(1);
        }
    }
    pub(crate) fn release(&mut self) {
        self.held = None;
    }
    /// Lets a held frame start at this tick. Returns whether to keep the ticks coming.
    ///
    /// A frame that started between ticks can be shown at the same refresh as one
    /// started at the next tick. The second would then queue behind it, and so would
    /// every later frame, so a tick that follows a start too closely is skipped.
    ///
    /// A frame that the system shows late leaves the same backlog. It keeps the queue
    /// full, so one tick is skipped then.
    pub(crate) fn tick(&mut self, now: Instant, interval: Duration) -> bool {
        let Some(started) = self.held else {
            return false;
        };
        if now.saturating_duration_since(started) < interval * 3 / 4 {
            return true;
        }
        if !self.dirty {
            self.drained = None;
        } else if self.waits >= FULL_QUEUE_FRAMES {
            let pause = match self.drained {
                None => Some(DRAIN_PAUSE),
                Some((at, pause)) => {
                    (now.saturating_duration_since(at) >= pause).then(|| pause.saturating_mul(2))
                }
            };
            if let Some(pause) = pause {
                self.drained = Some((now, pause));
                self.waits = 0;
                return true;
            }
        }
        self.held = None;
        // Nothing to draw: the next change starts a frame at once.
        self.dirty
    }
    // Due deadlines are consumed even while unavailable. Never spin on old timers.
    pub(crate) fn advance(&mut self, now: Instant) {
        if self.deadline.is_some_and(|at| at <= now) {
            self.deadline = None;
            self.invalidate();
        }
    }
    pub(crate) fn request_native(&mut self, now: Instant, eligible: bool) -> bool {
        if eligible
            && self.dirty
            && !self.queued
            && !self.blocked
            && self.retry.is_none_or(|at| at <= now)
            && self.held.is_none_or(|at| at + TICK_TIMEOUT <= now)
        {
            self.retry = None;
            self.held = None;
            self.queued = true;
            true
        } else {
            false
        }
    }
    pub(crate) fn wake(&self, eligible: bool) -> Option<Instant> {
        if !eligible {
            return None;
        }
        let start = if self.dirty && !self.blocked && !self.queued {
            self.retry.max(self.held.map(|at| at + TICK_TIMEOUT))
        } else {
            None
        };
        match (self.deadline, start) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}
