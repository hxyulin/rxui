//! Options below each other, of which one is chosen.
use super::options::{GroupState, Keys, Options, group};
use crate::{Align, Binding, Color, Control, Cx, Listens, Role, Text, Ui, theme};

/// Options of which one is chosen, from [`radio`].
pub struct Radio<T: 'static> {
    options: Options<T>,
    is_row: bool,
}
/// Shows all options with a mark at the chosen one. If the value is none of the options, none has
/// a mark.
///
/// The group is one Tab stop, and the arrow keys choose. Assistive technology needs a name for it:
/// `ui.add(radio(..)).accessibility_label("Unit")`.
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
///             radio(&self.unit)
///                 .option(Unit::Degrees, "Degrees")
///                 .option(Unit::Radians, "Radians"),
///         );
///     }
/// }
/// ```
pub fn radio<T: Clone + PartialEq + 'static>(chosen: impl Into<Binding<T>>) -> Radio<T> {
    let keys = Keys {
        up_and_down: true,
        wraps: true,
    };
    Radio {
        options: Options::new(chosen.into(), keys),
        is_row: false,
    }
}
impl<T: Clone + PartialEq + 'static> Radio<T> {
    /// Adds an option.
    pub fn option(mut self, value: T, label: impl Into<Text>) -> Self {
        self.options.add(value, label.into());
        self
    }
    /// Adds options from data: `.options(units.iter().map(|unit| (*unit, unit.name())))`.
    pub fn options<L: Into<Text>>(self, all: impl IntoIterator<Item = (T, L)>) -> Self {
        all.into_iter()
            .fold(self, |all, (value, label)| all.option(value, label))
    }
    /// The user cannot choose the option with this value, which is one of those before.
    pub fn disable(mut self, value: T) -> Self {
        self.options.disable(&value);
        self
    }
    /// The options are beside each other.
    pub fn in_row(mut self) -> Self {
        self.is_row = true;
        self
    }
    /// Gets the choice instead of the value, and can refuse it.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, T, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.options.chosen = self.options.chosen.on_propose(ui, f);
        self
    }
}
impl<V: 'static, T: Clone + PartialEq + 'static> Control<V> for Radio<T> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let (mut options, is_row) = (self.options, self.is_row);
        options.state = ui.keep("state", GroupState::default);
        ui.control(options, |this, ui| {
            let container = match is_row {
                true => ui.row().gap(16.),
                false => ui.column().gap(8.),
            };
            group(container, &this.state)
                .accessibility_role(Role::RadioGroup)
                .show(|ui| {
                    for at in 0..this.all.len() {
                        option(ui, this, at);
                    }
                });
        });
    }
}
fn option<T: Clone + PartialEq + 'static>(
    ui: &mut Ui<'_, Options<T>>,
    this: &Options<T>,
    at: usize,
) {
    ui.row()
        .key(at)
        .gap(8.)
        .align(Align::Center)
        // Room for the border of the focus, which takes none in the layout.
        .padding_x(4.)
        .padding_y(2.)
        .margin_x(-4.)
        .margin_y(-2.)
        // In a column, an option is not wider than its text.
        .align_self(Align::Start, Align::Start)
        .radius(theme::RADIUS_SMALL)
        .hover_background(theme::ROW_HOVER)
        .pressed_background(theme::ACCENT_SUBTLE)
        .border(2.)
        .bind_border_color(move |this| this.border(at, Color::NONE))
        .disabled(this.all[at].is_disabled)
        .on_click(move |this, _| this.choose(at))
        .accessibility_role(Role::RadioButton)
        .bind_accessibility_checked(move |this| this.is_chosen(at))
        .bind_accessibility_active(move |this| this.active() == Some(at))
        .show(|ui| {
            ui.stack()
                .width(theme::ICON_SIZE)
                .height(theme::ICON_SIZE)
                .radius(theme::ICON_SIZE)
                .border(1.)
                .bind_border_color(move |this| match this.is_chosen(at) {
                    true => theme::ACCENT,
                    false => theme::TEXT_MUTED,
                })
                .bind_background(move |this| match this.is_chosen(at) {
                    true => theme::ACCENT,
                    false => theme::INPUT,
                })
                .show(|ui| {
                    ui.block()
                        .width(8.)
                        .height(8.)
                        .radius(4.)
                        .align_self(Align::Center, Align::Center)
                        .bind_background(move |this| match this.is_chosen(at) {
                            true => theme::ACCENT_TEXT,
                            false => Color::NONE,
                        });
                });
            ui.label(&this.all[at].label);
        });
}
