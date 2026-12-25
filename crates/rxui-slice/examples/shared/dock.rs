//! A dock area as an ordinary control: splits and tabs, whose panels keep their state while they
//! move, also to another window. It only uses what every application can use.
#![allow(dead_code, reason = "each user of this file needs another part")]
use rxui_slice::{
    Derived, DragEvent, Entity, Justify, Movable, Ui, Value, View, derive, scene::Paint, theme,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side.
    Row,
    /// Below each other.
    Column,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}
/// Where the panels of one area are. It is plain data that an application can store.
#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    /// Names of panels, of which one is visible. Only a whole area can be without panels.
    Tabs {
        panels: Vec<String>,
        selected: usize,
    },
    Split {
        axis: Axis,
        /// The part of the first child, from 0 to 1.
        position: f32,
        children: Box<[Layout; 2]>,
    },
}
impl Layout {
    pub fn tabs(panels: &[&str]) -> Self {
        Self::Tabs {
            panels: panels.iter().map(|p| (*p).to_owned()).collect(),
            selected: 0,
        }
    }
    pub fn split(axis: Axis, position: f32, first: Self, second: Self) -> Self {
        Self::Split {
            axis,
            position,
            children: Box::new([first, second]),
        }
    }
    /// All panels in the order of the tree.
    pub fn panels(&self) -> Vec<String> {
        match self {
            Self::Tabs { panels, .. } => panels.clone(),
            Self::Split { children, .. } => children.iter().flat_map(Self::panels).collect(),
        }
    }
    fn is_empty(&self) -> bool {
        matches!(self, Self::Tabs { panels, .. } if panels.is_empty())
    }
    /// The node that `path` leads to. False goes to the first child of a split.
    fn at(&self, path: &[bool]) -> Option<&Self> {
        match (path, self) {
            ([], node) => Some(node),
            ([next, rest @ ..], Self::Split { children, .. }) => {
                children[usize::from(*next)].at(rest)
            }
            _ => None,
        }
    }
    fn at_mut(&mut self, path: &[bool]) -> Option<&mut Self> {
        match (path, self) {
            ([], node) => Some(node),
            ([next, rest @ ..], Self::Split { children, .. }) => {
                children[usize::from(*next)].at_mut(rest)
            }
            _ => None,
        }
    }
    /// The tabs that contain a panel.
    fn group_mut(&mut self, panel: &str) -> Option<&mut Self> {
        match self {
            Self::Tabs { panels, .. } => panels.iter().any(|p| p == panel).then_some(self),
            Self::Split { children, .. } => {
                let [first, second] = &mut **children;
                first.group_mut(panel).or_else(|| second.group_mut(panel))
            }
        }
    }
    /// Keeps only some panels. Splits with an empty side end. The visible tab stays, or the next
    /// one is visible.
    pub fn retain(&mut self, keep: &impl Fn(&str) -> bool) {
        match self {
            Self::Tabs { panels, selected } => {
                *selected = panels.iter().take(*selected).filter(|p| keep(p)).count();
                panels.retain(|p| keep(p));
                *selected = (*selected).min(panels.len().saturating_sub(1));
            }
            Self::Split { children, .. } => {
                children.iter_mut().for_each(|c| c.retain(keep));
                if let Some(empty) = children.iter().position(Self::is_empty) {
                    let other = &mut children[1 - empty];
                    *self = std::mem::replace(other, Self::tabs(&[]));
                }
            }
        }
    }
    /// What decides which elements the area has. The rest follows with bindings.
    fn shape(&self) -> Self {
        match self {
            Self::Tabs { panels, .. } => Self::Tabs {
                panels: panels.clone(),
                selected: 0,
            },
            Self::Split { axis, children, .. } => {
                Self::split(*axis, 0., children[0].shape(), children[1].shape())
            }
        }
    }
    fn visible(&self) -> Option<&String> {
        match self {
            Self::Tabs { panels, selected } => panels.get(*selected),
            Self::Split { .. } => None,
        }
    }
}

/// The new place of a panel.
#[derive(Clone, Copy, Debug)]
pub enum Target<'a> {
    /// In the tabs of another panel, or of the same one, at this index afterwards.
    Tab(&'a str, usize),
    /// Beside the tabs of a panel, which gives up half of its room.
    Beside(&'a str, Side),
    /// The last tab of the first group of an area, which can be empty.
    Area(usize),
}

struct Panel {
    title: String,
    make: Box<dyn Fn() -> Movable>,
    /// A value, because a panel can be hidden and shown again between two frames. Then only this
    /// changes.
    content: Value<Movable>,
    keep_hidden: bool,
}
/// All panels, and the areas that show them. Each area is in one window.
#[derive(Default)]
pub struct Dock {
    panels: RefCell<HashMap<String, Panel>>,
    areas: RefCell<Vec<Value<Layout>>>,
}
impl Dock {
    /// Adds a panel, which is built when it is visible for the first time. Without `keep_hidden`,
    /// it is built again each time that its tab is selected, and needs no memory in between.
    pub fn add<V: View>(&self, name: &str, title: &str, view: &Entity<V>, keep_hidden: bool) {
        let view = view.clone();
        let make = Box::new(move || Movable::new(&view));
        let panel = Panel {
            title: title.to_owned(),
            content: Value::new(make()),
            make,
            keep_hidden,
        };
        self.panels.borrow_mut().insert(name.to_owned(), panel);
    }
    /// Removes a panel from its area and ends its state.
    pub fn close(&self, panel: &str) {
        self.change_all(|layout| layout.retain(&|p| p != panel));
        self.panels.borrow_mut().remove(panel);
    }
    /// Adds an area. Panels that do not exist are left out.
    pub fn add_area(&self, layout: Layout) -> usize {
        let area = self.areas.borrow().len();
        let value = Value::new(Layout::tabs(&[]));
        self.areas.borrow_mut().push(value);
        self.set_layout(area, layout);
        area
    }
    pub fn layout(&self, area: usize) -> Layout {
        self.areas.borrow()[area].get()
    }
    /// Shows another layout, for example a stored one. Panels that do not exist are left out, and
    /// panels of other areas leave those.
    pub fn set_layout(&self, area: usize, mut layout: Layout) {
        layout.retain(&|p| self.panels.borrow().contains_key(p));
        let new = layout.panels();
        for (at, other) in self.areas.borrow().iter().enumerate() {
            if at != area {
                change(other, |l| l.retain(&|p| !new.iter().any(|n| n == p)));
            }
        }
        self.areas.borrow()[area].set(layout);
    }
    fn change_all(&self, f: impl Fn(&mut Layout)) {
        self.areas.borrow().iter().for_each(|area| change(area, &f));
    }
    /// Makes a panel the visible one of its tabs.
    pub fn select(&self, panel: &str) {
        self.change_all(|layout| {
            if let Some(group) = layout.group_mut(panel) {
                let before = group.visible().cloned();
                let Layout::Tabs { panels, selected } = group else {
                    return;
                };
                *selected = panels.iter().position(|p| p == panel).unwrap_or(0);
                let hidden = before.filter(|b| b != panel);
                let all = self.panels.borrow();
                if let Some(old) = hidden.and_then(|b| all.get(&b))
                    && !old.keep_hidden
                {
                    old.content.set((old.make)());
                }
            }
        });
    }
    /// Moves a panel, and makes it visible there. Returns false if there is no such place.
    pub fn move_panel(&self, panel: &str, target: Target<'_>) -> bool {
        let mut all: Vec<_> = self.areas.borrow().iter().map(Value::get).collect();
        let exists = |name: &str| all.iter().any(|l| l.panels().iter().any(|p| p == name));
        let is_valid = match target {
            Target::Tab(of, _) => exists(of),
            Target::Beside(of, _) => of != panel && exists(of),
            Target::Area(area) => area < all.len(),
        };
        if !is_valid || !exists(panel) {
            return false;
        }
        // The panel stays in its old group while the new one is searched, which it can be.
        let to_same = matches!(target, Target::Tab(of, _) if of == panel);
        let old = "\0old";
        if to_same {
            // Its group must not end.
            for layout in &mut all {
                if let Some(Layout::Tabs { panels, .. }) = layout.group_mut(panel) {
                    panels.push(old.to_owned());
                }
            }
        }
        all.iter_mut().for_each(|l| l.retain(&|p| p != panel));
        let put = |group: &mut Layout, at: usize| {
            if let Layout::Tabs { panels, selected } = group {
                *selected = at.min(panels.len());
                panels.insert(*selected, panel.to_owned());
            }
        };
        match target {
            Target::Tab(of, at) => {
                let of = if to_same { old } else { of };
                if let Some(group) = all.iter_mut().find_map(|l| l.group_mut(of)) {
                    if let (true, Layout::Tabs { panels, .. }) = (to_same, &mut *group) {
                        panels.pop();
                    }
                    put(group, at);
                }
            }
            Target::Area(area) => {
                let mut group = &mut all[area];
                while let Layout::Split { children, .. } = group {
                    group = &mut children[0];
                }
                put(group, usize::MAX);
            }
            Target::Beside(of, side) => {
                if let Some(group) = all.iter_mut().find_map(|l| l.group_mut(of)) {
                    let (axis, is_first) = match side {
                        Side::Left => (Axis::Row, true),
                        Side::Right => (Axis::Row, false),
                        Side::Top => (Axis::Column, true),
                        Side::Bottom => (Axis::Column, false),
                    };
                    let other = std::mem::replace(group, Layout::tabs(&[]));
                    let new = Layout::tabs(&[panel]);
                    *group = match is_first {
                        true => Layout::split(axis, 0.5, new, other),
                        false => Layout::split(axis, 0.5, other, new),
                    };
                }
            }
        }
        for (area, new) in self.areas.borrow().iter().zip(all) {
            area.set(new);
        }
        true
    }
    /// Moves all panels of an area into another one, for example because its window closes.
    pub fn send_home(&self, from: usize, to: usize) {
        for panel in self.layout(from).panels() {
            self.move_panel(&panel, Target::Area(to));
        }
    }
    /// How the panel is shown, for example in full screen instead of its area.
    pub fn content(&self, panel: &str) -> Option<Movable> {
        self.panels.borrow().get(panel).map(|p| p.content.get())
    }
}
fn change(area: &Value<Layout>, f: impl Fn(&mut Layout)) {
    let mut layout = area.get();
    f(&mut layout);
    area.set(layout);
}

type Path = Vec<bool>;
/// A panel that the user drags by its tab.
struct Dragged {
    /// The other areas of this dock can take it.
    dock: Rc<Dock>,
    panel: String,
}
impl Dragged {
    /// Where the panel goes if the user drops it on the content of these tabs: near an edge it gets
    /// half of the room, and else it becomes a tab. Its own tabs have no other place for a single
    /// panel.
    fn place(&self, panels: &[String], part: [f32; 2]) -> Option<Option<Side>> {
        if panels == [self.panel.clone()] {
            return None;
        }
        let [x, y] = part;
        let edges = [
            (x, Side::Left),
            (1. - x, Side::Right),
            (y, Side::Top),
            (1. - y, Side::Bottom),
        ];
        let near = edges.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
        // Empty tabs have nothing to stand beside.
        Some((near.0 < 0.25 && !panels.is_empty()).then_some(near.1))
    }
}
/// One area of a dock.
pub struct DockArea {
    dock: Rc<Dock>,
    layout: Value<Layout>,
    shape: Derived<Layout>,
    /// The split whose bar the pointer holds.
    dragging: Option<Path>,
    /// The tabs above which the user holds a panel, and where it would go.
    drop: Value<Option<(Path, Option<Side>)>>,
    area: usize,
}
impl DockArea {
    pub fn new(dock: &Rc<Dock>, area: usize) -> Self {
        let layout = dock.areas.borrow()[area].clone();
        let shape = derive({
            let layout = layout.clone();
            move || layout.with(Layout::shape)
        });
        Self {
            dock: dock.clone(),
            layout,
            shape,
            dragging: None,
            drop: Value::default(),
            area,
        }
    }
    fn show(&self, node: &Layout, path: Path, ui: &mut Ui<'_, Self>) {
        match node {
            Layout::Tabs { panels, .. } => self.show_tabs(panels, path, ui),
            Layout::Split { axis, children, .. } => {
                let of = path.clone();
                let position = move |this: &Self| {
                    this.layout.with(|l| match l.at(&of) {
                        Some(Layout::Split { position, .. }) => *position,
                        _ => 0.5,
                    })
                };
                let is_row = *axis == Axis::Row;
                let line = if is_row { ui.row() } else { ui.column() };
                let (held, axis) = (path.clone(), usize::from(!is_row));
                line.fill_width()
                    .fill_height()
                    .on_pointer_move(move |this, e, cx| {
                        let rect = cx.element_rect();
                        if this.dragging.as_ref() == Some(&held)
                            && let Some(size) = rect.map(|r| r[axis + 2]).filter(|s| *s > 0.)
                        {
                            this.resize(&held, e.local[axis] / size);
                        }
                    })
                    .on_pointer_up(|this, _, _| this.dragging = None)
                    .show(|ui| {
                        let [first, second] = [false, true].map(|n| [&path[..], &[n]].concat());
                        let side = ui.stack();
                        match is_row {
                            true => side.bind_width_fraction(position).fill_height(),
                            false => side.fill_width().bind_height_fraction(position),
                        }
                        .show(|ui| self.show(&children[0], first, ui));
                        let bar = ui.block().background(theme::DIVIDER);
                        match is_row {
                            true => bar.width(4.).fill_height(),
                            false => bar.fill_width().height(4.),
                        }
                        .on_pointer_down(move |this, _, cx| {
                            this.dragging = Some(path.clone());
                            cx.capture_pointer();
                        });
                        ui.stack()
                            .fill_width()
                            .fill_height()
                            .show(|ui| self.show(&children[1], second, ui));
                    });
            }
        }
    }
    fn take(&self, e: &DragEvent<Dragged>, target: Target<'_>) {
        if Rc::ptr_eq(&e.payload.dock, &self.dock) {
            self.dock.move_panel(&e.payload.panel, target);
        }
    }
    fn resize(&self, path: &[bool], to: f32) {
        self.layout.update(|layout| {
            if let Some(Layout::Split { position, .. }) = layout.at_mut(path) {
                *position = to.clamp(0.05, 0.95);
            }
        });
    }
    fn show_tabs(&self, panels: &[String], path: Path, ui: &mut Ui<'_, Self>) {
        let visible = derive({
            let layout = self.layout.clone();
            let path = path.clone();
            move || layout.with(|l| l.at(&path).and_then(Layout::visible).cloned())
        });
        ui.column().fill_width().fill_height().show(|ui| {
            let all: Rc<[String]> = panels.into();
            let (last, count) = (all.last().cloned(), panels.len());
            let tabs = ui.row().fill_width();
            tabs.on_drop(move |this, e: &DragEvent<Dragged>, _| match &last {
                Some(last) => this.take(e, Target::Tab(last, count)),
                None => this.take(e, Target::Area(this.area)),
            })
            .show(|ui| {
                for (at, panel) in panels.iter().enumerate() {
                    let title = self.dock.panels.borrow();
                    let title = title.get(panel).map_or("", |p| &p.title);
                    let name = panel.clone();
                    let visible = visible.clone();
                    let color = move |_: &Self| match visible.with(|v| v.as_ref() == Some(&name)) {
                        true => theme::ROW_SELECTED,
                        false => Paint::NONE,
                    };
                    let name = panel.clone();
                    ui.button(title)
                        .key(panel)
                        .bind_background(color)
                        .on_click(move |this, _| this.dock.select(&name))
                        .on_drag_start({
                            let (panel, title) = (panel.clone(), title.to_owned());
                            move |this, _, cx| {
                                let (dock, panel) = (this.dock.clone(), panel.clone());
                                let title = title.clone();
                                cx.start_drag(Dragged { dock, panel }, move |_, ui| {
                                    ui.label(&title)
                                        .padding(theme::ROW_PADDING)
                                        .radius(theme::RADIUS)
                                        .background(theme::RAISED)
                                        .border(1.)
                                        .border_color(theme::RAISED_BORDER)
                                        .shadow(theme::POPOVER_SHADOW);
                                });
                            }
                        })
                        .on_drop({
                            let panel = panel.clone();
                            move |this, e: &DragEvent<Dragged>, _| {
                                this.take(e, Target::Tab(&panel, at));
                            }
                        });
                }
            });
            let content = ui.stack().fill_width().fill_height().clip();
            let (group, here) = (all.clone(), path.clone());
            let part = |e: &DragEvent<Dragged>, rect: Option<[f32; 4]>| {
                rect.map_or([0.5; 2], |r| [e.local[0] / r[2], e.local[1] / r[3]])
            };
            let content = content.on_drag_over(move |this, e: &DragEvent<Dragged>, cx| {
                let place = e.payload.place(&group, part(e, cx.element_rect()));
                let place = place.filter(|_| Rc::ptr_eq(&e.payload.dock, &this.dock));
                if place.is_none() {
                    cx.prevent_default();
                }
                this.drop.set(place.map(|side| (here.clone(), side)));
            });
            let content = content
                .on_drag_leave(|this, _| this.drop.set(None))
                .on_drop(move |this, e: &DragEvent<Dragged>, cx| {
                    let Some(side) = e.payload.place(&all, part(e, cx.element_rect())) else {
                        return;
                    };
                    // The panel can be one of these tabs itself.
                    match (all.iter().find(|p| **p != e.payload.panel), side) {
                        (Some(of), Some(side)) => this.take(e, Target::Beside(of, side)),
                        (Some(of), None) => this.take(e, Target::Tab(of, usize::MAX)),
                        (None, _) => this.take(e, Target::Area(this.area)),
                    }
                });
            content.show(|ui| {
                ui.part(move |this, ui| {
                    if let Some(content) = visible.get().and_then(|v| this.dock.content(&v)) {
                        ui.movable(&content);
                    }
                });
                ui.part(move |this, ui| {
                    let side = this.drop.with(|drop| match drop {
                        Some((at, side)) if *at == path => Some(*side),
                        _ => None,
                    });
                    if let Some(side) = side {
                        show_place(side, ui);
                    }
                });
            });
        });
    }
}
/// Marks the room that the panel would get.
fn show_place(side: Option<Side>, ui: &mut Ui<'_, DockArea>) {
    let is_row = matches!(side, Some(Side::Left | Side::Right));
    let line = if is_row { ui.row() } else { ui.column() };
    let line = line.fill_width().fill_height().pointer_events(false);
    let line = match side {
        Some(Side::Right | Side::Bottom) => line.justify(Justify::End),
        _ => line,
    };
    line.show(|ui| {
        let room = ui
            .block()
            .background(theme::ACCENT_SUBTLE)
            .border(1.)
            .border_color(theme::ACCENT);
        match (side, is_row) {
            (None, _) => room.fill_width().fill_height(),
            (_, true) => room.width_fraction(0.5).fill_height(),
            (_, false) => room.fill_width().height_fraction(0.5),
        };
    });
}
impl View for DockArea {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| this.show(&this.shape.get(), Vec::new(), ui));
    }
}
