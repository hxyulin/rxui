//! What a message is about, which gives its color and its icon.
use crate::{Color, Icon, theme};

/// What a message is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(missing_docs, reason = "the names say it")]
pub enum Tone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}
impl Tone {
    /// For text, borders and icons.
    pub fn color(self) -> Color {
        match self {
            Self::Neutral => theme::TEXT_MUTED,
            Self::Accent => theme::FOCUS,
            Self::Success => theme::SUCCESS,
            Self::Warning => theme::WARNING,
            Self::Danger => theme::DANGER,
        }
    }
    /// The usual icon of a message.
    pub fn icon(self) -> Icon {
        match self {
            Self::Neutral | Self::Accent => Icon::INFO,
            Self::Success => Icon::CIRCLE_CHECK,
            Self::Warning => Icon::TRIANGLE_ALERT,
            Self::Danger => Icon::CIRCLE_ALERT,
        }
    }
}
