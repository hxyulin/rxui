//! The clipboard of the system.
//!
//! On Wayland, only a client that got the last key may copy, unless the compositor has a protocol
//! for clipboard managers. arboard needs that protocol or X11, and GNOME may have neither. So
//! smithay-clipboard follows the keys on the connection of winit, from a thread of its own.
use super::display::Display;
use crate::edit::Clipboard;
use std::sync::Arc;

/// Shared by all windows. Its thread ends before the display.
pub(super) struct Seats {
    board: smithay_clipboard::Clipboard,
    _display: Arc<Display>,
}
impl Seats {
    /// Has to exist before the first key, because it only sees those after its start.
    pub fn new(display: &Arc<Display>) -> Option<Self> {
        let board = display.clipboard()?;
        let _display = display.clone();
        Some(Self { board, _display })
    }
}
impl Clipboard for Seats {
    fn read(&mut self) -> Option<String> {
        self.board.load().ok()
    }
    fn write(&mut self, text: &str) -> bool {
        self.board.store(text);
        true
    }
}
