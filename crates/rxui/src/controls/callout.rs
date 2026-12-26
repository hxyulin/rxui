//! A message in a page.
use crate::{
    Align, Color, Control, Cx, Icon, Listener, Listens, Role, StandardText, Text, Ui, theme,
};

/// What a message is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(missing_docs, reason = "the names say it")]
#[non_exhaustive]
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
    /// A faint background.
    pub fn background(self) -> Color {
        match self {
            Self::Neutral => theme::CONTROL_HOVER,
            Self::Accent => theme::ACCENT_SUBTLE,
            Self::Success => theme::SUCCESS_SUBTLE,
            Self::Warning => theme::WARNING_SUBTLE,
            Self::Danger => theme::DANGER_SUBTLE,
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
/// A message in a page, from [`callout`].
pub struct Callout {
    tone: Tone,
    text: Text,
    title: Option<Text>,
    actions: Vec<(Text, Listener<()>)>,
    dismiss: Option<Listener<()>>,
}
/// Shows a message with an icon and a faint background, as wide as its room. Assistive technology
/// reads a warning and an error at once.
///
/// ```
/// use rxui::{controls::*, *};
///
/// struct Page {
///     error: Value<String>,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.add(callout(Tone::Danger, &self.error).title("Not saved").action(
///             "Try again",
///             ui,
///             |this, _| this.error.set(String::new()),
///         ));
///     }
/// }
/// ```
pub fn callout(tone: Tone, text: impl Into<Text>) -> Callout {
    Callout {
        tone,
        text: text.into(),
        title: None,
        actions: Vec::new(),
        dismiss: None,
    }
}
impl Callout {
    /// A short text above the message.
    pub fn title(mut self, text: impl Into<Text>) -> Self {
        self.title = Some(text.into());
        self
    }
    /// Adds a button below the message.
    pub fn action<L: Listens>(
        mut self,
        label: impl Into<Text>,
        ui: &L,
        f: impl Fn(&mut L::View, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        let f = ui.listener(move |view, (), cx| f(view, cx));
        self.actions.push((label.into(), f));
        self
    }
    /// Adds a button in the corner to close the message. The application then removes it.
    pub fn on_dismiss<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.dismiss = Some(ui.listener(move |view, (), cx| f(view, cx)));
        self
    }
}
impl<V: 'static> Control<V> for Callout {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            let tone = this.tone;
            ui.row()
                .fill_width()
                .padding_x(12.)
                .padding_y(10.)
                .gap(8.)
                .radius(theme::RADIUS)
                .border(1.)
                .border_color(tone.color().with_alpha(0.28))
                .background(tone.background())
                .accessibility_role(match tone {
                    Tone::Warning | Tone::Danger => Role::Alert,
                    _ => Role::Status,
                })
                .show(|ui| {
                    ui.icon(tone.icon()).color(tone.color());
                    ui.column().fill_width().gap(4.).show(|ui| {
                        if let Some(title) = &this.title {
                            ui.label(title).font_weight(600).color(tone.color()).wrap();
                        }
                        ui.label(&this.text).wrap();
                        if !this.actions.is_empty() {
                            ui.row().gap(8.).margin_top(4.).show(|ui| {
                                for (at, (label, _)) in this.actions.iter().enumerate() {
                                    ui.button(label)
                                        .key(at)
                                        .on_click(move |this, _| this.actions[at].1.call(()));
                                }
                            });
                        }
                    });
                    if let Some(dismiss) = this.dismiss.clone() {
                        ui.icon_button(Icon::X, StandardText::Dismiss)
                            .min_width(16.)
                            .height(16.)
                            .icon_size(12.)
                            .align_self(Align::Start, Align::Start)
                            .on_click(move |_, _| dismiss.call(()));
                    }
                });
        });
    }
}
