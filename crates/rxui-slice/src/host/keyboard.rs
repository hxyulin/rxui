//! Keys, input methods and the clipboard of the system.
#![allow(unsafe_code)]
use crate::{Clipboard, Key, KeyEvent, Modifiers, Window};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;
use winit::{
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, Ime, KeyEvent as NativeKey, WindowEvent},
    keyboard::{Key as LogicalKey, ModifiersState, NamedKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
};

/// The clipboard of the system.
pub(super) struct Pasteboard;
impl Clipboard for Pasteboard {
    fn read(&mut self) -> Option<String> {
        // SAFETY: The constant is a valid string for the whole life of the process.
        let kind = unsafe { NSPasteboardTypeString };
        let text = NSPasteboard::generalPasteboard().stringForType(kind)?;
        Some(text.to_string())
    }
    fn write(&mut self, text: &str) {
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        // SAFETY: As in `read`.
        let kind = unsafe { NSPasteboardTypeString };
        if !board.setString_forType(&NSString::from_str(text), kind) {
            log::warn!("the clipboard did not take a text");
        }
    }
}

/// The keyboard of one window.
#[derive(Debug, Default)]
pub(super) struct Keyboard {
    held: Modifiers,
    /// Whether the window gets the keys.
    pub is_active: bool,
    /// Where the input method shows its list. None while no input has the focus.
    caret: Option<[f32; 4]>,
}
impl Keyboard {
    pub fn event(&mut self, window: &mut Window, event: &WindowEvent) {
        match event {
            WindowEvent::Focused(is_active) => {
                self.is_active = *is_active;
                if !is_active {
                    self.held = Modifiers::default();
                }
            }
            WindowEvent::ModifiersChanged(new) => self.held = modifiers(new.state()),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(window, event);
            }
            WindowEvent::Ime(Ime::Preedit(text, caret)) => {
                window.composition_changed(text, caret.map_or(text.len(), |(_, end)| end));
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                window.text_committed(text);
            }
            _ => {}
        }
    }
    fn key(&self, window: &mut Window, event: &NativeKey) {
        let used = window.key_pressed(KeyEvent {
            key: key(&event.key_without_modifiers()),
            modifiers: self.held,
            repeat: event.repeat,
        });
        if used || self.held.control || self.held.meta {
            return;
        }
        if let Some(text) = event.text_with_all_modifiers()
            && !text.contains(char::is_control)
        {
            window.text_committed(text);
        }
    }
    /// Tells the input method where the caret is, after a frame.
    pub fn follow_caret(&mut self, window: &Window, native: &winit::window::Window) {
        let caret = window.caret_rect();
        if caret == self.caret {
            return;
        }
        if caret.is_some() != self.caret.is_some() {
            native.set_ime_allowed(caret.is_some());
        }
        self.caret = caret;
        if let Some([x, y, w, h]) = caret {
            native.set_ime_cursor_area(LogicalPosition::new(x, y), LogicalSize::new(w, h));
        }
    }
}
fn modifiers(state: ModifiersState) -> Modifiers {
    Modifiers {
        shift: state.shift_key(),
        control: state.control_key(),
        alt: state.alt_key(),
        meta: state.super_key(),
    }
}
fn key(key: &LogicalKey) -> Key {
    match key {
        LogicalKey::Character(text) => {
            let mut chars = text.chars().flat_map(char::to_lowercase);
            match (chars.next(), chars.next()) {
                (Some(c), None) => Key::Char(c),
                _ => Key::Other,
            }
        }
        LogicalKey::Named(name) => match name {
            NamedKey::Space => Key::Char(' '),
            NamedKey::Enter => Key::Enter,
            NamedKey::Escape => Key::Escape,
            NamedKey::Tab => Key::Tab,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            _ => Key::Other,
        },
        _ => Key::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_character_without_shift() {
        assert_eq!(key(&LogicalKey::Character("V".into())), Key::Char('v'));
        assert_eq!(key(&LogicalKey::Character("ß".into())), Key::Char('ß'));
        assert_eq!(key(&LogicalKey::Named(NamedKey::Space)), Key::Char(' '));
        assert_eq!(key(&LogicalKey::Named(NamedKey::F5)), Key::Other);
        assert_eq!(key(&LogicalKey::Dead(None)), Key::Other);
    }
}
