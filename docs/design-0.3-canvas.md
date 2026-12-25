# Canvas for 0.3

An application draws its own shapes with `ui.canvas`. This is the design before the trial in
`crates/rxui-slice`. The sections below change with what the trial shows.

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
| Path | Up to 256 points, a fill and an outline | Distance to the nearest edge, and the winding number |
| Series | Samples at equal steps, a scale and an offset | Distance to the nearest segment |

A circle, a disk and a ring are boxes with a radius already. Text is glyphs already.

The coverage is the distance in pixels, cut to one pixel around the edge. A line that is thinner
than a pixel gets paler instead.

The nearest segment decides, so the segments of a path or series never lie on top of each other.
Joins are round, and a color with alpha is even at each join.

### Points are in the instance buffer

A path or series needs its points. They follow its instance in the same buffer, in entries of the
kind `Empty`, which draw nothing. An entry has room for eleven numbers.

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

`Series` is a ring of numbers with a fixed capacity. It is a value like others: a clone is another
handle, and a canvas follows it.

A chart gives it an area and the values at the bottom and the top. The capacity fills the width.
Until the ring is full, new samples appear at the right of the last one. After that the chart
scrolls. A number that is not finite is a gap.

A new sample does not run the closure. It writes two entries.

- On a GPU the whole window is drawn again anyway, so scrolling costs no more than appending.
- On the CPU, a sample that is added changes a strip as high as the chart and a few pixels wide.
- On the CPU, a chart that scrolls changes everywhere. Pixels can only be moved if the step is a
  whole number of pixels, and what is behind the chart must not move. The trial has to show what
  drawing it again costs.

## What runs again

The closure runs again as a whole when a value that it read changes, or when the size changes. It
gives a list of shapes. Only shapes that differ change pixels with the CPU backend.

A property of a single shape that follows a value would need a binding for each shape. That is more
memory and more ways to write the same thing. Two canvases above each other do the same.

A transform is an argument: `c.at(Transform::rotation(angle), |c| ...)`. It changes the points of
the shapes inside, so no table and no shader knows about rotation. The closure runs again for a new
angle.

## Clips, size and hits

The canvas cuts at its own area. A series cuts at the area of the chart.

`c.size()` gives the size. A canvas never changes the layout. Without a size of its own, it takes
the room there is.

`c.target(id, |c| ...)` names shapes. A pointer event of the canvas then has the topmost target
under the pointer.

## An own GPU pipeline

A backend for the CPU has no device to share. An application with its own pipeline has two ways:

1. It asks for the GPU instead of `Auto`, and gets an error if there is none.
2. It draws into an image, and shows this image as it shows a video. This works with each backend.
   With the CPU backend, the image has to come back from the GPU.
