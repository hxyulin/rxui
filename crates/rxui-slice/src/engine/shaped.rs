//! Text that cosmic-text shapes, kept without its size and width.
//!
//! cosmic-text shapes words but does not let others keep them. So the cache holds whole
//! paragraphs, and a changed paragraph is shaped again.
use super::{
    Caret, CaretLine, TextStyle, attrs, cosmic,
    images::{Face, Images, Pen},
};
use rustc_hash::{FxBuildHasher, FxHashMap};
use std::{hash::BuildHasher, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

/// Paragraphs to keep. When there are more, the older half goes.
const MAX_LINES: usize = 4096;

struct Entry {
    text: Box<str>,
    weight: u16,
    tabular: bool,
    line: cosmic::ShapeLine,
    used: u64,
}
#[derive(Default)]
pub(super) struct ShapedLines {
    entries: FxHashMap<u64, Entry>,
    clock: u64,
    scratch: cosmic::ShapeBuffer,
    laid: Vec<cosmic::LayoutLine>,
}
impl std::fmt::Debug for ShapedLines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShapedLines")
            .field("entries", &self.entries.len())
            .finish_non_exhaustive()
    }
}

/// The paragraphs of a text. A line break at the end starts an empty one.
pub(super) fn paragraphs(text: &str) -> impl Iterator<Item = &str> {
    paragraph_ranges(text).map(|range| &text[range])
}
pub(super) fn paragraph_ranges(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut ended = true;
    let lines = cosmic::LineIter::new(text);
    lines
        .map(Some)
        .chain([None])
        .filter_map(move |line| match line {
            Some((line, ending)) => {
                ended = ending != cosmic::LineEnding::None;
                Some(line)
            }
            None => ended.then_some(text.len()..text.len()),
        })
}

fn has_rtl(text: &str) -> bool {
    !text.is_ascii()
        && text.chars().any(|c| {
            matches!(c,
                '\u{590}'..='\u{8ff}' | '\u{200f}' | '\u{202b}' | '\u{202e}' | '\u{2067}'
                | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'
                | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
        })
}

impl ShapedLines {
    fn line(
        &mut self,
        fonts: &mut cosmic::FontSystem,
        family: Option<&str>,
        text: &str,
        style: &TextStyle,
    ) -> u64 {
        self.clock += 1;
        let key = FxBuildHasher.hash_one((text, style.weight, style.tabular));
        if let Some(entry) = self.entries.get_mut(&key)
            && *entry.text == *text
            && (entry.weight, entry.tabular) == (style.weight, style.tabular)
        {
            entry.used = self.clock;
            return key;
        }
        if self.entries.len() >= MAX_LINES {
            let mut ages: Vec<u64> = self.entries.values().map(|e| e.used).collect();
            let middle = ages.len() / 2;
            let (_, &mut middle, _) = ages.select_nth_unstable(middle);
            self.entries.retain(|_, e| e.used > middle);
        }
        let line = shape(fonts, family, text, style);
        self.entries.insert(
            key,
            Entry {
                text: text.into(),
                weight: style.weight,
                tabular: style.tabular,
                line,
                used: self.clock,
            },
        );
        key
    }
    /// Width of one line that is not kept.
    pub fn width(
        &mut self,
        fonts: &mut cosmic::FontSystem,
        family: Option<&str>,
        text: &str,
        style: &TextStyle,
    ) -> f32 {
        let line = shape(fonts, family, text, style);
        lay_out(&line, &mut self.scratch, &mut self.laid, text, style, None);
        self.laid.iter().fold(0., |width, line| width.max(line.w))
    }
    /// Appends the lines of one paragraph without the carets at their ends. In text from right to
    /// left, a caret is at the right of its character. A glyph for several characters is divided
    /// evenly.
    pub fn carets(
        &mut self,
        fonts: &mut cosmic::FontSystem,
        family: Option<&str>,
        text: &str,
        style: &TextStyle,
        width: Option<f32>,
        out: &mut Vec<CaretLine>,
    ) {
        let key = self.line(fonts, family, text, style);
        let line = &self.entries[&key].line;
        lay_out(line, &mut self.scratch, &mut self.laid, text, style, width);
        // The spaces where a line breaks belong to it, but have no glyphs.
        let first = |line: &cosmic::LayoutLine| line.glyphs.iter().map(|g| g.start).min();
        let mut start = 0;
        for (n, line) in self.laid.iter().enumerate() {
            let next = self.laid[n + 1..].iter().find_map(first);
            let end = next.unwrap_or(text.len()).max(start);
            let mut carets = Vec::new();
            line_carets(line, &text[start..end], start, &mut carets);
            out.push(CaretLine {
                range: start..end,
                carets,
            });
            start = end;
        }
    }
    #[expect(clippy::too_many_arguments, reason = "parts of one engine")]
    pub fn lay_out(
        &mut self,
        fonts: &mut cosmic::FontSystem,
        family: Option<&str>,
        text: &str,
        style: &TextStyle,
        width: Option<f32>,
        images: &mut Images,
        mut pen: Option<&mut Pen<'_>>,
    ) -> [f32; 2] {
        let mut size = [0f32; 2];
        for text in paragraphs(text) {
            if text.is_empty() {
                size[1] += style.line_height;
                continue;
            }
            let key = self.line(fonts, family, text, style);
            let line = &self.entries[&key].line;
            lay_out(line, &mut self.scratch, &mut self.laid, text, style, width);
            for line in &self.laid {
                size[0] = size[0].max(line.w);
                if let Some(pen) = &mut pen {
                    let (ascent, descent) = (line.max_ascent, line.max_descent);
                    let baseline = size[1] + (style.line_height - (ascent + descent)) / 2. + ascent;
                    // A line from right to left is at the right already.
                    let start = match pen.aligned {
                        Some(_) => {
                            let left = line.glyphs.iter().fold(f32::INFINITY, |x, g| x.min(g.x));
                            pen.start_of_line(line.w) - if left.is_finite() { left } else { 0. }
                        }
                        None => 0.,
                    };
                    for glyph in &line.glyphs {
                        let face = Face {
                            font: glyph.font_id,
                            weight: glyph.font_weight.0,
                            italic: glyph
                                .cache_key_flags
                                .contains(cosmic::CacheKeyFlags::FAKE_ITALIC),
                            size: (glyph.font_size * pen.scale).to_bits(),
                        };
                        let position = [
                            start + glyph.x + glyph.font_size * glyph.x_offset,
                            baseline + glyph.y - glyph.font_size * glyph.y_offset,
                        ];
                        images.draw(fonts, face, glyph.glyph_id, position, pen);
                    }
                }
                size[1] += style.line_height;
            }
        }
        size
    }
}
/// Appends the places of the characters in one line, whose first byte is `first`.
fn line_carets(line: &cosmic::LayoutLine, text: &str, first: usize, out: &mut Vec<Caret>) {
    // Start, end, left, right and direction of what is drawn for the same characters.
    let mut clusters: Vec<(usize, usize, f32, f32, bool)> = Vec::new();
    for glyph in &line.glyphs {
        let (left, right) = (glyph.x, glyph.x + glyph.w);
        match clusters.last_mut() {
            Some(last) if (last.0, last.1) == (glyph.start, glyph.end) => {
                (last.2, last.3) = (last.2.min(left), last.3.max(right));
            }
            _ => clusters.push((glyph.start, glyph.end, left, right, glyph.level.is_rtl())),
        }
    }
    clusters.sort_by_key(|c| c.0);
    let mut last = 0.;
    let mut clusters = clusters.into_iter().peekable();
    let mut characters = (text.grapheme_indices(true))
        .map(|c| first + c.0)
        .peekable();
    while let Some(at) = characters.next() {
        while clusters.peek().is_some_and(|c| c.1 <= at) {
            clusters.next();
        }
        let Some(&(start, end, left, right, rtl)) = clusters.peek().filter(|c| c.0 <= at) else {
            out.push(Caret {
                at,
                x: last,
                end: last,
            });
            continue;
        };
        let mut inside = vec![at];
        while let Some(more) = characters.next_if(|next| *next < end) {
            inside.push(more);
        }
        // The first one usually starts the cluster. A mark of its own can come before.
        debug_assert!(start <= at);
        let edge = |part: f32| match rtl {
            true => right - (right - left) * part,
            false => left + (right - left) * part,
        };
        let count = inside.len() as f32;
        out.extend(inside.into_iter().enumerate().map(|(n, at)| Caret {
            at,
            x: edge(n as f32 / count),
            end: edge((n + 1) as f32 / count),
        }));
        last = edge(1.);
    }
}
fn shape(
    fonts: &mut cosmic::FontSystem,
    family: Option<&str>,
    text: &str,
    style: &TextStyle,
) -> cosmic::ShapeLine {
    let attrs = cosmic::AttrsList::new(&attrs(family, style));
    cosmic::ShapeLine::new(fonts, text, &attrs, cosmic::Shaping::Advanced, 8)
}
fn lay_out(
    line: &cosmic::ShapeLine,
    scratch: &mut cosmic::ShapeBuffer,
    laid: &mut Vec<cosmic::LayoutLine>,
    text: &str,
    style: &TextStyle,
    width: Option<f32>,
) {
    // Without wrapping, cosmic-text can lose the first word of a line that starts against the
    // direction of its paragraph. It keeps the word if it wraps at no limit.
    let wrap = if width.is_some() || has_rtl(text) {
        cosmic::Wrap::Word
    } else {
        cosmic::Wrap::None
    };
    laid.clear();
    line.layout_to_buffer(
        scratch,
        style.size,
        width,
        wrap,
        cosmic::Ellipsize::None,
        None,
        laid,
        None,
        cosmic::Hinting::Disabled,
    );
}
