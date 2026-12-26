# RXUI 0.3 docking

Part of the [0.3 design](design-0.3.md). Status: built in `crates/rxui-core` and, for the dock, in `crates/rxui`, with the
ready-made control [`dock`](#the-dock).

A panel of a dock is live: it has a focus, a caret, scroll offsets and tasks. In 0.2, a panel that
moves to another group or window is built again and loses them. In 0.3 a view is built once, so a
panel should keep everything when it moves.

## The question

The elements of a window are in dense arrays, and an element is an index into them. These things
name an element by its index:

- followers in values and lists,
- the focus, the hovered and pressed elements, and the capture of the pointer,
- `ElementRef`, popups, and the records of a list,
- the queues for layout and painting.

Other things belong to the window and not to the element: ranges and spaces in the scene, glyphs
for one scale factor, `window_size`, and the queue of changes.

## Three ways

### a) Copy the elements into the arrays of the other window

A move inside of a window only links the panel at another place. Between windows, each element gets
a new index.

- All names above have to change. Values do not know their followers by element, and a binding does
  not know which values it read. So all bindings and parts run again, or a table maps old to new.
- Each later table with indices needs a line in the code that copies.
- A window cannot reach the arrays of another one. The old window has to pack the panel first, so
  the new one shows it one frame late if its frame comes first.

### b) Build the panel again and hand its state over

- `ui.keep`, scroll offsets and carets could be matched by key and place.
- Tasks and subscriptions end and start again, unless the application moves them.
- What is in a list, a popup or a control needs a key at every level.
- An input method, a running animation and a pressed button are lost or need code of their own.
- Building 400 labels costs more than moving them.

This is 0.2 with more to hand over. It is rejected.

### c) Elements live outside of the windows

There are two forms.

1. **Each panel has a tree of its own**, and an element of the window shows it. Names stay right.
   But layout, hit testing, events, the order of Tab, popups and the draw list then have to cross
   from one tree into another, also for a panel in a panel.
2. **All windows of a thread share the arrays.** A window is a root in them, with a scene. A move
   to another window is the same as one inside of a window: another parent. Names stay right, and
   nothing crosses trees.

## Choice

The second form of c). The core gets one general piece, the **movable**: a subtree with a handle.

- `ui.movable(&panel)` shows it. The last place that asks for it gets it.
- Without a place, it stays built, but it has no parent: no layout, no scene, no events.
- It ends with its last handle.
- It has a queue of its own for changes. A window runs the queues of the movables that it shows.

Hidden tabs, tearing off, going home when a window closes, and a full-screen button are then all the
same operation. Docking is an ordinary control above it.

```rust
let editor = Movable::new(&editor_view);          // nothing is built yet
ui.movable(&editor);                              // here, until another place asks

let mut windows = Windows::new();                 // all windows with the same storage
let main = windows.open(&main_view, size, scale);
let second = windows.open(&other_view, size, 2.);
windows.get(main).unwrap().frame(&mut text);
windows.close(second);                            // its movables wait without a place
```

## The dock

`dock(&state)` is a control as any other and uses only the public API. Its sources are in `src/controls/dock`.

```rust,ignore
let dock = DockState::new(DockNode::row(          // the default layout
    SplitPosition::Pixels(240.),
    DockNode::tabs(["files", "search"]),
    DockNode::tabs(["editor"]),
));
dock.add("files", DockPanel::new("Files", &files).icon(Icon::FOLDER).closable(false));
dock.add("search", DockPanel::new("Search", &search));
dock.add("editor", DockPanel::new(&title, &editor).modified(&has_changes));

ui.add(
    dock(&self.dock)
        .min_size([200., 120.])
        .empty(ui.content(|_, ui| { ui.label("Open a file"); }))
        .on_close(ui.listener(|this, name: String, cx| this.ask_to_close(&name, cx)))
        .on_commit(ui.listener(|this, layout: DockLayout, _| this.store(layout.to_string()))),
);
```

- **`DockState` is a handle that the application keeps.** It has the panels and their places. `open`, `close`,
  `move_panel`, `set_maximized`, `set_layout` and `reset` change them, also before a window shows the dock.
- **A panel has a name,** which layouts use, and a view. Title, icon, the mark for changes and what the user can do
  with it can follow values.
- **A closed panel stays built** and remembers its place. `open` shows it there again. `remove` ends it.
- **`on_close` asks.** Without it, the panel closes. With it, the application decides.
- **`.tab_menu(|name, menu| ..)`** changes the menu of a tab, and `.tab_actions(|name| ..)` adds buttons at the end of
  the strip. The texts of the dock are [standard texts](design-0.3-app.md#texts-of-rxui).
- **All that the pointer does, the keys and the menu of a tab do too.** The documentation of `dock` has the table of
  keys.

**A layout is plain data.** `DockLayout` has the main area, the windows and the closed panels. It writes itself as one
line of text and reads it again, so an application needs no `serde`:

```text
(row 240px (tabs *"files" "search") (tabs *"editor")) (window 900 500 40 60 (tabs "log")) (closed "chart")
```

- Names without a panel do no harm. The dock shows nothing for them, and keeps the place for a panel that comes later.
- Panels that a layout does not name come to their place in the default layout.
- A text that is wrong gives a `DockLayoutError`, and with `text.parse().unwrap_or_default()` all panels come to
  their default places.

**Windows.** A panel that is dropped outside of all windows gets a window of its own. The dock opens and closes these
windows. When the user closes one, its panels come home. When the dock goes, its windows go.

- **Options.** `DockPanel::window(|options| options.size([900., 500.]).saved_as("log"))` changes those of the window that
  opens for this panel. The size and the place of a stored layout count more, and those of `saved_as` most.
  `.window_title(..)` gives the window another title than the tab.
- **Commands.** A [command](design-0.3-interaction.md) that nothing in such a window handles goes to the dock in the main
  window, and to the elements around it. So a panel answers to the same shortcuts in both windows, and the menu bar shows
  the same state. While a dialog covers the dock in the main window, its commands are not reachable from the other
  windows either.

| | Drop outside | Place in a stored layout |
| --- | --- | --- |
| macOS, X11 | Opens a window at the pointer | Yes |
| Wayland | Opens a window where the desktop wants | Only the size |
| Browsers | Nothing happens, and the menu offers no window | The panels come home |

| Not chosen | Why |
| --- | --- |
| `on_change` with a new layout, and the application keeps it | Each step of a splitter would go through the application, and live panels need a home anyway |
| Panels in a `ListValue` with a function for the view | Each panel has a view of its own type |
| A layout with `serde` | A dependency for one type. 0.2 had no `serde` for docks either |
| Panels as elements of a `split_row` tree | A new split would build all splits around it again |
| Bars that push the next bar | A bar that stops at the least size is easier to foresee, and needs no order of bars |

## How the dock uses movables

**Moving inside of a window.** Each group of tabs is an element with a place and a size, and all groups are
beside each other in one container. So a new split adds one group and moves the others with a binding. No panel is
built again. A panel that keeps its size is not laid out inside. Its text is written into the scene again.

**Hidden tabs.** A panel is built when it is visible for the first time, and then stays built.

- Its bindings and parts do not run while it is hidden. Its changes wait in its queue.
- A change in it does not ask for a frame.
- The queue drops duplicates when it is full, so it is bounded by the number of followers.
- When the panel is shown, each binding with a change runs once.
- Its tasks and subscriptions go on, because it still exists.
- `DockPanel::keep_hidden(false)` ends a panel when another tab is selected, and builds it again later. This is
  a choice of the dock and not of the core.

**Dragging tabs.** A tab is dragged by its header, to another place, group or window. The payload is the name of the
panel, see [dragging with data](design-0.3-interaction.md#dragging-with-data). An application can also open a
window while it runs and show the panel there.

**Splitters.** A step changes one position. The places of all groups are calculated from the positions, and
bindings follow them. A step runs no part. It lays out what changed its size.

**Several windows.** A panel can move to a window with another scale factor. The new window writes
its scene and its text for its own scale. A part that reads `window_size` runs again. The order in
which both windows draw does not matter. When a window closes, its movables have no place. The
dock then shows them in the main window.

**Real windows.** The host keeps all its windows in one `Windows`, on macOS and Linux. So the same
`ui.movable(&panel)` moves a panel from one window of the system to another. After an event, the host
looks at all windows, so the one that lost the panel gets its frame too. A window that closes runs
`on_unmount` while the others are still there, and the application gives its panels a new place then.
In a browser, each canvas is a host of its own, so a panel stays in its canvas.

What belongs to the window of the system follows the panel:

| Part | After a move |
| --- | --- |
| Focus and text | The input keeps both. The keys still go to the window that has the focus of the system |
| Input method | It belongs to one window. Its unfinished text ends, as when a window loses the focus |
| Held keys and buttons | The elements that got the press also get the release |
| Pointer lock | It ends if an element of the panel asked for it |
| Hidden pointer | The new window hides it, and the old one shows it again |
| Fullscreen | It stays with the window |
| Video | The new window shows the last picture at once, and then the next ones |
| Assistive technology | The panel leaves one tree and enters the other |

**Handles.** `cx.window()` gives a `WindowHandle` that belongs to the place of the view, not to a
window. In a panel, it means the window that shows the panel now, so it can be kept. After a move,
`on_window` tells the panel what is different in the new window: the focus, the lock and fullscreen.
A handle of a panel without a place does nothing, and says that nothing is on.

**Dialogs and popups.** What is open in a panel moves with it. It is arranged as if it opened in
the new place, in the same order as before:

- A dialog goes to the front, with what is open in it. It is modal in the window that shows the
  panel, and the old window can be used again at once.
- A popup is above the dialog that contains it, and below each dialog that does not.
- The focus stays in the dialog, and Tab stays inside.
- When the dialog closes, the focus returns to what had it in the panel. If that stayed in the old
  window, it returns to what had the focus in the new window when the panel came.
- While a panel is hidden, its dialog blocks nothing, and Escape does not close it. It is modal
  again when the panel is shown.
- If the dialog closed while it was hidden, the focus returns when the panel is shown, unless
  something else got the focus in between.
- A panel with the focus can come into a window behind an open dialog. The dialog has the focus
  first, and gives it to the panel when it closes.

| Not chosen | Why |
| --- | --- |
| The dialog stays in the old window | Its content belongs to the panel, whose place would be empty |
| A panel with an open dialog cannot move | Closing a window has to work, and code can move panels |
| The order of opening decides over all windows | A dialog could be below the one that contains its panel |

**Held buttons and keys.** If a button is held in a panel that leaves the window, the elements in the
panel that got the press get `on_pointer_up` at once, and no click. For elements around it the press
goes on, so a dock can move a panel while it captures the pointer. The release of a raw key goes to
the elements that got its press, wherever they are.

**Canvases.** A canvas keeps its shapes. Samples that arrive while it is hidden are drawn when it is
shown, without running its function.

**Other uses.** A full-screen button shows the same movable in another place. A row of an `each`
can contain a movable, and then the content survives a move to another list. Reordering inside of
one `each` needs no movable, because rows already keep their elements.

## Results

`cargo run --release -p rxui --example docking_cost` prints these numbers. They are thousands
of instructions with a stand-in for text, and contain about 7 for the counter itself.

`Example` is the smaller dock that was an example before the control. It had no menu, no close buttons and no
roles for tabs.

| Step | Example | Control |
| --- | ---: | ---: |
| Switch between tabs, 40 labels each | 94 | 102 |
| Switch between tabs, 400 labels each | 548 | 563 |
| Move 40 labels to other tabs of the window | 294 | 289 |
| Move 40 labels to another window, both frames | 332 | 305 |
| Move 400 labels to other tabs of the window | 1149 | 1160 |
| Move 400 labels to another window, both frames | 1193 | 1194 |
| For comparison: open, draw and close a window with 400 labels | 1702 | 1767 |
| One splitter step with ten panels of 40 labels | 939 | 519 |
| Change one label in a hidden tab | 10.0 | 11.1 |
| Change one value that nothing follows | 10.1 | 11.1 |
| Change one label that is visible | 14.3 | 15.4 |

- In the moves, the panel gets another size, so its rows are laid out. With the same size, only
  what is around it is laid out.
- A splitter step at the first bar changes the size of all ten panels. That is the worst case.
- A hidden panel needs about 330 bytes for each label.
- About 0.9 of the difference in the small rows is the benchmark itself, which now uses `TestUi`.
- A dock with ten empty panels in three groups takes 110 KB and 960 thousand instructions to create.
- The memory in use is the same after one round of moves and after 2000.

The tests in `src/tests/dock.rs` of `rxui` use the dock as a user does. Those in
`src/tests/docking.rs` of `rxui-core` move each kind of state inside of a window and between windows, with the old window or the new one drawing first. They also move it during a composition of an
input method. Random moves compare each screen with a full write, and then count elements, spaces,
ranges and movables.

## What the core has to know

- **The storage of elements belongs to the engine and not to a window.** Here,
  `Windows::get` lends it to one window at a time. The window that had it last keeps it until another
  one needs it. The real core should have it in one place from the start.
- The roots of a window are `tree.root` and `tree.layer`. They are not the elements 0 and 1.
- An element that is live can be in another window or in none. `is_here` asks for this window.
- A follower names a queue and not a window. The queue belongs to a window or to a movable.
- What a window keeps for each element has to be given back in `leave_window` and made in
  `enter_window`. This holds for spaces and references. Nodes of accessibility follow the
  changes that the two note.
- Derived values run even if only hidden panels read them, and they ask for a frame. That a popup
  or a dialog is open is such a value.
- `Popup::before` and the list of popups can name elements of other windows. `has_popup` and
  `is_here` ask for this one. A new kind of element in the layer has to be in `Tree::around`.
- Bindings, parts, conditions and what a popup shows wait while their panel is hidden. Handlers of
  `cx.on_change` and `cx.sender` belong to the entity and never wait.

## Limits

- The input method starts anew after a move, so the user writes an unfinished word again.
- A panel that is hidden while it has the focus hears `on_focus(false)` only when something else
  gets the focus.
- A panel moves only between the windows of one `Windows`. An application has one, but each `Embedded` and each
  canvas in a browser has its own. There the content starts anew.
- A handle that is kept inside of its own view keeps the content alive for ever.
- An application has to store the text of a layout itself. The system does not tell when a window moves, so
  `on_commit` does not run then. Read `DockState::layout` at the end too.
- `on_key` and `on_shortcut` of the main window do not get the keys of the other windows of the dock. Commands do.
- All tabs of a group cannot be dragged at once.
- The menu of a tab that opens with a key is at the start of the strip, because a control cannot ask for the place
  of another element.
- Nobody has tried the dock with real windows and a real pointer. The example `hands` has a step for it.
