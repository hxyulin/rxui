//! One of several options, which are in a popup.
use crate::{
    Align, Binding, Color, Control, ElementRef, Icon, Key, KeyEvent, Listener, Role, Task, Ui,
    Value, theme,
};
use std::time::Duration;

/// How long typed letters belong to one search.
const SEARCH: Duration = Duration::from_secs(1);

/// One of several options in a popup, from [`select`].
pub struct Select<T: 'static> {
    chosen: Binding<T>,
    options: Vec<Choice<T>>,
    placeholder: String,
}
struct Choice<T> {
    value: T,
    label: String,
    is_disabled: bool,
}
/// Shows the chosen option, and all of them in a popup. For many options, use a
/// [`combobox`](super::combobox).
///
/// Up, Down, Enter and Space open the popup. Letters search for an option, also while it is closed.
/// It is as wide as its text, so in a column it usually gets a width.
pub fn select<T: Clone + PartialEq + 'static>(chosen: impl Into<Binding<T>>) -> Select<T> {
    Select {
        chosen: chosen.into(),
        options: Vec::new(),
        placeholder: String::new(),
    }
}
impl<T: Clone + PartialEq + 'static> Select<T> {
    /// Adds an option.
    pub fn option(mut self, value: T, label: impl Into<String>) -> Self {
        self.options.push(Choice {
            value,
            label: label.into(),
            is_disabled: false,
        });
        self
    }
    /// The user cannot choose the option with this value, which is one of those before.
    pub fn disable(mut self, value: T) -> Self {
        for option in self.options.iter_mut().filter(|o| o.value == value) {
            option.is_disabled = true;
        }
        self
    }
    /// What it shows if the value is none of the options. It is also the name for assistive
    /// technology, unless there is another one with `accessibility_label`.
    pub fn placeholder(mut self, text: &str) -> Self {
        text.clone_into(&mut self.placeholder);
        self
    }
    /// Gets the choice instead of the value, and can refuse it.
    pub fn on_propose(mut self, f: Listener<T>) -> Self {
        self.chosen = self.chosen.on_propose(f);
        self
    }
}
/// What a select remembers.
#[derive(Clone, Default)]
struct SelectState {
    open: Value<bool>,
    lit: Value<Option<usize>>,
    typed: Value<String>,
    /// Ends the search.
    forget: Value<Option<Task>>,
}
struct Scope<T: 'static> {
    set: Select<T>,
    state: SelectState,
    rows: Vec<ElementRef>,
}
impl<T: Clone + PartialEq + 'static> Scope<T> {
    fn chosen(&self) -> Option<usize> {
        let options = &self.set.options;
        self.set
            .chosen
            .with(|now| options.iter().position(|o| o.value == *now))
    }
    /// The options that can be chosen.
    fn usable(&self) -> impl DoubleEndedIterator<Item = usize> {
        let options = self.set.options.iter().enumerate();
        options.filter(|o| !o.1.is_disabled).map(|o| o.0)
    }
    fn open(&self) {
        let chosen = self
            .chosen()
            .filter(|at| !self.set.options[*at].is_disabled);
        self.state.lit.set(chosen.or_else(|| self.usable().next()));
        self.state.open.set(true);
    }
    fn choose(&self, at: usize) {
        self.state.open.set(false);
        self.set.chosen.propose(self.set.options[at].value.clone());
    }
    /// The next option that starts with the typed letters. The same letter again and again goes
    /// through all options that start with it.
    fn find(&self, c: char, from: Option<usize>) -> Option<usize> {
        let mut typed = self.state.typed.get();
        typed.extend(c.to_lowercase());
        let search = |typed: &str, is_next: bool| {
            let count = self.set.options.len();
            let from = from.map_or(0, |at| at + usize::from(is_next));
            (from..from + count).map(|at| at % count).find(|at| {
                let option = &self.set.options[*at];
                !option.is_disabled && option.label.to_lowercase().starts_with(typed)
            })
        };
        let mut found = search(&typed, typed.chars().count() == 1);
        if found.is_none() {
            // The letter starts a new search. So the same one goes on to the next option.
            typed = c.to_lowercase().collect();
            found = search(&typed, true);
        }
        self.state.typed.set(typed);
        found
    }
    /// Returns the option to show, or none if the key means nothing here.
    fn key(&self, e: &KeyEvent) -> Option<usize> {
        let is_searching = self.state.typed.with(|typed| !typed.is_empty());
        if !self.state.open.get() {
            return match e.key {
                Key::Up | Key::Down => {
                    self.open();
                    self.state.lit.get()
                }
                Key::Char(c) if c != ' ' || is_searching => {
                    let next = self.find(c, self.chosen())?;
                    self.choose(next);
                    Some(next)
                }
                // Enter and Space press the trigger.
                _ => None,
            };
        }
        let lit = self.state.lit.get();
        let next = match (e.key, lit) {
            (Key::Down, Some(lit)) => self.usable().find(|at| *at > lit).or(Some(lit)),
            (Key::Up, Some(lit)) => self.usable().rfind(|at| *at < lit).or(Some(lit)),
            (Key::Down | Key::Home | Key::PageUp, _) => self.usable().next(),
            (Key::Up | Key::End | Key::PageDown, _) => self.usable().next_back(),
            (Key::Char(c), _) if c != ' ' || is_searching => self.find(c, lit),
            (Key::Enter | Key::Char(' '), Some(lit)) if !e.is_repeat => {
                self.choose(lit);
                return Some(lit);
            }
            _ => return None,
        }?;
        self.state.lit.set(Some(next));
        Some(next)
    }
}
impl<V: 'static, T: Clone + PartialEq + 'static> Control<V> for Select<T> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let scope = Scope {
            state: ui.keep("state", SelectState::default),
            rows: self.options.iter().map(|_| ElementRef::new()).collect(),
            set: self,
        };
        ui.control(scope, |this, ui| {
            let mut trigger = ui.row();
            if !this.set.placeholder.is_empty() {
                trigger = trigger.accessibility_label(&this.set.placeholder);
            }
            trigger
                .control_height()
                .padding_left(theme::INPUT_PADDING)
                .padding_right(8.)
                .gap(8.)
                .align(Align::Center)
                .background(theme::CONTROL)
                .hover_background(theme::CONTROL_HOVER)
                .border(1.)
                .border_color(theme::BORDER)
                .radius(theme::RADIUS)
                .pressable()
                .accessibility_role(Role::ComboBox)
                .bind_accessibility_value(|this, out| {
                    out.push(this.chosen().map_or("", |i| &this.set.options[i].label))
                })
                .on_click(|this, _| match this.state.open.get() {
                    true => this.state.open.set(false),
                    false => this.open(),
                })
                .on_focus(|this, inside, _| {
                    if !inside {
                        this.state.open.set(false);
                    }
                })
                .on_key(|this, e, cx| {
                    let m = e.modifiers;
                    if m.control || m.meta || m.alt {
                        return;
                    }
                    if let Some(row) = this.key(e) {
                        if this.state.open.get() {
                            cx.reveal(&this.rows[row]);
                        }
                        cx.prevent_default();
                    }
                    if let Key::Char(_) = e.key {
                        let end = cx.after(SEARCH, |this, _| this.state.typed.set(String::new()));
                        this.state.forget.update(|task| *task = Some(end));
                    }
                })
                .show(|ui| {
                    ui.text(|this, out| {
                        let label = this.chosen().map(|i| &this.set.options[i].label);
                        out.push(label.unwrap_or(&this.set.placeholder))
                    })
                    .bind_color(|this| match this.chosen() {
                        Some(_) => theme::TEXT,
                        None => theme::TEXT_MUTED,
                    })
                    .fill_width();
                    ui.icon(Icon::CHEVRON_DOWN)
                        .size(12.)
                        .color(theme::TEXT_MUTED);
                });
            ui.popup(&this.state.open, |this, ui| {
                ui.scroll()
                    .max_height(260.)
                    .padding(4.)
                    .background(theme::RAISED)
                    .border(1.)
                    .border_color(theme::RAISED_BORDER)
                    .shadow(theme::POPOVER_SHADOW)
                    .radius(theme::RADIUS_LARGE)
                    .show(|ui| {
                        for at in 0..this.set.options.len() {
                            option(ui, this, at);
                        }
                    });
            })
            .distance(4.)
            .match_width()
            .accessibility_role(Role::ListBox);
        });
    }
}
fn option<T: Clone + PartialEq>(ui: &mut Ui<'_, Scope<T>>, this: &Scope<T>, at: usize) {
    let option = &this.set.options[at];
    ui.row()
        .key(at)
        .reference(&this.rows[at])
        .height(theme::ROW_HEIGHT)
        .padding_x(theme::ROW_PADDING)
        .gap(6.)
        .align(Align::Center)
        .radius(theme::RADIUS_SMALL)
        .disabled(option.is_disabled)
        .bind_background(move |this| match this.state.lit.get() == Some(at) {
            true => theme::ROW_HOVER,
            false => Color::NONE,
        })
        .on_hover(move |this, inside, _| {
            if inside && !this.set.options[at].is_disabled {
                this.state.lit.set(Some(at));
            }
        })
        .on_click(move |this, _| this.choose(at))
        .accessibility_role(Role::Option)
        .accessibility_label(&option.label)
        .bind_accessibility_selected(move |this| this.chosen() == Some(at))
        .bind_accessibility_active(move |this| this.state.lit.get() == Some(at))
        .show(|ui| {
            ui.icon(Icon::CHECK).size(12.).bind_color(move |this| {
                match this.chosen() == Some(at) {
                    true => theme::TEXT,
                    false => Color::NONE,
                }
            });
            ui.label(&option.label);
        });
}
