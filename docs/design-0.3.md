# RXUI 0.3 design

Status: draft for review. No code of 0.3 exists yet.

RXUI 0.3 replaces the parts below the view API: change tracking, layout, text layout, painting
and the GPU layer. Breaking changes to the API are expected. Controls, input, accessibility and
the state model stay, and move to the new parts.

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

Not goals: CSS compatibility, a new state model, or our own shaper and font rasterizer.

## Changes instead of scans

An element that changes adds itself to a queue, once. `Ui::prepare` works through the queues and
visits nothing else. There is a queue for each kind of work:

| Queue | Filled by | Work |
| --- | --- | --- |
| Views | A state change that the view read | Evaluate the view and compare its description |
| Values | A state change that a bound value read | Compute the value and store it |
| Layout | A different size, limit or list of children | Lay out the closest parent whose size cannot change |
| Scene | A different place or look | Write the element's part of the scene |
| Semantics | A different role, name, value or place | Update accessibility, if something uses it |

A clean window costs a few checks of empty queues. Debug builds can compare the result with a
full pass, as `cx.memo` does today.

### Bound values

A value can go straight from state to an element, without evaluating the view:

```rust,ignore
label(cx.bind(|this| format!("{:.1} V", this.voltage)))
```

RXUI records what the closure reads. When that changes, it runs only the closure. If the text
has the same size, only the scene changes. Bound values work for text, colors, opacity,
transforms and numbers of controls. They do not work for the list of children.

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

## Order of work

1. **Slice.** Labels, boxes, buttons, rows, columns and scrolling, from state to pixels, on Metal
   and on wgpu. It is a crate that is not published. It measures the four tests above, and draws
   one screen of the dashboard example with its clips, images and overlapping content.
2. **Decision.** Go on if the slice reaches the targets, or if it is clear what is missing. If raw
   Metal gains little over wgpu there, use wgpu-hal on macOS too.
3. **Core.** Queues, storage and layout replace those of `rxui`. The tests of 0.2 that do not
   depend on flexbox have to pass.
4. **Text.** The trimmed copy replaces cosmic-text. Layouts are compared with 0.2.
5. **Scene and backends.** Metal, wgpu, then Vulkan.
6. **Controls and examples** move to the new layout, one group at a time.
7. **Migration guide**, tried on a real application, and the release.

`main` stays at 0.2 and gets fixes until step 6 is done. `develop` takes them over regularly.

## Risks

| Risk | What we do |
| --- | --- |
| Overlapping content splits the scene into many draws | Count the draws of the gallery and the dashboard in the slice |
| Inserting into a long list moves many instances | Spare room per range; measure 10,000 rows |
| One shader for everything is slower on weak GPUs | Measure on the Intel machine |
| Two versions for a long time | Each step has to be usable, and the slice can stop the work early |
| Different pixels per backend | The wgpu backend is the reference |

## Open questions

1. Are bound values written as `cx.bind(...)`, or should `label` accept a closure directly?
2. Should `margin` stay? Gaps, padding and spacers cover most of its 40 uses.
3. Should system layers for panels, which scroll without drawing, be part of 0.3 or come later?
