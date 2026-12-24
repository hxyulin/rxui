//! The error of an application, shared by the desktop and browser hosts.
use crate::{EffectCycle, SpawnError, UiError};
use std::{error::Error, fmt};

/// Why an application, or a request to it through a context, failed.
///
/// The desktop [`Application`](crate::Application) and the browser host return it from the
/// same context methods, so shared code names one type. Mounting a canvas has its own
/// `web::WebError`.
#[derive(Debug)]
#[non_exhaustive]
pub enum ApplicationError {
    /// No [`Application`](crate::Application) or canvas host runs this runtime.
    NoHost,
    /// The application host has shut down.
    Exited,
    /// Window dimensions/background/settings are invalid.
    InvalidWindowOptions,
    /// The [`Application::app_id`](crate::Application::app_id) is empty or has a NUL character.
    InvalidAppId,
    /// Requested window has already closed.
    ClosedWindow,
    /// A dialog requires an explicit managed parent when no source window exists.
    #[cfg(all(feature = "native-dialogs", not(target_arch = "wasm32")))]
    NoSourceWindow,
    /// This parent already owns a pending/open native dialog.
    #[cfg(all(feature = "native-dialogs", not(target_arch = "wasm32")))]
    DialogBusy,
    /// Dialog text/filter options contain invalid native values.
    #[cfg(all(feature = "native-dialogs", not(target_arch = "wasm32")))]
    InvalidDialogOptions,
    /// UI state/layout/painting failed.
    Ui(UiError),
    /// Deferred effects exceeded their callback budget.
    Effects(EffectCycle),
    /// Task execution could not be configured.
    Tasks(SpawnError),
    /// The clipboard is missing, has no text or refused access.
    Clipboard(Box<dyn Error>),
    /// Native lifecycle/window/loop failed.
    Native(Box<dyn Error>),
}
impl fmt::Display for ApplicationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHost => f.write_str("no application host runs this RXUI runtime"),
            Self::Exited => f.write_str("RXUI application has exited"),
            Self::InvalidWindowOptions => f.write_str("invalid RXUI window options"),
            Self::InvalidAppId => f.write_str("invalid RXUI application identifier"),
            #[cfg(all(feature = "native-dialogs", not(target_arch = "wasm32")))]
            Self::NoSourceWindow => f.write_str("a native dialog requires a managed parent window"),
            #[cfg(all(feature = "native-dialogs", not(target_arch = "wasm32")))]
            Self::DialogBusy => f.write_str("this window already owns a native dialog"),
            #[cfg(all(feature = "native-dialogs", not(target_arch = "wasm32")))]
            Self::InvalidDialogOptions => f.write_str("invalid native dialog options"),
            Self::ClosedWindow => f.write_str("RXUI window has closed"),
            Self::Ui(e) => e.fmt(f),
            Self::Effects(e) => e.fmt(f),
            Self::Tasks(e) => e.fmt(f),
            Self::Clipboard(e) => write!(f, "clipboard: {e}"),
            Self::Native(e) => e.fmt(f),
        }
    }
}
impl Error for ApplicationError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Ui(e) => Some(e),
            Self::Effects(e) => Some(e),
            Self::Tasks(e) => Some(e),
            Self::Clipboard(e) | Self::Native(e) => Some(e.as_ref()),
            _ => None,
        }
    }
}
impl From<UiError> for ApplicationError {
    fn from(e: UiError) -> Self {
        Self::Ui(e)
    }
}
impl From<rxui_draw::Error> for ApplicationError {
    fn from(e: rxui_draw::Error) -> Self {
        Self::Ui(e.into())
    }
}
impl From<crate::AccessError> for ApplicationError {
    fn from(e: crate::AccessError) -> Self {
        Self::Ui(e.into())
    }
}
impl From<EffectCycle> for ApplicationError {
    fn from(e: EffectCycle) -> Self {
        Self::Effects(e)
    }
}
impl From<SpawnError> for ApplicationError {
    fn from(e: SpawnError) -> Self {
        Self::Tasks(e)
    }
}
