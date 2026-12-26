//! How far some work is, and that work goes on.
use crate::{Binding, Canvas, Control, Cx, Role, Spring, StandardText, Task, Ui, Value, theme};
use std::{f32::consts::TAU, time::Duration};

/// A bar that shows how far some work is, from [`progress`].
pub struct Progress(Binding<f32>);
/// Shows a part from 0 to 1. It is 200 pixels wide without a width. If the part is not known, use
/// [`indeterminate_progress`] or a [`spinner`].
///
/// Assistive technology needs a name: `ui.add(progress(&part)).accessibility_label("Upload")`.
///
/// ```
/// use rxui::{controls::*, *};
///
/// struct Page {
///     part: Value<f32>,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.add(progress(&self.part)).accessibility_label("Download");
///     }
/// }
/// ```
pub fn progress(part: impl Into<Binding<f32>>) -> Progress {
    Progress(part.into())
}
impl Progress {
    fn part(&self) -> f32 {
        let part = self.0.get();
        if part.is_nan() {
            return 0.;
        }
        part.clamp(0., 1.)
    }
}
impl<V: 'static> Control<V> for Progress {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |_, ui| {
            ui.stack()
                .width(200.)
                .height(6.)
                .radius(3.)
                .background(theme::BORDER)
                .accessibility_role(Role::Progress)
                .bind_accessibility_number(Self::part, [0., 1.], 0.)
                .show(|ui| {
                    ui.block()
                        .bind_width_fraction(Self::part)
                        .fill_height()
                        .radius(3.)
                        // A disabled background in this color would be too faint on the bar.
                        .border(3.)
                        .border_color(theme::ACCENT);
                });
        });
    }
}

/// The time from one end to the other, and what the part does in it. It rests shortly at each end.
const SWING: Duration = Duration::from_millis(1100);
const RESPONSE: Duration = Duration::from_millis(900);
/// How much of the bar moves.
const PART: f32 = 0.3;

/// A bar whose part moves to and fro, from [`indeterminate_progress`].
pub struct IndeterminateProgress(());
/// Shows a bar for work that does not tell how far it is. It is 200 pixels wide without a width, and
/// has the name "Loading" for assistive technology, which hears no number.
///
/// It draws in each frame of the display while it exists, so show it with `ui.when`. A
/// [`spinner`] costs less. The part stands still in the middle if the user wants no unnecessary
/// motion.
pub fn indeterminate_progress() -> IndeterminateProgress {
    IndeterminateProgress(())
}
#[derive(Clone, Default)]
struct Swing {
    /// Where the part is, from 0 to 1.
    at: Value<f32>,
    next: Value<Option<Task>>,
}
impl Swing {
    fn go_on(&mut self, cx: &mut Cx<'_, Self>) {
        if cx.system().reduce_motion.get() {
            self.at.set(0.5);
        } else {
            let to = if self.at.get() < 0.5 { 1. } else { 0. };
            self.at.animate_to(to, Spring::new(RESPONSE, 1.));
        }
        let next = cx.after(SWING, Self::go_on);
        self.next.update(|task| *task = Some(next));
    }
}
impl<V: 'static> Control<V> for IndeterminateProgress {
    fn show(self, ui: &mut Ui<'_, V>) {
        let swing = ui.keep("swing", Swing::default);
        ui.control(swing, |_, ui| {
            ui.on_mount(Swing::go_on);
            ui.canvas(|this, canvas: &mut Canvas| {
                let [width, height] = canvas.size();
                let radius = height / 2.;
                canvas.fill_rect([0., 0., width, height], radius, theme::BORDER);
                let left = this.at.get() * width * (1. - PART);
                canvas.fill_rect([left, 0., width * PART, height], radius, theme::ACCENT);
            })
            .width(200.)
            .height(6.)
            .accessibility_role(Role::Progress)
            .accessibility_label(StandardText::Loading);
        });
    }
}

/// Points of a spinner, and the time from one to the next.
const POINTS: usize = 8;
const STEP: Duration = Duration::from_millis(100);

/// Points that go around, from [`spinner`].
pub struct Spinner(());
/// Shows that some work goes on. It is as large as an icon and has the name "Loading" for assistive
/// technology. It draws ten times per second while it exists, so show it with `ui.when`.
///
/// It stands still if the user wants no unnecessary motion.
pub fn spinner() -> Spinner {
    Spinner(())
}
#[derive(Clone, Default)]
struct Turn {
    /// The brightest point.
    at: Value<usize>,
    next: Value<Option<Task>>,
}
impl Turn {
    fn go_on(&mut self, cx: &mut Cx<'_, Self>) {
        let next = cx.after(STEP, |this, cx| {
            if !cx.system().reduce_motion.get() {
                this.at.update(|at| *at = (*at + 1) % POINTS);
            }
            this.go_on(cx);
        });
        self.next.update(|task| *task = Some(next));
    }
}
impl<V: 'static> Control<V> for Spinner {
    fn show(self, ui: &mut Ui<'_, V>) {
        let turn = ui.keep("turn", Turn::default);
        ui.control(turn, |_, ui| {
            ui.on_mount(Turn::go_on);
            ui.canvas(|this, canvas: &mut Canvas| {
                let [width, height] = canvas.size();
                let radius = width.min(height) / 2.;
                let first = this.at.get();
                for point in 0..POINTS {
                    let age = (first + POINTS - point) % POINTS;
                    let angle = point as f32 / POINTS as f32 * TAU;
                    let at = [
                        width / 2. + angle.sin() * radius * 0.78,
                        height / 2. - angle.cos() * radius * 0.78,
                    ];
                    let color = theme::ACCENT.with_alpha(1. - age as f32 / POINTS as f32);
                    canvas.fill_circle(at, radius * 0.2, color);
                }
            })
            .width(theme::ICON_SIZE)
            .height(theme::ICON_SIZE)
            .accessibility_role(Role::Progress)
            .accessibility_label(StandardText::Loading);
        });
    }
}
