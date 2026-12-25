//! Pointer and keyboard of one window.
use super::{
    capture::{Capture, Native},
    drag::Files,
    keyboard::Keyboard,
};
use crate::{Cursor, PointerButton, Window};
use winit::{
    event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    window::CursorIcon,
};

/// Logical pixels per step of a wheel, as in 0.2.
const WHEEL_STEP: f32 = 40.;

/// Input that does not come from the system, for tests and measurements. Places and distances
/// are in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum TestInput {
    /// The pointer is at a place.
    Move([f32; 2]),
    /// The content moves by a distance below the pointer.
    Wheel([f32; 2]),
}

/// What a step of the wheel means for its gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WheelStep {
    /// Fingers came to a touchpad.
    Start,
    /// Any other step. A wheel with notches has only these, so its gesture ends with the time.
    Move,
    /// The fingers left, and the system can go on with the movement.
    #[cfg_attr(
        target_os = "linux",
        allow(dead_code, reason = "Linux leaves that to the application")
    )]
    Leave,
    End,
}
impl From<TouchPhase> for WheelStep {
    /// For systems that do not go on after the fingers left. X11 always tells `Moved`.
    fn from(phase: TouchPhase) -> Self {
        match phase {
            TouchPhase::Started => Self::Start,
            TouchPhase::Moved => Self::Move,
            TouchPhase::Ended | TouchPhase::Cancelled => Self::End,
        }
    }
}
/// Moves what is below the pointer, or what the gesture moved before.
fn wheel(window: &mut Window, step: WheelStep, delta: [f32; 2]) {
    if step == WheelStep::Start {
        window.end_wheel();
        window.wheel_held(true);
    }
    // The system tells the phases with steps that move nothing.
    if delta != [0.; 2] {
        window.wheel(delta);
    }
    match step {
        WheelStep::Leave => window.wheel_held(false),
        WheelStep::End => window.end_wheel(),
        WheelStep::Start | WheelStep::Move => {}
    }
}

/// What a window remembers of its input.
#[derive(Debug, Default)]
pub(super) struct Input {
    pub keyboard: Keyboard,
    /// When the oldest input since the last frame happened.
    pub since: Option<f64>,
    /// Buttons that are down. The pointer stays in the window until all are up.
    pub buttons: Vec<PointerButton>,
    /// The pointer is not above the window, or was never there.
    pub has_left: bool,
    pub capture: Capture,
    pub files: Files,
    cursor: Cursor,
}
impl Input {
    /// `is_animated` says whether the system animates a change of fullscreen.
    pub fn new(is_animated: bool) -> Self {
        Self {
            has_left: true,
            capture: Capture::new(is_animated),
            ..Self::default()
        }
    }
    /// Gives an event to the window, if it is one of the pointer or the keyboard. `time` says
    /// when it happened.
    pub fn event(
        &mut self,
        window: &mut Window,
        native: &mut impl Native,
        event: &WindowEvent,
        scale: f32,
        time: impl FnOnce() -> Option<f64>,
    ) {
        match event {
            WindowEvent::Focused(has_focus) => {
                self.since = self.since.or_else(time);
                self.focus(*has_focus, window, native);
            }
            WindowEvent::KeyboardInput { .. }
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::Ime(_) => {
                self.since = self.since.or_else(time);
                self.keyboard.event(window, event);
            }
            WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorEntered { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. } => {
                self.since = self.since.or_else(time);
                self.pointer(window, event, scale);
            }
            WindowEvent::HoveredFile(_)
            | WindowEvent::HoveredFileCancelled
            | WindowEvent::DroppedFile(_) => {
                self.since = self.since.or_else(time);
                self.files.event(window, event);
            }
            _ => {}
        }
    }
    /// Shows the shape of the pointer that the content wants.
    pub fn show_cursor(&mut self, window: &Window, native: &winit::window::Window) {
        let cursor = window.cursor();
        if std::mem::replace(&mut self.cursor, cursor) != cursor {
            native.set_cursor(match cursor {
                Cursor::Arrow => CursorIcon::Default,
                Cursor::Hand => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                Cursor::ColumnResize => CursorIcon::ColResize,
                Cursor::RowResize => CursorIcon::RowResize,
                Cursor::Grab => CursorIcon::Grab,
                Cursor::Grabbing => CursorIcon::Grabbing,
                Cursor::Crosshair => CursorIcon::Crosshair,
                Cursor::Forbidden => CursorIcon::NotAllowed,
            });
        }
    }
    /// Does the same with input of a test.
    pub fn test(&mut self, window: &mut Window, input: TestInput, time: f64) {
        self.since.get_or_insert(time);
        match input {
            TestInput::Move(at) => window.pointer_moved(at),
            TestInput::Wheel(by) => {
                window.wheel(by);
            }
        }
    }
    /// A button went down or up. The release does not count if the press was somewhere else, or if
    /// the host let go of the button before.
    pub fn button(&mut self, window: &mut Window, button: PointerButton, is_down: bool) {
        let held = self.buttons.iter().position(|held| *held == button);
        match (is_down, held) {
            (true, None) => {
                self.buttons.push(button);
                window.pointer_pressed(button);
            }
            (false, Some(at)) => {
                self.buttons.remove(at);
                window.pointer_released(button);
            }
            _ => {}
        }
    }
    fn pointer(&mut self, window: &mut Window, event: &WindowEvent, scale: f32) {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.has_left = false;
                // A confined pointer still moves, but nobody sees it.
                if self.capture.lock().is_active() {
                    return;
                }
                window.pointer_moved([position.x, position.y].map(|v| v as f32 / scale));
            }
            WindowEvent::CursorEntered { .. } => self.has_left = false,
            WindowEvent::CursorLeft { .. } => {
                self.has_left = true;
                if self.buttons.is_empty() {
                    window.pointer_left();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Right => PointerButton::Secondary,
                    MouseButton::Middle => PointerButton::Middle,
                    _ => return,
                };
                self.button(window, button, *state == ElementState::Pressed);
                if self.has_left && self.buttons.is_empty() {
                    window.pointer_left();
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let delta = match delta {
                    MouseScrollDelta::LineDelta(x, y) => [-x * WHEEL_STEP, -y * WHEEL_STEP],
                    MouseScrollDelta::PixelDelta(by) => [by.x, by.y].map(|v| -v as f32 / scale),
                };
                #[cfg(target_os = "macos")]
                let step = super::system::wheel_step(*phase);
                #[cfg(target_os = "linux")]
                let step = WheelStep::from(*phase);
                wheel(window, step, delta);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entity, ScrollHandle, Ui, View, engine::tests::engine};

    /// An area of 100 pixels with more below it, in one that moves too.
    #[derive(Default)]
    struct Page {
        outer: ScrollHandle,
        inner: ScrollHandle,
    }
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll()
                .scroll_handle(&self.outer)
                .height(200.)
                .show(|ui| {
                    ui.scroll()
                        .scroll_handle(&self.inner)
                        .height(100.)
                        .show(|ui| {
                            ui.block().height(140.);
                        });
                    ui.block().height(1000.);
                });
        }
    }
    #[test]
    fn a_gesture_of_a_touchpad_moves_one_area() {
        use WheelStep::{End, Leave, Move, Start};
        let page = Entity::new(Page::default());
        let mut window = Window::new(&page, [200., 200.], 1.);
        let mut engine = engine();
        window.frame(&mut engine);
        window.pointer_moved([50., 50.]);
        let mut time = 1.;
        let mut step = |after: f64, step, by| {
            time += after;
            window.set_time(std::time::Duration::from_secs_f64(time));
            wheel(&mut window, step, [0., by]);
            window.frame(&mut engine);
            page.read(|p| [&p.outer, &p.inner].map(|handle| handle.offset()[1]))
        };
        step(0., Start, 0.);
        assert_eq!(step(0.01, Move, 60.), [0., 40.]);
        // The fingers rest, and then go on.
        assert_eq!(step(2., Move, 30.), [0., 40.]);
        // The momentum belongs to the same area.
        step(0.01, Leave, 0.);
        assert_eq!(step(0.02, Move, 30.), [0., 40.]);
        step(0.01, End, 0.);
        // The next gesture chooses again, also soon after the last one.
        step(0.01, Start, 0.);
        assert_eq!(step(0.01, Move, 30.), [30., 40.]);
        step(0.01, End, 0.);
        // A wheel with notches has no phases, so the time decides.
        assert_eq!(step(0.01, Move, -10.), [30., 30.]);
        assert_eq!(step(0.1, Move, 30.), [30., 40.]);
        assert_eq!(step(0.1, Move, 30.), [30., 40.]);
        assert_eq!(step(0.2, Move, 30.), [60., 40.]);
    }
}
