# RXUI 0.3 design

Status: agreed. The slice, the first step below, is complete in `crates/rxui-slice`. The decision to
replace the core is open.

These parts have a page of their own. "Built" means that it works in the slice and has tests.

| Page | Content | State |
| --- | --- | --- |
| [Templates](design-0.3-templates.md) | Storage of rows and the `ui!` macro | Built, without the macro |
| [Reactions](design-0.3-reactions.md) | Messages from threads, `on_change`, `bind_*`, `derive` | Built |
| [Dialogs](design-0.3-dialogs.md) | Dialogs, order of keys, variants of rows, `TestUi` | Built |
| [Canvas](design-0.3-canvas.md) | Own drawing and charts | Built |
| [Video](design-0.3-video.md) | Pictures of hardware decoders without a copy | Built |
| [Host input](design-0.3-host-input.md) | Pointer lock, raw keys, fullscreen | Built |
| [Docking](design-0.3-docking.md) | Live panels that move between windows | Built, on macOS not tried in a visible window |
| [Web](design-0.3-web.md) | Browsers | Built |
| [Controls](design-0.3-controls.md) and [interaction](design-0.3-interaction.md) | Ready-made controls, focus, tasks | Three controls tried |
| [Application](design-0.3-app.md) | Start, windows, menus, embedding | Designed |
| [Style](design-0.3-style.md) | Theme, density, icons, rich text | Designed |
| [Migration](design-0.3-migration.md) | Moving an application from 0.2 | Designed |
| [Tools](design-0.3-tools.md) | Hot reload, inspecting, profiling | Designed |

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

The complete slice measured these frames without a window, from the changed value to the end of the
work, with the example `whole_frame`:

| Test | Target | CPU | Metal | wgpu |
| --- | ---: | ---: | ---: | ---: |
| One of 400 labels changes | 0.5 | 0.06 | 0.32 | 0.80 |
| One of 25,600 labels changes | 0.6 | 0.47 | 0.32 | 0.80 |
| All 400 labels change | 3 | 6.48 | 2.09 | 2.62 |
| One of 400 labels changes its size | 0.6 | 0.23 | 0.37 | 0.86 |
| A video frame below a HUD that did not change, without the upload | 0.6 | 0.03 | 0.32 | 0.49 |

Metal meets all targets. The CPU does not when all labels change. wgpu itself needs more than the
targets for one label on macOS.

A row needs 454 bytes of heap with 25,600 rows, and 466 with 6,400. The process needs about
150 MB less with Metal than with wgpu. One of 25,600 labels that changes its size costs 0.37.
Its row keeps its size, so the column does not add up all rows again.

Controls and a dashboard, measured the same way:

| Test | Metal | wgpu |
| --- | ---: | ---: |
| One key in a text input | 0.32 | 0.81 |
| One arrow key in an open combobox | 0.33 | 0.85 |
| One key in the filter of 10,000 rows | 2.33 | 3.08 |
| Insert or remove a row in an `each` with 10,000 rows | 5.53 | 5.70 |
| One number in the dashboard | 0.31 | 0.80 |
| Creating the dashboard again | 3.11 | 3.69 |

The dashboard takes one GPU draw when it is drawn completely.

On Linux, wgpu meets the same targets, see [Backends](#backends). Frames in windows there are in
[Windows on Linux](#windows-on-linux). Images and Windows are not measured yet.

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
row costs 6.8 million, because all rows after it get a new place. `ui.list` has neither problem, because
it only has rows near the view. On the CPU, a change among 25,600 visible labels costs 0.4 million.

A clean window costs a few checks of empty queues. Debug builds can compare the result with a
full pass, as `cx.memo` does today.

## API

Everything in this chapter is built in the slice. Names can still change.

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
  changes only if the result differs. An application that gets its whole state at once can keep one
  `Value<Snapshot>` and compute each property from it. All these functions then run for each
  snapshot, which suits hundreds of properties, not tens of thousands.
- **`each`** follows a `ListValue`, which records inserted, removed, moved and changed rows. Its
  closure runs once and records a [template](design-0.3-templates.md) of a row.
- **`when(|this| ..., |this, ui| ...)`** adds and removes elements for a condition.
- **`switch(&value, |this, item, ui| ...)`** does it for an `Option` or an enum, and gives the content
  to the closure. Another value makes new elements. `switch_by` takes a key, and keeps the elements,
  the focus and the caret while the key is the same.
- **`part`** runs a closure again and writes only what differs. Each call finds the element at its
  place, by kind and key. Plain fields, `if`, `for` and recursion work in it. Docking uses a part
  with keys, because its layout is a tree.
- **`value.derive(f)`** and `(&a, &b).derive(f)` compute a value from others, and followers of the result run only if it differs.
  **`derive_list`** does so for rows with keys, for filtered, sorted and ranked lists.
- **`ui.each_by(&value, key, ...)`** makes rows from a `Vec` in a value, and compares all items after
  each change. `derive_rows` does so for `ui.list`. A long list is better a `ListValue`.
- **An input that gets a value** also writes it.
- **`Value::writer`** returns a handle for other threads. It keeps the newest value and wakes the
  window once per frame, however often the thread writes.
- **`cx.sender(|this, message, cx| ...)`** returns a handle for other threads that keeps each message.
  **`cx.on_change(&value, |this, new, cx| ...)`** runs code after a value changed, and may set values.

`cx.new` creates state and `Drop` cleans it up. `Entity::build(|cx| ...)` creates a view that needs
`cx.sender` or `cx.on_change` for its fields. `on_mount` and `on_unmount` run when a view
appears in a window or leaves it. Elements have no public IDs, because one view can be in two
places. A reference to an element serves for focus, scrolling and reading its place.

### What runs again

- A `part` follows each `Value`, entity, theme setting and window size that it reads.
- RXUI cannot see a change of a plain field. The code that changes it calls `cx.notify()`, and then
  the parts of that view run. A listener that only sets values causes no part to run.
- Two mistakes are possible: reading a plain field outside a part, and forgetting `cx.notify()`.
  Debug builds run bindings, parts and `build` again after a change, and warn with file and line if
  the result differs.
- A `Value` that only `build` reads would never update. Debug builds name the element, if the screen
  would differ. `ui.keep("start", || ...)` reads a value once on purpose.

### Controls with state of their own

A combobox has an open state, a query and a highlight that the application does not care about.

- **`ui.keep(key, init)`** gives what the control keeps, usually a `Value` or a reference to an
  element. It belongs to the placement of the view. It stays when the part around the control runs
  again, and ends with this part. A control gets the key from its caller.
- **`ui.control(value, |ui| ...)`** makes a scope in which `this` is `value`. This is a plain struct
  with the arguments and with what the control keeps. It is made again in each run, so it never
  has old arguments. A control is a function that uses it.
- **`ui.handler(|this, event, cx| ...)`** makes a listener of the application's view. The control can
  call it from its own scope, such as `on_choose`.
- **Content** of the application inside a control, such as the rows of a popup, is a closure that
  runs with the application's view.

### Editing text

Without `on_change`, an input writes its value. With `on_change`, an edit is a proposal:

1. The input gives the new text to the listener.
2. Directly after it, the input reads its value again, also if the value is equal to before.
3. If the result differs from the proposal, the input shows the result, keeps the caret at the
   closest place, and adds one step to undo. While an IME composes, step 2 waits for its end.

So a second key in the same frame edits the accepted text.

### One view in two places

Values and fields are shared. Focus, caret, hover, scroll offset, theme, density, `ui.keep` and
running transitions belong to each place. Handles for focus, scrolling and position work as in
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
ui.text_input(&self.port).on_change(|this, e, _cx| this.port.set(digits(&e.value)));
```

`cx.listener` goes away for these. Today 74 of 187 listeners in the examples ignore the event,
and the others have to write its type, because Rust cannot infer it through `cx.listener`.

### A type for each element

`ui.label`, `ui.button` and `ui.text_input` return builders of their own types. Layout, style
and pointer methods are in shared traits in the prelude. Methods of one element exist only
there. Today all 175 or so methods are on `Element`, and `label("x").on_change(...)` compiles
and panics when it runs.

The builders are thin wrappers over functions that are not generic, so each view adds little code.

## Element storage

Elements are in arrays with an index and a generation instead of a hash map of large nodes.
What layout and painting read often is in arrays of its own: parent and children, limits, size,
place, and the range in the scene. Styles, listeners and semantics are apart. Equal styles are
stored once.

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
| `shrink()` | Like fit, but at most the space that is left; text wraps or is cut |
| `width_fraction(f)` | A part of the limit |

A container without a size of its own takes the size of its parent. Containers are `row`, `column`,
`stack`, `block`, `scroll` and `list`. These rules say where:

- In a column it takes the width, and in a row it takes the height. Along the direction it is as
  large as its content.
- In a `stack` or a `fit` it takes both.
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

`row`, `column`, `stack`, `wrap`, `grid` with fixed, fit and weighted tracks, `scroll`, and
overlays that are placed next to an anchor. Custom elements take part through the same interface:
limits in, size out.

### What this replaces

The controls, the examples and one large dashboard application use these parts of flexbox:

| Today | Uses | In 0.3 |
| --- | ---: | --- |
| `fill_width`, `fill_height` | 786 | The same names, but siblings share the space |
| `flex_shrink(0.)` | 278 | Not needed, nothing shrinks by itself |
| `flex_shrink(1.)` | 23 | `shrink()` |
| `flex_grow(1.)`, `flex_basis(0.)` | 60, 33 | `fill_width()` or `fill_height()` |
| `flex_grow` with another factor | 14 | `fill` with a weight |
| `width_percent`, `height_percent` | 16 | `width_fraction`, `height_fraction` |
| Minimum and maximum sizes | 204 | The same |
| `min_width(0.)` to permit shrinking | some of these | Not needed |
| Alignment, `SPACE_BETWEEN`, baselines | about 150 | The same, with our own types |
| Automatic margins | 15 | `spacer()`, or alignment of the child |
| `absolute` with insets | 43 | A child of `stack` with an alignment and an offset |
| `wrap` | 15 | A container |

Nothing in this list needs CSS rules. Not supported: percentages of a parent that fits its
content, shrinking by factor, reversed directions, and named grid areas.

Containers stretch as in CSS (`align-items: stretch`), so most calls of `fill_width` on a container
are not needed. Text and buttons do not stretch, which differs from CSS.

The hard part of moving is `fill_width`. Today it is 100% of the parent, and in a row it can push
siblings out. In 0.3 it takes what is left, which is what these places usually want.

Taffy stays only in tests, as a second opinion for layouts that both can express.

## Text

RXUI contains a trimmed copy of the parts of cosmic-text it uses: shaping of lines, font
fallback, bidirectional text and line breaking. These are about 4,900 of 11,800 lines. The copy
keeps the license notices and lists its changes. The editor parts are not included, because
RXUI has its own.

HarfRust still shapes, swash still draws glyphs, and fontdb still finds fonts.

The copy allows us to:

- join it with the table for short text, so words are split in only one place;
- keep shaped words apart from lines, so a new width does not shape again;
- set the optical size of fonts, which makes text on macOS as wide as in native applications;
- fix the lost first number in right-to-left lines that do not wrap;
- write glyph positions directly into the scene.

We then maintain line breaking and fallback ourselves. The tests of cosmic-text for these parts
come with the copy, and its later fixes are worth reading at each release.

## Scene

The scene is what the GPU draws. It stays between frames.

- **Instances:** boxes, glyphs, lines and icons use one format and one shader. They are in
  drawing order in one buffer. Each element owns a range with some spare room.
- **Tables:** scroll offsets, clips, opacity and colors of the theme are entries that instances
  refer to by number. Scrolling writes one entry.
- **Entries for places** form a tree. A change updates only the entries that depend on it, from the
  outside to the inside, and a frame names the ranges that changed. An element knows if something
  inside of it can have an entry, so moving a plain row searches nothing. One changed opacity costs
  12 thousand instructions, with 100 entries and with 10,000.
- **Draw list:** one draw covers all instances until something else has to be drawn, such as an
  image, a blur, a compositing group or a custom element.

The CPU decides what elements are and where they are. The GPU buffers hold how they look. The CPU
does not keep a second copy of the instances and never reads them back.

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
mouse and keyboard with little delay. It needs these things from the core:

- **Video element.** `let (stream, writer) = host.video()` makes a stream, and `ui.video(&stream)` draws the brightness and color planes of a decoder
  directly. Today such an application needs its own wgpu pipeline and an extra pass per frame.
  Another thread can give the next frame. It changes no element, layout or scene: RXUI uploads
  the planes and draws the same list again. With the CPU on macOS and Wayland, the window system
  shows the picture, and a window can show one video. The log says so for a second one.
- **A layer of the system.** Without the GPU, the video is a surface of its own below the content, on
  macOS and on Wayland. See [Windows on Linux](#windows-on-linux).
- **Frames without a copy.** `writer.import(...)` takes the memory of a hardware decoder, and
  `writer.show(&buffer, keep)` shows it. This works with the CPU, Metal and wgpu on macOS and Linux.
  A `Refusal` says why a buffer cannot be shown, and then the application uploads the planes. See
  [video](design-0.3-video.md).
- **A container that scales.** `ui.fit([1920., 1080.])` scales its content to the window with one
  entry in the scene. Text is drawn at its final size, so a new scale also writes the glyphs, but it
  runs no view and no layout. Today each size and font size is
  multiplied by hand, and a new window size evaluates and lays out everything.
- **Short delay.** A new video frame is drawn at once, with all other changes that wait. On macOS,
  the display link of the view paces the frames, and not `CAMetalDisplayLink`, which plans each frame
  of a window 41.5 ms ahead. From an input to the screen it takes 28 to 29 ms at 120 Hz, against 47
  ms with `CAMetalDisplayLink` and 25 to 28 ms in 0.2. A frame starts as late in a refresh as is
  safe. The layer waits for the display. Without that, a change is visible 5 to 8 ms earlier, but
  2 to 4% of the changes were never seen in a recording of the screen, and Metal reports wrong
  times. This can become an option later.
- **Layers without Metal.** Core Animation can show an `IOSurface` that the CPU filled, in BGRA or
  as the two planes of a video. In a recording of the screen, planes appear as soon as an image
  from Metal, after 13 to 17 ms. BGRA is as fast when each refresh has a change. For single changes
  this is not measured yet, because the test filled its surface slowly.
- **A UI thread that never waits.** The UI thread reads input, lays out and writes the scene. It
  starts a frame only when a scene buffer and a window image are free, and otherwise does it at the
  next signal. So it never blocks for the GPU or the screen. A thread of its own for drawing is not
  planned, because a frame should take well below 1 ms there. A backend can move to another thread,
  so this can change. The slice measures the delay of input.
- **Independence.** If the video stops, the rest works as before, and an idle window draws
  nothing.
- **Recovery.** After the GPU device is lost, RXUI creates a new one and writes the scene again
  from the elements. 0.2 ends the application.
- **Offscreen.** The same content, including video, can be rendered without a window for tests.

In a test with a HUD of about 300 elements over a 1080p video, 0.2 needs 2.5 million instructions
per video frame although the HUD does not change, and 2.5 more to upload the planes. Drawing the
planes alone needs 0.2. Scaling the HUD adds 5.6.

## The other parts

### A frame

1. Values, parts and `build` of new views run, then layout.
2. Content that depends on a size runs: rows of `ui.list`, `ui.sized(|size, ui| ...)`, and the
   overflow menu of a toolbar. Only this content is laid out again.
3. Step 2 repeats at most four times, as in 0.2. Then the last result is drawn, and the next frame
   goes on. Debug builds report it.
4. The scene gets its changes, and the frame is drawn.

### State and order

- State belongs to the UI thread. `Value::writer` and tasks bring data from other threads.
- `set` changes the value at once. Bindings run later, once, before the next layout. So a binding
  never sees half of an update, and ten changes in one frame cost one binding.
- A frame runs messages of threads first, then derived values, then `on_change`, then parts and
  bindings. A handler of `on_change` may set values. A binding must not, and debug builds report it.
  If handlers set values in a circle, RXUI stops after 100 runs and reports it.
- `update` always counts as a change. `modify` compares afterwards.
- An entity still has weak references, observers and tasks that end with it.
- A panic in a binding keeps the old property and is reported. A panic in `build` keeps the old
  elements if there are any.

### Style and theme

- Styles for hover, pressed, focus and disabled are in the template. A change of state writes the
  scene and does not lay out, because these styles cannot change sizes.
- Colors of the theme are entries of a table on the GPU. A new theme writes that table.
- Sizes of the theme are names in styles. A new density or font lays out everything once, and runs no
  code of a view. The [page about style](design-0.3-style.md) has the names. This is not built yet.
- The line height is a factor of the font size.

### Animation

- `value.animate_to(x, spring)` and `.transition(...)` stay. Opacity, offset and scale are table
  entries, so an animation writes one entry per frame and touches no element. Animated sizes lay
  out, and the inspector marks them.
- An element that `when` or `each` removes can stay in the scene until its exit animation ends.

### Lists

- `each` creates all rows and suits up to a few hundred.
- `ui.list(&rows)` creates only rows in and near the view, and reuses the blocks of rows that
  leave it. Heights are fixed, or measured when a row appears.
- When a row is measured, the first visible row stays at its place on the screen.
- A list follows a `ListValue`, a derived list, or a `RowSource`: a number of rows, a key and a row
  for each index, and a revision that changes with them. This is for rows that are not in memory,
  such as a log file, and for trees, which show their expanded nodes as rows.

### Input, focus and text

- Hit testing reads the arrays of places and clips. Listeners are in the template.
- Capture and bubbling, pointer capture, raw keyboard, focus scopes, commands and keymaps keep
  their behavior and tests.
- The control with the focus gets a key before the elements around it. So Enter on a button presses
  the button, and not the default button of the dialog.
- The text editor, IME and undo stay. Their text layout moves to the trimmed copy.
- `on_raw_key`, `on_motion` and `on_window` give keys by place, relative motion and changes of the
  window to elements. `WindowHandle` locks the pointer, hides the cursor and sets fullscreen. It
  belongs to the place of its view, so it follows a panel to another window. Each request for the
  pointer gets one answer, `Lock(..)` or `LockRefused`. They
  replace `Application::device_event`. See [host input](design-0.3-host-input.md).

### Overlays, docking and windows

- Menus, popovers, dialogs, docking and native menus keep their behavior. Their content is a
  closure that runs when they open.
- **A popup is next to the element written before it.** It needs no element around both. If it is
  the first one, the element around it counts. Later, a popup can also be at the pointer, for
  context menus.

  ```rust
  ui.button("File").on_click(|this, _| this.open.set(true));
  ui.popup(&self.open, Place::default(), |this, ui| ...);
  ```
- **`ui.dialog(&option, |this, item, ui| ...)`** is open while the value is `Some`. It keeps the focus
  inside, and `on_close_request` can refuse to close.
- **All windows share one storage of elements,** which belongs to the engine and not to a window. A
  `Movable` is a part of it with a handle. `ui.movable(&editor)` shows it, in any window. Focus, caret,
  scroll offsets and open dialogs move with it, and a hidden one runs nothing. Docking uses this. In
  a browser, each canvas is an engine of its own.

### Custom elements

- `ui.canvas(|this, c| ...)` draws lines, arcs, polygons, text and series of samples, on each
  backend. It follows what it reads and never lays out. The points are instances of the scene.
- A `Series` takes new samples at the end, and its scale is separate, so a sample writes only itself.
  On the GPU, a chart can scroll for the price of a sample. The CPU has to draw it again: 0.25 ms
  for four lines with 2,000 samples each, and 0.7 ms for four charts with eight lines of 5,000
  samples, at a scale of 1. Moving the chart in steps is much cheaper.
- A program can also draw with a GPU pipeline of its own. This needs the `wgpu` feature.

### Accessibility

- Roles and names are in the template, changing ones in the block. The tree for assistive
  technology is made on first use and then updated from its queue.

### Tests

- `TestUi` stays, with input, `settle` and rendering. It finds elements by text, role or key, and also
  gives the counts of a frame. It can open several windows, shows what the application asked the
  system for, and returns the warnings of debug builds.

### Crates

| Crate | Content |
| --- | --- |
| `rxui-core` | State, elements, templates, layout, input routing. No GPU and no window |
| `rxui-text` | The trimmed text layout |
| `rxui-draw` | Scene and backends |
| `rxui-host` | Windows, event loop, frame timing |
| `rxui-macros` | `ui!`, later and only with the `macros` feature |
| `rxui` | Controls, docking, inspector and the public API |
| `rxui-cli`, `draglet` | As today |

Applications depend on `rxui` only. With the split, a change in a control does
not compile the core and the text parts again, and state and layout are tested without a GPU.

## Backends

A backend creates buffers and textures, applies changes, draws the list and presents. It knows
nothing about elements.

| Platform | Backend | Reason |
| --- | --- | --- |
| macOS 14 or newer | The CPU, or Metal | The CPU needs much less memory. Metal is better for large windows that change completely, and keeps wgpu out of the program |
| Linux | The CPU, or wgpu | The CPU needs much less memory and starts faster. wgpu is better for large windows that change completely |
| Browsers | The CPU, or WebGPU, or WebGL2 | The CPU has the smallest download: 755 KB with Brotli, against 811 KB with WebGPU and 1,432 KB with WebGL2 |
| Windows | wgpu | One implementation without unsafe code. The CPU is not tried there |

An application says whether it wants the GPU, once at its start, for example with
`App::new().rendering(Rendering::Gpu)`:

| Choice | Meaning |
| --- | --- |
| `Auto` | The default. RXUI takes what suits the platform. The proposal is the CPU on macOS, on Linux and in browsers |
| `Cpu` | Little memory and a fast start |
| `Gpu` | For windows where much changes all the time, such as live charts on a sixth of a large window |

A rule for the choice: multiply the physical pixels that change in a frame by the frames per second.
Below 25 million the CPU is better, and above 100 million the GPU. Between them, the CPU needs less
memory and the GPU less time. The [measurements](performance/cpu-and-gpu-0.3.md) have the details.

The choice belongs to the application and not to a window, because the driver keeps its memory once
for the whole process. It is a wish: without a usable GPU, RXUI draws with the CPU. An application
with its own GPU drawing in a window needs `Gpu`. `Auto` does not change the backend while the
application runs. That can come later without a change of the API.

The slice had a trial backend on wgpu-hal. These are frames on Linux in which one of 400 labels
changes. Instructions count only the program, because the machines do not count the kernel. CPU time
includes it.

| | Intel, wgpu-hal | Intel, wgpu | NVIDIA, wgpu-hal | NVIDIA, wgpu |
| --- | ---: | ---: | ---: | ---: |
| Million instructions | 0.055 | 0.131 | 0.043 | 0.111 |
| CPU time in µs | 15 | 31 | 9 | 17 |

RXUI 0.2 needs 1.31 and 1.38 million instructions there. wgpu-hal saves at most 16 µs per frame and
2.4 MB in the program. It needs about 2,000 lines with 47 `unsafe` blocks, and old computers need
wgpu for OpenGL anyway. So it is not worth a third backend. If this changes, a backend with upload
buffers is enough.

The CPU backend on the same computers, against wgpu. No window is part of this. A compositor also has
to copy the changed pixels of a window that the CPU drew, see [Windows on Linux](#windows-on-linux).
CPU time is in µs per frame and counts all threads.

| | Intel laptop chip, CPU | Intel, wgpu | AMD desktop chip, CPU | NVIDIA, wgpu |
| --- | ---: | ---: | ---: | ---: |
| Memory, 1100x520, MB | 10 | 94 and 36 on the GPU | 10 | 146 |
| Memory, 3840x2160, MB | 73 | 93 and 69 on the GPU | 74 | 144 |
| Start to the first frame, ms | 8 to 12 | 36 to 39 | 7 | 119 to 122 |
| One of 400 labels | 6 | 30 | 2 | 15 |
| All 400 labels | 394 | 132 | 276 | 96 |
| List scrolls by 8 pixels, 2200x1040 | 614 | 33 | 268 | 14 |
| New 1080p picture below a HUD | 3,948 | 244 | 2,124 | 130 |
| Everything, 1920x1080 | 2,370 | 66 | 1,186 | 10 |
| Everything, 3840x2160 | 10,882 | 121 | 4,344 | 10 |

The NVIDIA driver does not tell how much memory is on the GPU. A frame of the CPU takes 2.8 ms for
everything at 3840x2160 on the Intel chip, because four threads share the work.

### Windows without the GPU

A host of the slice on macOS draws with Metal or with the CPU: `Host::new(engine, Graphics::Cpu)`.
On the CPU it creates no Metal device. The proposal is that `Auto` takes the CPU on macOS.

This is a HUD in a visible window on an M3 Pro at 120 Hz, as medians of two runs of six seconds.
Both looked the same to a person, also while resizing and scrolling:

| | Video, CPU | Video, Metal | One label per refresh, CPU | One label per refresh, Metal |
| --- | ---: | ---: | ---: | ---: |
| Memory while drawing, MB | 78 | 190 | 73 | 177 |
| CPU time per frame on all cores, ms | 1.50 | 2.73 | 1.14 | 1.76 |
| UI thread per frame, ms | 0.24 | 0.58 | 0.35 | 0.15 |
| Input until the frame is handed over, ms | 10.3 | 8.2 | 8.3 | 8.0 |
| Frames per second | 65 | 68 | 119 | 120 |

No picture was lost. CPU time includes the making of the video, but not the window server or the
GPU, and energy is not measured. The first frame came after 135 to 154 ms with the CPU and 114 to
154 ms with Metal, so the CPU does not start faster here. This leaves out the first run of the
program, which took 345 ms. A window that changes completely in each frame costs much more on the
CPU, so such an application should ask for the GPU.

- **Surfaces.** The CPU draws into two `IOSurface`s per window, and a third one if the window server
  still uses both. If none is free, the change waits for the next refresh. A hidden window keeps
  only the surface that it shows.
- **Colors.** Surfaces and the Metal layer have the sRGB color space. An opaque pixel differs by at
  most 2 of 255 between both.
- **Video.** The video of a window is a layer below the content. The thread of the writer copies a
  picture into an NV12 surface, and the UI thread only shows it. The HUD is not drawn again. The
  surface needs the matrix of BT.709 and the transfer function of sRGB. Without them, the window
  server takes BT.601.
- **Mixing.** The window server mixes sRGB values, and the backends mix light. So the CPU backend
  changes the alpha of what is above a video. Black and white below then look the same as in linear
  light, and values between them come close. These are the largest differences, in steps of 255,
  for a gray above any other gray:

  | Content above the video | Usual sRGB and alpha | Changed alpha |
  | --- | ---: | ---: |
  | Black, half transparent | 61 | 4 |
  | Dark panel, 90% opaque | 46 | 11 |
  | White, half transparent | 60 | 18 |

- **Pacing.** The system does not tell when a surface was on the screen. A late frame stays unknown,
  so a frame keeps 3 ms free before the end of its refresh, and not 2. No refresh is left out to
  empty a queue, because a newer surface replaces an older one.

Metal does not have the video layer. Its shaders would have to change the alpha after all else is
mixed, which needs one more pass.

### Windows on Linux

The slice also shows windows on Linux, with `Graphics::Cpu` or `Graphics::Wgpu`. The three examples
with windows run there with the same reports. Input, popups, the content and the renderer are shared
with macOS. Surfaces, pacing and the clipboard are not.

- **Surfaces.** On Wayland, the CPU draws into shared memory and tells the compositor what changed.
  The compositor copies this part once. A window has as many buffers as the compositor keeps: one
  under GNOME, and two under KWin.
- **Crates.** `softbuffer` does not fit on Wayland. It always has two buffers, and the UI thread waits
  until one is free. It has no alpha, and it commits the window itself, so a video could not change
  together with the content. So the host uses `wayland-client` on the connection of winit. On X11,
  `softbuffer` does what we need.
- **Pacing.** The frame callback of the compositor starts the next frame, for wgpu too. An idle window
  draws nothing, and a minimized one gets no callback. The UI thread never waits for the compositor or
  the GPU. wgpu therefore uses the present mode `Mailbox`. With `Fifo`, the driver would wait. X11 has
  no callback, so a timer with the rate of the screen takes its place.
- **Video.** With the CPU, the video is a surface of its own below the content, and the compositor
  scales it. A new picture does not draw the HUD again. Both change in one commit.
- **Formats of a video.** No single way works everywhere:

  | Compositor | NV12 in shared memory | NV12 as a dmabuf | Can be told that it is BT.709 |
  | --- | --- | --- | --- |
  | GNOME 46 | Yes, taken as BT.601 | Yes | No |
  | KWin 6.8 | No | Yes, in rows without tiles | Yes |

  The host uses shared memory if it can, and changes the planes to BT.601 if the compositor cannot be
  told the matrix. Otherwise it writes the planes into a simple buffer of a graphics card
  (`/dev/dri/card*`), which needs no driver in the process. KWin on NVIDIA also took such a buffer of
  another card. If that fails too, the CPU converts the picture. In screenshots, the colors of all
  ways differ from those of wgpu by at most 2 of 255 for 99% of the pixels.
- **Clipboard.** GNOME 46 has no protocol for clipboard managers, so `arboard` works there only through
  X11. `smithay-clipboard` works with the keys of the window. Pasting waits for the program that has
  the text.

These are windows on two workstations: one with an Intel i7-1360P and GNOME, and one with a Ryzen 9
9950X3D, NVIDIA graphics and KWin. Each compositor was a separate one with a virtual output. Each load
ran twice for 7 s with 60 changes per second. CPU time is in ms per second, for the application and
then for the compositor. With an idle window, both together need at most 4.
Memory counts half of each buffer that the application shares with the compositor.

| CPU time | Intel, CPU | Intel, wgpu | NVIDIA, CPU | NVIDIA, wgpu |
| --- | ---: | ---: | ---: | ---: |
| **1920x1080** | | | | |
| HUD over 1080p video | 46 + 48 | 46 + 20 | 22 + 29 | 40 + 26 |
| HUD, one label | 18 + 18 | 24 + 16 | 14 + 31 | 25 + 24 |
| List scrolls by 8 pixels | 36 + 63 | 25 + 14 | 33 + 49 | 28 + 27 |
| Controls and dashboard | 18 + 18 | 27 + 18 | 18 + 35 | 29 + 28 |
| Two small windows | 17 + 18 | 35 + 25 | 15 + 34 | 27 + 28 |
| **3840x2160** | | | | |
| HUD over 1080p video | 47 + 46 | 46 + 19 | 18 + 17 | 31 + 17 |
| HUD, one label | 17 + 18 | 27 + 16 | 9 + 19 | 17 + 15 |
| List scrolls by 8 pixels | 142 + 287 | 24 + 17 | 130 + 134 | 24 + 22 |
| Controls and dashboard | 16 + 16 | 26 + 16 | 15 + 32 | 29 + 29 |

| HUD over 1080p video | Intel, CPU | Intel, wgpu | NVIDIA, CPU | NVIDIA, wgpu |
| --- | ---: | ---: | ---: | ---: |
| UI thread, µs per frame | 14 | 404 | 21 | 390 |
| Memory, MB | 17 to 20 | 87 to 90 | 22 to 25 | 120 |
| GPU memory of the application, MB | 0 | 74 | 0 | 65 |
| First frame on the screen, ms | 37 | 65 | 33 | 184 |
| GPU time, application + compositor, ms per second | 0 + 16 | 65 + 6 | unknown | unknown |
| Memory at 3840x2160, MB | 31 to 34 | 87 to 90 | 59 to 62 | 117 |
| GPU memory at 3840x2160, MB | 0 | 175 | 0 | 131 |

- **HUD over video.** Both ways keep 60 frames per second. KWin missed no refresh. The CPU leaves the
  GPU nearly free, which matters next to a video decoder or a game.
- **Scrolling a large window** is the weak case of the CPU. At 3840x2160 the whole window changes, and
  the copy in the compositor costs twice as much as the drawing on Intel. This takes 0.43 of a core
  there, and 29 of 810 changes had no frame of their own. Such an application should ask for `Gpu`.
- **The compositor needs memory too.** GNOME needs 24 MB more with the CPU at 1920x1080, and 36 MB
  more at 3840x2160. The memory of KWin was too uneven to compare.
- **Converting pictures** on the CPU works, but it is expensive. On the machine with KWin, it needs 88
  ms per second in the application and 33 in the compositor, against 10 to 15 and 10 to 13 with planes.

Some numbers may differ on a real screen. The virtual output of GNOME has no refreshes and takes each
frame at once, so missed refreshes are unknown there, and a thread changed the values 60 times per
second. The time from a frame to the screen is that of a virtual output too. A real screen can also
show the video or a wgpu window directly, without mixing. Another program used the NVIDIA GPU during
a part of the runs at 3840x2160. Processors run slower when they have little to do, so CPU times below
about 40 ms can differ by a factor of two between runs.

The host is not tested with a real screen, with screens of different rates, or with an input method.
Compositors other than these two are not tested either. Old X11 desktops are not measured. A window on
X11 only ran through Xwayland.

`/dev/udmabuf` would turn shared memory into a dmabuf without a graphics card. It is the cleaner way,
but the test users could not open it. A hardware decoder can give its dmabuf to the video surface
without any copy. On the Intel machine, the application then needs 40 ms per second and not 238.

### Shaders

Shaders must not need optional GPU features, such as unpacking half floats, which software
Vulkan drivers do not have. The wgpu backend runs on all platforms. Tests compare its pixels
with those of the others.

A custom element that draws with wgpu needs the `wgpu` feature. RXUI then creates the wgpu device
on top of its own. A small test on Metal did this: wgpu and our own queue used each other's
buffers. The order of work in one window image is not tested yet.

The workspace forbids unsafe code except in listed places. The Metal backend will be one more, in a
module of its own.

## Other languages and shared libraries

C++ and Python come after the Rust API works, as experimental packages. 0.3 only has to make
them possible. The state, layout and drawing always stay on the native side, and a frame does
not call into Python unless a view or a listener has to run.

- **C++:** a shared library with a C interface, and a header that wraps it in classes. An
  application can change its compiler or C++ library without a new RXUI.
- **Python:** a PyO3 module that uses the Rust crate directly. It releases the interpreter lock once
  per frame, while it waits. Drawing takes about 10 µs, and getting the lock back can take over 5 ms.

Both follow the same model as Rust. In Python:

```python
class Panel(View):
    def __init__(self):
        self.count = Value(0)
        self.voltage = Value(0.0)
        self.filter = Value("")

    def build(self, ui):
        ui.label(self.count.format("Count: {}"))
        ui.label(self.voltage.format("{:.1f} V"))
        ui.button("Increase", on_click=self.increase)
        with ui.row(gap=6):
            ui.text_input(self.filter)
```

`voltage.set(3.2)` updates the label without running Python code for the frame. Formats of
values run natively for this reason.

What this asks of the core:

- A view is a series of calls to functions that are not generic. C and Python call the same
  ones, and no objects for elements have to cross the border.
- Elements and their properties are listed in one table, from which the C functions, the C++
  header and the Python types are generated. The Rust API stays written by hand, and a test
  compares it with the table.
- A panic never crosses the C interface. It becomes an error.

Trials of both bindings, on the branch `slice/bindings`, drew the same screen as Rust with the same
pixels. They work on the core as it is, but each had to build the same layer again. So the real core
needs these things from the start:

- **A layer below `Ui<V>` without generic types.** It adds, opens and closes an element, sets a
  property, listens and fills a part. The Rust API is written on top of it.
- **Listeners without a view.** They get no `&mut V`, and still can ask for `notify()`.
- **A way to give up a run.** After an error in a callback, the old elements stay. This must not
  need a panic, so that it works with `panic = "abort"`.
- **A receiver for errors** that the core only logs today.
- **Places in the source from outside,** so that warnings name the file of the user.
- **Formats read at run time.** Rust needs them for translated texts too.
- **Frames without a window** as a public type, for tests in each language.

| Thousands of instructions | Rust | C++ | Python |
| --- | ---: | ---: | ---: |
| Create the screen with 1,000 rows | 6,275 | 6,764 | 7,922 |
| Change one formatted value | 93 | 93 | 99 |
| Click with a listener | 120 | 123 | 134 |

The C library is 2.1 MB with Metal and 4.6 MB with wgpu, optimized for size and stripped. A Python
thread that is always busy delays a frame by about 8 ms, unless the application lowers
`sys.setswitchinterval`.

Building a description of 400 labels with keys and widths took 27 µs in Rust and 119 µs from
Python 3.15 through PyO3. So building and `part` in Python are fast enough for clicks and
typing, and values cover data that changes in each frame.

### Rust applications

Sizes on macOS, all desktop features, measured with 0.2:

| Build | Counter | Gallery | Shared library |
| --- | ---: | ---: | ---: |
| Static, release | 11.3 MB | 12.3 MB | |
| Static, optimized for size | 5.7 MB | 6.2 MB | |
| Rust `dylib`, release | 0.5 MB | 0.9 MB | 24.2 MB and 1.5 MB for `std` |
| C interface with four functions, optimized for size | | | 5.7 MB |

A build after an edit took about 0.87 s static and 0.47 s with the `dylib` for the counter, both
without optimization. Of this, 0.12 to 0.14 s is Cargo when nothing changed.

A Rust `dylib` works only with the exact compiler and features it was built with, and it is
larger because it exports everything. We may offer it as a `dynamic` feature for development, as
Bevy does. Applications ship statically linked.

## Measuring

The example `core_cost` counts instructions. Compare two versions with one codegen unit, with
`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`. Otherwise the compiler splits the crate in another way after
any change, which alone moves the numbers by 2 to 5%.

## What two applications showed

Two real screens were built again with the slice, outside of this repository: a page of a dashboard
with a live list, edits and a chart, and a HUD over live video with an editor for its layout.

The model holds. Views are built once, and values update them. No code needed `cx.notify()`, and the
compiler never rejected a borrow. An ordinary message with new values for the HUD runs 83 bindings
and no part. A new window size runs neither.

They also showed what was missing. All of it is built in the slice now:

| Missing | Solution |
| --- | --- |
| No code ran when data arrived from another thread | `cx.sender` and `cx.on_change` |
| A computed property had to clone each value it read | `bind_*` and `derive`. The dashboard has 9 clones in place of 45 |
| Only blocks and text could be drawn | `ui.canvas` |
| `switch` kept the focus and the caret for another item of the same variant | `switch` makes new elements for another value, and `switch_by` takes a key |
| `switch` and `popup` did not accept a `Derived` | Everything that takes a `Value` takes a `Derived` too |
| A dialog needed an invisible anchor, did not keep the focus and could not refuse to close | `ui.dialog` with `on_close_request` |
| A container got Enter before the button that had the focus | The control with the focus comes first, and inputs have `on_submit` |
| A list had one template for all rows | `ui.variant` |
| Font size, line height, radius and border width could not follow a value | They can |
| `update` always counted as a change | `modify` |
| A label had no alignment for its text | `text_align` |
| The host had no pointer lock, relative motion, focus loss or fullscreen | [Host input](design-0.3-host-input.md) |
| A test could not find elements by their text | `TestUi` |

Two mistakes give no warning today, so debug builds should report them: a large part that runs again
and changes nothing, and a derived value that reads an entity while that entity changes.

## Order of work

1. **Slice.** Labels, boxes, buttons, rows, columns, scrolling and values, from state to pixels,
   on Metal and on wgpu. A small C interface and Python module show that the core permits them.
   It is a crate that is not published. It measures the tests above, and draws one screen of the
   dashboard example with its clips, images and overlapping content, and a HUD over live video.
   It also has the cases that test the model: a combobox, a filtered list, an input that rejects
   letters, and one view in two windows.
2. **Decision.** Go on if the slice reaches the targets, or if it is clear what is missing. macOS
   uses Metal without wgpu, because wgpu alone needs more than the targets for one label.
3. **Core.** Queues, storage and layout replace those of `rxui`. The tests of 0.2 that do not
   depend on flexbox have to pass.
4. **Text.** The trimmed copy replaces cosmic-text. Layouts are compared with 0.2.
5. **Scene and backends.** Metal and wgpu.
6. **Controls and examples** move to the typed elements and the new layout, one group at a time.
7. **Migration guide**, tried on two real applications, a dashboard and a HUD over live video,
   and the release. An application moves all at once on a branch, in two steps: first its plain fields
   in one part, then values. See [migration](design-0.3-migration.md).
8. **C++ and Python** packages, marked experimental, in a later 0.3 release.

`main` stays at 0.2 and gets fixes until step 6 is done. `develop` takes them over regularly.

## Risks

| Risk | What we do |
| --- | --- |
| Overlapping content splits the scene into many draws | Count the draws of the gallery and the dashboard in the slice |
| Inserting into a long list moves many instances | Spare room per range; measure 10,000 rows |
| One shader for everything is slower on weak GPUs | Measure on the Intel machine |
| Two versions for a long time | Each step has to be usable, and the slice can stop the work early |
| Different pixels per backend | The wgpu backend is the reference |
| A plain field is read outside a `part`, or `cx.notify()` is missing | Debug builds compare and warn; the macro reports the first as an error |

## Decided on 2026-12-25

- `ui!` comes after 0.3.0, and so do the new inspector pages. The causes and counts that the pages
  need are in the core from the start. Hot reload and the inspector of 0.2 are part of 0.3.0.
- Code that changes a plain field calls `cx.notify()`, and debug builds warn if it is missing.
- `margin` stays.
- macOS 14 is the minimum, and a newer one is acceptable too.
- System layers for panels, which scroll without drawing, come after 0.3.0.
