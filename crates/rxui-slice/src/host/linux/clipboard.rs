//! The clipboard of the system.
//!
//! On Wayland, only a client that got the last key may copy, unless the compositor has a protocol
//! for clipboard managers. arboard needs that protocol or X11, and GNOME may have neither. So
//! smithay-clipboard follows the keys on the connection of winit, from a thread of its own.
use super::display::Display;
use crate::edit::Clipboard;
use std::{rc::Rc, sync::Arc};

/// Shared by all windows. Its thread ends before the display.
pub(super) struct Seats {
    board: smithay_clipboard::Clipboard,
    _display: Arc<Display>,
}
impl Seats {
    /// Has to exist before the first key, because it only sees those after its start.
    pub fn new(display: &Arc<Display>) -> Option<Rc<Self>> {
        let board = display.clipboard()?;
        let _display = display.clone();
        Some(Rc::new(Self { board, _display }))
    }
}
pub(super) enum SystemClipboard {
    Wayland(Rc<Seats>),
    /// The connection stays, because the program has to serve the text that it copied.
    X11(Option<arboard::Clipboard>),
}
impl SystemClipboard {
    pub fn new(seats: Option<&Rc<Seats>>) -> Self {
        seats.map_or(Self::X11(None), |seats| Self::Wayland(seats.clone()))
    }
}
fn open(x11: &mut Option<arboard::Clipboard>) -> Result<&mut arboard::Clipboard, arboard::Error> {
    match x11 {
        Some(open) => Ok(open),
        none => Ok(none.insert(arboard::Clipboard::new()?)),
    }
}
impl Clipboard for SystemClipboard {
    /// Waits for the program that has the text.
    fn read(&mut self) -> Option<String> {
        match self {
            Self::Wayland(seats) => seats.board.load().ok(),
            Self::X11(x11) => open(x11).and_then(arboard::Clipboard::get_text).ok(),
        }
    }
    fn write(&mut self, text: &str) -> bool {
        match self {
            // It offers the text with the last event of the user, and gets no answer.
            Self::Wayland(seats) => {
                seats.board.store(text);
                true
            }
            Self::X11(x11) => {
                let result = open(x11).and_then(|board| board.set_text(text));
                if let Err(error) = &result {
                    log::warn!("the clipboard did not take a text: {error}");
                }
                result.is_ok()
            }
        }
    }
}
