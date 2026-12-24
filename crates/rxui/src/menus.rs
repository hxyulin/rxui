//! One description for every menu: the macOS and Windows menu bars, the menu bar in
//! a window, menu buttons and context menus.
//!
//! A command item keeps the command's identity, never a view callback. Its caption,
//! availability, check mark and shortcut come from the nearest live action whenever
//! the menu is shown, and choosing it runs that action. Without a live action the
//! item shows its fallback caption, disabled.
use crate::commands::{Action, MenuMark};
use crate::{Command, CommandAction, CommandId, CommandInfo, Icon, Listener, Shortcut};
use std::{collections::HashMap, rc::Rc};

/// A menu bar: the menus of [`menu_bar`](crate::menu_bar) and of
/// `Application::menu_bar`.
///
/// ```
/// use rxui::{prelude::*, standard_commands::*};
/// struct Save; impl Command for Save {}
/// struct ShowTree; impl Command for ShowTree {}
/// fn menus() -> MenuBar {
///     MenuBar::new()
///         .application_menu(Menu::new("App").command::<Quit>("Quit"))
///         .menu(Menu::new("File").command::<Save>("Save").command::<CloseWindow>("Close"))
///         .menu(Menu::new("Edit").command::<Copy>("Copy").command::<Paste>("Paste"))
///         .menu(Menu::new("View").command::<ShowTree>("Tree"))
/// }
/// ```
#[derive(Clone, Default)]
pub struct MenuBar {
    pub(crate) application: Option<Menu>,
    pub(crate) menus: Vec<Menu>,
}
impl MenuBar {
    /// Creates an empty menu bar.
    pub fn new() -> Self {
        Self::default()
    }
    /// The macOS application menu, before every other menu. It is left out
    /// elsewhere, so commands such as Quit also need a place in another menu there.
    /// Its displayed title comes from the app bundle.
    pub fn application_menu(mut self, menu: Menu) -> Self {
        self.application = Some(menu);
        self
    }
    /// Appends a menu.
    pub fn menu(mut self, menu: Menu) -> Self {
        self.menus.push(menu);
        self
    }
}

/// A titled list of items: a menu of a [`MenuBar`], a submenu, a context menu or the
/// menu of a button.
///
/// Separators at either end or next to each other collapse, so groups can be added
/// conditionally.
///
/// ```
/// use rxui::prelude::*;
/// struct Rename; impl Command for Rename {}
/// # fn moving(targets: &[&str]) -> Menu {
/// Menu::new("Chart")
///     .command::<Rename>("Rename")
///     .separator()
///     .submenu(Menu::new("Move to").items(targets.iter().map(|t| MenuItem::new(*t))))
/// # }
/// ```
#[derive(Clone)]
pub struct Menu {
    pub(crate) title: String,
    entries: Vec<Entry>,
}
#[derive(Clone)]
pub(crate) enum Entry {
    Item(Box<MenuItem>),
    Separator,
    Section(String),
    Submenu(Rc<Menu>),
    #[cfg_attr(
        not(all(feature = "native-menus", target_os = "macos")),
        allow(dead_code)
    )]
    Role(NativeMenuRole),
}
impl Menu {
    /// Creates an empty menu. The title names it in a menu bar, as a submenu and for
    /// assistive technology. It is literal: an ampersand is not a mnemonic.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            entries: Vec::new(),
        }
    }
    fn entry(mut self, entry: Entry) -> Self {
        self.entries.push(entry);
        self
    }
    /// Appends an item: a [`MenuItem`], or a `&CommandAction` that the item runs.
    pub fn item(self, item: impl Into<MenuItem>) -> Self {
        self.entry(Entry::Item(Box::new(item.into())))
    }
    /// Appends items.
    pub fn items(self, items: impl IntoIterator<Item = impl Into<MenuItem>>) -> Self {
        items.into_iter().fold(self, Self::item)
    }
    /// Appends an item for a typed command; short for [`MenuItem::command`].
    pub fn command<C: Command>(self, fallback: impl Into<String>) -> Self {
        self.item(MenuItem::command::<C>(fallback))
    }
    /// Appends a line between groups of items.
    pub fn separator(self) -> Self {
        self.entry(Entry::Separator)
    }
    /// Appends a heading for the items after it.
    pub fn section(self, title: impl Into<String>) -> Self {
        self.entry(Entry::Section(title.into()))
    }
    /// Appends a submenu. It is disabled while it has no items.
    pub fn submenu(self, menu: Menu) -> Self {
        self.entry(Entry::Submenu(Rc::new(menu)))
    }
    /// Appends an item that macOS manages. Other menu bars, and menus in a window,
    /// leave it out.
    pub fn role(self, role: NativeMenuRole) -> Self {
        self.entry(Entry::Role(role))
    }
    /// The entries to show, without roles unless `roles`, and without separators that
    /// separate nothing.
    pub(crate) fn entries(&self, roles: bool) -> Vec<&Entry> {
        let mut shown: Vec<&Entry> = Vec::new();
        for entry in &self.entries {
            match entry {
                Entry::Role(_) if !roles => {}
                Entry::Separator if matches!(shown.last(), None | Some(Entry::Separator)) => {}
                entry => shown.push(entry),
            }
        }
        if matches!(shown.last(), Some(Entry::Separator)) {
            shown.pop();
        }
        shown
    }
    /// Collects the live commands of this menu and its submenus.
    pub(crate) fn commands(&self, ids: &mut Vec<CommandId>) {
        for entry in &self.entries {
            match entry {
                Entry::Item(item) => {
                    if let Run::Live(id) = item.run {
                        ids.push(id);
                    }
                }
                Entry::Submenu(menu) => menu.commands(ids),
                _ => {}
            }
        }
    }
}

/// What choosing an item does.
#[derive(Clone)]
pub(crate) enum Run {
    Nothing,
    /// The action that currently handles this command.
    Live(CommandId),
    /// This action, wherever the focus is.
    Action(Action),
    Click(Listener<crate::ClickEvent>),
}

/// One item of a [`Menu`].
///
/// ```
/// use rxui::prelude::*;
/// struct Chart { grid: bool, scale: usize }
/// impl View for Chart {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         menu_button(cx, button("Options"), || {
///             let scales = ["Linear", "Logarithmic"].into_iter().enumerate();
///             Menu::new("Options")
///                 .item(MenuItem::new("Grid")
///                     .checked(self.grid)
///                     .on_click(cx.listener(|s, _, _| s.grid = !s.grid)))
///                 .section("Scale")
///                 .items(scales.map(|(index, name)| MenuItem::new(name)
///                     .radio(self.scale == index)
///                     .on_click(cx.listener(move |s, _, _| s.scale = index))))
///         })
///     }
/// }
/// ```
#[derive(Clone)]
#[must_use = "add the item to a menu"]
pub struct MenuItem {
    pub(crate) label: String,
    pub(crate) enabled: bool,
    pub(crate) icon: Option<Icon>,
    pub(crate) danger: bool,
    mark: Option<MenuMark>,
    shortcut: Option<Shortcut>,
    pub(crate) run: Run,
}
impl MenuItem {
    /// An item with a caption. Give it an action with [`Self::on_click`].
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            enabled: true,
            icon: None,
            danger: false,
            mark: None,
            shortcut: None,
            run: Run::Nothing,
        }
    }
    /// An item for a typed command. The action that handles the command where the
    /// focus is supplies the caption, availability, mark and shortcut. The fallback
    /// caption is shown, disabled, while nothing handles it.
    pub fn command<C: Command>(fallback: impl Into<String>) -> Self {
        Self {
            run: Run::Live(CommandId::of::<C>()),
            ..Self::new(fallback)
        }
    }
    /// Shows an icon before the caption. A checked item shows its mark there instead.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Shows this shortcut after the caption. This does not bind it. A
    /// command shows its shortcut from the [`Keymap`](crate::Keymap) instead, if it
    /// has one. A native menu bar shows only shortcuts that are bound.
    pub fn shortcut(mut self, shortcut: Shortcut) -> Self {
        self.shortcut = Some(shortcut);
        self
    }
    /// Whether the item can be chosen.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    /// Makes this an on/off item and shows a check mark while it is on.
    pub fn checked(mut self, checked: bool) -> Self {
        self.mark = Some(MenuMark::Check(checked));
        self
    }
    /// Makes this one choice of a group and shows a dot on the current one.
    pub fn radio(mut self, chosen: bool) -> Self {
        self.mark = Some(MenuMark::Radio(chosen));
        self
    }
    /// Paints a destructive item in [`ThemeColor::Danger`](crate::ThemeColor::Danger).
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    /// Runs `listener` when the item is chosen, after the menu closes. A native menu
    /// bar runs commands only and shows such an item disabled. A second call adds a
    /// listener. On an item that runs a command, the listener takes the command's place.
    pub fn on_click(mut self, listener: Listener<crate::ClickEvent>) -> Self {
        let mut click = match self.run {
            Run::Click(first) => Some(first),
            Run::Nothing | Run::Live(_) | Run::Action(_) => None,
        };
        Listener::append(&mut click, listener);
        self.run = click.map_or(Run::Nothing, Run::Click);
        self
    }
    /// The command a native menu bar runs for this item.
    #[cfg_attr(
        not(all(feature = "native-menus", any(target_os = "macos", windows))),
        allow(dead_code)
    )]
    pub(crate) fn command_id(&self) -> Option<CommandId> {
        match &self.run {
            Run::Live(id) => Some(*id),
            Run::Action(action) => Some(CommandId(action.kind)),
            Run::Nothing | Run::Click(_) => None,
        }
    }
    /// What the item shows, given the live state of the commands.
    pub(crate) fn info(&self, live: &HashMap<CommandId, CommandInfo>) -> CommandInfo {
        match &self.run {
            Run::Live(id) => self.live_info(live.get(id).cloned()),
            Run::Action(action) => {
                self.live_info(Some(action.info(action.shortcut().into_iter().collect())))
            }
            Run::Nothing | Run::Click(_) => self.live_info(Some(CommandInfo {
                label: self.label.clone(),
                enabled: true,
                shortcuts: Vec::new(),
                mark: None,
            })),
        }
    }
    /// What the item shows for the state of its command; None if nothing handles it.
    pub(crate) fn live_info(&self, live: Option<CommandInfo>) -> CommandInfo {
        let mut info = live.unwrap_or_else(|| CommandInfo {
            label: self.label.clone(),
            enabled: false,
            shortcuts: Vec::new(),
            mark: None,
        });
        info.enabled &= self.enabled;
        info.mark = self.mark.or(info.mark);
        if info.shortcuts.is_empty() {
            info.shortcuts.extend(self.shortcut.clone());
        }
        info
    }
}
impl<C: Command> From<&CommandAction<C>> for MenuItem {
    /// An item that runs this action, wherever the focus is.
    fn from(action: &CommandAction<C>) -> Self {
        Self {
            run: Run::Action(action.action.clone()),
            ..Self::new(action.caption())
        }
    }
}
/// The shortcut a menu in a window shows for a command. Every such label comes from
/// here.
pub(crate) fn shown_shortcut(info: &CommandInfo) -> Option<&Shortcut> {
    info.shortcuts.first()
}

/// System-managed macOS application menu roles.
///
/// Editing, closing and quitting are [`standard_commands`](crate::standard_commands)
/// instead, so controls and the application's close and quit hooks still decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeMenuRole {
    /// Standard About panel using native application metadata.
    About,
    /// System Services submenu.
    Services,
    /// Hides this application.
    Hide,
    /// Hides other applications.
    HideOthers,
    /// Reveals all applications.
    ShowAll,
}
