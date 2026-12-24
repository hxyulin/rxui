//! Shortens text that does not fit and maps offsets between the shown and the
//! source text.
//!
//! The backend's own ellipsizing (cosmic-text 0.19 `Ellipsize`) is not used because
//! its results differ from what RXUI promises:
//! - Limits apply to each paragraph, so text cut at a line break shows no ellipsis
//!   and a line limit does not bound the whole text.
//! - Cutting the start can separate a combining mark from its base character.
//! - The last wrapped line of a limit starts with the space it wrapped at.
//! - The ellipsis takes the first span's size and color, wherever it appears, and
//!   its bidi level follows the neighboring run instead of the paragraph.
//! - Below the ellipsis width, start and end cuts overflow; middle cuts can also
//!   overflow above it.
use super::{FamilyMap, TextResource, text_width};
use crate::{ResolvedSpan, TextOverflow, TextRequest, TextWidth, UiError};
use rxui_draw::{TextSystem, TextWrap};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

const BREAKS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

/// Hidden source range `head..tail` and the length of the ellipsis replacing it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cut {
    head: usize,
    tail: usize,
    gap: usize,
}
impl Cut {
    /// Shown part of a source range, possibly empty. The ellipsis belongs to ranges
    /// that cover everything it hides.
    pub fn shown(&self, range: Range<usize>) -> Range<usize> {
        let map = |offset: usize, hidden: usize| {
            if offset <= self.head {
                offset
            } else if offset >= self.tail {
                offset - self.tail + self.head + self.gap
            } else {
                hidden
            }
        };
        let start = map(range.start, self.head + self.gap);
        start..map(range.end, self.head).max(start)
    }
    /// Source offset of a shown offset.
    pub fn source(&self, offset: usize) -> usize {
        if offset < self.head + self.gap {
            offset.min(self.head)
        } else {
            offset - self.head - self.gap + self.tail
        }
    }
}
/// Text to lay out instead of the request's.
pub(super) struct Shown {
    text: String,
    spans: Vec<ResolvedSpan>,
    pub cut: Cut,
}
impl Shown {
    fn new(request: TextRequest<'_>, hidden: Range<usize>, ellipsis: &str) -> Self {
        let cut = Cut {
            head: hidden.start,
            tail: hidden.end,
            gap: ellipsis.len(),
        };
        let spans = request.spans.iter().filter_map(|span| {
            let range = cut.shown(span.range.clone());
            (!range.is_empty()).then(|| ResolvedSpan {
                range,
                ..span.clone()
            })
        });
        Self {
            spans: spans.collect(),
            text: [
                &request.text[..hidden.start],
                ellipsis,
                &request.text[hidden.end..],
            ]
            .concat(),
            cut,
        }
    }
    pub fn request<'a>(&'a self, request: TextRequest<'a>) -> TextRequest<'a> {
        TextRequest {
            text: &self.text,
            spans: &self.spans,
            ..request
        }
    }
}
/// Places where a text can be cut.
struct Source {
    /// Possible ends of the text before the ellipsis, ascending.
    heads: Vec<usize>,
    /// Possible starts of the text after the ellipsis, descending.
    tails: Vec<usize>,
    /// Largest number of graphemes to show.
    count: usize,
    /// Paragraph the ellipsis is in.
    paragraph: Range<usize>,
    /// Estimated width per grapheme, unless a number of lines is the limit.
    advance: Option<f32>,
}
/// Grapheme boundaries of `text[range]` as offsets in `text`, including both ends.
fn boundaries(text: &str, range: Range<usize>) -> Vec<usize> {
    text[range.clone()]
        .grapheme_indices(true)
        .map(|(i, _)| range.start + i)
        .chain([range.end])
        .collect()
}
impl TextResource {
    /// Shortened text for the request's overflow policy, or `None` when the source
    /// is shown as it is. Measurement and painting make the same choice.
    pub(super) fn shorten(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
    ) -> Result<Option<Shown>, UiError> {
        if request.single_line || request.style.overflow == TextOverflow::Wrap {
            return Ok(None);
        }
        let text = request.text;
        let Some(source) = self.source(fonts, families, request)? else {
            return Ok(None);
        };
        let hidden = |shown: usize| {
            // Alternate between both ends until one runs out.
            let tail = (shown / 2)
                .min(source.tails.len() - 1)
                .max((shown + 1).saturating_sub(source.heads.len()));
            source.heads[shown - tail]..source.tails[tail]
        };
        // The longest shown text that fits, by number of graphemes.
        // Each attempt shapes the text, so start from an estimate and correct it by
        // the measured excess. Bisecting bounds the attempts for uneven text.
        let (mut low, mut high) = (0, source.count + 1);
        let mut estimate = source.advance.map(|advance| {
            let width = text_width(request.width).unwrap_or(f32::INFINITY);
            (width - request.font_size) / advance
        });
        let mut attempts = 0;
        while low < high {
            let at = match estimate {
                Some(estimate) if attempts < 4 => (estimate as usize).clamp(low, high - 1),
                _ => low + (high - low) / 2,
            };
            attempts += 1;
            let shown = Shown::new(request, hidden(at), "…");
            let excess = self.excess(fonts, families, shown.request(request))?;
            estimate = source.advance.map(|advance| at as f32 - excess / advance);
            if excess <= 0. {
                low = at + 1;
            } else {
                high = at;
            }
        }
        let Some(count) = low.checked_sub(1) else {
            // Not even the ellipsis fits.
            return Ok(Some(Shown::new(request, 0..text.len(), "")));
        };
        let shown = Shown::new(request, hidden(count), "…");
        if text.is_ascii() {
            return Ok(Some(shown));
        }
        // Hiding the first strong character can turn the paragraph around. A
        // zero-width direction mark keeps the source's direction.
        let paragraph = TextRequest {
            text: &text[source.paragraph],
            spans: &[],
            ..request
        };
        let rtl = self.rtl(fonts, families, paragraph)?;
        if self.rtl(fonts, families, shown.request(request))? == rtl {
            return Ok(Some(shown));
        }
        let ellipsis = if rtl { "\u{200f}…" } else { "\u{200e}…" };
        Ok(Some(Shown::new(request, hidden(count), ellipsis)))
    }
    /// Where the text can be cut, or `None` when all of it fits.
    fn source(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
    ) -> Result<Option<Source>, UiError> {
        let text = request.text;
        let overflow = request.style.overflow;
        if let TextOverflow::Lines(limit) = overflow {
            return self.last_line(fonts, families, request, limit.max(1).into());
        }
        let first = text.find(BREAKS).unwrap_or(text.len());
        let whole = first == text.len();
        let mut advance = request.font_size / 2.;
        if whole {
            let excess = self.excess(fonts, families, request)?;
            if excess <= 0. {
                return Ok(None);
            }
            let width = excess + text_width(request.width).unwrap_or(0.);
            advance = width / text.graphemes(true).count() as f32;
        }
        let last = text.rfind(BREAKS).map_or(0, |at| {
            at + text[at..].chars().next().map_or(0, char::len_utf8)
        });
        let (head, tail) = match overflow {
            TextOverflow::EllipsisStart => (0..0, last..text.len()),
            TextOverflow::EllipsisMiddle => (0..first, last..text.len()),
            _ => (0..first, text.len()..text.len()),
        };
        let paragraph = if overflow == TextOverflow::EllipsisStart {
            tail.clone()
        } else {
            head.clone()
        };
        let heads = boundaries(text, head);
        let mut tails = boundaries(text, tail);
        tails.reverse();
        let mut count = heads.len() + tails.len() - 2;
        if whole {
            // Both ends come from the same line.
            count = count.min(heads.len().max(tails.len()) - 1);
        }
        Ok(Some(Source {
            heads,
            tails,
            count,
            paragraph,
            advance: Some(advance),
        }))
    }
    /// Cuts in the last of `limit` wrapped lines, or `None` when there are no more
    /// lines than that.
    fn last_line(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
        limit: usize,
    ) -> Result<Option<Source>, UiError> {
        // Every line ending has at most two characters, so this prefix has more
        // than `limit` lines; later paragraphs need no shaping.
        let text = request.text;
        let mut breaks = text.match_indices(['\n', '\r']);
        let end = breaks.nth(2 * limit + 1).map_or(text.len(), |(at, _)| at);
        let prefix = TextRequest {
            text: &text[..end],
            ..request
        };
        self.configure(prefix, families, 0)?;
        self.buffer.set_width(text_width(request.width))?;
        let layout = self.buffer.layout(fonts)?;
        let lines = layout.lines();
        if lines.len() <= limit {
            return Ok(None);
        }
        let extent = |line| {
            let source = layout.visual_line_source(line);
            source.ok_or(UiError::InvalidGeometry)
        };
        let mut range = extent(limit - 1)?;
        // Part of the next line's first word can fit before the ellipsis.
        if lines[limit].paragraph_index == lines[limit - 1].paragraph_index {
            range.end = extent(limit)?.end;
        }
        let heads = boundaries(text, range);
        Ok(Some(Source {
            count: heads.len() - 1,
            heads,
            tails: vec![text.len()],
            paragraph: lines[limit - 1].source.clone(),
            advance: None,
        }))
    }
    /// The width of minimum-content requests with a line limit: the widest word, as
    /// for wrapped text, instead of the widest glyph.
    pub(super) fn minimum_width<'a>(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'a>,
    ) -> Result<TextRequest<'a>, UiError> {
        if request.single_line
            || request.width != TextWidth::MinContent
            || !matches!(request.style.overflow, TextOverflow::Lines(_))
        {
            return Ok(request);
        }
        self.configure(request, families, 0)?;
        self.buffer.set_wrap(TextWrap::Word);
        let width = self.buffer.measure(fonts, Some(0.))?[0];
        Ok(TextRequest {
            width: TextWidth::Available(width),
            ..request
        })
    }
    /// How far the text exceeds its width or its line limit. It fits at zero or less.
    fn excess(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
    ) -> Result<f32, UiError> {
        self.configure(request, families, 0)?;
        let width = text_width(request.width);
        if let TextOverflow::Lines(limit) = request.style.overflow {
            // As when wrapping, only an indivisible cluster can exceed the width.
            self.buffer.set_width(width)?;
            let lines = self.buffer.layout(fonts)?.total_line_count();
            return Ok(lines as f32 - f32::from(limit.max(1)));
        }
        Ok(self.buffer.measure(fonts, None)?[0] - width.unwrap_or(f32::INFINITY))
    }
    /// Direction of the text's last line.
    fn rtl(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
    ) -> Result<bool, UiError> {
        self.configure(request, families, 0)?;
        self.buffer.set_width(text_width(request.width))?;
        let layout = self.buffer.layout(fonts)?;
        Ok(layout.lines().last().is_some_and(|line| line.rtl))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TextStyle;
    use rxui_draw::TextLayout;
    use std::sync::Arc;

    // Beh, reh, alef: joining Arabic letters covered by the fixture.
    const ARABIC: &str = "\u{628}\u{631}\u{627}\u{628}\u{631}\u{627}";

    struct Text {
        fonts: TextSystem,
        resource: TextResource,
    }
    impl Text {
        fn new() -> Self {
            let mut fonts = TextSystem::new();
            for font in [
                include_bytes!("../tests/fonts/SourceSans3-Regular.otf").as_slice(),
                include_bytes!("../../rxui-draw/tests/fonts/NotoSansArabic.ttf"),
                include_bytes!("../../rxui-draw/tests/fonts/TestColor.ttf"),
            ] {
                fonts.load_font(font).unwrap();
            }
            Self {
                fonts,
                resource: TextResource::default(),
            }
        }
        /// Lays out and checks that measurement agrees.
        fn layout(
            &mut self,
            text: &str,
            spans: &[ResolvedSpan],
            style: &TextStyle,
            width: f32,
        ) -> (Arc<TextLayout>, Option<Cut>) {
            let request = TextRequest {
                text,
                font_size: 16.,
                width: TextWidth::Available(width),
                single_line: false,
                style,
                spans,
                revision: 1,
            };
            let families = FamilyMap::default();
            let size = self
                .resource
                .measure(&mut self.fonts, &families, request)
                .unwrap();
            let layout = self
                .resource
                .layout(&mut self.fonts, &families, request)
                .unwrap();
            assert_eq!(size, layout.size(), "{text:?} at {width}");
            assert!(layout.missing_glyphs().is_empty(), "{:?}", layout.text());
            (layout, self.resource.cut)
        }
        fn shown(&mut self, text: &str, overflow: TextOverflow, width: f32) -> String {
            let (layout, _) = self.layout(text, &[], &style(overflow), width);
            layout.text().to_owned()
        }
    }
    fn style(overflow: TextOverflow) -> TextStyle {
        TextStyle {
            overflow,
            ..Default::default()
        }
    }
    fn colored(range: Range<usize>, font_size: Option<f32>) -> ResolvedSpan {
        ResolvedSpan {
            font_size,
            color: Some([1., 0., 0., 1.]),
            ..crate::typography::SpanStyle::default().resolve(range, &crate::Theme::dark())
        }
    }
    fn ellipsis(layout: &TextLayout) -> &rxui_draw::TextGlyph {
        let at = layout.text().find('…').unwrap();
        let mut glyphs = layout.glyphs().iter();
        glyphs.find(|g| g.cluster.contains(&at)).unwrap()
    }

    #[test]
    fn a_cut_at_any_line_break_shows_an_ellipsis() {
        let mut text = Text::new();
        for ending in ["\n", "\r", "\r\n", "\u{2028}", "\u{2029}"] {
            let source = format!("first{ending}second");
            assert_eq!(text.shown(&source, TextOverflow::Ellipsis, 300.), "first…");
            assert_eq!(
                text.shown(&source, TextOverflow::EllipsisStart, 300.),
                "…second"
            );
            assert_eq!(
                text.shown(&source, TextOverflow::EllipsisMiddle, 300.),
                "first…second"
            );
        }
        assert_eq!(
            text.shown("one\ntwo\nthree", TextOverflow::EllipsisMiddle, 300.),
            "one…three"
        );
    }
    #[test]
    fn single_line_text_is_cut_at_its_start_or_middle() {
        let mut text = Text::new();
        let path = "crates/rxui-draw/src/text/buffer.rs";
        assert_eq!(
            text.shown(path, TextOverflow::EllipsisStart, 100.),
            "…ext/buffer.rs"
        );
        assert_eq!(
            text.shown(path, TextOverflow::EllipsisMiddle, 120.),
            "crates/rx…uffer.rs"
        );
        for overflow in [TextOverflow::EllipsisStart, TextOverflow::EllipsisMiddle] {
            assert_eq!(text.shown(path, overflow, 400.), path);
            // Exactly one line's width is enough.
            let width = text.layout(path, &[], &style(overflow), 400.).0.size()[0];
            assert_eq!(text.shown(path, overflow, width), path);
            assert_ne!(text.shown(path, overflow, width - 0.1), path);
        }
    }
    #[test]
    fn the_search_shows_as_much_as_trying_every_length() {
        let mut text = Text::new();
        for source in [
            "WWWWWWWWiiiiiiiiiiiiiiii",
            "iiiiiiiiWWWWWWWW",
            "12.5 rad/s",
            "",
        ] {
            let ends = (0..=source.len()).rev();
            let candidates: Vec<_> = ends.map(|end| format!("{}…", &source[..end])).collect();
            let wrap = style(TextOverflow::Wrap);
            let widths: Vec<_> = candidates
                .iter()
                .map(|t| text.layout(t, &[], &wrap, 1000.).0.size()[0])
                .collect();
            let whole = text.layout(source, &[], &wrap, 1000.).0.size()[0];
            for width in 0..200 {
                let width = width as f32;
                let fits = widths.iter().position(|&w| w <= width);
                let expected = match fits {
                    _ if whole <= width => source,
                    Some(longest) => &candidates[longest],
                    None => "",
                };
                assert_eq!(
                    text.shown(source, TextOverflow::Ellipsis, width),
                    expected,
                    "{source:?} at {width}"
                );
            }
        }
    }
    #[test]
    fn line_limits_apply_to_the_whole_text_and_fill_the_last_line() {
        let mut text = Text::new();
        let words = "alpha beta gamma delta epsilon";
        let lines = TextOverflow::Lines;
        // "gamma" and "delta" wrap to the second and third line.
        assert_eq!(text.shown(words, lines(2), 80.), "alpha beta gamma d…");
        assert_eq!(
            text.shown("alpha beta gamma", lines(2), 75.),
            "alpha beta gamma"
        );
        assert_eq!(text.shown("one\ntwo\nthree", lines(2), 300.), "one\ntwo…");
        assert_eq!(text.shown("one\r\n\r\nthree", lines(2), 300.), "one\r\n…");
        assert_eq!(text.shown("one\ntwo", lines(2), 300.), "one\ntwo");
        assert_eq!(text.shown("one\n", lines(1), 300.), "one…");
        assert_eq!(
            text.shown(&"line\n".repeat(500), lines(3), 300.),
            "line\nline\nline…"
        );
        // A limit of one line cuts like the single-line policy.
        assert_eq!(
            text.shown(words, lines(1), 60.),
            text.shown(words, TextOverflow::Ellipsis, 60.)
        );
        let long = format!(
            "{words} {ARABIC} supercalifragilisticexpialidocious q\u{301}q\u{301}\n{words}"
        );
        for limit in 1..5 {
            for width in 1..60 {
                let width = width as f32 * 5.;
                let (layout, cut) = text.layout(&long, &[], &style(lines(limit)), width);
                assert!(
                    layout.lines().len() <= limit.into(),
                    "{limit} lines at {width}"
                );
                // As in wrapped text, a space before a right-to-left run can hang.
                assert!(
                    width < 20. || layout.size()[0] <= width + 4.,
                    "{limit} lines at {width}"
                );
                let Some(cut) = cut else {
                    let wrapped = text.layout(&long, &[], &style(lines(100)), width).0;
                    assert_eq!(wrapped.lines().len(), layout.lines().len());
                    continue;
                };
                assert!(boundaries(&long, 0..long.len()).contains(&cut.head));
                // One more grapheme would not fit.
                let next = long[cut.head..].graphemes(true).next().unwrap();
                if next != "\n" {
                    let more = format!("{}…", &long[..cut.head + next.len()]);
                    let wrapped = text.layout(&more, &[], &style(lines(100)), width).0;
                    assert!(
                        wrapped.lines().len() > limit.into(),
                        "{limit} lines at {width}"
                    );
                }
            }
        }
    }
    #[test]
    fn line_limits_measure_minimum_content_as_the_widest_word() {
        let mut text = Text::new();
        let mut measure = |overflow, width| {
            let request = TextRequest {
                text: "alpha gamma epsilon",
                font_size: 16.,
                width,
                single_line: false,
                style: &style(overflow),
                spans: &[],
                revision: 1,
            };
            let Text { fonts, resource } = &mut text;
            resource
                .measure(fonts, &FamilyMap::default(), request)
                .unwrap()
        };
        let wrapped = measure(TextOverflow::Wrap, TextWidth::MinContent);
        let limited = measure(TextOverflow::Lines(2), TextWidth::MinContent);
        assert!(
            (limited[0] - wrapped[0]).abs() < 15.,
            "{limited:?} {wrapped:?}"
        );
        assert!(limited[0] <= wrapped[0]);
        assert_eq!(limited[1] * 3., wrapped[1] * 2.);
        assert_eq!(
            measure(TextOverflow::Lines(1), TextWidth::MaxContent),
            measure(TextOverflow::Wrap, TextWidth::MaxContent)
        );
    }
    #[test]
    fn cuts_keep_grapheme_clusters_whole_and_never_exceed_the_width() {
        let mut text = Text::new();
        let family = "a\u{1f600}\u{200d}\u{1f600}\u{200d}\u{1f600}b\u{1f600}\u{200d}\u{1f600}";
        for source in ["q\u{301}q\u{301}q\u{301}q\u{301}", family, "office waffle"] {
            let edges = boundaries(source, 0..source.len());
            for width in 0..60 {
                let width = width as f32 * 2.;
                let (layout, cut) = text.layout(source, &[], &style(TextOverflow::Ellipsis), width);
                assert!(layout.size()[0] <= width);
                if let Some(cut) = cut {
                    assert!(edges.contains(&cut.head) && edges.contains(&cut.tail));
                    // Below the ellipsis width nothing is shown.
                    assert_eq!(layout.text().is_empty(), width < 15.);
                }
            }
        }
    }
    #[test]
    fn the_ellipsis_takes_a_span_only_when_it_covers_all_hidden_text() {
        let mut text = Text::new();
        let source = "red then plain text that is cut";
        let overflow = style(TextOverflow::Ellipsis);
        let first = [colored(0..3, Some(32.))];
        let (layout, _) = text.layout(source, &first, &overflow, 150.);
        assert_eq!(ellipsis(&layout).font_size, 16.);
        assert_eq!(ellipsis(&layout).color, None);
        let all = [colored(0..source.len(), None)];
        let (layout, _) = text.layout(source, &all, &overflow, 150.);
        assert_eq!(ellipsis(&layout).color, Some([1., 0., 0., 1.]));
        // A span that ends within the hidden text stops before the ellipsis.
        let part = [colored(4..source.len() - 1, None)];
        let (layout, _) = text.layout(source, &part, &overflow, 150.);
        assert_eq!(ellipsis(&layout).color, None);
    }
    #[test]
    fn the_ellipsis_and_alignment_follow_the_source_paragraph_direction() {
        let mut text = Text::new();
        let overflow = style(TextOverflow::Ellipsis);
        // Cut inside a right-to-left run of a left-to-right paragraph.
        let (layout, _) = text.layout(&format!("hello {ARABIC}{ARABIC}"), &[], &overflow, 75.);
        let dots = ellipsis(&layout).advance_origin[0];
        assert!(layout.glyphs().iter().all(|g| g.advance_origin[0] <= dots));
        // The first strong character is hidden, so a mark keeps the direction.
        let source = format!("123 456 789 {ARABIC}{ARABIC}");
        let (layout, _) = text.layout(&source, &[], &overflow, 60.);
        assert!(layout.text().ends_with("\u{200f}…"), "{:?}", layout.text());
        assert!(layout.lines()[0].rtl);
        let right = |l: &TextLayout| l.lines()[0].left + l.lines()[0].width;
        assert!((right(&layout) - 60.).abs() < 0.01);
        let at = layout.text().find('\u{200f}').unwrap();
        let mut glyphs = layout.glyphs().iter();
        assert!(glyphs.all(|g| g.cluster.start != at || g.advance == 0.));
        // Only right-to-left text is left of a left-to-right paragraph.
        let source = format!("hello world {ARABIC}{ARABIC}");
        let (layout, _) = text.layout(&source, &[], &style(TextOverflow::EllipsisStart), 60.);
        assert!(
            layout.text().starts_with("\u{200e}…"),
            "{:?}",
            layout.text()
        );
        assert!(!layout.lines()[0].rtl);
        assert_eq!(ellipsis(&layout).advance_origin[0], 0.);
    }
    #[test]
    fn shortened_lines_align_in_the_available_width() {
        let mut text = Text::new();
        for (align, share) in [
            (crate::TextAlign::Left, 0.),
            (crate::TextAlign::Center, 0.5),
            (crate::TextAlign::End, 1.),
        ] {
            let style = TextStyle {
                align,
                ..style(TextOverflow::Ellipsis)
            };
            let (layout, _) = text.layout("some words that overflow", &[], &style, 103.);
            let line = &layout.lines()[0];
            assert!((line.left - (103. - line.width) * share).abs() < 0.01);
        }
    }
    #[test]
    fn style_and_span_features_reach_shaping_measurement_and_the_ellipsis_search() {
        let mut text = Text::new();
        let source = "office waffle ffi";
        let plain = style(TextOverflow::Wrap);
        let mut separate = plain.clone();
        separate.features = vec![(*b"liga", 0)];
        let glyphs = |layout: &TextLayout| layout.glyphs().len();
        let joined = glyphs(&text.layout(source, &[], &plain, 400.).0);
        let split = glyphs(&text.layout(source, &[], &separate, 400.).0);
        assert_eq!(split, source.len());
        assert!(joined < split);
        // The last word's span turns its ligature back on.
        let mut last = colored(14..17, None);
        last.features = vec![(*b"liga", 1)];
        let spans = [last];
        let mixed = glyphs(&text.layout(source, &spans, &separate, 400.).0);
        assert!(joined < mixed && mixed < split);
        // The shown end keeps the span's features.
        separate.overflow = TextOverflow::EllipsisStart;
        let (cut, _) = text.layout(source, &spans, &separate, 40.);
        assert!(cut.text().ends_with("ffi"), "{:?}", cut.text());
        assert!(glyphs(&cut) < cut.text().chars().count());
    }
    #[test]
    fn offsets_map_between_source_and_shown_text() {
        // "abcdefgh" shown as "ab…gh".
        let cut = Cut {
            head: 2,
            tail: 6,
            gap: 3,
        };
        assert_eq!(cut.shown(0..2), 0..2);
        assert_eq!(cut.shown(1..4), 1..2);
        assert_eq!(cut.shown(4..8), 5..7);
        assert_eq!(cut.shown(6..7), 5..6);
        assert!(cut.shown(3..5).is_empty());
        // Ranges over everything hidden include the ellipsis.
        assert_eq!(cut.shown(2..6), 2..5);
        assert_eq!(cut.shown(0..8), 0..7);
        assert_eq!([0, 2, 5, 7].map(|o| cut.source(o)), [0, 2, 6, 8]);
    }
}
