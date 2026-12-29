//! [`select`](super::select), [`radio`](super::radio), [`segmented`](super::segmented) and
//! [`tabs`](super::tabs) share the same options. The last three form a group with one Tab stop.
//!
//! The group has the focus, and not the options. So a new choice changes only colors. The active
//! option shows the border of the focus, and assistive technology hears of it as the active entry
//! of the group.
use crate::{
    Binding, Color, Element, ElementRef, Key, KeyEvent, Listener, Text, Ui, Value, kinds, theme,
};
use std::{cell::Cell, rc::Rc};

pub(super) struct Entry<T> {
    pub value: T,
    pub label: Text,
    pub is_disabled: bool,
}
/// The chosen option if it can take focus, or the first one that can.
pub(super) fn active<T>(all: &[Entry<T>], chosen: Option<usize>) -> Option<usize> {
    chosen
        .filter(|i| !all[*i].is_disabled)
        .or_else(|| all.iter().position(|e| !e.is_disabled))
}
/// Search outwards from the current option. Even with wrapping, never choose it again.
pub(super) fn beside<T>(all: &[Entry<T>], at: usize, is_back: bool, wraps: bool) -> Option<usize> {
    let mut before = 0..at;
    let mut after = at + 1..all.len();
    let enabled = |i: &usize| !all[*i].is_disabled;
    match (is_back, wraps) {
        (false, false) => after.find(enabled),
        (true, false) => before.rfind(enabled),
        (false, true) => after.chain(before).find(enabled),
        (true, true) => after.chain(before).rfind(enabled),
    }
}
/// Which keys move the choice.
#[derive(Clone, Copy)]
pub(super) struct Keys {
    pub up_and_down: bool,
    /// After the last option comes the first one. Otherwise the key goes on to what is around.
    pub wraps: bool,
}
/// What a group keeps.
#[derive(Clone, Default)]
pub(super) struct GroupState {
    /// A key was the last thing that the group got.
    shows_focus: Value<bool>,
    /// The pointer gives the focus after a press.
    is_pressed: Rc<Cell<bool>>,
    /// The group itself.
    element: ElementRef,
}
pub(super) struct Options<T: 'static> {
    pub chosen: Binding<T>,
    pub all: Vec<Entry<T>>,
    pub keys: Keys,
    pub close: Option<Listener<T>>,
    pub state: GroupState,
}
impl<T: Clone + PartialEq + 'static> Options<T> {
    pub fn new(chosen: Binding<T>, keys: Keys) -> Self {
        Self {
            chosen,
            all: Vec::new(),
            keys,
            close: None,
            state: GroupState::default(),
        }
    }
    pub fn add(&mut self, value: T, label: Text) {
        self.all.push(Entry {
            value,
            label,
            is_disabled: false,
        });
    }
    pub fn disable(&mut self, value: &T) {
        for entry in self.all.iter_mut().filter(|e| e.value == *value) {
            entry.is_disabled = true;
        }
    }
    pub fn is_chosen(&self, at: usize) -> bool {
        self.chosen.with(|now| *now == self.all[at].value)
    }
    /// The option that has the focus with the group.
    pub fn active(&self) -> Option<usize> {
        let chosen = self
            .chosen
            .with(|now| self.all.iter().position(|e| e.value == *now));
        active(&self.all, chosen)
    }
    pub fn choose(&self, at: usize) {
        self.chosen.propose(self.all[at].value.clone());
    }
    pub fn close(&self, at: usize) {
        if let Some(close) = &self.close {
            close.call(self.all[at].value.clone());
        }
    }
    /// Does what a key means. Returns whether it means something.
    fn key(&self, e: &KeyEvent) -> bool {
        let m = e.modifiers;
        let Some(active) = self.active() else {
            return false;
        };
        if m.control || m.meta || m.alt || m.shift {
            return false;
        }
        let next = match e.key {
            // Without a choice, the first key chooses the option that has the focus.
            Key::Char(' ') => (!e.is_repeat).then_some(active),
            Key::Up | Key::Down if !self.keys.up_and_down => return false,
            Key::Left | Key::Right | Key::Up | Key::Down if !self.is_chosen(active) => Some(active),
            Key::Left | Key::Up => beside(&self.all, active, true, self.keys.wraps),
            Key::Right | Key::Down => beside(&self.all, active, false, self.keys.wraps),
            Key::Home => (0..self.all.len()).find(|at| !self.all[*at].is_disabled),
            Key::End => (0..self.all.len()).rfind(|at| !self.all[*at].is_disabled),
            Key::Delete | Key::Backspace if self.close.is_some() && !e.is_repeat => {
                self.close(active);
                return true;
            }
            _ => return false,
        };
        match next {
            Some(next) => {
                self.choose(next);
                true
            }
            None => false,
        }
    }
    /// The border of an option.
    pub fn border(&self, at: usize, otherwise: Color) -> Color {
        match self.state.shows_focus.get() && self.active() == Some(at) {
            true => theme::FOCUS,
            false => otherwise,
        }
    }
}
/// Makes a container the Tab stop of its options.
pub(super) fn group<'a, 'b, T: Clone + PartialEq + 'static>(
    container: Element<'a, Ui<'b, Options<T>>, kinds::Line>,
    state: &GroupState,
) -> Element<'a, Ui<'b, Options<T>>, kinds::Line> {
    container
        .focusable(true)
        .focus_border_color(Color::NONE)
        .reference(&state.element)
        // So the active option in it counts for assistive technology.
        .accessibility_controls(&state.element)
        .on_pointer_down(|this, _, _| {
            this.state.is_pressed.set(true);
            this.state.shows_focus.set(false);
        })
        .on_focus(|this, inside, _| {
            let is_pressed = this.state.is_pressed.take();
            this.state.shows_focus.set(inside && !is_pressed);
        })
        .on_key(|this, e, cx| {
            if this.key(e) {
                this.state.shows_focus.set(true);
                cx.prevent_default();
            }
        })
}
