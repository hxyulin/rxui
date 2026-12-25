//! Menus of the application. macOS shows them, and their shortcuts work everywhere.
use crate::{
    Command, Cx, Listener,
    entity::run_deferred,
    focus::{Key, KeyEvent},
    refs::in_window,
    window::Window,
};
use std::{
    cell::{Cell, RefCell},
    fmt,
};

/// Something that macOS does in all applications.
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
    /// Puts the window with the focus into the Dock.
    Minimize,
    /// Makes the window as large as is useful, or gives it its old size.
    Zoom,
}
impl MenuRole {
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
    pub(crate) is_enabled: bool,
    pub(crate) is_checked: bool,
    pub(crate) run: Option<Listener<()>>,
}
impl fmt::Debug for MenuItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("MenuItem").field(&self.title).finish()
    }
}
impl MenuItem {
    /// Runs the item without a window.
    #[cfg(all(target_os = "macos", feature = "window"))]
    pub(crate) fn run(&self) {
        if let Some(run) = self.run.as_ref().filter(|_| self.is_enabled) {
            run.call(());
            run_deferred();
        }
    }
    /// An item with this text and without a key. It does nothing without [`Self::on_click`].
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            command: None,
            is_enabled: true,
            is_checked: false,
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
    /// The key that does the same.
    pub(crate) fn shortcut(&self) -> Option<KeyEvent> {
        self.command.as_ref()?.shortcut()
    }
    /// Whether the user can choose it now.
    #[cfg(all(target_os = "macos", feature = "window"))]
    pub(crate) fn is_on(&self) -> bool {
        let is_handled = |command: &Command| self.run.is_some() || command.is_enabled();
        self.is_enabled && self.command.as_ref().is_none_or(is_handled)
    }
    /// Whether the user can choose it. The default is `true`.
    pub fn enabled(mut self, is_enabled: bool) -> Self {
        self.is_enabled = is_enabled;
        self
    }
    /// Shows a check mark.
    pub fn checked(mut self, is_checked: bool) -> Self {
        self.is_checked = is_checked;
        self
    }
    /// Runs a listener of a view, from [`Cx::listener`]. There, `cx.window()` is the window with the
    /// focus. The item does nothing after the end of the view.
    pub fn on_click(mut self, listener: Listener<()>) -> Self {
        self.run = Some(listener);
        self
    }
}
#[derive(Clone, Debug)]
pub(crate) enum Entry {
    Item(MenuItem),
    Role(MenuRole),
    Submenu(Menu),
    Separator,
}
/// A list of items with a title.
#[derive(Clone, Debug)]
#[must_use = "add it to a menu bar"]
pub struct Menu {
    pub(crate) title: String,
    pub(crate) entries: Vec<Entry>,
}
impl Menu {
    /// A menu without items.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            entries: Vec::new(),
        }
    }
    /// The usual menu "Edit", for the text field with the focus.
    pub fn edit() -> Self {
        Self::new("Edit")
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
        Self::new("Window")
            .role(MenuRole::Minimize)
            .role(MenuRole::Zoom)
            .separator()
            .role(MenuRole::CloseWindow)
    }
    fn entry(mut self, entry: Entry) -> Self {
        self.entries.push(entry);
        self
    }
    /// Adds an item.
    pub fn item(self, item: MenuItem) -> Self {
        self.entry(Entry::Item(item))
    }
    /// Adds an item that macOS or a text field knows.
    pub fn role(self, role: MenuRole) -> Self {
        self.entry(Entry::Role(role))
    }
    /// Adds a menu inside of this one.
    pub fn submenu(self, menu: Menu) -> Self {
        self.entry(Entry::Submenu(menu))
    }
    /// Adds a line between groups of items.
    pub fn separator(self) -> Self {
        self.entry(Entry::Separator)
    }
    fn find(&self, fits: &impl Fn(&MenuItem) -> bool) -> Option<&MenuItem> {
        self.entries.iter().find_map(|entry| match entry {
            Entry::Item(item) => fits(item).then_some(item),
            Entry::Submenu(menu) => menu.find(fits),
            Entry::Role(_) | Entry::Separator => None,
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
    pub fn usual() -> Self {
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
    /// The first item that fits, from left to right.
    pub(crate) fn find(&self, fits: impl Fn(&MenuItem) -> bool) -> Option<&MenuItem> {
        let own = self.app.iter().find(|item| fits(item));
        own.or_else(|| self.menus.iter().find_map(|menu| menu.find(&fits)))
    }
}

/// Shows the menus again when a command has another key, or when something else handles it.
#[cfg(all(target_os = "macos", feature = "window"))]
fn follow(menus: &MenuBar) {
    thread_local! {
        static FOLLOWER: RefCell<Option<crate::Entity<()>>> = const { RefCell::new(None) };
    }
    let items = RefCell::new(Vec::new());
    // It visits all items, because none fits.
    menus.find(|item| {
        items
            .borrow_mut()
            .extend(item.command.is_some().then(|| item.clone()));
        false
    });
    let items = items.into_inner();
    let follower = (!items.is_empty()).then(|| {
        let state = move || {
            items
                .iter()
                .map(|i| (i.shortcut(), i.is_on()))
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
    static MENUS: RefCell<Option<MenuBar>> = const { RefCell::new(None) };
    static IS_NEW: Cell<bool> = const { Cell::new(false) };
}
/// The menus, if they changed since the last call.
pub(crate) fn take_new() -> Option<MenuBar> {
    IS_NEW.take().then(|| MENUS.with_borrow(Clone::clone))?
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
        if !item.is_enabled {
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
        let Some(run) = item.run.as_ref().filter(|_| item.is_enabled) else {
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
            None => {}
        }
    }
}
impl<V: 'static> Cx<'_, V> {
    /// Replaces the menus of the application. To change a check mark or a title, set all menus
    /// again.
    ///
    /// Only macOS shows them. The keys of commands work everywhere, also those of items with an own
    /// function.
    ///
    /// ```
    /// use rxui_slice::{Command, Cx, Key, Menu, MenuBar, MenuItem, TestUi, Ui, Value, View};
    ///
    /// struct Page {
    ///     has_grid: Value<bool>,
    ///     grid: Command,
    /// }
    /// impl Page {
    ///     fn set_menus(&mut self, cx: &mut Cx<'_, Self>) {
    ///         let grid = MenuItem::command(&self.grid)
    ///             .checked(self.has_grid.get())
    ///             .on_click(cx.listener(|this: &mut Self, (), cx| {
    ///                 this.has_grid.update(|has| *has = !*has);
    ///                 this.set_menus(cx);
    ///             }));
    ///         cx.set_menus(MenuBar::usual().menu(Menu::new("View").item(grid)));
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
        #[cfg(all(target_os = "macos", feature = "window"))]
        follow(&menus);
        let old = MENUS.replace(Some(menus));
        IS_NEW.set(true);
        // Its listeners can hold values of the application.
        drop(old);
    }
}
