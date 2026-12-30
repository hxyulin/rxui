# Lists

A `ListValue<T>` is a list that the screen can follow. Each row has an ID that stays the same when the list changes.

```rust
use rxui::*;

#[derive(Clone)]
struct Song {
    name: String,
    is_liked: bool,
}

struct Songs {
    songs: ListValue<Song>,
}

impl View for Songs {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.songs, 32., |ui| {
            ui.row().gap(8.).fill_height().align(Align::Center).show(|ui| {
                ui.text(|_, song, out| out.push(&song.name)).fill_width();
                ui.when(
                    |_, song| song.is_liked,
                    |_, _, ui| {
                        ui.icon(Icon::CHECK);
                    },
                );
                ui.button("Like").on_click(|this, song, _| {
                    this.songs.update(Row::id(song), |song| song.is_liked = true);
                });
            });
        })
        .fill_height();
    }
}
```

| | `ui.list(&list, height, ..)` | `ui.each(&list, ..)` |
| --- | --- | --- |
| Rows with elements | The visible ones | All |
| Scrolls | Yes | No |
| For | Long lists | A few rows in another container, also side by side |

**The function describes one row.** It runs once for all rows, so an `if song.is_liked` is not possible there. What
belongs to a row comes as an argument of the functions inside:

| Call in a row | Shows |
| --- | --- |
| `ui.text(\|this, row, out\| ..)` | A text |
| `ui.when(\|this, row\| .., \|this, row, ui\| ..)` | Content for some rows |
| `ui.variant(\|item\| .., \|ui\| ..)` | Another template for some rows, such as headings |
| `ui.add(\|this, row\| checkbox(..))` | A [control](controls.md) |
| `ui.part(\|this, row, ui\| ..)` | Anything else, such as an input |

A row reads like its data: `song.name`. For a clone of the data, write `Song::clone(song)`.

## Changing a list

| Method | Meaning |
| --- | --- |
| `push(x)`, `insert(i, x)`, `extend(..)` | Adds rows |
| `update(id, \|x\| ..)` | Changes one row, whose type needs `Clone`. It returns `None` if the row is gone |
| `remove(id)`, `remove_at(i)`, `retain(..)`, `clear()` | Removes rows |
| `set_at(i, x)` | Replaces the content of the row at a place |
| `insert_row(i, row)` | Puts a removed row back with its ID, for undo |
| `replace(rows, \|x\| key)` | Replaces all rows. Rows with the same key keep their ID and their elements |

`get(id)` and `get_at(i)` give a row, and `position(id)` gives its place.

**The rule:** a short name takes an ID, and a name with `_at` takes a place. `id` is a `RowId` from `Row::id(row)`, and
`i` counts from 0. Only `insert`, `insert_row` and `move_row` always take places, as in `Vec`. Use the ID in listeners,
because a place is wrong after a sort. With an ID, `get`, `remove` and `update` return `None` if the row is gone.
`remove_at` and `set_at` panic at a wrong place, and `get_at` returns `None`.

## Searching and sorting

`derive_list` gives a list that follows its source. The function filters and sorts the rows:

```rust
use rxui::*;

let names = ListValue::from(vec!["pear", "apple", "plum"]);
let search = Value::new("p".to_string());
let found = names.derive_list({
    let search = search.clone();
    move |rows| {
        rows.retain(|name| search.with(|text| name.starts_with(text)));
        rows.sort_by_key(|name| **name);
    }
});
assert_eq!(found.len(), 2);
search.set("a".into());
assert_eq!(found.len(), 1);
```

`ui.list(&self.found, ..)` shows it as any other list. Rows that stay keep their elements.

## Selection

```rust
use rxui::*;

struct Files {
    files: ListValue<String>,
    chosen: Selection,
    list: ElementRef,
}

impl View for Files {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.files, theme::ROW_HEIGHT, |ui| {
            ui.text(|_, file, out| out.push(file));
        })
        .selection(&self.chosen)
        .reference(&self.list)
        .fill_height();
        ui.button("Delete")
            .bind_disabled(|this| this.chosen.get().is_none())
            .on_click(|this, _| {
                if let Some(id) = this.chosen.get() {
                    this.files.remove(id);
                }
            });
        ui.button("First").on_click(|this, cx| {
            if let Some(file) = this.files.get_at(0) {
                this.chosen.select(&file);
                cx.reveal_row(&this.list, Row::id(&file));
            }
        });
    }
}
```

- `Selection` holds at most one row. A `MultiSelection` holds several, with Shift, and with Command or Control.
- A click, the arrow keys, Home, End, Page Up and Page Down choose. The chosen row stays visible.
- A row that is removed is not selected any more.
- `ui.selectable_by(|row| ..)` in the template leaves out rows such as headings.

## Rows of different heights

```rust
use rxui::*;

struct Message {
    text: String,
}

struct Chat {
    messages: ListValue<Message>,
}

impl View for Chat {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.messages, RowHeight::measured(40.), |ui| {
            ui.text(|_, message, out| out.push(&message.text)).wrap();
        })
        .stay_at_end(true)
        .fill_height();
    }
}
```

`RowHeight::measured(40.)` measures a row when it becomes visible, and takes 40 until then. If the data tells the
height, `RowHeight::by(|row: &Message| ..)` is cheaper. The first visible row stays at its place when rows above it
change.

## Rows that are not in memory

A `LazyList` asks a `RowSource` only for rows near the visible part:

```rust
use rxui::*;

struct Squares;

impl RowSource for Squares {
    type Item = u64;
    fn len(&self) -> usize {
        1_000_000
    }
    fn key(&self, at: usize) -> u64 {
        at as u64
    }
    fn row(&self, at: usize) -> u64 {
        (at as u64).pow(2)
    }
}

struct Page {
    rows: LazyList<Squares>,
}

impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.rows, 20., |ui| {
            ui.text(|_, square, out| write!(out, "{}", **square));
        })
        .fill_height();
    }
}

let page = Entity::new(Page { rows: LazyList::new(Squares) });
```

`row` must not wait. For rows that load, let `Item` be an `Option`, start a [task](tasks.md), and call
`rows.update(..)` when they are there. `derive_list` and `ui.each` do not take a `LazyList`.

## Tables

![A tree and a table](images/gallery-data-light.png)

```rust
use rxui::{controls::*, *};
use std::cmp::Reverse;

struct File {
    name: String,
    bytes: u64,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq)]
enum Column {
    Name,
    Size,
}

struct Files {
    sorted: DerivedList<File>,
    sort: Value<Option<Sort<Column>>>,
    chosen: Selection,
    name_width: Value<f32>,
}

impl Files {
    fn new(files: Vec<File>) -> Self {
        let sort = Value::new(None::<Sort<Column>>);
        let sorted = ListValue::from(files).derive_list({
            let sort = sort.clone();
            move |rows| match sort.get() {
                Some(Sort { column: Column::Name, is_descending: false }) => {
                    rows.sort_by(|a, b| a.name.cmp(&b.name));
                }
                Some(Sort { column: Column::Name, .. }) => {
                    rows.sort_by(|a, b| b.name.cmp(&a.name));
                }
                Some(Sort { is_descending: false, .. }) => rows.sort_by_key(|file| file.bytes),
                Some(_) => rows.sort_by_key(|file| Reverse(file.bytes)),
                None => {}
            }
        });
        Self { sorted, sort, chosen: Selection::new(), name_width: Value::new(200.) }
    }
}

impl View for Files {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.add(
            table(&self.sorted, theme::ROW_HEIGHT)
                .column(Column::Name, "Name", Width::pixels(&self.name_width), |_, file, out| {
                    out.push(&file.name)
                })
                .column(Column::Size, "Size", Width::fill(80.), |_, file, out| {
                    write!(out, "{}", file.bytes)
                })
                .sort(&self.sort)
                .selection(&self.chosen),
        )
        .fill_height();
    }
}
```

- On the development branch after 0.3.0-rc.1, `.header_background(theme::RAISED)` changes
  just this table's header row. The default is `theme::BACKGROUND`.
- A click on a header changes the value of `sort`. The application sorts, as above.
- `Width::pixels(&value)` is a column that the user can make wider. The application can store the value.
  `Width::fixed(80.)` stays, and `Width::fill(80.)` takes the space that is left.
- `column_with` takes elements for a cell in place of a text.
- `on_open` runs after a double click and Enter. `search_by` finds a row by typing.
- To let users move columns, keep their keys in a `Value<Vec<Column>>`. In a `ui.part`, define the columns,
  then call `.column_order(&this.order.get()).on_reorder(ui, |this, keys, _| this.order.set(keys))`.
  Drag a header onto another header or press Alt+Left or Alt+Right on a focused header.
  Keep keys distinct. Unknown keys are ignored and new columns appear at the end.

## Trees

```rust
use rxui::{controls::*, *};

struct File {
    id: u32,
    folder: Option<u32>,
    name: String,
}

struct Files {
    files: TreeState<File, u32>,
    chosen: Selection,
}

impl Files {
    fn new(files: Vec<File>) -> Self {
        let files = ListValue::from(files);
        Self {
            files: TreeState::new(&files, |file| file.id, |file| file.folder),
            chosen: Selection::new(),
        }
    }
}

impl View for Files {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.add(
            tree(&self.files, |ui| {
                ui.text(|_, file, out| out.push(&file.name));
            })
            .selection(&self.chosen),
        )
        .fill_height();
    }
}
```

The nodes are a flat list, and each names the node around it. `TreeState` knows which nodes are open:
`open_nodes()` and `replace_open(..)` store and restore this, and `uncover(&key)` opens everything around one
node.
