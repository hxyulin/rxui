//! The clipboard of the system. A compositor without X11 has none here.
use crate::Clipboard;

#[derive(Default)]
pub(super) struct SystemClipboard(Option<arboard::Clipboard>);
impl SystemClipboard {
    /// The connection stays, because the program has to serve the text that it copied.
    fn open(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        match &mut self.0 {
            Some(open) => Ok(open),
            none => Ok(none.insert(arboard::Clipboard::new()?)),
        }
    }
}
impl Clipboard for SystemClipboard {
    fn read(&mut self) -> Option<String> {
        self.open().and_then(arboard::Clipboard::get_text).ok()
    }
    fn write(&mut self, text: &str) {
        if let Err(error) = self.open().and_then(|board| board.set_text(text)) {
            log::warn!("the clipboard did not take a text: {error}");
        }
    }
}
