//! A contour kept in logical coordinates, flattened at the scale of the canvas.
use super::{Canvas, Color, MeshVertex, Point, Stroke, is_finite};

/// One continuous contour of straight lines and Bézier curves.
///
/// Keep a path in a view to reuse it at different scales. [`Canvas::fill_path`] closes
/// the contour for you. Use [`Self::close`] to draw the closing edge of a stroke too.
/// Paths with nonfinite coordinates are skipped as a whole.
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasPath {
    start: Point,
    segments: Vec<Segment>,
}

#[derive(Clone, Debug, PartialEq)]
enum Segment {
    Line(Point),
    Cubic(Point, Point, Point),
}

impl CanvasPath {
    /// Starts at a point in logical pixels.
    pub const fn new(start: Point) -> Self {
        Self {
            start,
            segments: Vec::new(),
        }
    }

    fn end(&self) -> Point {
        match self.segments.last() {
            Some(Segment::Line(p) | Segment::Cubic(_, _, p)) => *p,
            None => self.start,
        }
    }

    /// Adds a straight line to the endpoint.
    pub fn line_to(&mut self, end: Point) {
        self.segments.push(Segment::Line(end));
    }

    /// Adds a quadratic Bézier curve with one control point.
    pub fn quadratic_to(&mut self, control: Point, end: Point) {
        // Degree elevation gives the same curve with two controls.
        let toward = |p| mix(p, control, 2. / 3.);
        self.cubic_to(toward(self.end()), toward(end), end);
    }

    /// Adds a cubic Bézier curve with two control points, in traversal order.
    pub fn cubic_to(&mut self, first: Point, second: Point, end: Point) {
        self.segments.push(Segment::Cubic(first, second, end));
    }

    /// Adds a straight line back to the start if needed.
    pub fn close(&mut self) {
        if self.end() != self.start {
            self.line_to(self.start);
        }
    }

    pub(super) fn flatten(&self, scale: f32) -> Vec<Point> {
        if !is_finite(&self.start) || !scale.is_finite() || scale <= 0. {
            return Vec::new();
        }
        let mut points = Vec::with_capacity(self.segments.len() + 1);
        let mut start = self.start;
        points.push(start);
        for segment in &self.segments {
            let end = match *segment {
                Segment::Line(end) => end,
                Segment::Cubic(a, b, end) => {
                    if !is_finite(&a) || !is_finite(&b) {
                        return Vec::new();
                    }
                    // Linear interpolation over n intervals has error <= max |p''| / (8n²).
                    // Aim for 0.25 physical pixels. Limit work per curve at extreme zoom.
                    let bend = second(start, a, b).max(second(a, b, end));
                    let steps = ((3. * scale * bend).sqrt().ceil() as usize).clamp(1, 4096);
                    for i in 1..steps {
                        let t = i as f32 / steps as f32;
                        let mid = mix(a, b, t);
                        let left = mix(mix(start, a, t), mid, t);
                        let right = mix(mid, mix(b, end, t), t);
                        points.push(mix(left, right, t));
                    }
                    end
                }
            };
            if !is_finite(&end) {
                return Vec::new();
            }
            points.push(end);
            start = end;
        }
        points
    }
}

fn mix(a: Point, b: Point, t: f32) -> Point {
    [a[0] * (1. - t) + b[0] * t, a[1] * (1. - t) + b[1] * t]
}

fn second(a: Point, b: Point, c: Point) -> f32 {
    ((a[0] - b[0]) + (c[0] - b[0])).hypot((a[1] - b[1]) + (c[1] - b[1]))
}

/// Reduce dense round strokes to an analytic path when the deviation from
/// every retained segment is below a fraction of a physical pixel. Abort on
/// difficult input so work stays bounded and tessellation gets the full contour.
pub(super) fn simplify(points: &[Point], scale: f32) -> Option<Vec<Point>> {
    if !scale.is_finite() || scale <= 0. || !points.iter().all(|p| is_finite(p)) {
        return None;
    }
    let tolerance = (0.15 / scale).powi(2);
    let mut stack = vec![(0, points.len() - 1, 0)];
    let mut result = vec![points[0]];
    while let Some((start, end, depth)) = stack.pop() {
        let [x, y] = points[start];
        let [dx, dy] = [points[end][0] - x, points[end][1] - y];
        let length = dx * dx + dy * dy;
        if !length.is_finite() {
            return None;
        }
        let inv = 1. / length.max(1e-20);
        let mut far = tolerance;
        let mut split = None;
        for (i, &[u, v]) in points[start + 1..end].iter().enumerate() {
            let (px, py) = (u - x, v - y);
            let t = ((px * dx + py * dy) * inv).clamp(0., 1.);
            let d = (px - t * dx).powi(2) + (py - t * dy).powi(2);
            if d > far {
                far = d;
                split = Some(start + 1 + i);
            }
        }
        if let Some(mid) = split {
            if depth >= 18 || result.len() + stack.len() + 2 > Canvas::MAX_POINTS {
                return None;
            }
            stack.extend([(mid, end, depth + 1), (start, mid, depth + 1)]);
        } else {
            result.push(points[end]);
        }
    }
    Some(result)
}

/// Add a one-device-pixel alpha ramp only along the silhouette. Opposite
/// triangle edges cancel. Adjacent strips share the same offset at each join.
fn feather(vertices: &mut Vec<MeshVertex>, indices: &mut Vec<u32>, scale: f32) {
    use rustc_hash::FxHashSet;
    let mut boundary = FxHashSet::default();
    // Collinear faces may acquire area after the silhouette moves. Remove
    // them before computing offsets, or they will double-blend the edge.
    let mut kept = 0;
    for start in (0..indices.len()).step_by(3) {
        let [a, mut b, mut c] = [indices[start], indices[start + 1], indices[start + 2]];
        let [p, q, r] = [a, b, c].map(|i| vertices[i as usize].position);
        let area = super::edge(p, q, r);
        if area == 0. {
            continue;
        }
        if area < 0. {
            std::mem::swap(&mut b, &mut c);
        }
        indices[kept..kept + 3].copy_from_slice(&[a, b, c]);
        kept += 3;
        for (i, j) in [(a, b), (b, c), (c, a)] {
            if !boundary.remove(&(j, i)) {
                boundary.insert((i, j));
            }
        }
    }
    indices.truncate(kept);
    let mut normals = vec![[0f32; 2]; vertices.len()];
    for &(a, b) in &boundary {
        let [[x, y], [u, v]] = [a, b].map(|i| vertices[i as usize].position);
        let length = (u - x).hypot(v - y);
        if length <= 0. {
            continue;
        }
        for i in [a, b] {
            let n = &mut normals[i as usize];
            n[0] += (v - y) / length;
            n[1] += (x - u) / length;
        }
    }
    let outer = vertices.len() as u32;
    for (i, [nx, ny]) in normals.into_iter().enumerate() {
        let [x, y] = vertices[i].position;
        // The averaged normal shrinks at corners. Bound the correction at
        // sharp turns to avoid arbitrarily long spikes.
        let factor = 1. / ((nx * nx + ny * ny).max(1.) * scale);
        let (dx, dy) = (nx * factor, ny * factor);
        vertices[i].position = [x - dx, y - dy];
        vertices.push(MeshVertex::new([x + dx, y + dy], Color::NONE));
    }
    for (a, b) in boundary {
        indices.extend([a, b, b + outer, a, b + outer, a + outer]);
    }
}

impl Canvas<'_> {
    pub(super) fn tessellate(
        &self,
        points: &[Point],
        color: Color,
        stroke: Stroke,
        closed: bool,
    ) -> Option<Box<[crate::scene::Instance]>> {
        use super::StrokeJoin;
        use lyon_tessellation::{
            BuffersBuilder, FillOptions, FillTessellator, FillVertex, LineCap, LineJoin,
            StrokeOptions, StrokeTessellator, StrokeVertex, VertexBuffers, math::point,
            path::polygon::Polygon,
        };
        let scale = self.transform.size() * self.scale_factor();
        if scale <= 0.
            || !scale.is_finite()
            || !points
                .iter()
                .all(|p| is_finite(p) && is_finite(&self.transform.apply(*p)))
        {
            return None;
        }
        let points: Vec<_> = points.iter().map(|&[x, y]| point(x, y)).collect();
        let polygon = Polygon {
            points: &points,
            closed,
        };
        let mut buffers: VertexBuffers<MeshVertex, u32> = VertexBuffers::new();
        let result = if stroke.is_shown() {
            let thickness = stroke.width * scale;
            let ink = if thickness < 1. {
                let alpha = if stroke.color.theme_index().is_some() {
                    stroke.color.share()
                } else {
                    stroke.color.srgb()[3]
                };
                stroke.color.with_alpha(alpha * thickness)
            } else {
                stroke.color
            };
            let options = StrokeOptions::default()
                .with_line_width(stroke.width.max(1. / scale))
                .with_line_cap(if stroke.flat {
                    LineCap::Butt
                } else {
                    LineCap::Round
                })
                .with_line_join(match stroke.join {
                    StrokeJoin::Round => LineJoin::Round,
                    StrokeJoin::Bevel => LineJoin::Bevel,
                    StrokeJoin::Miter(_) => LineJoin::Miter,
                })
                .with_miter_limit(match stroke.join {
                    StrokeJoin::Miter(limit) if limit.is_finite() => limit.max(1.),
                    _ => 4.,
                })
                .with_tolerance((0.25 / scale).max(0.0001));
            StrokeTessellator::new().tessellate_polygon(
                polygon,
                &options,
                &mut BuffersBuilder::new(&mut buffers, |v: StrokeVertex| {
                    MeshVertex::new(v.position().to_array(), ink)
                }),
            )
        } else {
            FillTessellator::new().tessellate_polygon(
                polygon,
                &FillOptions::even_odd(),
                &mut BuffersBuilder::new(&mut buffers, |v: FillVertex| {
                    MeshVertex::new(v.position().to_array(), color)
                }),
            )
        };
        if let Err(error) = result {
            log::warn!("could not tessellate canvas path: {error:?}");
            return None;
        }
        feather(&mut buffers.vertices, &mut buffers.indices, scale);
        Some(super::triangles(self.transform, &buffers.vertices, &buffers.indices).collect())
    }

    /// Strokes a contour with the chosen ends and joins. Curves use more segments as the
    /// display scale or transform grows.
    pub fn stroke_path(&mut self, path: &CanvasPath, stroke: Stroke) {
        if stroke.is_shown() {
            let scale = self.transform.size() * self.scale_factor();
            let points = path.flatten(scale);
            if points.len() > 3 && points.first() == points.last() {
                self.polygon(&points[..points.len() - 1], stroke);
            } else {
                self.polyline(&points, stroke);
            }
        }
    }

    /// Fills a contour using the even-odd rule. The last point joins the first.
    /// Curves use the same subdivision as [`Self::stroke_path`].
    pub fn fill_path(&mut self, path: &CanvasPath, color: Color) {
        if color != Color::NONE {
            let scale = self.transform.size() * self.scale_factor();
            self.fill_polygon(&path.flatten(scale), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curvature_and_scale_determine_detail() {
        let mut path = CanvasPath::new([0., 0.]);
        path.quadratic_to([50., 100.], [100., 0.]);
        let basic = path.flatten(1.).len();
        let fine = path.flatten(4.);
        assert!(fine.len() > basic);
        for [x, y] in fine {
            assert!((y - 2. * x * (1. - x / 100.)).abs() < 0.001);
        }
        // Endpoints coincide. The loop still needs detail.
        path.cubic_to([150., 40.], [150., -40.], [100., 0.]);
        path.line_to([125., 0.]);
        path.close();
        let zoomed = path.flatten(1e6);
        assert!(zoomed.len() > Canvas::MAX_POINTS);
        assert!(zoomed.iter().any(|p| p[1] < 0.));
        assert!(zoomed.ends_with(&[[100., 0.], [125., 0.], [0., 0.]]));
    }

    #[test]
    fn reduction_keeps_endpoints_and_only_skips_subpixel_detail() {
        let mut points: Vec<_> = (0..=500).map(|i| [i as f32, 0.]).collect();
        points[250][1] = 0.1;
        assert_eq!(simplify(&points, 1.).unwrap(), [points[0], points[500]]);
        assert!(simplify(&points, 2.).unwrap().contains(&points[250]));
        for p in points.iter_mut().step_by(2) {
            p[1] = 10.;
        }
        assert!(simplify(&points, 1.).is_none());
        points[250][1] = f32::NAN;
        assert!(simplify(&points, 1.).is_none());
    }

    #[test]
    fn invalid_contours_never_leave_a_partial_fill() {
        let mut path = CanvasPath::new([0.; 2]);
        for i in 1..Canvas::MAX_POINTS {
            path.line_to([i as f32, 1.]);
        }
        assert_eq!(path.flatten(1.).len(), Canvas::MAX_POINTS);
        path.close();
        assert_eq!(path.flatten(1.).len(), Canvas::MAX_POINTS + 1);
        let mut path = CanvasPath::new([0.; 2]);
        path.line_to([1., 2.]);
        path.quadratic_to([f32::NAN, 3.], [1., 5.]);
        assert!(path.flatten(1.).is_empty());
    }
}
