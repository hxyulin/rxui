//! What [`radio`](super::radio), [`segmented`](super::segmented) and [`tabs`](super::tabs) share:
//! options of which one is chosen, in a group that is one Tab stop.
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
        let can_use = |at: &usize| !self.all[*at].is_disabled;
        let chosen = self
            .chosen
            .with(|now| self.all.iter().position(|e| e.value == *now));
        chosen
            .filter(can_use)
            .or_else(|| (0..self.all.len()).find(can_use))
    }
    pub fn choose(&self, at: usize) {
        self.chosen.propose(self.all[at].value.clone());
    }
    pub fn close(&self, at: usize) {
        if let Some(close) = &self.close {
            close.call(self.all[at].value.clone());
        }
    }
    /// The next option from `at` that can be chosen.
    fn beside(&self, at: usize, is_back: bool) -> Option<usize> {
        let count = self.all.len();
        let mut places: Vec<_> = match is_back {
            false => (at + 1..count).collect(),
            true => (0..at).rev().collect(),
        };
        if self.keys.wraps {
            match is_back {
                false => places.extend(0..at),
                true => places.extend((at + 1..count).rev()),
            }
        }
        places.into_iter().find(|at| !self.all[*at].is_disabled)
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
            Key::Char(' ') => Some(active).filter(|_| !e.is_repeat),
            Key::Up | Key::Down if !self.keys.up_and_down => return false,
            Key::Left | Key::Right | Key::Up | Key::Down if !self.is_chosen(active) => Some(active),
            Key::Left | Key::Up => self.beside(active, true),
            Key::Right | Key::Down => self.beside(active, false),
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
