//! A line of text on a canvas that knows where its characters are.
use crate::{
    canvas::TextStyle,
    lines::bars_of_line,
    rich::{Span, simplify},
    scene::{Color, Instance, Kind},
    style::Align,
    text::{CaretLine, Fit, FontStyle, Glyph, RichText, TextEngine, TextPart},
    words::Out,
};
use std::{fmt, ops::Range, rc::Rc};

/// A text of one line, laid out by [`Canvas::lay_out`](crate::Canvas::lay_out). It tells where its
/// characters are, for a caret, a selection and the pointer.
///
/// All places are in logical pixels from the left top of the line, and all positions are bytes of
/// its text. A clone is the same line and costs nothing. The places are those of the fonts and the
/// style that it was made with.
///
/// A canvas with many lines keeps the lines of its last run, and lays out only those whose text or
/// style changed. That is the largest saving while the user scrolls. The line stays right with
/// another theme and on another screen. After [`Cx::add_font`](crate::Cx::add_font), lay it out again.
#[derive(Clone)]
pub struct TextLine(Rc<Line>);
#[derive(Clone)]
struct Line {
    text: Box<str>,
    document: Option<Box<str>>,
    spans: Box<[Span]>,
    style: TextStyle,
    size: [f32; 2],
    carets: CaretLine,
}
impl fmt::Debug for TextLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TextLine").field(&self.0.text).finish()
    }
}
impl PartialEq for TextLine {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (&*self.0, &*other.0);
        Rc::ptr_eq(&self.0, &other.0)
            || a.text == b.text
                && a.document == b.document
                && a.spans == b.spans
                && a.style == b.style
                && a.size == b.size
                && a.carets == b.carets
    }
}
impl TextLine {
    /// Lays out a line outside a canvas, using the supplied engine. Load the same fonts and
    /// families as the window that will draw it. In a canvas use [`Canvas::lay_out`](crate::Canvas::lay_out)
    /// to share the window's fonts and caches.
    ///
    /// ```
    /// use rxui_core::{TextLine, TextStyle, render::text::FixedText, theme};
    /// let mut engine = FixedText::default();
    /// let style = TextStyle::new(10., theme::TEXT);
    /// let line = TextLine::lay_out(&mut engine, style, |out| out.push("abc"));
    /// assert_eq!(line.width(), 15.);
    /// assert_eq!(line.x(2), 10.);
    /// ```
    pub fn lay_out(
        engine: &mut dyn TextEngine,
        style: TextStyle,
        text: impl FnOnce(&mut Out) -> fmt::Result,
    ) -> Self {
        let mut out = Out::default();
        if text(&mut out).is_err() {
            log::warn!("writing a line of text reported an error");
        }
        let (text, spans) = (out.as_str(), &out.spans[..]);
        let rich = RichText {
            text,
            spans,
            style: style.line_font(1., spans),
            fit: Fit::Line,
            share: None,
        };
        let mut lines = Vec::new();
        let (simple, font, _) = simplify(text, spans, rich.style);
        let size = if simple.is_empty() {
            engine.caret_lines(text, &font, Fit::Line, 0., &mut lines);
            engine.measure(text, &font, Fit::Line)
        } else {
            engine.rich_caret_lines(&rich, &mut lines);
            engine.measure_rich(&rich)
        };
        Self(Rc::new(Line {
            text: text.into(),
            document: None,
            spans: spans.into(),
            style,
            size,
            carets: lines.into_iter().next().unwrap_or_default(),
        }))
    }
    /// Marks ranges of the displayed text as inlay hints. They still draw and take up
    /// space, but text input, accessibility, and the positions returned by this line
    /// use bytes of the document without the hints. A caret at a hint follows it.
    ///
    /// Ranges must be ordered, disjoint, nonempty, and start and end at caret
    /// boundaries. Returns `None` for invalid ranges or a line already marked.
    pub fn with_inlays(mut self, ranges: &[Range<usize>]) -> Option<Self> {
        if self.0.document.is_some() {
            return None;
        }
        if ranges.is_empty() {
            return Some(self);
        }
        let line = Rc::make_mut(&mut self.0);
        let mut text = String::with_capacity(line.text.len());
        let mut previous = 0;
        for range in ranges {
            if range.is_empty() || range.start < previous || range.end > line.text.len() {
                return None;
            }
            for edge in [range.start, range.end] {
                line.carets
                    .carets
                    .binary_search_by_key(&edge, |c| c.at)
                    .ok()?;
            }
            text.push_str(line.text.get(previous..range.start)?);
            previous = range.end;
        }
        text.push_str(line.text.get(previous..)?);
        let mut next = ranges.iter().peekable();
        let mut removed = 0;
        line.carets.carets.retain_mut(|caret| {
            while let Some(range) = next.next_if(|r| r.end <= caret.at) {
                removed += range.len();
            }
            if next.peek().is_some_and(|r| r.contains(&caret.at)) {
                return false;
            }
            caret.at -= removed;
            true
        });
        line.carets.range = 0..text.len();
        line.document = Some(text.into_boxed_str());
        Some(self)
    }
    /// The text, without styles or inlay hints.
    pub fn text(&self) -> &str {
        self.0.document.as_deref().unwrap_or(&self.0.text)
    }
    pub(crate) fn has_glyphs(&self) -> bool {
        !self.0.text.is_empty()
    }
    /// How wide the text is.
    pub fn width(&self) -> f32 {
        self.0.size[0]
    }
    /// The line height uses the largest of the base and span sizes, times 1.25, rounded up.
    pub fn height(&self) -> f32 {
        self.0.size[1]
    }
    /// Where a caret before the character at a byte is. A byte inside of a character has the
    /// place of that character, and one after the text has that of the end.
    pub fn x(&self, at: usize) -> f32 {
        let carets = &self.0.carets.carets;
        let after = carets.partition_point(|c| c.at <= at);
        carets.get(after.max(1) - 1).map_or(0., |c| c.x)
    }
    /// The position of a caret that is closest to a place from the left. It is never inside of a
    /// character.
    pub fn position(&self, x: f32) -> usize {
        let carets = &self.0.carets.carets;
        let away = |c: &&crate::text::Caret| (c.x - x).abs();
        let closest = carets.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
        closest.map_or(0, |c| c.at)
    }
    /// Left and right of the boxes behind a part of the text. Text in both directions can have
    /// several.
    pub fn bars(&self, range: Range<usize>) -> Vec<[f32; 2]> {
        let mut all = Vec::new();
        bars_of_line(&self.0.carets, &range, 0., |from, to| all.push([from, to]));
        all
    }
    /// Forgets which part of the text is at its point.
    pub(crate) fn align_to_start(&mut self) {
        if self.0.style.align != [Align::Start; 2] {
            Rc::make_mut(&mut self.0).style.align = [Align::Start; 2];
        }
    }
    /// Where each character starts in the text and on the screen, and the end.
    #[cfg(feature = "accessibility")]
    pub(crate) fn carets(&self) -> &[crate::text::Caret] {
        &self.0.carets.carets
    }
    pub(crate) fn baseline(&self, engine: &mut dyn TextEngine) -> f32 {
        let line = &self.0;
        engine.baseline(&RichText {
            text: &line.text,
            spans: &line.spans,
            style: line.style.line_font(1., &line.spans),
            fit: Fit::Line,
            share: None,
        })
    }
    /// Appends what the line shows. `at` is the point of its style.
    #[expect(clippy::too_many_arguments, reason = "the locals of one caller")]
    pub(crate) fn write(
        &self,
        engine: &mut dyn TextEngine,
        at: [f32; 2],
        scale: f32,
        raster: f32,
        space: u32,
        glyphs: &mut Vec<Glyph>,
        parts: &mut Vec<TextPart>,
        out: &mut Vec<Instance>,
    ) {
        let line = &*self.0;
        let (spans, font, color) = simplify(
            &line.text,
            &line.spans,
            line.style.line_font(scale, &line.spans),
        );
        let own = if color == Color::NONE {
            line.style.color
        } else {
            color
        };
        let snap = |v: f32| match raster > 0. {
            true => (v * raster).round() / raster,
            false => v,
        };
        let place = |size: [f32; 2]| {
            [0, 1].map(|a| snap(at[a] - size[a] * Align::share(line.style.align[a].code())))
        };
        glyphs.clear();
        parts.clear();
        let glyph = |[x, y]: [f32; 2], color, g: &Glyph| Instance {
            rect: [x + g.rect[0], y + g.rect[1], g.rect[2], g.rect[3]],
            shape: g.texels,
            color,
            space_kind: Instance::pack(space, g.kind),
            ..Instance::default()
        };
        if spans.is_empty() {
            let at = place(engine.glyphs(&line.text, &font, Fit::Line, raster, glyphs));
            out.extend(glyphs.iter().map(|g| glyph(at, own, g)));
            return;
        }
        let rich = RichText {
            text: &line.text,
            spans,
            style: font,
            fit: Fit::Line,
            share: None,
        };
        let at = place(engine.rich_glyphs(&rich, raster, glyphs, parts));
        let mut start = 0;
        for part in &*parts {
            let span = spans.get(part.span).copied().unwrap_or_default();
            let color = match span.color() {
                Color::NONE => own,
                color => color,
            };
            let size = font.size * span.font_scale();
            let thick = if raster > 0. {
                (size * raster / 14.).round().max(1.) / raster
            } else {
                1.
            };
            let stroke = |y: f32| {
                let [left, right] = [part.rect[0], part.rect[0] + part.rect[2]];
                let [left, right] = [left, right].map(|x| snap(at[0] + x));
                Instance {
                    rect: [left, snap(at[1] + part.baseline + y), right - left, thick],
                    color,
                    space_kind: Instance::pack(space, Kind::Box),
                    ..Instance::default()
                }
            };
            if span.is_underlined() {
                out.push(stroke(size * 0.1));
            }
            let own = &glyphs[start..part.glyphs];
            start = part.glyphs;
            out.extend(own.iter().map(|g| glyph(at, color, g)));
            if span.is_struck() {
                out.push(stroke(-size * 0.28));
            }
        }
    }
}
impl TextStyle {
    fn line_font(&self, scale: f32, spans: &[Span]) -> FontStyle {
        let mut font = self.font(scale);
        let largest = spans.iter().map(Span::font_scale).fold(1., f32::max);
        font.line_height = (font.size * largest * 1.25).ceil();
        font
    }
    /// What the engine needs of the style, with larger letters.
    pub(crate) fn font(&self, scale: f32) -> FontStyle {
        let size = self.size * scale;
        FontStyle {
            size,
            line_height: (size * 1.25).ceil(),
            weight: self.weight,
            tabular: self.tabular,
            family: self.family,
            italic: self.italic,
        }
    }
}

/// A line of a canvas that belongs to the document of an element with
/// [`Element::on_text`](crate::Element::on_text).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DocumentLine {
    pub line: TextLine,
    /// The byte of the document that its text starts with.
    pub start: usize,
    /// Left top, in the units of the canvas.
    pub at: [f32; 2],
    pub scale: f32,
}
impl DocumentLine {
    pub fn end(&self) -> usize {
        self.start + self.line.text().len()
    }
    /// Left, top, width and height of a part of the document in this line. The width is that of
    /// the whole part, also if directions mix.
    pub fn rect(&self, range: &Range<usize>) -> [f32; 4] {
        let inside = |at: usize| at.clamp(self.start, self.end()) - self.start;
        let own = inside(range.start)..inside(range.end);
        let x = self.line.x(own.start);
        let bars = self.line.bars(own);
        let left = bars.iter().map(|bar| bar[0]).reduce(f32::min).unwrap_or(x);
        let right = bars.iter().map(|bar| bar[1]).reduce(f32::max).unwrap_or(x);
        let [x, y] = self.at;
        [
            x + left * self.scale,
            y,
            (right - left) * self.scale,
            self.line.height() * self.scale,
        ]
    }
    fn position(&self, x: f32) -> usize {
        self.start + self.line.position((x - self.at[0]) / self.scale)
    }
}
/// The line that shows a position. Where one line ends and the next begins, it is the next one.
pub(crate) fn line_with(lines: &[DocumentLine], at: usize) -> Option<&DocumentLine> {
    let mut holds = lines.iter().filter(|l| (l.start..=l.end()).contains(&at));
    let first = holds.next()?;
    Some(holds.find(|l| l.start == at).unwrap_or(first))
}
/// The position in the document that is closest to a point of the canvas.
pub(crate) fn position_at(lines: &[DocumentLine], [x, y]: [f32; 2]) -> Option<usize> {
    let away = |l: &&DocumentLine| {
        let bottom = l.at[1] + l.line.height() * l.scale;
        (l.at[1] - y).max(y - bottom).max(0.)
    };
    let closest = lines.iter().min_by(|a, b| away(a).total_cmp(&away(b)))?;
    Some(closest.position(x))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render::text::FixedText, theme};

    #[test]
    fn scaled_spans_have_matching_test_carets_and_widths() {
        let mut engine = FixedText::default();
        let line = TextLine::lay_out(&mut engine, TextStyle::new(12., theme::TEXT), |out| {
            out.push("a")?;
            out.font_scale(2.).push("字")?;
            out.push("b")
        });
        assert_eq!(line.x(4), 18.);
        assert_eq!(line.position(17.), 4);
        assert_eq!(line.width(), 24.);
        assert_eq!(line.height(), 30.);
    }
    #[test]
    fn inlays_keep_display_positions_and_leave_the_source_intact() {
        let mut engine = FixedText::default();
        let visual = TextLine::lay_out(&mut engine, TextStyle::new(12., theme::TEXT), |o| {
            o.push("a字12b!")
        });
        let line = visual.clone().with_inlays(&[1..4, 4..6, 7..8]).unwrap();
        assert_eq!(line.text(), "ab");
        assert_eq!(line.x(1), visual.x(6));
        assert_eq!(line.position(visual.x(6)), 1);
        assert_eq!(line.x(2), visual.x(8));
        assert_eq!(line.width(), visual.width());
        assert!(visual.clone().with_inlays(&[1..2, 4..6]).is_none());
        assert!(visual.clone().with_inlays(&[4..6, 5..7]).is_none());
        assert!(visual.clone().with_inlays(&[1..4, 7..10]).is_none());
        let only_hint = visual.with_inlays(&[0..4, 4..8]).unwrap();
        assert_eq!(only_hint.text(), "");
        assert!(only_hint.has_glyphs());
        assert_eq!(only_hint.position(90.), 0);
    }
}
