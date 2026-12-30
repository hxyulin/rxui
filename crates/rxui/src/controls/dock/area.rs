//! The room of a dock in one window.
use super::{
    super::{menu::context_menu, split::SplitPosition},
    arrange::{Arrangement, Bar, Shown},
    layout::DockLayout,
    state::{Area, DockState, Group, Name, Split, To},
};
use crate::{
    Align, Binding, Color, Content, Cursor, Cx, Derived, DragEvent, ElementRef, Entity, Key,
    KeyEvent, Listener, Menu, MenuItem, PointerButton, Role, ScrollAxes, ScrollBars, Sender, Side,
    StandardText, Ui, Value, View, WindowHandle, WindowOptions, derive, theme,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// How far an arrow key moves a bar.
const KEY_STEP: f32 = 16.;
/// The part of a panel at each side where a drop takes half of it.
const EDGE: f32 = 0.25;
/// Where the pointer holds a new window.
const HOLD: [f32; 2] = [40., 12.];

pub(super) type TabMenu = Rc<dyn Fn(&str, Menu) -> Menu>;
pub(super) type TabContent = Rc<dyn Fn(&str) -> Option<Content>>;
pub(super) type TabActions = Rc<dyn Fn(&str) -> Vec<MenuItem>>;
/// What the application wrote for the dock.
pub(super) struct Settings {
    pub state: DockState,
    pub least: [f32; 2],
    pub divider: f32,
    pub tab_height: crate::Size,
    pub empty: Option<Content>,
    pub menu: Option<TabMenu>,
    pub actions: Option<TabActions>,
    pub tab_content: Option<TabContent>,
    pub close: Option<Listener<String>>,
    pub commit: Option<Listener<DockLayout>>,
}
/// A panel that the user drags by its tab.
pub(super) struct Dragged {
    pub state: DockState,
    pub name: Name,
    /// The area where it is.
    pub area: u32,
}
/// Where the panel goes that the user holds.
#[derive(Clone, PartialEq)]
pub(super) enum Mark {
    /// Before this tab.
    Tab(Name),
    /// After the last tab of a group.
    End(u32),
    /// Beside a group, or among its tabs.
    Room(u32, Option<Side>),
}
#[derive(Clone, Copy, PartialEq)]
struct Held {
    split: u32,
    first: f32,
    before: SplitPosition,
}
/// What an area keeps while its control is made again.
#[derive(Clone)]
pub(super) struct Parts {
    shown: Derived<Option<Shown>>,
    pub places: Derived<Arrangement>,
    groups: Derived<Vec<Rc<Group>>>,
    splits: Derived<Vec<Rc<Split>>>,
    held: Value<Option<Held>>,
    pub mark: Value<Option<Mark>>,
    menu_at: Value<Option<[f32; 2]>>,
    menu_for: Value<Option<Name>>,
    /// The groups before the last change.
    before: Rc<RefCell<Vec<Rc<Group>>>>,
    /// The window of this area.
    window: Rc<RefCell<Option<WindowHandle>>>,
    /// The outermost element. The other windows continue with commands there.
    dock: ElementRef,
    /// The windows that the main area has opened, and how they tell their end.
    opened: Rc<RefCell<Vec<Rc<Area>>>>,
    ended: Rc<RefCell<Option<Sender<u32>>>>,
    is_known: Rc<Cell<bool>>,
}
impl Parts {
    pub fn new(set: &Settings, area: &Rc<Area>) -> Self {
        let shown = derive({
            let (state, area) = (set.state.clone(), area.clone());
            move || state.shown(&area)
        });
        let places = derive({
            let (shown, area, least, divider) =
                (shown.clone(), area.clone(), set.least, set.divider);
            move || {
                let size = area.view.area_size();
                shown.with(|shown| Arrangement::new(shown.as_ref(), size, least, divider))
            }
        });
        Self {
            groups: shown.derive(|shown| shown.as_ref().map_or(Vec::new(), Shown::groups)),
            splits: shown.derive(|shown| shown.as_ref().map_or(Vec::new(), Shown::splits)),
            shown,
            places,
            held: Value::default(),
            mark: Value::default(),
            menu_at: Value::default(),
            menu_for: Value::default(),
            before: Rc::default(),
            dock: ElementRef::new(),
            window: Rc::default(),
            opened: Rc::default(),
            ended: Rc::default(),
            is_known: Rc::default(),
        }
    }
}
/// The main area of a dock, or the content of one of its windows.
pub(super) struct AreaView {
    pub set: Rc<Settings>,
    pub state: DockState,
    pub area: Rc<Area>,
    pub parts: Parts,
    /// Tells the main area that the window is gone.
    end: Option<Sender<u32>>,
}
impl Drop for AreaView {
    fn drop(&mut self) {
        if let Some(end) = &self.end {
            // Without a main area, the application ends, and the layout stays as it is.
            let _ = end.send(self.area.id);
        }
    }
}
impl View for AreaView {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        self.show(ui);
    }
}
impl AreaView {
    pub fn new(set: Rc<Settings>, area: Rc<Area>, parts: Parts) -> Self {
        Self {
            state: set.state.clone(),
            set,
            area,
            parts,
            end: None,
        }
    }
    fn is_main(&self) -> bool {
        self.area.id == 0
    }
    pub fn show(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(Self::start);
        if self.is_main() {
            ui.on_unmount(|this, _| this.close_windows(|_| false));
        }
        let dock = ui.stack().reference(&self.parts.dock);
        dock.fill().clip().show(|ui| {
            // It only tells the size of the dock. The panels are not inside, because a scroll area
            // prepares what is outside of its view.
            ui.scroll()
                .scroll_handle(&self.area.view)
                .bars(ScrollBars::None)
                .pointer_events(false)
                .accessibility_hidden(true)
                .fill()
                .show(|_| {});
            let is_small = self.parts.places.derive(|places| places.is_small);
            ui.part(move |this, ui| {
                if is_small.get() {
                    let scroll = ui.scroll().axes(ScrollAxes::Both);
                    scroll.fill().show(|ui| {
                        ui.stack()
                            .bind_width(|this| this.parts.places.with(|p| p.size[0]))
                            .bind_height(|this| this.parts.places.with(|p| p.size[1]))
                            .show(|ui| this.show_all(ui));
                    });
                } else {
                    let all = ui.stack().fill();
                    all.show(|ui| this.show_all(ui));
                }
            });
        });
        ui.when_some(&self.parts.menu_for, |this, name, ui| {
            let menu = this.tab_menu(name, ui);
            if !menu.entries().is_empty() {
                ui.add_keyed(name, context_menu(&this.parts.menu_at, &menu));
            }
        });
    }
    fn show_all(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.parts.groups.with(Vec::is_empty),
            |this, ui| {
                let room = ui.stack().fill();
                room.on_drag_over(|this, e: &DragEvent<Dragged>, cx| {
                    if !this.takes(&e.payload) {
                        cx.prevent_default();
                    }
                })
                .on_drop(|this, e: &DragEvent<Dragged>, _| {
                    this.state.move_to(&e.payload.name, To::Home);
                    this.commit();
                })
                .show(|ui| {
                    if let Some(content) = &this.set.empty {
                        ui.insert(content);
                    }
                });
            },
        );
        ui.each_by(
            &self.parts.groups,
            |group| group.id,
            |ui| {
                let place =
                    |this: &Self, group: &Group| this.parts.places.with(|p| p.group(group.id));
                ui.stack()
                    .bind_offset(move |this, group| {
                        let [x, y, ..] = place(this, group);
                        [x, y]
                    })
                    .bind_width(move |this, group| place(this, group)[2])
                    .bind_height(move |this, group| place(this, group)[3])
                    .show(|ui| {
                        ui.part(|this, group, ui| this.group(group, ui));
                    });
            },
        );
        ui.each_by(
            &self.parts.splits,
            |split| split.id,
            |ui| {
                ui.part(|this, split, ui| this.bar(split, ui));
            },
        );
        // Where a drop puts the panel. It is always there, so a step of the drag makes no elements.
        let room = self.room();
        let [x, y, color, line] = [(); 4].map(|()| room.clone());
        ui.block()
            .pointer_events(false)
            .bind_offset(move |_| x.with(|room| room.map_or([0.; 2], |[x, y, ..]| [x, y])))
            .bind_width(move |_| room.with(|room| room.map_or(0., |room| room[2])))
            .bind_height(move |_| y.with(|room| room.map_or(0., |room| room[3])))
            .border(1.)
            .bind_border_color(move |_| match line.with(Option::is_some) {
                true => theme::ACCENT,
                false => Color::NONE,
            })
            .bind_background(move |_| match color.with(Option::is_some) {
                true => theme::ACCENT_SUBTLE,
                false => Color::NONE,
            });
    }
    /// The room that the panel gets if the user drops it now.
    fn room(&self) -> Derived<Option<[f32; 4]>> {
        let (mark, places) = (self.parts.mark.clone(), self.parts.places.clone());
        let divider = self.set.divider;
        derive(move || {
            let Some(Mark::Room(group, side)) = mark.get() else {
                return None;
            };
            let [x, y, w, h] = places.with(|p| p.group(group));
            let [half_w, half_h] = [w, h].map(|size| ((size - divider).max(0.) / 2.).round());
            Some(match side {
                None => [x, y, w, h],
                Some(Side::Left) => [x, y, half_w, h],
                Some(Side::Right) => [x + half_w + divider, y, (w - half_w - divider).max(0.), h],
                Some(Side::Above) => [x, y, w, half_h],
                Some(Side::Below) => [x, y + half_h + divider, w, (h - half_h - divider).max(0.)],
            })
        })
    }

    fn group(&self, group: &Rc<Group>, ui: &mut Ui<'_, Self>) {
        let (keys, over, drop) = (group.clone(), group.clone(), group.clone());
        let shown = group.clone();
        let title = derive({
            let (group, state) = (group.clone(), self.state.clone());
            move || (group.active.get()).map_or(String::new(), |name| state.title(&name))
        });
        ui.column()
            .fill()
            .on_key(move |this, e, cx| {
                if this.group_key(&keys, e, cx) {
                    cx.prevent_default();
                    cx.stop_propagation();
                }
            })
            .show(|ui| {
                self.strip(group, title.clone(), ui);
                ui.stack()
                    .fill()
                    .clip()
                    .accessibility_role(Role::TabPanel)
                    .accessibility_label(title)
                    .on_drag_over(move |this, e: &DragEvent<Dragged>, cx| {
                        let place = this.place(&over, e, cx);
                        if place.is_none() {
                            cx.prevent_default();
                        }
                        this.parts
                            .mark
                            .set(place.map(|side| Mark::Room(over.id, side)));
                    })
                    .on_drag_leave(|this, _| this.parts.mark.set(None))
                    .on_drop(move |this, e: &DragEvent<Dragged>, cx| {
                        match this.place(&drop, e, cx) {
                            Some(Some(side)) => this.take(e, To::Beside(drop.clone(), side)),
                            Some(None) => this.take(e, To::Tab(drop.clone(), usize::MAX)),
                            None => {}
                        }
                    })
                    .show(|ui| {
                        ui.part(move |this, ui| {
                            let name = shown.active.get();
                            if let Some(panel) = name.and_then(|name| this.state.panel(&name)) {
                                ui.movable(&panel.content.get());
                            }
                        });
                    });
            });
    }
    /// Whether a panel can come into this area.
    pub fn takes(&self, dragged: &Dragged) -> bool {
        dragged.state == self.state
            && (dragged.area == self.area.id
                || self.is_main()
                || self.state.has(&dragged.name, |panel| &panel.detachable))
    }
    /// Where a panel goes that the user drops on the content of a group: near an edge it gets half of
    /// the room, and else it becomes a tab.
    fn place(
        &self,
        group: &Group,
        e: &DragEvent<Dragged>,
        cx: &Cx<'_, Self>,
    ) -> Option<Option<Side>> {
        let has = group.has(&e.payload.name);
        if !self.takes(&e.payload) || has && group.tabs.with(Vec::len) <= 1 {
            return None;
        }
        let [_, _, width, height] = cx.element_rect()?;
        let [x, y] = [e.local[0] / width, e.local[1] / height];
        let [_, _, all_width, all_height] = self.parts.places.with(|p| p.group(group.id));
        // A panel that is alone in its tabs leaves its own room.
        let from = self.state.find(&e.payload.name);
        let is_alone = from.is_some_and(|(_, from)| from.tabs.with(Vec::len) == 1);
        let size = [all_width, all_height];
        let has_room = [0, 1]
            .map(|axis| is_alone || size[axis] >= 2. * self.set.least[axis] + self.set.divider);
        let edges = [
            (x, Side::Left, has_room[0]),
            (1. - x, Side::Right, has_room[0]),
            (y, Side::Above, has_room[1]),
            (1. - y, Side::Below, has_room[1]),
        ];
        let near = edges
            .into_iter()
            .filter(|(at, _, fits)| *at < EDGE && *fits);
        match near.min_by(|a, b| a.0.total_cmp(&b.0)) {
            Some((_, side, _)) => Some(Some(side)),
            None => (!has).then_some(None),
        }
    }
    pub fn take(&self, e: &DragEvent<Dragged>, to: To) {
        self.parts.mark.set(None);
        if self.takes(&e.payload) && self.state.move_to(&e.payload.name, to) {
            self.commit();
        }
    }
    /// Gives a panel a window of its own where the user released it.
    pub fn detach(&self, group: &Group, e: &DragEvent<Dragged>) {
        let name = &e.payload.name;
        if !self.state.has(name, |panel| &panel.detachable) {
            return;
        }
        let window = self.parts.window.borrow();
        let window = window.as_ref().and_then(WindowHandle::position);
        let position = window.map(|at| [0, 1].map(|i| at[i] + e.position[i] - HOLD[i]));
        self.open_window(group, name, position);
    }
    fn open_window(&self, group: &Group, name: &str, position: Option<[f32; 2]>) {
        let [_, _, width, height] = self.parts.places.with(|p| p.group(group.id));
        if self
            .state
            .move_to(name, To::Window([width, height], position))
        {
            self.commit();
        }
    }
    /// Tells the application about a change by the user.
    pub fn commit(&self) {
        if let Some(commit) = &self.set.commit {
            let state = self.state.clone();
            Binding::from(derive(move || state.layout())).commit(commit);
        }
    }
    pub fn close(&self, name: &str) {
        if !self.state.has(name, |panel| &panel.closable) {
            return;
        }
        match &self.set.close {
            Some(close) => close.call(name.to_owned()),
            None => self.state.close(name),
        }
        self.commit();
    }
    pub fn select(&self, name: &Name) {
        if !self.state.is_visible(name) {
            self.state.uncover(name);
            self.commit();
        }
    }
    pub fn turn_maximized(&self, name: &str) {
        let is_alone = self.parts.groups.with(Vec::len) <= 1;
        match self.state.maximized() {
            Some(_) => self.state.set_maximized(None),
            None if self.is_main() && !is_alone => self.state.set_maximized(Some(name)),
            None => {}
        }
    }

    fn group_key(&self, group: &Rc<Group>, e: &KeyEvent, cx: &mut Cx<'_, Self>) -> bool {
        let m = e.modifiers;
        if m.alt || m.meta {
            return false;
        }
        match e.key {
            Key::Tab if m.control => self.step(group, m.shift, cx),
            Key::PageUp | Key::PageDown if m.control && !m.shift => {
                self.step(group, e.key == Key::PageUp, cx)
            }
            Key::F(6) if !m.control => {
                let groups = self.parts.groups.get();
                let Some(at) = groups.iter().position(|g| g == group) else {
                    return false;
                };
                let by = if m.shift { groups.len() - 1 } else { 1 };
                cx.focus(&groups[(at + by) % groups.len()].strip);
                true
            }
            _ => false,
        }
    }
    /// Shows the next tab or the one before. The focus goes to the tabs, because the panel that had
    /// it hides.
    fn step(&self, group: &Group, is_back: bool, cx: &mut Cx<'_, Self>) -> bool {
        let Some(next) = beside(group, is_back, true) else {
            return false;
        };
        self.select(&next);
        cx.focus(&group.strip);
        true
    }
    /// Moves a panel with a key: along its tabs, and from their end into the tabs beside them.
    pub fn shift(&self, group: &Rc<Group>, axis: usize, is_back: bool, cx: &mut Cx<'_, Self>) {
        let Some(name) = group.active.get() else {
            return;
        };
        if !self.state.has(&name, |panel| &panel.movable) {
            return;
        }
        let (at, count) = group
            .tabs
            .with(|tabs| (tabs.iter().position(|t| t.name == name), tabs.len()));
        let at = at.unwrap_or(0);
        let next = if is_back {
            at.checked_sub(1)
        } else {
            Some(at + 1)
        };
        if axis == 0
            && let Some(next) = next.filter(|next| *next < count)
        {
            self.state.move_to(&name, To::Tab(group.clone(), next));
        } else {
            let near = self
                .parts
                .places
                .with(|p| p.beside(group.id, axis, is_back));
            let groups = self.parts.groups.get();
            let Some(near) = groups.into_iter().find(|g| Some(g.id) == near) else {
                return;
            };
            let to = if axis == 0 && !is_back { 0 } else { usize::MAX };
            group.has_focus.set(false);
            self.state.move_to(&name, To::Tab(near.clone(), to));
            cx.focus(&near.strip);
        }
        self.commit();
    }

    pub fn open_menu(&self, name: &Name, at: [f32; 2]) {
        self.parts.menu_for.set(Some(name.clone()));
        self.parts.menu_at.set(Some(at));
    }
    fn tab_menu(&self, name: &Name, ui: &Ui<'_, Self>) -> Menu {
        let mut menu = Menu::new(self.state.title(name));
        let item = |title: StandardText, f: fn(&Self, &Name)| {
            let name = name.clone();
            MenuItem::new(title.get()).on_click(ui, move |this, _| f(this, &name))
        };
        let has = |f: fn(&super::DockPanel) -> &crate::Prop<bool>| self.state.has(name, f);
        let Some((_, group)) = self.state.find(name) else {
            return menu;
        };
        let mut is_empty = true;
        if has(|panel| &panel.closable) {
            menu = menu.item(item(StandardText::Close, |this, name| this.close(name)));
            is_empty = false;
        }
        if has(|panel| &panel.movable) {
            let mut items = Vec::new();
            if group.tabs.with(Vec::len) > 1 {
                items.extend([
                    item(StandardText::SplitLeft, |this, name| {
                        this.split_off(name, Side::Left)
                    }),
                    item(StandardText::SplitRight, |this, name| {
                        this.split_off(name, Side::Right)
                    }),
                    item(StandardText::SplitUp, |this, name| {
                        this.split_off(name, Side::Above)
                    }),
                    item(StandardText::SplitDown, |this, name| {
                        this.split_off(name, Side::Below)
                    }),
                ]);
            }
            if !self.is_main() {
                items.push(item(StandardText::ToMainWindow, |this, name| {
                    this.state.move_to(name, To::Home);
                    this.commit();
                }));
            } else if !cfg!(target_arch = "wasm32") && has(|panel| &panel.detachable) {
                items.push(item(StandardText::ToNewWindow, |this, name| {
                    if let Some((_, group)) = this.state.find(name) {
                        this.open_window(&group, name, None);
                    }
                }));
            }
            if !is_empty && !items.is_empty() {
                menu = menu.separator();
            }
            is_empty &= items.is_empty();
            menu = items.into_iter().fold(menu, Menu::item);
        }
        let is_large = self.state.maximized().is_some();
        if self.is_main() && (is_large || self.parts.groups.with(Vec::len) > 1) {
            if !is_empty {
                menu = menu.separator();
            }
            let title = if is_large {
                StandardText::Restore
            } else {
                StandardText::Maximize
            };
            menu = menu.item(item(title, |this, name| this.turn_maximized(name)));
        }
        match &self.set.menu {
            Some(change) => change(name, menu),
            None => menu,
        }
    }
    fn split_off(&self, name: &Name, side: Side) {
        if let Some((_, group)) = self.state.find(name)
            && self.state.move_to(name, To::Beside(group, side))
        {
            self.commit();
        }
    }

    fn bar(&self, split: &Rc<Split>, ui: &mut Ui<'_, Self>) {
        let (id, axis) = (split.id, split.axis());
        let position = split.position.clone();
        let [less, more] = match axis {
            0 => [Key::Left, Key::Right],
            _ => [Key::Up, Key::Down],
        };
        let place = move |this: &Self| this.parts.places.with(|p| p.bar(id));
        let rect = move |this: &Self| place(this).map_or([0.; 4], |bar| bar.rect);
        let move_to = {
            let position = position.clone();
            move |bar: Bar, first: f32| {
                let first = bar.limit(first);
                position.set(match position.get() {
                    SplitPosition::Fraction(_) => SplitPosition::Fraction(first / bar.room.max(1.)),
                    SplitPosition::Pixels(_) => SplitPosition::Pixels(first),
                });
            }
        };
        let (by_reader, by_key) = (move_to.clone(), move_to.clone());
        let (before, rollback) = (position.clone(), position.clone());
        // A bar has the name of what it makes larger.
        let name = derive({
            let (shown, state) = (self.parts.shown.clone(), self.state.clone());
            move || {
                let first = shown.with(|shown| shown.as_ref().and_then(|s| s.first_of(id)));
                let name = first.and_then(|group| group.active.get());
                name.map_or(String::new(), |name| state.title(&name))
            }
        });
        ui.stack()
            .bind_offset(move |this| {
                let [x, y, ..] = rect(this);
                [x, y]
            })
            .bind_width(move |this| rect(this)[2])
            .bind_height(move |this| rect(this)[3])
            .hover_background(theme::ACCENT_SUBTLE)
            .cursor(match axis {
                0 => Cursor::ColumnResize,
                _ => Cursor::RowResize,
            })
            .focusable(true)
            .accessibility_role(Role::Splitter)
            .accessibility_label(name)
            .bind_accessibility_number(
                move |this| place(this).map_or(0., |bar| 100. * bar.first / bar.room.max(1.)),
                [0., 100.],
                5.,
            )
            .on_accessibility_change(move |this, part, _| {
                if let Some(bar) = place(this) {
                    by_reader(bar, bar.room * part / 100.);
                    this.commit();
                }
            })
            .on_pointer_down(move |this, e, cx| {
                if e.button == Some(PointerButton::Primary)
                    && let Some(bar) = place(this)
                {
                    this.parts.held.set(Some(Held {
                        split: id,
                        first: bar.first,
                        before: before.get(),
                    }));
                    cx.capture_pointer();
                }
            })
            .on_pointer_move(move |this, e, _| {
                if let (Some(held), Some(drag)) = (this.parts.held.get(), e.drag)
                    && let Some(bar) = place(this)
                {
                    move_to(bar, held.first + drag[axis]);
                }
            })
            .on_pointer_up(move |this, e, _| {
                if e.button == Some(PointerButton::Primary)
                    && let Some(held) = this.parts.held.take()
                {
                    if e.is_cancelled {
                        rollback.set(held.before);
                    } else {
                        this.commit();
                    }
                }
            })
            .on_key(move |this, e, cx| {
                match (e.key, this.parts.held.get()) {
                    (Key::Escape, Some(held)) => {
                        this.parts.held.set(None);
                        position.set(held.before);
                    }
                    (key, None) if key == less || key == more => {
                        if let Some(bar) = place(this) {
                            let by = if key == less { -KEY_STEP } else { KEY_STEP };
                            by_key(bar, bar.first + by);
                            this.commit();
                        }
                    }
                    _ => return,
                }
                cx.prevent_default();
            })
            .show(|ui| {
                let line = ui.block().bind_background(move |this| {
                    match this
                        .parts
                        .held
                        .with(|held| held.is_some_and(|h| h.split == id))
                    {
                        true => theme::ACCENT,
                        false => theme::DIVIDER,
                    }
                });
                match axis {
                    0 => line
                        .width(self.set.divider)
                        .fill_height()
                        .align_self(Align::Center, Align::Start),
                    _ => line
                        .height(self.set.divider)
                        .fill_width()
                        .align_self(Align::Start, Align::Center),
                };
            });
    }

    fn start(&mut self, cx: &mut Cx<'_, Self>) {
        *self.parts.window.borrow_mut() = cx.window();
        if self.parts.is_known.replace(true) {
            if self.is_main() {
                self.sync_windows(cx);
            }
            return;
        }
        self.parts.before.replace(self.parts.groups.get());
        cx.on_change(&self.parts.groups, |this, now, cx| {
            let before = this.parts.before.replace(now.clone());
            let gone = before
                .iter()
                .position(|g| g.has_focus.get() && !now.contains(g));
            // Otherwise the keys would go nowhere. After another layout, no group stays.
            if let Some(at) = gone
                && let Some(near) = now.get(at.min(now.len().saturating_sub(1)))
                && before.contains(near)
            {
                before[at].has_focus.set(false);
                cx.focus(&near.strip);
            }
        });
        if !self.is_main() {
            return;
        }
        let ended = cx.sender(|this, id: u32, _| this.window_ended(id));
        *self.parts.ended.borrow_mut() = Some(ended);
        let state = self.state.clone();
        let wanted = derive(move || wanted(&state));
        cx.on_change(&wanted, |this, _, cx| this.sync_windows(cx));
        self.sync_windows(cx);
    }
    /// Opens and closes windows, so that there is one for each area with a tab.
    fn sync_windows(&self, cx: &mut Cx<'_, Self>) {
        let wanted = wanted(&self.state);
        if cfg!(target_arch = "wasm32") {
            wanted
                .iter()
                .for_each(|area| self.state.end_window(area.id));
            return;
        }
        self.close_windows(|area| wanted.contains(area));
        for area in wanted {
            if area.handle.borrow().is_some() {
                continue;
            }
            let mut view = Self::new(self.set.clone(), area.clone(), Parts::new(&self.set, &area));
            view.end = self.parts.ended.borrow().clone();
            let first = derive({
                let groups = view.parts.groups.clone();
                move || groups.with(|all| all.first().and_then(|g| g.active.get()))
            });
            let title = derive({
                let (state, first) = (self.state.clone(), first.clone());
                move || {
                    let name = first.get();
                    name.map_or(String::new(), |name| state.window_title(&name))
                }
            });
            let mut options = WindowOptions::new(title)
                .size(area.size())
                .min_size(self.set.least);
            let panel = first.get().and_then(|name| self.state.panel(&name));
            if let Some(change) = panel.as_ref().and_then(|panel| panel.window.as_ref()) {
                options = change(options);
            }
            if !area.is_new.get() {
                options = options.size(area.size());
            }
            if let Some(position) = area.position() {
                options = options.position(position);
            }
            let options = options.commands_from(&self.parts.dock);
            let window = cx.open_window(options, &Entity::new(view));
            *area.handle.borrow_mut() = Some(window);
            self.parts.opened.borrow_mut().push(area);
        }
    }
    /// Closes the windows of some areas, whose panels stay in them.
    fn close_windows(&self, stays: impl Fn(&Rc<Area>) -> bool) {
        self.parts.opened.borrow_mut().retain(|area| {
            let stays = stays(area);
            if !stays && let Some(window) = area.take_window() {
                window.close();
            }
            stays
        });
    }
    /// The user closed a window, or the system did not open it.
    fn window_ended(&self, id: u32) {
        let mut opened = self.parts.opened.borrow_mut();
        let is_gone = |area: &Rc<Area>| {
            let window = area.handle.borrow();
            area.id == id && window.as_ref().is_some_and(|window| !window.is_open())
        };
        let Some(at) = opened.iter().position(is_gone) else {
            return;
        };
        opened.remove(at).take_window();
        drop(opened);
        self.state.end_window(id);
        self.commit();
    }
}
/// The areas that need a window.
fn wanted(state: &DockState) -> Vec<Rc<Area>> {
    let mut all = state.windows().get();
    all.retain(|area| state.shown(area).is_some());
    all
}
/// The tab after the one that shows, or before it.
pub(super) fn beside(group: &Group, is_back: bool, wraps: bool) -> Option<Name> {
    let now = group.active.get();
    group.tabs.with(|tabs| {
        let at = tabs
            .iter()
            .position(|tab| Some(&tab.name) == now.as_ref())?;
        let next = match is_back {
            true => at.checked_sub(1).or(wraps.then(|| tabs.len() - 1)),
            false => Some(at + 1)
                .filter(|n| *n < tabs.len())
                .or(wraps.then_some(0)),
        };
        next.filter(|next| *next != at)
            .map(|next| tabs[next].name.clone())
    })
}
