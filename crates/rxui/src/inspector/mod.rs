//! The inspector: a window that shows the elements, problems, values and frames of an application.
//!
//! It is a view with the ready-made controls. [`install`] sets it up, and Command+Shift+I on macOS
//! or Ctrl+Shift+I on Linux opens and closes it. See `docs/inspector.md`.
mod pages;
#[cfg(test)]
mod tests;

use crate::{
    ElementRef, Entity, ListValue, Row, RowId, Selection, Value, WindowHandle, WindowId,
    WindowOptions,
    controls::{Sort, SplitPosition, TreeState},
    devtools::{self, Desk, Details, FrameInfo, Inspection, Listed, Problem, SourceInfo, Tool},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    hash::Hash,
    rc::Rc,
};

/// Frames in the list. The oldest go first.
const FRAMES: usize = 240;
/// Elements with fewer than this many around them are open at first.
const OPEN_DEPTH: usize = 4;

/// Gives the application an inspector, and starts to record why something changes.
///
/// Call it before the first value and window exist, because it knows only what was made later.
/// Command+Shift+I on macOS and Ctrl+Shift+I on Linux open it for the window with the keyboard, and
/// close it. These keys then do not reach the application.
///
/// ```no_run
/// # use rxui::{App, Entity, Ui, View, WindowOptions};
/// # struct Counter;
/// # impl View for Counter { fn build(&self, _: &mut Ui<'_, Self>) {} }
/// fn main() -> Result<(), rxui::AppError> {
///     #[cfg(feature = "devtools")]
///     rxui::inspector::install();
///     App::new("org.example.counter").run(|cx| {
///         cx.open_window(WindowOptions::new("Counter"), &Entity::new(Counter));
///     })
/// }
/// ```
pub fn install() {
    devtools::install(devtools::quietly(|| Rc::new(Inspector::new())));
}

/// Installs the inspector but records changes only while its window is open.
///
/// Call this before creating values and windows. The inspector can still show
/// their names and source locations when opened. Use [`install`] to include
/// startup history. `RXUI_DEVTOOLS=1` always records, even with the window closed.
pub fn install_on_demand() {
    devtools::install_on_demand(devtools::quietly(|| Rc::new(Inspector::new())));
}

/// Replaces the rows of a list. An equal list stays, so that nothing runs for it.
fn replace<T: PartialEq + 'static, K: Hash + Eq>(
    list: &ListValue<T>,
    rows: impl IntoIterator<Item = T>,
    key: impl Fn(&T) -> K,
) {
    let rows: Vec<T> = rows.into_iter().collect();
    let is_same = |old: &[Row<T>]| old.iter().map(|row| &**row).eq(rows.iter());
    if !list.with(is_same) {
        list.replace(rows, key);
    }
}

/// Opens and closes the window, and looks at the application for it.
struct Inspector {
    view: Entity<Panel>,
    window: RefCell<Option<WindowHandle>>,
    content: RefCell<Option<WindowHandle>>,
}
impl Inspector {
    fn new() -> Self {
        Self {
            view: Entity::new(Panel::new()),
            window: RefCell::default(),
            content: RefCell::default(),
        }
    }
}
impl Tool for Inspector {
    fn other_window(&self, source: &WindowHandle) -> Option<WindowHandle> {
        let (window, content) = (self.window.borrow(), self.content.borrow());
        let (tool, subject) = (window.as_ref()?, content.as_ref()?);
        if source == tool {
            Some(subject.clone())
        } else {
            (source == subject).then(|| tool.clone())
        }
    }
    fn toggle(&self, window: WindowId) {
        let open = self.window.take().filter(WindowHandle::is_open);
        if let Some(open) = open {
            open.close();
            return;
        }
        self.view.read(|panel| {
            panel.window.set(Some(window));
            panel.is_open.set(true);
        });
        let options = WindowOptions::new("Inspector")
            .size([820., 600.])
            .min_size([480., 320.]);
        *self.window.borrow_mut() = Some(devtools::open(options, &self.view));
        devtools::watch(true);
    }
    fn refresh(&self, desk: &mut Desk<'_>) {
        let row = self.view.read(|panel| panel.refresh(desk));
        let selected = self.view.read(|panel| panel.window.get());
        *self.content.borrow_mut() = selected.and_then(|window| desk.handle(window));
        if let (Some(row), Some(window)) = (row, &*self.window.borrow()) {
            devtools::inside(window, || {
                self.view
                    .update(|panel, cx| cx.reveal_row(&panel.tree_list, row));
            });
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Elements,
    Problems,
    Values,
    Updates,
}
/// An element in the tree.
#[derive(Clone, Debug, PartialEq)]
struct Node {
    id: u32,
    parent: Option<u32>,
    label: String,
    /// The view that starts here.
    view: Option<String>,
    has_problem: bool,
}
/// A problem in the list. Problems have no number of their own, so their place in the list counts.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    at: usize,
    problem: Problem,
    /// The name of the element.
    label: Option<String>,
}
/// A line of the details: a name, a value and where it is from.
#[derive(Clone, Debug, PartialEq)]
struct Fact {
    name: &'static str,
    value: String,
    source: Option<String>,
}
/// What the details show about the chosen element.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    label: String,
    place: Option<String>,
    problems: Vec<String>,
    size: Vec<Fact>,
    properties: Vec<Fact>,
    changes: Vec<String>,
    cost: Vec<Fact>,
}

/// The view in the window of the inspector.
struct Panel {
    /// The window that it looks at, or none if that one closed.
    window: Value<Option<WindowId>>,
    windows: Value<Vec<Listed>>,
    page: Value<Page>,

    /// What the last look found.
    inspection: RefCell<Inspection>,
    nodes: ListValue<Node>,
    tree: TreeState<Node, u32>,
    tree_list: ElementRef,
    chosen: Selection,
    /// The element below the pointer in one of the lists.
    hovered: Cell<Option<u32>>,
    /// An element that a click outside of the tree chose. The next look shows it.
    wanted: Cell<Option<u32>>,
    is_picking: Value<bool>,
    shown: Value<Option<Shown>>,

    problems: ListValue<Found>,
    problem_count: Value<usize>,

    values: ListValue<SourceInfo>,
    sort: Value<Option<Sort<&'static str>>>,
    widths: [Value<f32>; 2],

    /// The oldest first.
    frames: ListValue<FrameInfo>,
    frame: Selection,
    is_paused: Value<bool>,
    /// Time between two frames of the display, in milliseconds.
    interval: Value<f32>,

    splits: [Value<SplitPosition>; 2],
    is_open: Cell<bool>,
    /// The window of the elements in the tree, and its last frame that they show.
    seen: Cell<(Option<WindowId>, u64)>,
    /// The last frame that the list of frames has.
    listed: Cell<u64>,
}
impl Panel {
    fn new() -> Self {
        let nodes = ListValue::new();
        Self {
            window: Value::new(None),
            windows: Value::new(Vec::new()),
            page: Value::new(Page::Elements),
            tree: TreeState::new(&nodes, |node: &Node| node.id, |node| node.parent),
            inspection: RefCell::default(),
            nodes,
            tree_list: ElementRef::default(),
            chosen: Selection::new(),
            hovered: Cell::default(),
            wanted: Cell::default(),
            is_picking: Value::new(false),
            shown: Value::new(None),
            problems: ListValue::new(),
            problem_count: Value::new(0),
            values: ListValue::new(),
            sort: Value::new(None),
            widths: [Value::new(150.), Value::new(150.)],
            frames: ListValue::new(),
            frame: Selection::new(),
            is_paused: Value::new(false),
            interval: Value::new(0.),
            splits: [0.45, 0.5].map(|part| Value::new(SplitPosition::Fraction(part))),
            is_open: Cell::new(false),
            seen: Cell::default(),
            listed: Cell::default(),
        }
    }
    /// The window closes. The next look takes back what it changed in the application.
    fn close(&self) {
        self.is_open.set(false);
        devtools::look_again();
    }
    /// Shows an element of the application in the tree.
    fn choose(&self, element: u32) {
        self.page.set(Page::Elements);
        self.wanted.set(Some(element));
    }
    fn chosen_element(&self) -> Option<u32> {
        let row = self.chosen.get()?;
        self.nodes.get(row).map(|node| node.id)
    }

    /// Looks at the application. Returns a row of the tree that has to come into view.
    fn refresh(&self, desk: &mut Desk<'_>) -> Option<RowId> {
        let windows = desk.windows();
        let is_listed = |id: &WindowId| windows.iter().any(|window| window.id == *id);
        let window = self.window.get().filter(is_listed);
        let window = window.or_else(|| windows.first().map(|window| window.id));
        self.window.set(window);

        let before = self.seen.get().0;
        if let Some(before) = before.filter(|_| before != window || !self.is_open.get()) {
            desk.mark(before, None);
            desk.pick(before, false);
            self.is_picking.set(false);
        }
        if !self.is_open.get() {
            self.forget();
            devtools::watch(false);
            return None;
        }
        self.windows.set(windows);
        let Some(window) = window else {
            self.forget();
            return None;
        };
        if before != Some(window) {
            self.forget();
        }
        self.interval.set(desk.interval(window).as_secs_f32() * 1e3);

        let last = self.seen.get().1;
        let news = desk.frames(window, last + 1);
        let is_new = before != Some(window) || !news.is_empty();
        let number = news.last().map_or(last, |frame| frame.number);
        if is_new {
            self.look_at(desk, window, before != Some(window));
        }
        self.seen.set((Some(window), number));
        if self.page.get() == Page::Values {
            let key = |value: &SourceInfo| (value.place.clone(), value.column, value.kind.clone());
            replace(&self.values, devtools::sources(), key);
        }
        if !self.is_paused.get() && self.frame.get().is_none() {
            self.add_frames(desk, window);
        }

        let mut row = None;
        let pointed = self.point(desk, window);
        if let Some(element) = self.wanted.take() {
            row = self.tree.uncover(&element);
            if row.is_some() {
                self.chosen.set(row);
            }
        }
        let chosen = self.chosen_element();
        let details = chosen.and_then(|id| Some((id, desk.details(window, id)?)));
        let inspected = details.and_then(|(id, details)| self.describe(id, &details));
        self.shown.set(inspected);
        let chosen = chosen.filter(|_| self.page.get() == Page::Elements);
        desk.mark(window, pointed.or(self.hovered.get()).or(chosen));
        row
    }
    /// Follows the pointer while an element is picked, and returns the one below it.
    fn point(&self, desk: &mut Desk<'_>, window: WindowId) -> Option<u32> {
        let pick = desk.pointed(window);
        if !self.is_picking.get() {
            if pick.is_some() {
                desk.pick(window, false);
            }
            return None;
        }
        let Some(pick) = pick else {
            desk.pick(window, true);
            return None;
        };
        if pick.is_over {
            desk.pick(window, false);
            self.is_picking.set(false);
            if let Some(element) = pick.element {
                self.choose(element);
            }
        }
        pick.element
    }
    /// Reads the elements and problems.
    fn look_at(&self, desk: &mut Desk<'_>, window: WindowId, is_first: bool) {
        let Some(inspection) = desk.inspect(window) else {
            return;
        };
        let all = &inspection.elements;
        let with_problem: HashSet<_> = inspection.problems.iter().map(|p| p.element).collect();
        let nodes = all.iter().map(|element| Node {
            id: element.id,
            parent: element.parent,
            label: element.title(),
            view: element.view.map(devtools::short_type),
            has_problem: with_problem.contains(&Some(element.id)),
        });
        replace(&self.nodes, nodes, |node| node.id);
        if is_first {
            let open = all.iter().filter(|element| element.depth < OPEN_DEPTH);
            self.tree.replace_open(open.map(|element| element.id));
        }
        self.problem_count.set(inspection.problems.len());
        let found = inspection.problems.iter().enumerate().map(|(at, problem)| {
            let element = problem.element.and_then(|id| inspection.element(id));
            Found {
                at,
                problem: problem.clone(),
                label: element.map(devtools::Inspected::title),
            }
        });
        replace(&self.problems, found, |found| found.at);
        self.inspection.replace(inspection);
    }
    fn add_frames(&self, desk: &mut Desk<'_>, window: WindowId) {
        let news = desk.frames(window, self.listed.get() + 1);
        let Some(last) = news.last() else {
            return;
        };
        self.listed.set(last.number);
        let all = self.frames.with(|frames| {
            let old = frames.iter().map(|frame| FrameInfo::clone(frame));
            let all: Vec<_> = old.chain(news).collect();
            all[all.len().saturating_sub(FRAMES)..].to_vec()
        });
        replace(&self.frames, all, |frame| frame.number);
    }
    /// Drops what belongs to a window that is gone.
    fn forget(&self) {
        if self.seen.take().0.is_none() {
            return;
        }
        self.inspection.take();
        self.nodes.clear();
        self.problems.clear();
        self.problem_count.set(0);
        self.values.clear();
        self.frames.clear();
        self.frame.clear();
        self.chosen.clear();
        self.hovered.set(None);
        self.shown.set(None);
        self.listed.set(0);
    }
    fn describe(&self, id: u32, details: &Details) -> Option<Shown> {
        let inspection = self.inspection.borrow();
        let element = inspection.element(id)?;
        let fact = |name, value| Fact {
            name,
            value,
            source: None,
        };
        let [width, height] = details.sizes.clone();
        let [x, y, w, h] = element.rect.map(devtools::round);
        let mut size = vec![
            fact("Width", width),
            fact("Height", height),
            fact("Place", format!("{x}, {y}")),
        ];
        match element.visible {
            None => size.push(fact("Visible", "nothing of it".to_owned())),
            Some(visible) if visible != element.rect => {
                let [_, _, seen_w, seen_h] = visible.map(devtools::round);
                size.push(fact("Visible", format!("{seen_w} × {seen_h} of {w} × {h}")));
            }
            Some(_) => {}
        }
        if element.scrolls() {
            let [x, y] = element.offset.map(devtools::round);
            let [most_x, most_y] = element.range.map(devtools::round);
            size.push(fact("Scrolled", format!("{x}, {y} of {most_x}, {most_y}")));
        }
        let properties = details.properties.iter().map(|property| Fact {
            name: property.name,
            value: property.value.clone(),
            source: property.source.clone(),
        });
        let mut cost = vec![
            fact("Elements", details.elements.to_string()),
            fact("Instances", details.instances.to_string()),
        ];
        if element.runs > 0 {
            let idle = match element.idle_runs {
                0 => String::new(),
                idle => format!(", {idle} without a difference"),
            };
            cost.push(fact("Runs", format!("{}{idle}", element.runs)));
        }
        let problems = inspection.problems.iter();
        let problems = problems.filter(|problem| problem.element == Some(id));
        Some(Shown {
            label: element.title(),
            place: element.place.clone(),
            problems: problems.map(|problem| problem.message.clone()).collect(),
            size,
            properties: properties.collect(),
            changes: details.changes.iter().map(|c| c.text.clone()).collect(),
            cost,
        })
    }
    /// The frame that the user chose, or the newest one.
    fn frame_now(&self) -> Option<Row<FrameInfo>> {
        match self.frame.get() {
            Some(row) => self.frames.get(row),
            None => self.frames.with(|frames| frames.last().cloned()),
        }
    }
}
