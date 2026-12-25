//! Keys and the element that gets them.
use crate::{
    access::Role,
    input::{Data, EventState, Named, On, Reach},
    list::RowId,
    refs::{Request, take_requests},
    style::Look,
    tree::{Kind, NONE, Tree, flag},
    window::Window,
};

/// A key without the text that it writes, which comes with [`Window::text_committed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the names say it")]
pub enum Key {
    /// The character that the key has without modifiers, in lower case.
    Char(char),
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// Any other key.
    Other,
}
/// Keys that are held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the names say it")]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    /// Option on a Mac.
    pub alt: bool,
    /// Command on a Mac.
    pub meta: bool,
}
/// Whether keys have the meaning that they have on a Mac.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const fn has_mac_keys() -> bool {
    cfg!(target_os = "macos")
}
#[cfg(target_arch = "wasm32")]
static HAS_MAC_KEYS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether keys have the meaning that they have on a Mac. Only the browser knows it.
#[cfg(target_arch = "wasm32")]
pub(crate) fn has_mac_keys() -> bool {
    HAS_MAC_KEYS.load(std::sync::atomic::Ordering::Relaxed)
}
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub(crate) fn set_mac_keys(has: bool) {
    HAS_MAC_KEYS.store(has, std::sync::atomic::Ordering::Relaxed);
}
impl Modifiers {
    /// Whether the key for shortcuts is held: Command on a Mac, and Control elsewhere.
    pub fn command(self) -> bool {
        if has_mac_keys() {
            self.meta
        } else {
            self.control
        }
    }
    /// Whether the caret moves by words: with Option on a Mac, and with Control elsewhere.
    pub fn word(self) -> bool {
        if has_mac_keys() {
            self.alt
        } else {
            self.control
        }
    }
}
/// A key was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// The key.
    pub key: Key,
    /// Keys that are held with it.
    pub modifiers: Modifiers,
    /// The key is held, and this is not the first event.
    pub repeat: bool,
}
/// The place of a key, with the name that it has on a US keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the names say it")]
#[non_exhaustive]
pub enum KeyCode {
    /// A letter in upper case, or a digit of the main block.
    Char(char),
    /// F1 is 1.
    Function(u8),
    Backquote,
    Enter,
    Escape,
    Tab,
    Space,
    ShiftLeft,
    ShiftRight,
    ControlLeft,
    ControlRight,
    AltLeft,
    AltRight,
    Left,
    Right,
    Up,
    Down,
    /// Any other key.
    Other,
}
/// A key went down or up. See [`crate::Element::on_raw_key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawKeyEvent {
    /// The place of the key.
    pub code: KeyCode,
    /// It went down.
    pub pressed: bool,
    /// The key is held, and this is not the first event.
    pub repeat: bool,
}
impl Key {
    /// The key while the one for shortcuts is held. See [`Modifiers::command`].
    pub fn with_command(self) -> KeyEvent {
        let modifiers = Modifiers {
            meta: has_mac_keys(),
            control: !has_mac_keys(),
            ..Modifiers::default()
        };
        KeyEvent {
            modifiers,
            ..self.into()
        }
    }
    /// The key while Shift is held.
    pub fn with_shift(self) -> KeyEvent {
        let modifiers = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        KeyEvent {
            modifiers,
            ..self.into()
        }
    }
}
impl KeyEvent {
    /// Whether the key writes a character into an input.
    fn is_text(&self) -> bool {
        let m = self.modifiers;
        // Option writes special characters on a Mac.
        let is_alt = m.alt && !has_mac_keys();
        matches!(self.key, Key::Char(_)) && !m.control && !m.meta && !is_alt
    }
}
impl From<Key> for KeyEvent {
    fn from(key: Key) -> Self {
        Self {
            key,
            modifiers: Modifiers::default(),
            repeat: false,
        }
    }
}

impl Tree {
    /// Whether the user can give the focus to an element now.
    pub(crate) fn is_focusable(&self, e: u32) -> bool {
        self.takes_focus(e) && !self.is_disabled(e)
    }
    /// Whether an element can get the focus while it is not disabled.
    pub(crate) fn takes_focus(&self, e: u32) -> bool {
        match self.style(e).look.focusable & Look::TAKES_FOCUS {
            0 => matches!(self.heads[e as usize].kind, Kind::Button | Kind::Input),
            1 => true,
            _ => false,
        }
    }
    /// Whether Space clicks an element, and a click that it uses ends there. See also
    /// [`Window::uses_enter`].
    pub(crate) fn is_pressable(&self, e: u32) -> bool {
        self.heads[e as usize].kind == Kind::Button
            || self.style(e).look.focusable & Look::PRESSABLE != 0
    }
    /// The next element that can get the focus, in the order of the tree. At the end of `root`, it
    /// starts again if `wraps` is set.
    fn next_focus(&self, from: u32, root: u32, back: bool, wraps: bool) -> Option<u32> {
        let mut e = from;
        loop {
            e = match back {
                false => self.after(e, root),
                true => self.before(e, root),
            };
            if e == root && !wraps {
                return None;
            }
            if self.is_focusable(e) {
                return Some(e);
            }
            if e == from {
                return None;
            }
        }
    }
    pub(crate) fn after(&self, mut e: u32, root: u32) -> u32 {
        let first = self.links[e as usize].first;
        if first != NONE {
            return first;
        }
        while e != root {
            let link = &self.links[e as usize];
            if link.next != NONE {
                return link.next;
            }
            e = link.parent;
        }
        root
    }
    fn before(&self, e: u32, root: u32) -> u32 {
        let mut last = match (e == root, self.links[e as usize].previous) {
            (true, _) => root,
            (_, NONE) => return self.links[e as usize].parent,
            (_, previous) => previous,
        };
        while self.links[last as usize].last != NONE {
            last = self.links[last as usize].last;
        }
        last
    }
    /// Scrolls the areas around an element, or around a row of a virtual list, until it is
    /// visible. Returns whether anything moved.
    fn reveal(&mut self, e: u32, row: Option<RowId>) -> bool {
        let g = self.geometry[e as usize];
        let mut rect = [0., 0., g.size[0], g.size[1]];
        let mut moved = false;
        if let Some(row) = row {
            let place = self.each(e).and_then(|each| {
                let first = each.row_at(self.one_height(e), self.offset(e)[1]);
                self.row_place(e, each.rows.position(row, first)?)
            });
            let Some([top, height]) = place else {
                return false;
            };
            let (old, view) = (self.offset(e)[1], f64::from(self.view_of(e)[1]));
            // The start wins if the row is larger than the list.
            let to = old.max(top + height - view).min(top);
            moved |= self.scroll_by(e, [0., to - old]);
            rect = [0., (top - self.offset(e)[1]) as f32, 0., height as f32];
        }
        let mut child = e;
        loop {
            let place = self.geometry[child as usize].place;
            (rect[0], rect[1]) = (rect[0] + place[0], rect[1] + place[1]);
            child = self.links[child as usize].parent;
            if child == NONE {
                return moved;
            }
            if self.heads[child as usize].kind.scrolls() {
                moved |= self.reveal_in(child, &mut rect);
            }
        }
    }
    /// Scrolls one area. Afterwards `rect` is relative to the area instead of its content.
    fn reveal_in(&mut self, area: u32, rect: &mut [f32; 4]) -> bool {
        let size = self.view_of(area);
        let old = self.extra(area).map_or([0.; 2], |x| x.scroll);
        let by = [0, 1].map(|a| {
            let end = rect[a] + rect[a + 2] - size[a];
            // The start wins if the element is larger than the area.
            f64::from(old[a].max(end).min(rect[a]) - old[a])
        });
        let moved = self.scroll_by(area, by);
        let now = self.extra(area).map_or([0.; 2], |x| x.scroll);
        (rect[0], rect[1]) = (rect[0] - now[0], rect[1] - now[1]);
        moved
    }
}

impl Window {
    /// The element that gets keys.
    pub(crate) fn focused(&self) -> Option<u32> {
        let &(e, birth) = self.focus.first()?;
        self.tree.is_live(e, birth).then_some(e)
    }
    /// The input that gets text. It is another one after the input was replaced.
    #[cfg(any(feature = "window", all(target_arch = "wasm32", feature = "web")))]
    pub(crate) fn focused_input(&self) -> Option<Named> {
        let e = self.focused()?;
        self.tree.input(e)?;
        (!self.tree.is_disabled(e)).then(|| self.focus[0])
    }
    /// Gives the focus to an element or to none, and tells all elements that contain only the
    /// old or only the new one.
    pub(crate) fn set_focus(&mut self, e: Option<u32>, by_key: bool) {
        let new = e.map_or_else(Vec::new, |e| self.tree.path(e));
        if let Some(&named) = new.first()
            && by_key
        {
            self.reveals.push((named, None));
        }
        if new == self.focus {
            return;
        }
        if e.is_some() {
            self.drop_waiting_focus();
        }
        self.tree.note_focus(self.id, new.first().copied());
        let old = std::mem::replace(&mut self.focus, new.clone());
        if let Some(&old) = old.first() {
            self.tree.set_flag(old, flag::FOCUS, false);
            if self.tree.is_live(old.0, old.1) {
                self.focus_input(old.0, false);
            }
        }
        if let Some(&new) = new.first() {
            self.focus_input(new.0, true);
            if by_key || self.tree.input(new.0).is_some() {
                self.tree.set_flag(new, flag::FOCUS, true);
            }
        }
        self.tell_difference(&old, &new, On::Focus);
    }
    /// Takes the focus from an element that is gone. After a popup closed, the focus goes back. An
    /// open dialog always has it.
    #[inline]
    pub(crate) fn check_focus(&mut self) {
        // Each frame asks a few times, mostly without a reason.
        let tree = &self.tree;
        let nothing = !tree.rehomed && tree.focus_back.is_none() && tree.popups.is_empty();
        if !nothing || !self.focus.is_empty() {
            self.check_focus_now();
        }
    }
    #[inline(never)]
    fn check_focus_now(&mut self) {
        self.settle_moves();
        let back = self.tree.focus_back.take();
        if !self.focus.is_empty() && self.focused().is_none() {
            let back = back.and_then(|path| self.focus_target(&path));
            self.set_focus(back, false);
        }
        if !self.tree.popups.is_empty() {
            self.keep_focus_in_dialog();
        }
    }
    fn move_focus(&mut self, back: bool) -> bool {
        let from = self.focused().unwrap_or(self.tree.root);
        // In a popup, it stays there.
        let root = self.tree.popup_around(from).unwrap_or(self.tree.root);
        let wraps = !self.tab_leaves || root != self.tree.root;
        let next = self.tree.next_focus(from, root, back, wraps);
        if next.is_some() || !wraps {
            self.set_focus(next, next.is_some());
        }
        next.is_some()
    }
    /// Whether Tab leaves the window after the last element, and Shift+Tab before the first. The
    /// window then has no focus, and [`Self::key_pressed`] returns false. A page needs this.
    /// Otherwise, Tab starts again at the other end. In a popup, it always does.
    pub fn set_tab_leaves(&mut self, leaves: bool) {
        self.tab_leaves = leaves;
    }
    /// Tab came from outside to the first element, or with `back` to the last one. Returns
    /// whether there is one.
    pub fn focus_from_outside(&mut self, back: bool) -> bool {
        let root = self.tree.root;
        let next = self.tree.next_focus(root, root, back, false);
        if next.is_some() {
            self.set_focus(next, true);
        }
        next.is_some()
    }
    /// Does what listeners asked for with [`crate::Cx`].
    pub(crate) fn run_requests(&mut self) {
        // A listener for the focus can ask for the focus again.
        for _ in 0..8 {
            let requests = take_requests(self.id);
            if requests.is_empty() {
                return;
            }
            for request in requests {
                match request {
                    Request::Focus((e, birth)) if self.tree.is_live(e, birth) => {
                        if !self.focus_later(e) {
                            self.set_focus(Some(e), true);
                        }
                    }
                    Request::Focus(_) => {}
                    Request::Blur => self.set_focus(None, false),
                    Request::Reveal(e, row) => self.reveals.push((e, row)),
                }
            }
        }
        log::warn!("listeners for the focus move it again and again");
    }
    /// Scrolls to what should be visible. It needs a finished layout. Returns whether anything
    /// moved.
    pub(crate) fn run_reveals(&mut self) -> bool {
        let mut moved = false;
        for (named, row) in std::mem::take(&mut self.reveals) {
            let moves = self.tree.is_live(named.0, named.1) && self.tree.reveal(named.0, row);
            moved |= moves;
            // Heights that are measured on the way can move it out again.
            let is_measured = |e| {
                self.tree
                    .each(e)
                    .is_some_and(|each| each.rows.is_measured())
            };
            if moves
                && (is_measured(named.0)
                    || self.tree.path(named.0).iter().any(|p| is_measured(p.0)))
            {
                self.reveals.push((named, row));
            }
        }
        moved
    }
    /// The elements that get keys: from the one with the focus to the root. Without a focus, it is
    /// the outermost element of the view, so that shortcuts work before anything has the focus.
    pub(crate) fn key_path(&mut self) -> Vec<Named> {
        self.check_focus();
        if !self.focus.is_empty() {
            return self.focus.clone();
        }
        let first = self.tree.first_child(self.tree.root);
        if first == NONE {
            return Vec::new();
        }
        self.tree.path(first)
    }
    /// A key went down or up. The caller does this before [`Self::key_pressed`], and leaves that
    /// out if this returns true.
    ///
    /// The elements that got the press of a key get all its events until the release, wherever the
    /// focus is then.
    pub fn raw_key(&mut self, event: RawKeyEvent) -> bool {
        let held = self.raw_held.iter().rposition(|held| held.0 == event.code);
        let path = match held {
            Some(at) if !event.pressed => self.raw_held.remove(at).1,
            Some(at) if event.repeat => self.raw_held[at].1.clone(),
            _ => {
                let path = self.key_path();
                self.enabled(&path).to_vec()
            }
        };
        if event.pressed && !event.repeat {
            self.raw_held.push((event.code, path.clone()));
        }
        let state = match event.pressed {
            true => EventState::new(Data::RawKey(event)),
            false => EventState::ending(Data::RawKey(event)),
        };
        self.dispatch(&path, On::RawKey, &state);
        state.prevented.get()
    }
    /// A key was pressed. The order is:
    ///
    /// 1. `on_key_capture`, from the outermost element inwards.
    /// 2. `on_key` of the element with the focus.
    /// 3. What the key means to a button, an input or a list with a selection that has the focus. If it means something, the
    ///    key ends here.
    /// 4. `on_key` of the elements around it, from the inside outwards.
    /// 5. Up and Down in an input, Tab, Escape for popups and dialogs, and Enter for the default
    ///    button of a dialog. Page Up, Page Down, Home, End and the arrow keys scroll the closest
    ///    area around the focus that can move.
    ///
    /// `cx.prevent_default()` ends this after the current step.
    ///
    /// Returns whether something used the key. If not, and if the key writes a text, the caller
    /// passes that to [`Self::text_committed`]. While an input method composes, the caller does
    /// not pass the keys that the input method uses.
    pub fn key_pressed(&mut self, event: impl Into<KeyEvent>) -> bool {
        let event = event.into();
        let path = self.key_path();
        let state = EventState::new(Data::Key(event));
        let focused = self.focused().filter(|e| !self.tree.is_disabled(*e));
        self.dispatch_part(&path, On::Key, &state, Reach::Focused);
        if !state.prevented.get() {
            if let Some(e) = focused {
                if self.control_key(e, &path, event) {
                    self.run_requests();
                    return true;
                }
                if event.is_text() && self.tree.input(e).is_some() {
                    self.run_requests();
                    // The caller gives the text to the input.
                    return false;
                }
            }
            self.dispatch_part(&path, On::Key, &state, Reach::Around);
        }
        self.run_requests();
        if state.prevented.get() {
            return true;
        }
        let KeyEvent { key, modifiers, .. } = event;
        match key {
            Key::Up | Key::Down => self.input_key(event, true) || self.area_key(event),
            Key::Escape => self.close_popup(),
            Key::Tab if !modifiers.command() && !modifiers.alt => self.move_focus(modifiers.shift),
            Key::Enter if modifiers == Modifiers::default() => {
                self.press_default_button(event.repeat)
            }
            _ => self.area_key(event),
        }
    }
    /// Whether Enter clicks a pressable element too. It does not change what a form contains, so
    /// that it can press the default button from there.
    fn uses_enter(&self, e: u32) -> bool {
        !matches!(
            self.role(e),
            Role::CheckBox | Role::Switch | Role::RadioButton
        )
    }
    /// Lets the control with the focus use a key. Returns whether it did.
    fn control_key(&mut self, e: u32, path: &[Named], event: KeyEvent) -> bool {
        let is_plain = event.modifiers == Modifiers::default();
        let on = match (self.tree.heads[e as usize].kind, event.key) {
            (_, key @ (Key::Enter | Key::Char(' ')))
                if is_plain
                    && self.tree.is_pressable(e)
                    && (key != Key::Enter || self.uses_enter(e)) =>
            {
                On::Click
            }
            (Kind::Input, Key::Enter) if is_plain && self.submits(e) => On::Submit,
            (Kind::Input, _) => return self.input_key(event, false),
            (Kind::List, _) => return self.choice_key(e, event),
            _ => return false,
        };
        // A held key must not accept what its first press opened.
        if !event.repeat {
            let path = if on == On::Submit { &path[..1] } else { path };
            self.dispatch(path, on, &EventState::new(Data::None));
        }
        true
    }
    /// Whether an input wants Enter now.
    fn submits(&self, e: u32) -> bool {
        let listens = |x: &crate::tree::Extra| x.listeners.iter().any(|l| l.on == On::Submit);
        self.tree.extra(e).is_some_and(listens)
            && self
                .tree
                .input(e)
                .is_some_and(|input| !input.is_composing())
    }
    /// Gives the focus to the closest element of a path that can have it. A press in a popup
    /// takes it only if something there can have it.
    pub(crate) fn focus_by_pointer(&mut self, path: &[Named]) {
        let mut target = None;
        for &(e, birth) in path {
            if !self.tree.is_live(e, birth) {
                continue;
            }
            if self.tree.is_focusable(e) {
                target = Some(e);
                break;
            }
            if self.tree.heads[e as usize].kind == Kind::Popup
                || self.tree.heads[e as usize].kind == Kind::Dialog
            {
                return;
            }
        }
        self.set_focus(target, false);
    }
}
