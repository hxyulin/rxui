//! The phases of a touchpad.
use crate::host::input::WheelStep;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEventPhase, NSEventType};
use winit::event::TouchPhase;

/// What the event of the wheel that is handled now means for its gesture. The phase of winit does
/// not tell whether fingers did it or the momentum after them.
pub(in crate::host) fn wheel_step(phase: TouchPhase) -> WheelStep {
    let event = MainThreadMarker::new()
        .and_then(|thread| NSApplication::sharedApplication(thread).currentEvent())
        .filter(|event| event.r#type() == NSEventType::ScrollWheel);
    event.map_or(phase.into(), |event| {
        step_of(event.phase(), event.momentumPhase())
    })
}
fn step_of(fingers: NSEventPhase, momentum: NSEventPhase) -> WheelStep {
    let ends = NSEventPhase::Ended | NSEventPhase::Cancelled;
    if momentum.intersects(ends) {
        WheelStep::End
    } else if !momentum.is_empty() {
        WheelStep::Move
    } else if fingers.intersects(NSEventPhase::MayBegin | NSEventPhase::Began) {
        WheelStep::Start
    } else if fingers.intersects(ends) {
        WheelStep::Leave
    } else {
        WheelStep::Move
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn momentum_belongs_to_the_gesture_before_it() {
        type Phase = NSEventPhase;
        let none = Phase::empty();
        let steps = [
            (Phase::MayBegin, none, WheelStep::Start),
            (Phase::Began, none, WheelStep::Start),
            (Phase::Changed, none, WheelStep::Move),
            (Phase::Stationary, none, WheelStep::Move),
            (Phase::Ended, none, WheelStep::Leave),
            (none, Phase::Began, WheelStep::Move),
            (none, Phase::Changed, WheelStep::Move),
            (none, Phase::Ended, WheelStep::End),
            (Phase::Cancelled, none, WheelStep::Leave),
            // A mouse has no phases.
            (none, none, WheelStep::Move),
        ];
        for (fingers, momentum, step) in steps {
            assert_eq!(step_of(fingers, momentum), step, "{fingers:?} {momentum:?}");
        }
    }
}
