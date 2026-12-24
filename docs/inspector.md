# Inspector

The inspector is an overlay inside a running window. It shows why something is laid
out, cut off, focused or slow. It needs the `devtools` feature, which is off by
default.

## Opening it

Add a feature to the application that turns on `rxui/devtools`, and enable the
inspector for every window:

```toml
[features]
devtools = ["rxui/devtools"]
```

```rust,ignore
let application = Application::new();
#[cfg(feature = "devtools")]
let application = application.inspector();
application.run(|cx| {
    // ...
})
```

Command+Shift+I on macOS and Ctrl+Shift+I elsewhere open and close it in the window
with focus. Try it in the gallery:

```sh
cargo run -p rxui --example gallery --features native,devtools
```

The shortcut runs the command `standard_commands::ToggleInspector`. Bind the command
in the [keymap](overlays-and-commands.md#key-bindings) to use other keys:

```rust,ignore
let keymap = keymap.bind::<ToggleInspector>(Shortcut::new(KeyboardKey::Function(12), Modifiers::default()));
```

The default keys work only while the keymap has no binding for the command. They come
last: a key listener, a control or a binding of the application that uses the same
keys wins. They do nothing while a `raw_keyboard` element has focus. Menus and
buttons can invoke the command like any other.

Custom hosts call `Ui::enable_inspector` once per placement. `UiPainter` paints the
inspector with the placement.

The [`rxui` command](devtools-cli.md) reads the same data from a shell, and drives and
measures the application.

## The panel

The panel covers one edge of the window. The buttons in its header move it to the left,
the bottom or the right, and dragging its inner edge resizes it. The content keeps its
size and stays under the panel. The panel opens again where it was closed.

**Pick element** hides the panel and selects the next element you click. The click does
not reach the application, and Escape cancels. The panel then shows the element in its
tree. Rows work the other way round: the element of the row under the pointer is
highlighted in the content, and a click selects it.

An element is named by its kind and key, such as `Button #save`. Without a key, the
caption takes its place. The value of a text input is never shown.

The panel opens with the problems, or with the elements if there are none. The element
with focus and the one that receives a click at the pointer are always at its lower
edge.

### Problems

Problems that cause others come first:

- *cannot scroll*: a scroll area has nothing to scroll and reaches past an ancestor or
  the window. It has a fixed size or `flex_shrink(0.)`, or its parent grew to its
  content. See [scroll areas](layout.md#scroll-areas-and-split-panes).
- *no width* or *no height*: a `container_width` or `container_size` element has a zero
  size, so its content cannot be seen.
- *right 11.1 px hidden* or *fully hidden*: a control is cut off where no scrolling can
  reveal it. It is the result of
  [`Ui::clipped_controls`](application.md#headless-testing).

Select a problem to see which parent cuts the element off. Click that parent to select
it. The list shows up to 200 problems, and the number in the tab counts all of them.

### Elements

The tree has every element of the window. Colored squares mark the rows with a problem,
the focus or the pointer. The selected element shows its margin, border and padding
around the size of its content, then its outer size and its position in logical pixels.

### Marks in the content

| Mark | Meaning |
| --- | --- |
| Blue outline | The selected or highlighted element, with padding in green and margin in orange |
| Purple outline | The element with focus |
| Teal corners | The element that receives a click at the pointer |
| Red tint and bar | The hidden part of a control, and the edge where it is cut off |
| Orange dashes | A scroll area that cannot scroll |
| Orange line | A container without a width or height |

Tags name up to 24 marks. An element that is out of view or under the panel has no tag,
and a tag that would cover another one is left out.

### Frames

The graph shows the last frames, up to 240, as far as they fit. The newest is at the
right. The line marks one display interval, a red cap marks dropped frames, and a
frame longer than four intervals fills the graph with its phases in proportion.

Below the graph are the phases of the slowest frame. Move the pointer over the graph to
see another frame: the graph then stands still. Click to keep that frame, and click
again to let go.

- **Evaluation**: running `View::view` and matching the result with the old elements.
- **Layout**: measuring and placing elements.
- **Preparation**: shaping text and preparing resources for the GPU.
- **Painting**: recording draw commands. GPU time is not included.

A frame counts as dropped the display intervals that its CPU work filled, or that passed
after a frame that asked for another at once, whichever is more. A gap of a second or
longer counts as a pause. The native host uses the refresh rate of the monitor. Other
hosts use 60 Hz.

**Containers and parts** lists the elements from `container_width`, `container_size` and
`cx.memo` with how often their content was built. The most built come first. Debug builds
build a [part](declarative-core.md#parts-content-that-follows-a-value) each time its view
is evaluated, so only a release build shows how often it skips one.

The inspector leaves out its own work and the frames that only it asked for. While the
graph is open, it asks for one more frame after each frame, to show the finished times.
It records times from the moment it is enabled, so opening it shows the frames before.

## Keyboard

The application keeps the keyboard until you click in the panel or press F6. The panel
has a blue edge while it has the keyboard. F6, Escape or a click in the content give it
back. F6 reaches the panel only if the application does not use it.

| Key | Action |
| --- | --- |
| Up, Down, Page Up, Page Down, Home, End | Move the selection in the list |
| Right, Left | Unfold or fold an element, or go to its first child or its parent |
| Left, Right, Home, End in the graph | Choose a frame; Escape lets go of it |
| Tab, Shift+Tab | Move between the parts of the panel |

Shortcuts with Command, Control or Alt still reach the application.

## Effect on the application

The inspector is a separate tree over the content. It does not change the layout of
the content, its focus or its accessibility tree. The panel takes the pointer where it
covers the content, and the keys while it has the keyboard.

Without the `devtools` feature, none of its code is compiled. See the
[measured cost](performance/inspector.md).

## The same data in code

`Ui::inspect` returns what the panel shows as an `Inspection`, whether the inspector is
open or not. It holds the elements with their keys, roles, names, bounds and edges, the
focus, the target at a point, the layout problems, the container builds and the frame
times. It owns its data, so it can outlive the `Ui` or move to another thread.

`TestUi::inspect` does the same in a test, without a GPU:

```rust,ignore
let inspection = test.inspect(None)?;
assert_eq!(inspection.problems, []);
```

An inspection visits every element, so collect it on request and not in every frame.
Frame times need `Ui::enable_inspector` and a host that paints, such as
`TestUi::render`. `TestUi::render` includes the overlay while it is open.

## Limits

- The browser host has no way to enable it yet.
- A screen reader cannot reach the panel.
- Popups of the operating system, such as native menus, are not part of the tree.
