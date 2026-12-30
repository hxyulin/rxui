//! Rows with columns below a row of headers.
use super::{
    rows::{RowKeys, RowRule, RowSelection, RowText, TableRows},
    typed::Typed,
};
use crate::{
    Align, Binding, Color, Control, Cursor, Cx, DragEvent, ElementRef, Icon, Justify, Key,
    KeyEvent, Listener, Listens, Modifiers, Out, PointerButton, Role, Row, RowHeight, RowId, RowUi,
    ScrollAxes, ScrollHandle, Text, Ui, Value, derive, theme,
};
use std::{fmt, rc::Rc};

/// The smallest width that the user can give to a column.
const MIN: f32 = 40.;
/// How far a key moves an edge.
const KEY_STEP: f32 = 8.;
/// Width of the area at the edge of a header that the pointer can drag.
const EDGE: f32 = 8.;

/// How wide a column of a [`table`] is.
#[derive(Clone, Debug)]
pub struct Width(Kind);
#[derive(Clone, Debug)]
enum Kind {
    Value(Binding<f32>),
    Fixed(f32),
    Fill(f32),
}
impl Width {
    /// A width in pixels that the user can change, by dragging the edge of the header or with Shift
    /// and the arrow keys. It is at least 40.
    ///
    /// This is a `&Value<f32>`, or a [`Binding`] with an `on_propose`.
    pub fn pixels(width: impl Into<Binding<f32>>) -> Self {
        Self(Kind::Value(width.into()))
    }
    /// A width in pixels that stays.
    pub fn fixed(width: f32) -> Self {
        Self(Kind::Fixed(width))
    }
    /// A share of the room that is left, but at least `min` pixels. If there is no room for that, the
    /// table scrolls sideways.
    pub fn fill(min: f32) -> Self {
        Self(Kind::Fill(min))
    }
    fn is_fill(&self) -> bool {
        matches!(self.0, Kind::Fill(_))
    }
    /// The width, or the smallest one.
    fn least(&self) -> f32 {
        match &self.0 {
            Kind::Value(width) => at_least(width.get()),
            Kind::Fixed(width) | Kind::Fill(width) => *width,
        }
    }
    fn binding(&self) -> Option<&Binding<f32>> {
        match &self.0 {
            Kind::Value(width) => Some(width),
            _ => None,
        }
    }
}
fn at_least(width: f32) -> f32 {
    width.max(MIN)
}
/// Gives an element the width of its column.
macro_rules! sized {
    ($element:expr, $width:expr, |$($arg:tt),*|) => {
        match &$width.0 {
            Kind::Value(width) => {
                let width = width.clone();
                $element.bind_width(move |$($arg),*| at_least(width.get()))
            }
            Kind::Fixed(width) => $element.width(*width),
            Kind::Fill(min) => $element.fill_width().min_width(*min),
        }
    };
}

/// The order of the rows, see [`Table::sort`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort<K> {
    /// The key of the column.
    pub column: K,
    /// From the largest to the smallest.
    pub is_descending: bool,
}

type CellText<V, T> = Box<dyn Fn(&V, &Row<T>, &mut Out) -> fmt::Result>;
type CellContent<V, T> = Box<dyn FnOnce(&mut RowUi<'_, V, T>)>;
enum Cell<V: 'static, T: 'static> {
    Text(CellText<V, T>),
    Content(CellContent<V, T>),
}
struct Column<V: 'static, T: 'static, K> {
    head: Head<K>,
    cell: Cell<V, T>,
}
#[derive(Clone)]
struct Head<K> {
    key: K,
    title: Text,
    width: Width,
    align: Align,
    can_sort: bool,
}
/// Rows with columns, from [`table`].
pub struct Table<V: 'static, R: TableRows, K: 'static> {
    rows: R,
    height: RowHeight<R::Item>,
    columns: Vec<Column<V, R::Item, K>>,
    header_background: Color,
    sort: Option<Binding<Option<Sort<K>>>>,
    commit: Option<Listener<(K, f32)>>,
    reorder: Option<Listener<Vec<K>>>,
    selection: Option<RowSelection>,
    open: Option<Listener<RowId>>,
    text: Option<RowText<R::Item>>,
    rule: Option<RowRule<R::Item>>,
}
/// Shows the rows of a list in columns, below a row of headers. Only the rows near the visible ones
/// exist, as in [`Ui::list`], which also explains `row_height`.
///
/// It takes the room that it gets, and scrolls in both directions. In a column without a fixed
/// height, it is as high as its rows.
///
/// ```
/// use rxui::{ListValue, Selection, TestUi, Ui, Value, View, controls::*};
///
/// struct File {
///     name: String,
///     size: u32,
/// }
/// struct Files {
///     files: ListValue<File>,
///     sort: Value<Option<Sort<&'static str>>>,
///     name_width: Value<f32>,
///     chosen: Selection,
/// }
/// impl View for Files {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         let sort = self.sort.clone();
///         let files = self.files.derive_list(move |rows| match sort.get() {
///             Some(Sort { column: "name", .. }) => rows.sort_by(|a, b| a.name.cmp(&b.name)),
///             Some(_) => rows.sort_by_key(|file| file.size),
///             None => {}
///         });
///         ui.add(
///             table(&files, 24.)
///                 .column("name", "Name", Width::pixels(&self.name_width), |_, file, out| {
///                     out.push(&file.name)
///                 })
///                 .column("size", "Size", Width::fill(80.), |_, file, out| {
///                     write!(out, "{}", file.size)
///                 })
///                 .sort(&self.sort)
///                 .selection(&self.chosen),
///         );
///     }
/// }
/// # let file = |name: &str, size| File { name: name.into(), size };
/// let mut t = TestUi::new(
///     Files {
///         files: ListValue::from([file("b.rs", 1), file("a.rs", 2)]),
///         sort: Value::new(None),
///         name_width: Value::new(200.),
///         chosen: Selection::new(),
///     },
///     [400., 300.],
/// );
/// t.click("Name");
/// assert!(t.find("a.rs").rect[1] < t.find("b.rs").rect[1]);
/// ```
pub fn table<V: 'static, R: TableRows, K: Clone + PartialEq + 'static>(
    rows: &R,
    row_height: impl Into<RowHeight<R::Item>>,
) -> Table<V, R, K> {
    Table {
        rows: rows.clone(),
        height: row_height.into(),
        columns: Vec::new(),
        header_background: theme::BACKGROUND,
        sort: None,
        commit: None,
        reorder: None,
        selection: None,
        open: None,
        text: None,
        rule: None,
    }
}
impl<V: 'static, R: TableRows, K: Clone + PartialEq + 'static> Table<V, R, K> {
    fn add(mut self, key: K, title: Text, width: Width, cell: Cell<V, R::Item>) -> Self {
        self.columns.push(Column {
            head: Head {
                key,
                title,
                width,
                align: Align::Start,
                can_sort: true,
            },
            cell,
        });
        self
    }
    /// Sets the background of this table's header row. Defaults to [`theme::BACKGROUND`].
    pub fn header_background(mut self, color: Color) -> Self {
        self.header_background = color;
        self
    }
    /// Adds a column with a text. `key` names it for [`Self::sort`] and [`Self::on_commit`].
    ///
    /// A function that uses the view has to name its type: `|this: &Self, row, out| ..`.
    pub fn column(
        self,
        key: K,
        title: impl Into<Text>,
        width: Width,
        f: impl Fn(&V, &Row<R::Item>, &mut Out) -> fmt::Result + 'static,
    ) -> Self {
        self.add(key, title.into(), width, Cell::Text(Box::new(f)))
    }
    /// Adds a column with any elements. As in [`Ui::list`], `f` runs once for all rows.
    pub fn column_with(
        self,
        key: K,
        title: impl Into<Text>,
        width: Width,
        f: impl FnOnce(&mut RowUi<'_, V, R::Item>) + 'static,
    ) -> Self {
        self.add(key, title.into(), width, Cell::Content(Box::new(f)))
    }
    /// Places the content of the column before this, such as numbers at the right.
    pub fn align(mut self, align: Align) -> Self {
        if let Some(column) = self.columns.last_mut() {
            column.head.align = align;
        }
        self
    }
    /// The header of the column before this does not sort.
    pub fn unsorted(mut self) -> Self {
        if let Some(column) = self.columns.last_mut() {
            column.head.can_sort = false;
        }
        self
    }
    /// Lets a click on a header change the order: up, down, and then none. The table only shows the
    /// order. The application sorts its rows, usually with
    /// [`ListValue::derive_list`](crate::ListValue::derive_list).
    pub fn sort(mut self, sort: impl Into<Binding<Option<Sort<K>>>>) -> Self {
        self.sort = Some(sort.into());
        self
    }
    /// Gets a new order instead of the value of [`Self::sort`], and can refuse it. It comes after
    /// that.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, Option<Sort<K>>, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.sort = self.sort.map(|sort| sort.on_propose(ui, f));
        self
    }
    /// Runs once with a column and its new width after the user moved its edge, for example to store
    /// it.
    pub fn on_commit<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, (K, f32), &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.commit = Some(ui.listener(f));
        self
    }
    /// Sets the order by key after defining the columns. Unknown keys are ignored.
    /// Columns without a match stay at the end in their declaration order.
    pub fn column_order(mut self, keys: &[K]) -> Self {
        self.columns.sort_by_key(|column| {
            keys.iter()
                .position(|k| *k == column.head.key)
                .unwrap_or(keys.len())
        });
        self
    }
    /// Enables dragging a header onto another one and Alt+Left or Alt+Right.
    /// Receives the proposed order of the keys. Keep it in a value and read it
    /// in the [`Ui::part`] that calls [`Self::column_order`]. Keys should be distinct.
    pub fn on_reorder<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, Vec<K>, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.reorder = Some(ui.listener(f));
        self
    }
    /// Lets the user choose rows: a [`Selection`](crate::Selection) or a
    /// [`MultiSelection`](crate::MultiSelection), with the rules of
    /// [`Element::selection`](crate::Element::selection).
    pub fn selection(mut self, selection: impl Into<RowSelection>) -> Self {
        self.selection = Some(selection.into());
        self
    }
    /// Names the rows that the user can choose, such as all but headings of groups. See
    /// [`RowUi::selectable_by`]. A double click on another row still calls [`Self::on_open`].
    pub fn selectable_by(mut self, condition: impl Fn(&R::Item) -> bool + 'static) -> Self {
        self.rule = Some(Rc::new(condition));
        self
    }
    /// A double click on a row, or Enter with a [`Self::selection`].
    pub fn on_open<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, RowId, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.open = Some(ui.listener(f));
        self
    }
    /// Typing the start of this text chooses the next row that has it. It needs a
    /// [`Self::selection`], and all rows in memory. So it does nothing with a
    /// [`LazyList`](crate::LazyList).
    pub fn search_by(mut self, f: impl Fn(&R::Item) -> String + 'static) -> Self {
        self.text = Some(Box::new(f));
        self
    }
}
impl<V: 'static, R: TableRows, K: Clone + PartialEq + 'static> Control<V> for Table<V, R, K> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let (outer, list) = ui.keep("elements", <(ElementRef, ElementRef)>::default);
        let keys = RowKeys {
            rows: self.rows.clone(),
            selection: self.selection.clone(),
            open: self.open.clone(),
            text: self.text,
            rule: self.rule.clone(),
            typed: ui.keep("typed", Typed::default),
            list: list.clone(),
        };
        let heads: Vec<_> = self.columns.iter().map(|c| c.head.clone()).collect();
        // With this, a new text in a cell never changes the width of the rows.
        let (area, widths) = (ui.keep("area", ScrollHandle::new), heads.clone());
        let view = area.clone();
        let width = derive(move || {
            let least = widths.iter().map(|head| head.width.least()).sum::<f32>();
            least.max(view.area_size()[0])
        });
        let head = Header {
            background: self.header_background,
            elements: heads.iter().map(|_| ElementRef::new()).collect(),
            heads,
            sort: self.sort,
            commit: self.commit,
            reorder: self.reorder,
            identity: ui.keep("header", Rc::<()>::default),
            held: ui.keep("held", Value::default),
        };
        let (rows, height, open) = (self.rows, self.height, self.open);
        let columns = self.columns;
        ui.scroll()
            .axes(ScrollAxes::Horizontal)
            .scroll_handle(&area)
            .reference(&outer)
            .accessibility_role(Role::Group)
            .show(|ui| {
                ui.add(head).width(&width);
                let rule = self.rule;
                let shown = rows.list(ui, height, |ui| {
                    if let Some(rule) = rule {
                        ui.selectable_by(move |row| rule(row));
                    }
                    let row = ui
                        .row()
                        .fill_width()
                        .align(Align::Center)
                        .hover_background(theme::ROW_HOVER)
                        .accessibility_role(Role::TableRow);
                    let row = match open {
                        Some(open) => row.on_double_click(move |_, row, _| open.call(Row::id(row))),
                        None => row,
                    };
                    row.show(|ui| {
                        for Column { head, cell } in columns {
                            show_cell(ui, &head, cell);
                        }
                    });
                });
                let shown = shown
                    .width(&width)
                    .fill_height()
                    .reference(&list)
                    .accessibility_role(Role::Table)
                    .accessibility_labelled_by(&outer);
                let shown = match &keys.selection {
                    Some(selection) => selection.clone().apply(shown),
                    None => shown,
                };
                shown.on_key(move |_, e, cx| {
                    if keys.key(e, cx) {
                        cx.prevent_default();
                    }
                });
            });
    }
}
fn show_cell<V: 'static, T: 'static, K>(
    ui: &mut RowUi<'_, V, T>,
    head: &Head<K>,
    cell: Cell<V, T>,
) {
    match cell {
        Cell::Text(f) => {
            sized!(ui.text(f), head.width, |_, _|)
                .padding_x(theme::ROW_PADDING)
                .text_align(head.align)
                .accessibility_role(Role::TableCell);
        }
        Cell::Content(f) => {
            sized!(ui.row(), head.width, |_, _|)
                .padding_x(theme::ROW_PADDING)
                .align(Align::Center)
                .justify(justify(head.align))
                .clip()
                .accessibility_role(Role::TableCell)
                .show(f);
        }
    }
}
fn justify(align: Align) -> Justify {
    match align {
        Align::Center => Justify::Center,
        Align::End => Justify::End,
        _ => Justify::Start,
    }
}

/// A drag of an edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    column: usize,
    /// The width at its start.
    before: f32,
    /// The left edge of the column moves.
    is_left: bool,
}
struct Moving<K> {
    owner: Rc<()>,
    key: K,
}
/// The headers. They do not know the view.
struct Header<K: 'static> {
    background: Color,
    heads: Vec<Head<K>>,
    identity: Rc<()>,
    elements: Vec<ElementRef>,
    sort: Option<Binding<Option<Sort<K>>>>,
    commit: Option<Listener<(K, f32)>>,
    reorder: Option<Listener<Vec<K>>>,
    held: Value<Option<Held>>,
}
impl<K: Clone + PartialEq + 'static> Header<K> {
    fn can_sort(&self, at: usize) -> bool {
        self.sort.is_some() && self.heads[at].can_sort
    }
    fn can_focus(&self, at: usize) -> bool {
        self.reorder.is_some() || self.can_sort(at) || self.heads[at].width.binding().is_some()
    }
    fn moved(&self, from: usize, to: usize) {
        if let Some(listener) = &self.reorder
            && from != to
            && to < self.heads.len()
        {
            let mut keys = self.heads.iter().map(|h| h.key.clone()).collect::<Vec<_>>();
            let key = keys.remove(from);
            keys.insert(to, key);
            listener.call(keys);
        }
    }
    /// Whether the rows go down in a column, or none if another one orders them.
    fn order(&self, at: usize) -> Option<bool> {
        self.sort.as_ref()?.with(|sort| {
            let sort = sort.as_ref()?;
            (sort.column == self.heads[at].key).then_some(sort.is_descending)
        })
    }
    fn sort(&self, at: usize) {
        let is_descending = match self.order(at) {
            None => Some(false),
            Some(false) => Some(true),
            Some(true) => None,
        };
        if let Some(sort) = self.sort.as_ref().filter(|_| self.can_sort(at)) {
            sort.propose(is_descending.map(|is_descending| Sort {
                column: self.heads[at].key.clone(),
                is_descending,
            }));
        }
    }
    fn resize(&self, at: usize, width: f32) {
        if let Some(binding) = self.heads[at].width.binding() {
            binding.propose(at_least(width.round()));
        }
    }
    fn commit(&self, at: usize, cx: &Cx<'_, Self>) {
        if let (Some(commit), Some(width)) = (&self.commit, self.heads[at].width.binding()) {
            let commit = commit.clone();
            // It gets the width after the application answered.
            width.commit(&cx.listener(move |this, width, _| {
                commit.call((this.heads[at].key.clone(), at_least(width)));
            }));
        }
    }
    fn width(&self, at: usize) -> f32 {
        let width = self.heads[at].width.binding();
        width.map_or(0., |width| at_least(width.get()))
    }
    fn key(&self, at: usize, e: &KeyEvent, cx: &mut Cx<'_, Self>) {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let places = || (0..self.heads.len()).filter(|at| self.can_focus(*at));
        let next = match (e.key, e.modifiers) {
            (Key::Escape, _) => {
                let Some(held) = self.held.get() else {
                    return;
                };
                self.held.set(None);
                self.resize(held.column, held.before);
                None
            }
            (Key::Left | Key::Right, m)
                if self.reorder.is_some()
                    && m == (Modifiers {
                        alt: true,
                        ..Default::default()
                    }) =>
            {
                let to = if e.key == Key::Left {
                    at.saturating_sub(1)
                } else {
                    at + 1
                };
                self.moved(at, to);
                (to < self.heads.len()).then_some(to)
            }
            (Key::Left | Key::Right, m) if m == shift => {
                let by = if e.key == Key::Left {
                    -KEY_STEP
                } else {
                    KEY_STEP
                };
                self.resize(at, self.width(at) + by);
                self.commit(at, cx);
                None
            }
            // The headers are one stop. Tab goes on from the last one, or back from the first.
            (Key::Tab, m) if m == shift || m == Modifiers::default() => {
                let end = if m.shift {
                    places().next()
                } else {
                    places().next_back()
                };
                if let Some(end) = end {
                    cx.focus(&self.elements[end]);
                }
                return;
            }
            (Key::Left, m) if m == Modifiers::default() => places().rfind(|to| *to < at),
            (Key::Right, m) if m == Modifiers::default() => places().find(|to| *to > at),
            (Key::Home, m) if m == Modifiers::default() => places().next(),
            (Key::End, m) if m == Modifiers::default() => places().next_back(),
            _ => return,
        };
        if let Some(next) = next {
            cx.focus(&self.elements[next]);
        }
        cx.prevent_default();
    }
}
impl<V: 'static, K: Clone + PartialEq + 'static> Control<V> for Header<K> {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            ui.row()
                .fill_width()
                .height(theme::CONTROL_HEIGHT)
                .background(this.background)
                .border_bottom(1.)
                .border_color(theme::DIVIDER)
                .show(|ui| {
                    let fill = this.heads.iter().position(|head| head.width.is_fill());
                    for at in 0..this.heads.len() {
                        // To the right of a column that fills the room, the left edge moves.
                        show_head(ui, this, at, fill.is_some_and(|fill| fill < at));
                    }
                });
        });
    }
}
fn show_head<K: Clone + PartialEq + 'static>(
    ui: &mut Ui<'_, Header<K>>,
    this: &Header<K>,
    at: usize,
    is_left: bool,
) {
    let head = &this.heads[at];
    let mut cell = sized!(ui.stack().key(at), head.width, |_|)
        .fill_height()
        .reference(&this.elements[at])
        .accessibility_role(Role::ColumnHeader)
        .accessibility_label(&head.title)
        .bind_accessibility_value(move |this, out| {
            out.push(match this.order(at) {
                None => "",
                Some(false) => "ascending",
                Some(true) => "descending",
            })
        });
    if this.can_focus(at) {
        cell = cell
            .focusable(true)
            .on_key(move |this, e, cx| this.key(at, e, cx));
    }
    if this.reorder.is_some() {
        cell = cell
            .on_drag_start(move |this, _, cx| {
                let head = &this.heads[at];
                let payload = Moving {
                    owner: this.identity.clone(),
                    key: head.key.clone(),
                };
                let title = head.title.clone();
                cx.start_drag(payload, move |_, ui| {
                    ui.label(&title)
                        .padding_x(theme::ROW_PADDING)
                        .padding_y(4.)
                        .font_weight(600)
                        .background(theme::RAISED)
                        .radius(theme::RADIUS_SMALL)
                        .border(1.)
                        .border_color(theme::FOCUS);
                });
            })
            .on_drag_over(|this, event: &DragEvent<Moving<K>>, cx| {
                if !Rc::ptr_eq(&this.identity, &event.payload.owner) {
                    cx.prevent_default();
                }
            })
            .on_drop(move |this, event: &DragEvent<Moving<K>>, _| {
                if Rc::ptr_eq(&this.identity, &event.payload.owner)
                    && let Some(from) = this
                        .heads
                        .iter()
                        .position(|head| head.key == event.payload.key)
                {
                    this.moved(from, at);
                }
            });
    }
    if this.can_sort(at) {
        cell = cell
            .pressable()
            .hover_background(theme::ROW_HOVER)
            .pressed_background(theme::ACCENT_SUBTLE)
            .on_click(move |this, _| this.sort(at));
    }
    cell.show(|ui| {
        ui.label(&head.title)
            .bind_trailing_icon(move |this| {
                this.order(at).map(|is_descending| match is_descending {
                    true => Icon::ARROW_DOWN,
                    false => Icon::ARROW_UP,
                })
            })
            .icon_size(12.)
            .fill_width()
            .align_self(Align::Start, Align::Center)
            .padding_x(theme::ROW_PADDING)
            .text_align(head.align)
            .font_weight(600)
            .bind_color(move |this| match this.order(at) {
                Some(_) => theme::FOCUS,
                None => theme::TEXT_MUTED,
            });
        if head.width.binding().is_some() {
            show_edge(ui, this, at, is_left);
        }
    });
}
/// The edge of a column, which the pointer can drag.
fn show_edge<K: Clone + PartialEq + 'static>(
    ui: &mut Ui<'_, Header<K>>,
    this: &Header<K>,
    at: usize,
    is_left: bool,
) {
    let side = if is_left { Align::Start } else { Align::End };
    ui.stack()
        .width(EDGE)
        .fill_height()
        .align_self(side, Align::Start)
        .cursor(Cursor::ColumnResize)
        .hover_background(theme::ACCENT_SUBTLE)
        .accessibility_role(Role::Splitter)
        .accessibility_label(&this.heads[at].title)
        .bind_accessibility_number(move |this| this.width(at), [MIN, 10_000.], KEY_STEP)
        .on_accessibility_change(move |this, width, cx| {
            this.resize(at, width);
            this.commit(at, cx);
        })
        .on_pointer_down(move |this, e, cx| {
            if e.button == Some(PointerButton::Primary) {
                this.held.set(Some(Held {
                    column: at,
                    before: this.width(at),
                    is_left,
                }));
                cx.capture_pointer();
            }
        })
        .on_pointer_move(move |this, e, _| {
            if let (Some(held), Some([x, _])) = (this.held.get(), e.drag) {
                let by = if held.is_left { -x } else { x };
                this.resize(at, held.before + by);
            }
        })
        .on_pointer_up(move |this, e, cx| {
            if e.button == Some(PointerButton::Primary)
                && let Some(held) = this.held.take()
            {
                if e.is_cancelled {
                    this.resize(held.column, held.before);
                } else if this.width(at) != held.before {
                    this.commit(at, cx);
                }
            }
        })
        // A drag does not sort.
        .on_click(|_, _| {})
        .show(|ui| {
            ui.block()
                .width(1.)
                .fill_height()
                .margin_y(6.)
                .align_self(side, Align::Start)
                .bind_background(move |this| match this.held.get() {
                    Some(held) if held.column == at => theme::ACCENT,
                    _ => theme::BORDER,
                });
        });
}
