use crate::{Error, Painter, Point2D, PolylineDraw, Rect, RenderFormat, Transform2D};
use std::{collections::VecDeque, ops::Range};

/// Points kept on each side of the view, relative to its width. A wider margin is
/// read less often but takes longer to read.
const MARGIN: f64 = 0.25;
/// Farthest a drawn point may be from the f32 origin, in pixels. Keeps 1/32 pixel.
const PRECISION: f64 = (1u32 << 18) as f64;

/// One sample of a [`TraceSource`], in data units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceSample {
    /// Position along the horizontal axis, such as time. Never decreases with the index.
    pub x: f64,
    /// Value. A sample whose value is not finite leaves a gap.
    pub y: f64,
    /// Whether to leave a gap between the previous sample and this one.
    pub break_before: bool,
}
impl TraceSample {
    /// A sample connected to the previous one.
    pub const fn new(x: f64, y: f64) -> Self {
        Self {
            x,
            y,
            break_before: false,
        }
    }
    /// Leaves a gap before this sample when `value` is set.
    pub const fn break_before(mut self, value: bool) -> Self {
        self.break_before = value;
        self
    }
}

/// History owned by the application and read by [`Trace::prepare`].
///
/// An index names the same sample for as long as it is retained. New samples extend
/// the end of the range and dropping the oldest moves its start, so a `VecDeque`
/// needs only a count of the samples it dropped.
pub trait TraceSource {
    /// Indices of the retained samples.
    fn range(&self) -> Range<u64>;
    /// The sample at an index inside [`Self::range`].
    fn sample(&self, index: u64) -> TraceSample;
}

/// Data shown by a [`Trace`], and the physical size it is shown at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceView {
    /// Data at the left and right edges.
    pub x: [f64; 2],
    /// Data at the bottom and top edges.
    pub y: [f64; 2],
    /// Physical pixels between those edges.
    pub size_pixels: [f32; 2],
}

/// A line over a long or growing history, reduced to the detail a view can show.
///
/// [`Self::prepare`] keeps the lowest and highest sample of every slice of the
/// horizontal axis, each at most a pixel wide. Spikes stay visible at any zoom, and
/// the number of points follows the view's width instead of the history. Drawing uploads
/// the points in view, 8 bytes each and about three per pixel at most.
///
/// Slices start at fixed data positions. New samples add points at the end, and moving
/// or stretching the view reuses points, so a live line does not shimmer. Points reach
/// a quarter of the view past both edges. Moving beyond them, or zooming by a factor of
/// two, reads the samples around the view again, which takes time in proportion to their
/// number.
///
/// Coordinates are stored relative to a nearby origin. Timestamps and counters keep
/// their precision as far as f64 holds it.
///
/// Draw with [`Self::draw`]. Axes, legends and cursors belong to the application.
#[derive(Debug, Default)]
pub struct Trace {
    stepped: bool,
    points: VecDeque<Point2D>,
    /// Retained points at most.
    capacity: usize,
    /// Largest distance of a point from the origin.
    extent: [f64; 2],
    reduced: Option<Reduced>,
    view: Option<TraceView>,
    /// Points inside the view and their neighbors.
    shown: Range<usize>,
    /// Scratch for new points.
    added: Vec<Point2D>,
}
impl Trace {
    /// An empty trace joining samples with straight lines.
    pub fn new() -> Self {
        Self::default()
    }
    /// Holds each value until the next sample instead of joining them.
    pub fn stepped(mut self) -> Self {
        self.stepped = true;
        self
    }
    /// Forgets retained points. Call after changing samples in place or switching to
    /// another source; appending and dropping the oldest need no call.
    pub fn reset(&mut self) {
        self.reduced = None;
    }
    /// Brings retained points up to date with `source` and `view`, before painting.
    ///
    /// Reads only new samples while the view stays near the retained points. An empty
    /// or unrepresentable view draws nothing. Fails if the device cannot read storage
    /// buffers in vertex shaders, which WebGL2 and OpenGL ES 3.0 devices cannot.
    pub fn prepare(
        &mut self,
        painter: &mut Painter,
        format: &RenderFormat,
        view: TraceView,
        source: &impl TraceSource,
    ) -> Result<(), Error> {
        self.view = None;
        self.shown = 0..0;
        let samples = source.range();
        if !view.valid() || samples.is_empty() {
            return Ok(());
        }
        let reusable = self
            .reduced
            .take()
            .filter(|reduced| reduced.reusable(view, source, &samples));
        let reduced = match reusable {
            Some(reduced) => self.extend(view, source, &samples, reduced, false)?,
            None => None,
        };
        let reduced = match reduced {
            Some(reduced) => reduced,
            None => {
                let reduced = Reduced::new(view, source, &samples, self.stepped);
                match self.extend(view, source, &samples, reduced, true)? {
                    Some(reduced) => reduced,
                    None => return Ok(()),
                }
            }
        };
        self.shown = reduced.shown(view, source.sample(samples.start).x);
        self.reduced = Some(reduced);
        self.view = Some(view);
        painter.polylines().prepare(format)
    }
    /// Adds points for new samples. Returns `None` if the storage was too small to
    /// keep the start of the view.
    fn extend(
        &mut self,
        view: TraceView,
        source: &impl TraceSource,
        samples: &Range<u64>,
        mut reduced: Reduced,
        fresh: bool,
    ) -> Result<Option<Reduced>, Error> {
        self.added.clear();
        let keep = reduced.extend(view, source, samples, &mut self.added);
        if fresh {
            self.points.clear();
            self.capacity = reduced.capacity(view).next_power_of_two();
            self.extent = [0.; 2];
        }
        if let Some(keep) = keep {
            let extent = crate::points::validate(&self.added)?;
            self.extent = [0, 1].map(|axis| self.extent[axis].max(extent[axis]));
            self.points.truncate(keep);
            self.points.extend(&self.added);
            let evicted = self.points.len().saturating_sub(self.capacity);
            self.points.drain(..evicted);
            reduced.evict(evicted);
        }
        Ok((fresh || view.x[0] >= reduced.from).then_some(reduced))
    }
    /// Draws the prepared view into `bounds`, taking the line's look from `style`.
    ///
    /// The line continues past the edges of `bounds`, so clip the session to them.
    /// `style` supplies color, width, caps and joins; its transform and range are replaced.
    pub fn draw(
        &self,
        paint: &mut crate::PaintSession<'_, '_>,
        bounds: Rect,
        style: PolylineDraw,
    ) -> Result<(), Error> {
        let (Some(reduced), Some(view)) = (&self.reduced, self.view) else {
            return Ok(());
        };
        let scale = [
            f64::from(bounds.width) / (view.x[1] - view.x[0]),
            f64::from(bounds.height) / (view.y[0] - view.y[1]),
        ];
        let offset = [
            f64::from(bounds.x) + (reduced.origin[0] - view.x[0]) * scale[0],
            f64::from(bounds.y) + (reduced.origin[1] - view.y[1]) * scale[1],
        ];
        let transform = Transform2D([
            scale[0] as f32,
            0.,
            0.,
            scale[1] as f32,
            offset[0] as f32,
            offset[1] as f32,
        ]);
        let points = VecDeque::as_slices(&self.points);
        let split = points.0.len();
        let Range { start, end } = self.shown;
        let shown = [
            &points.0[start.min(split)..end.min(split)],
            &points.1[start.max(split) - split..end.max(split) - split],
        ];
        let style = PolylineDraw {
            range: None,
            ..style.transform(transform)
        };
        paint.draw_points(shown, self.extent, style)
    }
    /// Retained points, including those outside the view.
    pub fn len(&self) -> usize {
        self.points.len()
    }
    /// Whether no points are retained.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
impl TraceView {
    fn valid(&self) -> bool {
        let spans = [self.x[1] - self.x[0], self.y[1] - self.y[0]];
        spans.into_iter().all(f64::is_normal)
            && spans[0] > 0.
            && self.size_pixels.iter().all(|v| v.is_finite() && *v > 0.)
    }
    fn margin(&self) -> f64 {
        MARGIN * (self.x[1] - self.x[0])
    }
    /// Data units per physical pixel.
    fn pixel(&self) -> [f64; 2] {
        [
            (self.x[1] - self.x[0]) / f64::from(self.size_pixels[0]),
            (self.y[1] - self.y[0]).abs() / f64::from(self.size_pixels[1]),
        ]
    }
}

/// Samples in one slice of the horizontal axis.
#[derive(Clone, Copy, Debug)]
struct Slice {
    end: f64,
    breaks: bool,
    first: f64,
    low: [f64; 2],
    high: [f64; 2],
    last: [f64; 2],
    low_first: bool,
}
impl Slice {
    #[inline]
    fn add(&mut self, at: [f64; 2]) {
        if at[1] < self.low[1] {
            self.low = at;
            self.low_first = false;
        }
        if at[1] > self.high[1] {
            self.high = at;
            self.low_first = true;
        }
        self.last = at;
    }
}
/// State after the last point that can no longer change.
#[derive(Clone, Copy, Debug, Default)]
struct Run {
    /// Points since the last gap.
    points: usize,
    last: [f64; 2],
}
#[derive(Debug)]
struct Reduced {
    stepped: bool,
    /// Width of a slice, a power of two.
    width: f64,
    origin: [f64; 2],
    /// Everything from here to the last retained point is covered.
    from: f64,
    /// Index of the next sample to read.
    next: u64,
    /// Horizontal position of every retained point. A gap repeats its neighbor's.
    xs: VecDeque<f64>,
    /// Points before those of the unfinished slice.
    settled: usize,
    run: Run,
    slice: Option<Slice>,
    pending_break: bool,
}
impl Reduced {
    fn new(
        view: TraceView,
        source: &impl TraceSource,
        samples: &Range<u64>,
        stepped: bool,
    ) -> Self {
        let from = view.x[0] - view.margin();
        let first = first_after(source, samples, from).saturating_sub(1);
        let next = first.max(samples.start);
        Self {
            stepped,
            width: view.pixel()[0].log2().floor().exp2(),
            origin: [view.x[0], (view.y[0] + view.y[1]) / 2.],
            from: if next == samples.start {
                f64::NEG_INFINITY
            } else {
                source.sample(next).x
            },
            next,
            xs: VecDeque::new(),
            settled: 0,
            run: Run::default(),
            slice: None,
            pending_break: false,
        }
    }
    fn reusable(&self, view: TraceView, source: &impl TraceSource, samples: &Range<u64>) -> bool {
        let pixel = view.pixel();
        let near =
            |axis: usize, value: f64| (value - self.origin[axis]).abs() <= PRECISION * pixel[axis];
        // Accept a little more than one octave, so a steady view cannot alternate.
        (pixel[0] * 0.45..=pixel[0] * 1.05).contains(&self.width)
            && view.x[0] >= self.from
            && view.x.iter().all(|&x| near(0, x))
            && view.y.iter().all(|&y| near(1, y))
            && (samples.start..=samples.end).contains(&self.next)
            && (self.next == samples.end || source.sample(self.next).x >= view.x[0] - view.margin())
    }
    /// Points for a view and its margins, with every slice full.
    fn capacity(&self, view: TraceView) -> usize {
        let slices = (view.x[1] - view.x[0] + 2. * view.margin()) / self.width;
        (slices.ceil() as usize + 4) * if self.stepped { 5 } else { 3 }
    }
    /// Reads samples up to a margin past the view. Returns how many retained
    /// points stay in front of `added`, or `None` if nothing changed.
    fn extend(
        &mut self,
        view: TraceView,
        source: &impl TraceSource,
        samples: &Range<u64>,
        added: &mut Vec<Point2D>,
    ) -> Option<usize> {
        let covered = self.slice.is_some_and(|slice| slice.last[0] > view.x[1]);
        if self.next == samples.end || covered {
            return None;
        }
        let until = view.x[1] + view.margin();
        let keep = self.settled;
        self.xs.truncate(keep);
        // One sample past the margin tells the next call that the view is covered.
        let end = (first_after(source, samples, until) + 1).min(samples.end);
        let mut unread = (self.next..end).map(|index| source.sample(index));
        while let Some(sample) = unread.next() {
            self.push(sample, added);
            // Most samples of a long history change nothing but their slice's extremes.
            let Some(mut slice) = self.slice else {
                continue;
            };
            let outside = unread.find(|sample| {
                let inside = sample.x < slice.end && sample.y.is_finite();
                if inside {
                    slice.add([sample.x, sample.y]);
                }
                !inside
            });
            self.slice = Some(slice);
            if let Some(sample) = outside {
                self.push(sample, added);
            }
        }
        self.next = self.next.max(end);
        // The unfinished slice is drawn now and replaced by the next call.
        if let Some(slice) = self.slice {
            let run = self.emit(self.run, slice, added);
            self.finish_run(run, added);
        }
        Some(keep)
    }
    fn push(&mut self, sample: TraceSample, added: &mut Vec<Point2D>) {
        if !sample.x.is_finite() || !sample.y.is_finite() {
            self.pending_break = true;
            return;
        }
        let at = [sample.x, sample.y];
        let breaks = sample.break_before || std::mem::take(&mut self.pending_break);
        if let Some(slice) = &mut self.slice
            && sample.x < slice.end
        {
            // A gap inside one slice is narrower than a pixel.
            slice.add(at);
            return;
        }
        if let Some(slice) = self.slice {
            self.run = self.emit(self.run, slice, added);
            self.settled = self.xs.len();
        }
        self.slice = Some(Slice {
            end: ((sample.x / self.width).floor() + 1.) * self.width,
            breaks,
            first: sample.x,
            low: at,
            high: at,
            last: at,
            low_first: true,
        });
    }
    fn emit(&mut self, mut run: Run, slice: Slice, added: &mut Vec<Point2D>) -> Run {
        if slice.breaks && run.points > 0 {
            self.finish_run(run, added);
            added.push(Point2D::gap());
            self.xs.push_back(run.last[0]);
            run = Run::default();
        }
        if self.stepped && run.points > 0 {
            self.point([slice.first, run.last[1]], added);
        }
        let ends = if slice.low_first {
            [slice.low, slice.high]
        } else {
            [slice.high, slice.low]
        };
        let mut last = ends[0];
        self.point(last, added);
        run.points += 1;
        for at in [Some(ends[1]), self.stepped.then_some(slice.last)] {
            if let Some(at) = at.filter(|at| *at != last) {
                self.point(at, added);
                run.points += 1;
                last = at;
            }
        }
        run.last = last;
        run
    }
    /// Gives a lone sample a length, so that its caps draw a dot.
    fn finish_run(&mut self, run: Run, added: &mut Vec<Point2D>) {
        if run.points == 1 {
            self.point([run.last[0] + self.width / 4., run.last[1]], added);
        }
    }
    fn point(&mut self, at: [f64; 2], added: &mut Vec<Point2D>) {
        let limit = f64::from(f32::MAX) / 1e6;
        let local = [0, 1].map(|i| (at[i] - self.origin[i]).clamp(-limit, limit) as f32);
        added.push(Point2D::new(local));
        self.xs.push_back(at[0]);
    }
    fn evict(&mut self, count: usize) {
        if count > 0 {
            self.xs.drain(..count);
            self.settled = self.settled.saturating_sub(count);
            self.from = self.xs.front().copied().unwrap_or(f64::INFINITY);
        }
    }
    /// Retained points from the one before the view to the one after it, without
    /// samples the source has dropped.
    fn shown(&self, view: TraceView, oldest: f64) -> Range<usize> {
        let dropped = self.xs.partition_point(|&x| x < oldest);
        let start = self.xs.partition_point(|&x| x < view.x[0]);
        let end = self.xs.partition_point(|&x| x <= view.x[1]);
        let start = start.saturating_sub(2).max(dropped);
        start..(end + 2).min(self.xs.len()).max(start)
    }
}
/// First index whose sample lies past `x`, or the end of `samples`.
fn first_after(source: &impl TraceSource, samples: &Range<u64>, x: f64) -> u64 {
    let (mut low, mut high) = (samples.start, samples.end);
    while low < high {
        let middle = low + (high - low) / 2;
        if source.sample(middle).x <= x {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

#[cfg(test)]
#[path = "trace_tests.rs"]
mod tests;
