# Tables

`table` shows rows under a header, for logs, signal lists, parameters, files and
search results. It describes the visible rows only, so 100,000 rows cost what 100 do.
The application owns the rows, their order, the column widths and the selection. The
table proposes changes, like the other [standard controls](controls.md).

```rust
struct Build { facts: Vec<(&'static str, String)> }
impl View for Build {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        table(cx)
            .accessibility_label("Build")
            .columns([
                TableColumn::new("name", "Name"),
                TableColumn::new("value", "Value").fill(),
            ])
            .rows(self.facts.len(), |i| {
                let (name, value) = &self.facts[i];
                [label(*name), label(value)]
            })
    }
}
```

`rows` takes the number of rows and a closure that returns one element per column. The
closure may borrow application state. It returns an array when all cells have one type;
convert mixed cells with `into_element()`. Missing cells stay empty.

A label fills its column, follows the column's alignment and ends in an ellipsis when it
is too long. A `badge`, a button or a label with its own size or padding keeps its size.
A click on a control in a cell goes to that control and does not select the row.

## Height

Every row has the same height, the theme's `row_height` or `Table::row_height`. A table
is as tall as its header and rows, and shrinks and scrolls where its parent is smaller.
A table with many rows therefore needs a parent of bounded height, `fill_height()` or
`height(..)`. The rows can be at most 2^24 logical pixels tall together, which is about
699,000 rows of 24 units. A taller table fails with `UiError::InvalidStyle`.

## Columns

| `TableColumn` | Effect |
| --- | --- |
| `new(key, title)` | A column 120 units wide. The key names it in events. |
| `width(w)`, `min_width(w)` | Width including the space around the content, and its lower limit, 40 by default. |
| `fill()` | Takes the space that the other columns leave. Several share it equally. |
| `align(TextAlign)` | Aligns the title and the cells. |
| `sortable()` | The header proposes an order. |
| `resizable()` | The column's edge proposes widths. |

When the columns are wider than the table, the header and the rows scroll sideways
together. This evaluates no view.

`on_resize` receives `TableResizeEvent { column, width, phase }` during a drag. Store the
width to accept it. Escape cancels a drag and proposes the width from its start. A
column resizes at its right edge. A column after a filling one resizes at its left edge,
because the filling column absorbs the change and keeps the right edge in place. A
filling column has no width of its own to resize.

Columns do not move or hide by themselves. Pass a different list of columns, and return
the cells in the same order.

## Order

`on_sort` receives the proposed `TableSort { column, direction }`: ascending first, and
the other direction when the column already orders the rows. Sort the rows, store the
order and pass it to `sort`, which makes the header show an arrow. The table does not
sort.

```rust
struct Files { all: Rc<Vec<File>>, sort: Option<TableSort>, selection: ListSelection, size: f32 }
impl View for Files {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let all = self.all.clone();
        table(cx)
            .fill_height()
            .accessibility_label("Files")
            .columns([
                TableColumn::new("name", "Name").fill().min_width(120.).sortable(),
                TableColumn::new("size", "Size")
                    .width(self.size)
                    .align(TextAlign::End)
                    .sortable()
                    .resizable(),
            ])
            .rows(self.all.len(), |i| {
                let file = &self.all[i];
                [label(&file.name), label(file.size.to_string())]
            })
            .row_keys(move |i| all[i].id)
            .selection(&self.selection)
            .sort(self.sort.as_ref())
            .on_change(cx.listener(|s, e: &ListSelectionEvent, _| s.selection = e.selection.clone()))
            .on_open(cx.listener(|s, e: &OpenEvent, _| s.open(&e.key)))
            .on_sort(cx.listener(|s, e: &TableSort, _| s.sort_by(e)))
            .on_resize(cx.listener(|s, e: &TableResizeEvent, _| s.size = e.width))
    }
}
```

## Row keys

`row_keys` gives each row a stable, unique key; without it the key is the index. Set it
when rows can be sorted, inserted or removed, so that the selection and the state of
mounted cells stay with their row. Keyboard input needs the keys of rows that are not
visible, so the closure is `'static` and owns what it reads, such as an `Rc` of the
rows. It runs for every row only to select a range, to select all, or to find the active
row after the rows changed.

## Selection and keys

`selection` takes the same [`ListSelection`](search-and-lists.md#list-views) as a list
view, with single or multiple selection. `on_change` receives the proposal. Without
`selection` the rows take no focus.

The rows are one Tab stop and the headers another.

| Input on the rows | Effect |
| --- | --- |
| Up, Down, Home, End, PageUp, PageDown, Space, Primary+A, clicks | As in a [list view](search-and-lists.md#list-views), with the same modifiers. |
| Left, Right | Scroll sideways. |
| Enter, double click | Open the row with `on_open`, as [in a list](search-and-lists.md#opening-items). |
| Typing | With `type_ahead`, selects the next row whose text starts with the typed text. It reads the text of every row for each key. |

| Input on the headers | Effect |
| --- | --- |
| Left, Right | Move between the headers. |
| Enter, Space, click | Sort by the column. |
| Shift+Left, Shift+Right | Resize the column by 8 units. |

A double click opens a row in a table without a selection too.

## Live values

Rebuild the view when values change; only the visible rows are described again. Put the
table in a child `Entity<View>` when its siblings are expensive or change at other times.
Fixed column widths keep a changed value from moving other columns, and
`font_feature(*b"tnum", 1)` gives digits equal widths:

```rust
table(cx)
    .fill_height()
    .accessibility_label("Values")
    .columns([
        TableColumn::new("signal", "Signal").width(176.),
        TableColumn::new("now", "Now").width(72.).align(TextAlign::End),
    ])
    .rows(self.signals.len(), |i| {
        let signal = &self.signals[i];
        [
            label(&signal.name),
            label(format!("{:+.3}", signal.value)).font_feature(*b"tnum", 1),
        ]
    })
```

`scroll_handle(&handle, cx)` connects a `ScrollHandle` of the application, to follow the
end of a log or to reveal a row with `handle.reveal_row(cx, index, row_height)`.

## Accessibility

The table publishes its number of rows and columns, including rows that are not mounted.
The first row under the header has index 0, and the header row has none. Headers publish
their sort direction, rows their selected state, and resizable edges are splitters with
the column's width as value. As in [virtual lists](virtual-lists.md#accessibility-and-costs), only mounted rows
are in the accessibility tree.

## Costs

`cargo bench -p rxui --bench table` measures a view with 12 columns on the CPU with fixed
text metrics. Medians in µs on an Apple M-series machine:

| Operation | Rows as `virtual_list` | Table, 100 rows | Table, 100,000 rows | Sortable, resizable, selectable, 100,000 rows |
| --- | --- | --- | --- | --- |
| One value changes | 174 | 250 | 247 | 289 |
| Scroll into the next row | 186 | 265 | 265 | 302 |
| Resize a column | | 313 | 320 | 368 |
| Scroll sideways | | 9.5 | 9.9 | 10.5 |

The hand-built list has no header and no semantics. With table roles and indices on its
rows and cells, it takes 204 µs per changed value.

Each description copies the set of selected keys. With all 100,000 rows selected, a
changed value takes 500 µs instead of 289 µs.

## Not included

Cells cannot be edited, selected or copied by the table; put a text input in a cell to
edit it. There are no frozen columns, groups or rows of different heights. Use
[`variable_list`](virtual-lists.md#variable-heights) for the last.

The [`gallery`](../crates/rxui/examples/gallery.rs) example has a sortable table, and
[`dashboard_window`](../crates/rxui/examples/dashboard_window.rs) one with live values.
