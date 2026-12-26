//! The clipboard of the system.
#![allow(unsafe_code)]
use crate::edit::Clipboard;
use objc2::rc::Retained;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;

/// A pasteboard of the system.
pub(super) struct Pasteboard(Retained<NSPasteboard>);
impl Pasteboard {
    /// The one that all applications use to copy and paste.
    pub fn general() -> Self {
        Self(NSPasteboard::generalPasteboard())
    }
}
impl Clipboard for Pasteboard {
    fn read(&mut self) -> Option<String> {
        // SAFETY: The constant is a valid string for the whole life of the process.
        let kind = unsafe { NSPasteboardTypeString };
        Some(self.0.stringForType(kind)?.to_string())
    }
    fn write(&mut self, text: &str) -> bool {
        self.0.clearContents();
        // SAFETY: As in `read`.
        let kind = unsafe { NSPasteboardTypeString };
        let is_accepted = self.0.setString_forType(&NSString::from_str(text), kind);
        if !is_accepted {
            log::warn!("the clipboard did not take a text");
        }
        is_accepted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entity, Key, KeyEvent, Modifiers, Ui, Value, View, Window, tests::FakeText};

    struct Inputs([Value<String>; 2]);
    impl View for Inputs {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().show(|ui| {
                for text in &self.0 {
                    ui.text_input(text).width(200.).height(20.);
                }
            });
        }
    }

    /// The pasteboard has a name of its own, so the text that the user copied stays.
    #[test]
    fn command_copies_and_pastes_through_a_pasteboard_of_the_system() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        let texts = [Value::new("Grüße 日本 🎯".to_owned()), Value::default()];
        let view = Entity::new(Inputs(texts.clone()));
        let mut window = Window::new(&view, [400., 300.], 1.);
        crate::embed::set_clipboard(Pasteboard(board.clone()));
        window.frame(&mut FakeText::default());
        let command = |window: &mut Window, c| {
            window.key_pressed(KeyEvent {
                modifiers: Modifiers {
                    meta: true,
                    ..Modifiers::default()
                },
                ..Key::Char(c).into()
            })
        };
        window.key_pressed(Key::Tab);
        assert!(command(&mut window, 'a'));
        assert!(command(&mut window, 'c'));
        // Another application reads the same text.
        let mut other = Pasteboard(board.clone());
        assert_eq!(other.read().as_deref(), Some("Grüße 日本 🎯"));
        window.key_pressed(Key::Tab);
        assert!(command(&mut window, 'v'));
        assert_eq!(texts[1].get(), "Grüße 日本 🎯");
        // And writes one. The input has one line.
        other.write("two\nlines");
        assert!(command(&mut window, 'a'));
        assert!(command(&mut window, 'v'));
        assert_eq!(texts[1].get().lines().count(), 1);
        assert!(texts[1].get().starts_with("two"));
        assert!(command(&mut window, 'a'));
        assert!(command(&mut window, 'x'));
        assert_eq!(texts[1].get(), "");
        assert!(other.read().unwrap().starts_with("two"));
        board.clearContents();
    }
}
