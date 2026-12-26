//! The header above something that opens and closes.
use crate::{Align, Binding, Control, Cx, Icon, Listens, Text, Ui, theme};

/// A header with an arrow, from [`disclosure`].
pub struct Disclosure {
    open: Binding<bool>,
    label: Text,
}
/// A header that opens and closes what is below it. This is only the header:
///
/// ```
/// # use rxui::{Ui, Value, View, controls::disclosure};
/// # struct Page { more: Value<bool> }
/// # impl View for Page {
/// #     fn build(&self, ui: &mut Ui<'_, Self>) {
/// ui.add(disclosure(&self.more, "Advanced"));
/// ui.when(|this| this.more.get(), |_, ui| {
///     ui.label("..");
/// });
/// #     }
/// # }
/// ```
pub fn disclosure(open: impl Into<Binding<bool>>, label: impl Into<Text>) -> Disclosure {
    Disclosure {
        open: open.into(),
        label: label.into(),
    }
}
impl Disclosure {
    /// Gets the new state instead of the value, and can refuse it.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, bool, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.open = self.open.on_propose(ui, f);
        self
    }
}
impl<V: 'static> Control<V> for Disclosure {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            ui.row()
                .control_height()
                .padding_left(4.)
                .padding_right(8.)
                .gap(4.)
                .align(Align::Center)
                .radius(theme::RADIUS)
                .hover_background(theme::ROW_HOVER)
                .pressed_background(theme::ACCENT_SUBTLE)
                .pressable()
                .on_click(|this, _| this.open.propose(!this.open.get()))
                .bind_accessibility_expanded(|this| this.open.get())
                .show(|ui| {
                    ui.icon(None)
                        .size(12.)
                        .color(theme::TEXT_MUTED)
                        .bind_icon(|this| match this.open.get() {
                            true => Icon::CHEVRON_DOWN,
                            false => Icon::CHEVRON_RIGHT,
                        });
                    ui.label(&this.label).font_weight(500);
                });
        });
    }
}
