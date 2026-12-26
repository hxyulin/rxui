//! Samples that a canvas draws as a line.
use crate::{
    follow::{Follow, Followed, count_set, request_sweep},
    scene::{GAP, Instance},
    seal::identity,
    trace,
};
use std::{cell::RefCell, fmt, ops::Range, rc::Rc};

mod thin;
use thin::Thin;

/// The most samples that a series can keep. The GPU can look at so many in one buffer.
const MOST: usize = 1 << 20;

struct Ring {
    values: Vec<f32>,
    size: usize,
    /// The number of samples ever added. The next one goes to this place modulo the size.
    end: u64,
    /// Samples before this one are gone.
    start: u64,
    /// The first sample after the last `clear`.
    origin: u64,
}
struct Inner {
    follow: Follow,
    ring: RefCell<Ring>,
}
impl Followed for Inner {
    fn follow(&self) -> &Follow {
        &self.follow
    }
}

/// The last samples of something that is measured at equal steps.
///
/// A clone is another handle to the same samples, and [`Self::snapshot`] copies them. [`Canvas::series`](crate::Canvas::series) draws
/// them, and follows them without running the closure of the canvas again.
///
/// With eight or more samples in each column of pixels, the line gets four points per column, which
/// keep the lowest and the highest sample. It then looks almost the same: a peak can be up to a
/// quarter of a pixel beside its place. So drawing does not take longer with more samples.
///
/// ```
/// use rxui_core::*;
///
/// struct Page {
///     load: Series,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.canvas(|this, c| {
///             let [width, height] = c.size();
///             let plot = Plot::new([0., 0., width, height], 0. ..100.);
///             c.series(&this.load, &plot, Stroke::new(2., theme::ACCENT));
///         })
///         .height(120.);
///     }
/// }
/// ```
#[derive(Clone)]
pub struct Series(Rc<Inner>);
impl fmt::Debug for Series {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Series").field(&self.samples()).finish()
    }
}
identity! {
    <> Series: |s: &Self| Rc::as_ptr(&s.0);
}
impl Series {
    fn with(inner: Inner) -> Self {
        let inner = Rc::new(inner);
        trace::note_source::<Self>(&inner);
        Self(inner)
    }
    /// Makes an empty series that keeps the last `capacity` samples.
    ///
    /// # Panics
    /// If `capacity` is less than 2 or more than 1,048,576.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn new(capacity: usize) -> Self {
        assert!(
            (2..=MOST).contains(&capacity),
            "a series keeps from 2 to {MOST} samples, not {capacity}"
        );
        Self::with(Inner {
            follow: Follow::new(),
            ring: RefCell::new(Ring {
                values: Vec::new(),
                size: capacity,
                end: 0,
                start: 0,
                origin: 0,
            }),
        })
    }
    /// Copies the samples with their numbers into a series of its own, for example to freeze a
    /// chart. In a binding or a part, it follows this series like [`Self::samples`].
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn snapshot(&self) -> Self {
        self.follow();
        let ring = self.0.ring.borrow();
        Self::with(Inner {
            follow: Follow::new(),
            ring: RefCell::new(Ring {
                values: ring.values.clone(),
                ..*ring
            }),
        })
    }
    /// Adds a sample. If the series is full, the oldest one goes. A sample that is not a finite
    /// number, or not below 1e30, leaves a gap in the line.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn push(&self, sample: f32) {
        self.extend([sample]);
    }
    /// Adds samples in this order.
    ///
    /// # Panics
    /// If the iterator uses this series.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn extend(&self, samples: impl IntoIterator<Item = f32>) {
        {
            let ring = &mut *self.0.ring.borrow_mut();
            for sample in samples {
                let is_sample = sample.is_finite() && sample < GAP;
                let sample = if is_sample { sample } else { f32::MAX };
                let at = (ring.end % ring.size as u64) as usize;
                match ring.values.get_mut(at) {
                    Some(old) => *old = sample,
                    None => ring.values.push(sample),
                }
                ring.end += 1;
            }
            ring.start = ring.start.max(ring.end.saturating_sub(ring.size as u64));
        }
        self.changed();
    }
    /// Removes all samples. The next one still gets the next number.
    #[cfg_attr(feature = "devtools", track_caller)]
    pub fn clear(&self) {
        {
            let ring = &mut *self.0.ring.borrow_mut();
            (ring.start, ring.origin) = (ring.end, ring.end);
        }
        self.changed();
    }
    #[cfg_attr(feature = "devtools", track_caller)]
    fn changed(&self) {
        count_set(&self.0.follow);
        self.0.follow.changed();
    }
    /// How many samples it keeps at most.
    pub fn capacity(&self) -> usize {
        self.0.ring.borrow().size
    }
    /// The numbers of the samples that it has. The first sample ever has the number 0. A binding
    /// or a part that calls this runs again for each sample.
    pub fn samples(&self) -> Range<u64> {
        self.follow();
        let ring = self.0.ring.borrow();
        ring.start..ring.end
    }
    /// The sample with a number, unless it is gone or a gap. It follows like
    /// [`Self::samples`].
    pub fn get(&self, number: u64) -> Option<f32> {
        self.follow();
        self.0.ring.borrow().get(number)
    }
    /// The smallest and the largest sample, for example for the scale of a chart. It reads all
    /// samples, and follows like [`Self::samples`].
    pub fn range(&self) -> Option<[f32; 2]> {
        self.follow();
        let ring = self.0.ring.borrow();
        let all = (ring.start..ring.end).filter_map(|n| ring.get(n));
        all.fold(None, |range: Option<[f32; 2]>, v| {
            let [low, high] = range.unwrap_or([v; 2]);
            Some([low.min(v), high.max(v)])
        })
    }
    pub(crate) fn follow(&self) {
        if self.0.follow.read() {
            request_sweep(self.0.clone());
        }
    }

    /// The samples without following them.
    pub(crate) fn known(&self) -> Range<u64> {
        let ring = self.0.ring.borrow();
        ring.start..ring.end
    }
    /// Notes that something reads this series and does not follow it.
    #[cfg(debug_assertions)]
    pub(crate) fn read_loosely(&self) {
        self.0.follow.read_loosely();
    }
    /// The first sample after the last [`Self::clear`].
    pub(crate) fn origin(&self) -> u64 {
        self.0.ring.borrow().origin
    }
    /// The entry of the scene with the state of the ring. `lead` is the place of the oldest
    /// sample on its line.
    pub(crate) fn head(&self, lead: f32) -> Instance {
        let ring = self.0.ring.borrow();
        let first = ring.start % ring.size as u64;
        Instance::data(&[
            ring.size as f32,
            first as f32,
            (ring.end - ring.start) as f32,
            lead,
        ])
    }
    /// How many entries the ring has.
    pub(crate) fn entries(&self) -> usize {
        self.capacity().div_ceil(Instance::DATA)
    }
    /// Appends some entries of the ring.
    pub(crate) fn write(&self, entries: Range<usize>, out: &mut Vec<Instance>) {
        let ring = self.0.ring.borrow();
        for entry in entries {
            let start = (entry * Instance::DATA).min(ring.values.len());
            let end = (start + Instance::DATA).min(ring.values.len());
            out.push(Instance::data(&ring.values[start..end]));
        }
    }
    /// The entries with samples that were added after the sample `end` came.
    pub(crate) fn entries_since(&self, end: u64) -> [Range<usize>; 2] {
        let ring = self.0.ring.borrow();
        let size = ring.size as u64;
        if ring.end == end {
            return [0..0, 0..0];
        }
        let all = 0..ring.size.div_ceil(Instance::DATA);
        if ring.end - end >= size {
            return [all, 0..0];
        }
        let entry = |n: u64| (n % size) as usize / Instance::DATA;
        let (first, last) = (entry(end), entry(ring.end - 1));
        match end % size <= (ring.end - 1) % size {
            true => [first..last + 1, 0..0],
            // It went over the end of the ring.
            false if first <= last => [all, 0..0],
            false => [0..last + 1, first..all.end],
        }
    }
    /// The same as [`Self::head`], with a point for each `every` samples.
    pub(crate) fn thin_head(&self, every: u32, start: f64) -> Instance {
        let ring = self.0.ring.borrow();
        let thin = Thin::new(&ring, every);
        let points = thin.points();
        Instance::data(&[
            thin.room() as f32,
            (points.start % thin.room()) as f32,
            (points.end - points.start) as f32,
            (points.start as f64 - start) as f32,
        ])
    }
    /// Appends all entries with a point for each `every` samples.
    pub(crate) fn write_thin(&self, every: u32, out: &mut Vec<Instance>) {
        let ring = self.0.ring.borrow();
        let thin = Thin::new(&ring, every);
        let entries = thin.room().div_ceil(Instance::DATA as u64) as usize;
        out.reserve(entries);
        (0..entries).for_each(|entry| thin.write(entry, out));
    }
    /// Gives the entries that [`Self::write_thin`] writes in another way than when the series had
    /// the samples `old`.
    pub(crate) fn thin_entries_since(
        &self,
        every: u32,
        old: &Range<u64>,
        mut write: impl FnMut(usize, &[Instance]),
    ) {
        let ring = self.0.ring.borrow();
        let thin = Thin::new(&ring, every);
        let mut entries = Vec::new();
        for run in thin.changed(old).chunk_by(|a, b| a + 1 == *b) {
            entries.clear();
            run.iter().for_each(|e| thin.write(*e, &mut entries));
            write(run[0], &entries);
        }
    }
}
impl Ring {
    fn get(&self, number: u64) -> Option<f32> {
        let value = (self.start..self.end)
            .contains(&number)
            .then(|| self.values[(number % self.size as u64) as usize]);
        value.filter(|v| *v < GAP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_series_keeps_the_last_samples() {
        let series = Series::new(30);
        assert_eq!(series.range(), None);
        series.extend((0..100).map(|v| v as f32));
        series.push(f32::NAN);
        assert_eq!(series.samples(), 71..101);
        assert_eq!(series.range(), Some([71., 99.]));
        assert_eq!((series.get(70), series.get(71)), (None, Some(71.)));
        assert_eq!(series.get(100), None);
        series.clear();
        assert_eq!((series.samples(), series.range()), (101..101, None));
    }
    /// The entries that are written have all samples that are new.
    #[test]
    fn new_samples_change_their_entries() {
        for size in [2, 11, 30, 33, 100] {
            for start in 0..size as u64 * 2 {
                for count in 0..size as u64 + 3 {
                    let series = Series::new(size);
                    series.extend((0..start).map(|v| v as f32));
                    let mut entries = Vec::new();
                    series.write(0..series.entries(), &mut entries);
                    series.extend((start..start + count).map(|v| v as f32));
                    for part in series.entries_since(start) {
                        let mut new = Vec::new();
                        series.write(part.clone(), &mut new);
                        entries[part].copy_from_slice(&new);
                    }
                    let mut all = Vec::new();
                    series.write(0..series.entries(), &mut all);
                    assert_eq!(entries, all, "{size} {start} {count}");
                }
            }
        }
    }
}
