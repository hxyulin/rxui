//! A menu in the window: below a button, or at the pointer.
use super::{menu_bar::BarState, typed::Typed};
use crate::{
    Align, Color, Control, Cx, ElementRef, Icon, Key, KeyEvent, Menu, MenuEntry, MenuItem,
    MenuRole, Role, Side, Task, Ui, Value, WindowEvent, theme,
};
use std::{cell::Cell, rc::Rc, time::Duration};

/// How long the pointer has to stay on another item before that closes an open submenu, if it
/// moves sideways. So the way into the submenu can lead over other items.
const DETOUR: Duration = Duration::from_millis(300);
const PADDING: f32 = 4.;

/// A menu in the window, from [`menu`] or [`context_menu`].
pub struct MenuPopup {
    opening: Opening,
    menu: Menu,
}
#[derive(Clone)]
enum Opening {
    Flag(Value<bool>),
    Point(Value<Option<[f32; 2]>>),
    /// It is this menu of a bar.
    Bar(BarState, usize),
}
/// Shows a [`Menu`] below the element before it while `open` is true. A choice, a press outside and
/// Escape set `open` to false.
///
/// The menu is the same as for [`Cx::set_menus`], so an application writes it once. An item with a
/// command goes to the element that had the focus before. Up, Down, Home, End and letters move in
/// the menu, Right and Left open and close a submenu, and Enter and Space choose.
///
/// ```
/// use rxui::{Menu, MenuItem, TestUi, Ui, Value, View, controls::*};
///
/// #[derive(Default)]
/// struct Page {
///     is_open: Value<bool>,
///     log: Value<String>,
/// }
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         let clear = ui.listener(|this: &mut Self, (), _| this.log.set(String::new()));
///         let file = Menu::new("File").item(MenuItem::new("Clear the log").on_click(clear));
///         ui.button("File").on_click(|this, _| this.is_open.update(|open| *open = !*open));
///         ui.add(menu(&self.is_open, &file));
///     }
/// }
/// let mut t = TestUi::new(Page::default(), [400., 300.]);
/// t.click("File");
/// t.click("Clear the log");
/// assert!(!t.has("Clear the log"));
/// ```
pub fn menu(open: &Value<bool>, menu: &Menu) -> MenuPopup {
    MenuPopup {
        opening: Opening::Flag(open.clone()),
        menu: menu.clone(),
    }
}
/// Shows a [`Menu`] at a point of the window while `at` has one, usually where the pointer was:
///
/// ```ignore
/// ui.column()
///     .on_context_menu(|this, event, _| this.menu_at.set(Some(event.position)))
///     .show(|ui| ..);
/// ui.add(context_menu(&self.menu_at, &menu));
/// ```
///
/// It works like [`menu`], and closing it sets `at` to `None`.
pub fn context_menu(at: &Value<Option<[f32; 2]>>, menu: &Menu) -> MenuPopup {
    MenuPopup {
        opening: Opening::Point(at.clone()),
        menu: menu.clone(),
    }
}
/// A menu of a menu bar, below its title.
pub(super) fn menu_of_bar(bar: &BarState, at: usize, menu: &Menu) -> MenuPopup {
    MenuPopup {
        opening: Opening::Bar(bar.clone(), at),
        menu: menu.clone(),
    }
}
impl<V: 'static> Control<V> for MenuPopup {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| match &this.opening {
            Opening::Flag(open) => {
                ui.popup(open, |this, ui| {
                    ui.add(Level::root(this));
                })
                .distance(PADDING);
            }
            Opening::Bar(bar, at) => {
                let at = *at;
                let is_open = bar.open.derive(move |open| *open == Some(at));
                ui.popup(&is_open, |this, ui| {
                    ui.add(Level::root(this));
                })
                .distance(PADDING)
                .on_close_request(|this, _| this.opening.close());
            }
            Opening::Point(at) => {
                let is_open = at.derive(Option::is_some);
                ui.part(move |this, ui| {
                    let Opening::Point(at) = &this.opening else {
                        return;
                    };
                    let Some(point) = at.get() else {
                        return;
                    };
                    ui.popup(&is_open, move |this, ui| {
                        // At another point, it is a new menu.
                        ui.add_keyed(point.map(f32::to_bits), Level::root(this));
                    })
                    .at(point)
                    .on_close_request(|this, _| this.opening.close());
                });
            }
        });
    }
}
impl Opening {
    fn close(&self) {
        match self {
            Self::Flag(open) => open.set(false),
            Self::Point(at) => at.set(None),
            Self::Bar(bar, _) => bar.open.set(None),
        }
    }
    /// Goes to the next menu of a bar, or to the one before it.
    fn step(&self, back: bool) {
        if let Self::Bar(bar, at) = self {
            bar.show(bar.beside(*at, back), true);
        }
    }
}

/// What a menu shares with the submenu that is open in it.
#[derive(Clone, Default)]
struct Shared {
    lit: Value<Option<usize>>,
    element: ElementRef,
    /// A key opened it, so it takes the focus and shows its first item.
    by_key: Rc<Cell<bool>>,
}
#[derive(Clone, Default)]
struct LevelState {
    sub: Shared,
    /// The entry whose submenu is open.
    open: Value<Option<usize>>,
    typed: Typed,
    pointer: Rc<Cell<Option<[f32; 2]>>>,
    /// Goes to the entry under the pointer later.
    wait: Rc<Cell<Option<Task>>>,
}
/// The menu itself or one of its submenus. Each has the keyboard focus while its keys work.
struct Level {
    menu: Menu,
    opening: Opening,
    here: Shared,
    /// The state of the menu around a submenu.
    around: Option<Value<Option<usize>>>,
    state: LevelState,
    rows: Vec<ElementRef>,
}
impl Level {
    fn root(popup: &MenuPopup) -> Self {
        Self::new(popup.menu.clone(), popup.opening.clone())
    }
    fn new(menu: Menu, opening: Opening) -> Self {
        Self {
            rows: menu.entries().iter().map(|_| ElementRef::new()).collect(),
            menu,
            opening,
            here: Shared::default(),
            around: None,
            state: LevelState::default(),
        }
    }
    fn can_choose(&self, at: usize) -> bool {
        match &self.menu.entries()[at] {
            MenuEntry::Item(item) => item.is_enabled(),
            MenuEntry::Role(role) => works_here(*role),
            MenuEntry::Submenu(_) => true,
            _ => false,
        }
    }
    fn usable(&self) -> impl DoubleEndedIterator<Item = usize> {
        (0..self.menu.entries().len()).filter(|at| self.can_choose(*at))
    }
    fn is_submenu(&self, at: usize) -> bool {
        matches!(self.menu.entries()[at], MenuEntry::Submenu(_))
    }
    fn light(&self, at: Option<usize>) {
        self.state.wait.take();
        self.state.open.set(None);
        self.here.lit.set(at);
    }
    fn open_submenu(&self, at: usize, by_key: bool, cx: &mut Cx<'_, Self>) {
        self.here.lit.set(Some(at));
        self.state.sub.by_key.set(by_key);
        if self.state.open.get() != Some(at) {
            self.state.sub.lit.set(None);
            self.state.open.set(Some(at));
        } else if by_key {
            // The pointer opened it before.
            if let MenuEntry::Submenu(menu) = &self.menu.entries()[at] {
                let sub = Self::new(menu.clone(), self.opening.clone());
                self.state.sub.lit.set(sub.usable().next());
            }
            cx.focus(&self.state.sub.element);
        }
    }
    /// Goes to the entry under the pointer.
    fn point_at(&self, at: usize, cx: &mut Cx<'_, Self>) {
        self.light(Some(at));
        if self.is_submenu(at) {
            self.open_submenu(at, false, cx);
        }
        if self.around.is_some() {
            cx.focus(&self.here.element);
        }
    }
    fn choose(&self, at: usize, by_key: bool, cx: &mut Cx<'_, Self>) {
        match &self.menu.entries()[at] {
            MenuEntry::Item(item) if item.is_enabled() => {
                self.opening.close();
                item.choose(cx);
            }
            MenuEntry::Role(role) => {
                self.opening.close();
                role.choose(cx);
            }
            MenuEntry::Submenu(_) => self.open_submenu(at, by_key, cx),
            _ => {}
        }
    }
    /// Closes a submenu, or the menu itself with `closes_all`. Otherwise a bar goes to the menu before
    /// it.
    fn leave(&self, closes_all: bool) {
        match &self.around {
            Some(open) => open.set(None),
            None if closes_all => self.opening.close(),
            None => self.opening.step(true),
        }
    }
    fn key(&self, e: &KeyEvent, cx: &mut Cx<'_, Self>) {
        let lit = self.here.lit.get();
        let next = match (e.key, lit) {
            (Key::Escape, _) => return self.leave(true),
            (Key::Left, _) => return self.leave(false),
            (Key::Right, Some(at)) if self.is_submenu(at) => {
                return self.open_submenu(at, true, cx);
            }
            (Key::Right, _) => return self.opening.step(false),
            (Key::Char(letter), _) if letter != ' ' || self.state.typed.is_active() => {
                let fits = |at: usize, typed: &str| {
                    let title = title(&self.menu.entries()[at]);
                    self.can_choose(at) && title.to_lowercase().starts_with(typed)
                };
                let count = self.menu.entries().len();
                self.state.typed.find(letter, lit, count, fits, cx)
            }
            (Key::Enter | Key::Char(' '), Some(at)) => {
                if !e.is_repeat {
                    self.choose(at, true, cx);
                }
                return;
            }
            (Key::Down, Some(lit)) => self.usable().find(|at| *at > lit),
            (Key::Up, Some(lit)) => self.usable().rfind(|at| *at < lit),
            (Key::Home | Key::PageUp, _) => self.usable().next(),
            (Key::End | Key::PageDown, _) => self.usable().next_back(),
            _ => None,
        };
        let next = next.or_else(|| match e.key {
            // From one end to the other.
            Key::Down => self.usable().next(),
            Key::Up => self.usable().next_back(),
            _ => None,
        });
        if let Some(at) = next {
            self.light(Some(at));
            cx.reveal(&self.rows[at]);
        }
    }
}
fn title(entry: &MenuEntry) -> String {
    match entry {
        MenuEntry::Item(item) => item.title().to_owned(),
        MenuEntry::Role(role) => role.title(),
        MenuEntry::Submenu(menu) => menu.title().to_owned(),
        _ => String::new(),
    }
}
/// Only the menu bar of macOS can do the others.
fn works_here(role: MenuRole) -> bool {
    !matches!(role, MenuRole::Minimize | MenuRole::Zoom)
}
/// The entries that a menu in the window shows, without lines that separate nothing.
fn shown(entries: &[MenuEntry]) -> Vec<usize> {
    let mut shown: Vec<usize> = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        let is_line = |at: usize| matches!(entries[at], MenuEntry::Separator);
        match entry {
            MenuEntry::Role(role) if !works_here(*role) => {}
            MenuEntry::Separator if shown.last().is_none_or(|last| is_line(*last)) => {}
            _ => shown.push(at),
        }
    }
    if let Some(MenuEntry::Separator) = shown.last().map(|at| &entries[*at]) {
        shown.pop();
    }
    shown
}
impl<V: 'static> Control<V> for Level {
    fn show(mut self, ui: &mut Ui<'_, V>) {
        self.state = ui.keep("state", LevelState::default);
        if self.around.is_none() {
            self.here = ui.keep("here", Shared::default);
        }
        ui.control(self, |this, ui| {
            ui.on_mount(|this, cx| {
                let by_key = match &this.opening {
                    Opening::Bar(bar, _) if this.around.is_none() => bar.by_key.take(),
                    _ => this.here.by_key.take(),
                };
                if by_key {
                    this.here.lit.set(this.usable().next());
                }
                if by_key || this.around.is_none() {
                    cx.focus(&this.here.element);
                }
            });
            // The border is around the area with the focus, so the focus does not change it.
            let around = ui.column().max_width(400.).raised();
            around.show(|ui| level(ui, this));
        });
    }
}
fn level(ui: &mut Ui<'_, Level>, this: &Level) {
    ui.scroll()
                .fill_width()
                .reference(&this.here.element)
                .min_width(160.)
                .padding(PADDING)
                .focus_border_color(Color::NONE)
                .focusable(true)
                .accessibility_role(Role::Menu)
                .accessibility_label(this.menu.title())
                // So the lit item in it counts for assistive technology.
                .accessibility_controls(&this.here.element)
                .on_key(|this, e, cx| {
                    let m = e.modifiers;
                    if !(m.control || m.meta || m.alt) {
                        this.key(e, cx);
                        // The keys belong to the menu, also Tab.
                        cx.prevent_default();
                        cx.stop_propagation();
                    }
                })
                .on_hover(|this, inside, _| {
                    if !inside {
                        this.state.pointer.set(None);
                        this.state.wait.take();
                        if this.state.open.get().is_none() {
                            this.here.lit.set(None);
                        }
                    }
                })
                // What is around the menu gets none of these.
                .on_click(|_, _| {})
                .on_context_menu(|_, _, _| {})
                .on_window(|this, event, _| {
                    if *event == WindowEvent::Focus(false) {
                        this.opening.close();
                    }
                })
                .show(|ui| {
                    let entries = this.menu.entries();
                    let has = |f: fn(&MenuItem) -> bool| {
                        let mut all = entries.iter();
                        all.any(|e| matches!(e, MenuEntry::Item(item) if f(item)))
                    };
                    let columns = if has(|i| i.has_check_mark() && i.shown_icon().is_some()) {
                        Columns::Two
                    } else if has(|i| i.has_check_mark() || i.shown_icon().is_some()) {
                        Columns::One
                    } else {
                        Columns::None
                    };
                    for at in shown(entries) {
                        match &entries[at] {
                            MenuEntry::Separator => {
                                ui.block()
                                    .key(at)
                                    .fill_width()
                                    .height(1.)
                                    .margin_y(PADDING)
                                    .background(theme::DIVIDER);
                            }
                            MenuEntry::Heading(text) => {
                                ui.label(text)
                                    .key(at)
                                    .padding_x(theme::ROW_PADDING)
                                    .margin_top(PADDING)
                                    .font_size(theme::CAPTION)
                                    .font_weight(600)
                                    .color(theme::TEXT_MUTED)
                                    .accessibility_role(Role::Heading);
                            }
                            entry => row(ui, this, at, entry, columns),
                        }
                    }
                });
}
/// The room before the titles.
#[derive(Clone, Copy, PartialEq)]
enum Columns {
    None,
    /// For check marks or icons, because no item has both.
    One,
    Two,
}
fn row(ui: &mut Ui<'_, Level>, this: &Level, at: usize, entry: &MenuEntry, columns: Columns) {
    let item = match entry {
        MenuEntry::Item(item) => Some(item),
        _ => None,
    };
    let mut row = ui
        .row()
        .key(at)
        .reference(&this.rows[at])
        .fill_width()
        .height(theme::ROW_HEIGHT)
        .padding_x(theme::ROW_PADDING)
        .gap(8.)
        .align(Align::Center)
        .radius(theme::RADIUS_SMALL)
        .bind_background(move |this| match this.here.lit.get() == Some(at) {
            true => theme::ROW_HOVER,
            false => Color::NONE,
        })
        .on_pointer_move(move |this, e, cx| {
            let last = this.state.pointer.replace(Some(e.position));
            this.state.wait.take();
            if this.here.lit.get() == Some(at) && this.state.open.get().is_none_or(|o| o == at) {
                return;
            }
            let [x, y] = last.unwrap_or(e.position);
            let is_sideways = (e.position[0] - x).abs() > (e.position[1] - y).abs();
            if is_sideways && this.state.open.get().is_some() {
                let wait = cx.after(DETOUR, move |this, cx| this.point_at(at, cx));
                this.state.wait.set(Some(wait));
            } else {
                this.point_at(at, cx);
            }
        })
        .on_click(move |this, cx| this.choose(at, false, cx))
        .accessibility_role(Role::MenuItem)
        .accessibility_label(title(entry))
        .bind_accessibility_active(move |this| this.here.lit.get() == Some(at));
    if let Some(item) = item {
        let (state, shortcut) = (item.clone(), item.clone());
        row = row
            .bind_disabled(move |_| !state.is_enabled())
            .bind_accessibility_description(move |_, out| match shortcut.shortcut() {
                Some(key) => write!(out, "{key}"),
                None => Ok(()),
            });
        if item.has_check_mark() {
            let item = item.clone();
            row = row.bind_accessibility_checked(move |_| item.is_checked() == Some(true));
        }
    }
    row.show(|ui| {
        let has_mark = item.is_some_and(MenuItem::has_check_mark);
        if columns == Columns::Two || columns == Columns::One && has_mark {
            let item = item.cloned();
            ui.icon(Icon::CHECK).bind_color(move |_| {
                match item.as_ref().and_then(MenuItem::is_checked) {
                    Some(true) => theme::TEXT,
                    _ => Color::NONE,
                }
            });
        }
        if columns == Columns::Two || columns == Columns::One && !has_mark {
            let icon = item.and_then(MenuItem::shown_icon);
            ui.icon(icon.unwrap_or(Icon::CHECK)).color(match icon {
                Some(_) => theme::TEXT_MUTED,
                None => Color::NONE,
            });
        }
        ui.label(title(entry)).fill_width();
        if let Some(item) = item.filter(|item| item.as_command().is_some()) {
            let item = item.clone();
            ui.text(move |_, out| match item.shortcut() {
                Some(key) => write!(out, "{key}"),
                None => Ok(()),
            })
            .color(theme::TEXT_MUTED)
            .margin_left(16.);
        }
        if matches!(entry, MenuEntry::Submenu(_)) {
            ui.icon(Icon::CHEVRON_RIGHT).color(theme::TEXT_MUTED);
        }
    });
    if let MenuEntry::Submenu(menu) = entry {
        let menu = menu.clone();
        let is_open = this.state.open.derive(move |open| *open == Some(at));
        ui.popup(&is_open, move |this, ui| {
            ui.add(Level {
                here: this.state.sub.clone(),
                around: Some(this.state.open.clone()),
                ..Level::new(menu.clone(), this.opening.clone())
            });
        })
        .side(Side::Right)
        .distance(PADDING);
    }
}
