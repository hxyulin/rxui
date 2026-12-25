# RXUI 0.3 design

Status: draft for review. No code of 0.3 exists yet.

RXUI 0.3 replaces the parts below the view API: change tracking, layout, text layout, painting
and the GPU layer. It also changes the API: values that elements follow, an own type for each
element, and shorter listeners. Views, entities, input and accessibility keep their model.

## Goal

The work of a frame depends on what changed, not on the size of the window.

In 0.2, one changed label among 25,600 costs 33 times as much as one among 400. The targets
below are millions of CPU instructions per frame, offscreen on an M5 Max. Metal alone needs
about 0.27 for a frame.

| Test | 0.2 (`31a0425`) | Target |
| --- | ---: | ---: |
| One of 400 labels changes | 1.5 | 0.5 |
| One of 25,600 labels changes | 49.6 | 0.6 |
| All 400 labels change | 9.6 | 3 |
| One of 400 labels changes its size | 1.8 | 0.6 |

Other goals:

- An application that needs no custom wgpu drawing does not contain wgpu on macOS.
- Drawing the gallery and the dashboard takes at most about 30 GPU draws each.
- Memory and the time to the first frame do not get worse.

Not goals: CSS compatibility, a markup language or macro for views, or our own shaper and font
rasterizer.

## Changes instead of scans

An element that changes adds itself to a queue, once. `Ui::prepare` works through the queues and
visits nothing else. There is a queue for each kind of work:

| Queue | Filled by | Work |
| --- | --- | --- |
| Views | A state change that the view read | Run the view, which writes what differs |
| Values | A change of a `Value` that an element follows | Compute the property and store it |
| Layout | A different size, limit or list of children | Lay out the closest parent whose size cannot change |
| Scene | A different place or look | Write the element's part of the scene |
| Semantics | A different role, name, value or place | Update accessibility, if something uses it |

A clean window costs a few checks of empty queues. Debug builds can compare the result with a
full pass, as `cx.memo` does today.

## API

The examples below were compiled against a prototype or a mock. Names can still change.

### Views write into the tree

In 0.2, a view returns a description, and RXUI compares it with the elements it keeps. In 0.3, a
view writes to those elements directly:

```rust,ignore
impl View for Panel {
    fn view(&self, ui: &mut Ui<'_, Self>) {
        ui.label(format_args!("Count: {}", self.count));
        ui.button("Increase").on_click(|this, _cx| this.count += 1);
        ui.column().gap(6.).show(|ui| {
            for signal in &self.signals {
                ui.row().key(signal.id).show(|ui| {
                    ui.label(&signal.name).width(120.);
                    ui.label(&signal.voltage).width(80.);
                });
            }
        });
    }
}
```

Each call finds the element at its place, by kind and key, and compares each property where it
is stored. Elements that were not written are removed. So a view still runs again after a
change, and ordinary `if` and `for` work. Only the description in between is gone.

A part that depends on a value is skipped by moving past its elements. Reusable parts are
functions that take `ui`, and content is passed as a closure.

This has consequences:

- A panic in a view leaves its elements half written. RXUI marks the view so that the next frame
  writes it again. 0.2 kept the old elements.
- An element cannot be stored and added later. A closure takes its place.
- A container without `show` adds nothing. The compiler warns about it.

### Why this model

One screen was built in seven ways on the same simple element tree. A row has two labels and a
button that captures its number. Numbers are thousands of CPU instructions for 100 rows on an M5
Max. Layout and drawing are not included. Code is the size of 200 different views without that
of an empty program, optimized.

| Model | Known from | One value changes | View runs again | Create | Bytes per row | Code |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Describe and compare | React, RXUI 0.2 | 5.1 | 524 | 543 | 665 | 803 KB |
| Typed descriptions | SwiftUI, Xilem | 2.1 | 181 | 371 | 829 | 312 KB |
| **Write into the tree** | Compose | 1.9 | 182 | 352 | 656 | 384 KB |
| The same, numbers compared before formatting | | 1.9 | 94 | 363 | 697 | not measured |
| Template per type with bindings | Svelte, Slint | 1.5 | 138 | 342 | 659 | 448 KB |
| Signals and effects | Solid, Leptos | 1.5 | does not run | 663 | 1,155 | 1,628 KB |
| Change elements by hand | AppKit, Qt | 1.4 | does not run | 356 | 672 | not measured |

"One value changes" runs only the part of that row, where a model has parts. Formatting the
number is most of the last 1.4.

- **Signals everywhere** are as fast as code by hand for one change. But each property pays for
  them, also those that never change: twice the time to create, more memory and the most code.
- **Templates** are the fastest that can keep plain fields. But lists, conditions and captured
  variables need functions of their own instead of `if`, `for` and closures. They can come later
  for rows of tables, below the same API.
- **Typed descriptions** make a type of each view, which appears in errors and signatures and
  makes other languages harder.
- **Writing into the tree** together with values has the low cost of signals where data changes
  often, and nobody pays for it elsewhere.

### Values

A `Value<T>` is a piece of state that knows which elements follow it:

```rust,ignore
struct Panel {
    count: i32,
    voltage: Value<f64>,
    filter: Value<String>,
}

ui.label(format_args!("Count: {}", self.count));
ui.label(self.voltage.map(|v| format!("{v:.1} V")));
ui.text_input(&self.filter);
```

- **Fields** such as `count` work as today. A change evaluates the view.
- **Passing a value** to an element makes the element follow it. `voltage.set(3.2)` updates that
  label and does not evaluate the view.
- **Reading a value** in `view` with `get` makes the view follow it, so the content is right
  either way.
- **An input that gets a value** also writes it. `on_change` is still there for an application
  that checks or rejects edits.

Values work for text, colors, opacity, transforms and the state of controls. A view can also be
made of fields only, so nobody has to learn values first.

An earlier draft had `cx.bind(|this| ...)`. RXUI cannot see which field a closure reads, so each
change would run all closures of the entity. For 25,600 labels that took 1,050 µs, against
0.09 µs for one value with its own list of followers.

`ListValue<T>` does the same for lists. It records inserted, removed and changed rows, so a
change of one row does not compare the others.

`Value::writer` returns a handle for other threads. It keeps the newest value and wakes the
window once per frame, however often the thread writes.

### Listeners

`Ui<'_, Self>` knows the type of the view, so a listener is only a closure:

```rust,ignore
ui.button("Increase").on_click(|this, _cx| this.count += 1);
ui.text_input(&self.name).on_change(|this, e, _cx| this.name = e.value.clone());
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

## Backends

A backend creates buffers and textures, applies changes, draws the list and presents. It knows
nothing about elements.

| Platform | Backend | Reason |
| --- | --- | --- |
| macOS | Metal | No wgpu in the program, compiled shaders in the package, and control over partial redraws and layers |
| Linux | Vulkan through wgpu-hal | Half the work of wgpu or less, without writing a Vulkan layer |
| Windows, browsers | wgpu | One implementation for both, without a new backend to maintain |

The wgpu backend runs on all platforms. Tests compare its pixels with those of the others.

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
        self.count = 0
        self.voltage = Value(0.0)
        self.filter = Value("")

    def view(self, ui):
        ui.label(f"Count: {self.count}")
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
Python 3.15 through PyO3. So evaluating a view in Python is fast enough for clicks and typing,
and values cover data that changes in each frame.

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
   It is a crate that is not published. It measures the four tests above, and draws one screen
   of the dashboard example with its clips, images and overlapping content.
2. **Decision.** Go on if the slice reaches the targets, or if it is clear what is missing. If raw
   Metal gains little over wgpu there, use wgpu-hal on macOS too.
3. **Core.** Queues, storage and layout replace those of `rxui`. The tests of 0.2 that do not
   depend on flexbox have to pass.
4. **Text.** The trimmed copy replaces cosmic-text. Layouts are compared with 0.2.
5. **Scene and backends.** Metal, wgpu, then Vulkan.
6. **Controls and examples** move to the typed elements and the new layout, one group at a time.
7. **Migration guide**, tried on a real application, and the release.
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
| Values and fields are two ways to hold state | Fields are the default in all guides; values are for data that changes often |

## Open questions

1. Should `margin` stay? Gaps, padding and spacers cover most of its 40 uses.
2. Should system layers for panels, which scroll without drawing, be part of 0.3 or come later?
