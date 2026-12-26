//! Shaped paragraphs, kept without their size and width. A changed one is shaped again as a whole.
use super::{
    Caret, CaretLine, FontStyle, Request,
    fonts::Fonts,
    images::{Face, Images, Pen},
};
use rustc_hash::{FxBuildHasher, FxHashMap};
use rxui_text::Ellipsize;
use std::{hash::BuildHasher, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

/// Paragraphs to keep. When there are more, the older half goes.
const MAX_LINES: usize = 4096;

struct Entry {
    text: Box<str>,
    request: Request,
    line: rxui_text::ShapeLine,
    used: u64,
}
#[derive(Default)]
pub(super) struct ShapedLines {
    entries: FxHashMap<u64, Entry>,
    clock: u64,
    scratch: rxui_text::LayoutBuffer,
    laid: Vec<rxui_text::LayoutLine>,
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
    let lines = rxui_text::LineIter::new(text);
    lines
        .map(Some)
        .chain([None])
        .filter_map(move |line| match line {
            Some((line, ending)) => {
                ended = ending != rxui_text::LineEnding::None;
                Some(line)
            }
            None => ended.then_some(text.len()..text.len()),
        })
}

impl ShapedLines {
    fn line(&mut self, fonts: &mut Fonts, text: &str, style: &FontStyle) -> u64 {
        self.clock += 1;
        let request = fonts.request(style);
        let key = FxBuildHasher.hash_one((text, request));
        if let Some(entry) = self.entries.get_mut(&key)
            && *entry.text == *text
            && entry.request == request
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
        let line = shape(fonts, text, style);
        self.entries.insert(
            key,
            Entry {
                text: text.into(),
                request,
                line,
                used: self.clock,
            },
        );
        key
    }
    /// Width of one line that is not kept.
    pub fn width(&mut self, fonts: &mut Fonts, text: &str, style: &FontStyle) -> f32 {
        let line = shape(fonts, text, style);
        measure(&line, &mut self.scratch, style, None, Ellipsize::None).0
    }
    /// Appends the lines of one paragraph without the carets at their ends. In text from right to
    /// left, a caret is at the right of its character. A glyph for several characters is divided
    /// evenly.
    pub fn carets(
        &mut self,
        fonts: &mut Fonts,
        text: &str,
        style: &FontStyle,
        width: Option<f32>,
        out: &mut Vec<CaretLine>,
    ) {
        let key = self.line(fonts, text, style);
        let line = &self.entries[&key].line;
        lay_out(
            line,
            &mut self.scratch,
            &mut self.laid,
            style,
            width,
            Ellipsize::None,
        );
        push_carets(&self.laid, text, out);
    }
    pub fn lay_out(
        &mut self,
        fonts: &mut Fonts,
        text: &str,
        style: &FontStyle,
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
            let key = self.line(fonts, text, style);
            let line = &self.entries[&key].line;
            let Some(pen) = &mut pen else {
                let (widest, lines) =
                    measure(line, &mut self.scratch, style, width, Ellipsize::None);
                size[0] = size[0].max(widest);
                (0..lines).for_each(|_| size[1] += style.line_height);
                continue;
            };
            lay_out(
                line,
                &mut self.scratch,
                &mut self.laid,
                style,
                width,
                Ellipsize::None,
            );
            for line in &self.laid {
                size[0] = size[0].max(line.w);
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
                    let face = Face::of(glyph, pen.scale);
                    let position = [
                        start + glyph.x + glyph.font_size * glyph.x_offset,
                        baseline + glyph.y - glyph.font_size * glyph.y_offset,
                    ];
                    images.draw(fonts, face, glyph.glyph_id, position, pen);
                }
                size[1] += style.line_height;
            }
        }
        size
    }
}
/// Appends the lines of a paragraph without the carets at their ends.
pub(super) fn push_carets(laid: &[rxui_text::LayoutLine], text: &str, out: &mut Vec<CaretLine>) {
    // The spaces where a line breaks belong to it, but have no glyphs.
    let first = |line: &rxui_text::LayoutLine| line.glyphs.iter().map(|g| g.start).min();
    let mut start = 0;
    for (n, line) in laid.iter().enumerate() {
        let next = laid[n + 1..].iter().find_map(first);
        let end = next.unwrap_or(text.len()).max(start);
        let mut carets = Vec::with_capacity(line.glyphs.len() + 1);
        line_carets(line, &text[start..end], start, &mut carets);
        out.push(CaretLine {
            range: start..end,
            carets,
        });
        start = end;
    }
}
/// Appends the places of the characters in one line, whose first byte is `first`.
fn line_carets(line: &rxui_text::LayoutLine, text: &str, first: usize, out: &mut Vec<Caret>) {
    // Start, end, left, right and direction of what is drawn for the same characters.
    let mut clusters: Vec<(usize, usize, f32, f32, bool)> = Vec::with_capacity(line.glyphs.len());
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
        // Their places follow when their number is known.
        let begin = out.len();
        let more = std::iter::from_fn(|| characters.next_if(|next| *next < end));
        out.extend(
            std::iter::once(at)
                .chain(more)
                .map(|at| Caret { at, x: 0., end: 0. }),
        );
        // The first one usually starts the cluster. A mark of its own can come before.
        debug_assert!(start <= at);
        let edge = |part: f32| match rtl {
            true => right - (right - left) * part,
            false => left + (right - left) * part,
        };
        let inside = &mut out[begin..];
        let count = inside.len() as f32;
        for (n, caret) in inside.iter_mut().enumerate() {
            caret.x = edge(n as f32 / count);
            caret.end = edge((n + 1) as f32 / count);
        }
        last = edge(1.);
    }
}
fn shape(fonts: &mut Fonts, text: &str, style: &FontStyle) -> rxui_text::ShapeLine {
    let faces = [fonts.face(style)];
    let attrs = rxui_text::AttrsList::new(&fonts.attrs(style));
    fonts.shape(text, &attrs, &faces, false)
}
/// The width of the widest line, and the number of lines.
pub(super) fn measure(
    line: &rxui_text::ShapeLine,
    scratch: &mut rxui_text::LayoutBuffer,
    style: &FontStyle,
    width: Option<f32>,
    ellipsize: Ellipsize,
) -> (f32, usize) {
    line.measure(scratch, style.size, width, ellipsize)
}
pub(super) fn lay_out(
    line: &rxui_text::ShapeLine,
    scratch: &mut rxui_text::LayoutBuffer,
    laid: &mut Vec<rxui_text::LayoutLine>,
    style: &FontStyle,
    width: Option<f32>,
    ellipsize: Ellipsize,
) {
    line.layout_to_buffer(scratch, style.size, width, ellipsize, laid);
}
