# RXUI 0.3 templates and the `ui!` macro

Part of the [0.3 design](design-0.3.md). Status: built in `crates/rxui-slice`, without the macro.

A template is the part of a row that is the same each time: kinds, parents, styles, fixed text,
listeners and the functions that compute what differs. RXUI records it once for each list. A row
stores only its results.

## Rows of a list

```rust,ignore
ui.each(&self.signals, |ui| {
    ui.row().gap(8.).background(|this, signal| match this.selected.get() == signal.id {
        true => ThemeColor::Accent,
        false => ThemeColor::Clear,
    }).show(|ui| {
        ui.text(|_, signal, out| out.push(&signal.name)).width(120.);
        ui.text(|_, signal, out| write!(out, "{:.1} V", signal.voltage.get())).width(80.);
        ui.button("Select").on_click(|this, signal, _cx| this.selected.set(signal.id));
    });
});
```

The outer closure runs once, before there is any row. The inner ones are **bindings**: functions of
the view and the row, which run for each row. They can capture values, such as a color. This has
three effects:

- All rows share the functions, so a row needs no memory for closures.
- A listener or binding gets the current row as an argument, never a copy from an earlier time.
  What it captures is as old as the template. A part that records the template again replaces it.
- The macro can write this code, because it names no types.

An element of a row has the same listeners as any other element. They get the row before the event:
`on_key(|this, row, event, cx| ...)`.

If rows differ in structure, `ui.when(|this, row| ..., |ui| ...)` adds a template inside the row.
For free Rust code, `ui.part(|this, row, ui| ...)` works in a row too.

A `Value` or a derived value with a vector is no list, because it does not know which item is which.
`ui.each_by(&self.events, |event| event.id, |ui| ...)` takes a key for each item. A row stays as long as
the vector has an item with its key. `self.events.derive_list_by(key)` gives the same as a list, for
`ui.list` and others. Each change compares all items, so a `ListValue` suits long lists better.

## What is stored

```text
template (once)   nodes:    row | text 0, width 120 | text 1, width 80 | button "Select"
                  bindings: 0 color, 1 text 0, 2 text 1
                  places inside the row, if all its sizes are fixed
row (100 bytes)   generation, key, place, scene range, color, 2 short texts, what each binding read
value (56 bytes)  number, ID, first follower, list of more followers
```

Texts longer than 23 bytes are on the heap. A row whose sizes are not fixed also stores a place
for each element, 16 bytes each.

### Followers

- While a binding runs, each `get` notes the binding as a follower: slot of the row, generation
  and number of the binding.
- A row keeps its slot for its whole life. The order of rows is a list of its own.
- Removing a row raises the generation of its slot. Followers of the old row then no longer match
  and are ignored. A value drops them when its list has doubled.
- If a binding reads other values than last time, it registers again.

A reused slot always starts with a new generation and without focus, hover, animation or state
of the old row.

### Measurements

A test does this for real, with followers, reuse of slots and code as the macro could write it.
Layout and drawing are not included.

| Thousands of instructions | 100 rows | 6,400 rows |
| --- | ---: | ---: |
| Create all rows | 125 | 7,735 |
| One value changes | 0.8 | 0.8 |
| All values change | 69 | 4,416 |
| Select another row, all rows follow | 17 | 1,072 |

An earlier version, with constant data and types written by hand, created 100 rows with 36. No
macro can write that version, because a macro does not see types. The difference is 0.6 ms for
25,600 rows, so it is not worth a second way.

A selection that all rows follow costs work for each row. So there is a type for it. A view keeps
a `Selection`, and its rows ask `this.selection.is_selected(row)`. The list notes which selections
its rows ask. A change then runs only the old and the new row.

The selection is not part of the list data, so two views of one list can have two selections. Rows
keep their IDs in a derived list. A filter therefore hides the selected row, but does not unselect
it. A row that is removed from its list stays selected too, and `list.find(id)` tells that it is
gone.

## The macro

`ui!` is a shorter way to write the same calls. It is not faster.

```rust,ignore
ui! { ui, self =>
    column padding=20 gap=10 {
        row {
            label "Signals" role=Heading
            spacer
            label "{self.active} active" color=TextMuted
        }
        text_input {self.filter} placeholder="Filter"
        for signal in self.signals {
            row gap=8 background={if self.selected == signal.id { Accent } else { Clear }} {
                label {signal.name} width=120
                label "{signal.voltage:.1} V" width=80 color=TextMuted
                button "Select" on_click={self.selected.set(signal.id)}
            }
        }
        if self.alarm { label "Voltage too high" color=Danger }
    }
}
```

It has two advantages beside its length:

- **A wrong read is a compiler error.** A plain field of the view would not update the screen.
  The macro wraps each field that it sees in a call that exists only for values. A test gave
  this message: "`u8` is a plain field, so the screen would not update. Make it a `Value`, or read
  it inside `part { ... }`". Plain fields of a row are fine, because all bindings of a row run
  when `ListValue` reports it as changed.
- **Hot reload without a compiler** for text, sizes, colors and order, because `rxui dev` can read
  the macro itself.

It cannot see reads inside of functions, such as `{self.title()}`. Debug builds find those by
running the bindings again.

Each element, text and binding gets an ID from its place in the source. A changed template is
matched by these IDs, so a new label before a button does not move the listener of the button.

The functions stay complete, and nothing works only in the macro.

### Recovery after a panic

Replacement computes keys and matches rows before publishing a new list.
A failed key or variant leaves the previous rows in place.
After a failed variant the next change compares the whole list.
An in-place value edit can leave changes behind when it panics.
RXUI then notifies followers. Unrun handlers stay queued.
