# RXUI 0.3 design

Status: agreed and built in `crates/rxui-core` and `crates/rxui`. See
[what is open](design-0.3-open.md). For using RXUI, read the [guide](guide.md).

These parts have a page of their own. "Built" means that it works and has tests.

| Page | Content | State |
| --- | --- | --- |
| [The API](design-0.3-api.md) | All names, with a complete program. Start here | Built |
| [API decisions](design-0.3-api-changes.md) | Why the names are as they are | |
| [Reactions](design-0.3-reactions.md) | Messages from threads, `on_change`, `bind_*`, `derive`, `cx.notify()` | Built |
| [Templates](design-0.3-templates.md) | Storage of rows and the `ui!` macro | Built, without the macro |
| [Interaction](design-0.3-interaction.md) | Scrolling, long lists, tooltips, dragging, undo, tasks, commands, animation | Built |
| [Dialogs](design-0.3-dialogs.md) | Dialogs, order of keys, variants of rows, `TestUi` | Built |
| [Style](design-0.3-style.md) | Theme, density, icons, fonts, rich text, shadows | Built |
| [Application](design-0.3-app.md) | Start, windows, menus, files, embedding | Built for macOS, Linux and Windows |
| [Controls](design-0.3-controls.md) | How a control is written, and the ready-made ones | Built |
| [Accessibility](design-0.3-accessibility.md) | Roles, names and actions for screen readers | Built for macOS, Linux and Windows |
| [Canvas](design-0.3-canvas.md) | Own drawing and charts | Built |
| [Video](design-0.3-video.md) | Pictures of hardware decoders without a copy | Built |
| [Host input](design-0.3-host-input.md) | Pointer lock, raw keys, fullscreen | Built |
| [Docking](design-0.3-docking.md) | Live panels that move between windows, and the ready-made dock | Built, on macOS not tried in a visible window |
| [Images](design-0.3-images.md) | Pictures from a file or from memory, as an element and in a canvas | Built |
| [Backends](design-0.3-backends.md) | CPU, Metal and wgpu, and windows on macOS and Linux | Built |
| [Windows](design-0.3-windows.md) | Drawing, timing and system loops on Microsoft Windows, and the menu bar in the window | Experimental. Windows CI and Wine tests |
| [Web](design-0.3-web.md) | Browsers | Built. Not tried with a real screen reader |
| [Migration](design-0.3-migration.md) | Counts and reasons behind [From 0.2 to 0.3](migrating-to-0.3.md) | |
| [Tools](design-0.3-tools.md) | Hot reload, inspecting, profiling | Built, without the pages for the scene and memory, and without traces |
| [Other languages](design-0.3-bindings.md) | C++ and Python | Tried |
| [What is open](design-0.3-open.md) | What 0.2 had and 0.3 does not have yet | |

RXUI 0.3 replaces the parts below the view API: change tracking, layout, text layout, painting
and the GPU layer. It also changes the API: values that elements follow, an own type for each
element, and shorter listeners. Views, entities, input and accessibility keep their model.

## Goal

The work of a frame depends on what changed, not on the size of the window.

In 0.2, one changed label among 25,600 costs 33 times as much as one among 400. The targets
below are millions of CPU instructions per frame, offscreen on an M5 Max, and one of memory.
Metal alone needs about 0.27 for a frame.

| Test | 0.2 (`31a0425`) | Target |
| --- | ---: | ---: |
| One of 400 labels changes | 1.5 | 0.5 |
| One of 25,600 labels changes | 49.6 | 0.6 |
| All 400 labels change | 9.6 | 3 |
| One of 400 labels changes its size | 1.8 | 0.6 |
| A video frame below a HUD that did not change, without the upload | 2.5 | 0.6 |
| Heap per row of two labels and a button, not in view, without its data | 22 KB | 0.5 KB |

The targets for changes are for the whole frame.

RXUI 0.3 needs this for a frame without a window, from the changed value to the end of the work:

| Test | Target | CPU | Metal | wgpu |
| --- | ---: | ---: | ---: | ---: |
| One of 400 labels changes | 0.5 | 0.06 | 0.31 | 0.68 |
| One of 25,600 labels changes | 0.6 | 0.42 | 0.31 | 0.63 |
| All 400 labels change | 3 | 4.46 | 1.90 | 2.27 |
| One of 400 labels changes its size | 0.6 | 0.18 | 0.37 | 0.73 |
| A video frame below a HUD that did not change, without the upload | 0.6 | 0.03 | 0.32 | 0.49 |

Metal meets all targets. The CPU does not when all labels change. wgpu itself needs more than the targets for one
label on macOS. On Linux it meets them, see [backends](design-0.3-backends.md).

| Other tests | CPU | Metal | wgpu |
| --- | ---: | ---: | ---: |
| One of 25,600 labels changes its size | 0.18 | 0.36 | 0.69 |
| One key in a text input | 0.08 | 0.33 | 0.66 |
| One arrow key in an open combobox | 0.13 | 0.33 | 0.67 |
| One key in the filter of 10,000 rows | 2.82 | 2.21 | 2.53 |
| Insert or remove a row in an `each` with 10,000 rows | 3.90 | 4.20 | 4.45 |
| A list scrolls by 8 pixels | 3.16 | 0.35 | 0.70 |
| One number in the dashboard | 0.06 | 0.33 | 0.64 |
| Creating the dashboard again | 3.11 | 3.36 | 3.88 |

The core alone, with a stand-in for text and without a backend, in thousands of instructions:

| | 400 labels | 25,600 labels |
| --- | ---: | ---: |
| Create | 1,681 | 86,640 |
| One label changes | 9.9 | 10.6 |
| One label changes its size | 25.6 | 25.7 |
| All labels change | 694 | 55,780 |
| All labels change their size | 1,160 | 50,052 |

A row needs 454 bytes of heap with 25,600 rows, and 466 with 6,400. Creating 6,400 rows costs 27 million.
The dashboard takes one GPU draw when it is drawn completely. The tools `whole_frame`, `core_cost` and
`control_cost` print these numbers, and [Measuring](#measuring) says how to compare them. Times and memory of
whole windows are in [frames in 0.3](performance/frames-0.3.md).

Other goals:

- An application that needs no custom wgpu drawing does not contain wgpu on macOS.
- Drawing the gallery and the dashboard takes at most about 30 GPU draws each.
- Memory and the time to the first frame do not get worse.

Not goals: CSS compatibility, a markup language in files of its own, or our own shaper and font
rasterizer.

## Changes instead of scans

An element that changes adds itself to a queue, once. `Ui::prepare` works through the queues and
visits nothing else. There is a queue for each kind of work:

| Queue | Filled by | Work |
| --- | --- | --- |
| Parts | A change of something the part read, or `cx.notify()` | Run the part, which writes what differs |
| Values | A change of a `Value` that an element follows | Compute the property and store it |
| Layout | A different size, limit or list of children | Lay out the closest parent whose size cannot change |
| Scene | A different place or look | Write the element's part of the scene |
| Semantics | A different role, name, value or place | Update accessibility, if something uses it |

Some work still grows with the window. At 10,000 rows of `ui.each`, finding the element under the
pointer costs 0.8 million instructions after each change, because it asks all siblings. Inserting a
row costs 3.9 million, because all rows after it get a new place. `ui.list` has neither problem, because
it only has rows near the view. On the CPU, a change among 25,600 visible labels costs 0.4 million.

A clean window costs a few checks of empty queues. Debug builds can compare the result with a
full pass, as `cx.memo` does today.

## API

This chapter explains the model. [The page about the API](design-0.3-api.md) has all names and rules.

### Views are built once

A view creates its elements once. After that, values update them:

```rust,ignore
struct Panel {
    count: Value<i32>,
    open: Value<bool>,
    signals: ListValue<Signal>,
    mode: Mode,
}

impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label("Signals");
        ui.label(&self.count);
        ui.button("Increase").on_click(|this, _cx| this.count.update(|c| *c += 1));
        ui.each(&self.signals, |ui| {
            ui.row().show(|ui| {
                ui.text(|_, signal, out| out.push(&signal.name)).width(120.);
                ui.text(|_, signal, out| write!(out, "{:.1} V", signal.voltage.get())).width(80.);
            });
        });
        ui.when(|this| this.open.get(), |_, ui| { ui.label("Details"); });
        ui.part(|this, ui| { ui.label(this.mode.name()); });
    }
}
```

- **`Value<T>`** knows which properties follow it. Setting a value that is equal to the last one
  does nothing. It works for text, colors, opacity, places, sizes and the state of controls.
- **`bind_*`** computes a property with a function of the view: `bind_opacity(|this| ...)`. Each
  property that can follow a value has one. The function follows what it reads, and the element
  changes only if the result differs. It also runs after `cx.notify()`. An application that gets its whole state at
  once can keep one
  `Value<Snapshot>` and compute each property from it. All these functions then run for each
  snapshot, which suits hundreds of properties, not tens of thousands.
- **`each`** follows a `ListValue`, which records inserted, removed, moved and changed rows. Its
  closure runs once and records a [template](design-0.3-templates.md) of a row.
- **`when(|this| ..., |this, ui| ...)`** adds and removes elements for a condition.
- **`switch(&value, |this, item, ui| ...)`** does it for an `Option` or an enum, and gives the content
  to the closure. Another value makes new elements. The values themselves are
  compared, and not their hashes. `switch_by` takes a key, and keeps the elements, the focus and the caret while the
  key is the same.
- **`part`** runs a closure again and writes only what differs. Each call finds the element at its
  place, by kind and key. Plain fields, `if`, `for` and recursion work in it. Docking uses a part
  with keys, because its layout is a tree.
- **`value.derive(f)`** and `(&a, &b).derive(f)` compute a value from others, and followers of the result run only if it differs.
  **`list.derive_list(f)`** does so for rows with keys, for filtered, sorted and ranked lists.
- **`ui.each_by(&value, key, ...)`** makes rows from a `Vec` in a value, and compares all items after
  each change. `value.derive_list_by(key)` does so for `ui.list`. A long list is better a `ListValue`.
- **An input that gets a value** also writes it.
- **`Value::writer`** returns a handle for other threads. It keeps the newest value and wakes the
  window once per frame, however often the thread writes.
- **`cx.sender(|this, message, cx| ...)`** returns a handle for other threads that keeps each message.
  **`cx.on_change(&value, |this, new, cx| ...)`** runs code after a value changed, and may set values.

`Entity::new` holds state and `Drop` cleans it up. `Entity::new_with(|cx| ...)` creates a view that needs
`cx.sender` or `cx.on_change` for its fields. `on_mount` and `on_unmount` run when a view
appears in a window or leaves it. Elements have no public IDs, because one view can be in two
places. A reference to an element serves for focus, scrolling and reading its place.

### What runs again

- Bindings, conditions, parts, rows and canvases follow each `Value`, entity, theme setting and window size that they
  read.
- RXUI cannot see a change of a plain field. The code that changes it calls `cx.notify()`. Then everything runs again
  that gets the view as `this`, and only what differs changes an element.
- Three mistakes are possible: reading a plain field or a `Value` directly in `build`, which runs once, capturing it in
  a function, and forgetting `cx.notify()`. Debug builds run bindings, parts and `build` again after a change, and
  warn with file and line if the result differs.
- `ui.keep("start", || ...)` reads a value once on purpose.

A derived value that is read while it computes gives its last result. If values set each other in a circle, RXUI stops
after 100 runs and reports it. [Reactions](design-0.3-reactions.md) has the rules.

### Controls with state of their own

A combobox has an open state, a query and a highlight that the application does not care about.

- **`ui.keep(key, init)`** gives what the control keeps, usually a `Value` or a reference to an
  element. It belongs to the placement of the view. It stays when the part around the control runs
  again, and ends with this part. A control in a loop gets a key with `ui.add_keyed`.
- **`ui.control(value, |this, ui| ...)`** makes a scope in which `this` is `value`. This is a plain struct
  with the arguments and with what the control keeps. It is made again in each run, so it never
  has old arguments. The page about [controls](design-0.3-controls.md) has the rest.
- **`.on_choose(ui, |this, event, cx| ...)`** is how the application gives a control a listener. `ui` tells
  the compiler what `this` is. The method makes a `Listener` of the application's view, and the control
  can call it from its own scope. `ui.listener(...)` makes one that two places share.
- **Content** of the application inside a control, such as the rows of a popup, is a closure that
  runs with the application's view.

### Editing text

Without `on_propose`, an input writes its value. With it, an edit is a proposal:

1. The input gives the new text to the listener.
2. Directly after it, the input reads its value again, also if the value is equal to before.
3. If the result differs from the proposal, the input shows the result, keeps the caret at the
   closest place, and adds one step to undo. While an IME composes, step 2 waits for its end.

So a second key in the same frame edits the accepted text.

### One view in two places

Values and fields are shared. Focus, caret, hover, scroll offset, `ui.keep` and running transitions belong to each
place. Colors belong to the window, and sizes and fonts to the application. Handles for focus, scrolling and position
work as in
0.2: a handle means the place that the current event came from, and a task keeps a weak reference
to one place.

### Why this model

One screen was built in several ways on the same simple element tree. A row has two labels and
a button. Numbers are thousands of CPU instructions for 100 rows on an M5 Max. Layout and drawing
are not included.

| Model | Known from | One value changes | Create | Bytes per row |
| --- | --- | ---: | ---: | ---: |
| Describe and compare | React, RXUI 0.2 | 524 | 543 | 665 |
| Typed descriptions | SwiftUI, Xilem | 181 | 371 | 829 |
| Write into the tree again | Compose | 182 | 352 | 656 |
| Signals for every property | Solid, Leptos | 1.5 | 663 | 1,155 |
| Update method with stored IDs | AppKit, Qt | 2.2 | 354 | 680 |
| Built once, a closure for each row | | 1.0 | 423 | 784 |
| **Built once, rows from a template** | Svelte, Slint | 0.8 | 125 | 156 |

With 6,400 rows, one change still costs 0.8 with a template, but 78 with an update method and
12,000 with a view that runs again.

### Templates

A list records its row once, with fixed properties and with functions for those that differ. A row
then stores only the results. The [page about templates](design-0.3-templates.md) describes the
storage, how followers end with their row, and the optional `ui!` macro, which is a shorter way to
write the same calls.

A part of the gain needs no template. A formatter for numbers with few decimals took 0.4 instead
of 0.9 thousand instructions, and gave the same text as Rust's for 3 million numbers.

### Memory and disk

A window with few elements has about 2 MB of state in 0.2, and the system and driver hold the
rest of its 49 MB. Large trees are different: a row with four elements takes about 22 KB, so
6,400 rows take 150 MB. Templates, shared styles and short text inside the row reduce this.
Rows out of view keep no shaped text and no scene.

A cache of the interface on disk does not help. Creating 6,400 rows from a template took 0.26
ms, and an application starts in about 98 ms, of which 13 ms belong to RXUI. These are worth
keeping on disk:

- compiled GPU pipelines, which cost more than 100 ms at the first start;
- the list of installed fonts, if reading it is ever the slowest step.

An application that seldom changes gains more by giving memory back. After some seconds without a
frame, RXUI can release upload buffers and unused parts of the glyph texture. A hidden window can
release its scene too, because it can be written again from the elements.

### Listeners

`Ui<'_, Self>` knows the type of the view, so a listener is only a closure:

```rust,ignore
ui.button("Save").on_click(|this, cx| this.save(cx));
ui.text_input(&self.port).on_propose(|this, text, _cx| this.port.set(digits(&text)));
```

`cx.listener` is only for listeners that another view gets.

### A type for each element

`ui.label`, `ui.button` and `ui.text_input` return builders of their own types. Layout, style and pointer methods exist
for all of them, and methods of one element exist only there. So `label("x").on_propose(...)` does not compile.

The builders are thin wrappers over functions that are not generic, so each view adds little code.

## Element storage

Elements are in arrays with an index and a generation instead of a hash map of large nodes.
What layout and painting read often is in arrays of its own: parent and children, limits, size,
place, and the range in the scene. Styles, listeners and semantics are apart. Equal styles are
stored once. The arrays keep their largest size and do not shrink, so a window that had many elements keeps this
memory for the next ones.

Elements, parts and views can be nested in 256 levels. A deeper one is a panic with a clear message, because layout
and drawing recurse. Deep data is better a list of rows with an indent.

## Layout

One pass goes down with limits and comes back with sizes:

1. A parent gives each child the largest size it may have.
2. The child chooses its size within that limit.
3. The parent places the child. A place never changes a size.

Most children are laid out once. Layout stops at an element whose size cannot change or did not
change, so a new text in a label of fixed size lays out nothing else.

### Sizes

Each axis of an element has one of these sizes:

| Size | Meaning |
| --- | --- |
| None (default) | Text and buttons are as large as their content. Containers follow the rule below |
| `width(n)` | Fixed |
| `fill_width()` | All the space that is left, shared by weight with siblings that fill |
| `shrink_width()` | Like fit, but at most the space that is left; text wraps or is cut |
| `width_fraction(f)` | A part of the limit |

A container without a size of its own takes the size of its parent. Containers are `row`, `column`,
`stack`, `block`, `scroll` and `list`. These rules say where:

- In a column it takes the width, and in a row it takes the height. Along the direction it is as
  large as its content.
- In a `stack` or a `scaled` it takes both.
- A text input takes the width, but never the height. It has one line.
- A single container in a window fills the window.
- A popup is a column that fits its content. Its containers are as wide as the widest of them, so
  a popup does not become wider.
- `align` on the parent or `align_self` on the child turns this off. The child then is as large as
  its content. `align(Align::Start)` counts too.
- Rows of a `list` take the width and the height of the row.
- A `scroll` in a column is as high as its content, but at most as high as the space that is left.

If the parent fits its content itself, it asks the containers for the size of their content first
and then gives them the largest one. Those are laid out twice when they are new. A new text in a
container of a known size still lays out only the label.

Minimum and maximum sizes apply to all of them. In a row, children with fixed and fit sizes come
first, then those that shrink, then those that fill.

One case needs more than a pass. In a menu, each item fills a width that comes from the widest
item. A container that fits its content while all its children fill it first asks them for their
natural width. The answer is kept until the content changes.

If only some children fill, the others decide the size of such a container, and those that fill
take it. So a separator in a menu is as wide as the widest item, and does not make the menu wider.

### Containers

`row`, `column`, `wrap`, `stack`, `block`, `scroll`, `list`, `scaled`, popups next to an anchor, and overlays in the
window. `grid` with fixed, fit and weighted tracks is not built yet.

### What this replaces

The controls, the examples and one large dashboard application use these parts of flexbox:

| Today | Uses | In 0.3 |
| --- | ---: | --- |
| `fill_width`, `fill_height` | 786 | The same names, but siblings share the space |
| `flex_shrink(0.)` | 278 | Not needed, nothing shrinks by itself |
| `flex_shrink(1.)` | 23 | `shrink_width()` |
| `flex_grow(1.)`, `flex_basis(0.)` | 60, 33 | `fill_width()` or `fill_height()` |
| `flex_grow` with another factor | 14 | `fill` with a weight |
| `width_percent`, `height_percent` | 16 | `width_fraction`, `height_fraction` |
| Minimum and maximum sizes | 204 | The same |
| `min_width(0.)` to permit shrinking | some of these | Not needed |
| Alignment, `SPACE_BETWEEN` | about 150 | The same, with our own types. `align_baseline()` puts texts of a row on one baseline |
| Automatic margins | 15 | `spacer()`, or alignment of the child |
| `absolute` with insets | 43 | A child of `stack` with an alignment and an offset |
| `wrap` | 15 | `ui.wrap()` |

Nothing in this list needs CSS rules. Not supported: percentages of a parent that fits its
content, shrinking by factor, reversed directions, and named grid areas.

Containers stretch as in CSS (`align-items: stretch`), so most calls of `fill_width` on a container
are not needed. Text and buttons do not stretch, which differs from CSS.

The hard part of moving is `fill_width`. Today it is 100% of the parent, and in a row it can push
siblings out. In 0.3 it takes what is left, which is what these places usually want.

Taffy stays only in tests, as a second opinion for layouts that both can express.

## Text

`rxui-text` is a trimmed copy of the parts of cosmic-text that RXUI uses: shaping of lines, font fallback,
bidirectional text and line breaking. These are about 3,500 of 11,800 lines. The copy keeps the license files and
lists its changes. The editor parts are not included, because RXUI has its own. [Text](design-0.3-text.md) has the
details and the cost.

HarfRust still shapes, swash still draws glyphs, and fontdb still finds fonts.

- Words are split in only one place, and words in Latin letters come from a table.
- Shaped words are apart from lines, so a new width does not shape again.
- The system font has its optical size, so text on macOS is as wide as in native applications.
- Right-to-left lines that do not wrap keep their first number.

We maintain line breaking and fallback ourselves. The tests of cosmic-text for these parts came with the copy, and its
later fixes are worth reading at each release.

A label can have `max_lines`, and an `ellipsis` at the end, at the start or in the middle.

`App::font_file` maps a font file instead of copying it into memory.

Installed fonts are read only when a text needs them. The first `App::font` still turns them off. This is on
purpose: otherwise text without a family would have the font of the system. `App::system_fonts(true)` turns them
on again.

## Scene

The scene is what the GPU draws. It stays between frames.

- **Instances:** boxes, glyphs, lines and icons use one format and one shader. They are in
  drawing order in one buffer. Each element owns a range with some spare room.
- **Tables:** scroll offsets, clips, opacity and colors of the theme are entries that instances
  refer to by number. Scrolling writes one entry. The colors of a running animation are not entries, because the CPU
  would draw the whole window again. The element gets its new color. Clips with round corners are a table of their own, which exists only in windows that have one.
- **Entries for places** form a tree. A change updates only the entries that depend on it, from the
  outside to the inside, and a frame names the ranges that changed. An element knows if something
  inside of it can have an entry, so moving a plain row searches nothing. One changed opacity costs
  12 thousand instructions, with 100 entries and with 10,000.
- **Draw list:** one draw covers all instances until something else has to be drawn, such as an
  image, a blur, a compositing group or a custom element.
- **Corners:** the edge of a box is one pixel wide on every backend. The shader for wgpu uses
  `fwidthFine`, because `fwidth` may give four pixels one result, which makes corners paler on some GPUs. Metal
  and WebGL2 have only `fwidth`.

The CPU decides what elements are and where they are. The GPU buffers hold how they look. The CPU
does not keep a second copy of the instances and never reads them back. A scene for Metal belongs to the backend that
first drew it.

### Memory

| Hardware | Scene buffer | Changes |
| --- | --- | --- |
| Apple chips, integrated GPUs | Shared memory, buffers used in turn | Written in place, once per buffer |
| Discrete GPUs with CPU access to all their memory | GPU memory | Written directly |
| Other discrete GPUs, browsers | GPU memory | Small patches through an upload buffer |

A GPU-only buffer on an Apple chip makes the driver hold about 120 MB more, so RXUI does not use
one there.

## Live video and overlays

One kind of application shows live video on the whole screen, with a HUD above it, and reads the
mouse and keyboard with little delay. The core has these things for it:

- **Video element.** `video::stream()` makes a stream and its writer, and `ui.video(&stream)` draws the planes of a
  decoder. Another thread can give the next frame. It changes no element, layout or scene.
- **Frames without a copy.** `writer.import(...)` takes the memory of a hardware decoder, and `writer.show(&buffer,
  keep)`
  shows it. Both can fail: a `VideoError` says why, and then the application uploads the planes. The page about
  [video](design-0.3-video.md) has the systems and limits.
- **A layer of the system.** With the CPU on macOS and Wayland, the video is a surface of its own below the content.
  See [backends](design-0.3-backends.md).
- **A container that scales.** `ui.scaled([1920., 1080.])` scales its content to the window with one
  entry in the scene. Text is drawn at its final size, so a new scale also writes the glyphs, but it
  runs no view and no layout.
- **Short delay.** A new video frame is drawn at once, with all other changes that wait. A frame starts as late in a
  refresh as is safe. On macOS, it takes 28 to 29 ms from an input to the screen at 120 Hz.
- **A UI thread that never waits.** It starts a frame only when a scene buffer and a window image are free, and
  otherwise does it at the next signal.
- **Independence.** If the video stops, the rest works as before, and an idle window draws
  nothing.
- **Recovery.** After the GPU device is lost, RXUI creates a new one and writes the scene again
  from the elements. 0.2 ends the application.
- **Offscreen.** The same content, including video, can be rendered without a window for tests.

## The other parts

### A frame

1. Values, parts and `build` of new views run, then layout.
2. Content that depends on a size runs: rows of `ui.list` and `ui.sized(|size, ui| ...)`. Only this content is laid
   out again.
3. Step 2 repeats at most four times. Then the last result is drawn, and the next frame goes on from there. Debug
   builds report it. A list with measured rows can take more rounds until its rows fill the view.
4. The scene gets its changes, and the frame is drawn.

### State and order

- State belongs to the UI thread. `Value::writer` and tasks bring data from other threads.
- `set` changes the value at once. Bindings run later, once, before the next layout. So a binding
  never sees half of an update, and ten changes in one frame cost one binding.
- A frame runs messages of threads first, then derived values, then `on_change`, then parts and
  bindings. A reaction may set values. A binding must not, and debug builds report it.
- `update` always counts as a change, because it has no old value to compare with.
- Reactions, senders and tasks end with their entity. `Reaction::into_task()` and `Sender::close()` end them earlier.
- A panic in a binding keeps the old property and is reported. A panic in `build` keeps the old
  elements if there are any. A list keeps its rows if a function of the application panics while it changes them.

### Style and theme

- Styles for hover, pressed, focus and disabled are in the template. A change of state writes the
  scene and does not lay out, because these styles cannot change sizes.
- Colors of the theme are entries of a table on the GPU. A new theme writes that table.
- Sizes of the theme are names in styles. A new density or font lays out everything once, and runs no code of a view.
- The theme follows the system, unless the application chooses one. The [page about style](design-0.3-style.md) has
  the names.

### Animation

- All movement is a spring. `value.animate_to(x, spring)` moves a number that anything can follow, and
  `.transition(spring)` moves the opacity, place and colors of an element without a binding.
- An element that `when`, a part or `each` removes is gone at once. A picture of it stays until its movement ends.
- Scale is not animated. [Interaction](design-0.3-interaction.md#animation) has the costs and limits.

### Lists

- `each` creates all rows and suits up to a few hundred.
- `ui.list(&rows, height, ...)` creates only rows in and near the view, and reuses the blocks of rows that leave it. The
  height is one number, `RowHeight::by` a function of the data, or `RowHeight::measured`.
- Row heights follow the density.
- The first visible row stays at its place on the screen when rows above it change.
- `.selection(&selection)` chooses rows with the pointer and the keys. `ScrollHandle` reads and sets the offset. Scroll
  bars are above the content and take no room, unless the application wants them always visible. A gesture of the wheel
  stays in the area where it began.
- A list follows a `ListValue`, a derived list, or a `LazyList`. The last one is for rows that are not in memory, such
  as a log file or the open nodes of a tree. Its `RowSource` gives the number of rows, and a key and a row for each
  index. `update` tells that it changed.

### Input, focus and text

- Hit testing reads the arrays of places and clips. Listeners are in the template.
- Capture and bubbling, pointer capture, raw keyboard, focus scopes, and commands keep
  their behavior. Sequences of keys and files with keymaps are not built.
- The control with the focus gets a key before the elements around it. So Enter on a button presses
  the button, and not the default button of the dialog.
- The text editor, input methods and undo stay.
- `on_raw_key`, `on_raw_motion` and `on_window` give keys by place, relative motion and changes of the
  window to elements. `WindowHandle` locks the pointer, hides the cursor and sets fullscreen. It
  belongs to the place of its view, so it follows a panel to another window. Each request for the
  pointer gets one answer, `Lock(..)` or `LockRefused`. They
  replace `Application::device_event`. See [host input](design-0.3-host-input.md).

### Overlays, docking and windows

- The content of popups and dialogs is a closure that runs when they open.
- **A popup is next to the element written before it.** It needs no element around both. If it is
  the first one, the element around it counts.

  ```rust
  ui.button("File").on_click(|this, _| this.open.set(true));
  ui.popup(&self.open, |this, ui| ...).side(Side::Below);
  ```
- **`ui.dialog(&option, |this, item, ui| ...)`** is open while the value is `Some`. It keeps the focus
  inside, and `on_close_request` can refuse to close.
- **All windows share one storage of elements,** which belongs to the engine and not to a window. A
  `Movable` is a part of it with a handle. `ui.movable(&editor)` shows it, in any window. Focus, caret,
  scroll offsets and open dialogs move with it, and a hidden one runs nothing. The ready-made
  [dock](design-0.3-docking.md) uses this. In a browser, each canvas is an engine of its own.

### Custom elements

- `ui.canvas(|this, c| ...)` draws lines, arcs, polygons, text and series of samples, on each
  backend. It follows what it reads and never lays out. The points are instances of the scene.
- A `Series` takes new samples at the end, and its scale is separate, so a sample writes only itself.
  On the GPU, a chart can scroll for the price of a sample. The CPU has to draw it again: 0.25 ms
  for four lines with 2,000 samples each, and 0.7 ms for four charts with eight lines of 5,000
  samples, at a scale of 1. Moving the chart in steps is much cheaper.
- A program with a GPU pipeline of its own can draw into an image and show it like a video. An element that draws
  with such a pipeline is not built.

### Accessibility

- Roles and names are in the template. The tree for assistive technology is made on first use and then updated from
  its queue. Before that, no function for a name or a state runs.

### Tests

- `TestUi` has input, `settle` and pictures. It finds elements by text, role or key, and also
  gives the counts of a frame. It can open several windows, shows what the application asked the
  system for, and returns the warnings of debug builds.

### Crates

| Crate | Content |
| --- | --- |
| `rxui` | The ready-made controls, docking, and the public API. Applications depend on this one only |
| `rxui-core` | Everything below the controls: state, elements, layout, text, scene, backends, windows |
| `rxui-text` | The trimmed text layout, see [Text](design-0.3-text.md) |
| `rxui-macros` | `ui!`, later and only with the `macros` feature |
| `rxui-cli`, `draglet` | As today |

A split has to make compiling shorter after a change, and must not cost more than 1% in `core_cost`. It also must not
need a large interface that only the two crates use. Each boundary was built and measured:

| Boundary | Interface for it | Gain | Made |
| --- | --- | --- | --- |
| Controls on top of the rest | None. The controls use only the public API | See below | Yes |
| Scene and backends below the rest | 13 methods and fields | 0.13 of 1.63 s after a change in the core, nothing after a change in a control | No, because 400 changed labels cost 1.9% more |
| Windows on top of the rest | More than 70 functions, types, methods and fields | Nothing after a change in the core or in a control | No |

Seconds of a build after a change in one control, on an M5 Max:

| | One crate | Two crates |
| --- | ---: | ---: |
| `cargo check` | 0.72 | 0.37 |
| The library, debug | 1.2 | 0.55 |
| A program, debug | 1.6 | 1.1 |
| A program, release | 8.4 | 2.5 |
| The tests of the controls | 2.5 | 1.1 |

A change in the core takes as long as before. State and layout are tested without a GPU in any case, because the tests
use a stand-in for text and need no backend. Without features, `rxui-core` contains neither wgpu nor windows.

## Backends

A backend creates buffers and textures, applies changes, draws the list and presents. It knows
nothing about elements.

| Platform | Backend | Reason |
| --- | --- | --- |
| macOS 14 or newer | The CPU, or Metal | The CPU needs much less memory. Metal is better for large windows that change completely, and keeps wgpu out of the program |
| Linux | The CPU, or wgpu | The CPU needs much less memory and starts faster. wgpu is better for large windows that change completely |
| Windows | The CPU, or wgpu with Direct3D 12 | The same reasons. GDI shows the pictures of the CPU, see [Windows](design-0.3-windows.md) |
| Browsers | The CPU, or WebGPU, or WebGL2 | The CPU has the smallest download |
| Windows | wgpu | One implementation without unsafe code. Nothing is tried there |

`App::rendering` takes `Rendering::Auto`, `Cpu` or `Gpu`. `Auto` is the CPU. `Gpu` is for windows where much changes all
the time, such as live charts on a sixth of a large window. The choice belongs to the application and not to a window,
because the driver keeps its memory once for the whole process. Without a usable GPU, RXUI draws with the CPU.

[Backends](design-0.3-backends.md) has the rule for this choice, the measurements, and how windows get their pictures.

## Other languages

C++ and Python come after the Rust API works, as experimental packages. 0.3 only has to make them possible. Trials of
both drew the same screen as Rust with the same pixels. [The page about them](design-0.3-bindings.md) says what they
need from the core.

## Measuring

The tool `core_cost` counts instructions. Compare two versions with one codegen unit, with
`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`. Otherwise the compiler splits the crate in another way after
any change, which alone moves the numbers by 2 to 5%.

## What two applications showed

Two real screens were built again with 0.3, outside of this repository: a page of a dashboard
with a live list, edits and a chart, and a HUD over live video with an editor for its layout.

The model holds. Views are built once, and values update them. No code needed `cx.notify()`, and the
compiler never rejected a borrow. An ordinary message with new values for the HUD runs 83 bindings
and no part. A new window size runs neither. All that was missing then is built now.

## Order of work

1. **Slice.** Done. It is a crate that is not published.
2. **Controls.** Done. They use only the public API.
3. **Decision** of the owner to replace the core of `rxui`. Done.
4. **Core.** Done. Its parts are the [crates](#crates). What 0.2 had and 0.3 lacks is in
   [what is open](design-0.3-open.md).
5. **Text.** Done. The trimmed copy replaced cosmic-text.
6. **Examples, documents, inspector and hot reload.** Done.
7. **Migration guide**, tried on two real applications, and the release. See [migration](design-0.3-migration.md).
8. **C++ and Python** packages, marked experimental, in a later 0.3 release.

`main` stays at 0.2 and gets fixes until step 6 is done. `develop` takes them over regularly.

## Risks

| Risk | What we do |
| --- | --- |
| Overlapping content splits the scene into many draws | The dashboard takes one draw. Count those of the gallery when it moves |
| Two versions for a long time | Each step has to be usable |
| Different pixels per backend | The wgpu backend is the reference |
| `build` reads a plain field, or `cx.notify()` is missing | Debug builds compare and warn |

## Decided on 2026-12-25

- `ui!` comes after 0.3.0, and so do the inspector pages for the scene and memory. Hot reload, the inspector and the
  `rxui` command are part of 0.3.0.
- Code that changes a plain field calls `cx.notify()`, and debug builds warn if it is missing.
- `margin` stays.
- macOS 14 is the minimum, and a newer one is acceptable too.
- System layers for panels, which scroll without drawing, come after 0.3.0.
