# Canvas for 0.3

An application draws its own shapes with `ui.canvas`. `crates/rxui-core` has all of
this, unless a section says otherwise. It works on Metal, on wgpu with WebGPU and WebGL2, and with
the CPU backend. A chart that scrolls in each frame is the most expensive case for the CPU.

```rust
ui.canvas(|this: &Chart, c| {
    let [w, h] = c.size();
    let plot = Plot::new([40., 10., w - 50., h - 40.], 0. ..100.);
    for mark in [0., 50., 100.] {
        let y = 10. + (h - 40.) * (1. - mark / 100.);
        c.line([40., y], [w - 10., y], Stroke::new(1., GRID).flat());
        c.text([34., y], mark, TextStyle::new(11., GRAY).align(Align::End, Align::Center));
    }
    c.series(&this.heat, &plot, Stroke::new(1.5, RED));
    c.transformed(Transform::offset([w / 2., h / 2.]) * Transform::rotation(this.yaw.get()), |c| {
        c.arc([0.; 2], 30., 0. ..2., Stroke::new(4., AMBER));
        c.target(1, |c| c.fill_circle([0.; 2], 4., AMBER));
    });
})
.on_pointer_down(|this, event, _| this.pressed.set(event.target));
```

## What it has to do

- Draw a line chart with thousands of points, and take a new sample for little work.
- Draw the arcs, crosshair, ticks and rotated lines of a HUD.
- Give the same picture with the CPU backend, Metal and wgpu.
- Cost nothing in a window without a canvas.

## Primitives

The canvas uses six kinds of 48-byte instances. Adjacent triangles sharing an image
and mip levels use one draw. The other primitives can share a draw call.

| Kind | Shape | Coverage of a pixel |
| --- | --- | --- |
| Line | Two ends, a width, round or flat ends | Distance to the segment |
| Arc | Center, radius, angles, a width, round or flat ends | Distance to the arc |
| Path | Up to 256 points, a fill and an outline | Distance to the nearest edge, and the even-odd rule |
| Triangle | Three positions and three paints | Pixel centers, with linear interpolation of premultiplied colors |
| Textured triangle | Three positions and three normalized UVs | Bilinear image sampling |
| Series | Samples at equal steps, a scale and an offset | Distance to the nearest segment |

For round strokes above 256 points, the canvas tries to remove detail within 0.15
display pixels. Picking uses the same reduced contour. Call `stroke.preserve_points()`
to retain every vertex. Lyon tessellates contours that still exceed the limit,
as well as strokes with bevel or miter joins. A one-pixel fringe smooths the
silhouette. The CPU follows the GPU top-left rule so adjacent triangles blend
a shared edge once. A self-intersecting stroke can overlap itself. Filled paths
use the even-odd rule.

A filled circle and a ring are boxes with a radius already. Text is glyphs already.

The coverage is the distance in pixels, cut to one pixel around the edge. A line that is thinner
than a pixel gets paler instead.

For analytic paths and series the nearest segment decides, so their segments never lie on top of each other.
Joins are round, and a color with alpha is even at each join.

A path that crosses itself is filled by the even-odd rule. The first trial used the winding number.
Its inner edges have the inside on both sides, so the distance to them gave visible seams.

### Points are in the instance buffer

A path or series needs its points. They follow its instance in the same buffer, in entries of the
kind `Empty`, which draw nothing. An entry has room for eleven numbers.

For analytic strokes of 32 or more points the retained buffer includes an 8 × 8
grid. Each cell has a mask of nearby segment groups. The shader tests just these
groups at display scales of 1× and above. At smaller scales, the smoothing region
can extend beyond the grid padding, so the shader tests the whole stroke.
The builder represents each segment’s covered cells in one 64-bit word. It
combines these words for each group before writing the cell masks.

Dense round strokes can reuse their local points after simplification. The
canvas compares the original coordinates byte for byte with the previous
drawing at the same position in the list of reduced paths. The effective
scale must match too. Each canvas retains at most 1 MiB of coordinate data
for this cache. A miss runs the full reduction, comparing four points at a
time on long spans. Ties still select the earliest point.

The fragment shader reads these entries. So the wgpu backend binds the instance buffer as storage
for the fragment stage too. The shaders do not draw a shape whose points are not all in the buffer.

So rooms, partial writes, full writes and the buffers of three frames work as for a text. No
backend gets another buffer. A new sample writes the entry with its number and the entry with the
state of the ring.

### WebGL2 reads the points from a texture

WebGL2 has no storage buffers. There the wgpu backend keeps the instances a second time, in a
texture with three texels of four floats for each instance. The tables of the scene are textures on
WebGL2 too. The shader is the same, except for the functions that read from buffers or textures.

The GPU copies the changed instances from the vertex buffer to the texture, before it draws. The
texture appears with the first path or series of a window. A window without one has no such texture
and no copies.

The texture has 512 instances in a row. WebGL2 promises at least 2,048 rows, which is room for
1,048,576 instances of a window. A path or series beyond the room of the device is wrong.

One way for all of wgpu would be simpler, but it costs too much. On the same Apple computer, a
changed frame took 0.11 to 0.45 million instructions more with the texture than with the storage
buffer. For one more sample that is 16 %, and for four charts 34 %. So the storage buffer stays
where there is one.

Two other ways were not chosen:

- **An instance for each segment, only on WebGL2.** It has the dots described below, so the picture
  would differ between browsers.
- **The CPU backend in each browser without WebGPU.** The canvas would work. But the page has one
  thread for it, and a chart that scrolls takes several threads elsewhere.

### What was not chosen

- **One instance for each segment.** Neighbors overlap at each join, so a color with alpha gets
  dots. A scrolling chart writes all instances again.
- **Coverage by area for polygons.** It is more exact at sharp corners. But a GPU needs a compute
  pass or an image from the CPU for it. The distance is wrong by a part of one pixel at a corner.
- **A path as an image in the glyph texture.** It works for icons that stay the same. A shape
  that changes in each frame fills the texture.
- **A buffer of points beside the instances.** It needs its own ranges, growth and versions in
  three backends, for the same bytes.

## Series

`Series` is a ring of up to 1,048,576 numbers. It is a value like others: a clone is another handle,
and a canvas follows it.

A `Plot` has an area and the values at the bottom and the top. The size of the ring fills the width.
Until the ring is full, new samples appear at the right of the last one. After that the chart
scrolls. A number that is not finite is a gap. A single sample between two gaps is not visible.

A new sample does not run the closure. It writes two entries: the one with its number, and the one
with the state of the ring.

- On a GPU the whole window is drawn again anyway, so scrolling needs no more instructions.
- On the CPU, a sample that is added changes a strip as high as the chart and a few pixels wide.
- On the CPU, a chart that scrolls changes everywhere, and all its lines are drawn again.

### Scrolling with the CPU backend

The CPU backend draws a series column by column:

1. It finds the segments near a column of pixels once for each frame. All threads share the result.
2. It fills the pixels that a segment covers completely, without a distance for each pixel.
3. It computes distances only at both ends of this run, for four rows at once.

Several threads share the changed rows of a window, also when several charts change.

The goal was less than 3 million instructions for the chart below at a scale of 1, and less than 7
million at 2. It was not reached. The chart needs 8.2 and 18.1 million, which is a fifth less than
before. At a scale of 1, about 43,000 pixels at the edges of the lines are partly covered. Finding
the segments, the background and the mixing of these pixels would take about 4 million, even if the
distances were free. This is an estimate from a profile.

`plot.scroll_step(100)` is the cheap way. A full chart then moves by 100 samples at once, and has free
space at its right until the next jump. The other 99 samples only add to the line.

`plot.from_right()` shows the newest sample of a series that is not full at the right too. Without
it, the line starts at the left. `series.snapshot()` copies a series with the numbers of its samples,
for example to freeze a chart. A clone is only another handle.

- **Moving pixels** works only if the step is a whole number of pixels, and if nothing behind the
  chart stays in place. Grid lines and a background with a border do stay. So it was not built.
- **Keeping the coverage of the last frame** and moving it needs a step that is a whole fraction of
  a pixel. The width of a chart rarely gives one. So it was not built.
- **The minimum and maximum of each pixel column** save nothing in the chart below, which has two
  samples for each pixel at a scale of 1 and one at 2. With more samples, step 2 fills the same
  pixels, and the picture stays exact. So it was not built.

## Costs

`cargo run --release -p rxui --example canvas_cost` measures a chart with four lines of 2,000
samples and axes in a window of 1100 by 520. The numbers are millions of instructions for a whole
frame on an Apple computer, at a scale of 1 and of 2.

| Change | CPU | Metal | wgpu |
| --- | --- | --- | --- |
| Nothing | 0.02 / 0.02 | 0.29 / 0.29 | 0.46 / 0.46 |
| One sample | 0.22 / 0.43 | 0.30 / 0.30 | 0.82 / 0.81 |
| One sample for each line | 0.25 / 0.47 | 0.30 / 0.30 | 1.03 / 1.02 |
| The same, and the chart scrolls | 8.2 / 18.1 | 0.30 / 0.31 | 1.03 / 1.02 |
| The same, with `scroll_step(100)` | 0.33 / 0.66 | 0.30 / 0.30 | 1.03 / 1.02 |
| Another range of values | 8.3 / 18.0 | 0.41 / 0.41 | 0.85 / 0.85 |
| Four charts scroll | 24.4 / 48.9 | 0.32 / 0.32 | 1.33 / 1.32 |
| HUD, one arc | 0.14 / 0.29 | 0.30 / 0.30 | 0.79 / 0.79 |
| HUD, compass and map turn | 1.8 / 4.7 | 0.33 / 0.33 | 0.82 / 0.82 |

The row with `scroll_step(100)` is a mean over 200 frames, so it has two jumps. A frame with a jump costs
as much as one that scrolls.

The four charts have the shape of a real dashboard: eight lines of 5,000 samples in a window of 1440
by 1000. Each line gets eight samples in each frame, and all charts scroll.

The CPU backend uses up to four threads. The median time of a whole frame decides if a dashboard
reaches 120 frames per second, which leaves 8.3 ms:

| Change | CPU | Metal, with the time of the GPU |
| --- | --- | --- |
| The chart scrolls | 0.25 / 0.38 ms | 0.46 / 0.59 ms |
| Four charts scroll | 0.68 / 1.13 ms | 0.57 / 1.39 ms |
| HUD, compass and map turn | 0.08 / 0.21 ms | 0.15 / 0.16 ms |

So four charts take a seventh of the time at a scale of 2. The CPU column leaves out the way of the
picture to the screen. This is a fast computer. Slow CPUs and GPUs were not measured.

Each pixel of a chart looks at the segments near it, so a line with many samples per pixel or a
great width costs more.

### CAD outlines

```sh
RXUI_FRAMES=100 RXUI_BACKENDS=CPU,Metal cargo run --release -p rxui --example canvas_cost -- CAD
```

The drawing has 200 gear outlines with 50 or 500 input edges each. The cursor
changes only the overlay. Panning translates both retained layers. The
`rebuild` case rotates the drawing, which changes every transformed point
but keeps the original contours. The `deform` case alternates two precomputed
sets of points so every contour changes each frame. Neither case includes
CAD parsing, model generation or 3D rendering.

The benchmark ran offscreen on an Apple M5 Max at 2× in a 1100 × 520 logical
window. All three builds used the same benchmark. Each ran six times, once
in each ordering of the builds, with 40 warmup frames and 100 measured frames
per case. Entries are medians of the six run medians in microseconds, rounded
to the nearest µs. The three versions are the painter before the stroke grid
(`c40c94c5`), the first retained grid (`3572e56e`) and the optimized builder
(`92cc851d`).

The last timing column in the tool measures the view update and frame
construction before drawing. These are the construction times on the CPU
backend.

| Edges | Change | Before grid | First grid | Optimized |
| --- | --- | ---: | ---: | ---: |
| 10k | Rotate | 30 | 62 | 46 |
| 10k | Deform | 29 | 62 | 45 |
| 100k | Rotate | 1027 | 1095 | 118 |
| 100k | Deform | 1037 | 1105 | 913 |

Whole-frame times include rendering and waiting for GPU completion.

| Backend | 100k edges | Before grid | First grid | Optimized |
| --- | --- | ---: | ---: | ---: |
| CPU | Cursor | 6 | 6 | 5 |
| CPU | Pan | 943 | 936 | 926 |
| CPU | Rotate | 2248 | 2312 | 1327 |
| CPU | Deform | 2044 | 2101 | 1911 |
| Metal | Cursor | 540 | 305 | 350 |
| Metal | Pan | 544 | 290 | 428 |
| Metal | Rotate | 1545 | 1529 | 564 |
| Metal | Deform | 1533 | 1700 | 1592 |

Short Metal pan runs varied widely. A separate test alternated the first
grid and optimized builds for eight runs each, with 1000 measured frames
per run. Median pan time was 284 µs and 289 µs respectively. Both spent 2 µs
building the frame and wrote zero new geometry instances.

The 10k drawing uses short strokes. It still pays for building the grid.
The 100k drawing also benefits from reusing simplified points during rotation.
For panning, use layer translation so the grid and transformed points stay
in the instance buffer.

### Checking the 100k drawing after consolidation

On 2026-12-29 an M5 Max with Rust 1.101.0 ran `cb9d03d2` and `46c783ae` in alternating order.
The test deformed 100,000 edges at 2× scale on Metal. A high p95 in a short run prompted
four runs per revision with 300 measured frames each. These are medians across the runs.

| Frame time in µs | Before | After |
| --- | ---: | ---: |
| Median | 1,193 | 1,194 |
| p95 | 1,222.5 | 1,227.5 |
| Median construction time | 850 | 851 |

To repeat, run this on each revision, reverse the order for each pair and use the 2× line.

```sh
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 RXUI_FRAMES=300 RXUI_BACKENDS=Metal \
  cargo run --locked --release -p rxui --example canvas_cost -- "CAD 100k deform"
```

### Very many boxes with the CPU backend

A timeline in a dashboard shows 44 strips with 81,000 boxes in one list. The boxes start between two pixels. Millions
of instructions per frame, with all threads:

| Change | Before | Now | Metal |
| --- | --- | --- | --- |
| The list scrolls by 3 pixels | 313 | 33 | 0.3 |
| New events, so the time moves (33,000 boxes) | 102 | 57 | 13 |
| Zoom with all boxes in view | 235 | 134 | 33 |

- **Scrolling** moves the pixels now, also for boxes between two pixels. What is left is one look at each box,
  about 400 instructions, to find those that do not move with the others.
- **New events and zoom** write all boxes again, and each one looks different. The core and the application need
  12 and 34 million of this. A box takes about 1,200 instructions to draw.
- **If the time moves by whole pixels,** put the canvas into something that moves, instead of drawing all shapes at
  another place. RXUI does not find out that all shapes of a new list moved in the same way.
- **Merge what is in one pixel column** before `fill_rect`. RXUI does not skip hidden boxes: most are half transparent
  or do not cover the ones before them, and to look for the others costs more than to draw them.

## What runs again

The closure runs again as a whole when a value that it read changes, or when the size changes. It
gives a list of shapes. Only shapes that differ change pixels with the CPU backend.

A property of a single shape that follows a value would need a binding for each shape. That is more
memory and more ways to write the same thing. Two canvases above each other do the same.

`c.transformed(Transform::rotation(angle), |c| ...)` transforms the shapes inside. It changes their points,
so no table and no shader knows about rotation. The closure runs again for a new angle. This costs
about 0.03 M instructions for the HUD, without the drawing. So a transform that changes without the
closure was not built.

Text moves and scales with a transform, but does not rotate. A rectangle that rotates is a path, and
has no round corners. A series does not rotate either: a rotation moves only the left top corner of its area.

## Clips, size and hits

The canvas cuts at its own area. A series cuts at the area of the chart.
Nested `clipped` and `clipped_path` calls intersect for drawing and picking.
A path clip uses the even-odd rule. When a clip has at least nine entries
(counting each contour header and each edge), RXUI scan-converts its intersection
to an 8-bit mask. Unchanged clip tables preserve the mask. The CPU reads its
bytes directly. The GPU table packs two bytes into each float for WebGL2.
The per-window mask budget is 4 MiB before packing. Simpler clips and those
beyond the budget use edge tests at each pixel.

`c.size()` gives the size. A canvas never changes the layout. Without a size of its own, it takes
the room there is.

`c.target(number, |c| ...)` names shapes. A pointer event of the canvas then has the topmost target
under the pointer. A line counts as at least 8 pixels wide. Text and series are no targets.
`plot.sample_at(&series, x)` finds the sample under the pointer. It does not follow the series,
because a new sample would then draw the whole canvas again. A canvas that shows the sample calls
`series.samples()` too. Debug builds warn if the canvas shows an old one.

## An own GPU pipeline

A desktop application can [draw into a wgpu texture](images.md#a-wgpu-viewport-inside-a-desktop-window)
and show a snapshot in a canvas. The CPU backend reads back the pixels when needed.
An engine that owns the render pass can also [embed the UI](embedding.md) on its own device.

### Metal submissions

A Metal scene belongs to the backend that first drew it. A different backend needs a fresh scene.
When an upload reaches a busy glyph atlas, Metal rotates to a free buffer.
It copies the rectangle covering missed uploads before writing the new glyphs.
A fresh buffer copies only the bounds of past uploads. Each texture pools up to three buffers
during a burst and releases spares after three more submissions without uploads.
Submitted commands retain any displaced buffers. A public frame may sample any texel,
including empty space that the engine will use later. An atlas reset flag alone cannot protect it.
