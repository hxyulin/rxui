//! The clipboard of the system.
#![allow(unsafe_code)]
use crate::Clipboard;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;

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
