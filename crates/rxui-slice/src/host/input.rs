//! Pointer and keyboard of one window.
use super::keyboard::Keyboard;
use crate::{PointerButton, Window};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};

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

/// What a window remembers of its input.
#[derive(Debug, Default)]
pub(super) struct Input {
    pub keyboard: Keyboard,
    /// When the oldest input since the last frame happened.
    pub since: Option<f64>,
    /// Buttons that are down. The pointer stays in the window until all are up.
    buttons: u32,
    has_left: bool,
}
impl Input {
    /// Gives an event to the window, if it is one of the pointer or the keyboard. `time` says
    /// when it happened.
    pub fn event(
        &mut self,
        window: &mut Window,
        event: &WindowEvent,
        scale: f32,
        time: impl FnOnce() -> Option<f64>,
    ) {
        match event {
            WindowEvent::KeyboardInput { .. }
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::Ime(_)
            | WindowEvent::Focused(_) => {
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
            _ => {}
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
    fn pointer(&mut self, window: &mut Window, event: &WindowEvent, scale: f32) {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.has_left = false;
                window.pointer_moved([position.x, position.y].map(|v| v as f32 / scale));
            }
            WindowEvent::CursorEntered { .. } => self.has_left = false,
            WindowEvent::CursorLeft { .. } => {
                self.has_left = true;
                if self.buttons == 0 {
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
                if *state == ElementState::Pressed {
                    self.buttons += 1;
                    window.pointer_pressed(button);
                    return;
                }
                self.buttons = self.buttons.saturating_sub(1);
                window.pointer_released(button);
                if self.has_left && self.buttons == 0 {
                    window.pointer_left();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                window.wheel(match delta {
                    MouseScrollDelta::LineDelta(x, y) => [-x * WHEEL_STEP, -y * WHEEL_STEP],
                    MouseScrollDelta::PixelDelta(by) => [by.x, by.y].map(|v| -v as f32 / scale),
                });
            }
            _ => {}
        }
    }
}
