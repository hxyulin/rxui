//! A number that the user drags.
use super::number::{Number, Rule};
use crate::{
    Align, Binding, Control, Cx, Element, Key, Listener, Listens, PointerButton, Role, Ui, Value,
    kinds, theme,
};

/// Diameter of the thumb.
const THUMB: f32 = 16.;
const RAIL: f32 = 4.;

/// A number that the user drags, from [`slider`].
pub struct Slider<T: 'static> {
    number: Binding<T>,
    rule: Rule,
    page: Option<f64>,
    commit: Option<Listener<T>>,
}
/// Shows a number between two limits, from 0 to 1 by default. The user drags it, presses at another
/// place, or uses the arrow keys, Page Up, Page Down, Home and End.
///
/// Escape during a drag brings the number back. The control is 200 pixels wide without a width.
/// Assistive technology needs a name: `ui.add(slider(&gain)).accessibility_label("Gain")`.
///
/// ```
/// use rxui::{controls::*, *};
///
/// struct Page {
///     gain: Value<f32>,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.label("Gain");
///         ui.add(slider(&self.gain).range(-12., 12.).step(0.5)).accessibility_label("Gain");
///     }
/// }
/// ```
pub fn slider<T: Number>(number: impl Into<Binding<T>>) -> Slider<T> {
    Slider {
        number: number.into(),
        rule: Rule::new(0., 1.),
        page: None,
        commit: None,
    }
}
impl<T: Number> Slider<T> {
    /// The limits. A number outside of them shows at the end.
    pub fn range(mut self, least: T, most: T) -> Self {
        self.rule.set_range(least, most);
        self
    }
    /// The number is always some steps from the least one, and an arrow key moves it by one.
    /// Without it, a drag is continuous, and an arrow key moves by a hundredth of the range.
    pub fn step(mut self, step: T) -> Self {
        self.rule.set_step(step);
        self
    }
    /// How far Page Up and Page Down go. Without it, this is a tenth of the range, or a step if that
    /// is more.
    pub fn page_step(mut self, step: T) -> Self {
        self.page = Some(step.to_f64());
        self
    }
    /// Gets each number of a drag instead of the value, and can refuse it.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, T, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.number = self.number.on_propose(ui, f);
        self
    }
    /// Runs once at the end of a drag, and after a key.
    pub fn on_commit<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, T, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.commit = Some(ui.listener(f));
        self
    }
}
impl<T: Number> Slider<T> {
    fn now(&self) -> f64 {
        self.rule.limit(self.number.get().to_f64())
    }
    /// The place of the number, from 0 to 1.
    fn fraction(&self) -> f32 {
        let room = self.rule.most - self.rule.least;
        match room > 0. {
            true => ((self.now() - self.rule.least) / room) as f32,
            false => 0.,
        }
    }
    fn propose(&self, number: f64) {
        self.number
            .propose(T::from_f64(self.rule.snap::<T>(number)));
    }
    fn commit(&self) {
        if let Some(commit) = &self.commit {
            self.number.commit(commit);
        }
    }
    /// How far an arrow key and a page key go.
    fn steps(&self) -> [f64; 2] {
        let room = self.rule.most - self.rule.least;
        let mut step = self.rule.step.unwrap_or(room / 100.);
        if !T::HAS_DECIMALS {
            step = step.max(1.);
        }
        [step, self.page.unwrap_or((room / 10.).max(step))]
    }
}
/// A drag that goes on.
#[derive(Clone, Copy, PartialEq)]
struct Held<T> {
    before: T,
    /// From the pointer to the middle of the thumb.
    grip: f32,
}
struct Scope<T: 'static> {
    set: Slider<T>,
    held: Value<Option<Held<T>>>,
}
impl<T: Number> Scope<T> {
    /// Moves the thumb to a place in an element of this width.
    fn move_to(&self, x: f32, width: f32) {
        let rule = &self.set.rule;
        let share = f64::from((x - THUMB / 2.) / (width - THUMB).max(1.)).clamp(0., 1.);
        self.set
            .propose(rule.least + share * (rule.most - rule.least));
    }
}
impl<V: 'static, T: Number> Control<V> for Slider<T> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let held = ui.keep("held", Value::default);
        ui.control(Scope { set: self, held }, |this, ui| {
            let rule = this.set.rule;
            let html = ui.is_dom();
            let range = [rule.least as f32, rule.most as f32];
            let root = ui
                .stack()
                .width(200.)
                .height(theme::CONTROL_HEIGHT)
                .radius(theme::RADIUS)
                .focusable(true)
                .accessibility_role(Role::Slider)
                .bind_accessibility_number(
                    |this| this.set.now() as f32,
                    range,
                    this.set.steps()[0] as f32,
                )
                .on_accessibility_change(move |this, number, _| {
                    this.set.propose(f64::from(number));
                    if !html {
                        this.set.commit();
                    }
                });
            #[cfg(all(target_arch = "wasm32", feature = "dom"))]
            if html {
                root.on_dom_change(|this, _| this.set.commit()).show(|_| {});
                return;
            }
            listen(root).show(|ui| {
                ui.block()
                    .fill_width()
                    .height(RAIL)
                    .radius(RAIL / 2.)
                    .align_self(Align::Start, Align::Center)
                    .background(theme::BORDER);
                // The row is narrower by the thumb, which is the way that the thumb has.
                ui.row()
                    .fill_width()
                    .margin_right(THUMB)
                    .align_self(Align::Start, Align::Center)
                    .align(Align::Center)
                    .show(|ui| {
                        ui.block()
                            .bind_width_fraction(|this| this.set.fraction())
                            .height(RAIL)
                            .radius(RAIL / 2.)
                            // A disabled background in this color would be too faint on the rail.
                            .border(RAIL / 2.)
                            .border_color(theme::ACCENT);
                        ui.block()
                            .width(THUMB)
                            .height(THUMB)
                            .radius(THUMB / 2.)
                            .background(theme::ACCENT_TEXT)
                            .bind_border(|this| if this.held.get().is_some() { 4. } else { 2. })
                            .border_color(theme::ACCENT);
                    });
            });
        });
    }
}
fn listen<'a, 'b, T: Number>(
    root: Element<'a, Ui<'b, Scope<T>>, kinds::Stack>,
) -> Element<'a, Ui<'b, Scope<T>>, kinds::Stack> {
    root.on_pointer_down(|this, e, cx| {
        let Some([_, _, width, _]) = cx.element_rect() else {
            return;
        };
        if e.button != Some(PointerButton::Primary) {
            return;
        }
        let middle = THUMB / 2. + this.set.fraction() * (width - THUMB);
        let grip = Some(middle - e.local[0]).filter(|by| by.abs() <= THUMB / 2.);
        this.held.set(Some(Held {
            before: this.set.number.get(),
            grip: grip.unwrap_or(0.),
        }));
        cx.capture_pointer();
        // A press at the thumb changes nothing before it moves.
        if grip.is_none() {
            this.move_to(e.local[0], width);
        }
    })
    .on_pointer_move(|this, e, cx| {
        if let (Some(held), Some(_), Some([_, _, width, _])) =
            (this.held.get(), e.drag, cx.element_rect())
        {
            this.move_to(e.local[0] + held.grip, width);
        }
    })
    .on_pointer_up(|this, e, _| {
        if e.button == Some(PointerButton::Primary)
            && let Some(held) = this.held.take()
        {
            if e.is_cancelled {
                this.set.number.propose(held.before);
            } else {
                this.set.commit();
            }
        }
    })
    .on_key(|this, e, cx| {
        let m = e.modifiers;
        if m.control || m.meta || m.alt {
            return;
        }
        if let Some(held) = this.held.get() {
            if e.key == Key::Escape {
                this.held.set(None);
                this.set.number.propose(held.before);
                cx.prevent_default();
            }
            return;
        }
        let (now, [step, page]) = (this.set.now(), this.set.steps());
        let next = match e.key {
            Key::Left | Key::Down => now - step,
            Key::Right | Key::Up => now + step,
            Key::PageDown => now - page,
            Key::PageUp => now + page,
            Key::Home => this.set.rule.least,
            Key::End => this.set.rule.most,
            _ => return,
        };
        this.set.propose(next);
        this.set.commit();
        cx.prevent_default();
    })
}
