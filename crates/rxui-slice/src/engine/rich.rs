//! Text with several styles. cosmic-text shapes it with a style for each part.
use super::{
    Engine, blank_line_break, cosmic,
    fonts::Set,
    images::{Face, Pen},
    shaped,
};
use crate::text::{CaretLine, Fit, FontFamily, RichText, Span, TextPart, TextStyle};
use rustc_hash::FxBuildHasher;
use std::{borrow::Cow, hash::BuildHasher, ops::Range};

/// Texts to keep. When there are more, all go.
const MAX_TEXTS: usize = 512;
/// The weight of bold letters in a text that is lighter.
const BOLD: u16 = 700;

#[derive(Debug)]
pub(super) struct Shaped {
    text: Box<str>,
    /// Where each part ends, and what changes its glyphs.
    spans: Box<[(usize, u32)]>,
    request: super::Request,
    lines: Vec<cosmic::ShapeLine>,
}

/// The style of the letters of a span.
fn style_of(style: &TextStyle, span: &Span) -> TextStyle {
    TextStyle {
        weight: match span.is_bold() {
            true => style.weight.max(BOLD),
            false => style.weight,
        },
        family: match span.is_monospace() {
            true => FontFamily::MONOSPACE,
            false => style.family,
        },
        italic: style.italic || span.is_italic(),
        ..*style
    }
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
    fn shape_rich(&mut self, text: &str, spans: &[Span], style: &TextStyle) -> u64 {
        let request = super::request(style);
        let fonts: Box<[(usize, u32)]> = spans.iter().map(|s| (s.end(), s.font())).collect();
        let key = FxBuildHasher.hash_one((text, &fonts, request));
        if let Some(known) = self.rich.get(&key)
            && *known.text == *text
            && known.spans == fonts
            && known.request == request
        {
            return key;
        }
        if self.rich.len() >= MAX_TEXTS {
            self.rich.clear();
        }
        let mut lines = Vec::new();
        for line in shaped::paragraphs(text).filter(|line| !line.is_empty()) {
            // Paragraphs are parts of the text.
            let first = line.as_ptr() as usize - text.as_ptr() as usize;
            let last = first + line.len();
            let mut list = cosmic::AttrsList::new(&self.fonts.attrs(style).metadata(spans.len()));
            let mut faces = Vec::with_capacity(spans.len() + 1);
            let mut start = 0;
            for (n, span) in spans.iter().enumerate() {
                let range = start.max(first)..span.end().min(last);
                start = span.end();
                let style = style_of(style, span);
                // The face only matters if the paragraph has a part of the span.
                faces.push(match range.is_empty() {
                    true => (Set::Few, None),
                    false => self.fonts.face(&style),
                });
                if !range.is_empty() {
                    let attrs = self.fonts.attrs(&style).metadata(n);
                    list.add_span(range.start - first..range.end - first, &attrs);
                }
            }
            faces.push(match start < last {
                true => self.fonts.face(style),
                false => (Set::Few, None),
            });
            lines.push(self.fonts.shape(line, &list, &faces));
        }
        self.rich.insert(
            key,
            Shaped {
                text: text.into(),
                spans: fonts,
                request,
                lines,
            },
        );
        key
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
            Fit::Wrap(_) => (rich.text.into(), rich.spans.into()),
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
            Fit::Wrap(width) => Some(*width),
            _ => None,
        };
        let key = self.shape_rich(&text, &spans, style);
        let mut lines = self.rich[&key].lines.iter();
        let first = pen.as_ref().map_or(0, |(pen, _)| pen.out.len());
        let mut size = [0f32; 2];
        for text in shaped::paragraphs(&text) {
            if text.is_empty() {
                size[1] += style.line_height;
                continue;
            }
            let Some(line) = lines.next() else { break };
            shaped::lay_out(line, &mut self.scratch, &mut self.laid, text, style, width);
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
            let key = self.shape_rich(paragraph, &spans, &rich.style);
            if let Some(line) = self.rich[&key].lines.first() {
                let width = limit.is_finite().then_some(limit);
                let (scratch, laid) = (&mut self.scratch, &mut self.laid);
                shaped::lay_out(line, scratch, laid, paragraph, &rich.style, width);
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
        style: &TextStyle,
        width: f32,
    ) -> Option<(String, Vec<Span>)> {
        let key = self.shape_rich(text, spans, style);
        let line = self.rich[&key].lines.first()?;
        shaped::lay_out(line, &mut self.scratch, &mut self.laid, text, style, None);
        let glyphs = self.laid.iter().flat_map(|line| &line.glyphs);
        let mut glyphs: Vec<_> = glyphs.map(|g| (g.start, g.w)).collect();
        if glyphs.iter().map(|g| g.1).sum::<f32>() <= width {
            return None;
        }
        let weight = match spans.iter().any(Span::is_bold) {
            true => style.weight.max(BOLD),
            false => style.weight,
        };
        let room = width - self.natural_width("…", &TextStyle { weight, ..*style });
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
