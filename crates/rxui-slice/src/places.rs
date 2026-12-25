//! Places in the arrays of a tree that no element uses.
use std::ops::Range;

/// Free places. The elements of a row need some that follow each other, so those of a list come
/// back as runs. Single elements use other single places first, so that they leave the runs whole.
#[derive(Debug, Default)]
pub(crate) struct Places {
    single: Vec<u32>,
    /// In order, apart from the last one used. None of them touches another.
    runs: Vec<Range<u32>>,
    /// No run is longer. It can be too large.
    longest: u32,
}
impl Places {
    /// Gives back the place of one element.
    pub fn put(&mut self, at: u32) {
        self.single.push(at);
    }
    /// Gives back the places of many rows, and joins them where they touch.
    pub fn put_runs(&mut self, new: impl IntoIterator<Item = Range<u32>>) {
        for run in new {
            match self.runs.last_mut() {
                Some(last) if last.end == run.start => last.end = run.end,
                _ => self.runs.push(run),
            }
        }
        self.runs.sort_unstable_by_key(|r| r.start);
        self.runs.dedup_by(|next, last| {
            let touches = last.end == next.start;
            if touches {
                last.end = next.end;
            }
            touches
        });
        self.longest = self.runs.iter().map(|r| r.end - r.start).max().unwrap_or(0);
    }
    /// A place for one element.
    pub fn take(&mut self) -> Option<u32> {
        self.single.pop().or_else(|| self.take_run(1))
    }
    /// The first of `count` places that follow each other.
    pub fn take_run(&mut self, count: u32) -> Option<u32> {
        if count > self.longest {
            return None;
        }
        // The rows of a list are made one after the other, so the last one used often has more.
        let fits = |r: &Range<u32>| r.end - r.start >= count;
        let Some(at) = self.runs.iter().rposition(fits) else {
            self.longest = count - 1;
            return None;
        };
        let run = &mut self.runs[at];
        let first = run.start;
        run.start += count;
        if run.start == run.end {
            self.runs.remove(at);
        }
        Some(first)
    }
    /// How many more rows of this length the runs can give.
    pub fn rows(&self, length: usize) -> usize {
        let rows = self.runs.iter().map(|r| r.len() / length.max(1));
        rows.sum()
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.single.len() + self.runs.iter().map(ExactSizeIterator::len).sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_of_other_lengths_use_the_same_places() {
        let mut places = Places::default();
        // Records can come back in any order.
        places.put_runs([30..33, 27..30, 0..3]);
        assert_eq!((places.len(), places.rows(3), places.rows(4)), (9, 3, 1));
        assert_eq!(places.take_run(5), Some(27));
        assert_eq!(places.take_run(4), None);
        assert_eq!(places.take_run(3), Some(0));
        places.put_runs([0..3, 27..32]);
        assert_eq!(places.runs, [0..3, 27..33]);
    }
    #[test]
    fn single_elements_use_runs_last() {
        let mut places = Places::default();
        places.put_runs([5..7]);
        places.put(9);
        assert_eq!(
            [places.take(), places.take(), places.take()],
            [Some(9), Some(5), Some(6)]
        );
        assert_eq!((places.take(), places.len()), (None, 0));
    }
}
