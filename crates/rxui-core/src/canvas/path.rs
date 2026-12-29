//! A contour kept in logical coordinates, flattened at the scale of the canvas.
use super::{Canvas, Color, Point, Stroke, is_finite};

/// One continuous contour of straight lines and Bézier curves.
///
/// Keep a path in a view to reuse it at different scales. [`Canvas::fill_path`] closes
/// the contour for you. Use [`Self::close`] to draw the closing edge of a stroke too.
/// A path can have up to [`Canvas::MAX_POINTS`] endpoints including the start. Longer
/// paths and paths with nonfinite coordinates are skipped as a whole.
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

    fn flatten<'a>(&self, scale: f32, points: &'a mut [Point; Canvas::MAX_POINTS]) -> &'a [Point] {
        if self.segments.len() >= Canvas::MAX_POINTS {
            log::warn!("too many endpoints in a canvas path");
            return &[];
        }
        if !is_finite(&self.start) || !scale.is_finite() || scale <= 0. {
            return &[];
        }
        // Reserve each endpoint before distributing the remaining points among
        // curves. A highly magnified curve must never cut off a later segment.
        let mut extra = [0u8; Canvas::MAX_POINTS];
        let mut total = 0;
        let mut from = self.start;
        for (segment, count) in self.segments.iter().zip(&mut extra) {
            let end = match *segment {
                Segment::Line(end) => end,
                Segment::Cubic(a, b, end) => {
                    if !is_finite(&a) || !is_finite(&b) {
                        return &[];
                    }
                    // Linear interpolation over n intervals has error <= max |p''| / (8n²).
                    // A cubic's second derivative interpolates its two second differences
                    // multiplied by six. Aim for 0.25 physical pixels.
                    let bend = second(from, a, b).max(second(a, b, end));
                    let steps = (3. * scale * bend).sqrt().ceil() as usize;
                    *count = (steps.clamp(1, Canvas::MAX_POINTS) - 1) as u8;
                    total += usize::from(*count);
                    end
                }
            };
            if !is_finite(&end) {
                return &[];
            }
            from = end;
        }
        let room = Canvas::MAX_POINTS - 1 - self.segments.len();
        let mut len = 1;
        points[0] = self.start;
        for (segment, count) in self.segments.iter().zip(&extra) {
            match *segment {
                Segment::Line(end) => points[len] = end,
                Segment::Cubic(a, b, end) => {
                    let start = points[len - 1];
                    let count = usize::from(*count);
                    let steps = 1 + if total > room {
                        count * room / total
                    } else {
                        count
                    };
                    for i in 1..steps {
                        let t = i as f32 / steps as f32;
                        let mid = mix(a, b, t);
                        let left = mix(mix(start, a, t), mid, t);
                        let right = mix(mid, mix(b, end, t), t);
                        points[len] = mix(left, right, t);
                        len += 1;
                    }
                    points[len] = end;
                }
            }
            len += 1;
        }
        &points[..len]
    }
}

fn mix(a: Point, b: Point, t: f32) -> Point {
    [a[0] * (1. - t) + b[0] * t, a[1] * (1. - t) + b[1] * t]
}

fn second(a: Point, b: Point, c: Point) -> f32 {
    ((a[0] - b[0]) + (c[0] - b[0])).hypot((a[1] - b[1]) + (c[1] - b[1]))
}

impl Canvas<'_> {
    /// Strokes a contour with round ends and joins. Curves use more segments as the
    /// display scale or transform grows, up to [`Self::MAX_POINTS`] points in all.
    pub fn stroke_path(&mut self, path: &CanvasPath, stroke: Stroke) {
        if stroke.is_shown() {
            let scale = self.transform.size() * self.scale_factor();
            self.polyline(
                path.flatten(scale, &mut [[0.; 2]; Self::MAX_POINTS]),
                stroke,
            );
        }
    }

    /// Fills a contour using the even-odd rule. The last point joins the first.
    /// Curves use the same subdivision as [`Self::stroke_path`].
    pub fn fill_path(&mut self, path: &CanvasPath, color: Color) {
        if color != Color::NONE {
            let scale = self.transform.size() * self.scale_factor();
            self.fill_polygon(path.flatten(scale, &mut [[0.; 2]; Self::MAX_POINTS]), color);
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
        let mut points = [[0.; 2]; Canvas::MAX_POINTS];
        let basic = path.flatten(1., &mut points).len();
        let fine = path.flatten(4., &mut points);
        assert!(fine.len() > basic);
        for &[x, y] in fine {
            assert!((y - 2. * x * (1. - x / 100.)).abs() < 0.001);
        }
        // Endpoints coincide. The loop still needs detail.
        path.cubic_to([150., 40.], [150., -40.], [100., 0.]);
        path.line_to([125., 0.]);
        path.close();
        let zoomed = path.flatten(1e6, &mut points);
        assert!(zoomed.len() <= Canvas::MAX_POINTS);
        assert!(zoomed.iter().any(|p| p[1] < 0.));
        assert!(zoomed.ends_with(&[[100., 0.], [125., 0.], [0., 0.]]));
    }

    #[test]
    fn invalid_contours_never_leave_a_partial_fill() {
        let mut points = [[0.; 2]; Canvas::MAX_POINTS];
        let mut path = CanvasPath::new([0.; 2]);
        for i in 1..Canvas::MAX_POINTS {
            path.line_to([i as f32, 1.]);
        }
        assert_eq!(path.flatten(1., &mut points).len(), Canvas::MAX_POINTS);
        path.close();
        assert!(path.flatten(1., &mut points).is_empty());
        let mut path = CanvasPath::new([0.; 2]);
        path.line_to([1., 2.]);
        path.quadratic_to([f32::NAN, 3.], [1., 5.]);
        assert!(path.flatten(1., &mut points).is_empty());
    }
}
