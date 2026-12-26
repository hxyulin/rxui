//! The wheel and touchpads. All steps of one gesture go to one area.
use crate::{
    input::{Data, EventState, Named, On, WheelEvent, WheelPhase},
    timer,
    tree::Kind,
    window::Window,
};
use std::time::Duration;

/// Without a step for this long, a gesture of a wheel is over.
const PAUSE: Duration = Duration::from_millis(150);
/// A hand on a wheel moves the pointer a little.
const SLACK: f32 = 4.;

/// The gesture that goes on, or the last one.
#[derive(Default)]
pub(crate) struct Gesture {
    /// The area that all steps move. None before a step that could move something.
    area: Option<Named>,
    /// Where the pointer was at the first step.
    at: [f32; 2],
    last: Duration,
    /// Fingers are on a touchpad, so it goes on without a step.
    is_held: bool,
}

impl Window {
    /// The wheel moved at the last position, by this much in logical pixels. Returns whether an
    /// area or a listener used it. If not, what contains the window can scroll.
    ///
    /// The first step of a gesture chooses the closest area that can move in its main direction.
    /// The others go there too, also when it is at its end. The gesture is over after 150 ms
    /// without a step, or when the pointer moves by more than 4 pixels. A host that knows more
    /// calls [`Self::wheel_in`], or [`Self::wheel_held`] and [`Self::end_wheel`].
    ///
    /// With Shift, a wheel without an axis for it scrolls sideways; see [`Self::set_modifiers`].
    pub fn wheel(&mut self, delta: [f32; 2]) -> bool {
        self.wheel_in(WheelPhase::None, delta)
    }
    /// As [`Self::wheel`], for a host that knows the phase of the gesture. A step that only begins or
    /// ends one has a delta of zero. Listeners get it too.
    pub fn wheel_in(&mut self, phase: WheelPhase, delta: [f32; 2]) -> bool {
        self.alt.is_used();
        if phase == WheelPhase::Began {
            self.end_wheel();
            self.wheel_held(true);
        }
        let was_used = self.wheel_step(phase, delta);
        match phase {
            WheelPhase::Ended => self.wheel_held(false),
            WheelPhase::MomentumEnded => self.end_wheel(),
            _ => {}
        }
        was_used
    }
    fn wheel_step(&mut self, phase: WheelPhase, delta: [f32; 2]) -> bool {
        let Some(position) = self.pointer.position else {
            return false;
        };
        let has_moved = delta != [0.; 2];
        if has_moved {
            self.dismiss_tooltip();
        }
        let path = self.pointer.hovered.clone();
        let modifiers = self.modifiers;
        let event = EventState::new(Data::Wheel(WheelEvent {
            position,
            delta,
            phase,
            modifiers,
        }));
        self.dispatch(&path, On::Wheel, &event);
        if event.prevented.get() {
            return true;
        }
        if !has_moved {
            return false;
        }
        let [x, y] = delta;
        let delta = if modifiers.shift && x == 0. {
            [y, 0.]
        } else {
            delta
        };
        let now = timer::now();
        let gesture = &self.pointer.gesture;
        let is_over = !gesture.is_held && now.saturating_sub(gesture.last) >= PAUSE;
        let [x, y] = [0, 1].map(|a| position[a] - gesture.at[a]);
        if is_over || x.hypot(y) > SLACK {
            self.pointer.gesture.area = None;
        }
        self.pointer.gesture.last = now;
        let known = self.pointer.gesture.area;
        let known = known.filter(|e| self.tree.is_live(e.0, e.1) && self.tree.is_here(e.0));
        let Some(area) = known.or_else(|| self.area_for(&path, delta)) else {
            return false;
        };
        if known.is_none() {
            self.pointer.gesture.area = Some(area);
            self.pointer.gesture.at = position;
        }
        match self.tree.heads[area.0 as usize].kind {
            Kind::Input => self.tree.scroll_input(area.0, delta[1]),
            _ => self.tree.scroll_by(area.0, delta.map(f64::from)),
        };
        true
    }
    /// The closest area that can move in the main direction of a step.
    fn area_for(&self, path: &[Named], delta: [f32; 2]) -> Option<Named> {
        let axis = (delta[1].abs() >= delta[0].abs()) as usize;
        let can_move = |e: u32| {
            if self.tree.heads[e as usize].kind == Kind::Input {
                let Some((now, most)) = self.tree.input_scroll(e).filter(|_| axis == 1) else {
                    return false;
                };
                return (now + delta[1]).clamp(0., most) != now;
            }
            let now = self.tree.offset(e)[axis];
            let to = (now + f64::from(delta[axis])).min(self.tree.most_scroll(e)[axis]);
            self.tree.scrolling(e)[axis] && to.max(0.) != now
        };
        let mut path = path.iter().copied();
        path.find(|&(e, birth)| self.tree.is_live(e, birth) && can_move(e))
    }
    /// Fingers came to a touchpad or left it. While they are there, the gesture goes on without a
    /// step. After they left, it goes on for steps that follow within 150 ms, which are the
    /// momentum of the system.
    pub fn wheel_held(&mut self, is_held: bool) {
        let now = timer::now();
        let gesture = &mut self.pointer.gesture;
        if now.saturating_sub(gesture.last) >= PAUSE && !gesture.is_held {
            gesture.area = None;
        }
        gesture.is_held = is_held;
        gesture.last = now;
    }
    /// The next step of the wheel begins a new gesture.
    pub fn end_wheel(&mut self) {
        self.pointer.gesture = Gesture::default();
    }
}
