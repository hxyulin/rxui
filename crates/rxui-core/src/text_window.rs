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

    /// Load a known number of logical lines when every line fits in one row.
    /// This avoids materializing line lengths for an already indexed document.
    /// Include the final empty line after a trailing LF.
    ///
    /// # Panics
    /// Panics if `lines` is zero. An empty document has one line.
    pub fn reset_unwrapped(&mut self, lines: usize) {
        assert!(lines > 0, "a document has at least one line");
        self.top = 0;
        self.mounted = 0..0;
        self.lines = lines;
        self.breaks.clear();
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
        let mut first = self.breaks.partition_point(|b| b.line < old.start);
        let last = self.breaks.partition_point(|b| b.line < old.end);
        let wrapped = first != last;
        let mut count = 0;
        let mut added = Vec::new();
        for length in lengths {
            let line = old.start + count;
            count += 1;
            let mut continuations = length.saturating_sub(1) / self.width;
            // Keep the common prefix in place. Most edits within a very
            // long line don't change the number of continuation rows.
            if continuations > 0 && added.is_empty() {
                let same = self.breaks[first..last].partition_point(|b| b.line <= line);
                if same > 0 && self.breaks[first].line == line {
                    let keep = same.min(continuations);
                    first += keep;
                    continuations -= keep;
                }
            }
            for _ in 0..continuations {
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
        let stale = !visible || wrapped || inserted != 0;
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

    /// Map the current window to document offsets after [fit](Self::fit).
    /// For a browser, `offset` returns the absolute UTF-16 offset at a logical
    /// line and column. For the line just past the end, return the text length.
    /// Recompute after a document change, even when the visible rows stay put.
    pub fn projection(&self, offset: impl Fn(usize, usize) -> usize) -> TextProjection {
        let mut map = TextProjection::default();
        self.project_into(&mut map, offset);
        map
    }

    /// Refresh an existing [projection](Self::projection), reusing the
    /// storage for display-only breaks across edits and scrolls.
    pub fn project_into(&self, map: &mut TextProjection, offset: impl Fn(usize, usize) -> usize) {
        let rows = &self.mounted;
        let (line, column) = self.start(rows.start);
        let start = offset(line, column);
        let (line, column) = self.start(rows.end);
        // Exclude the LF before the first unmounted logical line.
        let end = offset(line, column)
            - usize::from(column == 0 && rows.end < self.total_rows() && !rows.is_empty());
        let first = self.breaks.partition_point(|b| b.row <= rows.start);
        map.breaks.clear();
        for b in &self.breaks[first..] {
            if b.row >= rows.end {
                break;
            }
            let at = offset(b.line, self.start(b.row).1);
            map.breaks.push((at, at - start + map.breaks.len()));
        }
        map.source = start..end;
    }
}

/// Maps offsets between an LF-normalized source and the displayed text,
/// which includes an extra LF at each continuation. See [TextWindow::projection].
/// Both sides use the same units. Browser input uses UTF-16.
#[derive(Debug, Default)]
pub struct TextProjection {
    source: Range<usize>,
    // Absolute source and local display offset of each inserted LF.
    breaks: Vec<(usize, usize)>,
}

impl TextProjection {
    /// Absolute range represented by this window before adding display breaks.
    pub fn source(&self) -> Range<usize> {
        self.source.clone()
    }

    /// Whether the mounted slice includes any display-only line breaks.
    pub fn wrapped(&self) -> bool {
        !self.breaks.is_empty()
    }

    /// Render the mounted text with an LF at each continuation.
    ///
    /// The callback reads ranges relative to the start of the mounted
    /// source. This lets an editor read its backing store once and reuse
    /// the offsets already computed by [TextWindow::project_into].
    pub fn display_text(&self, mut fragment: impl FnMut(Range<usize>) -> String) -> String {
        let mut start = 0;
        let mut text = String::new();
        for &(source, _) in &self.breaks {
            let end = source - self.source.start;
            text.push_str(&fragment(start..end));
            text.push('\n');
            start = end;
        }
        text.push_str(&fragment(start..self.source.len()));
        text
    }

    /// Map a document offset to the window, clipping at either edge.
    /// A caret exactly on a continuation goes to the start of the next row.
    pub fn local(&self, document: usize) -> usize {
        let at = document.clamp(self.source.start, self.source.end);
        at - self.source.start + self.breaks.partition_point(|&(src, _)| src <= at)
    }

    /// Map a local offset to the document. Both sides of a display-only LF
    /// map to the same position. Returns `None` outside the window.
    pub fn document(&self, local: usize) -> Option<usize> {
        let at = local - self.breaks.partition_point(|&(_, display)| display < local);
        (at <= self.source.len()).then(|| self.source.start + at)
    }

    /// Project a directed document selection as `[anchor, head]`. The second
    /// result tells the caller to use the document for offscreen selection.
    pub fn selection(&self, selection: [usize; 2]) -> ([usize; 2], bool) {
        let clipped = selection
            .iter()
            .any(|&p| p < self.source.start || p > self.source.end);
        (selection.map(|p| self.local(p)), clipped)
    }

    /// Map a local edit to the document. If it replaces a clipped selection
    /// (including Select All), replace that entire selection.
    pub fn replacement(&self, selection: [usize; 2], local: Range<usize>) -> Option<Range<usize>> {
        if local.start > local.end {
            return None;
        }
        let ([a, b], clipped) = self.selection(selection);
        if clipped && local == (a.min(b)..a.max(b)) {
            let [anchor, head] = selection;
            return Some(anchor.min(head)..anchor.max(head));
        }
        Some(self.document(local.start)?..self.document(local.end)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_continuations_from_a_single_mounted_slice() {
        let mut view = TextWindow::new(3);
        view.reset([3, 20, 1, 7]);
        view.scroll(8, 4);
        view.fit();
        let text = "abc\n01234567890123456789\nz\nabcdefg";
        let map = view.projection(|line, col| [0, 4, 25, 27, 34][line] + col);
        let mounted = &text[map.source()];
        assert_eq!(
            map.display_text(|r| mounted[r].to_owned()),
            "901\n234\n567\n89\nz\nabc\ndef\ng"
        );
    }

    #[test]
    fn unwrapped_load_discards_old_breaks_and_resets_the_viewport() {
        let mut view = TextWindow::new(4);
        view.reset([1000]);
        view.scroll(200, 5);
        assert!(view.fit());
        view.reset_unwrapped(100_000);
        assert!(view.fit());
        assert_eq!(view.mounted(), 0..10);
        assert_eq!(view.total_rows(), 100_000);
        assert_eq!(view.start(99_999), (99_999, 0));
        assert!(view.replace_lines(1..2, [9]));
        assert_eq!(view.total_rows(), 100_002);
        assert_eq!(view.start(3), (1, 8));
    }

    #[test]
    fn reused_projection_forgets_old_breaks_and_retains_storage() {
        let mut window = TextWindow::new(4);
        window.reset([12]);
        window.fit();
        let mut map = window.projection(|_, col| col);
        let capacity = map.breaks.capacity();
        assert!(map.wrapped());
        window.reset_unwrapped(1);
        window.fit();
        window.project_into(&mut map, |line, _| line * 2);
        assert_eq!(map.source(), 0..2);
        assert_eq!(map.breaks.capacity(), capacity);
        assert!(!map.wrapped());
    }

    #[test]
    fn projected_replacements_respect_continuations_and_clipped_selections() {
        let mut view = TextWindow::new(4);
        view.reset([500]);
        view.scroll(35, 4);
        view.fit();
        let projected = view.projection(|line, column| {
            assert_eq!(line, 0);
            column
        });
        assert_eq!(projected.source(), 124..172);
        assert_eq!(projected.selection([500, 0]), ([59, 0], true));
        assert_eq!(projected.replacement([500, 0], 0..59), Some(0..500));
        assert_eq!(projected.replacement([500, 0], 0..60), None);
        assert_eq!(projected.replacement([127, 129], 3..6), Some(127..129));
        assert_eq!(projected.replacement([130, 130], 4..5), Some(128..128));
        assert_eq!(projected.document(usize::MAX), None);
        for i in 124..=172 {
            assert_eq!(projected.document(projected.local(i)), Some(i));
        }
    }

    #[test]
    fn projected_offsets_use_the_document_index_for_non_bmp_characters() {
        let mut view = TextWindow::new(2);
        // "𠮷ab\n" uses three scalar columns and five UTF-16 units including LF.
        view.reset([3, 0]);
        view.fit();
        let projection = view.projection(|line, column| match (line, column) {
            (0, 0) => 0,
            (0, 2) => 3,
            (2, 0) => 5,
            _ => unreachable!(),
        });
        assert_eq!(projection.source(), 0..5);
        assert_eq!(projection.selection([5, 3]), ([6, 4], false));
        assert_eq!(projection.document(3), Some(3));
        assert_eq!(projection.document(4), Some(3));
        assert_eq!(projection.document(6), Some(5));
    }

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
    fn edits_preserving_some_wraps_match_a_fresh_index() {
        let mut lengths = vec![12, 9, 4, 18, 13];
        let mut window = TextWindow::new(4);
        window.reset(lengths.iter().copied());
        for (old, new) in [
            (0..2, &[11, 10][..]),
            (0..1, &[8]),
            (0..3, &[8, 4, 5, 20]),
            (2..5, &[6, 1]),
            (1..3, &[14, 4, 14]),
        ] {
            window.fit();
            assert!(window.replace_lines(old.clone(), new.iter().copied()));
            lengths.splice(old, new.iter().copied());
            let mut fresh = TextWindow::new(4);
            fresh.reset(lengths.iter().copied());
            assert_eq!(window.total_rows(), fresh.total_rows());
            for row in 0..fresh.total_rows() {
                assert_eq!(window.start(row), fresh.start(row));
            }
        }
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
