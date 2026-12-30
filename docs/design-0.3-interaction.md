# RXUI 0.3 interaction

Part of the [0.3 design](design-0.3.md). Status: built in `crates/rxui-core`.

This page covers scrolling, tooltips, the cursor, selectable text, dragging, undo, larger text inputs,
tasks, commands and animation. Each part has a sample, its cost, its limits and what is left out.
[Controls](design-0.3-controls.md) are on a page of their own.

Tests use each part in a dialog, in content that moves between windows, and below a disabled element. A
window that rests with an open tooltip, a selection or a finished animation asks for no frames.

## Scrolling

`tools/scroll_cost.rs` measures the costs in this section. All numbers are thousands of instructions on an M5
Max, at `dfe152e` with one codegen unit, for the event and its whole frame in the core, with 100,000 rows.

### The offset

```rust,ignore
struct Page {
    log: ScrollHandle,
}
ui.scroll().scroll_handle(&self.log).show(|ui| ...);
ui.button("Newest")
    .bind_disabled(|this| this.log.is_at_end())
    .on_click(|this, _| this.log.scroll_to_end());
```

`ScrollHandle` is a handle like `Selection`. It names one scroll area or list.

| Method | Meaning |
| --- | --- |
| `offset()`, `content_size()` | In logical pixels, as `f64`. An `f32` cannot name each pixel of a million rows |
| `area_size()` | The visible part, without the room of bars that are always visible |
| `is_at_end()` | Whether the last pixel is visible |
| `set_offset(at)`, `scroll_to_end()` | Jumps. The next layout limits the offset to the content |

- A binding follows only the ones that it reads, and runs in the frame that scrolls. A header that follows a
  table is `.bind_translate(|this| [-this.table.offset()[0] as f32, 0.])`. It lays out nothing.
- An offset can be set before the area exists. It also stays while the area is not shown. So a page can
  restore the offset of a filter or a tab.
- `cx.reveal(&element)` and `cx.reveal_row(&list, id)` stay for "make this visible". They need no handle. A row
  is named by its `RowId`, because an index is wrong after a sort.
- One handle belongs to one area. A second area with the same handle keeps an offset of its own, and debug
  builds warn. A view that is shown twice takes its handle from `ui.keep`.

A plain `Value` for the offset would be one concept less. But a scroll bar, a page key and "at the end" also
need the sizes, so an application could not write its own scroll bar.

### Both axes and scroll bars

```rust,ignore
ui.scroll().axes(ScrollAxes::Both).bars(ScrollBars::Always).show(|ui| ...);
```

- `axes` is `Vertical` by default. Along an axis that scrolls, children have no limit, so `fill_width`
  means the larger of the view and the content. A list scrolls only vertically.
- `bars` is `Overlay` by default: thin bars above the content. They show below the pointer, during a drag, and
  for one second after the area scrolled. A layout never depends on them. `Always` reserves 12 pixels, and
  `None` draws nothing.
- A bar can be dragged. A press beside the thumb moves by a page. A hidden bar takes no clicks.
- The core draws the bars. They are boxes in the scene and no elements, and exist only while they show.
- Shift and the wheel scroll sideways.

**Limit.** Bars do not fade.

### Keys

Page Up, Page Down, Home, End and the arrow keys scroll the closest area around the focus that can move. This is
the last step for a key, so an input, a control or a listener wins. Without a focus, these keys do nothing. An
arrow key moves by one row of a list, or by 40 pixels. In a list with a
[selection](design-0.3-controls.md#a-list-with-a-selection), the keys choose rows.

### Scrolling inside of scrolling

1. The first step of a gesture chooses the closest area that can move in its main direction. A `text_area`
   counts too.
2. All steps go to this area until the gesture ends. Without phases from the system, it ends after
   150 ms without a step, or when the pointer moves by more than 4 pixels. A hand on a wheel moves the mouse
   a little, so any movement would be too strict.
3. At the end of the area, the gesture stops there. The next gesture can move the area around it.

`.on_wheel` with `cx.prevent_default()` still wins.

### Phases of a gesture

`WheelEvent::phase` tells where in a gesture a step is. An application needs it to snap to a place after a
gesture, or to tell a swipe from the movement that follows it.

| System | Phases |
| --- | --- |
| macOS, touchpad | `Began`, `Changed`, `Ended`, and then `Momentum` and `MomentumEnded` if the content goes on moving |
| Wayland, touchpad | `Began`, `Changed`, `Ended` |
| Browser, finger on a screen | `Began`, `Changed`, `Ended` |
| X11, touchpad in a browser, wheel of a mouse | `None` |

- A step at the start or the end can have a `delta` of zero. Listeners get it too.
- Where the phase is `None`, nothing tells the end. An application can only wait for a pause.
- A program that owns the event loop gives the phase to `Window::wheel_in` or `Embedded::wheel_in`. In a test,
  `TestUi::scroll_in` does it.

### Rows of different heights

```rust,ignore
ui.list(&self.rows, 28., |ui| ...);                                     // one height
ui.list(&self.hits, RowHeight::by(|hit: &Hit| hit.height()), |ui| ...); // known from the data
ui.list(&self.messages, RowHeight::measured(40.), |ui| ...);            // 40 until a row was visible
```

- The first visible row stays at its place on the screen when heights or rows above it change. There are three
  exceptions: at offset zero, new rows at the start are visible; an area that stays at its end stays there; and
  a jump in the same frame wins.
- `measured` is for text that wraps. A label wraps with `wrap()`. The scroll bar is an
  estimate until all rows were visible. A row that is empty counts as one pixel.
- `by` runs for each row once, and again when the row changes. It does not follow values, and the height has to
  be positive. It can also return a name such as `theme::ROW_HEIGHT`. Rust needs the type of the row in the closure.
- With another density, or a theme with other sizes, `by` runs again for all rows. `measured` measures the
  visible rows again. If its guess is a name of the theme, the known heights of the other rows grow or shrink
  with it. With a number, they stay until the rows are visible.
- A row that leaves the view loses its elements, unless something goes on in it: it has the focus, holds an open
  popup or dialog, or the pointer pressed it. There is one rule for all lists.

| | One height | `by` | `measured` |
| --- | ---: | ---: | ---: |
| Bytes for each row | 0.6 | 4.8 | 8.9 |
| Create | 250 | 14,700 | 12,700 |
| Scroll by 3 pixels | 18 | 21 | 22 |
| Scroll by a page | 150 | 114 | 197 |
| To the end and back | 158 | 186 | 452 |
| Insert at the start | 395 | 486 | 653 |
| Insert at the end | 36 | 134 | 273 |
| Another width | 32 | 100 | 263 |

The first window of a program costs about 1,500 more to create, once. The rows of `by` are higher on average, so
a page has fewer of them. The heights are in blocks with sums.

### Staying at the end

```rust,ignore
ui.list(&self.lines, 19., |ui| ...).scroll_handle(&self.log).stay_at_end(true);
```

While the end is visible, new rows keep it visible. Scrolling up releases it, and scrolling to the end
takes it again. If a log drops its oldest rows, the first visible row stays still while somebody reads.

It works for `ui.scroll` too. An area that scrolls only sideways stays at its right end.

### Rows that are not in memory

```rust,ignore
impl RowSource for LogFile {
    type Item = Option<Line>;                       // None while it loads
    fn len(&self) -> usize { self.index.len() }
    fn key(&self, at: usize) -> u64 { self.index[at].offset }
    fn row(&self, at: usize) -> Option<Line> { self.cache.get(at) }
}
let lines = LazyList::new(LogFile::open(path)?);        // a handle, like a ListValue
lines.update(|file| file.add(block));               // looks at the visible rows again
ui.list(&lines, 19., |ui| ...);
```

- `row` runs only for rows near the view. It must not wait. It can ask a thread, whose message then calls
  `update`. After an update, only visible rows that differ run their bindings.
- A row that loads is a variant: `ui.variant(|line| line.is_none(), ...)`. There is no second mechanism.
- After an update, the list looks for its first visible row. `position(key, last)` does this, and by default it
  looks outwards from the last place. If the row is gone, it reads all keys. A source with keys in order can
  search faster.
- `RowId::from_key` and `RowId::key` connect a selection with the keys.
- `RowHeight::by` would read each row, so it panics here. `RowHeight::measured` works, but reads all *keys*
  after each update. A `MultiSelection` does so too while something is selected.
- A tree is a `RowSource` over its open nodes. `derive_list` and `ui.each` do not accept a source, because they
  need all rows.

**Cost.** With one height, a source costs as much as a list in memory, and creating it costs 280. With measured
heights, an update of 100,000 rows costs 3,700 to 4,000.

**Assistive technology** learns the number of all rows and the place of each visible one. It can scroll an area
and a list by a step.

**Left out of scrolling:** sticky headers, snapping, pulling to refresh, virtual columns, and rubber bands
at the end. The wheel moves without smooth steps.

## Tooltips and hover cards

```rust,ignore
ui.button("Save").tooltip("Save the file");
ui.label(&self.name).tooltip(&self.path);
ui.label(&self.user);
ui.hover_card(|this, ui| ...).side(Side::Right).distance(9.);   // for the element before it
```

A tooltip is a property with a text.

- It opens after 600 ms, or 600 ms after a key gave the focus to the element. After one tooltip closed,
  the next one within 300 ms opens at once, for toolbars.
- A press, a key, Escape or scrolling closes it.
- It takes no pointer and no focus. It is the description for assistive technology.
- A disabled element shows its tooltip, because it can say why. An element in inert content does not.

A hover card is content with elements. It stays while the pointer is in the card, and for 300 ms outside.
It uses a popup, `on_hover` and `cx.after`, so the core has nothing for it.

**Cost.** One timer and one popup for each window. An element needs 8 bytes for its rare properties, and
only if it has listeners or bindings already or gets a tooltip. Rows share the text function in their
template.

**Limit.** A hover card opens only by the pointer, so it must not hold something that a user of the keyboard cannot
reach elsewhere.

**Left out:** a delay for each element, and tooltips with styles. Use a hover card.

## The pointer

```rust,ignore
ui.block().cursor(Cursor::ColumnResize);
ui.label("4.2 V").pointer_events(false);
ui.column().inert(&self.is_lesson).show(|ui| ...);
row.on_double_click(|this, cx| this.open(cx))
    .on_context_menu(|this, at, cx| this.menu.set(Some(at.position)));
```

- **Cursor.** The innermost element under the pointer that has one decides. While an element has captured
  the pointer, it decides. Inputs and selectable text have the text cursor. `Window::cursor()` gives the
  shape to a host and to tests, and the hosts for macOS, Linux and browsers show it.
- **`pointer_events(false)`** lets the pointer through, for an element and all in it. Without it, a label
  above a button takes its click.
- **`inert`** blocks input like `disabled`, but does not look paler and is not announced as disabled.
  An application uses it for content behind a lesson or an overlay.
- **A capture** ends with the button that began it. Another button that goes up in the middle changes
  nothing.
- **Buttons.** Only the first one clicks. `on_pointer_down` gets the others too, with `PointerButton::Back` and
  `Forward` for those at the side of a mouse.
- **A double click** comes after both clicks, for the elements that got both. It stops at a button, so two fast clicks on a button in a
  row do not open the row.
- **A context menu** goes to the closest element that listens, and to no other. It comes on the press of the
  second button, on a click with Control on a Mac, on the menu key and on Shift with F10. By key, the place
  is that of the focused element.

**Cost.** Bits of a number that each style has already. Equal elements share a style.

**Left out:** cursors from images. Assistive technology cannot open a context menu yet.

## The place of an element

```rust,ignore
struct Page { save: ElementRef }                       // ElementRef::measured()
ui.button("Save").reference(&self.save);
ui.label("Saved").bind_translate(|this| {
    let [x, y, width, _] = this.save.rect().unwrap_or_default();
    [x + width, y]
});
```

`rect()` is left, top, width and height in the window, for something of the application beside an element. A hint
or a menu should use a popup instead, because it stays in the window.

- It is there from the end of the first frame that shows the element, until the element goes. Before and
  after, it is None.
- It is the place of the last layout, with scrolling. What `transition` moves is only a picture, and does
  not count.
- A binding that reads it runs again in the frame that moves the element, so both move together.
- Only a reference from `ElementRef::measured()` has it. Each frame of a window computes the places of these, and
  of no others.

## Text that the user can select

```rust,ignore
ui.label(&self.error).selectable();
ui.column().selectable().show(|ui| {
    ui.label("Address");
    ui.label(&self.address);
});
```

On a label, the user can select in this label. On a container, one selection goes across all labels in
it. The selection is only two ends: an element and a position in its text. The order of the tree says what
is between.

- A window has one selection. A press elsewhere ends it. A press with the second button keeps it, for a
  menu with "Copy". `Window::selected_text` returns the text.
- A second press selects a word, and a third one a paragraph. Shift with a press moves the end.
- Command with C copies and Command with A selects all, or Control on other systems. A focused input gets
  these keys first.
- Copying takes the text and not the ellipsis. A line break goes between labels below each other, and a
  tab between labels side by side.
- Buttons and inputs inside keep their own use of the pointer, and their text is not part of it. A drag that
  selects does not click a row. An element that can be dragged with data starts its drag and no selection.
- Near the edge of a scroll area, the selection scrolls it.
- If a label with an end of the selection goes, or its text changes, the selection ends.
- Text with letters in both directions shows one bar for each run, for selectable text and for inputs.

**Cost.** Nothing for a label that nobody selects. The places of letters are computed in the frame after
a press. The window keeps the two ends.

**Limits.** In a list, only rows with elements can be part of the selection. A log should use a selection of
whole rows and copy them from its data. Assistive technology does not learn of the selection.

**Left out:** links and spans, which belong to the page about text, and the arrow keys.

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

- A drag starts after 6 pixels, and a shorter press clicks. The event of the start has the place of the
  press. A listener that does not call `start_drag` leaves the press to the next element.
- The innermost element that takes this type is the target, also if it refuses with `cx.prevent_default()`.
  So the elements around it do not get the drag.
- `on_drag_over` runs again when the pointer moves, and when a modifier key goes down or up.
- `on_drag_leave` runs also before a drop, so it is the one place that ends a highlight.
- Near an edge, a drag scrolls the area below it.
- Escape cancels. The end is always reported, also if the source is gone. Rows of `each` and `list` use the
  `on_drag_end` of their container.
- The preview belongs to the drag. It runs like a part, so it can show a hint such as "Not here".
- The payload can be any type. The event has it as `Rc<T>`, because several elements look at it.

**Between windows.** The payload belongs to the application and not to a window. The system tells only the
window with the press where the pointer is, so the host looks for the window below it and calls
`Windows::move_drag`. The tabs of a [dock](design-0.3-docking.md#the-dock) go to other places and to other windows this
way.

A release outside of all windows runs `on_drop_outside` at the source, before `on_drag_end`. On Wayland with several
windows, the desktop has the drag and does not say why it ended. Escape while the pointer is outside then looks
like a release. The protocol has the event `dnd_drop_performed`, but only KWin sends it for each release. Mutter, wlroots
and Weston send it only if something accepts the drop, so without it a release and Escape are the same there. With
wlroots, Escape does not end a drag at all.

**Files from the system** are a payload too:

```rust,ignore
ui.column().on_drop(|this, e: &DragEvent<Files>, cx| this.open_all(&e.payload.paths));
```

A file can go to one panel with the same highlight as other drags. On macOS, X11 and Windows,
winit 0.30 reports the path without a position. The host checks the pointer 30 times per second during
the drag. It falls back to the last known position or the outermost target.
On Wayland, the compositor sends surface-local positions to draglet. RXUI passes them to the same
[drag handlers](interaction.md) and reports whether the target accepts the files.

| | Between windows | Files |
| --- | --- | --- |
| macOS | Yes | Yes |
| X11 | Yes | Yes |
| Wayland | Yes, with the native drag of docking. Each window draws the preview only inside of itself | Yes, draglet receives local paths from `text/uri-list` |
| Windows | Experimental | Experimental |
| Browsers | One window only | Not built |

The core and the dock are tested with several windows in `TestUi`.
The [Wayland file drop test](../crates/rxui/tests/file_drop.rs) uses a separate GTK application
to exercise cancellation, refusal and a successful drop.

**Cost.** Listeners as for each event, and one drag for the application.

**Left out:** dragging out to other applications, and text or images from them. A drag has no keys, so an
application offers the same change in a menu.

## Undo

Inputs have their own undo. Typed letters join to one step, and a step stores only what differs. The limits
are 128 steps and 1 MiB for each input. An input without edits stores nothing.

- If the application sets another text, the steps end. An input that shows a value never writes an old step
  over the work of another input with the same value.
- The key goes to the focused input first. If it has nothing to undo, or no input has the focus, the key goes
  on to the application. A `Command` with this key then gets it.
- Cutting deletes only if the clipboard took the text. `Clipboard::write` returns this. On Wayland, the
  library gives no answer, so it counts as taken.

**Left out:** a history of documents. An application knows what one step is. Controls help with
[`on_commit`](design-0.3-controls.md#binding), which runs once for a whole drag.

## Larger text and passwords

```rust,ignore
ui.text_area(&self.notes).min_lines(4).max_lines(12);
ui.text_input(&self.password).password();
ui.text_input(&self.port).on_propose(|this, text, _| {
    if text.chars().all(|c| c.is_ascii_digit()) {
        this.port.set(text);
    }
});
```

- `text_area` is the same editor with lines. It grows with its text up to `max_lines` and then scrolls.
- `on_propose` gets each edit before the value has it. If it does not set the value, the input stays as it
  was. Debug builds warn about an input that never accepts an edit.
- With `on_submit`, Command or Control with Enter submits. `.submit_with_enter()` changes this for a chat,
  and Shift with Enter then makes a line break. Without `on_submit`, Enter always makes a line break.
- Enter in a `text_input` runs its `on_submit`. In a dialog, Enter that nothing else uses presses the
  button with `default_button()`.
- `selected_range(&value)` connects the selection with a `Value<Range<usize>>`, in both directions. The range
  counts bytes of the text, and an empty one is the caret. A range from the application moves to the borders
  of characters, ends a composition, and works without the focus. It does not tell at which end the caret is.
- Up in the first line goes to the start of the text, and Down in the last line to its end.
- Tab moves the focus. An editor for code is a custom element, not a text area.
- `password` shows a dot for each letter. It allows no copying, cutting or input method. The keys for words
  go to the ends, because they would tell where words are. Assistive technology gets only the dots.

**Cost.** An edit shapes its paragraph again. The whole text is one `String`, so each edit copies it. This
suits notes up to about 1 MB.

**Limit.** An area without `max_lines` writes all its text into the scene. Give a long text a limit.

**Left out:** styles inside of an input, and a button that shows the password. For code and formatted text, an
application writes [an editor of its own](editors.md).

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
| `cx.after(time, f)` | One call later |
| `cx.sender(f)` | Many messages, from threads that live long |

- All but the sender return a `Task`. Dropping it cancels: `done` does not run. A blocking job that runs
  already goes on, but its result is dropped. `task.detach()` keeps it until the entity ends.
- A new task in the same field therefore replaces the old one.
- A `Task` is not `Send`, because dropping it on another thread could not stop a `done` that runs now.
- `done` runs at the place of messages, before the bindings of a frame. It uses the queue and the limit of
  2 ms of [messages](design-0.3-reactions.md).
- Up to four threads run futures, and up to 64 run blocking jobs. They start with the first task. They have
  no driver for sockets or timers, so a future of another runtime starts there:
  `cx.spawn(runtime.spawn(future), ..)`.
- In a browser, the thread of the page runs futures, and the page stands still during a blocking job.
- In tests, `t.finish_tasks()` waits for all tasks, and `t.advance(time)` moves the clock of `cx.after` and
  runs each timer at its own time.
- A timer belongs to its entity. In a control, it gets the newest struct. It runs while the window is
  hidden too. A browser may delay it there.

**Cost.** One entry for each running task.

**Left out:** progress of a task, which is a sender, and repeating timers. `f` can call `cx.after` again.

## Commands and keys

```rust,ignore
struct Editor {
    save: Command,          // Command::new("Save").with_shortcut(Key::Char('s').with_command())
    is_changed: Value<bool>,
}
ui.column()
    .on_command_when(&self.save, |this| this.is_changed.get(), |this, cx| this.write(cx))
    .show(|ui| ...);
ui.button("Save").command(&self.save).tooltip(self.save.hint());
ui.column().on_shortcut(Key::F(5), |this, cx| this.reload(cx));
```

A `Command` is a handle that the application makes once. It has a name and a key, and is enabled or not. Menus,
buttons and keys only name it. Elements say what it does.

- The closest element around the focus that handles the command gets it. Without a focus, only the outermost element
  of the view gets commands. That is the first one at the top of the view, without a menu bar. RXUI does not guess: with two editors, "Save" could save the wrong one. Debug builds
  warn once if a command does nothing for this reason, and name the element that would have got it.
- An element whose condition is false keeps its place: the command is disabled, and no element around it gets
  it. So "Save" in one editor never saves another one.
- A button with `.command(&c)` runs it, is disabled with it, and does not take the focus on a press.
- From a popup or a dialog, `cx.run_command` also looks at the element that had the focus before. So a menu
  works for the editor behind it. Keys do not go behind a dialog.
- `Command::is_enabled` follows the window that the user used last.
- `on_shortcut` is for a key without a name and a button. It needs exactly these modifiers.
- `cx.modifiers()` tells which keys are held, for example during a click.

**Cost.** Nothing in a frame if nothing shows whether a command is enabled. Otherwise the window looks for the
listener of each shown command when the focus or a condition changes.

**Left out:** listeners for the whole application without a window, sequences of keys, and files with keymaps. An
application can read such a file and call `Command::set_shortcut`. Rows have no `on_command`, so the container
handles it with its selection.

## Animation

```rust,ignore
this.width.animate_to(240., Spring::default());             // a value
ui.row()
    .transition(Spring::new(Duration::from_millis(200), 1.)) // an element
    .bind_opacity(|this| if this.is_open.get() { 1. } else { 0.4 })
    .show(|ui| ...);
ui.when_some(&self.note, |_, note, ui| {
    ui.label(note)
        .transition(Spring::default())
        .enter_from(Pose::FADED.with_offset([0., 8.]))
        .exit_to(Pose::FADED);
});
```

All movement is a spring with two numbers: about how long it takes, and how much it is damped. `1.` does not
swing. A new target in the middle turns the movement and keeps its speed.

| | For | What a frame does |
| --- | --- | --- |
| `value.animate_to(x, spring)` | Anything that follows a value, also sizes | Runs the bindings. A size lays out |
| `.transition(spring)` | Opacity, translation, and the colors of background, border and text | Changes the picture, and runs no binding |
| `.enter_from(pose)`, `.exit_to(pose)` | Elements of `when`, parts and `each` | The same |

- With `animate_to`, `get()` returns where the value is now. `set` ends the movement.
- With `transition`, the state of the element is at its target at once. Only the picture moves. Clicks go to
  where the element will be.
- An element that leaves is gone at once for clicks, tests and assistive technology. A copy of its picture
  stays until the movement ends. If it comes back meanwhile, it is a new element and enters.
- Only the outermost elements of `when`, a part or a row enter and leave, and only if what is around them
  was there before. So a page that opens does not move all its parts.
- If the user asked the system for less motion, everything is at its target at once.
  `TestUi::set_system` sets this in a test.
- `t.advance(time)` moves the clock in tests. The result does not depend on the number of frames.

**Cost.** A frame while something moves, in thousands of CPU instructions, as medians. "Nothing" is a frame in
which nothing changed. The example is `animation_cost`. The numbers of the backends do not contain the GPU.

| | Elements around | Core | CPU backend | Metal | wgpu |
| --- | ---: | ---: | ---: | ---: | ---: |
| Nothing | 1 | 8.5 | 8.5 | 86.7 | 146.8 |
| Nothing | 1,000 | 9.4 | 9.4 | 86.4 | 146.7 |
| Transition of a place | 1 | 10.9 | 38.7 | 86.7 | 264.2 |
| Transition of a place | 1,000 | 10.9 | 53.4 | 86.8 | 263.9 |
| Transition of a color | 1 | 10.9 | 16.8 | 87.2 | 265.1 |
| Transition of a color | 1,000 | 10.8 | 25.7 | 87.2 | 264.4 |
| `animate_to`, an opacity | 1 | 12.2 | 31.7 | 86.8 | 261.9 |
| `animate_to`, an opacity | 1,000 | 12.3 | 46.3 | 86.7 | 261.2 |
| `animate_to`, a width | 1 | 14.9 | 15.8 | 87.0 | 261.5 |
| `animate_to`, a width | 1,000 | 14.9 | 24.7 | 87.1 | 262.0 |

Each number contains about 6.5 for the counter itself. The cost in the core does not depend on what is
around. The CPU backend needs up to 15 more with 1,000 elements around. An application without transitions
pays about 0.1 in each frame for all parts of this page together.

**Colors are not entries of a table.** The design wanted this. But the CPU backend draws the whole window again
when an entry in the table of colors changes, so the element is written with its new color instead.

**Limits.**

- Rows of `ui.list`, popups and dialogs do not enter or leave with a movement.
- The picture of an element that leaves is above the rest of the window, and below popups. It has no videos.
  A new size of the window drops it.
- Sizes move only with `animate_to`, and then each frame lays out.

**Left out:** movements with a fixed curve, scale, which no element has as a property, and movements of rows to
new places when the order changes.

## Decisions for the owner

All are built as recommended.

| | Question | Recommended |
| ---: | --- | --- |
| 1 | A `ScrollHandle`, or a plain value for the offset? | The handle, because own scroll bars need the sizes |
| 2 | Overlay scroll bars on all systems by default? | Yes. 0.2 reserves room |
| 3 | Does a wheel gesture stay in its area at the end? | Yes. 0.2 goes on to the area around it |
| 4 | Selection across labels in 0.3.0, or only in one label? | Across labels, without rows that have no elements |
| 5 | Is `inert` worth a property next to `disabled`? | Yes, an application uses it in several places |
| 6 | Do dropped files come as a drag, although the position needs code for each system? | Yes. The host asks for the position |
| 7 | Are drags between windows part of 0.3.0? | Yes, docking uses them |
| 8 | Does a task report a panic as `Err`, so that a file needs `Ok(Ok(..))`? | Yes |
| 9 | Only springs, or also curves with a fixed time? | Only springs |
| 10 | Does a disabled listener of a command hide the ones around it? | Yes, else a key does something elsewhere |
