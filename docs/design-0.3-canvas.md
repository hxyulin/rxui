# Canvas for 0.3

An application draws its own shapes with `ui.canvas`. The trial in `crates/rxui-slice` has all of
this, unless a section says otherwise. It works on Metal and wgpu. With the CPU backend it works
well for changes of a few shapes. A chart that scrolls in each frame is expensive there.

```rust
ui.canvas(|this: &Chart, c| {
    let [w, h] = c.size();
    let plot = Plot::new([40., 10., w - 50., h - 40.], 0. ..100.);
    for mark in [0., 50., 100.] {
        let y = 10. + (h - 40.) * (1. - mark / 100.);
        c.line([40., y], [w - 10., y], Stroke::new(1., GRID).flat());
        c.text([34., y], mark, Lettering::new(11., GRAY).align(Align::End, Align::Center));
    }
    c.series(&this.heat, &plot, Stroke::new(1.5, RED));
    c.with(Transform::offset(w / 2., h / 2.) * Transform::rotation(this.yaw.get()), |c| {
        c.arc([0.; 2], 30., 0. ..2., Stroke::new(4., AMBER));
        c.target(1, |c| c.disk([0.; 2], 4., AMBER));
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

The scene gets four kinds of instances. They have the 48 bytes of the others, and use the same
shader and the same draw call.

| Kind | Shape | Coverage of a pixel |
| --- | --- | --- |
| Line | Two ends, a width, round or flat ends | Distance to the segment |
| Arc | Center, radius, angles, a width, round or flat ends | Distance to the arc |
| Path | Up to 256 points, a fill and an outline | Distance to the nearest edge, and the even-odd rule |
| Series | Samples at equal steps, a scale and an offset | Distance to the nearest segment |

A circle, a disk and a ring are boxes with a radius already. Text is glyphs already.

The coverage is the distance in pixels, cut to one pixel around the edge. A line that is thinner
than a pixel gets paler instead.

The nearest segment decides, so the segments of a path or series never lie on top of each other.
Joins are round, and a color with alpha is even at each join.

A path that crosses itself is filled by the even-odd rule. The first trial used the winding number.
Its inner edges have the inside on both sides, so the distance to them gave visible seams.

### Points are in the instance buffer

A path or series needs its points. They follow its instance in the same buffer, in entries of the
kind `Empty`, which draw nothing. An entry has room for eleven numbers.

The fragment shader reads these entries. So the wgpu backend binds the instance buffer as storage
for the fragment stage too. WebGL2 has no such buffers, so a canvas needs WebGPU in a browser.
The shaders do not draw a shape whose points are not all in the buffer.

So rooms, partial writes, full writes and the buffers of three frames work as for a text. No
backend gets another buffer. A new sample writes the entry with its number and the entry with the
state of the ring.

### What was not chosen

- **One instance for each segment.** Neighbors overlap at each join, so a color with alpha gets
  dots. A scrolling chart writes all instances again.
- **Triangles from the CPU.** Edges between two triangles show in smooth pictures. Each change of
  the scale needs new triangles, and the CPU backend would need a second way to draw.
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

`plot.jump(100)` is the cheap way. A full chart then moves by 100 samples at once, and has free
space at its right until the next jump. The other 99 samples only add to the line.

- **Moving pixels** works only if the step is a whole number of pixels, and if nothing behind the
  chart stays in place. Grid lines and a background with a border do stay. So it was not built.
- **The minimum and maximum of each pixel column** pays with many samples per pixel. The chart below
  has two. It was not built, so the cost of a full redraw grows with the number of samples.

## Costs

`cargo run --release -p rxui-slice --example canvas_cost` measures a chart with four lines of 2,000
samples and axes in a window of 1100 by 520. The numbers are millions of instructions for a whole
frame on an Apple computer, at a scale of 1 and of 2.

| Change | CPU | Metal | wgpu |
| --- | --- | --- | --- |
| Nothing | 0.02 / 0.02 | 0.29 / 0.31 | 0.46 / 0.46 |
| One sample | 0.23 / 0.45 | 0.30 / 0.31 | 0.82 / 0.82 |
| One sample for each line | 0.26 / 0.50 | 0.30 / 0.31 | 1.03 / 1.02 |
| The same, and the chart scrolls | 10.2 / 22.7 | 0.30 / 0.31 | 1.03 / 1.02 |
| The same, with `jump(100)` | 0.36 / 0.73 | 0.30 / 0.31 | 1.03 / 1.02 |
| Another range of values | 10.2 / 22.5 | 0.41 / 0.42 | 0.85 / 0.85 |
| HUD, one arc | 0.19 / 0.50 | 0.30 / 0.31 | 0.79 / 0.79 |
| HUD, compass and map turn | 5.0 / 14.2 | 0.33 / 0.34 | 0.82 / 0.82 |

The row with `jump(100)` is a mean over 200 frames, so it has two jumps. A frame with a jump costs
as much as one that scrolls.

The time of the GPU is not in these numbers. On Metal it was 0.25 to 0.64 ms for a frame of the
chart, and up to 0.05 ms for the HUD. Each pixel of a chart looks at the segments near it, so a line
with many samples per pixel or a great width costs more. Slow GPUs were not measured.

The CPU backend draws a series column by column. It needs about 1,000 instructions for each segment.

## What runs again

The closure runs again as a whole when a value that it read changes, or when the size changes. It
gives a list of shapes. Only shapes that differ change pixels with the CPU backend.

A property of a single shape that follows a value would need a binding for each shape. That is more
memory and more ways to write the same thing. Two canvases above each other do the same.

`c.with(Transform::rotation(angle), |c| ...)` transforms the shapes inside. It changes their points,
so no table and no shader knows about rotation. The closure runs again for a new angle. This costs
about 0.03 M instructions for the HUD, without the drawing. So a transform that changes without the
closure was not built.

Text moves and scales with a transform, but does not rotate. A rectangle that rotates is a path, and
has no round corners. A series does not rotate either: a rotation moves only the left top corner of its area.

## Clips, size and hits

The canvas cuts at its own area. A series cuts at the area of the chart.

`c.size()` gives the size. A canvas never changes the layout. Without a size of its own, it takes
the room there is.

`c.target(number, |c| ...)` names shapes. A pointer event of the canvas then has the topmost target
under the pointer. A line counts as at least 8 pixels wide. Text and series are no targets.
`plot.sample_at(&series, x)` finds the sample under the pointer.

## An own GPU pipeline

The trial does not build this. A backend for the CPU has no device to share. An application with its
own pipeline has two ways:

1. It asks for the GPU instead of `Auto`, and gets an error if there is none.
2. It draws into an image, and shows this image as it shows a video. This works with each backend.
   With the CPU backend, the image has to come back from the GPU.
