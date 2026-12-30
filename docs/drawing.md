# Drawing

`ui.canvas` draws shapes with a function. The function runs again when something that it read changes.

```rust
use rxui::*;

struct Gauge {
    level: Value<f32>,
}

impl View for Gauge {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas(|this, c| {
            let [width, height] = c.size();
            let middle = [width / 2., height / 2.];
            let radius = width.min(height) / 2. - 8.;
            let level = this.level.get();
            let end = level * std::f32::consts::TAU;
            c.circle(middle, radius, Stroke::new(8., theme::CONTROL));
            c.arc(middle, radius, 0. ..end, Stroke::new(8., theme::ACCENT));
            let style = TextStyle::new(24., theme::TEXT).align(Align::Center, Align::Center);
            c.text(middle, format_args!("{:.0} %", level * 100.), style);
        })
        .width(120.)
        .height(120.)
        .accessibility_role(Role::Image)
        .accessibility_label("Level");
    }
}
```

The origin is the top left corner of the element. Angles are in radians.

| Entry | Draws |
| --- | --- |
| `line`, `polyline`, `arc` | Lines. `Stroke::new(width, color)` has round ends, and `.flat()` flat ones |
| `stroke_path`, `fill_path` | A contour of lines and quadratic or cubic Bézier curves |
| `fill_paths(paths, color)` | Compound even-odd fills with holes |
| `trace(points, stroke)`, `dashed_trace(points, stroke, &mut dash)` | Short analytic paths and lines for dense samples |
| `stroke_dashed(path, stroke, pattern, offset)` | Alternating ink and space measured along a curve |
| `fill_gradient_stops(rect, radius, gradient, stops)` | Additional colors between gradient endpoints |
| `rect`, `circle`, `polygon` | Outlines |
| `fill_rect`, `fill_circle`, `fill_polygon` | Surfaces |
| `fill_gradient(rect, radius, gradient)` | A rounded fill with `Gradient::right`, `Gradient::down` or `Gradient::radial` |
| `clipped_path(&path, \|c\| ..)` | Drawing and targets inside an even-odd contour |
| `textured_mesh(&image, vertices, indices)` | An image mapped onto triangles with normalized UV coordinates |
| `mesh(vertices, indices)` | Indexed triangles with a color at each vertex |
| `clipped(rect, \|c\| ..)` | Only the content and pointer targets inside the rectangle |
| `text(at, text, style)` | A short text |
| `lay_out(style, \|out\| ..)`, `text_line(at, &line)` | A line with several styles that knows where its letters are |
| `image(&image, rect, radius)` | An [image](images.md) |
| `series(&series, &plot, stroke)` | A curve with many samples |
| `transformed(transform, \|c\| ..)` | Its content, moved, turned or scaled. `a * b` joins two transforms |

Pass the whole line or polygon in one call. RXUI draws up to `Canvas::MAX_POINTS`
(256) points analytically for standard round strokes and fills. For longer round
strokes it first tries to reduce detail within 0.15 display pixels. This also
applies to picking. Use `stroke.preserve_points()` to keep every vertex.
Keep points in model coordinates and rotate with `c.transformed` to reuse the
previous reduction when the effective scale stays the same. For a pan, translate
a retained layer to skip rebuilding the geometry entirely.
Longer contours and custom joins use triangles with a one-pixel antialiased edge.
Very tight turns and self-intersecting translucent strokes can overlap.
See the [CAD measurements](design-0.3-canvas.md#cad-outlines) for the cost of each update.

For a stream of equally spaced samples, prefer `series` for incremental updates.

## Retained layers

Put expensive geometry and a moving overlay in separate layers. RXUI tracks each closure's
reads independently. A change to `cursor` below rebuilds only the second drawing.
A resize updates both. The renderer can still repaint pixels where the layers overlap.

```rust
use rxui::*;

struct Chart {
    cursor: Value<[f32; 2]>,
}

impl View for Chart {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas_layers().fill()
            .layer(|_, c| {
                let [w, h] = c.size();
                c.fill_gradient([0., 0., w, h], 8.,
                    Gradient::down(theme::SURFACE, theme::DIVIDER));
                let vertices = [
                    MeshVertex::new([0., h], theme::ACCENT),
                    MeshVertex::new([w * 0.6, 0.], theme::DANGER),
                    MeshVertex::new([w, h], theme::ACCENT),
                ];
                c.clipped([8., 8., w - 16., h - 16.], |c| {
                    c.target(1, |c| c.mesh(&vertices, &[0, 1, 2]));
                });
            })
            .layer(|s, c| c.fill_circle(s.cursor.get(), 4., theme::TEXT))
            .on_pointer_move(|s, e, _| s.cursor.set(e.local));
    }
}
```

The uppermost numbered shape under the pointer supplies `e.target`. An unnumbered
overlay lets a target below it through. Clips nest by intersection. A rotated rectangular clip uses
the axis-aligned bounds of its transformed corners. An empty clip skips its closure.

Each group of three mesh indices draws a triangle. Either winding works.
RXUI interpolates premultiplied colors in linear light. Adjacent triangles share
edges without double blending. Invalid triangles are skipped. Meshes work on CPU
and Metal with the default features and use the same API on WebGPU.

## Clipped images

Use `clipped_path` for curved or rotated boundaries. The contour follows the
current transform and clips every drawing command inside the closure. Nested
contours intersect. RXUI caches complex paths as 8-bit coverage masks.
The mask budget is four million pixels per window. Simple paths and clips
beyond the budget use direct edge tests. A rectangle is cheapest for a viewport.

```rust
use rxui::*;

fn patch(c: &mut Canvas, image: &Image) {
    let mut mask = CanvasPath::new([0., 0.]);
    mask.line_to([160., 0.]);
    mask.line_to([160., 120.]);
    mask.quadratic_to([80., 70.], [0., 120.]);
    mask.close();
    let quad = [
        TextureVertex::new([0., 0.], [0., 0.]),
        TextureVertex::new([160., 0.], [1., 0.]),
        TextureVertex::new([145., 120.], [1., 1.]),
        TextureVertex::new([15., 120.], [0., 1.]),
    ];
    c.clipped_path(&mask, |c| {
        c.fill_gradient([0., 0., 160., 120.], 0.,
            Gradient::radial(theme::SURFACE, theme::DIVIDER));
        c.textured_mesh(image, &quad, &[0, 1, 2, 0, 2, 3]);
    });
    c.stroke_path(&mask, Stroke::new(2., theme::ACCENT).join(StrokeJoin::Bevel));
}
```

UV coordinates go from the upper left `[0., 0.]` to the lower right `[1., 1.]`.
Each vertex clamps to that range. Filtering is bilinear, with affine interpolation
across each triangle. Consecutive triangles sharing the image and mip levels use
one draw. Use them for deformations and atlas regions. For large 3D
models with perspective, use an engine viewport. Raw meshes use pixel-center
coverage. Automatic silhouette smoothing applies to tessellated paths.

## Curves

Use a `CanvasPath` for a connector in a diagram, an easing curve or a filled area.
Try the [easing editor](../crates/rxui/examples/curves.rs) with `cargo run -p rxui --example curves`.
Drag either handle, then switch between CPU and GPU drawing on macOS. Native Metal works with the default features.

The path stores logical coordinates. You can keep it in the view and draw it at different scales.

```rust
use rxui::*;

fn ribbon(c: &mut Canvas) {
    let mut path = CanvasPath::new([12., 70.]);
    path.cubic_to([48., 70.], [80., 14.], [130., 14.]);
    path.line_to([130., 34.]);
    path.quadratic_to([90., 34.], [12., 90.]);
    path.close();
    c.target(1, |c| {
        c.fill_path(&path, Color::rgba(48, 172, 152, 80));
        c.stroke_path(&path, Stroke::new(2., theme::ACCENT));
    });
}
```

A fill joins the last point to the first and uses the even-odd rule. A stroke defaults to
round ends and joins. Use `.flat()` for butt caps, `.join(StrokeJoin::Bevel)`
for cut corners, or `.join(StrokeJoin::Miter(4.))` for sharp corners with a
limit. Corners beyond the limit become bevels. Call `close()` for a closed stroke.

The canvas chooses how many straight segments to draw from the curvature, transform
and display scale. Each curve gets up to 4,096 steps at extreme zoom.
Use separate paths for independent shapes.

## Projecting a face

Use `CanvasPath::transformed` when the two axes have different scales or meet at an
angle. The six numbers are the two projected axis vectors followed by the origin,
in SVG order. Here the same square can represent a face of a model at any angle.

```rust
use rxui::*;

fn draw_face(c: &mut Canvas, square: &CanvasPath, id: u32) {
    let projection = Affine::new([40., 12., -18., 24., 80., 50.]);
    let face = square.transformed(projection);
    c.target(id, |c| {
        c.fill_path(&face, theme::SURFACE);
        c.stroke_path(&face, Stroke::new(1., theme::ACCENT));
    });
}
```

You can also pass the array directly to `transformed`. The projection moves Bézier
controls before subdivision. Stroke widths and dashes use the projected coordinates.
An outer `c.transformed` still applies to the whole drawing, including the stroke.
Use `projection.apply(point)` for polygon or mesh vertices. To convert a pointer
to model coordinates, compose the maps in drawing order and call `inverse()`.
For example, `(Affine::from(camera) * projection).inverse()` includes the outer
camera transform. A face seen exactly edge-on has no inverse.

## SVG paths and dashes

Pass the SVG path's `d` attribute to `CanvasPath::from_svg`. Each move starts a
contour. Keep the returned paths in the view so parsing happens once.
`fill_paths` fills the contours together using the even-odd rule, which leaves
holes in this badge. SVG documents, CSS and paint attributes are outside this API.

```rust
use rxui::*;

fn badge(c: &mut Canvas, contours: &[CanvasPath]) {
    c.fill_paths(contours, theme::ACCENT);
    for path in contours {
        c.stroke_dashed(path, Stroke::new(1.5, theme::SURFACE).flat(), &[6., 3.], 2.);
    }
}

fn outline() -> Result<Vec<CanvasPath>, SvgPathError> {
    CanvasPath::from_svg("M4 4H92V60H4Z M32 32a16 16 0 1 0 32 0a16 16 0 1 0 -32 0Z")
}
```

The pattern alternates dash and gap lengths in logical pixels. The offset
advances into that pattern. Odd-length patterns repeat twice. An empty pattern
draws a solid stroke. Use flat ends when exact dash lengths matter.

## More gradient stops

Start with a two-color gradient. Give the additional stops as strictly increasing
positions between 0 and 1. Invalid stops skip the fill. The same API works with
`Gradient::right`, `Gradient::down` and `Gradient::radial`.

```rust
use rxui::*;

fn glow(c: &mut Canvas) {
    c.fill_gradient_stops(
        [0., 0., 100., 100.], 12.,
        Gradient::radial(Color::hex(0xfff4dd), Color::NONE),
        &[(0.3, Color::hex(0xffac46)), (0.8, theme::ACCENT.with_alpha(0.4))],
    );
}
```

Each pair of neighboring colors adds a band covering its own interval. The
bands share one draw and preserve translucent stops. A large radial fill with
many stops costs more because each band covers the same bounding rectangle.

## Charts

For irregular samples that change each frame, `trace` splits a round stroke into
short paths that share an endpoint. It keeps every sample. Translucent and
subpixel strokes retain a continuous contour so their joins stay even. For dense
measurements, first keep the extrema in each screen column.

```rust
use rxui::*;

fn traces(c: &mut Canvas, samples: &[[f32; 2]], reference: &[[f32; 2]]) {
    let pen = Stroke::new(1.5, theme::ACCENT);
    c.trace(samples, pen);
    let mut dash = Dash::new(6., 4.);
    c.dashed_trace(reference, pen.flat(), &mut dash);
}
```

Reuse the same `Dash` for successive segments of one trace. It carries the phase
around bends and across calls. Start a new one at a break in the data. Pass
each uninterrupted run in one call to join translucent dashes at bends.
The canvas clips long segments before splitting them. Hidden portions still
advance the pattern. If you cull samples yourself, call `dash.advance(length)`
for the skipped distance. A period smaller than one display pixel becomes a
continuous stroke with estimated average coverage.

Use `stroke_dashed` for curves and more complex patterns. `trace`,
`dashed_trace` and `Dash` are available after 0.3.0-rc.1.

A `Series` holds the newest samples, up to its capacity. A `Plot` says where they are. A new sample does not run the
function again.

```rust
use rxui::*;

struct Load {
    load: Series,
}

impl View for Load {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas(|this, c| {
            let [width, height] = c.size();
            for part in 1..4 {
                let y = height * part as f32 / 4.;
                c.line([0., y], [width, y], Stroke::new(1., theme::BORDER).flat());
            }
            let plot = Plot::new([0., 0., width, height], 0. ..100.).from_right();
            c.series(&this.load, &plot, Stroke::new(2., theme::ACCENT));
        })
        .fill_width()
        .height(160.);
    }
}

let load = Series::new(600);
load.extend([20., 35., 30.]);
let view = Entity::new(Load { load: load.clone() });
load.push(42.);
```

- `from_right()` shows the newest sample at the right, also while the series is not full.
- A number that is not finite is a gap.
- The samples are at equal steps. For samples with times of their own, use `polyline`.
- With the CPU, a chart that scrolls draws all its lines again. `plot.scroll_step(100)` lets it jump by 100
  samples, which is much cheaper.
- `plot.sample_at(&series, x)` finds the sample at a place, for a mark at the pointer.

## Clicks

`c.target(id, |c| ..)` marks shapes that the pointer can find. The listeners get the ID as `e.target`:

```rust
use rxui::*;

struct Map {
    chosen: Value<Option<u32>>,
}

const PLACES: [[f32; 2]; 3] = [[20., 30.], [80., 60.], [140., 20.]];

impl View for Map {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.canvas(|this, c| {
            for (id, place) in (0..).zip(PLACES) {
                let color = match this.chosen.get() == Some(id) {
                    true => theme::ACCENT,
                    false => theme::TEXT_MUTED,
                };
                c.target(id, |c| c.fill_circle(place, 6., color));
            }
        })
        .width(160.)
        .height(80.)
        .on_pointer_down(|this, e, _| this.chosen.set(e.target))
        .accessibility_items(|_, items| {
            for (id, [x, y]) in (0..).zip(PLACES) {
                items.add(id, Role::Button, [x - 6., y - 6., 12., 12.]).label("Place");
            }
        })
        .on_accessibility_press(|this, id, _| this.chosen.set(Some(id)));
    }
}
```

A screen reader cannot see a drawing. `accessibility_items` describes its parts.

A canvas can also take typed text, for [an editor of your own](editors.md).
