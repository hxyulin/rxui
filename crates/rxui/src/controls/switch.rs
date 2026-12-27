//! A switch with a text.
use crate::{Align, Binding, Control, Cx, Listens, Role, Text, Ui, theme};

/// Width and height of the track, and the size of the knob.
const TRACK: [f32; 2] = [28., 16.];
const KNOB: f32 = 12.;
/// Room between the knob and the edge.
const EDGE: f32 = (TRACK[1] - KNOB) / 2.;

/// A switch with a text, from [`switch`].
pub struct Switch {
    on: Binding<bool>,
    label: Text,
}
/// Turns something on and off at once. For a choice that a form sends later, use a
/// [`checkbox`](super::checkbox).
///
/// The label is the name for assistive technology.
///
/// ```
/// use rxui::{controls::*, *};
///
/// struct Page {
///     is_online: Value<bool>,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.add(switch(&self.is_online, "Online"));
///     }
/// }
/// ```
pub fn switch(on: impl Into<Binding<bool>>, label: impl Into<Text>) -> Switch {
    Switch {
        on: on.into(),
        label: label.into(),
    }
}
impl Switch {
    /// Gets the new state instead of the value, and can refuse it.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, bool, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.on = self.on.on_propose(ui, f);
        self
    }
}
impl<V: 'static> Control<V> for Switch {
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
                .on_click(|this, _| this.on.propose(!this.on.get()))
                .accessibility_role(Role::Switch)
                .bind_accessibility_checked(|this| this.on.get())
                .show(|ui| {
                    if ui.is_dom() {
                        ui.label(&this.label);
                        return;
                    }
                    ui.stack()
                        .width(TRACK[0])
                        .height(TRACK[1])
                        .radius(TRACK[1] / 2.)
                        .border(1.)
                        .bind_border_color(|this| match this.on.get() {
                            true => theme::ACCENT,
                            false => theme::TEXT_MUTED,
                        })
                        .bind_background(|this| match this.on.get() {
                            true => theme::ACCENT,
                            false => theme::INPUT,
                        })
                        .show(|ui| {
                            ui.block()
                                .width(KNOB)
                                .height(KNOB)
                                .radius(KNOB / 2.)
                                .bind_offset(|this| match this.on.get() {
                                    true => [TRACK[0] - KNOB - EDGE, EDGE],
                                    false => [EDGE, EDGE],
                                })
                                .bind_background(|this| match this.on.get() {
                                    true => theme::ACCENT_TEXT,
                                    false => theme::TEXT_MUTED,
                                });
                        });
                    ui.label(&this.label);
                });
        });
    }
}
