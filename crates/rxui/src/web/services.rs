//! What views ask the browser host for through their context: the clipboard.
use super::WebError;
use crate::AppContext;
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Clipboard, js_sys};

/// Clipboard access while the browser runs a `copy`, `cut` or `paste` event. The event
/// carries the text, so neither side needs a permission or waits.
#[derive(Default)]
enum Transfer {
    #[default]
    None,
    /// Text to hand to the event.
    Out(Option<String>),
    /// Text the user pasted.
    In(String),
}
/// Host state that contexts reach through the runtime.
#[derive(Default)]
pub(crate) struct Services {
    transfer: RefCell<Transfer>,
}
impl Services {
    pub(super) fn begin_copy(&self) {
        *self.transfer.borrow_mut() = Transfer::Out(None);
    }
    pub(super) fn begin_paste(&self, text: String) {
        *self.transfer.borrow_mut() = Transfer::In(text);
    }
    /// Ends the event and returns the text it should put on the clipboard.
    pub(super) fn end_transfer(&self) -> Option<String> {
        match self.transfer.take() {
            Transfer::Out(text) => text,
            Transfer::None | Transfer::In(_) => None,
        }
    }
    pub(super) fn write_text(&self, text: String) -> Result<(), WebError> {
        if let Transfer::Out(slot) = &mut *self.transfer.borrow_mut() {
            *slot = Some(text);
            return Ok(());
        }
        let written = clipboard()?.write_text(&text);
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(error) = JsFuture::from(written).await {
                super::host::report(&refused(error));
            }
        });
        Ok(())
    }
}

fn refused(error: wasm_bindgen::JsValue) -> WebError {
    WebError::Clipboard(format!("{error:?}"))
}
/// `navigator.clipboard`, which pages outside HTTPS and localhost do not have.
fn clipboard() -> Result<Clipboard, WebError> {
    let navigator = web_sys::window().ok_or(WebError::NoWindow)?.navigator();
    let clipboard = js_sys::Reflect::get(&navigator, &"clipboard".into())?;
    if clipboard.is_undefined() {
        return Err(WebError::Clipboard("the page has no clipboard".into()));
    }
    Ok(navigator.clipboard())
}
/// Reads the clipboard outside a paste, for example for a Paste button. Run it with
/// [`AppContext::spawn_local`](crate::AppContext::spawn_local).
///
/// # Errors
///
/// Returns [`WebError::Clipboard`] when the page has no clipboard, or when the browser or the
/// user refuses. Browsers ask the user, or need a click or key press just before the call.
pub async fn read_clipboard_text() -> Result<String, WebError> {
    let text = JsFuture::from(clipboard()?.read_text())
        .await
        .map_err(refused)?;
    Ok(text.as_string().unwrap_or_default())
}

impl AppContext<'_> {
    fn web_services(&self) -> Result<Rc<Services>, WebError> {
        self.runtime.web.borrow().clone().ok_or(WebError::NoHost)
    }
    /// Reads the text that the user pastes. It works while the browser delivers a paste,
    /// which is when a [`Paste`](crate::standard_commands::Paste) handler runs for the
    /// platform shortcut.
    ///
    /// # Errors
    ///
    /// Returns [`WebError::Clipboard`] for a paste without text, and at any other time:
    /// browsers only let a page wait for the clipboard there, with
    /// [`web::read_clipboard_text`](crate::web::read_clipboard_text).
    pub fn read_clipboard_text(&self) -> Result<String, WebError> {
        let services = self.web_services()?;
        let transfer = services.transfer.borrow();
        let problem = match &*transfer {
            Transfer::In(text) if !text.is_empty() => return Ok(text.clone()),
            Transfer::In(_) => "it has no text",
            _ => "outside a paste, use rxui::web::read_clipboard_text",
        };
        Err(WebError::Clipboard(problem.into()))
    }
    /// Replaces the clipboard text.
    ///
    /// During a copy or cut this always works. At other times the browser finishes the write
    /// later and can refuse it, most often because no click or key press came just before.
    /// The host writes such a refusal to `console.error`.
    ///
    /// # Errors
    ///
    /// Returns [`WebError::Clipboard`] when the page has no clipboard, as outside HTTPS and
    /// localhost, and [`WebError::NoHost`] without a canvas host.
    pub fn write_clipboard_text(&mut self, text: impl Into<String>) -> Result<(), WebError> {
        self.web_services()?.write_text(text.into())
    }
}
