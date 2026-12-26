//! Things that move until the system asks for less motion.
use super::{Check, Checks, here, open_settings};
use rxui::{Cx, Entity, Icon, Pose, Spring, Ui, Value, View, theme};
use std::time::Duration;

/// Between two movements.
const TURN: Duration = Duration::from_millis(1100);
const SPRING: Duration = Duration::from_millis(700);
const WIDTH: f32 = 420.;
const BALL: f32 = 44.;

pub struct Motion {
    is_right: Value<bool>,
    width: Value<f32>,
    smooth: Check,
    less: Check,
    more: Check,
}
impl Motion {
    pub fn new(checks: &Checks) -> Entity<Self> {
        let page = Entity::new(Self {
            is_right: Value::new(false),
            width: Value::new(BALL),
            smooth: checks.judged(
                "smooth",
                "Everything moves smoothly, and nothing flickers.",
            ),
            less: checks.seen(
                "less",
                here(
                    "Press “Settings”, open “Motion”, and turn on “Reduce motion”. Now everything jumps to its new place.",
                    "Press “Settings”, and turn off “Animation effects”. Now everything jumps to its new place.",
                ),
            ),
            more: checks.seen("more", here(
                    "Turn it off again. Everything moves as before.",
                    "Turn it on again. Everything moves as before.",
                )),
        });
        page.update(|_, cx| {
            let reduces = cx.system().reduce_motion;
            cx.on_change(&reduces, |this: &mut Self, reduces, _| match reduces {
                true => this.less.see("the system asks for less motion"),
                false => this.more.see("the system allows motion"),
            });
            Self::wait(cx);
        });
        page
    }
    pub fn checks(&self) -> Vec<Check> {
        [&self.smooth, &self.less, &self.more]
            .map(Check::clone)
            .to_vec()
    }
    fn wait(cx: &mut Cx<'_, Self>) {
        cx.after(TURN, |this, cx| {
            this.is_right.update(|is| *is = !*is);
            let width = if this.is_right.get() { WIDTH } else { BALL };
            this.width.animate_to(width, Spring::new(SPRING, 1.));
            Self::wait(cx);
        })
        .detach();
    }
}
impl View for Motion {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let spring = Spring::new(SPRING, 0.7);
        ui.column().fill_width().fill_height().gap(28.).show(|ui| {
            ui.button("Settings")
                .leading_icon(Icon::SETTINGS)
                .on_click(|_, _| {
                    open_settings(here("Accessibility", "easeofaccess-visualeffects"))
                });
            ui.block()
                .width(BALL)
                .height(BALL)
                .radius(BALL / 2.)
                .background(theme::ACCENT)
                .transition(spring)
                .bind_translate(|this| match this.is_right.get() {
                    true => [WIDTH - BALL, 0.],
                    false => [0., 0.],
                });
            ui.block()
                .height(BALL)
                .radius(theme::RADIUS)
                .background(theme::WARNING)
                .bind_width(|this| this.width.get());
            ui.block()
                .width(WIDTH)
                .height(BALL)
                .radius(theme::RADIUS)
                .transition(spring)
                .bind_background(|this| match this.is_right.get() {
                    true => theme::SUCCESS,
                    false => theme::CONTROL_PRESSED,
                });
            ui.stack().height(BALL).fill_width().show(|ui| {
                ui.when(
                    |this| this.is_right.get(),
                    move |_, ui| {
                        ui.label("Saved")
                            .leading_icon(Icon::CIRCLE_CHECK)
                            .padding(12.)
                            .radius(theme::RADIUS_LARGE)
                            .background(theme::RAISED)
                            .border(1.)
                            .border_color(theme::RAISED_BORDER)
                            .transition(spring)
                            .enter_from(Pose::FADED.with_offset([0., 24.]))
                            .exit_to(Pose::FADED);
                    },
                );
            });
        });
    }
}
