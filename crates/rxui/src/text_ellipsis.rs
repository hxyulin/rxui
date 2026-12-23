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
use crate::{ResolvedSpan, TextOverflow, TextRequest, UiError};
use rxui_draw::TextSystem;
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
        let end = text.find(BREAKS).unwrap_or(text.len());
        let line = TextRequest {
            text: &text[..end],
            ..request
        };
        if end == text.len() && self.fits(fonts, families, line)? {
            return Ok(None);
        }
        let heads = boundaries(text, 0..end);
        let hidden = |shown: usize| heads[shown]..text.len();
        // The longest shown text that fits, by number of graphemes.
        let (mut low, mut high) = (0, heads.len());
        while low < high {
            let mid = low + (high - low) / 2;
            let shown = Shown::new(request, hidden(mid), "…");
            if self.fits(fonts, families, shown.request(request))? {
                low = mid + 1;
            } else {
                high = mid;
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
        let rtl = self.rtl(fonts, families, line)?;
        if self.rtl(fonts, families, shown.request(request))? == rtl {
            return Ok(Some(shown));
        }
        let ellipsis = if rtl { "\u{200f}…" } else { "\u{200e}…" };
        Ok(Some(Shown::new(request, hidden(count), ellipsis)))
    }
    fn fits(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
    ) -> Result<bool, UiError> {
        self.configure(request, families, 0)?;
        let width = text_width(request.width).unwrap_or(f32::INFINITY);
        Ok(self.buffer.measure(fonts, None)?[0] <= width)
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
    use crate::{TextStyle, TextWidth};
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
        }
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
