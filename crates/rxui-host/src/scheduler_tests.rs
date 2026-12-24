use crate::{
    RedrawMode,
    scheduler::{MESSAGE_BUDGET, Messages, Schedule},
};
use std::time::{Duration, Instant};
#[test]
fn callback_invalidations_survive_submission_and_skip() {
    let now = Instant::now();
    let mut s = Schedule::default();
    assert!(s.request_native(now, true));
    assert!(!s.request_native(now, true));
    s.begin_redraw();
    s.invalidate();
    s.submitted();
    assert!(s.request_native(now, true));
    s.begin_redraw();
    s.mode = RedrawMode::Continuous;
    // prepare Skip never calls submitted, so it does not spin in Continuous.
    assert!(!s.request_native(now, true));
    s.invalidate();
    assert!(s.request_native(now, true));
}
#[test]
fn deadline_is_earliest_one_shot_and_independent_of_immediate_draw() {
    let now = Instant::now();
    let early = now + Duration::from_millis(10);
    let later = now + Duration::from_millis(20);
    let mut s = Schedule::default();
    s.at(later);
    s.at(early);
    s.at(later);
    s.begin_redraw();
    s.submitted();
    assert_eq!(s.wake(true), Some(early));
    s.advance(early);
    assert_eq!(s.wake(true), None);
    assert!(s.request_native(early, true));
    s.at(later);
    s.cancel_deadline();
    assert_eq!(s.wake(true), None);
}
#[test]
fn unavailable_windows_keep_work_without_timed_spinning() {
    let now = Instant::now();
    let mut s = Schedule::default();
    s.at(now);
    s.advance(now);
    assert!(!s.request_native(now, false));
    assert_eq!(s.wake(false), None);
    assert!(s.request_native(now, true));
    s.begin_redraw();
    s.suspended();
    assert_eq!(s.wake(true), None);
    assert!(!s.request_native(now, true));
    s.invalidate();
    assert!(s.request_native(now, true));
    s.begin_redraw();
    s.mode = RedrawMode::Continuous;
    s.submitted();
    assert!(!s.request_native(now, false));
    s.availability_changed();
    assert!(s.request_native(now, true));
}
#[test]
fn retries_are_paced_and_recovery_guard_resets_only_on_submission() {
    let now = Instant::now();
    let delay = Duration::from_millis(16);
    let mut s = Schedule::default();
    s.begin_redraw();
    s.retry(now, delay);
    s.invalidate();
    assert!(!s.request_native(now, true));
    assert_eq!(s.wake(true), Some(now + delay));
    assert_eq!(s.wake(false), None);
    assert!(s.request_native(now + delay, true));
    assert!(s.lost(2));
    s.begin_redraw();
    assert!(s.lost(2));
    assert!(!s.lost(2));
    s.submitted();
    assert!(s.lost(2));
}

#[test]
fn independent_windows_do_not_inherit_continuous_mode_or_deadlines() {
    let now = Instant::now();
    let mut animated = Schedule::default();
    let mut idle = Schedule::default();
    animated.begin_redraw();
    idle.begin_redraw();
    animated.mode(RedrawMode::Continuous);
    animated.submitted();
    idle.submitted();
    assert!(animated.request_native(now, true));
    assert!(!idle.request_native(now, true));
    animated.at(now + Duration::from_millis(10));
    assert!(animated.wake(true).is_some());
    assert_eq!(idle.wake(true), None);
}

#[test]
fn recovery_counter_cannot_wrap_even_at_maximum_limit() {
    let mut s = Schedule::default();
    s.recoveries = u32::MAX - 1;
    assert!(s.lost(u32::MAX));
    assert!(!s.lost(u32::MAX));
}

#[test]
fn persistent_surface_loss_backs_off_but_stays_schedulable() {
    let mut schedule = Schedule::default();
    let now = Instant::now();
    let base = Duration::from_millis(16);
    for attempt in 1..=100 {
        schedule.lost(3);
        let delay = schedule.recovery_delay(base, 3);
        if attempt <= 3 {
            assert_eq!(delay, base);
        }
        if attempt > 9 {
            assert_eq!(delay, Duration::from_secs(1));
        }
        schedule.retry(now, delay);
        schedule.invalidate();
        assert!(!schedule.request_native(now, true));
        assert!(!schedule.request_native(now + delay, false));
        assert!(schedule.request_native(now + delay, true));
        schedule.begin_redraw();
    }
    schedule.submitted();
    assert_eq!(schedule.recovery_delay(base, 3), base);
    schedule.recoveries = u32::MAX;
    assert_eq!(schedule.recovery_delay(Duration::MAX, 3), Duration::MAX);
}

#[test]
fn messages_stay_in_order_and_yield_when_a_turn_runs_out_of_time() {
    let mut messages = Messages::new();
    assert_eq!(messages.receive(1), Some(1));
    messages.spend(MESSAGE_BUDGET / 2);
    assert_eq!(messages.receive(2), Some(2));
    messages.spend(MESSAGE_BUDGET / 2);
    // Winit delivers these in the same turn; they wait for the next one.
    assert_eq!(messages.receive(3), None);
    assert_eq!(messages.receive(4), None);
    assert_eq!(messages.next(), None);
    assert!(!messages.is_empty());
    messages.begin_turn();
    assert_eq!(messages.next(), Some(3));
    // A new message never overtakes a queued one.
    assert_eq!(messages.receive(5), Some(4));
    assert_eq!(messages.next(), Some(5));
    assert!(messages.is_empty());
}

const REFRESH: Duration = Duration::from_millis(8);
/// Draws at `now` as the driver does with a display link.
fn draw(s: &mut Schedule, now: Instant) {
    assert!(s.request_native(now, true));
    s.begin_redraw();
    s.submitted();
    s.hold(now);
}
#[test]
fn continuous_frames_start_once_per_tick() {
    let start = Instant::now();
    let mut s = Schedule::default();
    s.mode = RedrawMode::Continuous;
    draw(&mut s, start);
    for refresh in 1..5 {
        let now = start + REFRESH * refresh;
        assert!(!s.request_native(now - Duration::from_millis(1), true));
        assert!(s.tick(now, REFRESH));
        draw(&mut s, now);
    }
}
#[test]
fn a_change_after_idle_draws_at_once_and_skips_a_close_tick() {
    let start = Instant::now();
    let ms = Duration::from_millis;
    let mut s = Schedule::default();
    draw(&mut s, start);
    // Nothing changed, so the ticks stop and the next change does not wait.
    assert!(!s.tick(start + ms(8), REFRESH));
    assert!(!s.tick(start + ms(16), REFRESH));
    s.invalidate();
    draw(&mut s, start + ms(21));
    s.invalidate();
    // Three milliseconds after that start: the two would share a refresh.
    assert!(s.tick(start + ms(24), REFRESH));
    assert!(!s.request_native(start + ms(24), true));
    assert!(s.tick(start + ms(32), REFRESH));
    draw(&mut s, start + ms(32));
}
#[test]
fn a_silent_display_delays_a_frame_but_never_stops_it() {
    let start = Instant::now();
    let mut s = Schedule::default();
    draw(&mut s, start);
    assert_eq!(s.wake(true), None);
    s.invalidate();
    let timeout = s.wake(true).unwrap();
    assert!(timeout <= start + Duration::from_millis(50));
    assert!(!s.request_native(timeout - Duration::from_millis(1), true));
    draw(&mut s, timeout);
    // A window that becomes visible again draws without waiting.
    s.availability_changed();
    assert!(s.request_native(timeout, true));
}
#[test]
fn a_full_queue_skips_a_tick_now_and_ever_more_rarely() {
    let (short, long) = (Duration::from_micros(100), Duration::from_micros(500));
    let start = Instant::now();
    let mut s = Schedule::default();
    s.mode = RedrawMode::Continuous;
    draw(&mut s, start);
    let mut refresh = 0;
    let mut skipped = |s: &mut Schedule, frames: u32, wait| {
        let mut skips = Vec::new();
        for _ in 0..frames {
            refresh += 1;
            let now = start + REFRESH * refresh;
            assert!(s.tick(now, REFRESH));
            if s.request_native(now, true) {
                s.begin_redraw();
                s.submitted();
                s.hold(now);
                s.acquired(wait);
            } else {
                skips.push(refresh);
            }
        }
        skips
    };
    // One slow frame changes nothing, and a drained queue needs no second skip.
    assert!(skipped(&mut s, 1, long).is_empty());
    assert!(skipped(&mut s, 9, short).is_empty());
    assert!(skipped(&mut s, 3, long).is_empty());
    assert_eq!(skipped(&mut s, 200, short), [14]);
    // Waits that a skip does not end are left alone for 1, 2 and 4 seconds.
    let mut s = Schedule::default();
    s.mode = RedrawMode::Continuous;
    draw(&mut s, start);
    let skips = skipped(&mut s, 1000, long);
    let gaps: Vec<_> = skips.windows(2).map(|w| w[1] - w[0]).collect();
    assert_eq!(gaps, [125, 250, 500]);
}
