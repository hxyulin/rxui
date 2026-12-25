//! Three controls as a control library writes them: a checkbox, a select and a split. They use only
//! the public interface, and the page about controls explains them.
#![allow(dead_code, reason = "each example uses only some of them")]
use rxui_slice::{
    Align, Binding, Control, Cursor, ElementRef, Handler, Key, KeyEvent, Place, Role, Slot, Task,
    Ui, Value, scene::Paint,
};
use std::time::Duration;

const ACCENT: Paint = Paint::rgba(70, 120, 220, 255);
const BORDER: Paint = Paint::rgba(90, 96, 110, 255);
const INPUT: Paint = Paint::rgba(28, 30, 36, 255);
const PANEL: Paint = Paint::rgba(36, 39, 47, 255);
const LIT: Paint = Paint::rgba(52, 78, 128, 255);
const TEXT: Paint = Paint::rgba(230, 232, 238, 255);
const MUTED: Paint = Paint::rgba(150, 156, 170, 255);

/// A box with a mark and a text. See [`checkbox`].
pub struct Checkbox {
    on: Binding<bool>,
    label: String,
}
pub fn checkbox(on: impl Into<Binding<bool>>, label: &str) -> Checkbox {
    Checkbox {
        on: on.into(),
        label: label.to_owned(),
    }
}
impl Checkbox {
    pub fn on_change(mut self, f: Handler<bool>) -> Self {
        self.on.on_change(f);
        self
    }
}
impl<V: 'static> Control<V> for Checkbox {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            ui.row()
                .gap(8.)
                .align(Align::Center)
                .pressable()
                .on_click(|this, _| this.on.propose(!this.on.get()))
                .accessibility_role(Role::CheckBox)
                .accessibility_label(&this.label)
                .bind_accessibility_checked(|this| this.on.get())
                .show(|ui| {
                    ui.stack()
                        .width(16.)
                        .height(16.)
                        .border(1.)
                        .border_color(BORDER)
                        .radius(3.)
                        .accessibility_hidden(true)
                        .bind_background(|this| if this.on.get() { ACCENT } else { INPUT })
                        .show(|ui| {
                            // A color changes only this label. An opacity costs a little for each
                            // element with one in the window.
                            ui.label("✓")
                                .font_size(11.)
                                .align_self(Align::Center, Align::Center)
                                .bind_color(|this| if this.on.get() { TEXT } else { Paint::NONE });
                        });
                    ui.label(&this.label).color(TEXT);
                });
        });
    }
}

/// Shows one of several options, and all of them in a popup. See [`select`].
pub struct Select<T: 'static> {
    chosen: Binding<T>,
    options: Vec<(T, String)>,
    placeholder: String,
}
pub fn select<T: Clone + PartialEq + 'static>(chosen: impl Into<Binding<T>>) -> Select<T> {
    Select {
        chosen: chosen.into(),
        options: Vec::new(),
        placeholder: String::new(),
    }
}
impl<T: Clone + PartialEq + 'static> Select<T> {
    pub fn option(mut self, value: T, label: &str) -> Self {
        self.options.push((value, label.to_owned()));
        self
    }
    /// What it shows without a choice. It is also the name for assistive technology, unless the
    /// application sets another one with `accessibility_label`.
    pub fn placeholder(mut self, text: &str) -> Self {
        text.clone_into(&mut self.placeholder);
        self
    }
    pub fn on_change(mut self, f: Handler<T>) -> Self {
        self.chosen.on_change(f);
        self
    }
}
/// How long typed letters belong to one search.
const SEARCH: Duration = Duration::from_millis(800);
/// What a select remembers.
#[derive(Clone, Default)]
struct SelectState {
    open: Value<bool>,
    lit: Value<usize>,
    typed: Value<String>,
    /// Ends the search.
    forget: Value<Option<Task>>,
}
struct SelectScope<T: 'static> {
    set: Select<T>,
    state: SelectState,
    rows: Vec<ElementRef>,
}
impl<T: Clone + PartialEq + 'static> SelectScope<T> {
    fn chosen(&self) -> Option<usize> {
        self.set
            .chosen
            .with(|now| self.set.options.iter().position(|o| o.0 == *now))
    }
    fn open(&self) {
        self.state.lit.set(self.chosen().unwrap_or(0));
        self.state.open.set(true);
    }
    fn choose(&self, at: usize) {
        self.state.open.set(false);
        if let Some(option) = self.set.options.get(at) {
            self.set.chosen.propose(option.0.clone());
        }
    }
    /// The next option that starts with the typed letters. A single letter goes on from the last one.
    fn find(&self, c: char, from: usize) -> Option<usize> {
        self.state.typed.update(|typed| typed.push(c));
        let typed = self.state.typed.get();
        let count = self.set.options.len();
        let first = usize::from(typed.chars().count() == 1);
        (first..first + count)
            .map(|i| (from + i) % count)
            .find(|i| self.set.options[*i].1.to_lowercase().starts_with(&typed))
    }
    /// Returns the row to show, or none if the key means nothing here.
    fn key(&self, e: &KeyEvent) -> Option<usize> {
        let last = self.set.options.len().checked_sub(1)?;
        let is_searching = self.state.typed.with(|typed| !typed.is_empty());
        if !self.state.open.get() {
            return match e.key {
                Key::Up | Key::Down => {
                    self.open();
                    Some(self.state.lit.get())
                }
                Key::Char(c) if c != ' ' || is_searching => {
                    let next = self.find(c, self.chosen().unwrap_or(last))?;
                    self.choose(next);
                    Some(next)
                }
                // Enter and Space press the trigger.
                _ => None,
            };
        }
        let lit = self.state.lit.get();
        let next = match e.key {
            Key::Down => (lit + 1).min(last),
            Key::Up => lit.saturating_sub(1),
            Key::Home => 0,
            Key::End => last,
            Key::Char(c) if c != ' ' || is_searching => self.find(c, lit)?,
            Key::Enter | Key::Char(' ') if !e.repeat => {
                self.choose(lit);
                lit
            }
            _ => return None,
        };
        self.state.lit.set(next);
        Some(next)
    }
}
impl<V: 'static, T: Clone + PartialEq + 'static> Control<V> for Select<T> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let scope = SelectScope {
            state: ui.keep("state", SelectState::default),
            rows: self.options.iter().map(|_| ElementRef::new()).collect(),
            set: self,
        };
        ui.control(scope, |this, ui| {
            ui.row()
                .paddings([10., 4., 8., 4.])
                .gap(8.)
                .align(Align::Center)
                .background(INPUT)
                .border(1.)
                .border_color(BORDER)
                .radius(4.)
                .pressable()
                .accessibility_role(Role::ComboBox)
                .accessibility_label(&this.set.placeholder)
                .bind_accessibility_value(|this, out| {
                    out.push(this.chosen().map_or("", |i| &this.set.options[i].1))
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
                        let end = cx.after(SEARCH, |this, _| this.state.typed.set("".into()));
                        this.state.forget.update(|task| *task = Some(end));
                    }
                })
                .show(|ui| {
                    ui.text(|this, out| {
                        let label = this.chosen().map(|i| &this.set.options[i].1);
                        out.push(label.unwrap_or(&this.set.placeholder))
                    })
                    .bind_color(|this| if this.chosen().is_some() { TEXT } else { MUTED })
                    .fill_width();
                    ui.label("▾").color(MUTED);
                });
            let place = Place {
                gap: 4.,
                match_width: true,
                ..Place::default()
            };
            ui.popup(&this.state.open, place, |this, ui| {
                ui.scroll()
                    .max_height(240.)
                    .padding(4.)
                    .background(PANEL)
                    .border(1.)
                    .border_color(BORDER)
                    .radius(6.)
                    .show(|ui| {
                        for (i, (_, label)) in this.set.options.iter().enumerate() {
                            option(ui, i, label, &this.rows[i]);
                        }
                    });
            })
            .accessibility_role(Role::ListBox);
        });
    }
}
fn option<T: Clone + PartialEq>(
    ui: &mut Ui<'_, SelectScope<T>>,
    i: usize,
    label: &str,
    row: &ElementRef,
) {
    ui.row()
        .key(i)
        .reference(row)
        .paddings([6., 4., 8., 4.])
        .gap(6.)
        .radius(4.)
        .bind_background(move |this| match this.state.lit.get() == i {
            true => LIT,
            false => Paint::NONE,
        })
        .on_hover(move |this, inside, _| {
            if *inside {
                this.state.lit.set(i);
            }
        })
        .on_click(move |this, _| this.choose(i))
        .accessibility_role(Role::Option)
        .accessibility_label(label)
        .bind_accessibility_selected(move |this| this.chosen() == Some(i))
        .bind_accessibility_active(move |this| this.state.lit.get() == i)
        .show(|ui| {
            ui.label("✓").bind_color(move |this| {
                if this.chosen() == Some(i) {
                    TEXT
                } else {
                    Paint::NONE
                }
            });
            ui.label(label).color(TEXT);
        });
}

/// Where the bar of a split is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitPosition {
    /// The part of the first pane, from 0 to 1.
    Fraction(f32),
    /// The width of the first pane.
    Pixels(f32),
}
const BAR: f32 = 8.;
/// How far an arrow key moves the bar.
const KEY_STEP: f32 = 16.;
/// Two panes side by side. The bar changes the width of the first.
pub struct SplitRow {
    position: Binding<SplitPosition>,
    min: [f32; 2],
    label: String,
    commit: Option<Handler<SplitPosition>>,
    panes: [Slot; 2],
}
pub fn split_row(
    position: impl Into<Binding<SplitPosition>>,
    first: Slot,
    second: Slot,
) -> SplitRow {
    SplitRow {
        position: position.into(),
        min: [40.; 2],
        label: String::new(),
        commit: None,
        panes: [first, second],
    }
}
impl SplitRow {
    pub fn min(mut self, first: f32, second: f32) -> Self {
        self.min = [first, second];
        self
    }
    /// The name of the bar for assistive technology.
    pub fn label(mut self, text: &str) -> Self {
        text.clone_into(&mut self.label);
        self
    }
    pub fn on_change(mut self, f: Handler<SplitPosition>) -> Self {
        self.position.on_change(f);
        self
    }
    /// Runs once at the end of a drag, and after a key.
    pub fn on_commit(mut self, f: Handler<SplitPosition>) -> Self {
        self.commit = Some(f);
        self
    }
    fn first(&self, room: f32) -> f32 {
        let wanted = match self.position.get() {
            SplitPosition::Fraction(f) => room * f,
            SplitPosition::Pixels(p) => p,
        };
        wanted.min(room - self.min[1]).max(self.min[0]).round()
    }
    fn move_to(&self, first: f32, room: f32) {
        let first = first.min(room - self.min[1]).max(self.min[0]);
        self.position.propose(match self.position.get() {
            SplitPosition::Fraction(_) => SplitPosition::Fraction(first / room),
            SplitPosition::Pixels(_) => SplitPosition::Pixels(first),
        });
    }
    fn commit(&self) {
        if let Some(commit) = &self.commit {
            self.position.commit(commit);
        }
    }
}
struct SplitScope {
    set: SplitRow,
    /// The position when the bar was pressed, and the width then.
    held: Value<Option<(SplitPosition, f32)>>,
}
impl<V: 'static> Control<V> for SplitRow {
    fn show(self, ui: &mut Ui<'_, V>) {
        let held = ui.keep("held", Value::default);
        ui.control(SplitScope { set: self, held }, |_, ui| {
            ui.sized(|this, size, ui| {
                let room = (size[0] - BAR).max(0.);
                ui.row().fill_width().fill_height().clip().show(|ui| {
                    ui.stack()
                        .bind_width(move |this| this.set.first(room))
                        .fill_height()
                        .clip()
                        .show(|ui| ui.insert(&this.set.panes[0]));
                    bar(ui, &this.set, room);
                    ui.stack()
                        .fill_width()
                        .fill_height()
                        .clip()
                        .show(|ui| ui.insert(&this.set.panes[1]));
                });
            });
        });
    }
}
fn bar(ui: &mut Ui<'_, SplitScope>, set: &SplitRow, room: f32) {
    ui.stack()
        .key("bar")
        .width(BAR)
        .fill_height()
        .focusable(true)
        .cursor(Cursor::ColumnResize)
        .accessibility_role(Role::Splitter)
        .accessibility_label(&set.label)
        .bind_accessibility_number(
            move |this| this.set.first(room),
            [set.min[0], (room - set.min[1]).max(set.min[0])],
            KEY_STEP,
        )
        .on_accessibility_change(move |this, first, _| {
            this.set.move_to(first, room);
            this.set.commit();
        })
        .on_pointer_down(move |this, _, cx| {
            let at = (this.set.position.get(), this.set.first(room));
            this.held.set(Some(at));
            cx.capture_pointer();
        })
        .on_pointer_move(move |this, e, _| {
            if let (Some((_, first)), Some(drag)) = (this.held.get(), e.drag) {
                this.set.move_to(first + drag[0], room);
            }
        })
        .on_pointer_up(|this, _, _| {
            if this.held.get().is_some() {
                this.held.set(None);
                this.set.commit();
            }
        })
        .on_key(move |this, e, cx| {
            match (e.key, this.held.get()) {
                (Key::Escape, Some((before, _))) => {
                    this.held.set(None);
                    this.set.position.propose(before);
                }
                (Key::Left | Key::Right, None) => {
                    let by = if e.key == Key::Left {
                        -KEY_STEP
                    } else {
                        KEY_STEP
                    };
                    this.set.move_to(this.set.first(room) + by, room);
                    this.set.commit();
                }
                _ => return,
            }
            cx.prevent_default();
        })
        .show(|ui| {
            ui.block()
                .width(1.)
                .fill_height()
                .align_self(Align::Center, Align::Start)
                .bind_background(|this| match this.held.get().is_some() {
                    true => ACCENT,
                    false => BORDER,
                });
        });
}
