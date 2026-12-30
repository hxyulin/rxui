//! The panels of a dock and the tree of tabs that shows them.
use super::{
    super::split::SplitPosition,
    arrange::Shown,
    layout::{DockLayout, DockNode, DockWindow},
};
use crate::{
    Derived, ElementRef, Entity, Icon, Movable, Prop, ScrollHandle, Side, Text, Value, View,
    WindowHandle, WindowOptions, derive,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    fmt,
    rc::Rc,
};

pub(super) type Name = Rc<str>;
/// The size of a window that no drag decided.
const WINDOW: [f32; 2] = [480., 360.];
type ChangeOptions = Box<dyn Fn(WindowOptions) -> WindowOptions>;

/// A panel of a [`DockState`]: its content, and what its tab shows.
#[must_use = "`DockState::add` takes it"]
pub struct DockPanel {
    pub(super) title: Text,
    pub(super) icon: Prop<Option<Icon>>,
    pub(super) modified: Prop<bool>,
    pub(super) closable: Prop<bool>,
    pub(super) movable: Prop<bool>,
    pub(super) detachable: Prop<bool>,
    pub(super) window: Option<ChangeOptions>,
    window_title: Option<Text>,
    keeps_hidden: bool,
    make: Box<dyn Fn() -> Movable>,
    /// A value, because a panel can hide and show again between two frames. Then only this changes.
    pub(super) content: Value<Movable>,
    was_visible: Cell<bool>,
    pub(super) tab: ElementRef,
}
impl fmt::Debug for DockPanel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DockPanel")
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}
impl PartialEq for DockPanel {
    fn eq(&self, other: &Self) -> bool {
        self.tab == other.tab
    }
}
impl DockPanel {
    /// A panel with this title. The view is built when the panel shows for the first time. It then
    /// keeps its elements, wherever the panel goes.
    ///
    /// The title can be a text, a [`Value`] or a [`Derived`], and so can the other properties.
    pub fn new<V: View>(title: impl Into<Text>, view: &Entity<V>) -> Self {
        let view = view.clone();
        let make = Box::new(move || Movable::new(&view));
        Self {
            title: title.into(),
            icon: None.into(),
            modified: false.into(),
            closable: true.into(),
            movable: true.into(),
            detachable: true.into(),
            window: None,
            window_title: None,
            keeps_hidden: true,
            content: Value::new(make()),
            make,
            was_visible: Cell::new(false),
            tab: ElementRef::new(),
        }
    }
    /// An icon before the title.
    pub fn icon(mut self, icon: impl Into<Prop<Option<Icon>>>) -> Self {
        self.icon = icon.into();
        self
    }
    /// Shows a dot after the title, for changes that are not saved.
    pub fn modified(mut self, is_modified: impl Into<Prop<bool>>) -> Self {
        self.modified = is_modified.into();
        self
    }
    /// Whether the user can close it. The default is `true`.
    pub fn closable(mut self, is_closable: impl Into<Prop<bool>>) -> Self {
        self.closable = is_closable.into();
        self
    }
    /// Whether the user can move it. The default is `true`. Others can still move beside it.
    pub fn movable(mut self, is_movable: impl Into<Prop<bool>>) -> Self {
        self.movable = is_movable.into();
        self
    }
    /// Whether the user can move it into a window of its own. The default is `true`.
    pub fn detachable(mut self, is_detachable: impl Into<Prop<bool>>) -> Self {
        self.detachable = is_detachable.into();
        self
    }
    /// Changes the options of a window that the dock opens for this panel, such as its first size or
    /// its least one:
    ///
    /// ```
    /// # use rxui::{Entity, Ui, View, controls::DockPanel};
    /// # struct Log;
    /// # impl View for Log {
    /// #     fn build(&self, _: &mut Ui<'_, Self>) {}
    /// # }
    /// # let log = Entity::new(Log);
    /// DockPanel::new("Log", &log).window(|options| {
    ///     options.size([900., 500.]).min_size([400., 200.]).saved_as("log")
    /// });
    /// ```
    ///
    /// `f` gets the usual options, with the size that the panel had. A size and a place from
    /// [`DockState::set_layout`] count more than those from `f`, and so does the place where the user
    /// drops the panel. Those of [`WindowOptions::saved_as`] count most. If several panels are in the
    /// window at its start, `f` belongs to the one that shows first there.
    pub fn window(mut self, f: impl Fn(WindowOptions) -> WindowOptions + 'static) -> Self {
        self.window = Some(Box::new(f));
        self
    }
    /// The title of a window of the dock while this panel is the first that shows there. Without it,
    /// that is the title of the panel.
    pub fn window_title(mut self, title: impl Into<Text>) -> Self {
        self.window_title = Some(title.into());
        self
    }
    /// Whether it keeps its elements while another tab shows. The default is `true`. Without them it
    /// needs no memory, and it is built again each time that it shows.
    pub fn keep_hidden(mut self, keeps_hidden: bool) -> Self {
        self.keeps_hidden = keeps_hidden;
        self
    }
}

/// Where [`DockState::move_panel`] puts a panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockTarget<'a> {
    /// Among the tabs that this panel is in, at an index that the moved one has afterwards. An index
    /// after the end means the end.
    Tab(&'a str, usize),
    /// Beside the tabs that this panel is in, which give up half of their room. For the moved panel
    /// itself, it leaves its tabs.
    Beside(&'a str, Side),
    /// The main area. A panel that was there before goes back to its place, and another one to the
    /// place that it has in the default layout.
    Home,
    /// A window of its own.
    Window,
}
/// The same with what is there now.
pub(super) enum To {
    Tab(Rc<Group>, usize),
    Beside(Rc<Group>, Side),
    Home,
    Window([f32; 2], Option<[f32; 2]>),
}

/// A panel in a group. With another panel of this name, it is another tab.
#[derive(Clone, PartialEq)]
pub(super) struct Tab {
    pub name: Name,
    pub panel: Rc<DockPanel>,
}
/// Panels of which one shows.
pub(super) struct Group {
    pub id: u32,
    /// Also closed and unknown ones.
    panels: Value<Vec<Name>>,
    /// The one that the user or the layout chose.
    selected: Value<Option<Name>>,
    /// The ones with a tab.
    pub tabs: Derived<Vec<Tab>>,
    /// The one that shows.
    pub active: Derived<Option<Name>>,
    pub strip: ElementRef,
    /// Space shared by the scrolling tabs and the overflow button.
    pub tab_area: ElementRef,
    pub scroll: ScrollHandle,
    /// A key was the last thing that the strip got.
    pub shows_focus: Value<bool>,
    /// The pointer gives the focus after a press.
    pub is_pressed: Cell<bool>,
    pub has_focus: Cell<bool>,
}
impl PartialEq for Group {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Group {
    pub fn has(&self, name: &str) -> bool {
        self.panels.with(|all| all.iter().any(|p| **p == *name))
    }
    /// Another tab shows if this one goes away.
    fn choose_other(&self, name: &str) {
        if self.active.with(|now| now.as_deref() != Some(name)) {
            return;
        }
        let next = self.tabs.with(|tabs| {
            let at = tabs.iter().position(|tab| *tab.name == *name)?;
            let next = tabs.get(at + 1).or(tabs[..at].last());
            next.map(|tab| tab.name.clone())
        });
        self.selected.set(next);
    }
    fn take(&self, name: &str) {
        self.choose_other(name);
        self.panels.update(|all| all.retain(|p| **p != *name));
    }
    /// The tab before which a panel goes that should have this index afterwards. This comes before any
    /// change, because reading it between two changes would compute everything twice.
    fn tab_after(&self, name: &str, at: usize) -> Option<Name> {
        self.tabs.with(|tabs| {
            let mut others = tabs.iter().filter(|tab| *tab.name != *name);
            others.nth(at).map(|tab| tab.name.clone())
        })
    }
    /// Adds a panel before another one, or at the end.
    fn put(&self, name: &Name, before: Option<Name>) {
        self.panels.update(|all| {
            let at = before.and_then(|before| all.iter().position(|p| *p == before));
            all.insert(at.unwrap_or(all.len()), name.clone());
        });
    }
}
/// Two areas with a bar between them.
pub(super) struct Split {
    pub id: u32,
    is_row: bool,
    pub position: Value<SplitPosition>,
    pub panes: [Node; 2],
}
impl PartialEq for Split {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Split {
    /// 0 for areas side by side.
    pub fn axis(&self) -> usize {
        usize::from(!self.is_row)
    }
}
/// The tree itself does not change. A move makes another one with the same groups.
#[derive(Clone)]
pub(super) enum Node {
    Group(Rc<Group>),
    Split(Rc<Split>),
}
impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Group(a), Self::Group(b)) => Rc::ptr_eq(a, b),
            (Self::Split(a), Self::Split(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}
impl Node {
    fn id(&self) -> u32 {
        match self {
            Self::Group(group) => group.id,
            Self::Split(split) => split.id,
        }
    }
    fn has(&self, id: u32) -> bool {
        match self {
            Self::Split(split) if split.id != id => split.panes.iter().any(|pane| pane.has(id)),
            _ => self.id() == id,
        }
    }
    fn first(&self) -> &Rc<Group> {
        match self {
            Self::Group(group) => group,
            Self::Split(split) => split.panes[0].first(),
        }
    }
    fn group_of(&self, name: &str) -> Option<&Rc<Group>> {
        match self {
            Self::Group(group) => group.has(name).then_some(group),
            Self::Split(split) => split.panes.iter().find_map(|pane| pane.group_of(name)),
        }
    }
    /// The smallest part that has all of these panels that are here.
    fn around(&self, names: &[&str]) -> Option<&Self> {
        let here = |node: &Self| {
            let all = names.iter().filter(|name| node.group_of(name).is_some());
            all.count()
        };
        let count = here(self);
        if let Self::Split(split) = self
            && let Some(pane) = split.panes.iter().find(|pane| here(pane) == count)
        {
            return pane.around(names);
        }
        (count > 0).then_some(self)
    }
    /// Puts something else in the place of a part, or nothing.
    fn replace(&self, id: u32, f: &mut dyn FnMut(&Self) -> Option<Self>) -> Option<Self> {
        if self.id() == id {
            return f(self);
        }
        let Self::Split(split) = self else {
            return Some(self.clone());
        };
        let [first, second] = &split.panes;
        match (first.replace(id, f), second.replace(id, f)) {
            (Some(a), Some(b)) if a == *first && b == *second => Some(self.clone()),
            (Some(a), Some(b)) => Some(Self::Split(Rc::new(Split {
                id: split.id,
                is_row: split.is_row,
                position: split.position.clone(),
                panes: [a, b],
            }))),
            (a, b) => a.or(b),
        }
    }
    fn layout(&self) -> DockNode {
        match self {
            Self::Group(group) => {
                let panels = group.panels.get();
                let selected = group.active.get().or_else(|| group.selected.get());
                let selected = panels.iter().position(|p| Some(p) == selected.as_ref());
                DockNode::Tabs {
                    panels: panels.iter().map(|p| p.to_string()).collect(),
                    selected: selected.unwrap_or(0),
                }
            }
            Self::Split(split) => DockNode::Split {
                is_row: split.is_row,
                position: split.position.get(),
                panes: Box::new(split.panes.each_ref().map(Self::layout)),
            },
        }
    }
}
/// The main area, or a window.
pub(super) struct Area {
    pub id: u32,
    pub root: Value<Node>,
    /// The dock scrolls if it is smaller than its panels can be.
    pub view: ScrollHandle,
    size: Cell<[f32; 2]>,
    position: Cell<Option<[f32; 2]>>,
    /// The size is only a proposal, because no window had it yet.
    pub is_new: Cell<bool>,
    /// The window, while it is open.
    pub handle: RefCell<Option<WindowHandle>>,
}
impl Area {
    fn new(id: u32, root: Node, size: [f32; 2], position: Option<[f32; 2]>) -> Rc<Self> {
        Rc::new(Self {
            id,
            root: Value::new(root),
            view: ScrollHandle::new(),
            size: Cell::new(size),
            position: Cell::new(position),
            is_new: Cell::new(false),
            handle: RefCell::default(),
        })
    }
    /// The size now, or the one that the window should have.
    pub fn size(&self) -> [f32; 2] {
        match self.view.area_size() {
            [0., _] | [_, 0.] => self.size.get(),
            size => size,
        }
    }
    pub fn position(&self) -> Option<[f32; 2]> {
        let handle = self.handle.borrow();
        let now = handle.as_ref().and_then(WindowHandle::position);
        now.or(self.position.get())
    }
    /// Takes the window, whose place stays known.
    pub fn take_window(&self) -> Option<WindowHandle> {
        self.size.set(self.size());
        self.position.set(self.position());
        self.is_new.set(false);
        self.handle.take()
    }
}

/// The panels of a [`dock`](super::dock()) and where they are. A field of the view.
///
/// A clone is another handle to the same state. One dock at a time shows a state.
///
/// The state keeps the views of its panels. A panel that has a handle to the state, or to the view
/// around the dock, needs a [`WeakEntity`](crate::WeakEntity) for that, or both stay forever.
#[derive(Clone)]
pub struct DockState(Rc<Inner>);
struct Inner {
    panels: Value<HashMap<Name, Rc<DockPanel>>>,
    closed: Value<Vec<Name>>,
    main: Rc<Area>,
    windows: Value<Vec<Rc<Area>>>,
    maximized: Value<Option<Name>>,
    default: DockLayout,
    /// The main area when a panel left it.
    homes: RefCell<HashMap<Name, DockNode>>,
    next_id: Cell<u32>,
}
impl PartialEq for DockState {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl PartialEq for Area {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl fmt::Debug for DockState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DockState").field(&self.layout()).finish()
    }
}
impl DockState {
    /// A dock with this layout. [`Self::reset`] goes back to it, and panels that a stored layout
    /// does not know get their place from it.
    pub fn new(default: impl Into<DockLayout>) -> Self {
        let panels = Value::new(HashMap::new());
        let closed = Value::default();
        let empty = new_group(0, &panels, &closed, Vec::new(), None);
        let state = Self(Rc::new(Inner {
            panels,
            closed,
            main: Area::new(0, Node::Group(empty), [0.; 2], None),
            windows: Value::default(),
            maximized: Value::default(),
            default: default.into(),
            homes: RefCell::default(),
            next_id: Cell::new(1),
        }));
        state.reset();
        state
    }
    /// Adds a panel, or replaces the one with this name. It shows where the layout names it. If the
    /// layout does not name it, it waits for [`Self::open`].
    pub fn add(&self, name: impl Into<String>, panel: DockPanel) {
        let name: Name = name.into().into();
        self.0.panels.update(|all| all.insert(name, Rc::new(panel)));
        self.note_hidden();
    }
    /// Ends a panel, and takes it out of the layout. [`Self::close`] only hides one.
    pub fn remove(&self, name: &str) {
        if let Some((area, group)) = self.find(name) {
            group.take(name);
            self.drop_empty(&area, &group);
        }
        self.0.closed.update(|all| all.retain(|p| **p != *name));
        self.0.homes.borrow_mut().remove(name);
        self.0.panels.update(|all| all.remove(name));
        self.note_hidden();
    }
    /// Shows a panel: opens it at the place that it had, and selects its tab. If it is in a window,
    /// that comes to the front. Returns false if there is no such panel.
    pub fn open(&self, name: &str) -> bool {
        let Some(name) = self.name(name) else {
            return false;
        };
        if self.find(&name).is_none() {
            self.send_home(&name);
        }
        self.uncover(&name);
        if let Some((area, _)) = self.find(&name)
            && let Some(window) = &*area.handle.borrow()
        {
            window.focus();
        }
        true
    }
    /// Hides a panel. It keeps its state, and its place for [`Self::open`].
    pub fn close(&self, name: &str) {
        if !self.is_open(name) {
            return;
        }
        if let (Some(name), Some((_, group))) = (self.name(name), self.find(name)) {
            group.choose_other(&name);
            self.0.closed.update(|all| all.push(name));
        }
        self.note_hidden();
    }
    /// Whether the panel has a tab. What runs now follows it.
    pub fn is_open(&self, name: &str) -> bool {
        let group = self.find(name);
        group.is_some_and(|(_, group)| {
            group
                .tabs
                .with(|tabs| tabs.iter().any(|t| *t.name == *name))
        })
    }
    /// Whether the panel is the visible one of its tabs, and no maximized one covers it. What runs
    /// now follows it.
    pub fn is_visible(&self, name: &str) -> bool {
        self.find(name).is_some_and(|(area, group)| {
            let is_covered = area.id == 0 && self.large_group().is_some_and(|g| g != group);
            !is_covered && group.active.with(|now| now.as_deref() == Some(name))
        })
    }
    /// Where all panels are now, for example to store it. What runs now follows it, but not the
    /// places of windows.
    pub fn layout(&self) -> DockLayout {
        let windows = self.0.windows.get();
        let windows = windows.iter().map(|area| DockWindow {
            node: area.root.get().layout(),
            size: area.size(),
            position: area.position(),
        });
        DockLayout {
            main: self.0.main.root.get().layout(),
            windows: windows.collect(),
            closed: (self.0.closed).with(|all| all.iter().map(|p| p.to_string()).collect()),
        }
    }
    /// Shows another layout, for example a stored one. The panels keep their state.
    ///
    /// A name that is there twice counts once. Panels of the default layout that are missing get
    /// their default place, because a layout from an older version of the application does not know
    /// them. To leave out a panel, name it in [`DockLayout::closed`]. If an omitted panel should
    /// always start closed, use [`Self::set_layout_hiding_missing`].
    pub fn set_layout(&self, layout: &DockLayout) {
        self.restore_layout(layout, false);
    }
    /// Like [`Self::set_layout`], but hides default panels omitted from the main area and all
    /// windows. Use this when importing a layout that only lists open panels.
    ///
    /// Each missing panel gets a place for [`Self::open`] and an entry in [`DockLayout::closed`].
    /// Saving [`Self::layout`] preserves that choice even if the next load uses [`Self::set_layout`].
    /// A panel outside the default layout already waits for [`Self::open`] when omitted.
    pub fn set_layout_hiding_missing(&self, layout: &DockLayout) {
        self.restore_layout(layout, true);
    }
    fn restore_layout(&self, layout: &DockLayout, hide_missing: bool) {
        let mut seen = HashSet::new();
        let root = self.node(&layout.main, &mut seen);
        let root = root.unwrap_or_else(|| Node::Group(self.group(Vec::new(), None)));
        let windows = layout.windows.iter().filter_map(|window| {
            let node = self.node(&window.node, &mut seen)?;
            let size = [0, 1].map(|axis| match window.size[axis] {
                size if size.is_finite() && size >= 1. => size,
                _ => WINDOW[axis],
            });
            let position = window.position.filter(|p| p.iter().all(|v| v.is_finite()));
            Some(Area::new(self.id(), node, size, position))
        });
        let windows = windows.collect();
        self.0.main.root.set(root);
        self.0.windows.set(windows);
        self.0.homes.take();
        self.0.maximized.set(None);
        let mut closed: Vec<Name> = Vec::new();
        let mut hide = |name: &str| {
            if !closed.iter().any(|p| **p == *name) {
                closed.push(name.into());
            }
        };
        for name in &layout.closed {
            hide(name);
        }
        for name in self.0.default.panels() {
            if !seen.contains(name) {
                self.send_home(&name.into());
                if hide_missing {
                    hide(name);
                }
            }
        }
        self.0.closed.set(closed);
        self.note_hidden();
    }
    /// Goes back to the default layout.
    pub fn reset(&self) {
        self.set_layout(&self.0.default);
    }
    /// Moves a panel, opens it and selects its tab. Returns false if there is no such panel or place.
    /// This does not ask whether the user can move the panel.
    pub fn move_panel(&self, name: &str, target: DockTarget<'_>) -> bool {
        let group = |of: &str| self.find(of).map(|(_, group)| group);
        let to = match target {
            DockTarget::Tab(of, at) => group(of).map(|group| To::Tab(group, at)),
            DockTarget::Beside(of, side) => group(of).map(|group| To::Beside(group, side)),
            DockTarget::Home => Some(To::Home),
            DockTarget::Window => Some(To::Window(WINDOW, None)),
        };
        to.is_some_and(|to| self.move_to(name, to))
    }
    pub(super) fn move_to(&self, name: &str, to: To) -> bool {
        let Some(name) = self.name(name) else {
            return false;
        };
        let from = self.find(&name);
        let is_alone = |group: &Group| group.has(&name) && group.tabs.with(Vec::len) <= 1;
        let was_home = from.as_ref().is_some_and(|(area, _)| area.id == 0);
        match &to {
            To::Beside(group, _) if is_alone(group) => return false,
            To::Window(..) if cfg!(target_arch = "wasm32") => return false,
            To::Window(..) => {
                if let Some((area, group)) = &from
                    && area.id != 0
                    && is_alone(group)
                    && matches!(area.root.get(), Node::Group(_))
                {
                    self.uncover(&name);
                    return true;
                }
            }
            To::Home if was_home => {
                self.uncover(&name);
                return true;
            }
            _ => {}
        }
        // Only a panel that leaves the main area has to find back.
        let leaves = match &to {
            To::Window(..) => true,
            To::Home => false,
            To::Tab(group, _) | To::Beside(group, _) => {
                (self.0.windows).with(|all| all.iter().any(|w| w.root.get().has(group.id)))
            }
        };
        let before = (was_home && leaves).then(|| self.0.main.root.get().layout());
        let next = match &to {
            To::Tab(group, at) => group.tab_after(&name, *at),
            _ => None,
        };
        if let Some((_, group)) = &from {
            group.take(&name);
        }
        match to {
            To::Tab(group, _) => group.put(&name, next),
            To::Home => self.send_home(&name),
            To::Beside(group, side) => {
                let new = Node::Group(self.group(vec![name.clone()], None));
                let half = SplitPosition::Fraction(0.5);
                let is_row = matches!(side, Side::Left | Side::Right);
                let is_first = matches!(side, Side::Left | Side::Above);
                self.areas().iter().for_each(|area| {
                    let root = area.root.get();
                    let root = root.replace(group.id, &mut |old| {
                        Some(self.split(is_row, half, is_first, new.clone(), old))
                    });
                    root.into_iter().for_each(|root| area.root.set(root));
                });
            }
            To::Window(size, position) => {
                let node = Node::Group(self.group(vec![name.clone()], None));
                let area = Area::new(self.id(), node, size, position);
                area.is_new.set(true);
                self.0.windows.update(|all| all.push(area));
            }
        }
        if let Some((area, group)) = from {
            self.drop_empty(&area, &group);
        }
        match before {
            Some(before) => drop(self.0.homes.borrow_mut().insert(name.clone(), before)),
            None if !leaves => drop(self.0.homes.borrow_mut().remove(&name)),
            None => {}
        }
        self.0.maximized.set(None);
        self.uncover(&name);
        true
    }
    /// The panel that covers the main area with its tabs.
    pub fn maximized(&self) -> Option<String> {
        let name = self.0.maximized.get();
        name.map(|name| name.to_string())
    }
    /// Shows a panel of the main area in all of its room, or all of them again. The layout does not
    /// have this. A move, and [`Self::open`] for a panel that is covered, end it.
    pub fn set_maximized(&self, name: Option<&str>) {
        let place = name.and_then(|name| Some((self.name(name)?, self.find(name)?)));
        match place {
            Some((name, (area, _))) if area.id == 0 => {
                self.uncover(&name);
                self.0.maximized.set(Some(name));
            }
            _ => self.0.maximized.set(None),
        }
        self.note_hidden();
    }

    fn id(&self) -> u32 {
        let id = self.0.next_id.get();
        self.0.next_id.set(id + 1);
        id
    }
    fn group(&self, panels: Vec<Name>, selected: Option<Name>) -> Rc<Group> {
        new_group(self.id(), &self.0.panels, &self.0.closed, panels, selected)
    }
    fn split(
        &self,
        is_row: bool,
        position: SplitPosition,
        is_first: bool,
        new: Node,
        old: &Node,
    ) -> Node {
        let position = match position {
            SplitPosition::Fraction(part) if part.is_finite() => {
                SplitPosition::Fraction(part.clamp(0., 1.))
            }
            SplitPosition::Pixels(size) if size.is_finite() => SplitPosition::Pixels(size.max(0.)),
            _ => SplitPosition::Fraction(0.5),
        };
        Node::Split(Rc::new(Split {
            id: self.id(),
            is_row,
            position: Value::new(position),
            panes: match is_first {
                true => [new, old.clone()],
                false => [old.clone(), new],
            },
        }))
    }
    fn node(&self, layout: &DockNode, seen: &mut HashSet<String>) -> Option<Node> {
        match layout {
            DockNode::Tabs { panels, selected } => {
                let chosen = panels.get(*selected).map(|p| p.as_str().into());
                let mut new = panels.clone();
                new.retain(|panel| seen.insert(panel.clone()));
                let new: Vec<Name> = new.into_iter().map(Into::into).collect();
                (!new.is_empty()).then(|| Node::Group(self.group(new, chosen)))
            }
            DockNode::Split {
                is_row,
                position,
                panes,
            } => {
                let [first, second] = &**panes;
                match (self.node(first, seen), self.node(second, seen)) {
                    (Some(a), Some(b)) => Some(self.split(*is_row, *position, true, a, &b)),
                    (a, b) => a.or(b),
                }
            }
        }
    }
    fn name(&self, name: &str) -> Option<Name> {
        (self.0.panels).with(|all| all.get_key_value(name).map(|(name, _)| name.clone()))
    }
    fn areas(&self) -> Vec<Rc<Area>> {
        let mut all = vec![self.0.main.clone()];
        self.0.windows.with(|w| all.extend(w.iter().cloned()));
        all
    }
    pub(super) fn find(&self, name: &str) -> Option<(Rc<Area>, Rc<Group>)> {
        self.areas().into_iter().find_map(|area| {
            let group = area.root.with(|root| root.group_of(name).cloned())?;
            Some((area, group))
        })
    }
    /// Opens a panel that has a place, and selects it.
    pub(super) fn uncover(&self, name: &Name) {
        if self.0.closed.with(|all| all.contains(name)) {
            self.0.closed.update(|all| all.retain(|p| p != name));
        }
        if let Some((area, group)) = self.find(name) {
            group.selected.set(Some(name.clone()));
            if area.id == 0 && self.large_group().is_some_and(|large| large != group) {
                self.0.maximized.set(None);
            }
        }
        self.note_hidden();
    }
    /// Panels that do not want to stay while they are hidden start anew.
    fn note_hidden(&self) {
        let all = self.0.panels.with(|all| {
            let all = all.iter().filter(|(_, panel)| !panel.keeps_hidden);
            all.map(|(name, panel)| (name.clone(), panel.clone()))
                .collect::<Vec<_>>()
        });
        for (name, panel) in all {
            let is_visible = self.is_visible(&name);
            if panel.was_visible.replace(is_visible) && !is_visible {
                panel.content.set((panel.make)());
            }
        }
    }
    /// Removes a group without panels, and a window without groups.
    fn drop_empty(&self, area: &Rc<Area>, group: &Group) {
        if group.panels.with(|all| !all.is_empty()) {
            return;
        }
        match area.root.get().replace(group.id, &mut |_| None) {
            Some(root) => area.root.set(root),
            None if area.id == 0 => {}
            None => self.0.windows.update(|all| all.retain(|a| a != area)),
        }
    }
    /// Gives a panel without a place one in the main area.
    fn send_home(&self, name: &Name) {
        let main = self.0.main.root.get();
        let home = self.0.homes.borrow_mut().remove(name);
        let known = home.iter().chain([&self.0.default.main]);
        let new = known
            .filter(|from| from.panels().contains(&&**name))
            .find_map(|from| self.place_like(from, name, &main));
        match new {
            Some(new) => self.0.main.root.set(new),
            None => main.first().put(name, None),
        }
    }
    /// Puts a panel where it is in `from`: among the same tabs, or beside what was beside it.
    fn place_like(&self, from: &DockNode, name: &Name, main: &Node) -> Option<Node> {
        match from {
            DockNode::Tabs { panels, .. } => {
                let at = panels.iter().position(|p| **p == **name)?;
                let near = panels[at..].iter().chain(panels[..at].iter().rev());
                let group = near.into_iter().find_map(|p| main.group_of(p))?;
                group.panels.update(|all| {
                    // Before the first one that comes after it there.
                    let is_later = |p: &Name| panels[at..].iter().any(|later| **later == **p);
                    let at = all.iter().position(is_later).unwrap_or(all.len());
                    all.insert(at, name.clone());
                });
                Some(main.clone())
            }
            DockNode::Split {
                is_row,
                position,
                panes,
            } => {
                let at = panes.iter().position(|p| p.panels().contains(&&**name))?;
                self.place_like(&panes[at], name, main).or_else(|| {
                    let around = main.around(&panes[1 - at].panels())?;
                    let new = Node::Group(self.group(vec![name.clone()], None));
                    main.replace(around.id(), &mut |old| {
                        Some(self.split(*is_row, *position, at == 0, new.clone(), old))
                    })
                })
            }
        }
    }
    /// The group that covers the main area.
    fn large_group(&self) -> Option<Rc<Group>> {
        let name = self.0.maximized.get()?;
        let root = self.0.main.root.get();
        let group = root.group_of(&name)?;
        let is_open = group.tabs.with(|tabs| tabs.iter().any(|t| t.name == name));
        is_open.then(|| group.clone())
    }

    /// For `ui.keep`.
    pub(super) fn address(&self) -> usize {
        Rc::as_ptr(&self.0).addr()
    }
    pub(super) fn main(&self) -> &Rc<Area> {
        &self.0.main
    }
    pub(super) fn windows(&self) -> &Value<Vec<Rc<Area>>> {
        &self.0.windows
    }
    /// The panel with a name. What runs now follows all of them.
    pub(super) fn panel(&self, name: &str) -> Option<Rc<DockPanel>> {
        self.0.panels.with(|all| all.get(name).cloned())
    }
    pub(super) fn has(&self, name: &str, f: impl FnOnce(&DockPanel) -> &Prop<bool>) -> bool {
        self.panel(name).is_some_and(|panel| f(&panel).get())
    }
    pub(super) fn title(&self, name: &str) -> String {
        let panel = self.panel(name);
        panel.map_or(String::new(), |panel| panel.title.get())
    }
    pub(super) fn window_title(&self, name: &str) -> String {
        let panel = self.panel(name);
        let title = |panel: &DockPanel| panel.window_title.as_ref().unwrap_or(&panel.title).get();
        panel.map_or(String::new(), |panel| title(&panel))
    }
    /// What an area shows.
    pub(super) fn shown(&self, area: &Area) -> Option<Shown> {
        let has_tabs = |group: &Group| group.tabs.with(|tabs| !tabs.is_empty());
        match self.large_group().filter(|_| area.id == 0) {
            Some(large) => Some(Shown::Group(large)),
            None => Shown::new(&area.root.get(), &has_tabs),
        }
    }
    /// Brings everything from a window into the main area.
    pub(super) fn end_window(&self, id: u32) {
        let mut windows = self.0.windows.get();
        let Some(at) = windows.iter().position(|area| area.id == id) else {
            return;
        };
        let node = windows.remove(at).root.get().layout();
        self.0.windows.set(windows);
        // Those before a panel come first, so that it finds them.
        for name in node.panels() {
            self.send_home(&name.into());
        }
        self.note_hidden();
    }
}
fn new_group(
    id: u32,
    all: &Value<HashMap<Name, Rc<DockPanel>>>,
    closed: &Value<Vec<Name>>,
    panels: Vec<Name>,
    selected: Option<Name>,
) -> Rc<Group> {
    let (panels, selected) = (Value::new(panels), Value::new(selected));
    let tabs: Derived<Vec<Tab>> = derive({
        let (all, closed, panels) = (all.clone(), closed.clone(), panels.clone());
        move || {
            let tab = |name: &Name| {
                let panel = all.with(|all| all.get(name).cloned())?;
                let name = name.clone();
                Some(Tab { name, panel })
            };
            let is_open = |name: &&Name| closed.with(|closed| !closed.contains(name));
            panels.with(|panels| panels.iter().filter(is_open).filter_map(tab).collect())
        }
    });
    let active = derive({
        let (tabs, selected) = (tabs.clone(), selected.clone());
        move || {
            tabs.with(|tabs| {
                let chosen = selected.with(|s| tabs.iter().find(|t| Some(&t.name) == s.as_ref()));
                chosen.or(tabs.first()).map(|tab| tab.name.clone())
            })
        }
    });
    Rc::new(Group {
        id,
        panels,
        selected,
        tabs,
        active,
        strip: ElementRef::new(),
        tab_area: ElementRef::measured(),
        scroll: ScrollHandle::new(),
        shows_focus: Value::default(),
        is_pressed: Cell::default(),
        has_focus: Cell::default(),
    })
}
