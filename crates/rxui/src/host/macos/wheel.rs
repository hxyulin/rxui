//! The phases of a touchpad.
use crate::WheelPhase;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEventPhase, NSEventType};

/// The phase of the event of the wheel that is handled now. That of winit does not tell whether
/// fingers did it or the momentum after them. Without an event, it is `other`.
pub(in crate::host) fn wheel_phase(other: WheelPhase) -> WheelPhase {
    let event = MainThreadMarker::new()
        .and_then(|thread| NSApplication::sharedApplication(thread).currentEvent())
        .filter(|event| event.r#type() == NSEventType::ScrollWheel);
    event.map_or(other, |event| {
        phase_of(event.phase(), event.momentumPhase())
    })
}
fn phase_of(fingers: NSEventPhase, momentum: NSEventPhase) -> WheelPhase {
    let ends = NSEventPhase::Ended | NSEventPhase::Cancelled;
    match () {
        () if momentum.intersects(ends) => WheelPhase::MomentumEnded,
        () if !momentum.is_empty() => WheelPhase::Momentum,
        () if fingers.intersects(ends) => WheelPhase::Ended,
        () if fingers.intersects(NSEventPhase::MayBegin | NSEventPhase::Began) => WheelPhase::Began,
        () if !fingers.is_empty() => WheelPhase::Changed,
        () => WheelPhase::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn momentum_belongs_to_the_gesture_before_it() {
        type Phase = NSEventPhase;
        let none = Phase::empty();
        let phases = [
            (Phase::MayBegin, none, WheelPhase::Began),
            (Phase::Began, none, WheelPhase::Began),
            (Phase::Changed, none, WheelPhase::Changed),
            (Phase::Stationary, none, WheelPhase::Changed),
            (Phase::Ended, none, WheelPhase::Ended),
            (none, Phase::Began, WheelPhase::Momentum),
            (none, Phase::Changed, WheelPhase::Momentum),
            (none, Phase::Ended, WheelPhase::MomentumEnded),
            (Phase::Cancelled, none, WheelPhase::Ended),
            // A mouse has no phases.
            (none, none, WheelPhase::None),
        ];
        for (fingers, momentum, phase) in phases {
            assert_eq!(
                phase_of(fingers, momentum),
                phase,
                "{fingers:?} {momentum:?}"
            );
        }
    }
}
