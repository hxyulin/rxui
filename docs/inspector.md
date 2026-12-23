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

## What it shows

**Pick element** selects the next element you click. The click does not reach the
application, and Escape cancels. The panel then shows the element's kind and key, its
size and position in logical pixels, and its chain of parents. Click a parent, or any
other element named in the panel, to select it. Padding and margin are listed as top,
right, bottom and left.

An element is named by its kind and key, such as `Button #save`. Without a key, the
caption takes its place. The value of a text input is never shown.

The window has these marks:

| Color | Mark |
| --- | --- |
| Blue | The selected element, with padding in green and margin in orange |
| Purple | The element with focus |
| Teal | The element that receives a click at the pointer |
| Red | A control that is cut off where no scrolling can reveal it |

**Cut off** lists the controls with a red mark and their hidden width and height. It is
the result of [`Ui::clipped_controls`](application.md#headless-testing).

**Layout problems** lists mistakes that hide content without an error:

- *cannot scroll*: a scroll area has nothing to scroll and reaches past an ancestor or
  the window. It has a fixed size or `flex_shrink(0.)`, or its parent grew to its
  content. See [scroll areas](layout.md#scroll-areas-and-split-panes).
- *has no width* or *has no height*: a `container_width` or `container_size` element
  has a zero size, so its content cannot be seen.

**Containers** lists the elements from `container_width` and `container_size` with
their size and how often their content was built. The most built come first.

Each list shows up to 20 entries. The number in its heading counts all of them.

## Frame times

The graph shows the last 90 frames, and the line marks one display interval. Bars
longer than four intervals are cut off. The values below the graph belong to the last
frame:

- **Evaluation**: running `View::view` and matching the result with the old elements.
- **Layout**: measuring and placing elements.
- **Preparation**: shaping text and preparing resources for the GPU.
- **Painting**: recording draw commands. GPU time is not included.
- **Views evaluated**: how many views ran in the frame.

**Dropped frames** is the total over the graph. A frame counts the display intervals
that its CPU work filled, or that passed after a frame that asked for another at once,
whichever is more. A gap of a second or longer counts as a pause. The native host uses the
refresh rate of the monitor. Other hosts use 60 Hz.

The inspector leaves out its own work and the frames that only it asked for. While it
is open, it asks for one more frame after each frame, to show the finished times. It
records times from the moment it is enabled, so opening it shows the frames before.

## Effect on the application

The inspector is a separate tree over the content. It does not change the layout of
the content, take its focus or appear in its accessibility tree. The panel takes the
pointer where it covers the content. The arrow in its header moves it to the other
side.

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
- The inspector's panel is not reachable with the keyboard or a screen reader.
- Popups of the operating system, such as native menus, are not part of the tree.
