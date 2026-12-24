//! Virtualized data tables: a fixed header over uniform rows, with controlled widths,
//! order and keyed selection.
use super::list_view::ListSelection;
use super::{callback, in_placement, local, propose, root_builders};
use crate::element::{ElementKind, Surface};
use crate::selection::{
    OpenEvent, Selection, SelectionMode, SelectionRows, TypeAhead, open_with_key, open_with_pointer,
};
use crate::{
    AccessError, AccessibilityHandle, AppContext, Axis, Dispatch, Element, Entity, FocusHandle,
    Icon, IntoElement, Key, KeyInput, KeyboardKey, ListSelectionEvent, Listener, Modifiers,
    NumericValue, PointerButton, PointerInput, ResizeEvent, ResizePhase, ScrollHandle, ScrollState,
    ScrollbarStyle, SemanticAction, SemanticRole, SortDirection, SplitPosition, TextAlign,
    TextOverflow, ThemeColor, ViewContext, button, column, icon, label, row, scrollbar,
};
use std::cell::Cell;
use std::rc::Rc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use taffy::prelude::{AlignItems, AlignSelf, Dimension, Display, JustifyContent};
use taffy::prelude::{auto, fr, length, line, minmax, percent};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// Width of the area that resizes a column, centered on the column's edge.
const HANDLE: f32 = 8.;
/// Width change of one key press, as for a split's divider.
const STEP: f32 = 8.;
/// Widest a column can be dragged.
const MAX_WIDTH: f32 = 8192.;
/// Lets a table give way before its siblings where a parent is too small, although it
/// is by far the largest child when it has many rows.
const SHRINK: f32 = 1e6;

/// One column of a [`Table`]: a stable key, the header's title and how the column is
/// sized and aligned.
///
/// ```
/// use rxui::prelude::*;
/// let columns = [
///     TableColumn::new("name", "Name").fill().sortable(),
///     TableColumn::new("size", "Size").width(80.).align(TextAlign::End).sortable().resizable(),
/// ];
/// # use rxui::TextAlign;
/// ```
#[must_use = "pass the column to Table::columns"]
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumn {
    key: Key,
    title: String,
    width: f32,
    min_width: f32,
    fill: bool,
    align: TextAlign,
    sortable: bool,
    resizable: bool,
}
impl TableColumn {
    /// A column 120 units wide. `key` identifies it in [`TableSort`] and
    /// [`TableResizeEvent`], and must be unique within the table.
    pub fn new(key: impl Into<Key>, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            width: 120.,
            min_width: 40.,
            fill: false,
            align: TextAlign::Start,
            sortable: false,
            resizable: false,
        }
    }
    /// The column's key.
    pub fn key(&self) -> &Key {
        &self.key
    }
    /// Logical width, including the space around the cell's content.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    /// Smallest logical width; 40 by default.
    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }
    /// Takes the space that the other columns leave, down to the minimum width, instead
    /// of a fixed width. Several filling columns share the space equally. A filling
    /// column has no width of its own to resize; resize the columns around it.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
    /// Alignment of the title and the cells; the start by default.
    pub fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }
    /// Lets the header propose an order through [`Table::on_sort`].
    pub fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }
    /// Lets the column's edge propose widths through [`Table::on_resize`].
    pub fn resizable(mut self) -> Self {
        self.resizable = true;
        self
    }
}

/// The column that orders a table's rows, and the proposal to order them by one.
///
/// Sort the rows and store it to accept it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableSort {
    /// Key of the column.
    pub column: Key,
    /// Direction of the order.
    pub direction: SortDirection,
}

/// Proposed width of a [`Table`] column.
///
/// Store it to accept it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TableResizeEvent {
    /// Key of the column.
    pub column: Key,
    /// Proposed logical width, at least the column's minimum.
    pub width: f32,
    /// Gesture stage. Escape cancels a drag and proposes the width at its start.
    pub phase: ResizePhase,
}

/// Placement-local scrolling and type-ahead.
struct TableState {
    rows: ScrollHandle,
    columns: ScrollHandle,
    typeahead: TypeAhead,
    origin: Instant,
    /// Where the active row was last, which is where it is unless the rows changed.
    active: Rc<Cell<usize>>,
}
impl Default for TableState {
    fn default() -> Self {
        Self {
            rows: ScrollHandle::new(),
            columns: ScrollHandle::new(),
            typeahead: TypeAhead::default(),
            origin: Instant::now(),
            active: Rc::default(),
        }
    }
}

/// Controlled data table builder: columns under a header that stays in place, over
/// virtualized rows of one height.
///
/// The application owns the rows, the column widths, the order and the selection. The
/// table describes the visible rows and proposes changes. It is as tall as its rows
/// unless it is given a height, and scrolls where its parent has less space, so a table
/// with many rows needs a parent of bounded height or [`Table::fill_height`].
///
/// With a [`Table::selection`], the rows are one Tab stop and take the same keys and
/// clicks as a [`crate::ListView`]. The headers are another Tab stop; Left and Right
/// move between them, Enter or Space sorts, and Shift with Left or Right resizes.
///
/// ```
/// use rxui::prelude::*;
/// struct Build { facts: Vec<(&'static str, String)> }
/// impl View for Build {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         table(cx)
///             .accessibility_label("Build")
///             .columns([
///                 TableColumn::new("name", "Name"),
///                 TableColumn::new("value", "Value").fill(),
///             ])
///             .rows(self.facts.len(), |i| {
///                 let (name, value) = &self.facts[i];
///                 [label(*name), label(value)]
///             })
///     }
/// }
/// ```
#[must_use = "attach the table to a parent or return it from View::view"]
pub struct Table<'a> {
    root: Element,
    sized: bool,
    state: Entity<TableState>,
    scroll: ScrollHandle,
    scroll_state: Option<ScrollState>,
    column_scroll: ScrollHandle,
    active: Rc<Cell<usize>>,
    mount: Option<crate::MountId>,
    row_height: f32,
    inset: f32,
    bars: ScrollbarStyle,
    columns: Vec<TableColumn>,
    count: usize,
    render: Box<dyn FnMut(usize) -> Vec<Element> + 'a>,
    key: Rc<dyn Fn(usize) -> Key>,
    text: Option<Rc<dyn Fn(usize) -> String>>,
    selection: Option<ListSelection>,
    sort: Option<TableSort>,
    on_change: Option<Listener<ListSelectionEvent>>,
    on_open: Option<Listener<OpenEvent>>,
    on_sort: Option<Listener<TableSort>>,
    on_resize: Option<Listener<TableResizeEvent>>,
}

/// Creates a table whose scrolling and type-ahead belong to this call site in the
/// current placement.
///
/// Tables built in a loop need [`table_keyed`].
///
/// See [`Table`] for an example.
#[track_caller]
pub fn table<'a, T>(cx: &ViewContext<'_, T>) -> Table<'a> {
    table_keyed(cx, ())
}

/// Like [`table`], with separate state per key at one call site.
#[track_caller]
pub fn table_keyed<'a, T>(cx: &ViewContext<'_, T>, key: impl std::hash::Hash) -> Table<'a> {
    let state: Entity<TableState> = local(cx, key);
    let (scroll, column_scroll, active) = {
        let state = state.read(cx);
        (
            state.rows.clone(),
            state.columns.clone(),
            state.active.clone(),
        )
    };
    let theme = cx.theme();
    let sizes = theme.sizes();
    Table {
        root: column().fill_width(),
        sized: false,
        state,
        scroll_state: scroll.window_state(cx),
        scroll,
        column_scroll,
        active,
        mount: crate::ReadContext::placement_scope(cx),
        row_height: sizes.row_height,
        inset: sizes.row_padding_x,
        bars: ScrollbarStyle::platform(),
        columns: Vec::new(),
        count: 0,
        render: Box::new(|_| Vec::new()),
        key: Rc::new(Key::from),
        text: None,
        selection: None,
        sort: None,
        on_change: None,
        on_open: None,
        on_sort: None,
        on_resize: None,
    }
}

impl<'a> Table<'a> {
    /// The columns, from left to right.
    pub fn columns(mut self, columns: impl IntoIterator<Item = TableColumn>) -> Self {
        self.columns = columns.into_iter().collect();
        self
    }
    /// Sets `count` rows, describing row `index` with `cells`: one element per column, in
    /// order. The closure runs for the visible rows only and may borrow application
    /// state. Missing cells stay empty and extra ones are dropped.
    ///
    /// A label fills its column, follows the column's alignment and shortens long text
    /// with an ellipsis, unless it chooses its own. Other elements keep their size, as do
    /// labels with a size or padding, such as a [`crate::badge`].
    pub fn rows<R>(mut self, count: usize, mut cells: impl FnMut(usize) -> R + 'a) -> Self
    where
        R: IntoIterator<Item: IntoElement>,
    {
        self.count = count;
        self.render = Box::new(move |index| {
            cells(index)
                .into_iter()
                .map(IntoElement::into_element)
                .collect()
        });
        self
    }
    /// Stable identity of row `index`; the index by default. Set it when rows can be
    /// sorted, inserted or removed, so that the selection and the state of mounted cells
    /// stay with their row. Keys must be unique.
    ///
    /// Input needs the keys of rows that are not visible, so the closure owns what it
    /// reads, such as an `Rc` of the order. It runs for every row only to select a range
    /// or to find a row that moved.
    pub fn row_keys<K: Into<Key>>(mut self, key: impl Fn(usize) -> K + 'static) -> Self {
        self.key = Rc::new(move |index| key(index).into());
        self
    }
    /// Height of every row and of the header; the theme's `row_height` by default.
    pub fn row_height(mut self, height: f32) -> Self {
        self.row_height = height;
        self
    }
    /// Makes rows selectable, with the current controlled selection of row keys. Update
    /// it in response to [`ListSelectionEvent`]. Without it the rows cannot be selected
    /// or focused.
    pub fn selection(mut self, selection: &ListSelection) -> Self {
        self.selection = Some(selection.clone());
        self
    }
    /// Lets typing select the next row whose text, given by `text`, starts with what is
    /// typed. The closure runs for every row on each typed key.
    pub fn type_ahead(mut self, text: impl Fn(usize) -> String + 'static) -> Self {
        self.text = Some(Rc::new(text));
        self
    }
    /// The order that the rows are in, which the header shows.
    pub fn sort(mut self, sort: Option<&TableSort>) -> Self {
        self.sort = sort.cloned();
        self
    }
    /// Receives selection proposals.
    pub fn on_change(mut self, listener: Listener<ListSelectionEvent>) -> Self {
        Listener::append(&mut self.on_change, listener);
        self
    }
    /// Asks the application to act on a row, such as opening a file: a double click opens
    /// the row under it, and Enter the active row of a table with a selection.
    pub fn on_open(mut self, listener: Listener<OpenEvent>) -> Self {
        Listener::append(&mut self.on_open, listener);
        self
    }
    /// Receives order proposals from [`TableColumn::sortable`] headers. A header proposes
    /// ascending order first, and the other direction when it is already sorted.
    pub fn on_sort(mut self, listener: Listener<TableSort>) -> Self {
        Listener::append(&mut self.on_sort, listener);
        self
    }
    /// Receives width proposals for [`TableColumn::resizable`] columns.
    pub fn on_resize(mut self, listener: Listener<TableResizeEvent>) -> Self {
        Listener::append(&mut self.on_resize, listener);
        self
    }
    /// Scrolls the rows through an application-owned handle, to reveal a row with
    /// [`ScrollHandle::reveal_row`] or to read the offset.
    pub fn scroll_handle(mut self, handle: &ScrollHandle, cx: &impl crate::ReadContext) -> Self {
        self.scroll = handle.clone();
        self.scroll_state = handle.window_state(cx);
        self
    }
    /// Gutter or overlay scrollbars, each shown only while its axis overflows;
    /// [`ScrollbarStyle::platform`] by default.
    pub fn scrollbar_style(mut self, style: ScrollbarStyle) -> Self {
        self.bars = style;
        self
    }
    /// Fixed logical height.
    pub fn height(mut self, height: f32) -> Self {
        self.root = self.root.height(height);
        self.sized = true;
        self
    }
    /// Fills the parent's content height.
    pub fn fill_height(mut self) -> Self {
        self.root = self.root.fill_height();
        self.sized = true;
        self
    }
}
root_builders!(Table<'_>);

/// Consecutive rows, copied for one input event.
#[derive(Default)]
struct Rows {
    start: usize,
    keys: Vec<Key>,
    texts: Vec<String>,
}
impl SelectionRows for Rows {
    fn len(&self) -> usize {
        self.start + self.keys.len().max(self.texts.len())
    }
    fn key(&self, index: usize) -> &Key {
        &self.keys[index - self.start]
    }
    fn index(&self, key: &Key) -> Option<usize> {
        Some(self.start + self.keys.iter().position(|k| k == key)?)
    }
    fn label(&self, index: usize) -> &str {
        &self.texts[index - self.start]
    }
}

/// What the input listeners of the rows share.
struct Shared {
    count: usize,
    key: Rc<dyn Fn(usize) -> Key>,
    text: Option<Rc<dyn Fn(usize) -> String>>,
    selection: ListSelection,
    active: Rc<Cell<usize>>,
    state: Entity<TableState>,
    scroll: ScrollHandle,
    column_scroll: ScrollHandle,
    mount: Option<crate::MountId>,
    row_height: f32,
    page: usize,
    change: Option<Listener<ListSelectionEvent>>,
    open: Option<Listener<OpenEvent>>,
}
impl Shared {
    /// Finds a row, starting where the active one was last.
    fn index_of(&self, key: &Key) -> Option<usize> {
        let last = self.active.get();
        if last < self.count && (self.key)(last) == *key {
            return Some(last);
        }
        (0..self.count).find(|index| (self.key)(*index) == *key)
    }
    /// The active row: the selection's, else the first.
    fn active(&self) -> Option<usize> {
        let index = self.selection.active().and_then(|key| self.index_of(key));
        let index = index.or((self.count > 0).then_some(0))?;
        self.active.set(index);
        Some(index)
    }
    /// Proposes `next`, whose active row is `to`, if it differs. `reveal` scrolls to
    /// that row.
    fn propose(
        &self,
        next: Selection,
        to: usize,
        reveal: bool,
        cx: &mut AppContext<'_>,
    ) -> Result<Dispatch, AccessError> {
        if next == self.selection.0 {
            return Ok(Dispatch::Unchanged);
        }
        self.active.set(to);
        if reveal {
            let _ = in_placement(cx, self.mount, |cx| {
                self.scroll.reveal_row(cx, to, self.row_height)
            });
        }
        propose(
            self.change.as_ref(),
            &ListSelectionEvent {
                selection: ListSelection(next),
            },
            cx,
        )
    }
    /// The selection after moving to row `to`; `toggle` and `extend` are as in
    /// [`Selection::move_to`].
    fn moved(&self, to: usize, modifiers: Modifiers, toggle: bool, extend: bool) -> Selection {
        let mut next = self.selection.0.clone();
        // Only a range needs the keys of other rows.
        let mut from = to;
        let mut range = to..=to;
        if modifiers.shift && extend && next.mode == SelectionMode::Multiple {
            from = self.active().unwrap_or(to);
            let anchor = next.anchor.as_ref().and_then(|key| self.index_of(key));
            let anchor = anchor.unwrap_or(from);
            range = anchor.min(to).min(from)..=anchor.max(to).max(from);
        }
        let rows = Rows {
            start: *range.start(),
            keys: range.map(|index| (self.key)(index)).collect(),
            ..Rows::default()
        };
        next.move_to(&rows, from, to, modifiers, toggle, extend);
        next
    }
    fn on_key(&self, input: &KeyInput, cx: &mut AppContext<'_>) -> Result<Dispatch, AccessError> {
        // Headers and controls in cells handle their own keys.
        if input.target != input.current_target {
            return Ok(Dispatch::Unchanged);
        }
        let m = input.event.modifiers;
        let (Some(from), Some(last)) = (self.active(), self.count.checked_sub(1)) else {
            return Ok(Dispatch::Unchanged);
        };
        if let Some(opened) = open_with_key(input, Some(&(self.key)(from)), self.open.as_ref(), cx)
        {
            return opened;
        }
        if m.alt {
            return Ok(Dispatch::Unchanged);
        }
        let to = match &input.event.key {
            KeyboardKey::ArrowDown => (from + 1).min(last),
            KeyboardKey::ArrowUp => from.saturating_sub(1),
            KeyboardKey::Home => 0,
            KeyboardKey::End => last,
            KeyboardKey::PageDown => (from + self.page).min(last),
            KeyboardKey::PageUp => from.saturating_sub(self.page),
            key @ (KeyboardKey::ArrowLeft | KeyboardKey::ArrowRight)
                if m == Modifiers::default() =>
            {
                // The scrollbars are no Tab stops, so the rows scroll sideways.
                input.prevent_default();
                let step = if *key == KeyboardKey::ArrowLeft {
                    -40.
                } else {
                    40.
                };
                let _ = in_placement(cx, self.mount, |cx| {
                    self.column_scroll.scroll_by(cx, [step, 0.])
                });
                return Ok(Dispatch::Handled);
            }
            KeyboardKey::Space => {
                input.prevent_default();
                return self.propose(self.moved(from, m, true, true), from, true, cx);
            }
            KeyboardKey::Character(c) if m.primary() && c.eq_ignore_ascii_case("a") => {
                if self.selection.mode() != SelectionMode::Multiple {
                    return Ok(Dispatch::Unchanged);
                }
                input.prevent_default();
                let mut next = self.selection.0.clone();
                next.select_all(&Rows {
                    keys: (0..self.count).map(|index| (self.key)(index)).collect(),
                    ..Rows::default()
                });
                return self.propose(next, from, true, cx);
            }
            KeyboardKey::Character(typed)
                if !m.control
                    && !m.meta
                    && !typed.is_empty()
                    && !typed.chars().any(char::is_control) =>
            {
                let Some(text) = &self.text else {
                    return Ok(Dispatch::Unchanged);
                };
                input.prevent_default();
                let rows = Rows {
                    texts: (0..self.count).map(|index| text(index)).collect(),
                    ..Rows::default()
                };
                let found = self.state.try_update(cx, |s, _| {
                    let time = s.origin.elapsed();
                    s.typeahead.find(&rows, from, typed, time)
                })?;
                return match found {
                    Some(to) => self.propose(self.moved(to, m, false, false), to, true, cx),
                    None => Ok(Dispatch::Unchanged),
                };
            }
            _ => return Ok(Dispatch::Unchanged),
        };
        input.prevent_default();
        self.state.try_update(cx, |s, _| s.typeahead.clear())?;
        self.propose(self.moved(to, m, false, true), to, true, cx)
    }
}

impl TableColumn {
    /// The minimum width, which leaves room for the space around the content.
    fn min(&self, inset: f32) -> f32 {
        self.min_width.max(2. * inset)
    }
    /// The width before free space is shared: a filling column's minimum.
    fn basis(&self, inset: f32) -> f32 {
        if self.fill {
            self.min(inset)
        } else {
            self.width.max(self.min(inset)).min(MAX_WIDTH)
        }
    }
    /// Sizes a header or body cell. Both use the same flex sizes, so they line up.
    /// `margin` is space on each side outside the cell's box.
    fn size(&self, cell: Element, inset: f32, margin: f32) -> Element {
        let width = self.basis(inset) - 2. * margin;
        cell.layout(|s| {
            s.size.width = auto();
            s.flex_basis = Dimension::length(width);
            s.min_size.width = length(width);
            s.flex_grow = if self.fill { 1. } else { 0. };
            s.flex_shrink = 0.;
            s.margin.left = length(margin);
            s.margin.right = length(margin);
        })
    }
    fn justify(&self) -> JustifyContent {
        match self.align {
            TextAlign::End | TextAlign::Right => JustifyContent::FLEX_END,
            TextAlign::Center => JustifyContent::CENTER,
            _ => JustifyContent::FLEX_START,
        }
    }
    /// Places what the application returned for a cell.
    fn cell(&self, content: Element, inset: f32) -> Element {
        // A label with its own box, such as a badge, keeps its size.
        let text = text_of(&content).is_some()
            && content.0.layout_overrides == 0
            && content.0.surface == Surface::Plain;
        let mut cell = if text {
            let aligned = content
                .0
                .text_style
                .as_ref()
                .is_some_and(|style| style.align.is_some());
            if aligned || self.align == TextAlign::Start {
                content
            } else {
                content.text_align(self.align)
            }
        } else {
            row()
                .align_self(AlignSelf::STRETCH)
                .align_items(AlignItems::CENTER)
                .justify_content(self.justify())
                .clip()
                .child(content)
        };
        let semantics = cell.0.semantics.get_or_insert_with(Default::default);
        semantics.role.get_or_insert(SemanticRole::TableCell);
        self.size(cell, inset, inset)
    }
}

/// The text of a cell that is a label.
fn text_of(cell: &Element) -> Option<&str> {
    match &cell.0.kind {
        ElementKind::Label(text) => Some(text),
        ElementKind::RichText(rich) => Some(&rich.text),
        _ => None,
    }
}

/// Proposes widths of one column.
#[derive(Clone)]
struct Resize {
    listener: Listener<TableResizeEvent>,
    column: Key,
    min: f32,
    width: f32,
}
impl Resize {
    fn to(
        &self,
        width: f32,
        phase: ResizePhase,
        cx: &mut AppContext<'_>,
    ) -> Result<Dispatch, AccessError> {
        let event = TableResizeEvent {
            column: self.column.clone(),
            width: width.max(self.min).min(MAX_WIDTH),
            phase,
        };
        self.listener.dispatch(&event, cx)
    }
    /// The area that drags the column's edge. `leading` is for the left edge, which is
    /// the one that moves when a filling column before it gives way.
    ///
    /// It holds a split divider in a box so wide that the divider can move from zero to
    /// the largest width. The box is placed to put the divider on the edge.
    fn handle(&self, title: &str, leading: bool, focus: FocusHandle) -> Element {
        let (mut min_first, mut min_second) = (self.min, 0.);
        let mut position = self.width;
        if leading {
            std::mem::swap(&mut min_first, &mut min_second);
            position = MAX_WIDTH - self.width;
        }
        let drag = self.clone();
        let mut divider = Element::new(ElementKind::Splitter(Box::new(
            crate::controls::SplitterProps {
                axis: Axis::Horizontal,
                position: SplitPosition::Pixels(position),
                min_first,
                min_second,
                divider: HANDLE,
                resize: Some(callback(move |event: &ResizeEvent, cx| {
                    if event.phase == ResizePhase::Begin {
                        // The header takes the keys that resize the column.
                        focus.focus_bound(cx);
                    }
                    let width = if leading {
                        event.available - event.first_size
                    } else {
                        event.first_size
                    };
                    drag.to(width, event.phase, cx)
                })),
                dock: false,
            },
        )))
        .color(ThemeColor::Divider)
        .hover_style(crate::PaintStyle::new().color(ThemeColor::TextMuted))
        .tab_stop(false)
        .accessibility_hidden(true)
        .absolute()
        .left(position)
        .top(0.)
        .bottom(0.)
        .width(HANDLE);
        divider.0.key = Some("divider".into());
        let adjust = self.clone();
        row()
            .width(HANDLE)
            .flex_shrink(0.)
            .margin_x(-HANDLE / 2.)
            .align_self(AlignSelf::STRETCH)
            .z_index(1)
            .accessibility_role(SemanticRole::Splitter)
            .accessibility_label(format!("{title} width"))
            .accessibility_orientation(Axis::Vertical)
            .accessibility_numeric_value(NumericValue {
                value: self.width,
                min: self.min,
                max: MAX_WIDTH,
                step: Some(STEP),
            })
            .on_semantic_action(callback(move |event: &SemanticAction, cx| match event {
                SemanticAction::SetNumericValue { value, .. } => {
                    adjust.to(*value, ResizePhase::Accessibility, cx)
                }
                _ => Ok(Dispatch::Unchanged),
            }))
            .child(
                row()
                    .absolute()
                    .left(-position)
                    .top(0.)
                    .bottom(0.)
                    .width(MAX_WIDTH + HANDLE)
                    .child(divider),
            )
    }
}

/// A header cell with the title and the sort glyph.
fn header_cell(
    column: &TableColumn,
    index: usize,
    inset: f32,
    direction: Option<SortDirection>,
    on_sort: Option<&Listener<TableSort>>,
    resize: Option<(&Resize, FocusHandle)>,
) -> Element {
    let title = label(column.title.clone())
        .flex_shrink(1.)
        .min_width(0.)
        .text_overflow(TextOverflow::Ellipsis);
    let glyph = direction.map(|direction| {
        icon(match direction {
            SortDirection::Ascending => Icon::CHEVRON_UP,
            SortDirection::Descending => Icon::CHEVRON_DOWN,
        })
        .size(12., 12.)
        .flex_shrink(0.)
    });
    let mut content = row()
        .fill_width()
        .fill_height()
        .gap(4.)
        .align_items(AlignItems::CENTER)
        .justify_content(column.justify());
    // The glyph goes on the inner side, so that the title lines up with the cells.
    content = if column.justify() == JustifyContent::FLEX_END {
        content.children(glyph).child(title)
    } else {
        content.child(title).children(glyph)
    };
    let mut cell = match on_sort.filter(|_| column.sortable) {
        Some(on_sort) => {
            let on_sort = on_sort.clone();
            let next = TableSort {
                column: column.key.clone(),
                direction: match direction {
                    Some(SortDirection::Ascending) => SortDirection::Descending,
                    _ => SortDirection::Ascending,
                },
            };
            // The border would shift the title from the cells.
            button(content)
                .border(0., ThemeColor::Border)
                .on_click(callback(move |_, cx| on_sort.dispatch(&next, cx)))
        }
        None => row().focusable(resize.is_some()).child(content),
    };
    if let Some((resize, focus)) = resize {
        let resize = resize.clone();
        cell = cell
            .focus_handle(focus)
            .on_key_down(callback(move |input: &KeyInput, cx| {
                let shift = Modifiers {
                    shift: true,
                    ..Modifiers::default()
                };
                let step = match input.event.key {
                    KeyboardKey::ArrowLeft => -STEP,
                    KeyboardKey::ArrowRight => STEP,
                    _ => return Ok(Dispatch::Unchanged),
                };
                if input.event.modifiers != shift {
                    return Ok(Dispatch::Unchanged);
                }
                input.prevent_default();
                resize.to(resize.width + step, ResizePhase::Keyboard, cx)
            }));
    }
    cell = cell
        .key(column.key.clone())
        .list_row(false)
        .fill_height()
        .color(if direction.is_some() {
            ThemeColor::Text
        } else {
            ThemeColor::TextMuted
        })
        .accessibility_role(SemanticRole::ColumnHeader)
        .accessibility_label(column.title.clone())
        .accessibility_column_index(index);
    cell.0
        .semantics
        .get_or_insert_with(Default::default)
        .sort_direction = direction;
    column.size(cell, inset, 0.)
}

impl IntoElement for Table<'_> {
    fn into_element(self) -> Element {
        let Self {
            mut root,
            columns,
            count,
            mut render,
            row_height,
            inset,
            ..
        } = self;
        let width: f32 = columns.iter().map(|c| c.basis(inset)).sum();
        let height = row_height * (count as f32 + 1.);
        let selectable = self.selection.is_some();
        let multiple =
            self.selection.as_ref().map(ListSelection::mode) == Some(SelectionMode::Multiple);
        let page = self
            .scroll_state
            .map_or(1, |s| (s.viewport[1] / row_height).floor() as usize)
            .max(1);

        // The header.
        let first_fill = columns.iter().position(|c| c.fill);
        let mut header = row()
            .key("header")
            .fill_width()
            .height(row_height)
            .flex_shrink(0.)
            .clip()
            .accessibility_role(SemanticRole::TableRow);
        let mut interactive = false;
        for (index, column) in columns.iter().enumerate() {
            let resize = self
                .on_resize
                .as_ref()
                .filter(|_| column.resizable && !column.fill)
                .map(|listener| Resize {
                    listener: listener.clone(),
                    column: column.key.clone(),
                    min: column.min(inset),
                    width: column.basis(inset),
                });
            let direction = self
                .sort
                .as_ref()
                .filter(|sort| sort.column == column.key)
                .map(|sort| sort.direction);
            let focus = FocusHandle::new();
            let cell = header_cell(
                column,
                index,
                inset,
                direction,
                self.on_sort.as_ref(),
                resize.as_ref().map(|resize| (resize, focus.clone())),
            );
            interactive |= resize.is_some() || (column.sortable && self.on_sort.is_some());
            let leading = first_fill.is_some_and(|fill| fill < index);
            let handle = resize.map(|r| r.handle(&column.title, leading, focus));
            header = if leading {
                header.children(handle).child(cell)
            } else {
                header.child(cell).children(handle)
            };
        }
        if interactive {
            header = header.roving_focus(Axis::Horizontal);
        }

        // The rows.
        let shared = Rc::new(Shared {
            count,
            key: self.key.clone(),
            text: self.text,
            selection: self
                .selection
                .unwrap_or_else(|| ListSelection::new(SelectionMode::Single)),
            active: self.active,
            state: self.state,
            scroll: self.scroll.clone(),
            column_scroll: self.column_scroll.clone(),
            mount: self.mount,
            row_height,
            page,
            change: self.on_change,
            open: self.on_open,
        });
        // Set by a press on the rows for the root to take the focus. A focus handle would
        // pass it on to the first header or control in a cell.
        let pressed = Rc::new(Cell::new(false));
        let active_handle = AccessibilityHandle::new();
        let mut body = crate::virtual_list::virtual_list_in(
            count,
            row_height,
            &self.scroll,
            self.scroll_state,
            |index| {
                let key = (shared.key)(index);
                let mut cells = render(index);
                cells.truncate(columns.len());
                let selected = shared.selection.is_selected(&key);
                let mut row = row()
                    .key(key.clone())
                    .padding(0.)
                    .align_items(AlignItems::CENTER)
                    .text_overflow(TextOverflow::Ellipsis)
                    .accessibility_role(SemanticRole::TableRow)
                    .accessibility_row_index(index);
                if selectable {
                    // Assistive technology reads the active row while the table has focus.
                    let name: Vec<_> = cells.iter().filter_map(text_of).collect();
                    row = row
                        .accessibility_label(name.join(", "))
                        .accessibility_selected(selected);
                    let active = shared.selection.active().map_or(index == 0, |a| *a == key);
                    if active {
                        row = row.accessibility_handle(active_handle.clone());
                    }
                    let assist = shared.clone();
                    row = row.on_semantic_action(callback(move |event: &SemanticAction, cx| {
                        match event {
                            SemanticAction::Activate(_) | SemanticAction::Select(_) => {
                                let next = assist.moved(index, Modifiers::default(), true, true);
                                assist.propose(next, index, true, cx)
                            }
                            _ => Ok(Dispatch::Unchanged),
                        }
                    }));
                }
                if selectable || shared.open.is_some() {
                    let (press, pressed) = (shared.clone(), pressed.clone());
                    row = row.list_row(selected).on_pointer_down(callback(
                        move |event: &PointerInput, cx| {
                            // Controls in cells handle their own presses.
                            if event.button != Some(PointerButton::Primary)
                                || event.target != event.current_target
                            {
                                return Ok(Dispatch::Unchanged);
                            }
                            let mut result = Dispatch::Unchanged;
                            if selectable {
                                pressed.set(true);
                                // Scrolling would move the row from under a second press.
                                let next = press.moved(index, event.modifiers, true, true);
                                result = press.propose(next, index, false, cx)?;
                            }
                            let opened = open_with_pointer(event, &key, press.open.as_ref(), cx)?;
                            Ok(result.merge(opened))
                        },
                    ));
                }
                for (at, (column, content)) in columns.iter().zip(cells).enumerate() {
                    row = row.child(
                        column
                            .cell(content, inset)
                            .accessibility_row_index(index)
                            .accessibility_column_index(at),
                    );
                }
                row
            },
        )
        .plain()
        .scrollbars(false)
        .into_element();

        if selectable {
            let blank = pressed.clone();
            body = body.on_pointer_down(callback(move |event: &PointerInput, _| {
                if event.target == event.current_target {
                    blank.set(true);
                }
                Ok(Dispatch::Unchanged)
            }));
            let keys = shared.clone();
            root = root
                .focusable(true)
                .accessibility_active_descendant(active_handle)
                .on_pointer_down(callback(move |event: &PointerInput, _| {
                    if pressed.take() {
                        event.focus();
                        event.prevent_default();
                        event.stop_propagation();
                    }
                    Ok(Dispatch::Unchanged)
                }))
                .on_key_down(callback(move |input: &KeyInput, cx| keys.on_key(input, cx)));
        }

        // Header and rows share one horizontal viewport, so they cannot come apart. The
        // rows have their own vertical one inside it, whose scrollbar is outside.
        let viewport = column()
            .fill_width()
            .fill_height()
            .min_width(0.)
            .min_height(0.)
            .scroll_x()
            .scroll_handle(self.column_scroll.clone())
            .layout(|s| {
                s.grid_column = line(1);
                s.grid_row = line(1);
            })
            .child(
                column()
                    .fill_width()
                    .fill_height()
                    .min_width(width)
                    .child(header)
                    .child(body),
            );
        let thickness = self.bars.default_thickness();
        let overflow = crate::controls::Overflow {
            content: [width, height],
            gutter: match self.bars {
                ScrollbarStyle::Classic => thickness,
                ScrollbarStyle::Overlay => 0.,
            },
        };
        let bar = |handle: ScrollHandle, axis: Axis| {
            let mut bar = scrollbar(handle, axis);
            bar = match axis {
                Axis::Horizontal => bar.key("horizontal").height(thickness),
                Axis::Vertical => bar.key("vertical").width(thickness).layout(|s| {
                    // Beside the rows, below the header.
                    s.size.height = auto();
                    s.margin.top = length(row_height);
                }),
            };
            if let ElementKind::Scrollbar(props) = &mut bar.0.kind {
                props.overflow = Some(overflow);
            }
            if selectable {
                // The table handles keyboard scrolling.
                bar = bar.focusable(false);
            }
            self.bars.place(bar, axis)
        };
        // The line under the header also spans the vertical scrollbar's gutter.
        let rule = row()
            .key("rule")
            .absolute()
            .left(0.)
            .right(0.)
            .top(0.)
            .height(row_height)
            .border_bottom(1.)
            .border_color(ThemeColor::Divider);
        let sized = self.sized;
        root = root
            .accessibility_role(SemanticRole::Table)
            .accessibility_multiselectable(multiple)
            .layout(|s| {
                s.display = Display::Grid;
                s.grid_template_columns = vec![minmax(length(0.), fr(1.))];
                s.grid_template_rows = vec![minmax(length(0.), fr(1.))];
                if s.min_size.width == auto() {
                    s.min_size.width = length(0.);
                }
                s.min_size.height = length(0.);
                if !sized {
                    s.size.height = length(height);
                    s.max_size.height = percent(1.);
                    s.flex_shrink = SHRINK;
                }
            })
            .child(rule)
            .child(viewport)
            .child(bar(self.scroll, Axis::Vertical))
            .child(bar(self.column_scroll, Axis::Horizontal));
        let semantics = root.0.semantics.get_or_insert_with(Default::default);
        semantics.row_count = Some(count);
        semantics.column_count = Some(columns.len());
        root
    }
}
