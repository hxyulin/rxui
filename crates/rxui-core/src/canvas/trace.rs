//! Fast paths for sampled lines that change every frame.
use super::{Canvas, Point, Stroke, StrokeJoin};

/// A repeating length of ink and space in logical units. Reuse it across
/// calls to [`Canvas::dashed_trace`] to continue the pattern. Create a fresh
/// one at a break in the data or at the start of a new frame.
#[derive(Clone, Copy, Debug)]
pub struct Dash {
    ink: f64,
    period: f64,
    phase: f64,
    remaining: usize,
}

impl Dash {
    /// Starts at the beginning of an ink interval. Nonpositive or nonfinite
    /// lengths draw nothing. One cursor emits at most 65,536 pieces.
    pub fn new(ink: f32, gap: f32) -> Self {
        let valid = ink > 0. && gap > 0. && ink.is_finite() && gap.is_finite();
        Self {
            ink: ink.into(),
            period: f64::from(ink) + f64::from(gap),
            phase: 0.,
            remaining: if valid { 65_536 } else { 0 },
        }
    }

    /// Start this far into the pattern. Negative offsets wrap backwards.
    #[must_use]
    pub fn offset(mut self, distance: f32) -> Self {
        self.phase = f64::from(distance).rem_euclid(self.period);
        self
    }

    /// Visits the painted parts of a line and advances by its length.
    /// Invalid and zero-length segments do nothing. A segment that would
    /// exceed the remaining budget is skipped and still advances the phase.
    pub fn segments(&mut self, from: Point, to: Point, mut paint: impl FnMut(Point, Point)) {
        if self.remaining == 0 || !self.phase.is_finite() {
            return;
        }
        let [x, y] = from.map(f64::from);
        let dx = f64::from(to[0]) - x;
        let dy = f64::from(to[1]) - y;
        // Differences of finite f32 coordinates can safely be squared in f64.
        let length = (dx * dx + dy * dy).sqrt();
        if length == 0. || !length.is_finite() {
            return;
        }
        let phase = self.phase;
        let end = phase + length;
        self.phase = if end < self.period {
            end
        } else {
            end % self.period
        };
        if end <= self.ink {
            self.remaining -= 1;
            return paint(from, to);
        }
        let first = if phase < self.ink {
            -phase
        } else {
            self.period - phase
        };
        let count = ((length - first) / self.period).ceil() as usize;
        if count > self.remaining {
            return;
        }
        self.remaining -= count;
        let at = |distance: f64| {
            if distance <= 0. {
                return from;
            }
            if distance >= length {
                return to;
            }
            let t = distance / length;
            [(x + dx * t) as f32, (y + dy * t) as f32]
        };
        for i in 0..count {
            let start = first + i as f64 * self.period;
            let a = at(start);
            let b = at(start + self.ink);
            if a != b {
                paint(a, b);
            }
        }
    }
}

impl Canvas<'_> {
    /// Draws dense samples in short analytic paths with shared endpoints.
    /// Round strokes keep every sample without tessellating the whole line.
    /// The caps overlap at chunk boundaries. Prefer [`Self::polyline`] for
    /// translucent strokes. Flat ends and non-round joins use that method.
    pub fn trace(&mut self, points: &[Point], stroke: Stroke) {
        if !stroke.is_shown() {
            return;
        }
        if stroke.flat || stroke.join != StrokeJoin::Round {
            return self.polyline(points, stroke);
        }
        // Small bounds keep the number of segments tested per pixel low.
        const SEGMENTS: usize = 16;
        for start in (0..points.len().saturating_sub(1)).step_by(SEGMENTS) {
            let end = (start + SEGMENTS + 1).min(points.len());
            self.path(&points[start..end], super::Color::NONE, stroke, false);
        }
    }

    /// Draws a sampled line as independent analytic dash pieces. The stroke's
    /// cap applies at every segment end, including bends. Use [`Self::stroke_dashed`]
    /// for joined outlines, curves or more complex patterns.
    pub fn dashed_trace(&mut self, points: &[Point], stroke: Stroke, dash: &mut Dash) {
        if !stroke.is_shown() {
            return;
        }
        let width = self.width(stroke);
        let transform = self.transform;
        for &[a, b] in points.array_windows() {
            dash.segments(a, b, |from, to| {
                self.line_instance(
                    transform.apply(from),
                    transform.apply(to),
                    width,
                    stroke.color,
                );
            });
        }
    }
}
