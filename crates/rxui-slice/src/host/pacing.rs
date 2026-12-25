//! When a frame starts.
//!
//! A frame starts as late in a refresh as is safe, so that it shows the newest changes. This is
//! only the policy, without a window system, so tests can run it.
//!
//! Metal tells when a frame was on the screen. This shows whether frames wait behind each other,
//! and whether one started too late. For surfaces, the system tells nothing. They cannot wait
//! behind each other, because the newest one replaces those before it. A late start stays
//! unknown, so frames of surfaces keep more time free from the beginning.
use std::collections::VecDeque;

/// The longest wait for the display. One that is off never calls.
const TIMEOUT: f64 = 0.05;
/// Seconds that a late frame keeps free before the end of its refresh.
const MARGIN: f64 = 0.002;
/// The same if nothing tells that a frame was late.
const BLIND_MARGIN: f64 = 0.003;
/// How much a frame that came too late adds to that.
const MORE_MARGIN: f64 = 0.001;
/// No frame counts as slower, because the first ones say little about the rest.
const MOST_COST: f64 = 0.02;
/// Frames in a row that were shown later than needed, before a refresh is left out.
const LATE_FRAMES: u32 = 6;
/// Seconds between two refreshes that are left out. It doubles while that does not help.
const DRAIN_PAUSE: f64 = 0.5;
const LONGEST_PAUSE: f64 = 8.;
/// Frames whose time on the screen is not known yet.
const MOST_PENDING: usize = 16;

/// One call of the display, on the clock of [`now`](super::now).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Refresh {
    /// When the UI thread got the call.
    pub call: f64,
    /// Until when the system wants the frame.
    pub target: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Start {
    Now,
    /// At this time, or when the display calls before it.
    At(f64),
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    frame: u64,
    start: f64,
    target: f64,
}

/// Decides for one window.
///
/// Each refresh has room for one frame. A second one would wait behind the first, and so would
/// all that follow.
#[derive(Debug)]
pub(super) struct Pace {
    /// The last call, while the display calls.
    refresh: Option<Refresh>,
    /// Seconds between two refreshes.
    interval: f64,
    /// The start of the last frame, while the next one has to wait for a call.
    held: Option<f64>,
    /// The last frame started late in its refresh as planned.
    is_in_time: bool,
    /// Frames that started when their refresh wanted it, so that their delays compare.
    pending: VecDeque<Pending>,
    /// The shortest time from the target of a refresh to the screen.
    shortest: Option<f64>,
    late_frames: u32,
    /// Leave out the next refresh.
    drain: bool,
    drained: Option<f64>,
    pause: f64,
    /// The longest recent time from the start of a frame to the end of the GPU.
    cost: f64,
    /// GPU time of all frames so far.
    gpu_seconds: f64,
    margin: f64,
    /// A frame waits for its late start in this refresh.
    is_armed: bool,
    /// The thread woke too late for the last start, so this one is early.
    hurries: bool,
    /// The system tells when a frame was on the screen.
    has_times: bool,
}
impl Pace {
    /// `has_times` says whether [`Self::presented`] will get the time of each frame.
    pub fn new(has_times: bool) -> Self {
        Self {
            refresh: None,
            interval: 0.,
            held: None,
            is_in_time: false,
            pending: VecDeque::new(),
            shortest: None,
            late_frames: 0,
            drain: false,
            drained: None,
            pause: DRAIN_PAUSE,
            cost: 0.,
            gpu_seconds: 0.,
            margin: if has_times { MARGIN } else { BLIND_MARGIN },
            is_armed: false,
            hurries: false,
            has_times,
        }
    }
    /// The display calls. Returns whether this refresh is left out to empty the queue.
    pub fn called(&mut self, refresh: Refresh) -> bool {
        let interval = refresh.target - refresh.call;
        // The call can come late in its refresh, so the distance of two targets is better.
        let between = self.refresh.map(|r| refresh.target - r.target);
        let interval = between.map_or(interval, |b| b.min(interval.max(self.interval)));
        if (interval - self.interval).abs() > self.interval / 4. {
            // Another display or rate has other delays.
            self.shortest = None;
            self.late_frames = 0;
        }
        self.interval = interval.max(0.001);
        self.refresh = Some(refresh);
        self.hurries = std::mem::take(&mut self.is_armed);
        if self.hurries {
            self.more_margin();
        }
        if let Some(start) = self.held {
            // A frame that started just before can need this refresh, unless that was the plan.
            if !self.is_in_time && refresh.call - start < self.interval * 0.75 {
                return false;
            }
            if std::mem::take(&mut self.drain) {
                self.drained = Some(refresh.call);
                self.held = Some(refresh.call);
                return true;
            }
        }
        self.held = None;
        false
    }
    /// The display stops calling.
    pub fn stop(&mut self) {
        self.refresh = None;
        self.held = None;
        self.drain = false;
        self.late_frames = 0;
        self.is_armed = false;
        self.hurries = false;
    }
    fn more_margin(&mut self) {
        self.margin = (self.margin + MORE_MARGIN).min(self.interval);
    }
    fn current(&self, now: f64) -> Option<Refresh> {
        // A call can be missing when the display goes off.
        self.refresh
            .filter(|r| now < r.target + self.interval.max(TIMEOUT))
    }
    /// When a frame of the last refresh should start.
    fn late_start(&self, refresh: Refresh) -> f64 {
        if self.hurries {
            return refresh.call;
        }
        (refresh.target - self.cost - self.margin).max(refresh.call)
    }
    /// When a waiting change can be drawn.
    pub fn start(&mut self, now: f64) -> Start {
        if let Some(start) = self.held {
            let end = start + TIMEOUT;
            return if now < end {
                Start::At(end)
            } else {
                Start::Now
            };
        }
        let Some(refresh) = self.current(now) else {
            return Start::Now;
        };
        let start = self.late_start(refresh);
        if now < start {
            self.is_armed = true;
            Start::At(start)
        } else if self.is_armed && now <= refresh.target - self.cost
            || now <= start + self.margin / 2.
        {
            Start::Now
        } else {
            // Too late for this refresh. The next one shows it at the same time.
            Start::At(refresh.target + TIMEOUT)
        }
    }
    /// No image was free. Returns whether the refresh is given up, so that the queue empties.
    pub fn no_image(&mut self, now: f64) -> bool {
        let Some(refresh) = self.current(now) else {
            // The display does not call yet, and the image can come at any time.
            return false;
        };
        // A Metal image wakes the thread when it is free. A surface does not.
        let gives_up = !self.has_times || now > self.late_start(refresh) + self.margin / 2.;
        if gives_up {
            self.held = Some(refresh.call);
        }
        if !self.has_times {
            // The thread was not late.
            self.is_armed = false;
        }
        gives_up
    }
    /// A frame started, but nothing had changed.
    pub fn drew_nothing(&mut self) {
        // The thread was not late.
        self.is_armed = false;
    }
    /// A frame started and went to the GPU, which so far worked for `gpu_seconds`. That
    /// includes only frames that have ended, so the last ones stand for the new one.
    pub fn drew(&mut self, frame: u64, start: f64, commit: f64, gpu_seconds: f64) {
        self.held = Some(start);
        self.is_armed = false;
        self.is_in_time = false;
        // The frame was planned with the cost before it.
        let current = self.current(start);
        let planned = current.map(|refresh| self.late_start(refresh));
        let gpu = gpu_seconds - std::mem::replace(&mut self.gpu_seconds, gpu_seconds);
        let cost = (commit - start + gpu).min(MOST_COST);
        self.cost = (self.cost * 0.95).max(cost);
        let (Some(refresh), Some(planned)) = (current, planned) else {
            return;
        };
        let delay = start - self.late_start(refresh);
        self.is_in_time = start >= planned && delay < self.interval / 4.;
        if self.is_in_time && self.has_times {
            if self.pending.len() == MOST_PENDING {
                self.pending.pop_front();
            }
            self.pending.push_back(Pending {
                frame,
                start,
                target: refresh.target,
            });
        }
    }
    /// A frame was on the screen at a time, or never if it is zero.
    pub fn presented(&mut self, frame: u64, time: f64) {
        let Some(at) = self.pending.iter().position(|p| p.frame == frame) else {
            return;
        };
        let pending = self.pending.remove(at).expect("found above");
        // Older frames say nothing about the queue after the refresh that was left out.
        if time == 0. || self.drained.is_some_and(|at| pending.start < at) {
            return;
        }
        let delay = time - pending.target;
        let shortest = self.shortest.map_or(delay, |s| s.min(delay));
        self.shortest = Some(shortest);
        if delay < shortest + self.interval / 2. {
            self.late_frames = 0;
            if self.drained.is_some_and(|at| time - at > LONGEST_PAUSE) {
                self.pause = DRAIN_PAUSE;
            }
            return;
        }
        self.late_frames += 1;
        if self.late_frames == 1 {
            self.more_margin();
        }
        let can_drain = (self.drained).is_none_or(|at| time - at > self.pause);
        if self.late_frames >= LATE_FRAMES && can_drain {
            self.drain = true;
            self.late_frames = 0;
            self.pause = (self.pause * 2.).min(LONGEST_PAUSE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f64 = 1. / 120.;
    fn refresh(index: u32) -> Refresh {
        let call = 10. + f64::from(index) * STEP;
        Refresh {
            call,
            target: call + STEP,
        }
    }
    fn is_now(pace: &mut Pace, now: f64) -> bool {
        pace.start(now) == Start::Now
    }

    #[test]
    fn a_change_after_a_pause_starts_at_once_and_the_next_one_waits() {
        let mut pace = Pace::new(true);
        assert!(is_now(&mut pace, 9.));
        // Two milliseconds before a call.
        let start = refresh(1).call - 0.002;
        pace.drew(1, start, start + 0.0005, 0.);
        assert!(!is_now(&mut pace, start + 0.001));
        // That call is too close, because both frames could want the same refresh.
        pace.called(refresh(1));
        assert!(!is_now(&mut pace, refresh(1).call));
        pace.called(refresh(2));
        let Start::At(start) = pace.start(refresh(2).call) else {
            panic!("it does not wait");
        };
        assert!(start < refresh(2).target);
        assert!(is_now(&mut pace, start));
    }
    #[test]
    fn a_display_that_never_calls_only_delays_a_frame() {
        let mut pace = Pace::new(true);
        pace.drew(1, 10., 10.0005, 0.);
        assert_eq!(pace.start(10.001), Start::At(10. + TIMEOUT));
        assert!(is_now(&mut pace, 10. + TIMEOUT));
        let mut late = Pace::new(true);
        late.called(refresh(0));
        assert!(is_now(&mut late, 11.));
    }
    #[test]
    fn a_late_frame_starts_before_the_end_of_its_refresh() {
        let mut pace = Pace::new(true);
        assert!(is_now(&mut pace, 9.));
        pace.drew(1, 9., 9.001, 0.001);
        pace.called(refresh(0));
        let now = refresh(0).call;
        let Start::At(start) = pace.start(now) else {
            panic!("it does not wait");
        };
        assert!((start - (refresh(0).target - 0.002 - MARGIN)).abs() < 1e-9);
        assert!(is_now(&mut pace, start));
        // Another change comes too late for this refresh.
        pace.drew(2, start, start + 0.001, 0.001);
        pace.called(refresh(1));
        pace.called(refresh(2));
        assert!(!is_now(&mut pace, refresh(2).target - 0.0005));
        // The thread missed a start, so the next one is early.
        pace.called(refresh(3));
        assert!(!is_now(&mut pace, refresh(3).call));
        pace.called(refresh(4));
        assert!(is_now(&mut pace, refresh(4).call));
        pace.drew(3, refresh(4).call, refresh(4).call, 0.001);
    }
    #[test]
    fn a_late_frame_follows_the_refresh() {
        let mut pace = Pace::new(true);
        pace.called(refresh(0));
        let Start::At(start) = pace.start(refresh(0).call) else {
            panic!("it does not wait");
        };
        // It does not take the next refresh, although that is close.
        pace.drew(1, start, start, 0.);
        pace.called(refresh(1));
        assert!(is_now(&mut pace, start + STEP));
        assert!(matches!(pace.start(refresh(1).call), Start::At(at) if at > start));
    }
    #[test]
    fn a_refresh_without_an_image_is_given_up() {
        let mut pace = Pace::new(true);
        assert!(!pace.no_image(9.));
        pace.called(refresh(0));
        let start = refresh(0).target - MARGIN;
        assert!(!pace.no_image(start));
        assert!(pace.no_image(start + MARGIN * 0.75));
        assert!(!is_now(&mut pace, start + MARGIN * 0.75));
        pace.called(refresh(1));
        assert!(is_now(&mut pace, start + STEP));
    }
    /// Draws in each refresh, and shows a frame two refreshes after its target plus the queue.
    /// Returns the refreshes that were left out.
    fn run(pace: &mut Pace, count: u32, mut queue: u32, can_drain: bool) -> Vec<u32> {
        let mut skipped = Vec::new();
        for index in 0..count {
            let refresh = refresh(index);
            if index == 20 {
                queue += 1;
            }
            if pace.called(refresh) {
                skipped.push(index);
                queue -= u32::from(can_drain);
                continue;
            }
            let start = match pace.start(refresh.call) {
                Start::Now => refresh.call,
                Start::At(start) => start,
            };
            assert!(start < refresh.target && is_now(pace, start));
            pace.drew(u64::from(index), start, start + 0.0005, 0.);
            let shown = refresh.target + f64::from(2 + queue) * STEP;
            pace.presented(u64::from(index), shown);
        }
        skipped
    }
    #[test]
    fn a_queue_empties_once() {
        let mut pace = Pace::new(true);
        assert_eq!(run(&mut pace, 600, 0, true), [26]);
    }
    #[test]
    fn leaving_out_refreshes_without_success_becomes_rare() {
        let mut pace = Pace::new(true);
        // Ten seconds.
        let skipped = run(&mut pace, 1200, 0, false);
        assert!((2..=5).contains(&skipped.len()), "{skipped:?}");
    }
    #[test]
    fn frames_that_were_never_shown_do_not_count() {
        let mut pace = Pace::new(true);
        for index in 0..100 {
            assert!(!pace.called(refresh(index)));
            pace.drew(
                u64::from(index),
                refresh(index).call,
                refresh(index).call,
                0.,
            );
            pace.presented(u64::from(index), 0.);
        }
    }
    #[test]
    fn frames_without_times_start_late_in_each_refresh() {
        let mut pace = Pace::new(false);
        let mut cost = 0.;
        for index in 0..200 {
            let refresh = refresh(index);
            assert!(!pace.called(refresh), "a refresh is left out");
            let Start::At(start) = pace.start(refresh.call) else {
                panic!("it does not wait");
            };
            let free = refresh.target - start - cost;
            assert!((free - BLIND_MARGIN).abs() < 1e-9, "{free}");
            assert!(is_now(&mut pace, start));
            // A slow frame makes the next ones start earlier for a while.
            let own = if index == 50 { 0.002 } else { 0.0005 };
            cost = f64::max(cost * 0.95, own);
            pace.drew(u64::from(index), start, start + own, 0.);
        }
        assert!(pace.pending.is_empty());
    }
    #[test]
    fn a_change_without_a_surface_waits_for_the_next_refresh() {
        let mut pace = Pace::new(false);
        // The display does not call yet.
        assert!(!pace.no_image(9.));
        assert!(is_now(&mut pace, 9.));
        for index in 0..3 {
            pace.called(refresh(index));
            let Start::At(start) = pace.start(refresh(index).call) else {
                panic!("it does not wait");
            };
            // The margin stays the same, because the thread was not late.
            assert!((refresh(index).target - start - BLIND_MARGIN).abs() < 1e-9);
            assert!(is_now(&mut pace, start) && pace.no_image(start));
            assert!(!is_now(&mut pace, start + 0.0001));
        }
        pace.called(refresh(3));
        assert!(is_now(&mut pace, refresh(3).target - BLIND_MARGIN));
    }
    #[test]
    fn a_frame_without_a_change_does_not_count_as_late() {
        let mut pace = Pace::new(true);
        for index in 0..5 {
            pace.called(refresh(index));
            let Start::At(start) = pace.start(refresh(index).call) else {
                panic!("it does not wait");
            };
            assert!((refresh(index).target - start - MARGIN).abs() < 1e-9);
            assert!(is_now(&mut pace, start));
            pace.drew_nothing();
        }
    }
    #[test]
    fn a_slow_frame_leaves_out_no_later_refresh() {
        let mut pace = Pace::new(true);
        for index in 0..60 {
            assert!(!pace.called(refresh(index)));
            let Start::At(start) = pace.start(refresh(index).call) else {
                panic!("it does not wait");
            };
            assert!(start < refresh(index).target, "frame {index}");
            assert!(is_now(&mut pace, start));
            // The cost of the slow frame counts less with each one after it.
            let own = if index == 5 { 0.002 } else { 0.0005 };
            pace.drew(u64::from(index), start, start + own, 0.);
        }
    }
}
