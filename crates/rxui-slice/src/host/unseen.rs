//! Messages and changes from other threads while no window draws.
//!
//! Frames handle them otherwise. But a hidden window draws none, and Wayland does not even tell that
//! a window is hidden. So this only looks how long something waits.
use crate::value::{is_written, receive, received};
use std::time::Duration;

/// How long something waits for a frame, in seconds.
const PATIENCE: f64 = 0.05;
/// How long messages are handled then. No frame needs the time.
const BUDGET: Duration = Duration::from_millis(10);

#[derive(Debug, Default)]
pub(super) struct Unseen {
    /// Since when something waits, and the count of [`received`] at that time.
    waits: Option<(f64, u32)>,
}
impl Unseen {
    /// Handles what no frame took in time. Returns when to call this again.
    pub fn turn(&mut self, now: f64) -> Option<f64> {
        if !is_written() {
            self.waits = None;
            return None;
        }
        let count = received();
        let since = match self.waits {
            Some((since, last)) if last == count => since,
            _ => now,
        };
        self.waits = Some((since, count));
        if now < since + PATIENCE {
            return Some(since + PATIENCE);
        }
        receive(BUDGET);
        self.waits = is_written().then(|| (now, received()));
        self.waits.map(|_| now + PATIENCE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entity, timer};

    #[test]
    fn messages_wait_for_a_frame_and_then_run_without_one() {
        let seen = Entity::new(Vec::new());
        let sender = seen.update(|_, cx| cx.sender(|seen: &mut Vec<u32>, n, _| seen.push(n)));
        let count = || seen.peek(Vec::len);
        let mut unseen = Unseen::default();
        assert_eq!(unseen.turn(1.), None);
        sender.send(1).unwrap();
        assert_eq!(unseen.turn(2.), Some(2. + PATIENCE));
        assert_eq!((unseen.turn(2.04), count()), (Some(2. + PATIENCE), 0));
        // A frame takes the first message, so the next one waits as long again.
        receive(BUDGET);
        sender.send(2).unwrap();
        assert_eq!(unseen.turn(2.05), Some(2.05 + PATIENCE));
        assert_eq!((unseen.turn(2.11), count()), (None, 2));
        assert_eq!(unseen.turn(3.), None);
    }
    #[test]
    fn a_timer_runs_without_a_frame() {
        let seen = Entity::new(0);
        timer::set_now(Duration::from_secs(1));
        seen.update(|_, cx| {
            cx.after(Duration::from_secs(1), |seen, _| *seen += 1)
                .detach()
        });
        let mut unseen = Unseen::default();
        assert_eq!(unseen.turn(1.), None);
        assert_eq!(timer::next(), Some(Duration::from_secs(2)));
        timer::set_now(Duration::from_secs(2));
        assert_eq!(unseen.turn(2.), Some(2. + PATIENCE));
        assert_eq!((unseen.turn(2.06), seen.peek(|n| *n)), (None, 1));
        assert_eq!(timer::next(), None);
    }
}
