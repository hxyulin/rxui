//! A few options in one bar.
use super::options::{GroupState, Keys, Options, group};
use crate::{Align, Binding, Color, Control, Cx, Listens, Role, Text, Ui, theme};

/// Options in one bar, from [`segmented`].
pub struct Segmented<T: 'static>(Options<T>);
/// Shows two to five short options beside each other, such as the views of a page.
///
/// With a width, all options are equally wide. The bar is one Tab stop, and the arrow keys choose.
/// At the ends, they go on to what is around, such as a toolbar. Assistive technology needs a name:
/// `ui.add(segmented(..)).accessibility_label("View")`.
///
/// ```
/// use rxui::{controls::*, *};
///
/// #[derive(Clone, Copy, PartialEq)]
/// enum Unit {
///     Degrees,
///     Radians,
/// }
///
/// struct Page {
///     unit: Value<Unit>,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.add(
///             segmented(&self.unit)
///                 .option(Unit::Degrees, "Degrees")
///                 .option(Unit::Radians, "Radians"),
///         );
///     }
/// }
/// ```
pub fn segmented<T: Clone + PartialEq + 'static>(chosen: impl Into<Binding<T>>) -> Segmented<T> {
    let keys = Keys {
        up_and_down: false,
        wraps: false,
    };
    Segmented(Options::new(chosen.into(), keys))
}
impl<T: Clone + PartialEq + 'static> Segmented<T> {
    /// Adds an option.
    pub fn option(mut self, value: T, label: impl Into<Text>) -> Self {
        self.0.add(value, label.into());
        self
    }
    /// Adds options from data: `.options(units.iter().map(|unit| (*unit, unit.name())))`.
    pub fn options<L: Into<Text>>(self, all: impl IntoIterator<Item = (T, L)>) -> Self {
        all.into_iter()
            .fold(self, |all, (value, label)| all.option(value, label))
    }
    /// The user cannot choose the option with this value, which is one of those before.
    pub fn disable(mut self, value: T) -> Self {
        self.0.disable(&value);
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
}
impl<V: 'static, T: Clone + PartialEq + 'static> Control<V> for Segmented<T> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let mut options = self.0;
        options.state = ui.keep("state", GroupState::default);
        ui.control(options, |this, ui| {
            group(ui.row(), &this.state)
                .height(theme::CONTROL_HEIGHT)
                .padding(2.)
                .radius(theme::RADIUS)
                .background(theme::ROW_SELECTED_INACTIVE)
                .border(1.)
                .border_color(theme::DIVIDER)
                .focus_border_color(theme::DIVIDER)
                .accessibility_role(Role::RadioGroup)
                .show(|ui| {
                    for (at, entry) in this.all.iter().enumerate() {
                        ui.stack()
                            .key(at)
                            .fill()
                            .padding_x(theme::CONTROL_PADDING)
                            .radius(theme::RADIUS_SMALL)
                            .hover_background(theme::CONTROL_HOVER)
                            .pressed_background(theme::ROW_SELECTED)
                            .bind_border(move |this| {
                                let shows_focus = this.border(at, Color::NONE) == theme::FOCUS;
                                if shows_focus { 2. } else { 1. }
                            })
                            .bind_border_color(move |this| match this.is_chosen(at) {
                                true => this.border(at, theme::FOCUS.with_alpha(0.34)),
                                false => this.border(at, Color::NONE),
                            })
                            .bind_background(move |this| match this.is_chosen(at) {
                                true => theme::SURFACE,
                                false => Color::NONE,
                            })
                            .disabled(entry.is_disabled)
                            .on_click(move |this, _| this.choose(at))
                            .accessibility_role(Role::RadioButton)
                            .bind_accessibility_checked(move |this| this.is_chosen(at))
                            .bind_accessibility_active(move |this| this.active() == Some(at))
                            .show(|ui| {
                                ui.label(&entry.label)
                                    .align_self(Align::Center, Align::Center)
                                    .bind_color(move |this| match this.is_chosen(at) {
                                        true => theme::FOCUS,
                                        false => theme::TEXT_MUTED,
                                    });
                            });
                    }
                });
        });
    }
}
