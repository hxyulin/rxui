//! Where the characters of an edited text are: its paragraphs, their lines, and the places of
//! carets.
//!
//! Every paragraph has its number of lines, and only those near the view and the caret have places.
//! After an edit, the paragraphs before and after it keep both.
use crate::text::{Caret, CaretLine, Fit, FontStyle, TextEngine};
use std::{hash::BuildHasher, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

struct Paragraph {
    /// Of its text, which is enough to find what an edit left as it was.
    hash: u64,
    len: usize,
    /// Its number of lines.
    count: usize,
    /// Empty until somebody needs the places. The bytes count from the start of the paragraph.
    lines: Vec<CaretLine>,
}
/// How a text is laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    pub style: FontStyle,
    /// Where lines break. Without it, everything is one line.
    pub width: Option<f32>,
    /// The part of the free room that is at the left.
    pub share: f32,
}
impl Shape {
    fn fit(&self) -> Fit {
        self.width.map_or(Fit::Line, Fit::Wrap)
    }
    pub fn glyphs(
        &self,
        text: &mut dyn TextEngine,
        paragraph: &str,
        raster: f32,
        out: &mut Vec<crate::text::Glyph>,
    ) -> [f32; 2] {
        match self.width {
            Some(width) if self.share > 0. => {
                text.aligned_glyphs(paragraph, &self.style, width, self.share, raster, out)
            }
            _ => text.glyphs(paragraph, &self.style, self.fit(), raster, out),
        }
    }
}
/// A place in a text: the line and the distance from the left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Place {
    pub line: usize,
    pub x: f32,
}
/// A position in a text. At the end of a line that wraps, the caret can be there or before the
/// first character of the next line, which is the same byte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Position {
    pub at: usize,
    pub is_end: bool,
}
#[derive(Default)]
pub(crate) struct Lines {
    paragraphs: Vec<Paragraph>,
    shape: Option<Shape>,
}
/// A paragraph with its first byte and its first line.
#[derive(Clone, Copy)]
struct Found {
    index: usize,
    start: usize,
    line: usize,
}

fn split<'a>(text: &'a str, shape: &Shape) -> impl Iterator<Item = &'a str> {
    let wraps = shape.width.is_some();
    text.split(move |c| wraps && c == '\n')
}
impl Lines {
    /// Notes the current text. Only paragraphs that changed are measured.
    pub fn update(&mut self, engine: &mut dyn TextEngine, text: &str, shape: Shape) {
        if self.shape != Some(shape) {
            self.paragraphs.clear();
            self.shape = Some(shape);
        }
        let new: Vec<(u64, &str)> = split(text, &shape)
            .map(|p| (rustc_hash::FxBuildHasher.hash_one(p), p))
            .collect();
        let old = &self.paragraphs;
        let is_same =
            |(old, new): &(&Paragraph, &(u64, &str))| (old.hash, old.len) == (new.0, new.1.len());
        let head = old.iter().zip(&new).take_while(is_same).count();
        let most = old.len().min(new.len()) - head;
        let tail = old.iter().rev().zip(new.iter().rev()).take(most);
        let tail = tail.take_while(is_same).count();
        let changed = new[head..new.len() - tail].iter().map(|&(hash, p)| {
            let height = match shape.width {
                Some(_) if !p.is_empty() => engine.measure(p, &shape.style, shape.fit())[1],
                _ => shape.style.line_height,
            };
            Paragraph {
                hash,
                len: p.len(),
                count: ((height / shape.style.line_height).round() as usize).max(1),
                lines: Vec::new(),
            }
        });
        let end = old.len() - tail;
        self.paragraphs.splice(head..end, changed);
    }
    pub fn is_for(&self, shape: &Shape) -> bool {
        self.shape == Some(*shape)
    }
    /// How far a line reaches to the right.
    pub fn width(&self, line: usize) -> f32 {
        let found = self.all().find(|(found, p)| found.line + p.count > line);
        let line = found.and_then(|(found, p)| p.lines.get(line - found.line));
        let carets = line.into_iter().flat_map(|l| &l.carets);
        carets.fold(0f32, |x, c| x.max(c.x))
    }
    /// How many lines there are.
    pub fn count(&self) -> usize {
        self.paragraphs.iter().map(|p| p.count).sum()
    }
    fn all(&self) -> impl Iterator<Item = (Found, &Paragraph)> {
        let (mut start, mut line) = (0, 0);
        self.paragraphs.iter().enumerate().map(move |(index, p)| {
            let found = Found { index, start, line };
            (start, line) = (start + p.len + 1, line + p.count);
            (found, p)
        })
    }
    fn paragraph_at(&self, at: usize) -> Option<(Found, &Paragraph)> {
        self.all().find(|(found, p)| at <= found.start + p.len)
    }
    /// Finds the places in the paragraphs of some lines and next to some positions. With `forgets`,
    /// it forgets those of all others.
    pub fn need(
        &mut self,
        engine: &mut dyn TextEngine,
        text: &str,
        lines: &Range<usize>,
        positions: &[usize],
        forgets: bool,
    ) {
        let Some(shape) = self.shape else {
            return;
        };
        let carets: Vec<usize> = (positions.iter())
            .filter_map(|&at| Some(self.paragraph_at(at)?.0.index))
            .collect();
        let (mut start, mut line) = (0, 0);
        for (index, p) in self.paragraphs.iter_mut().enumerate() {
            let is_near = line < lines.end && line + p.count > lines.start
                || carets.iter().any(|caret| caret.abs_diff(index) <= 1);
            if !is_near {
                if forgets {
                    p.lines = Vec::new();
                }
            } else if p.lines.is_empty() {
                let text = &text[start..start + p.len];
                engine.caret_lines(text, &shape.style, shape.fit(), shape.share, &mut p.lines);
                // Both count the same lines, but a wrong count must not lose a line.
                debug_assert_eq!(p.lines.len(), p.count, "{text:?}");
                p.count = p.lines.len().max(1);
            }
            (start, line) = (start + p.len + 1, line + p.count);
        }
    }
    /// The paragraphs of some lines: their bytes and their first line.
    pub fn paragraphs(&self, lines: Range<usize>) -> impl Iterator<Item = (Range<usize>, usize)> {
        let near = move |(found, p): &(Found, &Paragraph)| {
            found.line < lines.end && found.line + p.count > lines.start
        };
        (self.all().filter(near)).map(|(found, p)| (found.start..found.start + p.len, found.line))
    }
    /// The line of a position in its paragraph, with the numbers of both.
    fn line_of(&self, position: Position) -> Option<(Found, usize, &CaretLine)> {
        let (found, p) = self.paragraph_at(position.at)?;
        let at = position.at - found.start;
        let mut n = p.lines.partition_point(|l| l.range.start <= at);
        n = n.checked_sub(1)?;
        if position.is_end && n > 0 && p.lines[n].range.start == at {
            n -= 1;
        }
        Some((found, n, &p.lines[n]))
    }
    /// Where the caret of a position is, if its paragraph has places.
    pub fn place(&self, position: Position) -> Option<Place> {
        let (found, n, line) = self.line_of(position)?;
        let at = position.at - found.start;
        let next = line.carets.partition_point(|c| c.at <= at);
        let x = line.carets[next.checked_sub(1)?].x;
        Some(Place {
            line: found.line + n,
            x,
        })
    }
    /// The position that is closest to a place, in one line.
    pub fn position(&self, place: Place) -> Option<Position> {
        let is_there = |(found, p): &(Found, &Paragraph)| {
            (found.line..found.line + p.count).contains(&place.line)
        };
        let (found, p) = self.all().find(is_there)?;
        let n = place.line - found.line;
        let line = p.lines.get(n)?;
        let far = |c: &&Caret| (c.x - place.x).abs();
        let closest = line
            .carets
            .iter()
            .min_by(|a, b| far(a).total_cmp(&far(b)))?;
        Some(Position {
            at: found.start + closest.at,
            is_end: closest.at == line.range.end && n + 1 < p.lines.len(),
        })
    }
    /// The start and the end of the line of a position, in the order of the text.
    pub fn line_ends(&self, position: Position) -> Option<[Position; 2]> {
        let (found, n, line) = self.line_of(position)?;
        let is_last = self.paragraphs[found.index].lines.len() == n + 1;
        Some([
            Position {
                at: found.start + line.range.start,
                is_end: false,
            },
            Position {
                at: found.start + line.range.end,
                is_end: !is_last,
            },
        ])
    }
    /// The next position to the left or right on the screen. None if the order on the screen is
    /// that of the text, or if there is no place in this direction.
    pub fn beside(&self, position: Position, to_left: bool) -> Option<Position> {
        let (found, n, line) = self.line_of(position)?;
        if line.carets.windows(2).all(|c| c[0].x <= c[1].x) {
            return None;
        }
        let x = self.place(position)?.x;
        let sign = if to_left { -1. } else { 1. };
        let far = |c: &Caret| (c.x - x) * sign;
        let ahead = line.carets.iter().filter(|c| far(c) > 0.01);
        let apart = |c: &Caret| (found.start + c.at).abs_diff(position.at);
        let next = ahead.min_by(|a, b| {
            let by_place = match (far(a) - far(b)).abs() < 0.01 {
                true => std::cmp::Ordering::Equal,
                false => far(a).total_cmp(&far(b)),
            };
            by_place.then(apart(a).cmp(&apart(b)))
        });
        let is_last = self.paragraphs[found.index].lines.len() == n + 1;
        match next {
            Some(c) => Some(Position {
                at: found.start + c.at,
                is_end: c.at == line.range.end && !is_last,
            }),
            // Text from right to left goes on in the other direction.
            None => {
                let is_rtl = line.carets.first()?.x > line.carets.last()?.x;
                let [start, end] = [line.range.start, line.range.end].map(|at| found.start + at);
                let whole = &self.paragraphs;
                match to_left == is_rtl {
                    true if n + 1 < whole[found.index].lines.len() => Some(Position {
                        at: end,
                        is_end: false,
                    }),
                    true if found.index + 1 < whole.len() => Some(Position {
                        at: end + 1,
                        is_end: false,
                    }),
                    false if n > 0 => Some(Position {
                        at: start,
                        is_end: true,
                    }),
                    false if start > 0 => Some(Position {
                        at: start - 1,
                        is_end: false,
                    }),
                    _ => Some(position),
                }
            }
        }
    }
    /// The boxes behind a selection in some lines: the line, the left and the right. A selected
    /// line break is as wide as `line_break`.
    pub fn bars(
        &self,
        selection: &Range<usize>,
        lines: Range<usize>,
        line_break: f32,
        out: &mut Vec<(usize, f32, f32)>,
    ) {
        for (found, p) in self.all() {
            if found.start >= selection.end {
                break;
            }
            for (n, line) in p.lines.iter().enumerate() {
                if !lines.contains(&(found.line + n)) {
                    continue;
                }
                let range = found.start + line.range.start..found.start + line.range.end;
                let is_break = n + 1 == p.lines.len() && selection.contains(&range.end);
                let extra = if is_break { line_break } else { 0. };
                let selected = selection.start.saturating_sub(found.start)
                    ..selection.end.saturating_sub(found.start);
                bars_of_line(line, &selected, extra, |from, to| {
                    out.push((found.line + n, from, to))
                });
            }
        }
    }
    /// The first line of the paragraph at a position, and its number of lines.
    #[cfg(feature = "accessibility")]
    pub fn place_of(&self, at: usize) -> Option<(usize, usize)> {
        (self.paragraph_at(at)).map(|(found, p)| (found.line, p.count))
    }
    /// The line of a paragraph that has only one, if it has places.
    #[cfg(feature = "accessibility")]
    pub fn only_line(&self, at: usize) -> Option<&CaretLine> {
        let (_, p) = self.paragraph_at(at)?;
        if let [line] = &p.lines[..] {
            Some(line)
        } else {
            None
        }
    }
}
/// The boxes behind selected characters of one line, which can be apart if directions mix.
pub(crate) fn bars_of_line(
    line: &CaretLine,
    selected: &Range<usize>,
    line_break: f32,
    mut add: impl FnMut(f32, f32),
) {
    let mut bar: Option<[f32; 2]> = None;
    let characters = line.carets.iter().filter(|c| selected.contains(&c.at));
    for c in characters.filter(|c| c.x != c.end) {
        let [from, to] = [c.x.min(c.end), c.x.max(c.end)];
        match &mut bar {
            Some([left, right]) if from <= *right + 0.01 && to >= *left - 0.01 => {
                (*left, *right) = (left.min(from), right.max(to));
            }
            _ => {
                if let Some([left, right]) = bar.replace([from, to]) {
                    add(left, right);
                }
            }
        }
    }
    if line_break > 0. {
        let x = line.carets.last().map_or(0., |c| c.x);
        match &mut bar {
            Some([_, right]) if (*right - x).abs() < 0.01 => *right += line_break,
            _ => add(x, x + line_break),
        }
    }
    if let Some([left, right]) = bar {
        add(left, right);
    }
}

/// The start of the paragraph of a position.
pub(crate) fn paragraph_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}
/// The end of the paragraph of a position, before its line break.
pub(crate) fn paragraph_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |i| at + i)
}
/// The position some paragraphs further with the same number of characters before it. For keys that
/// come before a frame has found the places.
pub(crate) fn paragraphs_away(text: &str, at: usize, by: isize) -> usize {
    let mut start = paragraph_start(text, at);
    let column = text[start..at].graphemes(true).count();
    for _ in 0..by.unsigned_abs() {
        if by < 0 {
            if start == 0 {
                return 0;
            }
            start = paragraph_start(text, start - 1);
        } else {
            let end = paragraph_end(text, start);
            if end == text.len() {
                return end;
            }
            start = end + 1;
        }
    }
    let end = paragraph_end(text, start);
    let mut characters = text[start..end].grapheme_indices(true);
    characters.nth(column).map_or(end, |(i, _)| start + i)
}
