# Layout, stacked content and paint ordering

RXUI uses Taffy for flex and single-cell grid layout. Rows/columns remain flex
containers; `stack()` overlaps its children in one grid cell. Grid support is
part of the layout feature, so stacks do not introduce a separate measurement
solver or extra wrapper element for each child. Stateful component wrappers occupy
the same cell as other children.

## Sizing and flex distribution

```rust
row().fill_width().fill_height().gap(16.)
    .child(column().width(180.).fill_height())
    .child(column().flex_grow(1.).flex_basis(0.).min_width(0.).fill_height())
```

The sidebar keeps its width; the second pane receives the remaining main-axis
space. `fill_width`/`fill_height` mean 100% of the containing block, not "take the
remainder after siblings". Use flex distribution for that remainder.

`size(width, height)` is fixed logical sizing. `width_percent`/`height_percent`
accept fractions (1.0 is 100%), including fractions greater than 1 for intentional
overflow. Min/max width/height builders constrain ordinary or flex sizing, and
`max_width_percent`/`max_height_percent` take fractions. `width_auto`/`height_auto`
undo an earlier size, such as one that a helper function set.
`flex_grow`, `flex_shrink` and `flex_basis` forward Taffy's factors and initial size.
RXUI defaults to zero grow and zero shrink; opt into shrinking explicitly. Scroll
containers are the exception, see [scroll areas](#scroll-areas-and-split-panes). A flex
item's intrinsic minimum can still limit shrinkage; set `min_width(0.)` or
`min_height(0.)` when appropriate.

`padding_x`/`padding_y` replace one axis without changing the other, and
`padding_left`, `padding_right`, `padding_top` and `padding_bottom` one side. On controls,
using a padding builder makes the resulting padding explicit rather than following
later theme metric changes. `margin` sets external spacing with the same variants for
an axis or a side; negative margins are supported. All numeric sizes/factors must be finite and sizes,
padding and flex factors must be nonnegative. Insets/margins may be negative.

`align_items`/`justify_content` retain their flex meanings. `align_self` overrides
cross-axis alignment on a child. The prelude has their types: `AlignItems`, `AlignSelf`
and `JustifyContent`.

An automatic margin takes the free space on its side. It places one child without a
spacer element or an alignment for all children:

```rust
row().fill_width()
    .child(label("Signals"))
    .child(button("Close").margin_left_auto()) // At the right end.
column().fill_width()
    .child(column().max_width(640.).margin_x_auto().child(page)) // Centered.
```

`margin_left_auto`, `margin_right_auto`, `margin_top_auto` and `margin_bottom_auto` set
one side, `margin_x_auto` and `margin_y_auto` both sides of an axis. A child with an
automatic margin across its parent's direction is not stretched: it has the size of its
content unless it sets one.

## Wrapping

```rust
row().fill_width().wrap().column_gap(6.).row_gap(4.).children(tags)
```

`wrap` continues a row on another line where the next child does not fit. The row needs
a bounded width. A column wraps into further columns and needs a bounded height. `gap`
applies between children and between lines. `row_gap` is the vertical gap and
`column_gap` the horizontal one, in rows and columns alike, so a wrapped row uses
`column_gap` between its children and `row_gap` between its lines.

## Baselines

`align_items(AlignItems::BASELINE)` on a row puts the first lines of its children on one
baseline, whatever their font size, padding and border. Labels, rich text, button
captions and text inputs have a baseline. A row or column takes the one of its first
child, or of its first child with baseline alignment. A
[custom element](custom-elements.md#contract) can report its own. Images and other
elements without text align their bottom edge. Taffy aligns baselines across a row
only: in a column, `BASELINE` acts like the start.

## Other layout properties

`.layout(...)` exposes the full Taffy Style, including aspect ratios, the distribution
of wrapped lines (`align_content`), percentage spacing and grid configuration. A
row/column can select Display::Grid through that escape hatch; `stack` itself manages
its direct in-flow children's cell placement.

## Reading the window size

```rust
let narrow = cx.window_size()[0] < 720.;
```

`ViewContext::window_size` returns the logical width and height that the host
prepares the placement at: the window in the native host, the canvas on the web and
the size given to `TestUi`. A view that reads it is evaluated again when the size
changes, before that frame is laid out, so no frame shows a layout for the old size.
Views that do not read it are not evaluated again. Two windows showing one entity
each see their own size.

While a window is dragged, a view that reads the size is evaluated for every new
size. Read it in a small component, not in a root view that describes everything.

## Containers: content chosen from its own size

A container builds its content from the size its parent gives it. The same row can
be compact in a narrow dock and full in a wide window:

```rust
impl View for Signals {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        virtual_list(self.rows.len(), 28., &self.scroll, cx, |index| {
            cx.container_width(
                |width| width < 320.,
                move |this, compact, cx| {
                    let signal = &this.rows[index];
                    let line = row().child(label(signal.name.clone()));
                    if *compact {
                        line
                    } else {
                        line.child(label(signal.unit.clone())).child(signal.trend(cx))
                    }
                },
            )
        })
    }
}
```

| Method | Selects from | Size of the container |
| --- | --- | --- |
| `cx.container_width(select, build)` | the content-box width | the width ignores the content, the height follows it |
| `cx.container_size(select, build)` | the content-box `[width, height]` | neither axis depends on the content |

The first closure reduces the size to the value that the content depends on. The
second describes the content for that value. It gets the current view state, so
closures capture keys or indices rather than data. Both closures are `'static`.

`build` runs again only when the selected value changes, when the view around it is
evaluated, or when something `build` read changes. Select a breakpoint or a rounded
size where possible. With `|width| width` the content is rebuilt for every pixel of
a drag; with a breakpoint, only when the width crosses it.

### Sizing a container

Content never widens a container, so its width has to come from outside. The
defaults are `fill_width()`, and also `fill_height()` for `container_size`. Change
them with the sizing builders on the returned element:

- Beside siblings in a row, use `.flex_grow(1.).flex_basis(0.)`.
- A parent that shrinks to fit its content gives a container only the width of its
  other children, or zero. Give the parent or the container a width.
- `container_size` in a parent without a definite height is zero high. Set a height.

Debug builds log a warning through the `log` facade, once per container, when a shown
container has content but no width, or no height for `container_size`. A container that
is closed on purpose, with a zero size on itself or on an element around it, is left
out.

A container with a definite height passes it on, so content can use `fill_height()`.
Content that is larger than its container overflows it, as in other elements. Row
slots of virtual lists, split panes, docked panels and popovers with a width all
provide a definite width.

### When content is built

Containers settle inside `Ui::prepare`, before bounds, scroll offsets and measured
row heights are published:

1. The tree is laid out. New containers are empty, others hold their previous content.
2. The outermost containers whose value changed, or whose builder is new, are built.
3. The layout is brought up to date. If that affects further containers, repeat.

`build` therefore only sees sizes that were just laid out, and no painted frame, the
first included, shows content for another size. A container is normally built at most
once per preparation. Each level of nesting that has to be built adds one layout
pass. A resize that changes no value costs one layout and one `select` per container.
An idle preparation checks each container for changes and does nothing else. Views
without containers skip all of this.

One case has no stable answer. Content height can change the width of its own
container through a wrapping column or an aspect ratio. A container that would be
built a fourth time for this reason keeps its content, laid out at its actual size,
until the next layout. Preparation succeeds, and idle frames do not change it. Set
the width, or use `container_size`, to remove the feedback.

Between frames, text events update the content for the last laid-out size, as they do
for other views. Containers below a `Display::None` element, such as the hidden tabs
of `TabContentPolicy::KeepMounted`, are built when they are shown.

### State and identity

The content is a separate placement of the same view. Listeners reach the view as
usual. `use_state` and `animate` inside `build` belong to the container and last as
long as it does, whichever variant is shown. Compact and full variants reconcile like
two descriptions of one view: give shared elements the same keys and structure to keep
their focus and editing state. State read only inside `build` rebuilds only that
container.

An owner that changes on every step of a splitter drag rebuilds its containers on
every step. `build` reads the owner and may capture data, so RXUI cannot tell that the
content would stay the same. Put the panes or rows in their own entities to avoid that.
The [performance report](performance/containers.md) has the cost of both.

## Stacked and positioned content

```rust
stack().size(400., 240.)
    .child(column().fill_width().fill_height().background(ThemeColor::Surface))
    .child(button("Close").absolute().top(8.).right(8.).z_index(1))
```

In-flow children occupy the same cell; their maximum intrinsic extents determine
natural size, subject to parent constraints, padding and alignment. Absolute
children do not contribute intrinsic size. Default stack child alignment is start
on both axes. `align_items` controls vertical placement and `justify_items`
controls horizontal placement; `align_self`/`justify_self` override those axes for
one child. Stretch alignment remains available explicitly. Ordinary parent sizing
rules still apply, including percentage sizes and flex distribution.

`.absolute()` removes an element from flow. `left`, `right`, `top` and `bottom`
anchor it in its Taffy containing block. `.inset(value)` sets all four edges;
auto-sized children stretch between opposite edges. Explicit dimensions retain
Taffy's over-constrained sizing behavior. `.relative()` restores flow participation;
insets offset the visible placement while preserving its flow slot. These are
layout operations, not paint-only transforms: changes can run layout and reflow text.
Absolute placement works inside rows/columns as well as stacks.

A flex column normally stretches its children horizontally. For natural stack
width inside that column, use `stack().align_self(AlignSelf::START)`. Center
its label with `align_self(CENTER)`/`justify_self(CENTER)` on the label. Otherwise
the label centers over the stretched cell, while a fixed-width background child
can remain aligned at the start of that larger cell.

## Three orders, each with a purpose

The retained child list and semantic children remain in description order.
Tab/Shift-Tab follow that order, preserving compatible keyed identities and focus.
`Ui::elements()` instead iterates paint order. Sibling `z_index(i32)` values sort
ascending; equal values keep description order, so later siblings appear above
earlier ones. Each complete child subtree paints atomically relative to its
siblings. A grandchild cannot use a high z value to escape its parent's position
among sibling subtrees. The parent background/border paints before its children;
negative z values order siblings and do not place children behind that background.

Changing z rebuilds retained paint order but does not alter Taffy geometry, run
text measurement, resolve styling or invalidate prepared glyph resources. Z order
has no automatic effect on keyboard or accessibility navigation. When all z values
are zero, paint order reuses the description-order storage. When z is active, a
separate vector stores paint order; sorting occurs on ordering changes, not idle
preparation. No render target or additional pass is allocated for stacking/z order.

## Overlay pointer and focus policy

Pointer targeting uses reverse paint order, clipped to the viewport and ancestor
clips. Controls and elements with pointer listeners/cursors or explicit focusability
receive pointer input by default. Disabled controls still cover
lower controls rather than forwarding clicks through them. Passive content passes
clicks through unless explicitly blocking:

- `PointerEvents::Auto`: ordinary controls receive input; passive content is transparent.
- `PointerEvents::None`: ignore the complete subtree for pointer and wheel targeting.
- `PointerEvents::Block`: this clipped border box blocks lower content; its children
  can still receive input. Hit areas are rectangular, independent of texture alpha.

These policies do not disable keyboard/assistive navigation. For an overlay that
owns interaction, mark its background subtree `.inert(true)` and use a blocking
foreground/scrim:

```rust
stack().fill_width().fill_height()
    .child(background.inert(show_overlay))
    .child(overlay.absolute().inset(0.).z_index(100)
        .pointer_events(PointerEvents::Block))
```

An inert subtree keeps painting, geometry, state and identity but receives no
pointer, keyboard or assistive input and is excluded from semantics. Retained
focus/capture is cleared; active preedit is cancelled before layout so committed
text and geometry remain coherent. Inertness belongs to the placement and
propagates through entity-backed components, without disabling a separately placed
instance of the same entity. Restoring the subtree does not automatically restore
focus. Use conditional children to show/hide overlays; this is a foundation for
modal controls, not an automatic dialog lifecycle, focus-return or portal system.
Wheel targeting follows paint order and pointer policy; motion may still bubble
through scroll ancestors of the selected subtree.

## Compositing boundary

Stack, z order and inertness add no offscreen storage. `.opacity(alpha)` now
provides true subtree opacity through reusable isolated layers when alpha is
between zero and one. Native hosting records the extra passes automatically;
custom hosts use `UiPainter::compose` with their own frame and destination pass.
See [the composition contract](compositing.md) for alpha, bounds, caching and cost.
Images and application framebuffers retain their explicit preparation/rendering
contract. A clipping container clips its descendants to its content box. A
scrolling container follows the CSS scrollport model instead: it clips at its padding
box, so content scrolls under the padding rather than vanishing at the content edge,
and its end padding is part of the scroll range. With corner radii either clip is
rounded; hit testing stays rectangular. General
subtree transforms and filters are separate future work.

## Examples and verification

```sh
cargo run -p rxui --example layout_window --features native --locked
```

[The standalone example](../crates/rxui/examples/layout_window.rs) includes a fixed
sidebar, a flexible/scrollable body, natural stacks, anchored cards, z changes and
a blocking overlay with an inert background. It owns its application/window code.

Behavior tests cover sizing, min/max/percent/flex helpers, natural sizing across
component boundaries, alignment, positioning, stable identity/geometry across z
changes, separate focus/semantic order, clipped blockers, pointer transparency,
disabled-control coverage, inertness, preedit cancellation and invalid values/retry.
A GPU readback test verifies scoped paint ordering and ancestor/caller clipping.
The [performance report](performance/layout.md) records workload boundaries and
CPU measurements. Native validation captures are linked there.

## Scroll areas and split panes

A `scroll_y` container in a column shrinks to the space its siblings leave, and so
does a `scroll_x` container in a row. A fixed size along that axis, such as
`height(240.)`, stays as it is, and an explicit `flex_shrink` always wins. Add
`flex_grow(1.)` to also fill the space when the content is short.

`scroll_area` wraps a bounded viewport in stable scrollbar gutters. `split_row`/
`split_column` use constrained flex allocation with a retained divider; positions
are controlled by the application through resize proposals. Both pane minima stay
nonnegative when the parent shrinks; below their total the root clips overflow.
See [interaction.md](interaction.md) for sizing, input, handles and accessibility.
