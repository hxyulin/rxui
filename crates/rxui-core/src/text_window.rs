//! A fixed-height viewport over a document with occasional very long lines.
use std::ops::Range;

/// A sliding window of display rows. All indices start at zero.
///
/// Supply logical line lengths, excluding LF, in the units used by your document
/// (for example Unicode scalars). A continuation is a display boundary only.
/// Keep the empty line after a trailing LF. There is no copy of the text here.
#[derive(Debug)]
pub struct TextWindow {
    top: usize,
    height: usize,
    mounted: Range<usize>,
    lines: usize,
    width: usize,
    // One entry per continuation, sorted by logical line and by display row.
    breaks: Vec<Break>,
}

#[derive(Debug)]
struct Break {
    line: usize,
    row: usize,
}

impl TextWindow {
    /// Start with one empty line. Split lines longer than `width` into rows.
    pub fn new(width: usize) -> Self {
        Self {
            top: 0,
            height: 24,
            mounted: 0..1,
            lines: 1,
            width: width.max(1),
            breaks: Vec::new(),
        }
    }

    /// Load line lengths. Scroll back to the beginning on the next [fit](Self::fit).
    ///
    /// # Panics
    /// Panics for an empty iterator. An empty document has one zero-length line.
    pub fn reset(&mut self, lengths: impl IntoIterator<Item = usize>) {
        self.top = 0;
        self.mounted = 0..0;
        self.replace_lines(0..self.lines, lengths);
    }

    /// Update only the complete logical lines touched by an edit, including the
    /// first and last changed lines. Returns true if the old projection is stale.
    /// Call [fit](Self::fit) afterwards.
    ///
    /// # Panics
    /// Panics for an invalid or empty old range, or an empty replacement.
    /// Include the line on either side of a removed LF in the old range.
    pub fn replace_lines(
        &mut self,
        old: Range<usize>,
        lengths: impl IntoIterator<Item = usize>,
    ) -> bool {
        assert!(old.start < old.end && old.end <= self.lines);
        let visible = self.row(old.start, 0) >= self.mounted.start
            && self.row(old.end, 0) <= self.mounted.end;
        let first = self.breaks.partition_point(|b| b.line < old.start);
        let last = self.breaks.partition_point(|b| b.line < old.end);
        let mut count = 0;
        let mut added = Vec::new();
        for length in lengths {
            let line = old.start + count;
            count += 1;
            for _ in 0..length.saturating_sub(1) / self.width {
                added.push(Break { line, row: 0 });
            }
        }
        assert!(count > 0);
        self.lines = self.lines - old.len() + count;
        let inserted = added.len();
        if first != last || inserted != 0 || old.len() != count {
            self.breaks.splice(first..last, added);
            for (i, b) in self.breaks.iter_mut().enumerate().skip(first) {
                if i >= first + inserted {
                    b.line = b.line - old.len() + count;
                }
                b.row = b.line + i + 1;
            }
        }
        let stale = !visible || first != last || inserted != 0;
        if stale {
            self.mounted = 0..0;
        } else {
            self.mounted.end = self.mounted.end.saturating_sub(old.len()) + count;
        }
        stale
    }

    /// Number of display rows in the whole document.
    pub fn total_rows(&self) -> usize {
        self.lines + self.breaks.len()
    }

    /// The mounted rows, including overscan on either side of the viewport.
    pub fn mounted(&self) -> Range<usize> {
        self.mounted.clone()
    }

    /// Number of rows in the viewport, including partial rows.
    pub fn height(&self) -> usize {
        self.height
    }

    /// Upper bound on the number of rows to patch before requesting a new window.
    pub fn capacity(&self) -> usize {
        self.height * 4
    }

    /// Update the requested viewport before calling [fit](Self::fit).
    pub fn scroll(&mut self, top: usize, height: usize) {
        self.top = top;
        self.height = height.clamp(4, usize::MAX / 4);
    }

    /// Bring a display row into the requested viewport.
    pub fn reveal(&mut self, row: usize) {
        if row.abs_diff(self.top) > self.height * 2 {
            self.top = row.saturating_sub(self.height / 2);
        } else if row < self.top {
            self.top = row;
        } else if row - self.top >= self.height {
            self.top = row + 1 - self.height;
        }
    }

    /// Return true if a new slice is needed. Small scrolls keep the current
    /// input, selection and composition intact.
    pub fn fit(&mut self) -> bool {
        let total = self.total_rows();
        self.top = self.top.min(total.saturating_sub(self.height));
        let margin = self.height / 4;
        let next = if self.mounted.end <= total
            && self.mounted.len() <= self.capacity()
            && self.mounted.start <= self.top.saturating_sub(margin)
            && self.mounted.end >= total.min(self.top + self.height + margin)
        {
            return false;
        } else {
            self.top.saturating_sub(self.height)..total.min(self.top + self.height * 2)
        };
        let changed = next != self.mounted;
        self.mounted = next;
        changed
    }

    /// Logical line and column at the beginning of a display row.
    pub fn start(&self, row: usize) -> (usize, usize) {
        let line = row - self.breaks.partition_point(|b| b.row <= row);
        (line, (row - self.row(line, 0)) * self.width)
    }

    /// Display row containing a logical position, including a caret at end of line.
    pub fn row(&self, line: usize, column: usize) -> usize {
        let before = self.breaks.partition_point(|b| b.line < line);
        let through = self.breaks.partition_point(|b| b.line <= line);
        line + before + (column / self.width).min(through - before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolling_does_not_remount_on_each_tick() {
        let mut window = TextWindow::new(32);
        window.reset(std::iter::repeat_n(4, 100_001));
        window.scroll(50_000, 20);
        assert!(window.fit());
        assert_eq!(window.mounted(), 49_980..50_040);
        window.scroll(50_001, 20);
        assert!(!window.fit());
        window.reveal(100_000);
        assert!(window.fit());
        assert_eq!(window.mounted(), 99_961..100_001);
        assert!(!window.replace_lines(100_000..100_001, [3, 5]));
        assert_eq!(window.mounted().end, 100_002);
        assert!(window.replace_lines(0..1, [4]));
        assert!(window.fit());
    }

    #[test]
    fn continuations_survive_line_insertions_and_removal() {
        let mut window = TextWindow::new(4);
        window.reset([8, 0, 9, 0]);
        assert!(window.fit());
        assert_eq!(window.total_rows(), 7);
        assert_eq!(window.start(1), (0, 4));
        assert_eq!(window.row(0, 8), 1);
        assert_eq!(window.start(5), (2, 8));
        assert_eq!(window.start(6), (3, 0));
        assert!(window.replace_lines(0..2, [1]));
        assert!(window.fit());
        assert_eq!(window.start(3), (1, 8));
        assert!(window.replace_lines(1..2, [1, 17]));
        assert!(window.fit());
        assert_eq!(window.start(6), (2, 16));
        assert_eq!(window.start(7), (3, 0));
    }
}
