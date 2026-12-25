# RXUI 0.3 docking

Part of the [0.3 design](design-0.3.md). Status: built in `crates/rxui-slice`. The dock is an example and no
ready-made control yet.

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

## How a dock uses it

The dock is in `examples/shared/dock.rs`. It uses only public items of the crate.

**Moving inside of a window.** The layout is a value. The splits and tabs are a part that follows
the shape of the layout, without positions and visible tabs. Another tab, split or order runs this
part, which asks for the same movables. No panel is built again. A panel that keeps its size is not
laid out inside. Its text is written into the scene again.

**Hidden tabs.** A panel is built when it is visible for the first time, and then stays built.

- Its bindings and parts do not run while it is hidden. Its changes wait in its queue.
- A change in it does not ask for a frame.
- The queue drops duplicates when it is full, so it is bounded by the number of followers.
- When the panel is shown, each binding with a change runs once.
- Its tasks and subscriptions go on, because it still exists.
- `keep_hidden: false` ends a panel when another tab is selected, and builds it again later. This is
  a choice of the dock and not of the core.

**Dragging tabs.** A tab is dragged by its header, to another place, group or window. The payload is the name of the
panel, see [dragging with data](design-0.3-interaction.md#dragging-with-data). An application can also open a
window while it runs and show the panel there.

**Splitters.** The position of a split is a binding for the width of its first side. A step runs no
part. It lays out what changed its size.

**Several windows.** A panel can move to a window with another scale factor. The new window writes
its scene and its text for its own scale. A part that reads `window_size` runs again. The order in
which both windows draw does not matter. When a window closes, its movables have no place. The
application then shows them elsewhere, as `Dock::send_home` does.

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

**Stored layouts.** `Layout` is plain data with the names of panels. `Dock::set_layout` leaves out
names that do not exist, ends splits with an empty side, and removes the panels from other areas.


**Other uses.** A full-screen button shows the same movable in another place. A row of an `each`
can contain a movable, and then the content survives a move to another list. Reordering inside of
one `each` needs no movable, because rows already keep their elements.

## Results

`cargo run --release -p rxui-slice --example docking_cost` prints these numbers. They are thousands
of instructions with a stand-in for text, and contain 6.5 for the counter itself.

| Step | Instructions |
| --- | --- |
| Switch between tabs, 40 labels each | 89 |
| Switch between tabs, 400 labels each | 528 |
| Move 40 labels to other tabs of the window | 251 |
| Move 400 labels to other tabs of the window | 1111 |
| Move 400 labels to another window, both frames | 1149 |
| For comparison: open, draw and close a window with 400 labels | 2025 |
| One splitter step with ten panels of 40 labels | 949 |
| Change one label in a hidden tab | 10.2 |
| Change one value that nothing follows | 10.3 |
| Change one label that is visible | 14.6 |

- In the moves, the panel gets another size, so its rows are laid out. With the same size, only
  what is around it is laid out.
- A splitter step at the first bar changes the size of all ten panels. That is the worst case.
- A hidden panel needs about 350 bytes for each label.
- The memory in use is the same after one round of moves and after 2000.

The tests in `src/tests/docking.rs` move each kind of state inside of a window and between windows,
with the old window or the new one drawing first. They also move it during a composition of an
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
- An application has to store the layout itself. The dock has no file format.
