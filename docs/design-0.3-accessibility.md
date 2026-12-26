# Accessibility in RXUI 0.3

Status: built and tested in `crates/rxui-slice`, with the limits [below](#limits). The code is in
`src/access.rs` and `src/access/`, and that of the host in `src/host/access.rs`. In a browser, the host
makes [elements of the page](design-0.3-web.md#accessibility) from the same tree.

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
what they read. A change puts the element into the queue. After assistive technology goes away, the
next change ends them.

They keep the rules of other [computed properties](design-0.3-reactions.md#computed-properties). A
property takes a value or a derived value, and a `bind_accessibility_` method takes a function of the
view, or of the view and the row. If a function reads other values than before, it follows the old
ones no more. If it panics, an error is logged with its place, and this property is missing until a
value changes.

The records are in a table beside the elements, so an element without one pays nothing.

- **Rejected: results in the block of the row,** as the design said. Each row would pay for them, and
  each change would compute them although nobody reads them.
- **Rejected: one function that describes the whole view.** It would have to find the elements again,
  and a changed label would run it completely.

### What is derived

| Element | Role | Name and state |
| --- | --- | --- |
| `label` | Label | Its text |
| `button` | Button | Its text, and whether it is disabled |
| Container with `on_click` | Button if it can have the focus, otherwise a group that can be pressed | The labels inside, but not those in something else that can be pressed |
| `text_input` | Text input | The label before it, or before the container that it is the first in. Without one, its placeholder. Text, caret, selection and placeholder |
| `scroll` | Scroll area | Offset and range |
| `list` | List, or list box if its rows have a selected state | Number of all rows |
| Row of a `list` | List item, or option | The labels inside, and its position |
| `popup` | Popup, which is a group on all platforms | The name of its anchor, which a list directly in it has too. The anchor says whether it is open, and can open and close it |
| `dialog` | Dialog, which is modal | Its first label |
| `canvas` with a property | Image, or canvas if it has items | What the application writes |
| `video` with a property | Video | What the application writes |
| `text_input` before a `popup` | Combobox | As a text input, and the open popup that it controls |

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

Some nodes are not elements. A scroll area has two more: one with the place of its content, and one
with the list of its children. AccessKit sends a node only as a whole. So scrolling sends one place, and
neither the places of the rows nor the list of them. The IDs of such nodes have another mark in the
highest bits.

The ID of a text comes from the text itself. An old selection cannot hit a new text, and no counter
is needed.

An index has 29 bits in an ID. A window with more than 536 million elements stops the program.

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
| Scrolling | 2: the offset, and the place of the content. When a row becomes reachable or stops being it, 1 for that row |
| A row appears or leaves | The content of the list, and the nodes of new rows |
| Something a function read | 1 |

A node in the queue is described again and compared with the last one. Only a difference is sent. So a
change that has no meaning, such as a color, costs a comparison and only while accessibility is on.

The root has the title of the window. A new title reaches it without a frame.

The host takes the update after the frame is on its way. So it does not delay the frame. A window that
nobody can see draws nothing, but a screen reader can still read it. While assistive technology is
active, the core of such a window has frames that are not drawn.

Relations are resolved last, because both ends have to exist. AccessKit stops the program if one end
is missing.

### The cost

Thousands of instructions on an M-series Mac, from the example `core_cost` with the feature
`accessibility` and one codegen unit. The counter itself takes 6.5 of each number.

| Work | Frame | Update | Nodes |
| --- | --- | --- | --- |
| Start with 400 labels | | 2322 | all |
| 1 of 400 labels changes | 9.7 | 16.6 | 1 |
| All 400 labels change | 611 | 2257 | 400 |
| Start with a list of 10,000 rows | | 806 | all |
| The list scrolls by 3 pixels | 13.8 | 42.0 | 2 |
| The list scrolls by a page | 295 | 709 | 105 |

Without assistive technology, the numbers of `core_cost` are at most 1.7 % higher than without all
this. A row still takes 454 to 466 bytes. One changed label takes 10.0 to 10.1, as before.

A check in the function that decides whether a binding still exists made some frames 6 % slower. That
function runs for each value that changed. So functions for accessibility are looked up in their table
only when one of them is in the queue.

## Lists

A virtual list has a row for 30 of 10,000 entries. Assistive technology has four questions.

**How many rows are there, and where am I?** The list has the number of all rows, and each row has its
position.

| Platform | What it offers | Through AccessKit 0.25 |
| --- | --- | --- |
| Windows | `SizeOfSet` and `PositionInSet` | Yes |
| Linux | The attributes `setsize` and `posinset` | Yes |
| macOS | `AXARIASetSize` and `AXARIAPosInSet`, which browsers use | No. The macOS adapter leaves both out |
| Browsers | `aria-setsize` and `aria-posinset` | Without AccessKit's adapters. The host writes them |

**How do I get to a row that does not exist?** While assistive technology is active, a list always has at
least one row beyond each edge. The filter of AccessKit shows the first row outside of the view, so a
screen reader can go there. It then asks to make that row visible, which all three platforms have an
action for. The list scrolls and creates the next rows. For larger steps, the list has actions to scroll
by a page and to an offset. A test walks through 10,000 rows and back in this way, with fewer than 60 rows
at any time.

AccessKit decides with each question which nodes it shows. Its adapter for Linux, however, makes an
object only for a node in an update. A row that came into reach only by scrolling was in the list of
children, but nobody could call it. So RXUI computes the same, and lets a row scroll into view
only while it can be reached. The change of that action puts the row into the update.

Windows also has `ItemContainer` and `VirtualizedItem`, with which a program can ask for any row and
then for its creation. AccessKit does not offer them, and other platforms have nothing like it.

**What if my row leaves the view?** It stays. AccessKit leaves it out of the children while it is far
away, but actions still reach it. A list keeps the row with the keyboard focus, and the row
that assistive technology used last, wherever the list scrolls. GTK does this too: its lists track the
items with the focus and the selection. So the block is not reused, the ID stays, and the text stays
current. This is a small change in the core. It also repairs a mistake without assistive technology:
today, a field in a row loses the focus when the row scrolls away.

**What if rows are inserted above?** The IDs of the other rows stay, and only their positions change.

- **Rejected: a node for each of the 10,000 rows without elements.** The names need the bindings of
  each row, so this creates the whole list. AccessKit has no nodes that are filled later.
- **Rejected: a scroll area that does not say that it clips.** Then all rows that exist are reachable. But
  a question for the node below the pointer finds invisible rows above other controls.
- **Rejected: the first and the last row as extra nodes** for commands that go to the end. The filter of
  AccessKit hides rows that are not next to a visible one.

## Popups and dialogs

A popup is after all other content in the tree. The relation from its anchor leads there. What the
application writes on the builder that `ui.popup` or `ui.dialog` returns belongs to the whole popup.

`ui.dialog` is a dialog and modal without more. While it is open, the content below it is marked as
hidden, and requests for that content do nothing. This changes one node when it opens and one when it
closes. 0.2 removed the content from the tree instead, and had to send all of it again.
A popup can also be modal with `accessibility_modal(true)`, but this does not keep the focus inside.

### The lit entry

A select keeps the focus while the arrow keys go through its popup. `accessibility_active` marks the
entry where the keyboard is, and the element with the focus names it:

```rust,ignore
ui.row()
    .accessibility_role(Role::Option)
    .bind_accessibility_active(move |this| this.lit.get() == i)
    .bind_accessibility_selected(move |this| this.chosen.get() == i)
```

Another lit entry changes only the node of the select. This works in the popup of the element, in what
it names with `accessibility_controls`, and in a list with the focus. A list without such an entry
uses its selected row.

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

The function follows what it reads, and the size of the element with `items.size()`. Each item has a key
and becomes a node, and only items that differ are sent. A canvas is described in this way too. The
places are those of the canvas without the transforms that it draws with.

## Text input

An input has one text run with its graphemes and, for text from left to right, the place and width of
each. The core knows these places already for the caret. Assistive technology can set the text and the
selection. An edit takes the same way as one from the keyboard, so `on_propose` decides about it.

## Live regions

`accessibility_live(Live::Polite)` on a label lets a screen reader say its text when it changes. Two
changes in one frame are said once. It has to be on the element with the text: the adapters say the name
of the node that changed, not of what is inside.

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

## Windows that share elements

A [panel](design-0.3-docking.md) can move between windows, or be hidden.

- An ID means one element in all windows, because birth numbers are unique in a thread. So a panel
  keeps its IDs.
- What the application wrote, and what its functions read last, belong to the element. Both tables are
  in the store that the windows share.
- The queue, the nodes, the row in use and the adapter belong to a window.
- An element that leaves notes its old parent, and one that enters notes the new one. If another window
  took it, the old window does this when it works the next time. The popups and dialogs in the panel go
  the same way.
- A panel that arrives is described completely, because it can have changed elsewhere, and what is
  around it can be disabled.
- A hidden panel has no nodes, and its functions wait like its bindings.
- A request does nothing if its element is not in this window.
- For a screen reader, the panel disappears in one window and appears in another. No platform can say
  that it moved. The focus says where it is.

## Tests of applications

`TestUi` and `Find` use the same roles, and read the one that the element really has, including one that
the application writes. With a role, a text can also be the name:

```rust,ignore
t.click((Role::Switch, "Logging"));
assert_eq!(t.find((Role::ComboBox, "Unit")).value, "V");
```

`TestElement` has the name, the description, the value, the number and the states. Reading them needs
neither the feature `accessibility` nor a tree. A row that only arranges others is a
`Role::Container`.

A test can also ask what has no name:

```rust,ignore
assert_eq!(t.unnamed(), []);
```

This finds visible elements that take clicks or the focus, lists, popups and pictures. A name without a
letter or a digit, such as "+", counts as none, because a screen reader can leave it out. So an application
names icons, signs, lists and pictures itself. Fields and popups rarely need it.

- **Rejected: a container for a field and its label.** The label before a field names it already.
- **Rejected: a warning in debug builds.** It would only come while assistive technology is active, and a
  developer rarely has that.

## macOS

The test `macos_accessibility` asks a hidden window as VoiceOver does, through the methods of
`NSAccessibility`. It compares all visible texts of `controls_window` with what it gets: the text, the
place, the order, and what is at the place. It needs `RXUI_TEST_NATIVE_WINDOW=1`, but neither VoiceOver nor
a permission, and shows nothing. With `--print`, it prints the tree.

The slice works around three things in the adapter of AccessKit:

- A heading gets the role `Heading`, which the system does not know. It is `AXHeading`. So a heading goes
  there as `DocSubtitle`, with its level as the number.
- A scroll area gets the role for unknown elements. It goes there as `Section`, which is a group.
- The first question gets an empty tree, because the real one needs the event loop. The adapter then
  replaces it, but does not tell the system that the old element is gone. The host does this now.

VoiceOver reads plain text with its own keys, Control+Option with an arrow. Tab only stops at controls. A
group or a list is one stop, and Control+Option+Shift+Down goes inside.

## Limits

- The tests read the tree with the consumer of AccessKit, on Linux through AT-SPI in a headless
  compositor, and on macOS from a hidden window. A person used VoiceOver for a short time, before the
  changes for macOS. No other screen reader was used.
- On macOS, the number and the position of rows are missing until the adapter of AccessKit passes them
  on.
- The adapters for macOS and Linux do not pass on whether something is expanded.
- After a dialog closes, the adapters say all live regions again that it hid, because
  they were not visible.
- A request to show an item of a drawn element shows the whole element.
- An item of a drawn element has no items inside.
- Marks with `Canvas::target` are not items. An application describes both.
- A new row at the start of a long `each` moves all rows after it, and each is a node in the update.
- Nothing can be announced without an element that shows it.
- Text from right to left, or with characters that the engine joins, has no places for
  its characters.
- The checks of debug builds do not look at functions for accessibility.
