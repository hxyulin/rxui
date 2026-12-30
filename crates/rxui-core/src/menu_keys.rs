//! The keys of a menu bar in the window, and the focus that it borrows.
//!
//! Alt alone and F10 go to the bar, and Alt with a letter opens a menu. Browsers and macOS use these
//! keys themselves, so in a page the bar is reached with Tab.
use crate::{
    focus::{Key, KeyCode, KeyEvent, Modifiers, RawKeyEvent},
    input::{Data, EventState, Named, On},
    window::Window,
};

/// What a key means to a menu bar in the window. See [`crate::Element::on_menu_key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MenuKey {
    /// F10, or Alt was pressed and released without anything between. It goes to the bar, or back.
    Toggle,
    /// Alt went down or up. While it is down, the bar shows the letters of its menus.
    Hint(bool),
    /// A key with Alt that nothing else used, as [`Key::Char`] has it.
    Letter(char),
}

/// Whether Alt was pressed alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AltKey {
    is_down: bool,
    is_alone: bool,
}
impl AltKey {
    /// Follows a key. Only the left Alt counts, because the right one is often AltGr.
    fn follow(&mut self, event: RawKeyEvent) -> [Option<MenuKey>; 2] {
        if event.code != KeyCode::AltLeft {
            self.is_alone &= !event.is_pressed;
            return [None; 2];
        }
        if event.is_repeat || event.is_pressed == self.is_down {
            return [None; 2];
        }
        self.is_down = event.is_pressed;
        let was_alone = std::mem::replace(&mut self.is_alone, event.is_pressed);
        let is_tap = !event.is_pressed && was_alone;
        [
            Some(MenuKey::Hint(event.is_pressed)),
            is_tap.then_some(MenuKey::Toggle),
        ]
    }
    /// Something else happened while Alt is down, such as a press of the pointer.
    pub fn is_used(&mut self) {
        self.is_alone = false;
    }
}
/// The focus is in something that gives it back, such as a menu bar.
pub(crate) struct Borrowed {
    by: Named,
    before: Vec<Named>,
}

impl Window {
    /// Tells the menu bars. Returns whether one used the key.
    fn menu_key(&mut self, key: MenuKey) -> bool {
        // A dialog keeps the keys.
        if !matches!(key, MenuKey::Hint(_)) && self.front_dialog().is_some() {
            return false;
        }
        let event = EventState::new(Data::MenuKey(key));
        for e in self.tree.listening(On::MenuKey) {
            self.dispatch_to(e, On::MenuKey, &event);
            if event.prevented.get() {
                break;
            }
        }
        self.run_requests();
        event.prevented.get()
    }
    /// A raw key that no listener wanted.
    pub(crate) fn follow_alt(&mut self, event: RawKeyEvent) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        for key in self.alt.follow(event).into_iter().flatten() {
            self.menu_key(key);
        }
    }
    /// All keys count as released, but nobody released them.
    pub(crate) fn forget_alt(&mut self) {
        if std::mem::take(&mut self.alt).is_down {
            self.menu_key(MenuKey::Hint(false));
        }
    }
    /// A key that nothing else used.
    pub(crate) fn menu_bar_key(&mut self, event: KeyEvent) -> bool {
        let key = match event.key {
            Key::F(10) if event.modifiers == Modifiers::default() => MenuKey::Toggle,
            Key::Char(letter) if event.modifiers == event.key.with_alt().modifiers => {
                MenuKey::Letter(letter)
            }
            _ => return false,
        };
        !cfg!(target_arch = "wasm32") && !event.is_repeat && self.menu_key(key)
    }
    /// Gives the focus to an element for now, see [`crate::Cx::borrow_focus`].
    pub(crate) fn borrow_focus(&mut self, by: Named) {
        let before = self.focus_to_return();
        self.set_focus(Some(by.0), true);
        self.borrowed = (self.focus.first() == Some(&by)).then_some(Borrowed { by, before });
    }
    /// What gets the focus after something that opens now: what has it, or what lent it.
    pub(crate) fn focus_to_return(&self) -> Vec<Named> {
        match &self.borrowed {
            Some(borrowed) if self.focus.first() == Some(&borrowed.by) => borrowed.before.clone(),
            _ => self.focus.clone(),
        }
    }
    /// What lent the focus to the element that has it now.
    pub(crate) fn lent_focus(&self) -> &[Named] {
        let borrowed = self.borrowed.as_ref();
        let borrowed = borrowed.filter(|b| self.focus.first() == Some(&b.by));
        borrowed.map_or(&[], |b| &b.before)
    }
    /// Ends [`Self::borrow_focus`], if the element still has the focus.
    pub(crate) fn return_focus(&mut self) {
        let Some(borrowed) = self.borrowed.take() else {
            return;
        };
        if self.focus.first() == Some(&borrowed.by) {
            let before = self.focus_target(&borrowed.before);
            self.set_focus(before, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down(code: KeyCode) -> RawKeyEvent {
        RawKeyEvent::press(code)
    }
    fn up(code: KeyCode) -> RawKeyEvent {
        RawKeyEvent::release(code)
    }
    #[test]
    fn only_alt_alone_goes_to_the_menus() {
        let (alt, f) = (KeyCode::AltLeft, KeyCode::Char('F'));
        let mut key = AltKey::default();
        assert_eq!(key.follow(down(alt)), [Some(MenuKey::Hint(true)), None]);
        let mut held = down(alt);
        held.is_repeat = true;
        assert_eq!(key.follow(held), [None; 2]);
        assert_eq!(
            key.follow(up(alt)),
            [Some(MenuKey::Hint(false)), Some(MenuKey::Toggle)]
        );
        // With a letter.
        key.follow(down(alt));
        assert_eq!(key.follow(down(f)), [None; 2]);
        assert_eq!(key.follow(up(f)), [None; 2]);
        assert_eq!(key.follow(up(alt)), [Some(MenuKey::Hint(false)), None]);
        // The release of a key from before says nothing.
        key.follow(down(alt));
        key.follow(up(f));
        assert_eq!(key.follow(up(alt))[1], Some(MenuKey::Toggle));
        // With the pointer.
        key.follow(down(alt));
        key.is_used();
        assert_eq!(key.follow(up(alt))[1], None);
        // AltGr writes characters.
        assert_eq!(key.follow(down(KeyCode::AltRight)), [None; 2]);
        assert_eq!(key.follow(up(KeyCode::AltRight)), [None; 2]);
    }
}
