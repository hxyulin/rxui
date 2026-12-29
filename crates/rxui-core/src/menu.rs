//! Menus: what they contain, and the menu bar of the application. macOS shows that bar itself, and a
//! control shows it elsewhere. Its shortcuts work everywhere.
use crate::{
    Command, Cx, Icon, Listener, Listens,
    entity::run_deferred,
    focus::{Key, KeyEvent},
    record::Prop,
    refs::{in_window, request_role},
    standard_text::StandardText,
    value::Value,
    window::Window,
};
use std::{
    cell::{Cell, RefCell},
    fmt,
};

/// A standard editing or window action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MenuRole {
    /// Takes back the last change in the text field with the focus.
    Undo,
    /// Makes that change again.
    Redo,
    /// Cuts the selected text of that field.
    Cut,
    /// Copies the selected text of that field, or of labels.
    Copy,
    /// Pastes into that field.
    Paste,
    /// Selects the whole text of that field, or of the labels around the last press.
    SelectAll,
    /// Closes the window with the focus, if its views agree.
    CloseWindow,
    /// Minimizes the window with the focus.
    Minimize,
    /// Makes the window as large as is useful, or gives it its old size.
    Zoom,
}
impl MenuRole {
    /// The text of its item, see [`StandardText`].
    pub fn title(self) -> String {
        let text = match self {
            Self::Undo => StandardText::Undo,
            Self::Redo => StandardText::Redo,
            Self::Cut => StandardText::Cut,
            Self::Copy => StandardText::Copy,
            Self::Paste => StandardText::Paste,
            Self::SelectAll => StandardText::SelectAll,
            Self::CloseWindow => StandardText::CloseWindow,
            Self::Minimize => StandardText::Minimize,
            Self::Zoom => StandardText::Zoom,
        };
        text.get()
    }
    /// Whether a menu in a window can offer this action. Minimize and Zoom need
    /// a desktop host. [`crate::TestUi`] models a desktop.
    pub fn is_available(self) -> bool {
        !matches!(self, Self::Minimize | Self::Zoom) || DESKTOPS.get() > 0
    }
    /// Does it after this listener. From a menu in the window, it goes to the element that had the
    /// focus before. In a desktop window, Zoom toggles maximization.
    pub fn choose<V: 'static>(self, _: &mut Cx<'_, V>) {
        request_role(self);
    }
    /// The key with Command that does this in a text field.
    pub(crate) fn edit_key(self) -> Option<KeyEvent> {
        let key = match self {
            Self::Undo => 'z',
            Self::Redo => return Some(Key::Char('z').with_command().with_shift()),
            Self::Cut => 'x',
            Self::Copy => 'c',
            Self::Paste => 'v',
            Self::SelectAll => 'a',
            Self::CloseWindow | Self::Minimize | Self::Zoom => return None,
        };
        Some(Key::Char(key).with_command())
    }
}

/// One item of a [`Menu`].
#[derive(Clone)]
#[must_use = "add it to a menu"]
pub struct MenuItem {
    pub(crate) title: String,
    pub(crate) command: Option<Command>,
    pub(crate) icon: Option<Icon>,
    pub(crate) is_disabled: Prop<bool>,
    pub(crate) is_checked: Option<Prop<bool>>,
    pub(crate) run: Option<Listener<()>>,
}
impl fmt::Debug for MenuItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("MenuItem").field(&self.title).finish()
    }
}
impl MenuItem {
    /// Runs the item without a window.
    #[cfg(all(target_os = "macos", feature = "native"))]
    pub(crate) fn run(&self) {
        if let Some(run) = self.run.as_ref().filter(|_| !self.is_disabled.now()) {
            run.call(());
            run_deferred();
        }
    }
    /// An item with this text and without a key. It does nothing without [`Self::on_click`].
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            command: None,
            icon: None,
            is_disabled: false.into(),
            is_checked: None,
            run: None,
        }
    }
    /// An item for a command, with its name and its key. The element around the focus that
    /// [handles](crate::Element::on_command) the command gets it, as it gets the key. Without one,
    /// the item is disabled and the key does nothing.
    ///
    /// With [`Self::on_click`], that function runs if no element handles the command, also from the
    /// key. This is for what the whole application does, such as "Open". Then the item is always
    /// enabled.
    pub fn command(command: &Command) -> Self {
        Self {
            command: Some(command.clone()),
            ..Self::new(command.name())
        }
    }
    /// Its text.
    pub fn title(&self) -> &str {
        &self.title
    }
    /// Its command, if it has one.
    pub fn as_command(&self) -> Option<&Command> {
        self.command.as_ref()
    }
    /// The icon from [`Self::icon`].
    pub fn shown_icon(&self) -> Option<Icon> {
        self.icon
    }
    /// Whether it shows a check mark now, or `None` if it never does. A binding or a part follows it.
    pub fn is_checked(&self) -> Option<bool> {
        self.is_checked.as_ref().map(Prop::now)
    }
    /// Whether it has [`Self::checked`]. This reads no value, so a part that asks does not follow the
    /// check mark.
    pub fn has_check_mark(&self) -> bool {
        self.is_checked.is_some()
    }
    /// The key that does the same.
    pub fn shortcut(&self) -> Option<KeyEvent> {
        self.command.as_ref()?.shortcut()
    }
    /// Whether the user can choose it now. A binding or a part follows it.
    pub fn is_enabled(&self) -> bool {
        // The command is read in any case, so that it is known when the item is enabled.
        let is_handled = |command: &Command| command.is_enabled() || self.run.is_some();
        self.command.as_ref().is_none_or(is_handled) && !self.is_disabled.now()
    }
    /// Does what the item means, for a control that shows it. A command runs after this listener, see
    /// [`Cx::run_command`]. Without an element that handles it, the function of [`Self::on_click`]
    /// runs.
    pub fn choose<V: 'static>(&self, cx: &mut Cx<'_, V>) {
        if !self.is_enabled() {
            return;
        }
        match (&self.command, &self.run) {
            (Some(command), _) if command.is_enabled() => cx.run_command(command),
            (_, Some(run)) => run.call(()),
            _ => {}
        }
    }
    /// The user sees it but cannot choose it. This can be a value.
    pub fn disabled(mut self, is_disabled: impl Into<Prop<bool>>) -> Self {
        self.is_disabled = is_disabled.into();
        self
    }
    /// Shows a check mark, or room for one. This can be a value, which the item then follows.
    pub fn checked(mut self, is_checked: impl Into<Prop<bool>>) -> Self {
        self.is_checked = Some(is_checked.into());
        self
    }
    /// An icon, for menus in the window and for toolbars. The menu bar of macOS does not show it.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Runs `f`. `cx.window()` in it is the window with the focus. `ui` can also be a [`Cx`], see
    /// [`Listens`]. The item does nothing after the end of the view.
    pub fn on_click<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.run = Some(ui.listener(move |view, (), cx| f(view, cx)));
        self
    }
}
/// What a [`Menu`] contains, for a control that shows it.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum MenuEntry {
    /// An item of the application.
    Item(MenuItem),
    /// An item that RXUI or the system knows.
    Role(MenuRole),
    /// A menu inside of this one.
    Submenu(Menu),
    /// A line between groups of items.
    Separator,
    /// The title of the items below it.
    Heading(String),
}
impl From<MenuItem> for MenuEntry {
    fn from(item: MenuItem) -> Self {
        Self::Item(item)
    }
}
impl From<Menu> for MenuEntry {
    /// A menu inside of another one.
    fn from(menu: Menu) -> Self {
        Self::Submenu(menu)
    }
}
/// A list of items with a title.
///
/// ```
/// use rxui_core::*;
///
/// let save = Command::new("Save").with_shortcut(Key::Char('s').with_command());
/// let recent = Menu::new("Recent").item(MenuItem::new("notes.txt"));
/// let file = Menu::new("File")
///     .item(MenuItem::command(&save).icon(Icon::SAVE))
///     .separator()
///     .submenu(recent);
/// assert_eq!(file.entries().len(), 3);
/// ```
#[derive(Clone, Debug)]
#[must_use = "add it to a menu bar"]
pub struct Menu {
    pub(crate) title: String,
    pub(crate) entries: Vec<MenuEntry>,
}
impl Menu {
    /// A menu without items.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            entries: Vec::new(),
        }
    }
    /// Its text.
    pub fn title(&self) -> &str {
        &self.title
    }
    /// What it contains, in order.
    pub fn entries(&self) -> &[MenuEntry] {
        &self.entries
    }
    /// The usual menu "Edit", for the text field with the focus.
    pub fn edit() -> Self {
        Self::new(StandardText::Edit.get())
            .role(MenuRole::Undo)
            .role(MenuRole::Redo)
            .separator()
            .role(MenuRole::Cut)
            .role(MenuRole::Copy)
            .role(MenuRole::Paste)
            .role(MenuRole::SelectAll)
    }
    /// The usual menu "Window". macOS adds the open windows to a menu with this title.
    pub fn window() -> Self {
        Self::new(StandardText::Window.get())
            .role(MenuRole::Minimize)
            .role(MenuRole::Zoom)
            .separator()
            .role(MenuRole::CloseWindow)
    }
    /// Adds an item, a menu or any other entry, such as one of [`Self::entries`].
    pub fn entry(mut self, entry: impl Into<MenuEntry>) -> Self {
        self.entries.push(entry.into());
        self
    }
    /// Adds an item.
    pub fn item(self, item: MenuItem) -> Self {
        self.entry(MenuEntry::Item(item))
    }
    /// Adds items from data.
    pub fn items(self, items: impl IntoIterator<Item = MenuItem>) -> Self {
        items.into_iter().fold(self, Self::item)
    }
    /// Adds a standard editing or window action.
    pub fn role(self, role: MenuRole) -> Self {
        self.entry(MenuEntry::Role(role))
    }
    /// Adds a menu inside of this one.
    pub fn submenu(self, menu: Menu) -> Self {
        self.entry(MenuEntry::Submenu(menu))
    }
    /// Adds a line between groups of items.
    pub fn separator(self) -> Self {
        self.entry(MenuEntry::Separator)
    }
    /// Adds a title above the next items, which nobody can choose. It ends at the next separator or
    /// heading.
    pub fn heading(self, text: impl Into<String>) -> Self {
        self.entry(MenuEntry::Heading(text.into()))
    }
    fn find(&self, fits: &impl Fn(&MenuItem) -> bool) -> Option<&MenuItem> {
        self.entries.iter().find_map(|entry| match entry {
            MenuEntry::Item(item) => fits(item).then_some(item),
            MenuEntry::Submenu(menu) => menu.find(fits),
            MenuEntry::Role(_) | MenuEntry::Separator | MenuEntry::Heading(_) => None,
        })
    }
}
/// The menus of the application, see [`Cx::set_menus`].
///
/// The first menu on macOS has the name of the application. It always exists, with "About", "Hide"
/// and "Quit". "Quit" asks the views, like [`Cx::request_quit`].
#[derive(Clone, Debug, Default)]
#[must_use = "`cx.set_menus` shows it"]
pub struct MenuBar {
    /// Items for the menu with the name of the application.
    pub(crate) app: Vec<MenuItem>,
    pub(crate) menus: Vec<Menu>,
}
impl MenuBar {
    /// A menu bar with only the menu of the application.
    pub fn new() -> Self {
        Self::default()
    }
    /// "Edit" and "Window", which an application has until it sets its own menus.
    pub fn standard() -> Self {
        Self::new().menu(Menu::edit()).menu(Menu::window())
    }
    /// Adds an item to the menu with the name of the application, usually "Settings…".
    pub fn app_item(mut self, item: MenuItem) -> Self {
        self.app.push(item);
        self
    }
    /// Adds a menu at the end.
    pub fn menu(mut self, menu: Menu) -> Self {
        self.menus.push(menu);
        self
    }
    /// The menus of [`Cx::set_menus`] that a menu bar in the window has to show. A part follows them.
    /// There are none while the system shows them, as macOS does with those of an application.
    ///
    /// The items of [`Self::app_item`] are at the end of the first menu, because the application has
    /// no menu with its name there. Until the application sets its own menus, these are those of
    /// [`Self::standard`].
    pub fn in_window() -> Vec<Menu> {
        changes().get();
        if IS_NATIVE.get() {
            return Vec::new();
        }
        let menus = MENUS.with_borrow(Clone::clone);
        menus.unwrap_or_else(Self::standard).into_window()
    }
    fn into_window(self) -> Vec<Menu> {
        let Self { app, mut menus } = self;
        if app.is_empty() {
            return menus;
        }
        if menus.is_empty() {
            menus.push(Menu::new(StandardText::More.get()));
        }
        let first = menus.remove(0).separator();
        menus.insert(0, app.into_iter().fold(first, Menu::item));
        menus
    }
    /// The first item that fits, from left to right.
    pub(crate) fn find(&self, fits: impl Fn(&MenuItem) -> bool) -> Option<&MenuItem> {
        let own = self.app.iter().find(|item| fits(item));
        own.or_else(|| self.menus.iter().find_map(|menu| menu.find(&fits)))
    }
}

/// Shows the menus again when a command has another key or something else handles it, or when a
/// check mark changes.
#[cfg(all(target_os = "macos", feature = "native"))]
fn follow(menus: &MenuBar) {
    thread_local! {
        static FOLLOWER: RefCell<Option<crate::Entity<()>>> = const { RefCell::new(None) };
    }
    let items = RefCell::new(Vec::new());
    // It visits all items, because none fits.
    menus.find(|item| {
        items.borrow_mut().push(item.clone());
        false
    });
    let items = items.into_inner();
    let follower = (!items.is_empty()).then(|| {
        let state = move || {
            items
                .iter()
                .map(|i| (i.shortcut(), i.is_enabled(), i.is_checked()))
                .collect::<Vec<_>>()
        };
        let state = crate::derive(state);
        crate::Entity::new_with(|cx| {
            cx.on_change(&state, |(), _, _| IS_NEW.set(true));
        })
    });
    let old = FOLLOWER.replace(follower);
    drop(old);
}

thread_local! {
    static DESKTOPS: Cell<usize> = const { Cell::new(0) };
    static MENUS: RefCell<Option<MenuBar>> = const { RefCell::new(None) };
    static IS_NEW: Cell<bool> = const { Cell::new(false) };
    /// The system shows the menus.
    static IS_NATIVE: Cell<bool> = const { Cell::new(false) };
    /// Counts the calls that set menus, for what follows them.
    static CHANGES: Value<u32> = Value::new(0);
}
/// The host and its tests can handle window actions. Several tests can share a thread.
#[derive(Debug)]
pub(crate) struct Desktop;
impl Desktop {
    pub fn enter() -> Self {
        DESKTOPS.set(DESKTOPS.get() + 1);
        Self
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = DESKTOPS.try_with(|count| count.set(count.get() - 1));
    }
}
fn changes() -> Value<u32> {
    CHANGES.with(Clone::clone)
}
/// The system shows the menus from now on.
#[cfg(all(target_os = "macos", feature = "native"))]
pub(crate) fn show_natively() {
    IS_NATIVE.set(true);
    changes().update(|count| *count += 1);
}
/// The menus, if they changed since the last call.
pub(crate) fn take_new() -> Option<MenuBar> {
    let menus = || MENUS.with_borrow(|menus| menus.clone().unwrap_or_else(MenuBar::standard));
    IS_NEW.take().then(menus)
}
/// The menus have other texts of [`StandardText`] now.
pub(crate) fn show_again() {
    IS_NEW.set(true);
}
/// Forgets the menus of an earlier test.
pub(crate) fn forget() {
    IS_NEW.set(false);
    let old = MENUS.take();
    drop(old);
}
pub(crate) fn find(fits: impl Fn(&MenuItem) -> bool) -> Option<MenuItem> {
    MENUS.with_borrow(|menus| menus.as_ref()?.find(fits).cloned())
}
impl Window {
    /// Runs an item as the user chose it, with this window as that of the listener. Returns whether
    /// it could.
    pub(crate) fn choose_item(&mut self, item: &MenuItem) -> bool {
        if item.is_disabled.now() {
            return false;
        }
        let handled = item.command.as_ref();
        if let Some(did_run) = handled.and_then(|command| self.call_command(command.id(), true)) {
            self.run_requests();
            return did_run;
        }
        self.run_item(item)
    }
    /// Runs the own function of an item.
    pub(crate) fn run_item(&mut self, item: &MenuItem) -> bool {
        let Some(run) = item.run.as_ref().filter(|_| !item.is_disabled.now()) else {
            return false;
        };
        in_window(self.id, self.id, || {
            run.call(());
            run_deferred();
        });
        self.run_requests();
        true
    }
    /// Does what a role means, if it belongs to the content of a window.
    pub(crate) fn choose_role(&mut self, role: MenuRole) {
        match role.edit_key() {
            Some(key) => {
                self.key_pressed(key);
            }
            None if role == MenuRole::CloseWindow => self.handle().request_close(),
            None if role == MenuRole::Minimize && role.is_available() => self.handle().minimize(),
            None if role == MenuRole::Zoom && role.is_available() => {
                self.handle().toggle_maximized()
            }
            None => {}
        }
    }
}
impl<V: 'static> Cx<'_, V> {
    /// Replaces the menus of the application. A check mark can follow a value. To change a title, set
    /// all menus again.
    ///
    /// macOS shows them at the top of the screen. Elsewhere, the control `menu_bar` of `rxui` shows
    /// them in a window. The keys of commands work everywhere, also those of items with an own
    /// function.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{Command, Cx, Key, Menu, MenuBar, MenuItem, TestUi, Ui, Value, View};
    ///
    /// struct Page {
    ///     has_grid: Value<bool>,
    ///     grid: Command,
    /// }
    /// impl Page {
    ///     fn set_menus(&mut self, cx: &mut Cx<'_, Self>) {
    ///         let grid = MenuItem::command(&self.grid)
    ///             .checked(&self.has_grid)
    ///             .on_click(cx, |this, _| {
    ///                 this.has_grid.toggle();
    ///             });
    ///         cx.set_menus(MenuBar::standard().menu(Menu::new("View").item(grid)));
    ///     }
    /// }
    /// impl View for Page {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.on_mount(Self::set_menus);
    ///     }
    /// }
    /// let grid = Command::new("Grid").with_shortcut(Key::Char('g').with_command());
    /// let mut t = TestUi::new(Page { has_grid: Value::new(false), grid }, [400., 300.]);
    /// t.choose_menu("Grid");
    /// assert!(t.read(|page| page.has_grid.get()));
    /// t.key(Key::Char('g').with_command());
    /// assert!(!t.read(|page| page.has_grid.get()));
    /// ```
    pub fn set_menus(&mut self, menus: MenuBar) {
        #[cfg(all(target_os = "macos", feature = "native"))]
        follow(&menus);
        let old = MENUS.replace(Some(menus));
        IS_NEW.set(true);
        changes().update(|count| *count += 1);
        // Its listeners can hold values of the application.
        drop(old);
    }
}
