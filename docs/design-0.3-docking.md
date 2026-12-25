# RXUI 0.3 docking

Part of the [0.3 design](design-0.3.md). Status: proposed.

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
- An input method, a running transition and a pressed button are lost or need code of their own.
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
