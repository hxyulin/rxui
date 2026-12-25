# RXUI 0.3 design

Status: draft for review. No code of 0.3 exists yet.

Two parts have a page of their own: [templates and the `ui!` macro](design-0.3-templates.md), and
[tools](design-0.3-tools.md) for hot reload, inspecting and profiling.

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
| A video frame below a HUD that did not change, without the upload | 2.5 | 0.4 |
| Heap per row of two labels and a button, not in view | 22 KB | 1 KB |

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
| Parts | A plain field changes in a view with `ui.part` | Run the part, which writes what differs |
| Values | A change of a `Value` that an element follows | Compute the property and store it |
| Layout | A different size, limit or list of children | Lay out the closest parent whose size cannot change |
| Scene | A different place or look | Write the element's part of the scene |
| Semantics | A different role, name, value or place | Update accessibility, if something uses it |

A clean window costs a few checks of empty queues. Debug builds can compare the result with a
full pass, as `cx.memo` does today.

## API

The examples below were compiled against a prototype or a mock. Names can still change.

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
        ui.each(&self.signals, |signal, ui| {
            ui.row().show(|ui| {
                ui.label(&signal.name).width(120.);
                ui.label(signal.voltage.map(|v| format!("{v:.1} V"))).width(80.);
            });
        });
        ui.when(&self.open, |this, ui| { ui.label("Details"); });
        ui.part(|this, ui| { ui.label(this.mode.name()); });
    }
}
```

- **`Value<T>`** knows which properties follow it. Setting a value that is equal to the last one
  does nothing. It works for text, colors, opacity, places, sizes and the state of controls.
- **`map`** computes a property from a value, and updates the element only if the result differs.
  An application that gets its whole state at once can keep one `Value<Snapshot>` and `map` each
  property from it. All its functions then run for each snapshot, which suits hundreds of
  properties, not tens of thousands.
- **`each`** follows a `ListValue`, which records inserted, removed, moved and changed rows.
- **`when`** adds and removes elements.
- **`part`** runs again when the entity changes. Plain fields, `if` and `for` work in it. Each
  call finds the element at its place, by kind and key, and writes only what differs.
- **An input that gets a value** also writes it. `on_change` is for an application that checks or
  rejects edits.
- **`Value::writer`** returns a handle for other threads. It keeps the newest value and wakes the
  window once per frame, however often the thread writes.

`cx.new` creates state and `Drop` cleans it up. `on_mount` and `on_unmount` run when a view
appears in a window or leaves it. Elements have no public IDs, because one view can be in two
places. A reference to an element serves for focus, scrolling and reading its place.

The mistake to avoid is reading a plain field outside a `part`, which shows an old value. Debug
builds run `build` a second time after a change and warn if the result differs.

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
| **Built once, with values** | | 1.0 | 423 | 784 |
| **The same with compiled templates** | Svelte, Slint | 0.4 | 36 | 72 |

With 6,400 rows, one change still costs 1.1 with values, but 78 with an update method and 12,000
with a view that runs again. The compiled row was written by hand. It uses a faster number
formatter, without which one change costs 0.9.

### Templates

Most of an element is the same in every row: its kind, its parent, its style, fixed text and
listeners. A template holds these once. A row then holds only what differs, one after the other
in one block.

```text
template (once)     row > label 120 | label 80 | button "Select" -> on_click
row (72 bytes)      id, color, place, scene range, name, voltage as text, voltage
```

The storage of 0.3 works with templates from the start. There are two ways to make one:

1. **While running:** `each` records the template with its first row. This needs no macro, but
   finding what is the same costs some work for each row.
2. **While compiling:** a `ui!` macro writes the template as constant data into the program. It is
   optional, and gives the last row of the table above.

The [page about templates](design-0.3-templates.md) shows the macro and the code it writes. Both
ways give the same data, so they can be mixed, and other languages use the functions.

A part of the gain needs no template. A formatter for numbers with few decimals took 0.4 instead
of 0.9 thousand instructions, and gave the same text as Rust's for 3 million numbers.

### Memory and disk

A window with few elements has about 2 MB of state in 0.2, and the system and driver hold the
rest of its 49 MB. Large trees are different: a row with four elements takes about 22 KB, so
6,400 rows take 150 MB. Templates, shared styles and short text inside the row reduce this.
Rows out of view keep no shaped text and no scene.

A cache of the interface on disk does not help. Creating 6,400 rows from a template took 0.11 ms,
and an application starts in about 98 ms, of which 13 ms belong to RXUI. Templates in the program
are such a cache already: the system reads them when they are used and can drop them again.
These are worth keeping on disk:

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

Each child is laid out once. Layout stops at an element whose size cannot change or did not
change, so a new text in a label of fixed size lays out nothing else.

### Sizes

Each axis of an element has one of these sizes:

| Size | Meaning |
| --- | --- |
| Fit (default) | As large as the content |
| `width(n)` | Fixed |
| `fill_width()` | All the space that is left, shared by weight with siblings that fill |
| `shrink()` | Like fit, but at most the space that is left; text wraps or is cut |
| `width_fraction(f)` | A part of the limit |

Minimum and maximum sizes apply to all of them. In a row, children with fixed and fit sizes come
first, then those that shrink, then those that fill.

One case needs more than a pass. In a menu, each item fills a width that comes from the widest
item. A container that fits its content while all its children fill it first asks them for their
natural width. The answer is kept until the content changes.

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

- **Video element.** `ui.video(&stream)` draws the brightness and color planes of a decoder
  directly. Today such an application needs its own wgpu pipeline and an extra pass per frame.
  Another thread can give the next frame. It changes no element, layout or scene: RXUI uploads
  the planes and draws the same list again.
- **Frames without a copy.** A Metal or Vulkan backend can import the memory of a hardware
  decoder. This comes after the upload works.
- **A container that scales.** `ui.fit([1920., 1080.])` scales its content to the window with one
  entry in the scene. Text is drawn at its final size. Today each size and font size is
  multiplied by hand, and a new window size evaluates and lays out everything.
- **Short delay.** A new video frame is drawn at once, with all other changes that wait. The
  thread that reads input never waits for the GPU or the screen, so mouse motion does not arrive
  in bunches while frames are drawn.
- **Independence.** If the video stops, the rest works as before, and an idle window draws
  nothing.
- **Recovery.** After the GPU device is lost, RXUI creates a new one and writes the scene again
  from the elements. 0.2 ends the application.
- **Offscreen.** The same content, including video, can be rendered without a window for tests.

In a test with a HUD of about 300 elements over a 1080p video, 0.2 needs 2.5 million instructions
per video frame although the HUD does not change, and 2.5 more to upload the planes. Drawing the
planes alone needs 0.2. Scaling the HUD adds 5.6.

## The other parts

### State and order

- State belongs to the UI thread. `Value::writer` and tasks bring data from other threads.
- `set` changes the value at once. Bindings run later, once, before the next layout. So a binding
  never sees half of an update, and ten changes in one frame cost one binding.
- `map` takes one value, and `(&a, &b).map(...)` takes several. A binding must not set a value;
  debug builds report it.
- An entity still has weak references, observers and tasks that end with it.
- A panic in a binding keeps the old property and is reported. A panic in `build` keeps the old
  elements if there are any.

### Style and theme

- Styles for hover, pressed, focus and disabled are in the template. A change of state writes the
  scene and does not lay out, because these styles cannot change sizes.
- Colors of the theme are entries of a table on the GPU. A new theme writes that table. Density
  and fonts lay out everything once.

### Animation

- `value.animate_to(x, spring)` and `.transition(...)` stay. Opacity, offset and scale are table
  entries, so an animation writes one entry per frame and touches no element. Animated sizes lay
  out, and the inspector marks them.
- An element that `when` or `each` removes can stay in the scene until its exit animation ends.

### Lists

- `each` creates all rows and suits up to a few hundred.
- `ui.list(&rows)` creates only rows in and near the view, and reuses the blocks of rows that
  leave it. Heights are fixed, or measured when a row appears.
- Both follow a `ListValue` or a function for rows that are not in memory, such as a log file.

### Input, focus and text

- Hit testing reads the arrays of places and clips. Listeners are in the template.
- Capture and bubbling, pointer capture, raw keyboard, focus scopes, commands and keymaps keep
  their behavior and tests.
- The text editor, IME and undo stay. Their text layout moves to the trimmed copy.
- `Application::device_event` also gets the time of the event, for relative mouse motion.

### Overlays, docking and windows

- Menus, popovers, dialogs, docking and native menus keep their behavior. Their content is a
  closure that runs when they open.

### Custom elements

- A custom element measures itself and writes to the scene. It runs again only when its input
  changes. Charts keep a buffer for points that are added at the end.
- Drawing with wgpu needs the `wgpu` feature.

### Accessibility

- Roles and names are in the template, changing ones in the block. The tree for assistive
  technology is made on first use and then updated from its queue.

### Tests

- `TestUi` stays, with input, `settle` and rendering. It also gives the counts of a frame.

### Crates

| Crate | Content |
| --- | --- |
| `rxui-core` | State, elements, templates, layout, input routing. No GPU and no window |
| `rxui-text` | The trimmed text layout |
| `rxui-draw` | Scene and backends |
| `rxui-host` | Windows, event loop, frame timing |
| `rxui-macros` | `ui!`, only with the `macros` feature |
| `rxui` | Controls, docking, inspector and the public API |
| `rxui-cli`, `draglet` | As today |

Applications depend on `rxui` only. With the split, a change in a control does
not compile the core and the text parts again, and state and layout are tested without a GPU.

## Backends

A backend creates buffers and textures, applies changes, draws the list and presents. It knows
nothing about elements.

| Platform | Backend | Reason |
| --- | --- | --- |
| macOS | Metal | No wgpu in the program, compiled shaders in the package, and control over partial redraws and layers |
| Linux | Vulkan through wgpu-hal | Half the work of wgpu or less, without writing a Vulkan layer |
| Linux without usable Vulkan | wgpu with OpenGL, as the `gles` feature | Old or software drivers |
| Windows, browsers | wgpu | One implementation for both, without a new backend to maintain |

Shaders must not need optional GPU features, such as unpacking half floats, which software
Vulkan drivers do not have. The wgpu backend runs on all platforms. Tests compare its pixels
with those of the others.

A custom element that draws with wgpu needs the `wgpu` feature. RXUI then creates the wgpu device
on top of its own. A small test on Metal did this: wgpu and our own queue used each other's
buffers. The order of work in one window image is not tested yet.

The workspace forbids unsafe code except in listed places. The Metal and Vulkan backends will be
two more, each in a module of its own.

## Other languages and shared libraries

C++ and Python come after the Rust API works, as experimental packages. 0.3 only has to make
them possible. The state, layout and drawing always stay on the native side, and a frame does
not call into Python unless a view or a listener has to run.

- **C++:** a shared library with a C interface, and a header that wraps it in classes. An
  application can change its compiler or C++ library without a new RXUI.
- **Python:** a PyO3 module that uses the Rust crate directly. It releases the interpreter lock
  while it waits and draws.

Both follow the same model as Rust. In Python:

```python
class Panel(View):
    def __init__(self):
        self.count = Value(0)
        self.voltage = Value(0.0)
        self.filter = Value("")

    def build(self, ui):
        ui.label(self.count.format("Count: {}"))
        ui.label(self.voltage.format("{:.1} V"))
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

## Order of work

1. **Slice.** Labels, boxes, buttons, rows, columns, scrolling and values, from state to pixels,
   on Metal and on wgpu. A small C interface and Python module show that the core permits them.
   It is a crate that is not published. It measures the tests above, and draws one screen of the
   dashboard example with its clips, images and overlapping content, and a HUD over live video.
   It also compares templates recorded while running with a compiled one, before anyone writes
   the macro.
2. **Decision.** Go on if the slice reaches the targets, or if it is clear what is missing. If raw
   Metal gains little over wgpu there, use wgpu-hal on macOS too.
3. **Core.** Queues, storage and layout replace those of `rxui`. The tests of 0.2 that do not
   depend on flexbox have to pass.
4. **Text.** The trimmed copy replaces cosmic-text. Layouts are compared with 0.2.
5. **Scene and backends.** Metal, wgpu, then Vulkan.
6. **Controls and examples** move to the typed elements and the new layout, one group at a time.
7. **Migration guide**, tried on two real applications, a dashboard and a HUD over live video,
   and the release.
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
| A plain field is read outside a `part` | Debug builds compare and warn; the macro reports an error |
| A macro slows down compiling and hides errors | It is optional, and written after the functions work |

## Open questions

1. Should `ui!` be in 0.3.0, or follow in a later 0.3 release? The core is the same either way.
2. Should 0.3.0 wait for hot reload of templates and the new inspector pages? The causes and
   counts have to be in the core from the start. The pages can come later.
3. Should `margin` stay? The draft keeps it.
4. System layers for panels, which scroll without drawing, come after 0.3.0.
