//! A contour kept in logical coordinates, flattened at the scale of the canvas.
use super::{Affine, Canvas, Color, MeshVertex, Point, Stroke, is_finite};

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

/// Invalid SVG path data or coordinates outside the canvas range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SvgPathError;

impl std::fmt::Display for SvgPathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid SVG path data or coordinates outside the canvas range")
    }
}
impl std::error::Error for SvgPathError {}

fn contours(
    elements: impl IntoIterator<Item = kurbo::PathEl>,
) -> Result<Vec<CanvasPath>, SvgPathError> {
    use kurbo::PathEl;
    let point = |p: kurbo::Point| {
        let xy = [p.x as f32, p.y as f32];
        is_finite(&xy).then_some(xy).ok_or(SvgPathError)
    };
    let mut paths = Vec::new();
    for el in elements {
        if let PathEl::MoveTo(p) = el {
            paths.push(CanvasPath::new(point(p)?));
            continue;
        }
        let path = paths.last_mut().ok_or(SvgPathError)?;
        match el {
            PathEl::MoveTo(_) => unreachable!(),
            PathEl::LineTo(p) => path.line_to(point(p)?),
            PathEl::QuadTo(a, p) => path.quadratic_to(point(a)?, point(p)?),
            PathEl::CurveTo(a, b, p) => path.cubic_to(point(a)?, point(b)?, point(p)?),
            PathEl::ClosePath => path.close(),
        }
    }
    paths.retain(|p| !p.segments.is_empty());
    Ok(paths)
}

impl CanvasPath {
    /// Starts at a point in logical pixels.
    pub const fn new(start: Point) -> Self {
        Self {
            start,
            segments: Vec::new(),
        }
    }

    /// Projects the contour, including its Bézier controls, before subdivision.
    /// Pass an [`Affine`], a [`Transform`](super::Transform) or six SVG coefficients.
    /// Stroke widths and dash lengths are measured in the new coordinates.
    /// An enclosing [`Canvas::transformed`] still applies to the result.
    #[must_use]
    pub fn transformed(&self, transform: impl Into<Affine>) -> Self {
        let transform = transform.into();
        let map = |point| transform.apply(point);
        let segments = self.segments.iter().map(|segment| match *segment {
            Segment::Line(p) => Segment::Line(map(p)),
            Segment::Cubic(a, b, p) => Segment::Cubic(map(a), map(b), map(p)),
        });
        Self {
            start: map(self.start),
            segments: segments.collect(),
        }
    }

    /// Parses the `d` attribute of an SVG path into its individual contours.
    /// Use [`Canvas::fill_paths`] to keep holes. Parse once and reuse the curves.
    ///
    /// # Errors
    /// Returns [`SvgPathError`] for invalid data or unrepresentable coordinates.
    pub fn from_svg(data: &str) -> Result<Vec<Self>, SvgPathError> {
        let path = kurbo::BezPath::from_svg(data).map_err(|_| SvgPathError)?;
        contours(path.iter())
    }

    fn bezier(&self) -> kurbo::BezPath {
        let point = |[x, y]: Point| kurbo::Point::new(x.into(), y.into());
        let mut path = kurbo::BezPath::new();
        path.move_to(point(self.start));
        for seg in &self.segments {
            match *seg {
                Segment::Line(p) => path.line_to(point(p)),
                Segment::Cubic(a, b, p) => path.curve_to(point(a), point(b), point(p)),
            }
        }
        if self.end() == self.start {
            path.close_path();
        }
        path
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
    // Depth-first traversal defers only the right half at each split.
    let mut stack = [(0, 0, 0); 18];
    let mut pending = 0;
    let mut result = Vec::with_capacity(Canvas::MAX_POINTS);
    result.push(points[0]);
    let (mut start, mut end, mut depth) = (0, points.len() - 1, 0);
    loop {
        let [x, y] = points[start];
        let [dx, dy] = [points[end][0] - x, points[end][1] - y];
        let length = dx * dx + dy * dy;
        if !length.is_finite() {
            return None;
        }
        let inv = 1. / length.max(1e-20);
        let distance = |[u, v]: Point| {
            let (px, py) = (u - x, v - y);
            let t = ((px * dx + py * dy) * inv).clamp(0., 1.);
            (px - t * dx).powi(2) + (py - t * dy).powi(2)
        };
        let mut far = tolerance;
        let mut split = start;
        let mut first = start + 1;
        // Independent maxima allow SIMD on long spans. At a tie keep the
        // first point, as in the scalar loop below.
        if end - first >= 16 && end <= u32::MAX as usize {
            let mut best = [tolerance; 4];
            let mut indices = [0u32; 4];
            for chunk in points[first..end].as_chunks::<4>().0 {
                for lane in 0..4 {
                    let d = distance(chunk[lane]);
                    if d > best[lane] {
                        best[lane] = d;
                        indices[lane] = (first + lane) as u32;
                    }
                }
                first += 4;
            }
            for (d, i) in best.into_iter().zip(indices) {
                if d > far || (d == far && d > tolerance && (i as usize) < split) {
                    far = d;
                    split = i as usize;
                }
            }
        }
        for (i, &point) in points[first..end].iter().enumerate() {
            let d = distance(point);
            if d > far {
                far = d;
                split = first + i;
            }
        }
        if split != start {
            if depth >= stack.len() || result.len() + pending + 2 > Canvas::MAX_POINTS {
                return None;
            }
            depth += 1;
            stack[pending] = (split, end, depth);
            pending += 1;
            end = split;
        } else {
            result.push(points[end]);
            if pending == 0 {
                break;
            }
            pending -= 1;
            (start, end, depth) = stack[pending];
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

    /// Strokes alternating lengths of ink and space along a contour in logical units.
    /// Positive offset starts inside the pattern. Odd patterns repeat twice.
    /// An empty pattern gives a solid stroke. Nonpositive or nonfinite lengths skip
    /// the stroke, as do patterns averaging over 131,072 intervals along the control polygon.
    pub fn stroke_dashed(
        &mut self,
        path: &CanvasPath,
        stroke: Stroke,
        pattern: &[f32],
        offset: f32,
    ) {
        if pattern.is_empty() {
            return self.stroke_path(path, stroke);
        }
        if !stroke.is_shown()
            || !offset.is_finite()
            || pattern.iter().any(|&x| !x.is_finite() || x <= 0.)
        {
            return;
        }
        let curve = path.bezier();
        if !curve.is_finite() {
            return;
        }
        let dashes: Vec<_> = pattern.iter().copied().map(f64::from).collect();
        // Bound expansion before asking the iterator to split a very long
        // curve into tiny dashes. A control polygon bounds its curve length.
        let mut length = 0.;
        for seg in curve.segments() {
            use kurbo::PathSeg;
            length += match seg {
                PathSeg::Line(l) => l.p0.distance(l.p1),
                PathSeg::Quad(q) => q.p0.distance(q.p1) + q.p1.distance(q.p2),
                PathSeg::Cubic(c) => {
                    c.p0.distance(c.p1) + c.p1.distance(c.p2) + c.p2.distance(c.p3)
                }
            };
        }
        if length * dashes.len() as f64 > 131_072. * dashes.iter().sum::<f64>() {
            return;
        }
        let pieces = kurbo::dash(curve.iter(), offset.into(), &dashes);
        if let Ok(paths) = contours(pieces) {
            for piece in paths {
                self.stroke_path(&piece, stroke);
            }
        }
    }

    /// Fills multiple contours as one even-odd shape. Nested contours cut holes,
    /// regardless of their winding. Each open contour closes automatically.
    pub fn fill_paths(&mut self, paths: &[CanvasPath], color: Color) {
        use lyon_tessellation::{
            BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers, math::point,
            path::Path,
        };
        if let [path] = paths {
            return self.fill_path(path, color);
        }
        if paths.is_empty() || color == Color::NONE {
            return;
        }
        let scale = self.transform.size() * self.scale_factor();
        let mut builder = Path::builder();
        for contour in paths {
            let points = contour.flatten(scale);
            if points.is_empty() || !points.iter().all(|p| is_finite(&self.transform.apply(*p))) {
                return;
            }
            if points.len() < 3 {
                continue;
            }
            builder.begin(point(points[0][0], points[0][1]));
            for &[x, y] in &points[1..] {
                builder.line_to(point(x, y));
            }
            builder.end(true);
        }
        let mut buffers: VertexBuffers<MeshVertex, u32> = VertexBuffers::new();
        let result = FillTessellator::new().tessellate_path(
            &builder.build(),
            &FillOptions::even_odd(),
            &mut BuffersBuilder::new(&mut buffers, |v: FillVertex| {
                MeshVertex::new(v.position().to_array(), color)
            }),
        );
        if let Err(e) = result {
            log::warn!("could not tessellate compound path: {e:?}");
            return;
        }
        feather(&mut buffers.vertices, &mut buffers.indices, scale);
        self.mesh(&buffers.vertices, &buffers.indices);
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
    fn affine_projection_maps_bezier_controls_before_flattening() {
        let mut path = CanvasPath::new([0., 0.]);
        path.cubic_to([1., 0.], [1., 1.], [0., 1.]);
        path.close();
        let projected = path.transformed([80., 20., -5., 10., 9., 3.]);
        let mut expected = CanvasPath::new([9., 3.]);
        expected.cubic_to([89., 23.], [84., 33.], [4., 13.]);
        expected.close();
        assert_eq!(projected, expected);
        assert!(projected.flatten(1.).len() > path.flatten(1.).len());
        let invalid = path.transformed([1., 0., 0., 1., 0., f32::NAN]);
        assert!(invalid.flatten(1.).is_empty());
    }

    #[test]
    fn affine_inverse_and_composition_handle_reflection_and_extreme_scales() {
        use super::super::Transform;
        let outer = Transform::offset([12., 15.]) * Transform::rotation(0.5);
        let inner = Affine::new([2., 1., 0.5, -3., 9., 11.]);
        let both = Affine::from(outer) * inner;
        let close = |a: Point, b: Point| {
            for (x, y) in a.into_iter().zip(b) {
                assert!((x - y).abs() < 0.00001, "{x} != {y}");
            }
        };
        for p in [[0., 0.], [1., 0.], [0., 1.], [8., -3.]] {
            close(both.apply(p), outer.apply(inner.apply(p)));
            close(both.inverse().unwrap().apply(both.apply(p)), p);
        }
        for s in [1e20, 1e-25] {
            let map = Affine::new([s, 0., 0., s, 0., 0.]);
            close(map.inverse().unwrap().apply([s, s]), [1., 1.]);
        }
        for bad in [
            [1., 2., 2., 4., 1., 3.],
            [1., 0., 0., 1., 0., f32::INFINITY],
            [1e-40, 0., 0., 1., 0., 0.],
        ] {
            assert_eq!(Affine::new(bad).inverse(), None);
        }
    }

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
    fn equal_deviations_keep_the_earliest_point_across_lanes_and_tail() {
        // A shallow plateau spans a four-point boundary. Either end could
        // represent it, but the result must agree with forward traversal.
        for n in 300..304 {
            let points: Vec<_> = (0..=n)
                .map(|i| {
                    let y = if i <= 104 {
                        i as f32 / 104.
                    } else {
                        (n - i) as f32 / (n - 105) as f32
                    };
                    [i as f32, y]
                })
                .collect();
            assert_eq!(
                simplify(&points, 1.).unwrap(),
                [points[0], points[104], points[n]]
            );
        }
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
