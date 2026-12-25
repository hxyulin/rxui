//! When a frame starts. A trial of several ways, of which one stays.
//!
//! This is only the policy, without a window system, so tests can run it.
use std::collections::VecDeque;

/// The longest wait for the display. One that is off never calls.
const TIMEOUT: f64 = 0.05;
/// Seconds that a late frame keeps free before the end of its refresh.
const MARGIN: f64 = 0.002;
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

/// What asks for the frames of a window.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pacing {
    /// `CAMetalDisplayLink` with a latency of one frame.
    MetalLink,
    /// The same with the rate of the display, and two images.
    MetalLinkFixed,
    /// The display link of the view. A change is drawn at once if the refresh has no frame yet.
    ViewLink,
    /// The same with two images.
    ViewLinkTwo,
    /// As `ViewLink`, but a frame starts as late in the refresh as is safe.
    ViewLinkLate,
    /// As `ViewLink`, and the layer does not wait for the display itself.
    ViewLinkUnsynced,
}
impl Pacing {
    /// All of them with short names.
    pub const ALL: [(&'static str, Self); 6] = [
        ("metal", Self::MetalLink),
        ("metal-fixed", Self::MetalLinkFixed),
        ("view", Self::ViewLink),
        ("view-two", Self::ViewLinkTwo),
        ("view-late", Self::ViewLinkLate),
        ("view-unsynced", Self::ViewLinkUnsynced),
    ];
    pub(super) fn has_metal_link(self) -> bool {
        matches!(self, Self::MetalLink | Self::MetalLinkFixed)
    }
    pub(super) fn images(self) -> usize {
        match self {
            Self::MetalLinkFixed | Self::ViewLinkTwo => 2,
            _ => 3,
        }
    }
    pub(super) fn is_synced(self) -> bool {
        self != Self::ViewLinkUnsynced
    }
}

/// One call of the display, on the clock of [`now`](super::now).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Refresh {
    /// When the UI thread got the call.
    pub call: f64,
    /// Until when the system wants the frame.
    pub target: f64,
    /// When the system plans to show it. Only `CAMetalDisplayLink` tells.
    pub presentation: Option<f64>,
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

/// Decides for one window with a display link of its view.
///
/// Each refresh has room for one frame. A second one would wait behind the first, and so would
/// all that follow.
#[derive(Debug, Default)]
pub(super) struct Pace {
    is_late: bool,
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
}
impl Pace {
    pub fn new(pacing: Pacing) -> Self {
        Self {
            is_late: pacing == Pacing::ViewLinkLate,
            margin: MARGIN,
            pause: DRAIN_PAUSE,
            ..Self::default()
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
    /// The start for a late frame in the last refresh.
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
        let Some(refresh) = self.current(now).filter(|_| self.is_late) else {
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
        let start = match self.is_late {
            true => self.late_start(refresh) + self.margin / 2.,
            false => refresh.call + self.interval / 4.,
        };
        let gives_up = now > start;
        if gives_up {
            self.held = Some(refresh.call);
        }
        gives_up
    }
    /// A frame started and went to the GPU, which so far worked for `gpu_seconds`. That
    /// includes only frames that have ended, so the last ones stand for the new one.
    pub fn drew(&mut self, frame: u64, start: f64, commit: f64, gpu_seconds: f64) {
        self.held = Some(start);
        self.is_armed = false;
        self.is_in_time = false;
        let gpu = gpu_seconds - std::mem::replace(&mut self.gpu_seconds, gpu_seconds);
        let cost = (commit - start + gpu).min(MOST_COST);
        self.cost = (self.cost * 0.95).max(cost);
        let Some(refresh) = self.current(start) else {
            return;
        };
        let wanted = match self.is_late {
            true => self.late_start(refresh),
            false => refresh.call,
        };
        let is_wanted = (0. ..self.interval / 4.).contains(&(start - wanted));
        self.is_in_time = self.is_late && is_wanted;
        if is_wanted {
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
        if self.late_frames == 1 && self.is_late {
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
            presentation: None,
        }
    }
    fn is_now(pace: &mut Pace, now: f64) -> bool {
        pace.start(now) == Start::Now
    }

    #[test]
    fn a_change_after_a_pause_starts_at_once_and_the_next_one_waits() {
        let mut pace = Pace::new(Pacing::ViewLink);
        assert!(is_now(&mut pace, 9.));
        // Two milliseconds before a call.
        let start = refresh(1).call - 0.002;
        pace.drew(1, start, start + 0.0005, 0.);
        assert!(!is_now(&mut pace, start + 0.001));
        // That call is too close, because both frames could want the same refresh.
        pace.called(refresh(1));
        assert!(!is_now(&mut pace, refresh(1).call));
        pace.called(refresh(2));
        assert!(is_now(&mut pace, refresh(2).call));
        // A later change in the same refresh also starts at once.
        assert!(is_now(&mut pace, refresh(2).call + 0.005));
    }
    #[test]
    fn a_display_that_never_calls_only_delays_a_frame() {
        let mut pace = Pace::new(Pacing::ViewLink);
        pace.drew(1, 10., 10.0005, 0.);
        assert_eq!(pace.start(10.001), Start::At(10. + TIMEOUT));
        assert!(is_now(&mut pace, 10. + TIMEOUT));
        let mut late = Pace::new(Pacing::ViewLinkLate);
        late.called(refresh(0));
        assert!(is_now(&mut late, 11.));
    }
    #[test]
    fn a_late_frame_starts_before_the_end_of_its_refresh() {
        let mut pace = Pace::new(Pacing::ViewLinkLate);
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
        let mut pace = Pace::new(Pacing::ViewLinkLate);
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
        let mut pace = Pace::new(Pacing::ViewLink);
        assert!(!pace.no_image(9.));
        pace.called(refresh(0));
        assert!(!pace.no_image(refresh(0).call + 0.001));
        assert!(pace.no_image(refresh(0).call + 0.004));
        assert!(!is_now(&mut pace, refresh(0).call + 0.005));
        pace.called(refresh(1));
        assert!(is_now(&mut pace, refresh(1).call));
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
            assert!(is_now(pace, refresh.call));
            pace.drew(u64::from(index), refresh.call, refresh.call + 0.0005, 0.);
            let shown = refresh.target + f64::from(2 + queue) * STEP;
            pace.presented(u64::from(index), shown);
        }
        skipped
    }
    #[test]
    fn a_queue_empties_once() {
        let mut pace = Pace::new(Pacing::ViewLink);
        assert_eq!(run(&mut pace, 600, 0, true), [26]);
    }
    #[test]
    fn leaving_out_refreshes_without_success_becomes_rare() {
        let mut pace = Pace::new(Pacing::ViewLink);
        // Ten seconds.
        let skipped = run(&mut pace, 1200, 0, false);
        assert!((2..=5).contains(&skipped.len()), "{skipped:?}");
    }
    #[test]
    fn frames_that_were_never_shown_do_not_count() {
        let mut pace = Pace::new(Pacing::ViewLink);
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
}
