//! What views ask the browser host for through their context: the clipboard and the theme.
use super::theme::Themes;
use crate::{AppContext, ApplicationError, SystemPreferences, Theme, ThemeMode, ThemeSet};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::JsCast;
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
pub(crate) struct Services {
    transfer: RefCell<Transfer>,
    pub(super) themes: RefCell<Themes>,
}
impl Services {
    pub(super) fn new(themes: Themes) -> Self {
        Self {
            transfer: RefCell::default(),
            themes: RefCell::new(themes),
        }
    }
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
    pub(super) fn write_text(&self, text: String) -> Result<(), ApplicationError> {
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

const NO_TEXT: &str = "it has no text";

fn refused(error: wasm_bindgen::JsValue) -> ApplicationError {
    let message = match error.dyn_ref::<js_sys::Error>() {
        Some(error) => String::from(error.message()),
        None => format!("{error:?}"),
    };
    ApplicationError::Clipboard(message.into())
}
/// `navigator.clipboard`, which pages outside HTTPS and localhost do not have.
fn clipboard() -> Result<Clipboard, ApplicationError> {
    let missing = || ApplicationError::Clipboard("the page has no clipboard".into());
    let navigator = web_sys::window().ok_or_else(missing)?.navigator();
    let clipboard = js_sys::Reflect::get(&navigator, &"clipboard".into()).map_err(refused)?;
    if clipboard.is_undefined() {
        return Err(missing());
    }
    Ok(navigator.clipboard())
}
/// Starts to read the clipboard. The text is empty if there is none.
pub(super) fn read_text() -> impl Future<Output = Result<String, ApplicationError>> + 'static {
    // `JsFuture` takes a refusal. Made only at the first poll, it would leave that of a
    // cancelled read to the page, as an unhandled rejection.
    let read = clipboard().map(|clipboard| JsFuture::from(clipboard.read_text()));
    async {
        let text = read?.await.map_err(refused)?;
        Ok(text.as_string().unwrap_or_default())
    }
}

impl AppContext<'_> {
    fn web_services(&self) -> Result<Rc<Services>, ApplicationError> {
        self.runtime
            .web
            .borrow()
            .clone()
            .ok_or(ApplicationError::NoHost)
    }
    /// Current application theme.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationError::NoHost`] without a canvas host, as the other theme methods do.
    pub fn theme(&self) -> Result<Theme, ApplicationError> {
        Ok(self.web_services()?.themes.borrow().current().clone())
    }
    /// Changes the application theme. It stops following the browser until
    /// [`Self::set_theme_mode`]. Themes set on part of the view stay.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationError::Ui`] for an invalid theme.
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), ApplicationError> {
        theme.validate()?;
        self.web_services()?.themes.borrow_mut().choose(theme);
        Ok(())
    }
    /// Current theme mode, or None while an explicit theme is in use.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationError::NoHost`] without a canvas host.
    pub fn theme_mode(&self) -> Result<Option<ThemeMode>, ApplicationError> {
        Ok(self.web_services()?.themes.borrow().mode())
    }
    /// Chooses the theme by mode from the [`ThemeSet`]. System follows the browser's color
    /// scheme and contrast preferences; Light and Dark fix the scheme.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationError::NoHost`] without a canvas host.
    pub fn set_theme_mode(&mut self, mode: ThemeMode) -> Result<(), ApplicationError> {
        self.web_services()?.themes.borrow_mut().set_mode(mode);
        Ok(())
    }
    /// Replaces the themes that modes choose between. Applies at once while a mode is active.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationError::Ui`] for an invalid theme.
    pub fn set_theme_set(&mut self, themes: ThemeSet) -> Result<(), ApplicationError> {
        for theme in [&themes.light, &themes.dark, &themes.high_contrast] {
            theme.validate()?;
        }
        self.web_services()?.themes.borrow_mut().set_themes(themes);
        Ok(())
    }
    /// The browser's current appearance and accessibility preferences. Browsers do not
    /// report an accent color.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationError::NoHost`] without a canvas host.
    pub fn system_preferences(&self) -> Result<SystemPreferences, ApplicationError> {
        Ok(self.web_services()?.themes.borrow().preferences().clone())
    }
    /// Reads the text that the user pastes. It works while the browser delivers a paste,
    /// which is when a [`Paste`](crate::standard_commands::Paste) handler runs for the
    /// platform shortcut.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationError::Clipboard`] for a paste without text, and at any other time:
    /// browsers only let a page wait for the clipboard there, with
    /// [`Self::request_clipboard_text`].
    pub fn read_clipboard_text(&self) -> Result<String, ApplicationError> {
        let services = self.web_services()?;
        let transfer = services.transfer.borrow();
        let problem = match &*transfer {
            Transfer::In(text) if !text.is_empty() => return Ok(text.clone()),
            Transfer::In(_) => NO_TEXT,
            _ => "outside a paste, use request_clipboard_text",
        };
        Err(ApplicationError::Clipboard(problem.into()))
    }
    /// Reads the clipboard text at any time, for example for a Paste button. The read starts
    /// with this call. Run the future with [`Self::spawn_local`]. The desktop has the same
    /// method, so shared code can use it.
    ///
    /// # Errors
    ///
    /// The future returns [`ApplicationError::Clipboard`] when the clipboard has no text, the
    /// page has no clipboard, or the browser or the user refuses. Browsers ask the user, or
    /// need a click or key press just before the call. It returns
    /// [`ApplicationError::NoHost`] without a canvas host.
    pub fn request_clipboard_text(
        &self,
    ) -> impl Future<Output = Result<String, ApplicationError>> + use<> {
        // A paste carries its text, which needs no permission.
        let pasted = self
            .web_services()
            .map(|services| match &*services.transfer.borrow() {
                Transfer::In(text) => Some(text.clone()),
                _ => None,
            });
        let read = matches!(pasted, Ok(None)).then(read_text);
        async {
            let text = match read {
                Some(read) => read.await?,
                None => pasted?.unwrap_or_default(),
            };
            if text.is_empty() {
                return Err(ApplicationError::Clipboard(NO_TEXT.into()));
            }
            Ok(text)
        }
    }
    /// Replaces the clipboard text.
    ///
    /// During a copy or cut this always works. At other times the browser finishes the write
    /// later and can refuse it, most often because no click or key press came just before.
    /// The host writes such a refusal to `console.error`.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationError::Clipboard`] when the page has no clipboard, as outside HTTPS and
    /// localhost, and [`ApplicationError::NoHost`] without a canvas host.
    pub fn write_clipboard_text(
        &mut self,
        text: impl Into<String>,
    ) -> Result<(), ApplicationError> {
        self.web_services()?.write_text(text.into())
    }
}
