# Accessibility in RXUI 0.3

Status: proposal, before the prototype in `crates/rxui-slice`.

This page completes two sentences of the [design](design-0.3.md): roles and names are in the
template, and the tree for assistive technology is made on first use and then updated from its queue.

## Goals

- An application without assistive technology pays nothing: no work in a frame, and no memory per row.
- With assistive technology, the work depends on what changed. No update walks through the tree.
- A screen reader can use a list of 10,000 rows of which 30 exist.
- An application writes only what RXUI cannot know.

## What stays from 0.2

- [AccessKit](https://accesskit.dev) translates one tree for macOS, Windows and Linux.
- The names of the builders, such as `accessibility_label`, so that applications can move.
- Text of inputs as text runs with grapheme boundaries. A changed text gets a new run ID, so an old
  request for a selection cannot hit a new text.
- Places relative to the parent. A moved container is one changed node.
- An element that is hidden from assistive technology still works for everybody else.

## What the new storage changes

| 0.2 | 0.3 |
| --- | --- |
| Each update walks through all elements and compares a version of each | A queue of elements that changed |
| A table from element IDs to node IDs, with a counter | The index and the birth number of an element are its node ID |
| A property of an element is stored whether somebody reads it or not | A function in the template, which runs only while assistive technology is active |
| Every element is a node | Decoration is not: a block without children, name, role or listener |
| Fields need a name from the application | The label before the field is its name |
| A row that leaves the view is gone, with the focus in it | The row stays while the focus or assistive technology is on it |

## Where the properties live

An element has an optional record for accessibility. It is in the template of a row, or next to the
listeners of an element that is not in a row. It contains the role, fixed texts, relations and
functions. Functions are for what changes, such as whether a row is selected.

These functions do not run when the element is created. The first tree runs them, and they then follow
what they read, like a binding. A change puts the element into the queue. After assistive technology
goes away, they follow nothing.

- **Rejected: results in the block of the row,** as the design said. Each row would pay for them, and
  each change would compute them although nobody reads them.
- **Rejected: one function that describes the whole view.** It would have to find the elements again,
  and a changed label would run it completely.

### What is derived

| Element | Role | Name and state |
| --- | --- | --- |
| `label` | Label | Its text |
| `button` | Button | Its text, and whether it is disabled |
| Container with `on_click` | Button if it can have the focus, otherwise a group that can be pressed | The labels inside |
| `text_input` | Text input | The label before it, or before the container that it is the first in. Text, caret, selection and placeholder |
| `scroll` | Scroll area | Offset and range |
| `list` | List, or list box if its rows have a selected state | Number of all rows |
| Row of a `list` | List item, or option | The labels inside, and its position |
| `popup` | Group | The name of its anchor. The anchor says that it has a popup and whether it is open |

The application writes the rest: names of fields and icons without a label, roles of its own controls,
and their state.

```rust,ignore
ui.row()
    .accessibility_role(Role::CheckBox)
    .accessibility_checked(&self.wrap)
    .focusable(true)
    .on_click(|this, _| this.wrap.update(|w| *w = !*w))
    .show(|ui| { ui.label("Wrap lines"); });
ui.list(&self.rows, 24., |ui| {
    ui.row()
        .bind_accessibility_selected(|this, row| this.selection.is_selected(row))
        .show(|ui| { ui.text(|_, row, out| out.push(&row.name)); });
});
```

## Identity

A node ID is the birth number of an element with its index. Birth numbers are never used twice, and an
element gets a new one when its block is used for another row. So an ID never means two things, and
RXUI finds the element of a request without a table. A request for an element that is gone does
nothing.

Some nodes are not elements. The content of a scroll area is a node of its own, so that scrolling
changes one place and not that of each row. Their IDs have another mark in the highest bits.

- **Rejected: IDs from the row and its place in the template.** They would survive the reuse of a
  block. But then something else has to remember a row without elements, with a text that nobody
  updates. Keeping the row itself is simpler, see [Lists](#lists).

## Updates

These changes put an element into the queue:

| Change | Nodes in the update |
| --- | --- |
| Text of a label or button | 1 |
| Text of an input | 2: the input and its text run |
| Caret or selection | 1. The blinking caret is no change |
| Focus | None. The update names the new focus |
| Place or size | 1 for each element that moved in its parent |
| Scrolling | 2: the offset, and the place of the content |
| A row appears or leaves | The content of the list, and the nodes of new rows |
| Something a function read | 1 |

A node in the queue is described again and compared with the last one. Only a difference is sent. So a
change that has no meaning, such as a color, costs a comparison and only while accessibility is on.

The host takes the update after the frame is on its way. So it does not delay the frame.

Relations are resolved last, because both ends have to exist. AccessKit stops the program if one end
is missing.

## Lists

A virtual list has a row for 30 of 10,000 entries. Assistive technology has four questions.

**How many rows are there, and where am I?** The list has the number of all rows, and each row has its
position.

| Platform | What it offers | Through AccessKit 0.25 |
| --- | --- | --- |
| Windows | `SizeOfSet` and `PositionInSet` | Yes |
| Linux | The attributes `setsize` and `posinset` | Yes |
| macOS | `AXARIASetSize` and `AXARIAPosInSet`, which browsers use | No. The macOS adapter leaves both out |
| Browsers | `aria-setsize` and `aria-posinset` | The mirror of 0.2 writes them |

**How do I get to a row that does not exist?** The list creates at least four rows beyond each edge. The
filter of AccessKit shows the first row outside of the view, so a screen reader can go there. It then
asks to make that row visible, which all three platforms have an action for. The list scrolls and
creates the next rows. For larger steps, the list has actions to scroll by a page and to an offset.

Windows also has `ItemContainer` and `VirtualizedItem`, with which a program can ask for any row and
then for its creation. AccessKit does not offer them, and other platforms have nothing like it.

**What if my row leaves the view?** It stays. A list keeps the row with the keyboard focus, and the row
that assistive technology used last, wherever the list scrolls. GTK does this too: its lists track the
items with the focus and the selection. So the block is not reused, the ID stays, and the text stays
current. This is a small change in the core. It also repairs a mistake without assistive technology:
today, a field in a row loses the focus when the row scrolls away.

**What if rows are inserted above?** The IDs of the other rows stay, and only their positions change.

- **Rejected: a node for each of the 10,000 rows without elements.** The names need the bindings of
  each row, so this creates the whole list. AccessKit has no nodes that are filled later.
- **Rejected: the first and the last row as extra nodes** for commands that go to the end. The filter of
  AccessKit hides rows that are not next to a visible one.

## Popups and dialogs

A popup is after all other content in the tree. The relation from its anchor leads there.

A dialog is marked with `accessibility_role(Role::Dialog)` and `accessibility_modal(true)`. While it is
open, the content below it is marked as hidden. This changes one node when it opens and one when it
closes. 0.2 removed the content from the tree instead, and had to send all of it again.
Keeping the keyboard focus inside is a matter of the dialog, not of this part.

## Content that an element draws itself

A drawn element, such as a chart, has no children. It describes them with a function:

```rust,ignore
.accessibility_items(|this, items| {
    for (i, bar) in this.bars.get().iter().enumerate() {
        items.add(i as u32, Role::Image, bar.rect).label(&bar.name);
    }
})
.on_accessibility_press(|this, key, cx| ...)
```

The function follows what it reads. Each item has a key and becomes a node, and only items that differ
are sent.

## Text input

An input has one text run with its graphemes and, for text from left to right, the place and width of
each. The core knows these places already for the caret. Assistive technology can set the text and the
selection. An edit takes the same way as one from the keyboard, so `on_change` decides about it.

## Live regions

`accessibility_live(Live::Polite)` on a label lets a screen reader say its text when it changes. Two
changes in one frame are said once.

## Turning on and off

1. The host creates the adapter of AccessKit with the window. This is all that an application without
   assistive technology has.
2. The adapter asks for a tree. The host makes it from the elements, once and completely.
3. From then on, the queue is open, and each frame can have an update.
4. When the adapter reports the end, RXUI drops the tree and the queue.

## What the core has to do

- Note changes of texts, places, sizes, links and scroll offsets, if somebody listens. Without a
  listener, this is one test.
- Keep some rows of a list outside of the visible range.

Nothing here needs a view to be built again.
