//! The strip of tabs above the pages that it switches.
use super::options::{GroupState, Keys, Options, group};
use crate::{
    Align, Binding, Color, Control, Cx, Icon, Listens, Role, StandardText, Text, Ui, theme,
};

/// A strip of tabs, from [`tabs`].
pub struct Tabs<T: 'static>(Options<T>);
/// Shows one tab for each page. This is only the strip: the page is a `ui.switch(&page, ..)` below it.
///
/// The strip is one Tab stop. The arrow keys, Home and End choose a page at once. Many tabs need a
/// `ui.scroll()` around the strip.
///
/// ```
/// use rxui::{controls::*, *};
///
/// #[derive(Clone, Copy, PartialEq)]
/// enum Tab {
///     Files,
///     Log,
/// }
///
/// struct Page {
///     tab: Value<Tab>,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.add(tabs(&self.tab).tab(Tab::Files, "Files").tab(Tab::Log, "Log"));
///         ui.switch(&self.tab, |_, tab, ui| {
///             ui.label(match tab {
///                 Tab::Files => "Two files",
///                 Tab::Log => "No messages",
///             });
///         });
///     }
/// }
/// ```
pub fn tabs<T: Clone + PartialEq + 'static>(page: impl Into<Binding<T>>) -> Tabs<T> {
    let keys = Keys {
        up_and_down: false,
        wraps: true,
    };
    Tabs(Options::new(page.into(), keys))
}
impl<T: Clone + PartialEq + 'static> Tabs<T> {
    /// Adds a tab.
    pub fn tab(mut self, page: T, label: impl Into<Text>) -> Self {
        self.0.add(page, label.into());
        self
    }
    /// Adds tabs from data: `.tabs(files.iter().map(|file| (file.id, &file.name)))`.
    pub fn tabs<L: Into<Text>>(self, all: impl IntoIterator<Item = (T, L)>) -> Self {
        all.into_iter()
            .fold(self, |all, (page, label)| all.tab(page, label))
    }
    /// The user cannot choose the tab of this page, which is one of those before.
    pub fn disable(mut self, page: T) -> Self {
        self.0.disable(&page);
        self
    }
    /// Gets the choice instead of the value, and can refuse it.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, T, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.0.chosen = self.0.chosen.on_propose(ui, f);
        self
    }
    /// Each tab has a button to close it. Delete and Backspace close the chosen one. The application
    /// removes the tab, and chooses another page.
    pub fn on_close<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, T, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.0.close = Some(ui.listener(f));
        self
    }
}
impl<V: 'static, T: Clone + PartialEq + 'static> Control<V> for Tabs<T> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let mut options = self.0;
        options.state = ui.keep("state", GroupState::default);
        ui.control(options, |this, ui| {
            group(ui.row(), &this.state)
                .accessibility_role(Role::TabList)
                .show(|ui| {
                    for at in 0..this.all.len() {
                        tab(ui, this, at);
                    }
                    line(ui);
                });
        });
    }
}
fn tab<T: Clone + PartialEq + 'static>(ui: &mut Ui<'_, Options<T>>, this: &Options<T>, at: usize) {
    let entry = &this.all[at];
    ui.stack().key(at).height(theme::CONTROL_HEIGHT).show(|ui| {
        // It is not in the tab, because a disabled one is paler.
        line(ui);
        ui.stack()
            .height(theme::CONTROL_HEIGHT)
            .radius(theme::RADIUS_SMALL)
            .hover_background(theme::ROW_HOVER)
            .pressed_background(theme::ACCENT_SUBTLE)
            .border(2.)
            .bind_border_color(move |this| this.border(at, Color::NONE))
            .disabled(entry.is_disabled)
            .on_click(move |this, _| this.choose(at))
            .accessibility_role(Role::Tab)
            .bind_accessibility_selected(move |this| this.is_chosen(at))
            .bind_accessibility_active(move |this| this.active() == Some(at))
            .show(|ui| {
                ui.row()
                    .height(theme::CONTROL_HEIGHT)
                    .padding_x(theme::CONTROL_PADDING)
                    .gap(4.)
                    .align(Align::Center)
                    .show(|ui| {
                        ui.label(&entry.label)
                            .bind_color(move |this| match this.is_chosen(at) {
                                true => theme::FOCUS,
                                false => theme::TEXT_MUTED,
                            });
                        if this.close.is_some() {
                            // The keys close the tab too, so it is no Tab stop.
                            ui.icon_button(Icon::X, StandardText::Close)
                                .focusable(false)
                                .icon_size(12.)
                                .min_width(16.)
                                .height(16.)
                                .color(theme::TEXT_MUTED)
                                .on_click(move |this, _| this.close(at));
                        }
                    });
                ui.block()
                    .fill_width()
                    .height(2.)
                    .align_self(Align::Start, Align::End)
                    .bind_background(move |this| match this.is_chosen(at) {
                        true => theme::ACCENT,
                        false => Color::NONE,
                    });
            });
    });
}
/// A part of the line below all tabs. It is no border of the strip, because the border of the focus
/// would replace it.
fn line<V: 'static>(ui: &mut Ui<'_, V>) {
    ui.divider().align_self(Align::Start, Align::End);
}
