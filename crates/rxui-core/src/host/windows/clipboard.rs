//! The clipboard of the system. It keeps the text itself, so nothing has to stay open.
use crate::edit::Clipboard;

pub(super) struct SystemClipboard;
impl Clipboard for SystemClipboard {
    fn read(&mut self) -> Option<String> {
        let text = arboard::Clipboard::new().and_then(|mut board| board.get_text());
        text.ok()
    }
    fn write(&mut self, text: &str) -> bool {
        let result = arboard::Clipboard::new().and_then(|mut board| board.set_text(text));
        if let Err(error) = &result {
            log::warn!("the clipboard did not take a text: {error}");
        }
        result.is_ok()
    }
}
