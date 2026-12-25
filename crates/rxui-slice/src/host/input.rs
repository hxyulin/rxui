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
                if *phase == TouchPhase::Started {
                    window.wheel_held(true);
                }
                window.wheel(match delta {
                    MouseScrollDelta::LineDelta(x, y) => [-x * WHEEL_STEP, -y * WHEEL_STEP],
                    MouseScrollDelta::PixelDelta(by) => [by.x, by.y].map(|v| -v as f32 / scale),
                });
                if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    window.wheel_held(false);
                }
            }
            _ => {}
        }
    }
}
