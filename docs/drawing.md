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
| `rect`, `circle`, `polygon` | Outlines |
| `fill_rect`, `fill_circle`, `fill_polygon` | Surfaces |
| `fill_gradient(rect, radius, gradient)` | A rounded fill with `Gradient::right` or `Gradient::down` |
| `mesh(vertices, indices)` | Indexed triangles with a color at each vertex |
| `clipped(rect, \|c\| ..)` | Only the content and pointer targets inside the rectangle |
| `text(at, text, style)` | A short text |
| `lay_out(style, \|out\| ..)`, `text_line(at, &line)` | A line with several styles that knows where its letters are |
| `image(&image, rect, radius)` | An [image](images.md) |
| `series(&series, &plot, stroke)` | A curve with many samples |
| `transformed(transform, \|c\| ..)` | Its content, moved, turned or scaled. `a * b` joins two transforms |

Draw the entire polyline or polygon in one call. Up to `Canvas::MAX_POINTS` (256), RXUI
smooths edges by distance. For longer contours it uses Lyon to build triangles.
Those edges use pixel centers, so fine diagonal lines can look stepped.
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
overlay lets a target below it through. Clips nest by intersection. A rotated clip uses
the axis-aligned bounds of its transformed corners. An empty clip skips its closure.

Each group of three mesh indices draws a triangle. Either winding works.
RXUI interpolates premultiplied colors in linear light. Adjacent triangles share
edges without double blending. Invalid triangles are skipped. Meshes work on CPU
and Metal with the default features and use the same API on WebGPU.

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

A fill joins the last point to the first and uses the even-odd rule. A stroke has round
ends and joins. Call `close()` to stroke the closing edge. The pointer follows the
same segments that the renderer draws.

The canvas chooses how many straight segments to draw from the curvature, transform
and display scale. Each curve gets up to 4,096 steps at extreme zoom.
All endpoints are preserved. Use separate paths for independent shapes.

## Charts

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
