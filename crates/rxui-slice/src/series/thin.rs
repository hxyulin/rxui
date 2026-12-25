//! Fewer points for a series with many samples in each column of pixels.
//!
//! A bucket of samples is half a column wide, or a little less, and becomes two points at equal
//! steps. So the scene has an ordinary series with a larger step, and no backend knows about this.
//! The points are the samples at their places. If the bucket has a lower or higher sample than
//! these and the next point, they are its lowest and its highest sample instead, in their order.
//! So a line that only rises or falls keeps its shape, and every peak keeps its height.
//!
//! Two points for half a column are closer to all samples than four for a whole one. A line with
//! noise has many peaks of almost the same height, and more of them stay.
//!
//! Buckets begin at multiples of their size, counted from the first sample ever. So a line that
//! scrolls keeps its points, and a new sample changes only the last bucket.
use super::Ring;
use crate::scene::{GAP, Instance};
use std::ops::Range;

/// Points of a bucket.
const POINTS: usize = 2;
/// Samples that are compared at the same time.
const LANES: usize = 8;

/// The points of a ring, of which each one stands for `every` samples.
pub(super) struct Thin<'a> {
    ring: &'a Ring,
    every: u64,
}
impl<'a> Thin<'a> {
    pub fn new(ring: &'a Ring, every: u32) -> Self {
        let every = u64::from(every);
        Self { ring, every }
    }
    /// The numbers of the points. A point has the number of its first sample, divided by `every`.
    pub fn points(&self) -> Range<u64> {
        let Ring { start, end, .. } = *self.ring;
        start / self.every..end.div_ceil(self.every).max(start / self.every)
    }
    /// The most points. The oldest and the newest one can have only some of their samples.
    pub fn room(&self) -> u64 {
        (self.ring.size as u64).div_ceil(self.every) + 1
    }
    /// Appends an entry of the scene.
    pub fn write(&self, entry: usize, out: &mut Vec<Instance>) {
        let (points, room) = (self.points(), self.room());
        let mut numbers = [0.; Instance::DATA];
        let first = (entry * Instance::DATA) as u64;
        let end = (first + Instance::DATA as u64).min(room);
        // The newest points at these places. At one place, the ring ends and begins again.
        let newest = points.end.max(1) - 1;
        let (lap, at) = (newest / room, newest % room);
        for (places, lap) in [
            (first..end.min(at + 1), Some(lap)),
            (first.max(at + 1)..end, lap.checked_sub(1)),
        ] {
            let Some(lap) = lap else { continue };
            let start = (lap * room + places.start).max(points.start);
            let end = (lap * room + places.end).min(points.end);
            let mut point = start;
            while point < end {
                let inside = (point % POINTS as u64) as usize;
                let count = (POINTS - inside).min((end - point) as usize);
                let bucket = self.bucket(point / POINTS as u64);
                let to = (point - lap * room - first) as usize;
                numbers[to..to + count].copy_from_slice(&bucket[inside..inside + count]);
                point += count as u64;
            }
        }
        out.push(Instance::data(&numbers));
    }
    /// The entries that differ after samples were added to a ring that had `old`, in ascending
    /// order.
    pub fn changed(&self, old: &Range<u64>) -> Vec<usize> {
        let (points, room) = (self.points(), self.room());
        let bucket = self.every * POINTS as u64;
        // The last bucket of the old samples also looks at the first one behind it.
        let first = old.end.saturating_sub(1) / bucket * POINTS as u64;
        let newest = first.max(points.start)..points.end;
        // The first bucket has lost samples.
        let oldest = match old.start == self.ring.start {
            true => 0..0,
            false => {
                let next = (points.start / POINTS as u64 + 1) * POINTS as u64;
                points.start..next.min(points.end)
            }
        };
        let per_entry = Instance::DATA as u64;
        let mut entries: Vec<_> = ([newest, oldest].into_iter())
            .flat_map(|points| points.rev().take(room as usize))
            .map(|point| (point % room / per_entry) as usize)
            .collect();
        entries.sort_unstable();
        entries.dedup();
        entries
    }
    fn value(&self, number: u64) -> f32 {
        self.ring.values[(number % self.ring.size as u64) as usize]
    }
    /// The samples with these numbers, which the ring has.
    fn slices(&self, numbers: &Range<u64>) -> [&[f32]; 2] {
        let size = self.ring.size;
        let from = (numbers.start % size as u64) as usize;
        let count = (numbers.end - numbers.start) as usize;
        let first = count.min(size - from);
        let values = &self.ring.values;
        [&values[from..from + first], &values[..count - first]]
    }
    /// The heights of the points of a bucket. Those without samples have no meaning.
    fn bucket(&self, bucket: u64) -> [f32; POINTS] {
        let first = bucket * self.every * POINTS as u64;
        let second = first + self.every;
        let end = second + self.every;
        let known = first.max(self.ring.start)..end.min(self.ring.end);
        if known.is_empty() {
            return [0.; POINTS];
        }
        let slices = self.slices(&known);
        let [low, high] = range(slices);
        if high >= GAP {
            return self.bucket_with_gap(second, known);
        }
        if known.start >= second || known.end <= second {
            // Only one point has samples. If it is the newest, the line ends at the newest one.
            return [self.value(known.end - 1); POINTS];
        }
        let points = [known.start, second].map(|n| self.value(n));
        // The line goes on to the first sample of the next bucket.
        let next = (self.ring.end > end).then(|| self.value(end));
        let next = next.filter(|v| *v < GAP).unwrap_or(points[1]);
        let span = [f32::min, f32::max].map(|f| f(f(points[0], points[1]), next));
        if low >= span[0] && high <= span[1] {
            return points;
        }
        let mut all = slices.into_iter().flatten();
        match all.find(|v| **v == low || **v == high) {
            Some(v) if *v == low => [low, high],
            _ => [high, low],
        }
    }
    /// The same for a bucket in which the line has a gap. A point is one if it has no sample that
    /// belongs to a line.
    fn bucket_with_gap(&self, second: u64, known: Range<u64>) -> [f32; POINTS] {
        let is_sample = |n: u64| self.ring.get(n).is_some();
        let is_drawn = |n: &u64| is_sample(*n) && (is_sample(n + 1) || *n > 0 && is_sample(n - 1));
        let mut points = [f32::MAX; POINTS];
        let mut peaks: Option<[(f32, u64); 2]> = None;
        for n in known.filter(is_drawn) {
            let v = self.value(n);
            let point = &mut points[usize::from(n >= second)];
            *point = if *point < GAP { *point } else { v };
            let [low, high] = peaks.unwrap_or([(v, n); 2]);
            peaks = Some([
                if v < low.0 { (v, n) } else { low },
                if v > high.0 { (v, n) } else { high },
            ]);
        }
        match peaks {
            Some([low, high]) if points[0] < GAP && points[1] < GAP => match low.1 < high.1 {
                true => [low.0, high.0],
                false => [high.0, low.0],
            },
            _ => points,
        }
    }
}
/// The lowest and the highest sample.
fn range(slices: [&[f32]; 2]) -> [f32; 2] {
    let lower = |a: f32, b: f32| if b < a { b } else { a };
    let higher = |a: f32, b: f32| if b > a { b } else { a };
    let (mut low, mut high) = ([f32::MAX; LANES], [f32::MIN; LANES]);
    let mut range = [f32::MAX, f32::MIN];
    let mut is_long = false;
    for slice in slices {
        let (chunks, rest) = slice.as_chunks::<LANES>();
        is_long |= !chunks.is_empty();
        for chunk in chunks {
            for i in 0..LANES {
                low[i] = lower(low[i], chunk[i]);
                high[i] = higher(high[i], chunk[i]);
            }
        }
        for v in rest {
            range = [lower(range[0], *v), higher(range[1], *v)];
        }
    }
    if is_long {
        range[0] = low.into_iter().fold(range[0], lower);
        range[1] = high.into_iter().fold(range[1], higher);
    }
    range
}

#[cfg(test)]
mod tests {
    use super::super::Series;
    use super::*;

    /// A number that looks random.
    fn noise(i: u64) -> f32 {
        ((i * 7919 + i * i * 104_729) % 1009) as f32
    }
    fn points(series: &Series, every: u32) -> Vec<f32> {
        let ring = series.0.ring.borrow();
        let thin = Thin::new(&ring, every);
        let mut entries = Vec::new();
        series.write_thin(every, &mut entries);
        let numbers: Vec<f32> = entries.iter().flat_map(|e| *e.numbers()).collect();
        (thin.points())
            .map(|p| numbers[(p % thin.room()) as usize])
            .collect()
    }

    #[test]
    fn peaks_keep_their_height() {
        for every in [2, 3, 7, 50] {
            let series = Series::new(1000);
            series.extend((0..1734).map(noise));
            let points = points(&series, every);
            let bucket = every as usize * POINTS;
            let first = 734 / every as usize;
            for number in (734_usize.next_multiple_of(bucket)..1734 - bucket).step_by(bucket) {
                let at = number / every as usize - first;
                // A peak at the border can be in the next one.
                let part = &points[at..(at + 2 * POINTS).min(points.len())];
                for i in number..number + bucket {
                    let v = noise(i as u64);
                    let [low, high] = range([part, &[]]);
                    assert!(low <= v && v <= high, "{every}, {i}");
                }
            }
        }
    }
    #[test]
    fn a_line_that_rises_keeps_its_samples() {
        let series = Series::new(1000);
        series.extend((0..1200).map(|i| (i * i) as f32));
        // The last point has the newest sample.
        let samples = points(&series, 5).into_iter().zip(40..239);
        for (point, place) in samples {
            assert_eq!(point, (place * 5 * place * 5) as f32);
        }
    }
    #[test]
    fn a_gap_stays_and_a_single_sample_draws_nothing() {
        let series = Series::new(100);
        series.extend((0..100).map(|i| match i {
            20..40 => f32::NAN,
            60..=80 if i % 2 == 0 => f32::NAN,
            _ => 5.,
        }));
        let gaps = points(&series, 5).into_iter().map(|v| v >= GAP);
        let wanted = (0..20).map(|p| (4..8).contains(&p) || (12..16).contains(&p));
        assert!(gaps.eq(wanted));
    }
    /// New samples write all entries that differ, for rings and frames of any size.
    #[test]
    fn new_samples_change_their_points() {
        for (size, every) in [
            (2, 2),
            (11, 2),
            (30, 3),
            (33, 4),
            (100, 3),
            (100, 40),
            (7, 9),
        ] {
            for start in 0..size as u64 * 2 {
                for count in [0, 1, 2, 3, 5, size as u64 / 2, size as u64, size as u64 + 3] {
                    let series = Series::new(size);
                    series.extend((0..start).map(noise));
                    let old = series.known();
                    let mut entries = Vec::new();
                    series.write_thin(every, &mut entries);
                    series.extend((start..start + count).map(noise));
                    series.thin_entries_since(every, &old, |at, new| {
                        entries[at..at + new.len()].copy_from_slice(new);
                    });
                    let mut all = Vec::new();
                    series.write_thin(every, &mut all);
                    // A place without a point can have any number.
                    let points = Thin::new(&series.0.ring.borrow(), every).points();
                    let room = (size as u64).div_ceil(every.into()) + 1;
                    assert!(points.end - points.start <= room);
                    for place in points.map(|p| (p % room) as usize) {
                        let number = |all: &[Instance]| {
                            all[place / Instance::DATA].numbers()[place % Instance::DATA]
                        };
                        assert_eq!(
                            number(&entries),
                            number(&all),
                            "{size} {every} {start} {count}"
                        );
                    }
                }
            }
        }
    }
}
