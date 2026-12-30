//! The menus of the application in a row, for systems without a menu bar of their own.
use super::menu::menu_of_bar;
use crate::{
    Align, Color, Control, Cx, ElementRef, Key, KeyEvent, Menu, MenuBar, MenuEntry, MenuKey, Role,
    ScrollAxes, ScrollBars, Ui, Value, WindowEvent, derive, theme,
};
use std::{cell::Cell, fmt::Write, rc::Rc};

/// The menus of the application, from [`menu_bar`].
#[derive(Debug)]
pub struct MenuBarRow {
    _private: (),
}
/// Shows the menus of [`Cx::set_menus`] in a row, usually at the top of a window. So an application
/// writes its menus once for all systems. On macOS, the menus of an application are at the top of the
/// screen, and this shows nothing.
///
/// F10, or Alt pressed alone, goes to the bar and back. Alt with a letter opens a menu, and the
/// letters have a line below while Alt is held. Each menu gets the first letter of its title that no
/// menu before it has. Left and Right move between the menus, and the other keys work as in a
/// [`menu`](super::menu()). A shortcut of the application comes before these letters.
///
/// The bar gives the focus back, so a command goes to the element that had it before. If nothing had
/// it, keys and commands go to the outermost element of the view. The bar does not count as that
/// element, so it can be inside the element with the handlers or directly before it. With something
/// else between them at the top of the view, such as a toolbar, put all of it into one element with
/// the handlers. The same applies to a bar inside a row with other things.
///
/// While a title of the bar has the focus, other keys and shortcuts go only to the bar and the elements
/// around it. So the shortcut of a command works only if one of those elements handles the command, or
/// if its menu item has a function of its own.
///
/// A browser needs Alt and F10 itself, so in a page the bar is reached with Tab.
///
/// ```
/// use rxui::{Key, Menu, MenuBar, MenuItem, TestUi, Ui, Value, View, controls::*};
///
/// #[derive(Default)]
/// struct Page {
///     log: Value<String>,
/// }
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.on_mount(|_, cx| {
///             let clear = MenuItem::new("Clear the log");
///             let file = Menu::new("File")
///                 .item(clear.on_click(cx, |this, _| this.log.set(String::new())));
///             cx.set_menus(MenuBar::new().menu(file).menu(Menu::edit()));
///         });
///         ui.column().show(|ui| {
///             ui.add(menu_bar());
///             ui.text_area(&self.log);
///         });
///     }
/// }
/// let mut t = TestUi::new(Page::default(), [400., 300.]);
/// t.key(Key::F(10));
/// t.key(Key::Down);
/// t.key(Key::Enter);
/// assert!(!t.has("Clear the log"));
/// ```
pub fn menu_bar() -> MenuBarRow {
    MenuBarRow { _private: () }
}
/// What the titles and the open menu share.
#[derive(Clone, Default)]
pub(super) struct BarState {
    /// The menu that is open.
    pub open: Value<Option<usize>>,
    /// A key opened it, so it shows its first item.
    pub by_key: Rc<Cell<bool>>,
    /// The title with the focus.
    focused: Value<Option<usize>>,
    is_alt_held: Value<bool>,
    count: Rc<Cell<usize>>,
}
impl BarState {
    pub fn show(&self, at: usize, by_key: bool) {
        self.by_key.set(by_key);
        self.open.set(Some(at));
    }
    /// The next menu, or the one before. After the last comes the first.
    pub fn beside(&self, at: usize, back: bool) -> usize {
        let count = self.count.get().max(1);
        (at + if back { count - 1 } else { 1 }) % count
    }
}
/// For each title, the place in bytes and the letter that opens it with Alt.
fn letters<'a>(titles: impl Iterator<Item = &'a str>) -> Vec<Option<(usize, char)>> {
    let mut taken = Vec::new();
    let choose = |title: &str| {
        let mut all = title.char_indices().filter_map(|(at, c)| {
            let mut lower = c.to_lowercase();
            let letter = lower.next().filter(|_| lower.next().is_none())?;
            // Chinese, Japanese and Korean are written with an input method, not with one key.
            (c.is_alphanumeric() && letter < '\u{2e80}').then_some((at, letter))
        });
        let found = all.find(|(_, letter)| !taken.contains(letter));
        taken.extend(found.map(|(_, letter)| letter));
        found
    };
    titles.map(choose).collect()
}

/// Asks which items are enabled, so that this is known before a menu opens. Otherwise a key that
/// opens it for the first time finds no item to go to.
fn ask_items(menu: &Menu) {
    for entry in menu.entries() {
        match entry {
            MenuEntry::Item(item) => _ = item.is_enabled(),
            MenuEntry::Submenu(menu) => ask_items(menu),
            _ => {}
        }
    }
}

struct Bar {
    menus: Vec<Menu>,
    letters: Vec<Option<(usize, char)>>,
    titles: Vec<ElementRef>,
    state: BarState,
}
impl Bar {
    fn with_letter(&self, letter: char) -> Option<usize> {
        let is_it = |l: &Option<(usize, char)>| l.is_some_and(|l| l.1 == letter);
        self.letters.iter().position(is_it)
    }
    #[allow(unreachable_patterns, reason = "the tests of rxui-core know all keys")]
    fn menu_key(&self, key: MenuKey, cx: &mut Cx<'_, Self>) {
        match key {
            MenuKey::Hint(is_held) => return self.state.is_alt_held.set(is_held),
            MenuKey::Toggle if self.state.open.get().is_some() => self.state.open.set(None),
            MenuKey::Toggle if self.state.focused.get().is_some() => cx.return_focus(),
            MenuKey::Toggle => cx.borrow_focus(&self.titles[0]),
            MenuKey::Letter(letter) => match self.with_letter(letter) {
                Some(at) => self.state.show(at, true),
                None => return,
            },
            _ => return,
        }
        cx.prevent_default();
    }
    /// A key while a title has the focus.
    fn key(&self, e: &KeyEvent, cx: &mut Cx<'_, Self>) {
        let m = e.modifiers;
        let Some(at) = self.state.focused.get() else {
            return;
        };
        if m.control || m.meta || m.alt {
            return;
        }
        match e.key {
            Key::Left | Key::Right => {
                let next = self.state.beside(at, e.key == Key::Left);
                cx.borrow_focus(&self.titles[next]);
            }
            Key::Home => cx.borrow_focus(&self.titles[0]),
            Key::End => cx.borrow_focus(&self.titles[self.titles.len() - 1]),
            Key::Down | Key::Up => self.state.show(at, true),
            Key::Escape => cx.return_focus(),
            Key::Char(letter) if letter != ' ' => {
                if let Some(at) = self.with_letter(letter) {
                    self.state.show(at, true);
                }
            }
            _ => return,
        }
        cx.prevent_default();
    }
}
impl<V: 'static> Control<V> for MenuBarRow {
    fn show(self, ui: &mut Ui<'_, V>) {
        let state = ui.keep("state", BarState::default);
        ui.control(state, |_, ui| {
            ui.part(|state: &BarState, ui| {
                let menus = MenuBar::in_window();
                if menus.is_empty() {
                    return;
                }
                state.count.set(menus.len());
                // As a derived value, so that this part does not follow the answers.
                let asked = menus.clone();
                derive(move || asked.iter().for_each(ask_items));
                let titles = (0..menus.len()).map(|at| ui.keep(("title", at), ElementRef::new));
                ui.add(Bar {
                    letters: letters(menus.iter().map(Menu::title)),
                    titles: titles.collect(),
                    state: state.clone(),
                    menus,
                });
            });
        });
    }
}
impl<V: 'static> Control<V> for Bar {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            // In a narrow window, the focus scrolls to its title.
            ui.scroll()
                .axes(ScrollAxes::Horizontal)
                .bars(ScrollBars::None)
                .fill_width()
                .accessibility_role(Role::MenuBar)
                .on_menu_key(|this, key, cx| this.menu_key(*key, cx))
                .on_key(|this, e, cx| this.key(e, cx))
                .on_window(|this, event, cx| {
                    if *event == WindowEvent::Focus(false) {
                        cx.return_focus();
                        this.state.open.set(None);
                    }
                })
                .show(|ui| {
                    ui.row().padding(2.).show(|ui| {
                        for (at, menu) in this.menus.iter().enumerate() {
                            title(ui, this, at, menu);
                        }
                    });
                });
        });
    }
}
fn title(ui: &mut Ui<'_, Bar>, this: &Bar, at: usize, menu: &Menu) {
    let (text, letter) = (menu.title().to_owned(), this.letters[at]);
    let has_keys = !cfg!(target_arch = "wasm32");
    let button = ui
        .row()
        .key(at)
        .reference(&this.titles[at])
        .height(theme::ROW_HEIGHT)
        .padding_x(theme::ROW_PADDING)
        .align(Align::Center)
        .radius(theme::RADIUS_SMALL)
        .bind_background(move |this| match this.state.open.get() == Some(at) {
            true => theme::ROW_SELECTED,
            false => Color::NONE,
        })
        .hover_background(theme::ROW_HOVER)
        .pressable()
        // In a page, no other key goes there.
        .tab_stop(!has_keys && at == 0)
        .accessibility_role(Role::MenuItem)
        .accessibility_label(menu.title())
        .bind_accessibility_expanded(move |this| this.state.open.get() == Some(at))
        // The element with the focus keeps it, for the commands in the menu.
        .on_pointer_down(|_, _, cx| cx.prevent_default())
        .on_pointer_move(move |this, _, _| {
            if this.state.open.get().is_some_and(|open| open != at) {
                this.state.show(at, false);
            }
        })
        .on_focus(move |this, inside, _| match inside {
            true => this.state.focused.set(Some(at)),
            false if this.state.focused.get() == Some(at) => this.state.focused.set(None),
            false => {}
        })
        .on_click(move |this, _| match this.state.open.get() == Some(at) {
            true => this.state.open.set(None),
            false => this.state.show(at, this.state.focused.get().is_some()),
        });
    let button = match letter.filter(|_| has_keys) {
        Some((_, letter)) => {
            let key = Key::Char(letter).with_alt();
            button.accessibility_description(key.to_string())
        }
        None => button,
    };
    button.show(|ui| {
        ui.text(move |this, out| {
            let state = &this.state;
            let shows = has_keys && (state.is_alt_held.get() || state.focused.get().is_some());
            match letter.filter(|_| shows) {
                Some((from, _)) => {
                    let end = from + text[from..].chars().next().map_or(0, char::len_utf8);
                    out.push(&text[..from])?;
                    out.underline().push(&text[from..end])?;
                    out.push(&text[end..])
                }
                None => out.write_str(&text),
            }
        });
    });
    ui.add(menu_of_bar(&this.state, at, menu));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_menu_gets_a_letter_of_its_own() {
        let of = |titles: &[&str]| -> Vec<_> {
            let found = letters(titles.iter().copied()).into_iter();
            found.map(|l| l.map(|l| l.1)).collect()
        };
        let all = |text: &str| text.chars().map(Some).collect::<Vec<_>>();
        assert_eq!(of(&["File", "Edit", "Format", "Help"]), all("feoh"));
        assert_eq!(of(&["Ärger", "Файл"]), all("äф"));
        // Nothing is left for the third one, and nobody types the last one with one key.
        assert_eq!(
            of(&["A", "Ab", "Bab", "文件"]),
            [Some('a'), Some('b'), None, None]
        );
        assert_eq!(letters(["Äb", "Äb"].into_iter())[1], Some((2, 'b')));
    }
}
