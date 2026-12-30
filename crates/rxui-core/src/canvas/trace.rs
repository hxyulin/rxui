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
}

impl Dash {
    /// Starts at the beginning of an ink interval. Nonpositive or nonfinite
    /// lengths draw nothing. The cursor stores only the repeating pattern
    /// and its position, independent of how many pieces have been drawn.
    pub fn new(ink: f32, gap: f32) -> Self {
        let valid = ink > 0. && gap > 0. && ink.is_finite() && gap.is_finite();
        Self {
            ink: ink.into(),
            period: if valid {
                f64::from(ink) + f64::from(gap)
            } else {
                f64::NAN
            },
            phase: 0.,
        }
    }

    /// Start this far into the pattern. Negative offsets wrap backwards.
    #[must_use]
    pub fn offset(mut self, distance: f32) -> Self {
        self.phase = f64::from(distance).rem_euclid(self.period);
        self
    }

    /// Advances the pattern without drawing, for example across a section
    /// culled by an application. Negative distances go backwards.
    pub fn advance(&mut self, distance: f64) {
        if distance.is_finite() {
            // Reduce long distances before adding a small existing phase.
            let delta = if distance.abs() >= self.period {
                distance % self.period
            } else {
                distance
            };
            self.phase += delta;
            if self.phase >= self.period {
                self.phase -= self.period;
            } else if self.phase < 0. {
                self.phase += self.period;
            }
        }
    }

    /// Visits the painted parts of a line and advances by its length.
    /// Invalid and zero-length segments do nothing. If a period is too
    /// small to resolve relative to the segment length at `f32` precision,
    /// only the phase advances. [`Canvas::dashed_trace`] clips before splitting.
    pub fn segments(&mut self, from: Point, to: Point, paint: impl FnMut(Point, Point)) {
        self.split(from, to, [0., 1.], paint);
    }

    fn split(
        &mut self,
        from: Point,
        to: Point,
        [lo, hi]: [f64; 2],
        mut paint: impl FnMut(Point, Point),
    ) {
        if !self.period.is_finite() || !self.phase.is_finite() {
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
        let mut visible = *self;
        let end = self.phase + length;
        if end <= self.period && lo == 0. && hi == 1. {
            // Most sampled segments stay in one cycle. At most one
            // interpolation is needed, where the ink ends.
            self.phase = if end == self.period { 0. } else { end };
            if visible.phase < self.ink {
                let last = if end <= self.ink {
                    to
                } else {
                    let t = (self.ink - visible.phase) / length;
                    [(x + dx * t) as f32, (y + dy * t) as f32]
                };
                if from != last {
                    paint(from, last);
                }
            }
            return;
        }
        self.advance(length);
        let span = (hi - lo) * length;
        // A sub-ULP period would repeatedly emit the same f32 coordinates.
        // Bound the work by representable detail, independently for each span.
        if span <= 0. || self.period <= span * f64::from(f32::EPSILON) {
            return;
        }
        if lo != 0. {
            visible.advance(lo * length);
        }
        let phase = visible.phase;
        let first = if phase < self.ink {
            -phase
        } else {
            self.period - phase
        };
        let count = ((span - first) / self.period).ceil() as usize;
        let at = |distance: f64| {
            let t = lo + distance.clamp(0., span) / length;
            if t <= 0. {
                return from;
            }
            if t >= 1. {
                return to;
            }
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

// Intersect the segment's parameter interval with both slabs. Work in canvas
// coordinates for clipping, but measure the dash pattern before the transform.
fn visible(a: Point, b: Point, bounds: [f32; 4]) -> [f64; 2] {
    let mut lo = 0_f64;
    let mut hi = 1_f64;
    for i in 0..2 {
        let (min, max) = (bounds[i], bounds[i + 2]);
        if a[i] >= min && a[i] <= max && b[i] >= min && b[i] <= max {
            continue;
        }
        if a[i].max(b[i]) < min || a[i].min(b[i]) > max {
            return [0.; 2];
        }
        let start = f64::from(a[i]);
        let delta = f64::from(b[i]) - start;
        let [u, v] = [min, max].map(|edge| (f64::from(edge) - start) / delta);
        lo = lo.max(u.min(v));
        hi = hi.min(u.max(v));
    }
    [lo, hi]
}

impl Canvas<'_> {
    // Drawing adjacent caps separately would composite their alpha twice.
    // Thin strokes acquire alpha in the renderer even for opaque ink.
    fn needs_contour(&self, stroke: Stroke) -> bool {
        let color = stroke.color;
        let alpha = if color.theme_index().is_some() {
            self.theme().color(color)[3]
        } else {
            color.srgb()[3]
        };
        alpha < 1. || stroke.width * self.transform.size() * self.scale_factor() < 1.
    }

    /// Draws dense samples, keeping every vertex. Opaque round strokes use
    /// short analytic paths. Translucent and subpixel strokes use one contour
    /// so their caps do not build up at the boundaries of those paths.
    pub fn trace(&mut self, points: &[Point], stroke: Stroke) {
        if !stroke.is_shown() {
            return;
        }
        const SEGMENTS: usize = 16;
        if stroke.flat
            || stroke.join != StrokeJoin::Round
            || (points.len() > SEGMENTS + 1 && self.needs_contour(stroke))
        {
            return self.polyline(points, stroke.preserve_points());
        }
        // Small bounds keep the number of segments tested per pixel low.
        for start in (0..points.len().saturating_sub(1)).step_by(SEGMENTS) {
            let end = (start + SEGMENTS + 1).min(points.len());
            self.path(&points[start..end], super::Color::NONE, stroke, false);
        }
    }

    /// Draws a sampled line with a continuing pattern. Within one call,
    /// translucent strokes and explicit joins keep each dash together at bends.
    /// Opaque round joins use independent lines with the requested caps.
    /// Offscreen lengths still advance the pattern. Periods below a physical
    /// pixel use a continuous stroke with an estimated average coverage.
    /// Use [`Self::stroke_dashed`] for curves or more complex patterns.
    pub fn dashed_trace(&mut self, points: &[Point], stroke: Stroke, dash: &mut Dash) {
        if !stroke.is_shown() {
            return;
        }
        let width = self.width(stroke);
        let transform = self.transform;
        let pixel_scale = self.scale_factor();
        let scale = transform.size() * pixel_scale;
        if !dash.period.is_finite() || !dash.phase.is_finite() || !scale.is_finite() || scale <= 0.
        {
            return;
        }
        // Below a display pixel there is no resolvable pattern. Average
        // the ink coverage instead of emitting thousands of tiny pieces.
        if dash.period * f64::from(scale) < 1. {
            let caps = if stroke.flat {
                0.
            } else {
                f64::from(stroke.width)
            };
            let coverage = ((dash.ink + caps) / dash.period).min(1.) as f32;
            self.trace(
                points,
                Stroke {
                    color: stroke.ink(coverage),
                    ..stroke
                },
            );
            for &[a, b] in points.array_windows() {
                let [dx, dy] = [0, 1].map(|i| f64::from(b[i]) - f64::from(a[i]));
                dash.advance((dx * dx + dy * dy).sqrt());
            }
            return;
        }
        let [w, h] = self.size;
        let mut bounds = [0., 0., w, h];
        if let Some(i) = self.clip {
            bounds = crate::spaces::overlap(bounds, self.drawing.clips[i].rect);
        }
        // Include cap coverage, antialiasing and the extra pointer hit area.
        let margin = width.abs().max(super::EASY) * 0.5 + 1. / pixel_scale;
        let [l, t, r, b] = bounds;
        let bounds = [l - margin, t - margin, r + margin, b + margin];
        let join =
            points.len() > 2 && (stroke.join != StrokeJoin::Round || self.needs_contour(stroke));
        // A fully visible chart in canvas coordinates needs neither
        // per-segment clipping nor transforms on each painted piece.
        if !join
            && transform == super::Transform::NONE
            && points
                .iter()
                .all(|&[x, y]| x >= bounds[0] && y >= bounds[1] && x <= bounds[2] && y <= bounds[3])
        {
            for &[a, b] in points.array_windows() {
                dash.segments(a, b, |from, to| {
                    self.line_instance(from, to, width, stroke.color)
                });
            }
            return;
        }
        let mut run = Vec::new();
        for &[a, b] in points.array_windows() {
            let range = visible(transform.apply(a), transform.apply(b), bounds);
            dash.split(a, b, range, |from, to| {
                if !join {
                    return self.line_instance(
                        transform.apply(from),
                        transform.apply(to),
                        width,
                        stroke.color,
                    );
                }
                if run.last() != Some(&from) {
                    self.finish_dash(&mut run, stroke);
                    run.push(from);
                }
                run.push(to);
            });
        }
        self.finish_dash(&mut run, stroke);
    }

    fn finish_dash(&mut self, run: &mut Vec<Point>, stroke: Stroke) {
        match run.as_slice() {
            [] => return,
            &[a, b] => self.line(a, b, stroke),
            points => self.polyline(points, stroke.preserve_points()),
        }
        run.clear();
    }
}
