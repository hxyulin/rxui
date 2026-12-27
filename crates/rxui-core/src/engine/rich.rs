//! Text with several styles. `rxui-text` shapes it with a style for each part.
use super::{
    Engine, blank_line_break,
    fonts::Set,
    images::{Face, Pen},
    shaped,
};
use crate::style::Ellipsis;
use crate::text::{CaretLine, Fit, FontStyle, RichText, Span, TextPart};
use rustc_hash::FxBuildHasher;
use rxui_text::Ellipsize;
use std::{borrow::Cow, hash::BuildHasher, ops::Range};

/// Texts to keep. When there are more, all go.
const MAX_TEXTS: usize = 512;

#[derive(Debug)]
pub(super) struct Shaped {
    text: Box<str>,
    /// Where each part ends, and what changes its glyphs.
    spans: Box<[(usize, u64)]>,
    request: super::Request,
    /// The last paragraph can be cut.
    is_cut: bool,
    lines: Vec<rxui_text::ShapeLine>,
}
/// The part of a text that a number of lines shows.
struct Limited<'a> {
    text: Cow<'a, str>,
    spans: Cow<'a, [Span]>,
    /// Where the paragraph starts that is cut. Up to there, and in it, a byte is at the same place
    /// as in the whole text.
    last: usize,
    /// Where its letters end. An ellipsis can follow that is not in the whole text.
    end: usize,
    ellipsize: Ellipsize,
}
/// Whether a paragraph that starts at `at` is the one to cut.
fn cut_at(limited: Option<&Limited<'_>>, at: usize) -> Ellipsize {
    match limited {
        Some(limited) if limited.last == at => limited.ellipsize,
        _ => Ellipsize::None,
    }
}
/// Line breaks become spaces, and each byte keeps its place.
fn blank(text: &str) -> Cow<'_, str> {
    if !text.contains(|c| blank_line_break(c) != c) {
        return text.into();
    }
    let same = |c: char| match (blank_line_break(c) != c, c.len_utf8()) {
        (false, _) => c,
        (true, 1) => ' ',
        // A space that is as long as the other line breaks.
        (true, _) => '\u{2003}',
    };
    text.chars().map(same).collect()
}

/// A text without line breaks, which become spaces, and its spans.
fn in_one_line<'a>(text: &'a str, spans: &'a [Span]) -> (Cow<'a, str>, Cow<'a, [Span]>) {
    if !text.contains(|c| blank_line_break(c) != c) {
        return (text.into(), spans.into());
    }
    let (mut line, mut ends, mut start) = (String::new(), Vec::new(), 0);
    for span in spans {
        line.push_str(&super::one_line(&text[start..span.end()]));
        ends.push(span.with_end(line.len()));
        start = span.end();
    }
    line.push_str(&super::one_line(&text[start..]));
    (line.into(), ends.into())
}

impl Engine {
    /// Finds what a text shows in at most `lines` lines. None if that is all of it.
    fn limit_lines<'a>(
        &mut self,
        text: &'a str,
        spans: &'a [Span],
        style: &FontStyle,
        width: f32,
        lines: usize,
        ellipsis: Ellipsis,
    ) -> Option<Limited<'a>> {
        let cut = |lines| match ellipsis {
            Ellipsis::Start => Ellipsize::Start(lines),
            Ellipsis::Middle => Ellipsize::Middle(lines),
            Ellipsis::End => Ellipsize::End(lines),
        };
        if lines <= 1 {
            return Some(Limited {
                text: blank(text),
                spans: spans.into(),
                last: 0,
                end: text.len(),
                ellipsize: cut(1),
            });
        }
        let key = self.shape_rich(text, spans, style, false);
        let mut shaped = self.rich[&key].lines.iter();
        let mut left = lines;
        for range in shaped::paragraph_ranges(text) {
            let count = match range.is_empty() {
                true => 1,
                false => {
                    let line = shaped.next()?;
                    let scratch = &mut self.scratch;
                    shaped::measure(line, scratch, style, Some(width), Ellipsize::None).1
                }
            };
            let is_end = range.end == text.len();
            if count < left || count == left && is_end {
                left -= count;
                continue;
            }
            let whole = text.len();
            let mut spans = Cow::Borrowed(spans);
            let (before, paragraph) = (&text[..range.start], &text[range.clone()]);
            let text: Cow<'_, str> = if ellipsis != Ellipsis::End {
                [before, &blank(&text[range.start..])].concat().into()
            } else if count > left {
                text[..range.end].into()
            } else {
                // The paragraph fits, and only the ellipsis tells that others follow.
                [before, paragraph, "…"].concat().into()
            };
            if text.len() > range.end && ellipsis == Ellipsis::End {
                let end = text.len();
                let inside = range.end + 1..end;
                if spans.iter().any(|span| inside.contains(&span.end())) {
                    let ends = spans.iter().map(|span| match inside.contains(&span.end()) {
                        true => span.with_end(end),
                        false => *span,
                    });
                    spans = ends.collect();
                }
            }
            return Some(Limited {
                text,
                spans,
                last: range.start,
                end: match ellipsis {
                    Ellipsis::End => range.end,
                    _ => whole,
                },
                ellipsize: cut(left),
            });
        }
        None
    }
    fn shape_rich(&mut self, text: &str, spans: &[Span], style: &FontStyle, is_cut: bool) -> u64 {
        let mut request = self.fonts.request(style);
        for span in spans {
            // A part in another font can look different in each size.
            request.4 = request.4.max(self.fonts.request(&span.style_in(style)).4);
        }
        let fonts: Box<[(usize, u64)]> = spans.iter().map(|s| (s.end(), s.font())).collect();
        let key = FxBuildHasher.hash_one((text, &fonts, request, is_cut));
        if let Some(known) = self.rich.get(&key)
            && *known.text == *text
            && known.spans == fonts
            && known.request == request
            && known.is_cut == is_cut
        {
            return key;
        }
        if self.rich.len() >= MAX_TEXTS {
            self.rich.clear();
        }
        let mut lines = Vec::new();
        let count = shaped::paragraphs(text)
            .filter(|line| !line.is_empty())
            .count();
        for line in shaped::paragraphs(text).filter(|line| !line.is_empty()) {
            // Paragraphs are parts of the text.
            let first = line.as_ptr() as usize - text.as_ptr() as usize;
            let last = first + line.len();
            let mut list =
                rxui_text::AttrsList::new(&self.fonts.attrs(style).metadata(spans.len()));
            let mut faces = Vec::with_capacity(spans.len() + 1);
            let mut start = 0;
            for (n, span) in spans.iter().enumerate() {
                let range = start.max(first)..span.end().min(last);
                start = span.end();
                let style = span.style_in(style);
                // The face only matters if the paragraph has a part of the span.
                faces.push(match range.is_empty() {
                    true => (Set::Few, None),
                    false => self.fonts.face(&style),
                });
                if !range.is_empty() {
                    let attrs = self
                        .fonts
                        .attrs(&style)
                        .font_scale(span.font_scale())
                        .metadata(n);
                    list.add_span(range.start - first..range.end - first, &attrs);
                }
            }
            faces.push(match start < last {
                true => self.fonts.face(style),
                false => (Set::Few, None),
            });
            let has_ellipsis = is_cut && lines.len() + 1 == count;
            lines.push(self.fonts.shape(line, &list, &faces, has_ellipsis));
        }
        self.rich.insert(
            key,
            Shaped {
                text: text.into(),
                spans: fonts,
                request,
                is_cut,
                lines,
            },
        );
        key
    }
    fn limited<'a>(&mut self, rich: &RichText<'a>) -> Option<Limited<'a>> {
        let Fit::Lines {
            width,
            lines,
            ellipsis,
        } = rich.fit
        else {
            return None;
        };
        let lines = lines as usize;
        self.limit_lines(rich.text, rich.spans, &rich.style, width, lines, ellipsis)
    }
    /// Appends the lines of a text with [`Fit::Lines`]. The letters that do not show are where the
    /// ellipsis is.
    pub(super) fn limited_carets(
        &mut self,
        rich: &RichText<'_>,
        share: f32,
        out: &mut Vec<CaretLine>,
    ) {
        let limited = self.limited(rich);
        let (text, spans) = match &limited {
            Some(limited) => (&*limited.text, &*limited.spans),
            None => (rich.text, rich.spans),
        };
        let Fit::Lines { width, .. } = rich.fit else {
            return;
        };
        let key = self.shape_rich(text, spans, &rich.style, limited.is_some());
        let mut lines = self.rich[&key].lines.iter();
        for mut range in shaped::paragraph_ranges(text) {
            let cut = cut_at(limited.as_ref(), range.start);
            let start = out.len();
            if !range.is_empty()
                && let Some(line) = lines.next()
            {
                if cut != Ellipsize::None {
                    range.end = rich.text.len();
                }
                let (scratch, laid) = (&mut self.scratch, &mut self.laid);
                shaped::lay_out(line, scratch, laid, &rich.style, Some(width), cut);
                if let Some(limited) = limited.as_ref().filter(|_| cut != Ellipsize::None) {
                    let end = limited.end - range.start;
                    for glyph in laid.iter_mut().flat_map(|line| &mut line.glyphs) {
                        if glyph.end > end {
                            (glyph.start, glyph.end) = (end, end);
                        }
                    }
                }
                shaped::push_carets(laid, &rich.text[range.clone()], out);
            }
            if out.len() == start {
                out.push(CaretLine::default());
            }
            let count = out.len();
            for (n, line) in out.iter_mut().enumerate().skip(start) {
                line.range = line.range.start + range.start..line.range.end + range.start;
                for caret in &mut line.carets {
                    caret.at += range.start;
                }
                let end = match n + 1 == count {
                    true => range.end,
                    false => line.range.end,
                };
                line.finish(end, rich.fit, share);
            }
        }
    }
    /// Lays a text out, and gives its glyphs to a pen if there is one.
    pub(super) fn lay_out_rich(
        &mut self,
        rich: &RichText<'_>,
        mut pen: Option<(&mut Pen<'_>, &mut Vec<TextPart>)>,
    ) -> [f32; 2] {
        let RichText { style, fit, .. } = rich;
        if rich.text.is_empty() {
            return [0., style.line_height];
        }
        let (mut text, mut spans) = match fit {
            Fit::Wrap(_) | Fit::Lines { .. } => (rich.text.into(), rich.spans.into()),
            _ => in_one_line(rich.text, rich.spans),
        };
        if self.fonts.is_empty() {
            let lines = shaped::paragraphs(&text).count();
            return [0., lines as f32 * style.line_height];
        }
        if let Fit::Ellipsis(width) = *fit
            && let Some(shown) = self.cut_rich(&text, &spans, style, width)
        {
            if shown.0.is_empty() {
                return [0., style.line_height];
            }
            (text, spans) = (shown.0.into(), shown.1.into());
        }
        let width = match fit {
            Fit::Wrap(width) | Fit::Lines { width, .. } => Some(*width),
            _ => None,
        };
        let limited = self.limited(rich);
        if let Some(limited) = &limited {
            (text, spans) = (limited.text.clone(), limited.spans.clone());
        }
        let key = self.shape_rich(&text, &spans, style, limited.is_some());
        let mut lines = self.rich[&key].lines.iter();
        let first = pen.as_ref().map_or(0, |(pen, _)| pen.out.len());
        let mut size = [0f32; 2];
        for range in shaped::paragraph_ranges(&text) {
            let cut = cut_at(limited.as_ref(), range.start);
            if range.is_empty() {
                size[1] += style.line_height;
                continue;
            }
            let Some(line) = lines.next() else { break };
            if pen.is_none() {
                let (widest, lines) = shaped::measure(line, &mut self.scratch, style, width, cut);
                size[0] = size[0].max(widest);
                (0..lines).for_each(|_| size[1] += style.line_height);
                continue;
            }
            shaped::lay_out(line, &mut self.scratch, &mut self.laid, style, width, cut);
            for line in &self.laid {
                size[0] = size[0].max(line.w);
                if let Some((pen, parts)) = &mut pen {
                    let (ascent, descent) = (line.max_ascent, line.max_descent);
                    let baseline = size[1] + (style.line_height - (ascent + descent)) / 2. + ascent;
                    let start = match pen.aligned {
                        Some(_) => {
                            let left = line.glyphs.iter().fold(f32::INFINITY, |x, g| x.min(g.x));
                            pen.start_of_line(line.w) - if left.is_finite() { left } else { 0. }
                        }
                        None => 0.,
                    };
                    for run in line.glyphs.chunk_by(|a, b| a.metadata == b.metadata) {
                        for glyph in run {
                            let face = Face::of(glyph, pen.scale);
                            let position = [
                                start + glyph.x + glyph.font_size * glyph.x_offset,
                                baseline + glyph.y - glyph.font_size * glyph.y_offset,
                            ];
                            self.images
                                .draw(&mut self.fonts, face, glyph.glyph_id, position, pen);
                        }
                        let left = run.iter().fold(f32::INFINITY, |x, g| x.min(g.x));
                        let right = run.iter().fold(left, |x, g| x.max(g.x + g.w));
                        parts.push(TextPart {
                            span: run[0].metadata,
                            rect: [start + left, size[1], right - left, style.line_height],
                            baseline,
                            glyphs: pen.out.len() - first,
                        });
                    }
                }
                size[1] += style.line_height;
            }
        }
        size
    }
    /// Where the first line of a text stands.
    pub(super) fn first_baseline(&mut self, rich: &RichText<'_>) -> f32 {
        let RichText { style, fit, .. } = rich;
        if self.fonts.is_empty() {
            return style.line_height;
        }
        let width = match fit {
            Fit::Wrap(width) | Fit::Lines { width, .. } => Some(*width),
            _ => None,
        };
        let first = shaped::paragraphs(rich.text).next().unwrap_or_default();
        let (text, spans) = match (first, rich.spans) {
            // Any letter tells what the font has.
            ("", _) => ("x", &[][..]),
            (first, []) => (first, &[][..]),
            (_, spans) => (rich.text, spans),
        };
        let key = self.shape_rich(text, spans, style, false);
        let Some(line) = self.rich[&key].lines.first() else {
            return style.line_height;
        };
        let (scratch, laid) = (&mut self.scratch, &mut self.laid);
        shaped::lay_out(line, scratch, laid, style, width, Ellipsize::None);
        let [ascent, descent] =
            (self.laid.first()).map_or([0.; 2], |line| [line.max_ascent, line.max_descent]);
        (style.line_height - (ascent + descent)) / 2. + ascent
    }
    /// Appends the lines of a paragraph, which is at `range` in the text, without the carets at
    /// their ends.
    pub(super) fn rich_carets(
        &mut self,
        paragraph: &str,
        rich: &RichText<'_>,
        range: Range<usize>,
        limit: f32,
        out: &mut Vec<CaretLine>,
    ) {
        let start = out.len();
        if !paragraph.is_empty() {
            // Other line breaks are longer than the space that is shown for them.
            let end = |span: &Span| {
                let before = &rich.text[range.start..span.end().clamp(range.start, range.end)];
                let shown = before.chars().map(|c| blank_line_break(c).len_utf8());
                span.with_end(shown.sum())
            };
            let spans: Vec<Span> = rich.spans.iter().map(end).collect();
            let key = self.shape_rich(paragraph, &spans, &rich.style, false);
            if let Some(line) = self.rich[&key].lines.first() {
                let width = limit.is_finite().then_some(limit);
                let (scratch, laid) = (&mut self.scratch, &mut self.laid);
                shaped::lay_out(line, scratch, laid, &rich.style, width, Ellipsize::None);
                shaped::push_carets(laid, paragraph, out);
            }
        }
        if out.len() == start {
            out.push(CaretLine {
                range: 0..paragraph.len(),
                carets: Vec::new(),
            });
        }
    }
    /// What a text that is too wide shows. Its ellipsis belongs to the last visible span.
    fn cut_rich(
        &mut self,
        text: &str,
        spans: &[Span],
        style: &FontStyle,
        width: f32,
    ) -> Option<(String, Vec<Span>)> {
        let key = self.shape_rich(text, spans, style, false);
        let line = self.rich[&key].lines.first()?;
        let laid = &mut self.laid;
        shaped::lay_out(line, &mut self.scratch, laid, style, None, Ellipsize::None);
        let glyphs = self.laid.iter().flat_map(|line| &line.glyphs);
        let mut glyphs: Vec<_> = glyphs.map(|g| (g.start, g.w)).collect();
        if glyphs.iter().map(|g| g.1).sum::<f32>() <= width {
            return None;
        }
        let mut ellipsis = self.natural_width("…", style);
        for span in spans {
            if span.font() != 0 {
                ellipsis = ellipsis.max(self.natural_width("…", &span.style_in(style)));
            }
        }
        let room = width - ellipsis;
        if room < 0. {
            return Some(Default::default());
        }
        // In the order of the text, also if parts of it go from right to left.
        glyphs.sort_by_key(|g| g.0);
        let mut used = 0.;
        let cut = glyphs.iter().find(|g| {
            used += g.1;
            used > room
        });
        let cut = cut.map_or(text.len(), |g| g.0);
        let mut shown: Vec<Span> = Vec::new();
        let end = cut + '…'.len_utf8();
        for span in spans {
            if span.end() >= cut {
                shown.push(span.with_end(end));
                break;
            }
            shown.push(*span);
        }
        Some(([&text[..cut], "…"].concat(), shown))
    }
}
