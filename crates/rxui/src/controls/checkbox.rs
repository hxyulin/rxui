//! A box with a mark and a text.
use crate::{Align, Binding, Checked, Color, Control, Cx, Icon, Listens, Role, Text, Ui, theme};
use std::any::TypeId;

/// A box with a mark and a text, from [`checkbox`].
pub struct Checkbox<T: 'static> {
    on: Binding<T>,
    label: Text,
}
/// A box that the user turns on and off, for a [`Value<bool>`](crate::Value).
///
/// With a value of [`Checked`], it can also be mixed, for example if only some of several things are
/// on. The user cannot make it mixed: a press on a mixed box turns it on.
///
/// The label is the name for assistive technology. With an empty one, write
/// `ui.add(checkbox(&on, "")).accessibility_label("Wrap lines")`.
///
/// ```
/// use rxui::{controls::*, *};
///
/// struct Page {
///     wraps: Value<bool>,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.add(checkbox(&self.wraps, "Wrap long lines"));
///     }
/// }
/// ```
pub fn checkbox<T>(on: impl Into<Binding<T>>, label: impl Into<Text>) -> Checkbox<T> {
    Checkbox {
        on: on.into(),
        label: label.into(),
    }
}
impl<T> Checkbox<T> {
    /// Gets the new state instead of the value, and can refuse it.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, T, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.on = self.on.on_propose(ui, f);
        self
    }
}
impl<T: Copy + Into<Checked>> Checkbox<T> {
    fn state(&self) -> Checked {
        self.on.get().into()
    }
}
impl<V: 'static, T> Control<V> for Checkbox<T>
where
    T: Copy + PartialEq + Into<Checked> + From<bool>,
{
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            ui.row()
                .gap(8.)
                .align(Align::Center)
                // Room for the border of the focus, which takes none in the layout.
                .padding_x(4.)
                .padding_y(2.)
                .margin_x(-4.)
                .margin_y(-2.)
                // In a column, it is not wider than its text.
                .align_self(Align::Start, Align::Center)
                .radius(theme::RADIUS_SMALL)
                .hover_background(theme::ROW_HOVER)
                .pressed_background(theme::ACCENT_SUBTLE)
                .pressable()
                .on_click(|this, _| this.on.propose((this.state() != Checked::Yes).into()))
                .accessibility_role(Role::CheckBox)
                .bind_accessibility_checked(Self::state)
                .show(|ui| {
                    if ui.is_dom() {
                        ui.label(&this.label);
                        return;
                    }
                    ui.stack()
                        .width(theme::ICON_SIZE)
                        .height(theme::ICON_SIZE)
                        .radius(theme::RADIUS_SMALL)
                        .border(1.)
                        .bind_border_color(|this| match this.state() {
                            Checked::No => theme::TEXT_MUTED,
                            _ => theme::ACCENT,
                        })
                        .bind_background(|this| match this.state() {
                            Checked::No => theme::INPUT,
                            _ => theme::ACCENT,
                        })
                        .show(|ui| {
                            // Each mark changes only its color. Another icon would move what is
                            // after it in the scene.
                            mark(ui, Icon::CHECK, Checked::Yes);
                            if TypeId::of::<T>() != TypeId::of::<bool>() {
                                mark(ui, Icon::MINUS, Checked::Mixed);
                            }
                        });
                    ui.label(&this.label);
                });
        });
    }
}
fn mark<T: Copy + Into<Checked> + 'static>(
    ui: &mut Ui<'_, Checkbox<T>>,
    icon: Icon,
    state: Checked,
) {
    ui.icon(icon)
        .size(12.)
        .align_self(Align::Center, Align::Center)
        .bind_color(move |this| match this.state() == state {
            true => theme::ACCENT_TEXT,
            false => Color::NONE,
        });
}
