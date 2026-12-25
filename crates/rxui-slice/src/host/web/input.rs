//! Pointer, keys, pointer lock and fullscreen of one canvas.
use super::{
    capture::{Capture, Native},
    translate::BUTTONS,
};
use crate::{Cursor, KeyCode, PointerButton, PointerLock, RawKeyEvent, Window};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    Document, HtmlCanvasElement,
    js_sys::{Function, Promise, Reflect},
};

/// Which keys are down in this canvas.
#[derive(Debug, Default)]
pub struct Keyboard {
    /// The names of the places from `KeyboardEvent.code`.
    pub down: Vec<(String, KeyCode)>,
    pub is_active: bool,
}
impl Keyboard {
    pub fn set_active(&mut self, is_active: bool) {
        self.is_active = is_active;
    }
}
/// What a canvas remembers of its input. `capture.rs` has the rest of it.
#[derive(Debug, Default)]
pub struct Input {
    pub keyboard: Keyboard,
    pub since: Option<f64>,
    /// Buttons whose press the window got.
    pub buttons: Vec<PointerButton>,
    pub has_left: bool,
    pub capture: Capture,
    /// The bits of `MouseEvent.buttons` in the last event. A button can still be down there after
    /// the window lost it.
    pub bits: u16,
}
impl Input {
    /// The pointer is at a place with these buttons. With more than one button, the browser tells
    /// the others by events that look like moves.
    pub fn mouse(&mut self, window: &mut Window, at: [f32; 2], bits: u16) {
        self.has_left = false;
        if !self.capture.lock().is_active() {
            window.pointer_moved(at);
        }
        let before = std::mem::replace(&mut self.bits, bits);
        for (bit, button) in BUTTONS {
            let held = self.buttons.iter().position(|held| *held == button);
            match (before & bit != 0, bits & bit != 0, held) {
                (false, true, None) => {
                    self.buttons.push(button);
                    window.pointer_pressed(button);
                }
                (true, false, Some(at)) => {
                    self.buttons.remove(at);
                    window.pointer_released(button);
                }
                _ => {}
            }
        }
    }
    /// The browser took the pointer, or a finger scrolls.
    pub fn cancel_buttons(&mut self, window: &mut Window) {
        while let Some(button) = self.buttons.pop() {
            window.pointer_cancelled(button);
        }
    }
    /// Gives a key to the window as a raw key. A key counts from its press in this canvas until its
    /// release. Returns whether a listener used it.
    pub fn raw_key(&mut self, window: &mut Window, place: String, event: RawKeyEvent) -> bool {
        let down = &mut self.keyboard.down;
        let known = down.iter().position(|(held, _)| *held == place);
        match (event.pressed, known) {
            (true, None) if event.repeat => return false,
            (true, None) => down.push((place, event.code)),
            // The browser lost the release.
            (true, Some(_)) if !event.repeat => {
                window.raw_key(RawKeyEvent {
                    pressed: false,
                    ..event
                });
            }
            (true, Some(_)) => {}
            (false, None) => return false,
            (false, Some(at)) => {
                down.remove(at);
            }
        }
        window.raw_key(event)
    }
    /// Releases all keys.
    pub fn release_keys(&mut self, window: &mut Window) {
        while let Some((_, code)) = self.keyboard.down.pop() {
            window.raw_key(RawKeyEvent {
                code,
                pressed: false,
                repeat: false,
            });
        }
    }
}

/// The interfaces of the browser for one canvas. Each call only asks; events tell the result.
#[derive(Debug)]
pub struct PageWindow {
    pub document: Document,
    pub element: HtmlCanvasElement,
    pub cursor: Cursor,
    pub hides_cursor: bool,
}
impl PageWindow {
    pub fn has_lock(&self) -> bool {
        self.document.pointer_lock_element().as_ref() == Some(self.element.as_ref())
    }
    /// Shows the shape of the pointer that the content wants.
    pub fn show_cursor(&mut self, cursor: Cursor) {
        if std::mem::replace(&mut self.cursor, cursor) != cursor {
            self.apply_cursor();
        }
    }
    fn apply_cursor(&self) {
        let name = match self.cursor {
            _ if self.hides_cursor => "none",
            // The page decides.
            Cursor::Arrow => "",
            Cursor::Hand => "pointer",
            Cursor::Text => "text",
            Cursor::ColumnResize => "col-resize",
            Cursor::RowResize => "row-resize",
            Cursor::Grab => "grab",
            Cursor::Grabbing => "grabbing",
            Cursor::Crosshair => "crosshair",
            Cursor::Forbidden => "not-allowed",
        };
        // An empty text removes it.
        if (self.element.style()).set_property("cursor", name).is_err() {
            log::warn!("the browser did not change the pointer");
        }
    }
    pub fn is_fullscreen(&self) -> bool {
        self.document.fullscreen_element().as_ref() == Some(self.element.as_ref())
    }
}
/// Calls a function that returns a promise in some browsers and nothing in others. web-sys would
/// drop the promise, and the browser then reports a refusal as an error of the page.
fn ask(object: &JsValue, name: &str) -> Result<(), String> {
    let call = || {
        let function = Reflect::get(object, &name.into())?.dyn_into::<Function>()?;
        function.call0(object)
    };
    let result = call().map_err(|_| format!("the browser has no {name}"))?;
    if let Ok(promise) = result.dyn_into::<Promise>() {
        let name = name.to_owned();
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(error) = wasm_bindgen_futures::JsFuture::from(promise).await {
                log::warn!("the browser refused {name}: {error:?}");
            }
        });
    }
    Ok(())
}
impl Native for PageWindow {
    fn lock(&mut self, _: bool) -> Result<PointerLock, String> {
        ask(&self.element, "requestPointerLock")?;
        Ok(PointerLock::Waiting)
    }
    fn unlock(&mut self) {
        self.document.exit_pointer_lock();
    }
    fn set_cursor_visible(&mut self, is_visible: bool) {
        self.hides_cursor = !is_visible;
        self.apply_cursor();
    }
    fn set_fullscreen(&mut self, is_fullscreen: bool) {
        let result = match (is_fullscreen, self.is_fullscreen()) {
            (true, false) => ask(&self.element, "requestFullscreen"),
            (false, true) => ask(&self.document, "exitFullscreen"),
            _ => Ok(()),
        };
        if let Err(error) = result {
            log::warn!("{error}");
        }
    }
}
