//! Keys and the element that gets them.
use crate::{
    access::Role,
    app,
    input::{Data, EventState, Named, On, Reach},
    list::RowId,
    menu,
    refs::{Request, take_requests},
    style::Look,
    tree::{Kind, NONE, Tree, flag},
    window::Window,
};
use std::{cell::Cell, fmt};

/// A key without the text that it writes, which comes with [`Window::text_committed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the names say it")]
#[non_exhaustive]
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
    /// F1 is 1.
    F(u8),
    /// The key that opens a context menu.
    Menu,
    /// Any other key.
    Other,
}
thread_local! {
    /// Keys that are held on the keyboard, whichever window gets them.
    static HELD: Cell<Modifiers> = const { Cell::new(Modifiers {
        shift: false,
        control: false,
        alt: false,
        meta: false,
    }) };
}
/// Keys that are held during the current event.
pub(crate) fn held_modifiers() -> Modifiers {
    HELD.get()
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
#[cfg(all(target_arch = "wasm32", any(feature = "web", feature = "dom")))]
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
#[non_exhaustive]
pub struct KeyEvent {
    /// The key.
    pub key: Key,
    /// Keys that are held with it.
    pub modifiers: Modifiers,
    /// The key is held, and this is not the first event.
    pub is_repeat: bool,
}
/// The place of a key, with the name that it has on a US keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the names say it")]
#[non_exhaustive]
pub enum KeyCode {
    /// A letter in upper case, or a digit of the main block.
    Char(char),
    /// F1 is 1.
    F(u8),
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
#[non_exhaustive]
pub struct RawKeyEvent {
    /// The place of the key.
    pub code: KeyCode,
    /// It went down.
    pub is_pressed: bool,
    /// The key is held, and this is not the first event.
    pub is_repeat: bool,
}
impl RawKeyEvent {
    /// A key goes down, for a host or a test. Its fields can be changed.
    pub fn press(code: KeyCode) -> Self {
        Self {
            code,
            is_pressed: true,
            is_repeat: false,
        }
    }
    /// A key goes up, like [`Self::press`].
    pub fn release(code: KeyCode) -> Self {
        Self {
            is_pressed: false,
            ..Self::press(code)
        }
    }
}
impl Key {
    /// The key while the one for shortcuts is held. See [`Modifiers::command`].
    pub fn with_command(self) -> KeyEvent {
        KeyEvent::from(self).with_command()
    }
    /// The key while Shift is held.
    pub fn with_shift(self) -> KeyEvent {
        KeyEvent::from(self).with_shift()
    }
    /// The key while Alt is held, or Option on a Mac.
    pub fn with_alt(self) -> KeyEvent {
        KeyEvent::from(self).with_alt()
    }
}
impl KeyEvent {
    /// The same with the key for shortcuts. See [`Modifiers::command`].
    pub fn with_command(mut self) -> Self {
        match has_mac_keys() {
            true => self.modifiers.meta = true,
            false => self.modifiers.control = true,
        }
        self
    }
    /// The same with Shift.
    pub fn with_shift(mut self) -> Self {
        self.modifiers.shift = true;
        self
    }
    /// The same with Alt, or Option on a Mac.
    pub fn with_alt(mut self) -> Self {
        self.modifiers.alt = true;
        self
    }
    /// Whether it is the same key with the same modifiers.
    pub(crate) fn is_same(self, other: Self) -> bool {
        (self.key, self.modifiers) == (other.key, other.modifiers)
    }
    /// Whether the key writes a character into an input.
    fn is_text(&self) -> bool {
        let m = self.modifiers;
        // Option writes special characters on a Mac.
        let is_alt = m.alt && !has_mac_keys();
        matches!(self.key, Key::Char(_)) && !m.control && !m.meta && !is_alt
    }
}
/// The text for a menu: "⇧⌘S" on a Mac, and "Ctrl+Shift+S" elsewhere.
impl fmt::Display for KeyEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mac = has_mac_keys();
        let m = self.modifiers;
        for (is_held, on_mac, name) in [
            (m.control, "⌃", "Ctrl+"),
            (m.alt, "⌥", "Alt+"),
            (m.shift, "⇧", "Shift+"),
            (m.meta, "⌘", "Super+"),
        ] {
            if is_held {
                f.write_str(if mac { on_mac } else { name })?;
            }
        }
        let (on_mac, name) = match self.key {
            Key::Char(' ') => ("Space", "Space"),
            Key::Char(c) => return c.to_uppercase().try_for_each(|c| write!(f, "{c}")),
            Key::F(n) => return write!(f, "F{n}"),
            Key::Enter => ("↩", "Enter"),
            Key::Escape => ("⎋", "Esc"),
            Key::Tab => ("⇥", "Tab"),
            Key::Backspace => ("⌫", "Backspace"),
            Key::Delete => ("⌦", "Delete"),
            Key::Left => ("←", "Left"),
            Key::Right => ("→", "Right"),
            Key::Up => ("↑", "Up"),
            Key::Down => ("↓", "Down"),
            Key::Home => ("↖", "Home"),
            Key::End => ("↘", "End"),
            Key::PageUp => ("⇞", "Page Up"),
            Key::PageDown => ("⇟", "Page Down"),
            Key::Menu => ("Menu", "Menu"),
            Key::Other => ("?", "?"),
        };
        f.write_str(if mac { on_mac } else { name })
    }
}
impl From<Key> for KeyEvent {
    fn from(key: Key) -> Self {
        Self {
            key,
            modifiers: Modifiers::default(),
            is_repeat: false,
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
        self.gets_focus_border(e)
            || self.has_links(e) && self.style(e).look.focusable & Look::TAKES_FOCUS == 0
    }
    /// Whether an element shows the focus with its border. A text with links shows it at them.
    pub(crate) fn gets_focus_border(&self, e: u32) -> bool {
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
    fn is_tab_stop(&self, e: u32) -> bool {
        self.is_focusable(e) && self.style(e).look.focusable & Look::NO_TAB == 0
    }
    fn roving_group(&self, e: u32) -> Option<u32> {
        if !self.is_pressable(e) || self.style(e).look.focusable & Look::NO_TAB != 0 {
            return None;
        }
        let parent = self.parent(e);
        (parent != NONE && self.style(parent).look.focusable & Look::ROVING != 0).then_some(parent)
    }
    /// Use the same traversal as Tab so a conditional part or a keyed list of buttons works too.
    fn group_button(&self, group: u32, from: u32, back: bool) -> Option<u32> {
        let mut e = from;
        loop {
            e = if back {
                self.before(e, group)
            } else {
                self.after(e, group)
            };
            if e != group && self.is_pressable(e) && self.parent(e) == group && self.is_tab_stop(e)
            {
                return Some(e);
            }
            if e == from {
                return None;
            }
        }
    }
    fn group_stop(&self, group: u32) -> Option<u32> {
        if let Some(&(e, birth)) = self.roving.get(&group)
            && self.is_live(e, birth)
            && self.roving_group(e) == Some(group)
            && self.is_tab_stop(e)
        {
            return Some(e);
        }
        self.group_button(group, group, false)
    }
    /// The next element that can get the focus, in the order of the tree. At the end of `root`, it
    /// starts again if `wraps` is set.
    pub(crate) fn next_focus(&self, from: u32, root: u32, back: bool, wraps: bool) -> Option<u32> {
        let mut e = from;
        // When entering backwards, find the first enabled button only once.
        let mut current = (NONE, None);
        loop {
            e = match back {
                false => self.after(e, root),
                true => self.before(e, root),
            };
            if e == root && !wraps {
                return None;
            }
            if self.is_tab_stop(e) {
                let Some(group) = self.roving_group(e) else {
                    return Some(e);
                };
                if current.0 != group {
                    current = (group, self.group_stop(group));
                }
                if current.1 == Some(e) {
                    return Some(e);
                }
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
        if let Some(link) = self.focused_link {
            rect = self.link_rect(e, link).unwrap_or(rect);
        }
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
        self.reveal_rect(e, rect) || moved
    }
    /// Scrolls the areas around an element until a part of it is visible.
    pub(crate) fn reveal_rect(&mut self, e: u32, mut rect: [f32; 4]) -> bool {
        let mut moved = false;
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
    /// The input or the target that gets text. It is another one after the input was replaced.
    #[cfg(any(
        all(
            any(target_os = "macos", target_os = "linux", windows),
            feature = "native"
        ),
        all(target_arch = "wasm32", feature = "web"),
        feature = "devtools"
    ))]
    pub(crate) fn focused_input(&self) -> Option<Named> {
        let e = self.focused()?;
        if self.tree.input(e).is_none() {
            return self.focused_target();
        }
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
        if let Some(e) = e {
            if !self.enter_overlay(e) {
                return;
            }
            self.drop_waiting_focus();
        }
        self.tree.focused_link = None;
        // A text tells which of its links has the focus.
        for (e, birth) in self.focus.first().into_iter().chain(new.first()) {
            if self.tree.is_live(*e, *birth) && self.tree.has_links(*e) {
                self.tree.note(*e);
            }
        }
        self.tree.note_focus(self.id, new.first().copied());
        self.focus_tooltip(&new, by_key);
        self.note_commands();
        let old = std::mem::replace(&mut self.focus, new.clone());
        if let Some(&old) = old.first() {
            self.tree.set_flag(old, flag::FOCUS, false);
            if self.tree.is_live(old.0, old.1) {
                self.focus_input(old.0, false);
            }
        }
        if let Some(&new) = new.first() {
            if let Some(group) = self.tree.roving_group(new.0) {
                self.tree.roving.insert(group, new);
            }
            self.focus_input(new.0, true);
            if by_key || self.tree.input(new.0).is_some() {
                self.tree.set_flag(new, flag::FOCUS, true);
            }
        }
        for &(e, birth) in old.first().into_iter().chain(new.first()) {
            let has_choice = self
                .tree
                .area(e)
                .is_some_and(|a| a.spec.selection.is_some());
            if has_choice && self.tree.is_live(e, birth) {
                self.show_choice_again(e);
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
            let back = back.or_else(|| self.focus_before_overlay());
            let back = back.and_then(|path| self.focus_target(&path));
            self.set_focus(back, false);
            // After Escape, the user goes on with keys and has to see where.
            if let Some(&back) = self.focus.first().filter(|_| self.used_key) {
                self.tree.set_flag(back, flag::FOCUS, true);
            }
        }
        if !self.tree.popups.is_empty() {
            self.keep_focus_in_dialog();
        }
    }
    fn move_in_group(&mut self, event: KeyEvent) -> bool {
        if event.modifiers != Modifiers::default()
            || !matches!(
                event.key,
                Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End
            )
        {
            return false;
        }
        let Some(e) = self.focused() else {
            return false;
        };
        let Some(group) = self.tree.roving_group(e) else {
            return false;
        };
        let row = self.tree.heads[group as usize].kind == Kind::Row;
        let from = match event.key {
            Key::Home | Key::End => group,
            Key::Left | Key::Right if row => e,
            Key::Up | Key::Down if !row => e,
            _ => return false,
        };
        let back = matches!(event.key, Key::Left | Key::Up | Key::End);
        let Some(next) = self.tree.group_button(group, from, back) else {
            return false;
        };
        self.set_focus(Some(next), true);
        true
    }
    fn move_focus(&mut self, back: bool) -> bool {
        if self.move_to_link(back) {
            return true;
        }
        let next = (self.tree).next_stop(self.focused(), back, !self.tab_leaves);
        if next.is_some() || self.tab_leaves {
            self.set_focus(next, next.is_some());
            if back && let Some(e) = next {
                self.focus_link(e, self.tree.links_of(e).last().copied());
            }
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
        let next = self.tree.next_stop(None, back, false);
        if let Some(e) = next {
            self.set_focus(next, true);
            if back {
                self.focus_link(e, self.tree.links_of(e).last().copied());
            }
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
                    Request::FinishCut(input) => self.finish_cut(input),
                    Request::Blur => self.set_focus(None, false),
                    Request::Borrow((e, birth)) if self.tree.is_live(e, birth) => {
                        self.borrow_focus((e, birth));
                    }
                    Request::Borrow(_) => {}
                    Request::Return => self.return_focus(),
                    Request::Reveal(e, row) => self.reveals.push((e, row)),
                    Request::Role(role) => {
                        self.leave_menu();
                        self.choose_role(role);
                    }
                    Request::Command(id) => {
                        if self.call_command(id, true).is_none() {
                            log::debug!("no element around the focus handles the command");
                        }
                    }
                }
            }
        }
        log::warn!("listeners for the focus move it again and again");
    }
    /// Gives the focus back from a popup to what had it before.
    fn leave_menu(&mut self) {
        let popup = self.focused().and_then(|e| self.tree.popup_around(e));
        let popup = self.tree.popups.iter().find(|p| Some(p.element) == popup);
        if let Some(before) = popup.map(|p| p.before.clone()) {
            let before = self.focus_target(&before);
            self.set_focus(before, false);
        }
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
        self.outermost_path()
    }
    /// The outermost element of the view, and the root. A menu bar at the top of the view only
    /// counts if there is nothing else, because the application's own elements are beside it.
    pub(crate) fn outermost_path(&self) -> Vec<Named> {
        let tree = &self.tree;
        let first = tree.first_child(tree.root);
        if first == NONE {
            return Vec::new();
        }
        let mut e = first;
        while e != NONE && self.role(e) == Role::MenuBar {
            e = tree.next_child(e, tree.root);
        }
        tree.path(if e == NONE { first } else { e })
    }
    /// A key went down or up. The caller does this before [`Self::key_pressed`], and leaves that
    /// out if this returns true.
    ///
    /// The elements that got the press of a key get all its events until the release, wherever the
    /// focus is then.
    pub fn raw_key(&mut self, event: RawKeyEvent) -> bool {
        let held = self.raw_held.iter().rposition(|held| held.0 == event.code);
        let path = match held {
            Some(at) if !event.is_pressed => self.raw_held.remove(at).1,
            Some(at) if event.is_repeat => self.raw_held[at].1.clone(),
            _ => {
                let path = self.key_path();
                self.enabled(&path).to_vec()
            }
        };
        if event.is_pressed && !event.is_repeat {
            self.raw_held.push((event.code, path.clone()));
        }
        let state = match event.is_pressed {
            true => EventState::new(Data::RawKey(event)),
            false => EventState::ending(Data::RawKey(event)),
        };
        self.dispatch(&path, On::RawKey, &state);
        if state.prevented.get() {
            self.alt.is_used();
        }
        self.follow_alt(event);
        state.prevented.get()
    }
    /// A key was pressed. The order is:
    ///
    /// 1. `on_key_capture`, from the outermost element inwards.
    /// 2. `on_key` of the element with the focus.
    /// 3. What the key means to a button, its roving group, an input or a list with a selection
    ///    that has the focus. If it means something, the key ends here.
    /// 4. `on_key` of the elements around it, from the inside outwards.
    /// 5. Copying selected text of labels, Up and Down in an input, Tab, Escape for popups and
    ///    dialogs, Enter for the default button of a dialog, and the key for a context menu.
    /// 6. The shortcuts for closing and quitting, if the window has them, see
    ///    [`Self::set_shortcuts`], those of the menus, see [`crate::Cx::set_menus`], and the keys of a
    ///    menu bar in the window, see [`crate::Element::on_menu_key`].
    /// 7. Page Up, Page Down, Home, End and the arrow keys scroll the closest area around the
    ///    focus that can move.
    ///
    /// `cx.prevent_default()` ends this after the current step.
    ///
    /// Returns whether something used the key. If not, and if the key writes a text, the caller
    /// passes that to [`Self::text_committed`]. While an input method composes, the caller does
    /// not pass the keys that the input method uses.
    pub fn key_pressed(&mut self, event: impl Into<KeyEvent>) -> bool {
        let event = event.into();
        #[cfg(feature = "devtools")]
        if self.tool_key(event) {
            return true;
        }
        self.dismiss_tooltip();
        self.make_active();
        self.used_key = true;
        self.set_modifiers(event.modifiers);
        if event.key == Key::Escape && self.cancel_drag() {
            return true;
        }
        let path = self.key_path();
        let state = EventState::new(Data::Key(event));
        let focused = self.focused().filter(|e| !self.tree.is_disabled(*e));
        if self.target_composes() {
            // The key belongs to the input method.
            self.dispatch_part(&path, On::Key, &state, Reach::Capture);
            self.run_requests();
            return true;
        }
        self.dispatch_part(&path, On::Key, &state, Reach::Focused);
        if !state.prevented.get() {
            if let Some(e) = focused {
                if self.control_key(e, &path, event) {
                    self.run_requests();
                    return true;
                }
                if event.is_text()
                    && (self.tree.input(e).is_some() || self.focused_target().is_some())
                {
                    self.run_requests();
                    // The caller gives the text to it.
                    return false;
                }
            }
            // A button can become disabled while it still has focus. Its peers stay reachable.
            if self.move_in_group(event) {
                self.run_requests();
                return true;
            }
            self.dispatch_part(&path, On::Key, &state, Reach::Around);
            // A dialog keeps the keys.
            let reaches_root = path.last().is_none_or(|e| e.0 == self.tree.root);
            if reaches_root
                && !state.stopped.get()
                && !state.prevented.get()
                && self.outer_command_key(event)
            {
                state.prevented.set(true);
            }
        }
        self.run_requests();
        if state.prevented.get() {
            return true;
        }
        let KeyEvent { key, modifiers, .. } = event;
        let is_used = match key {
            Key::Up | Key::Down => self.input_key(event, true) || self.area_key(event),
            Key::Escape => self.close_popup(),
            Key::Tab if !modifiers.command() && !modifiers.alt => self.move_focus(modifiers.shift),
            Key::Enter if modifiers == Modifiers::default() => {
                self.press_default_button(event.is_repeat)
            }
            Key::Char('c') if modifiers == key.with_command().modifiers => {
                self.copy_text() || self.shortcut_pressed(event)
            }
            Key::Char('a') if modifiers == key.with_command().modifiers => {
                self.select_all_text() || self.shortcut_pressed(event)
            }
            Key::Menu => self.open_context_menu(&path, None),
            Key::F(10) if modifiers == Key::F(10).with_shift().modifiers => {
                self.open_context_menu(&path, None)
            }
            _ => self.shortcut_pressed(event) || self.menu_bar_key(event) || self.area_key(event),
        };
        #[cfg(feature = "devtools")]
        let is_used = is_used || self.focus_peer(event);
        #[cfg(debug_assertions)]
        if !is_used {
            self.check_command_key(event);
        }
        is_used
    }
    /// Uses a key that no element wanted.
    fn shortcut_pressed(&mut self, event: KeyEvent) -> bool {
        // A held key does it once, and nothing else gets it.
        let first = KeyEvent {
            is_repeat: false,
            ..event
        };
        let is = |key: char| self.has_shortcuts && first == Key::Char(key).with_command();
        // A dialog hides the application's Close Tab command. Its shortcut
        // must not fall through to closing the entire window.
        if is('w') && self.front_dialog().is_some() {
            return true;
        }
        if is('w') || is('q') {
            if !event.is_repeat {
                match is('w') {
                    true => self.handle().request_close(),
                    false => app::request(app::Request::AskToQuit),
                }
            }
            return true;
        }
        let item = menu::find(|item| {
            let is_same = |key: KeyEvent| key.is_same(first);
            !item.is_disabled.now() && item.shortcut().is_some_and(is_same)
        });
        // An element that handles the command already had the key.
        item.is_some_and(|item| event.is_repeat || self.run_item(&item))
    }
    /// Whether Enter clicks a pressable element too. It does not change what a form contains, so
    /// that it can press the default button from there.
    fn uses_enter(&self, e: u32) -> bool {
        !matches!(
            self.role(e),
            Role::CheckBox | Role::Switch | Role::RadioButton
        )
    }
    /// Whether Enter goes to the default button of the dialog although a button has the focus,
    /// because only a press gave it the focus. Then it shows no focus either.
    fn leaves_enter(&self, e: u32) -> bool {
        !self.tree.has(e, flag::FOCUS) && self.default_button().is_some()
    }
    /// Lets the control with the focus use a key. Returns whether it did.
    fn control_key(&mut self, e: u32, path: &[Named], event: KeyEvent) -> bool {
        let is_plain = event.modifiers == Modifiers::default();
        if is_plain
            && event.key == Key::Enter
            && let Some(link) = self.tree.link_in(e)
        {
            if !event.is_repeat {
                self.open_link(e, link);
            }
            return true;
        }
        let on = match (self.tree.heads[e as usize].kind, event.key) {
            (_, key @ (Key::Enter | Key::Char(' ')))
                if is_plain
                    && self.tree.is_pressable(e)
                    && (key != Key::Enter || self.uses_enter(e) && !self.leaves_enter(e)) =>
            {
                On::Click
            }
            (Kind::Input, Key::Enter) if self.submits(e, event.modifiers) => On::Submit,
            (Kind::Input, _) => return self.input_key(event, false),
            (Kind::List, _) => return self.choice_key(e, event),
            _ => return false,
        };
        // A held key must not accept what its first press opened.
        if !event.is_repeat {
            let path = if on == On::Submit { &path[..1] } else { path };
            self.dispatch(path, on, &EventState::new(Data::None));
        }
        true
    }
    /// Tells which keys are held, without a key event. A press with Shift then selects.
    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
        if HELD.replace(modifiers) != modifiers {
            // A drop can mean something else now.
            self.aim_again();
        }
    }
    /// Whether Enter submits an input now.
    fn submits(&self, e: u32, held: Modifiers) -> bool {
        let area = self.tree.input(e).and_then(|input| input.spec.area);
        let is_plain = held == Modifiers::default();
        let is_command = held == Key::Enter.with_command().modifiers;
        let fits = match area {
            Some(area) => is_command || is_plain && area.submits_with_enter,
            None => is_plain,
        };
        if !fits {
            return false;
        }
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
            if self.tree.style(e).look.focusable & Look::KEEPS_FOCUS != 0 {
                return;
            }
            // Of a text, only its links take the focus.
            let is_beside_link = self.tree.style(e).look.focusable & Look::TAKES_FOCUS == 0
                && self.tree.has_links(e)
                && self.link_below().is_none();
            if self.tree.is_focusable(e) && !is_beside_link {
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
