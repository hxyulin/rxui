//! A number that the user writes.
use super::number::{Number, Rule};
use crate::{
    Align, Binding, Color, Control, Cx, Icon, Key, KeyEvent, Listener, Listens, PointerButton,
    Task, Text, Ui, Value, theme,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// A held button starts to repeat after this time, and goes on in these steps.
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT: Duration = Duration::from_millis(60);
/// Page Up and Page Down go this many steps.
const PAGE: f64 = 10.;
/// Width of the two buttons.
const BUTTONS: f32 = 20.;

/// A number that the user writes, from [`number_field`].
pub struct NumberField<T: 'static> {
    number: Binding<T>,
    rule: Rule,
    label: Option<Text>,
    commit: Option<Listener<T>>,
}
/// Shows a number as a text input with two small buttons.
///
/// What the user writes is a draft. Enter or leaving the field turns it into the number, within the
/// range. A draft that is no number is dropped, and so is one after Escape. Up and Down move by a
/// step, and Page Up and Page Down by ten.
///
/// The control is 120 pixels wide without a width. A label before it names it for assistive
/// technology, see also [`Self::label`](NumberField::label) and [`field`](super::field).
///
/// ```
/// use rxui::{controls::*, *};
///
/// struct Page {
///     size: Value<u32>,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.label("Font size");
///         ui.add(number_field(&self.size).range(6, 72)).width(120.);
///     }
/// }
/// ```
pub fn number_field<T: Number>(number: impl Into<Binding<T>>) -> NumberField<T> {
    NumberField {
        number: number.into(),
        rule: Rule::new(f64::MIN, f64::MAX),
        label: None,
        commit: None,
    }
}
impl<T: Number> NumberField<T> {
    /// The limits. Without them, all numbers of the type are possible.
    pub fn range(mut self, least: T, most: T) -> Self {
        self.rule.set_range(least, most);
        self
    }
    /// How far a key or a button goes, 1 by default. The user can still write numbers between two steps.
    pub fn step(mut self, step: T) -> Self {
        self.rule.set_step(step);
        self
    }
    /// Sets a fixed number of decimal places, up to nine. An explicit step defaults to
    /// the precision of the step and the range limits. Without either setting, floating-point
    /// values keep their fractions. Integers always use zero decimal places.
    pub fn decimals(mut self, count: usize) -> Self {
        self.rule.decimals = Some(count);
        self
    }
    /// The name for assistive technology, if no label is before the control.
    pub fn label(mut self, text: impl Into<Text>) -> Self {
        self.label = Some(text.into());
        self
    }
    /// Gets the number instead of the value, and can refuse it.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, T, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.number = self.number.on_propose(ui, f);
        self
    }
    /// Runs after a draft became the number, after a key, and once at the end of a held button.
    pub fn on_commit<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, T, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.commit = Some(ui.listener(f));
        self
    }
}
#[derive(Clone, Default)]
struct FieldState {
    /// What the user writes.
    draft: Value<Option<String>>,
    /// The next step of a held button.
    repeat: Rc<RefCell<Option<Task>>>,
}
struct Scope<T: 'static> {
    set: NumberField<T>,
    state: FieldState,
}
impl<T: Number> Scope<T> {
    fn commit(&self) {
        if let Some(commit) = &self.set.commit {
            self.set.number.commit(commit);
        }
    }
    fn parse(&self, text: &str) -> Option<f64> {
        let number = text.trim().parse().ok().filter(|n: &f64| n.is_finite())?;
        Some(self.set.rule.round::<T>(number))
    }
    fn take_draft(&self) -> Option<String> {
        let draft = self.state.draft.get();
        if draft.is_some() {
            self.state.draft.set(None);
        }
        draft
    }
    /// Makes the draft the number, if there is one.
    fn write(&self) {
        let new = self.take_draft().and_then(|text| self.parse(&text));
        if let Some(new) = new.map(T::from_f64)
            && new != self.set.number.get()
        {
            self.set.number.propose(new);
            self.commit();
        }
    }
    /// Moves the number, or what the user is writing, by some steps.
    fn step(&self, steps: f64) {
        let from = self.take_draft().and_then(|text| self.parse(&text));
        let from = from.unwrap_or_else(|| self.set.number.get().to_f64());
        let rule = &self.set.rule;
        let new = rule.round::<T>(from + steps * rule.step.unwrap_or(1.));
        self.set.number.propose(T::from_f64(new));
    }
    fn hold(&self, by: f64, time: Duration, cx: &mut Cx<'_, Self>) {
        let next = cx.after(time, move |this, cx| {
            this.step(by);
            this.hold(by, REPEAT, cx);
        });
        self.state.repeat.replace(Some(next));
    }
    fn let_go(&self) {
        if self.state.repeat.take().is_some() {
            self.commit();
        }
    }
    /// Returns whether the key means something here.
    fn key(&self, e: &KeyEvent) -> bool {
        let m = e.modifiers;
        if m.control || m.meta || m.alt || m.shift {
            return false;
        }
        let by = match e.key {
            Key::Up => 1.,
            Key::Down => -1.,
            Key::PageUp => PAGE,
            Key::PageDown => -PAGE,
            // Without a draft, these two are for the dialog around the field.
            Key::Enter if self.state.draft.with(Option::is_some) => {
                self.write();
                return true;
            }
            Key::Escape => return self.take_draft().is_some(),
            _ => return false,
        };
        self.step(by);
        self.commit();
        true
    }
}
impl<V: 'static, T: Number> Control<V> for NumberField<T> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let state = ui.keep("state", FieldState::default);
        ui.control(Scope { set: self, state }, |this, ui| {
            let rule = this.set.rule;
            ui.stack()
                .width(120.)
                .height(theme::CONTROL_HEIGHT)
                .radius(theme::RADIUS)
                .background(theme::INPUT)
                .border(1.)
                .border_color(theme::INPUT_BORDER)
                .show(|ui| {
                    let input = ui
                        .text_input_with(|this, out| match &this.state.draft.get() {
                            Some(draft) => out.push(draft),
                            None => {
                                let rule = &this.set.rule;
                                let now = this.set.number.get();
                                match rule.decimals::<T>() {
                                    Some(digits) => out.number(now.to_f64() + 0., digits),
                                    None if now.to_f64() == 0. => out.push("0"),
                                    None => write!(out, "{now}"),
                                }
                            }
                        })
                        .on_propose(|this, text, _| this.state.draft.set(Some(text)))
                        .fill()
                        .padding_right(BUTTONS)
                        .tabular()
                        .background(Color::NONE)
                        .border(0.)
                        .bind_accessibility_number(
                            |this| this.set.number.get().to_f64() as f32,
                            [rule.least as f32, rule.most as f32],
                            rule.step.unwrap_or(1.) as f32,
                        )
                        .on_accessibility_change(|this, number, _| {
                            this.take_draft();
                            let new = this.set.rule.round::<T>(f64::from(number));
                            this.set.number.propose(T::from_f64(new));
                            this.commit();
                        })
                        .on_focus(|this, inside, _| {
                            if !inside {
                                this.write();
                            }
                        })
                        .on_key(|this, e, cx| {
                            if this.key(e) {
                                cx.prevent_default();
                            }
                        });
                    if let Some(label) = &this.set.label {
                        input.accessibility_label(label);
                    }
                    // The keys and assistive technology have other ways, so these are only for the
                    // pointer.
                    ui.column()
                        .width(BUTTONS)
                        .fill_height()
                        .padding(2.)
                        .align_self(Align::End, Align::Start)
                        .accessibility_hidden(true)
                        .show(|ui| {
                            for (icon, by) in [(Icon::CHEVRON_UP, 1.), (Icon::CHEVRON_DOWN, -1.)] {
                                button(ui, icon, by);
                            }
                        });
                });
        });
    }
}
fn button<T: Number>(ui: &mut Ui<'_, Scope<T>>, icon: Icon, by: f64) {
    ui.stack()
        .key(by as i32)
        .fill()
        .radius(theme::RADIUS_SMALL)
        .hover_background(theme::CONTROL_HOVER)
        .pressed_background(theme::CONTROL_PRESSED)
        .on_pointer_down(move |this, e, cx| {
            // The focus stays where it is, and a draft goes on.
            cx.prevent_default();
            if e.button == Some(PointerButton::Primary) {
                cx.capture_pointer();
                this.step(by);
                this.hold(by, REPEAT_AFTER, cx);
            }
        })
        .on_pointer_up(|this, _, _| this.let_go())
        .show(|ui| {
            ui.icon(icon)
                .size(10.)
                .color(theme::TEXT_MUTED)
                .align_self(Align::Center, Align::Center);
        });
}
