# RXUI 0.3 interaction

Part of the [0.3 design](design-0.3.md). Status: proposal. `cursor`, `pointer_events` and
`cx.after` are built in `crates/rxui-slice`. Nothing else on this page is.

This page covers scrolling, tooltips, the cursor, selectable text, dragging, undo, larger text inputs and
tasks. Each part has a sample, its cost and what is left out. [Controls](design-0.3-controls.md) are on
a page of their own.

## Scrolling

### The offset

```rust,ignore
struct Page {
    log: Scroll,
}
ui.scroll().handle(&self.log).show(|ui| ...);
ui.button("Newest")
    .bind_disabled(|this| this.log.is_at_end())
    .on_click(|this, _| this.log.to_end());
```

`Scroll` is a handle like `Selection`. It names one scroll area or list.

| Method | Meaning |
| --- | --- |
| `offset()`, `view()`, `content()` | Three sizes in logical pixels. A binding follows only the ones that it reads |
| `set_offset(at)`, `to_end()` | Jumps. The next layout limits the offset to the content |
| `is_at_end()` | Whether the last pixel is visible |

- An offset can be set before the area exists. So a page can restore the offset of a filter or a tab.
- `cx.reveal` and `cx.reveal_row` stay for "make this visible". They need no `Scroll`.
- A binding that follows the offset runs in the frame that scrolls. A header that follows a table is
  `.bind_translate(|this| [-this.table.offset()[0], 0.])`. It lays out nothing.
- One `Scroll` belongs to one area. A second area with the same handle keeps an offset of its own, and debug
  builds warn. A view that is shown twice takes its handle from `ui.keep`.

**Cost.** The core has the offset and the content size of each area already. A handle adds three values
of about 56 bytes.

**The close alternative** is a plain `Value<[f32; 2]>` for the offset. It is one concept less, and two
areas could share it to scroll together. But a scroll bar, a page key and "at the end" also need the
sizes. An application could then not write its own scroll bar. So this page recommends `Scroll`.

### Both axes and scroll bars

```rust,ignore
ui.scroll().axes(Axes::Both).bars(Bars::Always).show(|ui| ...);
```

- `axes` is `Vertical` by default. Along an axis that scrolls, children have no limit, so `fill_width`
  means the larger of the view and the content.
- `bars` is `Overlay` by default: thin bars above the content, which show while the area scrolls or has the
  pointer. They need no room, so a layout never depends on them. `Always` reserves 12 pixels, and `None`
  draws nothing.
- The core draws the bars and moves them. They are two boxes in the scene and no elements, and exist only
  while the content is larger than the view.
- Shift and the wheel scroll sideways.

0.2 reserves the room by default. This made layouts equal on all systems, and overlay bars do too.

### Scrolling inside of scrolling

The slice gives each step of the wheel to the closest area that can move. At its end, the rest of a
gesture moves the page around it, which surprises people. The rule for 0.3:

1. The first step of a gesture chooses the closest area that can move in its main direction.
2. All steps go to this area until the gesture ends. Without phases from the system, it ends after
   150 ms without a step, or when the pointer moves.
3. At the end of the area, the gesture stops there. The next gesture can move the area around it.

The window keeps the chosen area. `.on_wheel` with `cx.prevent_default()` still wins.

### Rows of different heights

```rust,ignore
ui.list(&self.rows, 28., |ui| ...);                               // as today
ui.list(&self.hits, RowHeight::by(|hit| hit.height()), |ui| ...); // known from the data
ui.list(&self.messages, RowHeight::measured(40.), |ui| ...);      // 40 until a row was visible
```

- The first visible row stays at its place on the screen when heights or rows above it change. This rule
  of 0.2 stays, with its exception: at offset zero, new rows at the start are visible.
- `measured` is for text that wraps. The scroll bar is an estimate until all rows were visible.
- `by` runs for each row once, and again when the row changes.

**Cost.** A list with one height stores nothing more. The others store 8 bytes for each row in a table of
sums, so finding a row takes a few steps also in 100,000 rows. The table of 0.2 can move.

### Staying at the end

```rust,ignore
ui.list(&self.lines, 19., |ui| ...).handle(&self.log).stay_at_end(true);
```

While the end is visible, new rows keep it visible. Scrolling up releases it, and scrolling to the end
takes it again. If a log drops its oldest rows, the first rule of the last section keeps the text still
while somebody reads.

It is a flag of the area and works for `ui.scroll` too. A terminal with its own grid is a custom element.
It uses the same `Scroll`.

### Rows that are not in memory

```rust,ignore
impl RowSource for LogFile {
    type Row = Option<Line>;                        // None while it loads
    fn len(&self) -> usize { self.index.len() }
    fn key(&self, at: usize) -> u64 { self.index[at].offset }
    fn row(&self, at: usize) -> Option<Line> { self.cache.get(at) }
}
let lines = Rows::new(LogFile::open(path)?);        // a handle, like a ListValue
lines.update(|file| file.add(block));               // looks at the visible rows again
ui.list(&lines, 19., |ui| ...);
```

- `row` runs only for rows near the view. It must not wait. It can ask a thread, whose message then calls
  `update`.
- A row that loads is a variant: `ui.variant(|line| line.is_none(), ...)`. There is no second mechanism.
- `RowHeight::measured` works. `RowHeight::by` would read each row, so it panics here.
- A tree is a `RowSource` over its open nodes. `derive_list` does not accept a source, because it would
  read all rows.

**Cost.** Only the rows near the view, as for each list.

**Left out of scrolling:** sticky headers, snapping, pulling to refresh, virtual columns, and rubber bands
at the end. Smooth steps of the wheel come with animation.

## Tooltips and hover cards

```rust,ignore
ui.button("Save").tooltip("Save the file");
ui.label(&self.name).tooltip(&self.path);
ui.hover_card(Place::default(), |this, ui| ...);   // for the element before it
```

A tooltip is a property with a text. The behavior of 0.2 stays: it opens after 600 ms, or when a key gives
the focus to the element. A press, a key, Escape or scrolling closes it. It takes no pointer and no focus,
and it is the description for assistive technology. One rule is new: after one tooltip closed, the next one
within 300 ms opens at once, for toolbars.

A hover card is content with elements. It stays while the pointer is in the card, or for 300 ms outside.
It is a function of the library and not a part of the core. It uses a popup, `on_hover` and `cx.after`.

**Cost.** One timer and one popup for each window. An element needs 8 bytes for its rare properties, and
only if it has listeners or bindings already or gets a tooltip. Rows share the text function in their
template.

**Left out:** a delay for each element, and tooltips with styles. Use a hover card.

## The pointer

```rust,ignore
ui.block().cursor(Cursor::ColumnResize);
ui.label("4.2 V").pointer_events(false);
ui.column().inert(&self.is_lesson).show(|ui| ...);
```

`cursor` and `pointer_events` are built, and `inert` is not.

- **Cursor.** The innermost element under the pointer that has one decides. While an element has captured
  the pointer, it decides. Inputs have the text cursor. `Window::cursor()` gives the shape to a host and
  to tests, and the hosts for macOS, Linux and browsers show it.
- **`pointer_events(false)`** lets the pointer through, for an element and all in it. Without it, a label
  above a button takes its click.
- **`inert`** blocks input like `disabled`, but does not look paler and is not announced as disabled.
  An application uses it for content behind a lesson or an overlay.

**Cost.** Bits of a number that each style has already. Equal elements share a style.

**Left out:** cursors from images. Pinch comes when an application needs it.

## Text that the user can select

```rust,ignore
ui.label(&self.error).selectable();
ui.column().selectable().show(|ui| {
    ui.label("Address");
    ui.label(&self.address);
});
```

On a label, the user can select in this label. On a container, one selection goes across all labels in
it. This is feasible with little code, because the selection is only two ends: an element and a position in
its text. The order of the tree says what is between.

- A window has one selection. A press elsewhere ends it.
- Copying takes the text and not the ellipsis. A line break goes between labels below each other, and a
  tab between labels side by side.
- Buttons and inputs inside keep their own use of the pointer.
- If a label with an end of the selection goes, or its text changes, the selection ends.

**Cost.** Nothing for a label that nobody selects. The places of letters are computed after a press. The
window keeps the two ends.

**Limit.** In a list, only rows with elements can be part of the selection. A log should use a selection of
whole rows and copy them from its data. Later, a list could run the text functions of rows without
elements.

**Left out:** links and spans, which belong to the page about text, and the arrow keys. Copying and "select
all" work with the keyboard.

## Dragging with data

```rust,ignore
ui.row()
    .on_drag_start(|this, _, cx| {
        cx.start_drag(FileId(7), |_, ui| { ui.label("notes.txt"); });
    })
    .on_drag_end(|this, was_dropped, cx| ...);
folder
    .on_drag_over(|this, e: &DragEvent<FileId>, cx| {
        if this.is_open(&e.payload) {
            cx.prevent_default();
        }
    })
    .on_drag_leave(|this, cx| ...)
    .on_drop(|this, e: &DragEvent<FileId>, cx| this.move_file(&e.payload, e.modifiers.alt));
```

The rules of 0.2 stay, because an application depends on them:

- a drag starts after 6 pixels, and a shorter press clicks;
- the innermost element that takes this type is the target, also if it refuses;
- a drag near an edge scrolls;
- Escape cancels, and the end is always reported, also if the source is gone.

Two things differ. The preview belongs to the drag, so no field and no element for it are needed. It runs
like a part, so it can show a hint such as "Not here". And `cx.prevent_default()` refuses, as everywhere
else.

**Between windows.** The payload belongs to the application and not to a window, so any type works. Both
macOS and Wayland send the pointer to the first window only. The native drag of docking already solves
this, so a drag that leaves its window uses it.

**Files from the system** are a payload too:

```rust,ignore
ui.column().on_drop(|this, e: &DragEvent<Files>, cx| this.open_all(&e.payload.paths));
```

So a file can go to one panel, and the highlight is the same as for other drags. winit 0.30 tells the
path but no position. The host has to read the position itself. Until then, the drop goes to the last
known place of the pointer, or else to the outermost target.

**Cost.** Listeners as for each event, and one drag for the application.

**Left out:** dragging out to other applications, and text or images from them. A drag has no keys, so an
application offers the same change in a menu.

## Undo

Inputs have their own undo, as in 0.2. The docking branch has a first version. Typed letters join to one
step, and a step stores only what differs. The limits of 0.2 stay: 128 steps and 1 MiB for each input.
An input without edits stores nothing.

The Undo command goes to the focused input first. If this input has nothing to undo, or no input has the
focus, the command goes on to the application.

**Left out:** a history of documents. An application knows what one step is. Controls help with
[`on_commit`](design-0.3-controls.md#binding), which runs once for a whole drag.

## Larger text and passwords

```rust,ignore
ui.text_area(&self.notes).min_lines(4).max_lines(12);
ui.text_input(&self.password).password();
```

- `text_area` is the same editor with lines. It grows with its text up to `max_lines` and then scrolls.
  `on_change`, `on_submit` and `placeholder` are those of an input.
- With `on_submit`, Command or Control with Enter submits. `.submit_with_enter()` changes this for a chat,
  and Shift with Enter then makes a line break.
- Tab moves the focus. An editor for code is a custom element, not a text area.
- `password` keeps the behavior of 0.2: a dot for each letter, no copying or cutting, no input method, and
  assistive technology gets only the dots.

**Cost.** The editor stores places for the letters of visible paragraphs only. An edit shapes its paragraph
again. The whole text is still one `String`, so each edit copies it. This suits notes up to about 1 MB.

**Left out:** styles inside of an input, a button that shows the password, and editors of an application that
take an input method. The last one needs a page of its own, because editors for code will ask for it.

## Tasks

```rust,ignore
self.load = Some(cx.spawn_blocking(
    move || std::fs::read_to_string(path),
    |this, result, cx| match result {
        Ok(Ok(text)) => this.name.set(text),
        Ok(Err(error)) => this.error.set(Some(error.to_string())),
        Err(panic) => this.error.set(Some(panic.to_string())),
    },
));
self.hide = Some(cx.after(Duration::from_secs(5), |this, _| this.note.set(None)));
```

| Function | For |
| --- | --- |
| `cx.spawn(future, done)` | Asynchronous work on another thread |
| `cx.spawn_blocking(work, done)` | Files, and long computations |
| `cx.spawn_local(future, done)` | Futures that are not `Send`, for browsers |
| `cx.after(time, f)` | One call later. Built |
| `cx.sender(f)` | Many messages, from threads that live long. Built |

- All but the sender return a `Task`. Dropping it cancels: `done` does not run. A blocking job that runs
  already goes on, but its result is dropped. `task.detach()` keeps it until the entity ends.
- A new task in the same field therefore replaces the old one. This behavior of 0.2 stays.
- `done` runs at the place of messages, before the bindings of a frame. It uses the queue and the limit of
  2 ms of [messages](design-0.3-reactions.md).
- `cx.after` replaces deadlines in `view`. Tooltips, toasts, held buttons and search by typing need it. In
  tests, `t.advance(time)` moves this clock and runs each timer at its own time.
- A timer belongs to its entity. In a control, it gets the newest struct. It runs while the window is
  hidden too. A browser may delay it there.
- An application can still bring its own executor.

**Cost.** One entry for each running task. Threads start with the first task.

**Left out:** progress of a task, which is a sender, and repeating timers. `f` can call `cx.after` again.

## Decisions for the owner

| | Question | Recommended |
| ---: | --- | --- |
| 1 | A `Scroll` handle, or a plain value for the offset? | The handle, because own scroll bars need the sizes |
| 2 | Overlay scroll bars on all systems by default? | Yes. 0.2 reserves room |
| 3 | Does a wheel gesture stay in its area at the end? | Yes. 0.2 goes on to the area around it |
| 4 | Selection across labels in 0.3.0, or only in one label? | Across labels, without rows that have no elements |
| 5 | Is `inert` worth a property next to `disabled`? | Yes, an application uses it in several places |
| 6 | Do dropped files come as a drag, although the position needs code for each system? | Yes, first with the last known position |
| 7 | Are drags between windows part of 0.3.0? | Together with docking, not before |
| 8 | Does a task report a panic as `Err`, so that a file needs `Ok(Ok(..))`? | Yes, as in 0.2 |

For the [order](design-0.3-migration.md#order): `tooltip` and `inert` should come next. The first controls
need them.
