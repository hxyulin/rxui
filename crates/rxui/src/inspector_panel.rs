//! The view of the inspector: marks over the content and a panel beside them. It reads
//! an [`Inspection`] and nothing else about the content.
//!
//! The problems, the element tree and the frame times share the panel as tabs. The
//! first two show the selected element below their list.
mod details;
mod frames;
mod marks;
mod rows;

use crate::{
    Bounds, ButtonVariant, ChoiceEvent, Color, Cursor, Element, ElementId, Icon, InspectedElement,
    Inspection, IntoElement, Key, KeyEvent, KeyboardKey, LayoutProblem, Modifiers, PointerEvents,
    PointerInput, ScrollHandle, TextOverflow, TextRole, Theme, ThemeColor, ToggleEvent, View,
    ViewContext, button, choice, column, custom, icon_button,
    id::{IdMap, IdSet},
    label, row, segmented, stack, toggle_button,
};
use rows::TreeRow;
use std::{cell::Cell, rc::Rc};
use taffy::{AlignItems, prelude::percent};

/// The panel shows its parts beside each other from this width on.
const WIDE: f32 = 560.;
/// Width of the second part beside the first.
const SIDE: f32 = 340.;
const SPACE: f32 = 8.;
/// Rows of one list. The number in its tab counts the rest too.
const LISTED: usize = 200;

/// The edge of the window that the panel is at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Dock {
    Left,
    Bottom,
    Right,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tab {
    Problems,
    Elements,
    Frames,
}
/// What the user set, shared with the inspector that routes the input.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Controls {
    pub(crate) picking: bool,
    pub(crate) selected: Option<ElementId>,
    /// The element under the pointer, in a list or while picking.
    pub(crate) highlighted: Option<ElementId>,
    /// Keys go to the panel instead of the application.
    pub(crate) keyboard: bool,
    /// None until the user chooses one: the problems if there are any.
    pub(crate) tab: Option<Tab>,
    dock: Dock,
    /// Width at the sides and height at the bottom.
    size: [f32; 2],
    pub(crate) closed: bool,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            picking: false,
            selected: None,
            highlighted: None,
            keyboard: false,
            tab: None,
            dock: Dock::Right,
            size: [320., 300.],
            closed: false,
        }
    }
}
impl Controls {
    /// The same place and size, for the next time the panel opens.
    pub(crate) fn reopened(self) -> Self {
        Self {
            dock: self.dock,
            size: self.size,
            ..Self::default()
        }
    }
    /// Empty while picking, so that every element can be picked.
    pub(crate) fn panel_area(&self, [width, height]: [f32; 2]) -> Bounds {
        if self.picking {
            return Bounds::default();
        }
        let across = self.size[0]
            .clamp(260., (width - 120.).max(260.))
            .min(width);
        let up = self.size[1]
            .clamp(180., (height - 80.).max(180.))
            .min(height);
        let (x, y, width, height) = match self.dock {
            Dock::Left => (0., 0., across, height),
            Dock::Right => (width - across, 0., across, height),
            Dock::Bottom => (0., height - up, width, up),
        };
        Bounds {
            x,
            y,
            width,
            height,
        }
    }
    /// Ends picking with the element under the pointer.
    pub(crate) fn pick(&mut self, element: Option<ElementId>) {
        self.picking = false;
        if element.is_some() {
            self.selected = element;
            self.tab = Some(Tab::Elements);
        }
    }
}
pub(crate) struct Panel {
    controls: Rc<Cell<Controls>>,
    /// The controls as they were for `inspection`, with the element to highlight.
    pub(crate) shown: Controls,
    pub(crate) inspection: Inspection,
    /// Positions in the elements of `inspection`.
    positions: IdMap<ElementId, usize>,
    /// One problem per element, those that cause others first.
    problems: Vec<(ElementId, LayoutProblem)>,
    /// Containers by how often they were built.
    containers: Vec<(ElementId, u32)>,
    /// Elements whose children the tree shows. None before the first inspection.
    expanded: Option<IdSet<ElementId>>,
    tree: Vec<TreeRow>,
    scroll: [ScrollHandle; 3],
    /// The list should show the selected row.
    reveal: Cell<bool>,
    /// Height of the list, and whether the selected row was in view at that height.
    in_view: Cell<(f32, bool)>,
    /// Rows in view, for PageUp and PageDown.
    page: Cell<usize>,
    held: Option<frames::Held>,
    dock_right: Icon,
}
impl Panel {
    pub(crate) fn new(controls: Rc<Cell<Controls>>) -> Self {
        // Lucide `panel-right`, which the built-in icons lack.
        let dock_right =
            "M5 3H19A2 2 0 0 1 21 5V19A2 2 0 0 1 19 21H5A2 2 0 0 1 3 19V5A2 2 0 0 1 5 3ZM15 3V21";
        Self {
            shown: controls.get(),
            controls,
            inspection: Inspection::default(),
            positions: IdMap::default(),
            problems: Vec::new(),
            containers: Vec::new(),
            expanded: None,
            tree: Vec::new(),
            scroll: Default::default(),
            reveal: Cell::new(false),
            in_view: Cell::new((0., false)),
            page: Cell::new(1),
            held: None,
            dock_right: Icon::from_svg_path([24.; 2], dock_right).expect("valid path data"),
        }
    }
    /// Call after `inspection` or the controls changed; `elements` tells whether its
    /// elements did.
    pub(crate) fn show(&mut self, shown: Controls, elements: bool) {
        let before = std::mem::replace(&mut self.shown, shown);
        if elements {
            self.index();
        }
        let moved = before.selected != shown.selected || before.tab != shown.tab;
        if moved {
            self.reveal_selected();
        }
        if elements || moved {
            self.grow_tree();
        }
    }
    fn index(&mut self) {
        let elements = &self.inspection.elements;
        self.positions = elements.iter().zip(0..).map(|(e, i)| (e.id, i)).collect();
        // A scroll area that cannot scroll cuts off the controls inside it.
        let order = |problem: &LayoutProblem| match problem {
            LayoutProblem::CannotScroll => 0,
            LayoutProblem::NoWidth | LayoutProblem::NoHeight => 1,
            LayoutProblem::CutOff(_) => 2,
        };
        self.problems.clone_from(&self.inspection.problems);
        self.problems.sort_by_key(|(_, problem)| order(problem));
        let mut listed = IdSet::default();
        self.problems.retain(|(id, _)| listed.insert(*id));
        let built = |e: &InspectedElement| Some((e.id, e.container_builds?));
        self.containers = elements.iter().filter_map(built).collect();
        self.containers
            .sort_by_key(|(_, builds)| std::cmp::Reverse(*builds));
    }
    fn get(&self, id: ElementId) -> Option<&InspectedElement> {
        self.inspection.elements.get(*self.positions.get(&id)?)
    }
    #[cfg(test)]
    pub(crate) fn problems(&self) -> Vec<LayoutProblem> {
        self.problems.iter().map(|(_, problem)| *problem).collect()
    }
    fn selected(&self) -> Option<&InspectedElement> {
        self.get(self.shown.selected?)
    }
    /// The chain of parents, nearest first.
    fn parents<'a>(
        &'a self,
        element: &'a InspectedElement,
    ) -> impl Iterator<Item = &'a InspectedElement> {
        let parent = |element: &&InspectedElement| self.get(element.parent?);
        std::iter::successors(parent(&element), parent)
    }
    fn tab(&self) -> Tab {
        self.shown.tab.unwrap_or(if self.problems.is_empty() {
            Tab::Elements
        } else {
            Tab::Problems
        })
    }
    fn change(&self, change: impl FnOnce(&mut Controls)) {
        let mut controls = self.controls.get();
        change(&mut controls);
        self.controls.set(controls);
    }
    fn select(&self, id: ElementId) {
        // The tab stays, even if this was its last problem.
        let tab = self.tab();
        self.change(|c| (c.selected, c.tab) = (Some(id), Some(tab)));
    }
    /// Handles a key that nothing in the panel took. Escape lets go of a frame, then of
    /// the keyboard.
    pub(crate) fn key(&mut self, event: &KeyEvent) {
        if self.list_key(event) {
            return;
        }
        if event.key == KeyboardKey::Function(6)
            || event.key == KeyboardKey::Escape && self.held.take().is_none()
        {
            self.change(|c| c.keyboard = false);
        }
    }
    fn header(&self, cx: &mut ViewContext<'_, Self>, wide: bool) -> Element {
        let pick = button("Pick element")
            .key("pick")
            .variant(ButtonVariant::Primary)
            .on_click(cx.listener(|this, _, _| {
                this.change(|c| (c.picking, c.highlighted) = (true, None));
            }));
        let dock = |dock, icon, key, name| {
            toggle_button(self.shown.dock == dock, icon)
                .key(key)
                .accessibility_label(name)
                .on_change(cx.listener(move |this, _: &ToggleEvent, _| {
                    this.change(|c| c.dock = dock);
                }))
        };
        let problems = match self.problems.len() {
            0 => "Problems".into(),
            count => format!("Problems {count}"),
        };
        let tabs = segmented()
            .key("tabs")
            .accessibility_label("Inspector")
            .equal_width(!wide)
            .selected(key(self.tab()))
            .option(choice(key(Tab::Problems), problems))
            .option(choice(key(Tab::Elements), "Elements"))
            .option(choice(key(Tab::Frames), "Frames"))
            .on_change(cx.listener(|this, event: &ChoiceEvent, _| {
                let all = [Tab::Problems, Tab::Elements, Tab::Frames];
                let tab = all.into_iter().find(|tab| key(*tab) == event.key);
                this.held = None;
                this.change(|c| (c.tab, c.highlighted) = (tab, None));
            }));
        let mut line = row()
            .key("header")
            .padding(SPACE)
            .gap(2.)
            .align_items(AlignItems::CENTER)
            .child(pick);
        if wide {
            line = line.child(tabs.layout(|style| {
                style.margin.left = taffy::prelude::length(SPACE);
            }));
            line = line.child(column().flex_grow(1.));
            return self.header_end(cx, line, dock);
        }
        let line = self.header_end(cx, line.child(column().flex_grow(1.)), dock);
        column()
            .key("header")
            .flex_shrink(0.)
            .child(line)
            .child(
                row()
                    .padding_x(SPACE)
                    .child(tabs.fill_width().flex_grow(1.)),
            )
            .layout(|style| style.padding.bottom = taffy::prelude::length(SPACE))
    }
    fn header_end<E: IntoElement>(
        &self,
        cx: &ViewContext<'_, Self>,
        line: Element,
        dock: impl Fn(Dock, Icon, &'static str, &'static str) -> E,
    ) -> Element {
        line.flex_shrink(0.)
            .child(dock(Dock::Left, Icon::PANEL_LEFT, "left", "Dock left"))
            .child(dock(
                Dock::Bottom,
                Icon::PANEL_BOTTOM,
                "bottom",
                "Dock at the bottom",
            ))
            .child(dock(
                Dock::Right,
                self.dock_right.clone(),
                "right",
                "Dock right",
            ))
            .child(
                icon_button(Icon::X)
                    .key("close")
                    .accessibility_label("Close")
                    .on_click(cx.listener(|this, _, _| this.change(|c| c.closed = true))),
            )
    }
    /// The element with focus and the one that takes a click, whatever the tab.
    fn input(&self, cx: &ViewContext<'_, Self>, wide: bool) -> Element {
        let line = |name: &'static str, id: Option<ElementId>, color: Color| {
            let element = id.and_then(|id| self.get(id));
            let line = row()
                .key(name)
                .height(22.)
                .padding_x(SPACE)
                .gap(6.)
                .flex_grow(1.)
                .align_items(AlignItems::CENTER)
                .child(dot(color))
                .child(muted(name).width(44.));
            let Some(element) = element else {
                return line.child(muted("None"));
            };
            let line = line.child(named(element));
            let line = match element.disabled {
                true => line.child(muted("disabled")),
                false => line,
            };
            self.selects(cx, line.list_row(false), element.id)
        };
        let lines = if wide { row() } else { column() };
        lines
            .key("input")
            .flex_shrink(0.)
            .padding_y(3.)
            .border_top(1.)
            .border_color(ThemeColor::Divider)
            .child(line("Focus", self.inspection.focus, marks::FOCUS))
            .child(line(
                "Pointer",
                self.inspection.pointer_target,
                marks::TARGET,
            ))
    }
    /// A line on the inner edge that resizes the panel.
    fn edge(&self, cx: &ViewContext<'_, Self>) -> Element {
        let edge = column()
            .key("edge")
            .absolute()
            .pointer_events(PointerEvents::Block)
            .on_pointer_down(cx.listener(|_, event: &PointerInput, _| event.capture_pointer()))
            .on_pointer_move(cx.listener(|this, event: &PointerInput, _| {
                if event.press_position.is_none() {
                    return;
                }
                let ([x, y], [width, height]) = (event.position, this.inspection.viewport);
                this.change(|c| match c.dock {
                    Dock::Left => c.size[0] = x,
                    Dock::Right => c.size[0] = width - x,
                    Dock::Bottom => c.size[1] = height - y,
                });
                // Dragging past a limit and back starts at the limit.
                let area = this.controls.get().panel_area(this.inspection.viewport);
                this.change(|c| match c.dock {
                    Dock::Bottom => c.size[1] = area.height,
                    _ => c.size[0] = area.width,
                });
            }));
        match self.shown.dock {
            Dock::Bottom => edge
                .cursor(Cursor::ResizeRow)
                .left(0.)
                .right(0.)
                .top(0.)
                .height(5.),
            dock => {
                let edge = edge
                    .cursor(Cursor::ResizeColumn)
                    .top(0.)
                    .bottom(0.)
                    .width(5.);
                match dock {
                    Dock::Left => edge.right(0.),
                    _ => edge.left(0.),
                }
            }
        }
    }
    /// The list of the tab and what belongs to its selected row, below it or beside it.
    fn split(main: Element, side: Option<Element>, wide: bool) -> Element {
        // The same elements either way, and without the second part too, so that the list
        // keeps its place and focus. `row` instead of `column` would be another element.
        column()
            .layout(|style| {
                if wide {
                    style.flex_direction = taffy::FlexDirection::Row;
                }
            })
            .fill_width()
            .fill_height()
            .child(
                main.flex_grow(1.)
                    .flex_basis(0.)
                    .min_width(0.)
                    .min_height(0.),
            )
            .children(side.map(|side| {
                let side = side.key("side").border_color(ThemeColor::Divider);
                if wide {
                    side.width(SIDE)
                        .flex_shrink(0.)
                        .fill_height()
                        .border_left(1.)
                } else {
                    side.fill_width()
                        .border_top(1.)
                        .layout(|style| style.max_size.height = percent(0.62))
                }
            }))
    }
    fn panel(&self, cx: &mut ViewContext<'_, Self>, area: Bounds) -> Element {
        let wide = area.width >= WIDE;
        let body = match self.tab() {
            Tab::Problems if self.problems.is_empty() => {
                Self::split(empty("No problems"), self.details(cx), wide)
            }
            Tab::Problems => Self::split(self.problem_list(cx), self.details(cx), wide),
            Tab::Elements => Self::split(self.element_tree(cx), self.details(cx), wide),
            Tab::Frames => self.frame_times(cx, wide),
        };
        let panel = column()
            .key("panel")
            .absolute()
            .left(area.x)
            .top(area.y)
            .size(area.width, area.height)
            .background(ThemeColor::Surface)
            // Shows where the keys go.
            .border_color(if self.shown.keyboard {
                ThemeColor::Focus
            } else {
                ThemeColor::Border
            })
            .pointer_events(PointerEvents::Block)
            .child(self.header(cx, wide))
            .child(
                column()
                    .key(key(self.tab()))
                    .flex_grow(1.)
                    .flex_basis(0.)
                    .min_height(0.)
                    .border_top(1.)
                    .border_color(ThemeColor::Divider)
                    .child(body),
            )
            .child(self.input(cx, wide))
            .child(self.edge(cx));
        match self.shown.dock {
            Dock::Left => panel.border_right(1.),
            Dock::Bottom => panel.border_top(1.),
            Dock::Right => panel.border_left(1.),
        }
    }
}
impl View for Panel {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let area = self.shown.panel_area(self.inspection.viewport);
        let (marks, tags) = self.marks(area);
        let root = stack()
            .fill_width()
            .fill_height()
            .child(custom(marks).key("marks").absolute().inset(0.))
            .children(tags);
        if self.shown.picking {
            return root;
        }
        root.child(self.panel(cx, area))
    }
}

fn key(tab: Tab) -> Key {
    Key::from(match tab {
        Tab::Problems => "problems",
        Tab::Elements => "elements",
        Tab::Frames => "frames",
    })
}
/// The theme with the focus ring inside the element, for one that reaches the edge of
/// the panel.
fn ring_inside(cx: &ViewContext<'_, Panel>) -> Theme {
    cx.theme().metrics(|m| m.focus_offset = -m.focus_width)
}
fn empty(text: &str) -> Element {
    column().fill_width().padding(SPACE).child(muted(text))
}
/// Kind of an element, and its key or else its name.
fn name(element: &InspectedElement) -> (String, Option<String>) {
    let kind = match element.view.map(short_type_name) {
        Some(view) if element.container_builds.is_some() => format!("Container in {view}"),
        Some(view) => view.to_owned(),
        None => format!("{:?}", element.kind),
    };
    let name = element.name.as_deref().and_then(|name| name.lines().next());
    let detail = match (&element.key, name) {
        (Some(Key::String(key)), _) => Some(format!("#{key}")),
        // A position in a list says little without the name.
        (Some(Key::Integer(key)), Some(name)) => Some(format!("#{key} {}", quoted(name))),
        (Some(Key::Integer(key)), None) => Some(format!("#{key}")),
        (None, name) => name.map(quoted),
    };
    (kind, detail)
}
fn quoted(name: &str) -> String {
    let name: String = name.chars().take(80).collect();
    format!("\"{name}\"")
}
fn title(element: &InspectedElement) -> String {
    match name(element) {
        (kind, Some(detail)) => format!("{kind} {detail}"),
        (kind, None) => kind,
    }
}
/// The name of an element on one line that shrinks to its space.
fn named(element: &InspectedElement) -> Element {
    let (kind, detail) = name(element);
    let line = row().flex_grow(1.).flex_basis(0.).min_width(0.).gap(5.);
    let line = line.child(label(kind).flex_shrink(0.));
    match detail {
        Some(detail) => line.child(cut(detail).color(ThemeColor::TextMuted)),
        None => line,
    }
}
/// `app::panels::List<app::Row>` as `List`.
fn short_type_name(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name)
}
/// The box inside border and padding.
fn content(element: &InspectedElement) -> Bounds {
    inset(inset(element.bounds, element.border), element.padding)
}
/// Moves the top, right, bottom and left edges inward, or outward if negative.
fn inset(b: Bounds, [top, right, bottom, left]: [f32; 4]) -> Bounds {
    Bounds {
        x: b.x + left,
        y: b.y + top,
        width: (b.width - left - right).max(0.),
        height: (b.height - top - bottom).max(0.),
    }
}
/// Text on one line that ends where its row does.
fn cut(text: impl Into<String>) -> Element {
    label(text)
        .text_overflow(TextOverflow::Ellipsis)
        .flex_grow(1.)
        .flex_basis(0.)
        .min_width(0.)
}
fn muted(text: impl Into<String>) -> Element {
    label(text).color(ThemeColor::TextMuted)
}
fn heading(text: impl Into<String>) -> Element {
    label(text)
        .text_overflow(TextOverflow::Ellipsis)
        .text_role(TextRole::Subheading)
}
/// The color that marks this in the content or the graph.
fn dot(color: Color) -> Element {
    column()
        .size(8., 8.)
        .flex_shrink(0.)
        .radius(2.)
        .background(color)
}
fn number(value: f32) -> String {
    let value = (value * 10.).round() / 10.;
    // Avoids "-0".
    (value + 0.).to_string()
}
fn size([width, height]: [f32; 2]) -> String {
    format!("{} × {}", number(width), number(height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_names_lose_their_paths_and_parameters() {
        assert_eq!(short_type_name("app::panels::List<app::Row>"), "List");
        assert_eq!(short_type_name("App"), "App");
    }

    #[test]
    fn the_panel_leaves_room_for_the_content() {
        let mut controls = Controls::default();
        let area = |controls: &Controls, viewport| {
            let b = controls.panel_area(viewport);
            [b.x, b.y, b.width, b.height]
        };
        assert_eq!(area(&controls, [1000., 600.]), [680., 0., 320., 600.]);
        controls.size = [2000.; 2];
        assert_eq!(area(&controls, [1000., 600.]), [120., 0., 880., 600.]);
        controls.dock = Dock::Bottom;
        assert_eq!(area(&controls, [1000., 600.]), [0., 80., 1000., 520.]);
        controls.dock = Dock::Left;
        assert_eq!(area(&controls, [200., 100.]), [0., 0., 200., 100.]);
        controls.picking = true;
        assert_eq!(area(&controls, [1000., 600.]), [0.; 4]);
    }
}
