use super::{
    FontFamily, FontSlant, FontStretch, TextError, TextStyle, cosmic,
    style::{backend_features, set_feature, valid_features},
};
use std::{collections::BTreeSet, ops::Range};

/// Style overrides for one UTF-8 byte range of a [`super::TextBuffer`].
///
/// Unset fields inherit the buffer's [`TextStyle`]. Where spans overlap, later spans
/// override the fields they set, so a bold span and a colored span can share text.
/// Ranges must lie on `char` boundaries; they may cross line breaks.
///
/// Color is linear, straight RGBA. It replaces the draw color's RGB for these glyphs,
/// while the draw's alpha and opacity still multiply it; see [`super::TextDraw`].
/// Intrinsic color glyphs keep their artwork. Underline and strikethrough are drawn by
/// the text renderer in the span color, positioned from each font's own metrics.
/// Changing any span reshapes the affected paragraphs on the next evaluation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextSpan {
    /// Whole-buffer UTF-8 byte range.
    pub range: Range<usize>,
    /// Preferred family.
    pub family: Option<FontFamily>,
    /// Positive finite font size in local units.
    pub font_size: Option<f32>,
    /// Positive finite line height in local units. When only the font size is set,
    /// the buffer's line height scales with it. A line uses its tallest span.
    pub line_height: Option<f32>,
    /// OpenType/CSS weight in `1..=1000`.
    pub weight: Option<u16>,
    /// Requested slope.
    pub slant: Option<FontSlant>,
    /// Requested width class.
    pub stretch: Option<FontStretch>,
    /// Extra tracking in EM units.
    pub letter_spacing: Option<f32>,
    /// Linear, straight RGBA with alpha in `0..=1`.
    pub color: Option<[f32; 4]>,
    /// OpenType feature values that replace the buffer's for the same tags.
    /// Overlapping spans combine their features; later spans win per tag.
    ///
    /// Features can start and end inside a word, with one exception: if the family
    /// has separate faces both narrower and wider than the requested width, the word
    /// keeps the features it starts with.
    pub features: Vec<([u8; 4], u32)>,
    /// Draws a single underline.
    pub underline: Option<bool>,
    /// Draws a strikethrough line.
    pub strikethrough: Option<bool>,
}
impl TextSpan {
    /// A span over `range` that overrides nothing yet.
    pub fn new(range: Range<usize>) -> Self {
        Self {
            range,
            ..Self::default()
        }
    }
    /// Selects a family.
    pub fn family(mut self, family: impl Into<FontFamily>) -> Self {
        self.family = Some(family.into());
        self
    }
    /// Selects a font size.
    pub fn font_size(mut self, value: f32) -> Self {
        self.font_size = Some(value);
        self
    }
    /// Selects a line height.
    pub fn line_height(mut self, value: f32) -> Self {
        self.line_height = Some(value);
        self
    }
    /// Selects a weight.
    pub fn weight(mut self, value: u16) -> Self {
        self.weight = Some(value);
        self
    }
    /// Selects a slope.
    pub fn slant(mut self, value: FontSlant) -> Self {
        self.slant = Some(value);
        self
    }
    /// Selects a width class.
    pub fn stretch(mut self, value: FontStretch) -> Self {
        self.stretch = Some(value);
        self
    }
    /// Selects tracking in EM units.
    pub fn letter_spacing(mut self, value: f32) -> Self {
        self.letter_spacing = Some(value);
        self
    }
    /// Selects a linear, straight RGBA color.
    pub fn color(mut self, value: [f32; 4]) -> Self {
        self.color = Some(value);
        self
    }
    /// Overrides an OpenType feature, for example `.feature(*b"tnum", 1)`.
    pub fn feature(mut self, tag: [u8; 4], value: u32) -> Self {
        set_feature(&mut self.features, tag, value);
        self
    }
    /// Underlines the range.
    pub fn underline(mut self) -> Self {
        self.underline = Some(true);
        self
    }
    /// Strikes through the range.
    pub fn strikethrough(mut self) -> Self {
        self.strikethrough = Some(true);
        self
    }
    pub(crate) fn validate(&self, text: &str) -> Result<(), TextError> {
        let positive = |v: Option<f32>| v.is_none_or(|v| v.is_finite() && v > 0.);
        if self.range.start > self.range.end
            || !text.is_char_boundary(self.range.start)
            || !text.is_char_boundary(self.range.end)
            || !positive(self.font_size)
            || !positive(self.line_height)
            || self.weight.is_some_and(|w| !(1..=1000).contains(&w))
            || self.letter_spacing.is_some_and(|v| !v.is_finite())
            || !valid_features(&self.features)
            || self
                .color
                .is_some_and(|c| !c.iter().all(|v| v.is_finite()) || !(0. ..=1.).contains(&c[3]))
        {
            return Err(TextError::InvalidSpan);
        }
        Ok(())
    }
}

/// The merged style of a maximal byte range covered by the same spans.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Segment {
    pub range: Range<usize>,
    family: FontFamily,
    metrics: Option<(f32, f32)>,
    weight: u16,
    slant: FontSlant,
    stretch: FontStretch,
    letter_spacing: f32,
    features: Vec<([u8; 4], u32)>,
    pub color: Option<[f32; 4]>,
    underline: bool,
    strikethrough: bool,
}
impl Segment {
    /// Replaces the generic monospace family with the face it stands for.
    pub(crate) fn name_monospace(&mut self, text: &str, system: &mut super::TextSystem) {
        if self.family == FontFamily::Monospace
            && let Some((family, weight)) = system.monospace(
                &text[self.range.clone()],
                (self.weight, self.slant, self.stretch),
            )
        {
            self.family = FontFamily::Named(family);
            self.weight = weight;
        }
    }
    /// Shaping attributes; `metadata` identifies the segment in laid-out glyphs.
    pub(crate) fn attrs<'a>(&'a self, base: &'a TextStyle, metadata: usize) -> cosmic::Attrs<'a> {
        let mut attrs = base
            .attrs()
            .family(self.family.backend())
            .weight(cosmic::Weight(self.weight))
            .style(self.slant.backend())
            .stretch(self.stretch)
            .letter_spacing(self.letter_spacing)
            .font_features(backend_features(&self.features))
            .metadata(metadata);
        if let Some((size, line_height)) = self.metrics {
            attrs = attrs.metrics(cosmic::Metrics::new(size, line_height));
        }
        if self.underline {
            attrs = attrs.underline(cosmic::UnderlineStyle::Single);
        }
        if self.strikethrough {
            attrs = attrs.strikethrough();
        }
        attrs
    }
}

/// Splits spans into non-overlapping segments, later spans overriding earlier fields.
/// Ranges covered by no span are omitted; they use the buffer style.
pub(crate) fn segments(text_len: usize, base: &TextStyle, spans: &[TextSpan]) -> Vec<Segment> {
    // Sweep boundaries once. Each field tracks provider indices independently:
    // the last active provider setting that field wins, even for nested spans.
    let mut events = Vec::with_capacity(spans.len() * 2);
    for (index, span) in spans.iter().enumerate() {
        if !span.range.is_empty() {
            events.push((span.range.start, index, true));
            events.push((span.range.end, index, false));
        }
    }
    events.sort_unstable();
    let mut active: [BTreeSet<usize>; 11] = std::array::from_fn(|_| BTreeSet::new());
    let mut covering = 0usize;
    let mut cursor = 0;
    let mut result: Vec<Segment> = Vec::new();
    while cursor < events.len() {
        let start = events[cursor].0;
        while cursor < events.len() && events[cursor].0 == start {
            let (_, index, entering) = events[cursor];
            let span = &spans[index];
            let fields = [
                span.family.is_some(),
                span.font_size.is_some(),
                span.line_height.is_some(),
                span.weight.is_some(),
                span.slant.is_some(),
                span.stretch.is_some(),
                span.letter_spacing.is_some(),
                span.color.is_some(),
                span.underline.is_some(),
                span.strikethrough.is_some(),
                !span.features.is_empty(),
            ];
            for (set, present) in active.iter_mut().zip(fields) {
                if present {
                    if entering {
                        set.insert(index);
                    } else {
                        set.remove(&index);
                    }
                }
            }
            if entering {
                covering += 1;
            } else {
                covering -= 1;
            }
            cursor += 1;
        }
        let end = events.get(cursor).map_or(text_len, |event| event.0);
        if covering == 0 || start == end {
            continue;
        }
        let range = start..end;
        let winner = |field: usize| active[field].last().map(|&index| &spans[index]);
        let mut segment = Segment {
            range: range.clone(),
            family: base.family.clone(),
            metrics: None,
            weight: base.weight,
            slant: base.slant,
            stretch: base.stretch,
            letter_spacing: base.letter_spacing,
            features: base.features.clone(),
            color: None,
            underline: false,
            strikethrough: false,
        };
        segment.family = winner(0)
            .and_then(|s| s.family.clone())
            .unwrap_or(segment.family);
        let size = winner(1).and_then(|s| s.font_size);
        let line_height = winner(2).and_then(|s| s.line_height);
        segment.weight = winner(3).and_then(|s| s.weight).unwrap_or(segment.weight);
        segment.slant = winner(4).and_then(|s| s.slant).unwrap_or(segment.slant);
        segment.stretch = winner(5).and_then(|s| s.stretch).unwrap_or(segment.stretch);
        segment.letter_spacing = winner(6)
            .and_then(|s| s.letter_spacing)
            .unwrap_or(segment.letter_spacing);
        segment.color = winner(7).and_then(|s| s.color);
        segment.underline = winner(8).and_then(|s| s.underline).unwrap_or(false);
        segment.strikethrough = winner(9).and_then(|s| s.strikethrough).unwrap_or(false);
        for &index in &active[10] {
            for &(tag, value) in &spans[index].features {
                set_feature(&mut segment.features, tag, value);
            }
        }
        if size.is_some() || line_height.is_some() {
            let size = size.unwrap_or(base.font_size);
            let line_height = line_height.unwrap_or(base.line_height * size / base.font_size);
            segment.metrics = Some((size, line_height));
        }
        // Merge with an identical neighbour so shaping runs stay long.
        let same_style = |last: &Segment| {
            let mut candidate = segment.clone();
            candidate.range = last.range.clone();
            candidate == *last
        };
        if let Some(last) = result.last_mut()
            && last.range.end == range.start
            && same_style(last)
        {
            last.range.end = range.end;
        } else {
            result.push(segment);
        }
    }
    result
}

/// Makes the backend shape neighbors with different features separately.
///
/// Within a word, cosmic-text 0.19 only starts a new shaping run where the family,
/// weight, slope or width class changes (`Attrs::compatible`), so a run would take
/// the features at its start. The width class only selects a face. Where neighbors
/// differ in nothing but features, one asks for another width class that selects
/// the same face.
pub(crate) fn separate_features(
    base: &TextStyle,
    segments: &mut [Segment],
    db: &cosmic::fontdb::Database,
) {
    if segments.iter().all(|s| s.features == base.features) {
        return;
    }
    // Text outside segments has the buffer style.
    let plain = Segment {
        range: 0..0,
        family: base.family.clone(),
        metrics: None,
        weight: base.weight,
        slant: base.slant,
        stretch: base.stretch,
        letter_spacing: base.letter_spacing,
        features: base.features.clone(),
        color: None,
        underline: false,
        strikethrough: false,
    };
    for index in 0..segments.len() {
        let (before, rest) = segments.split_at_mut(index);
        let (segment, after) = rest.split_first_mut().unwrap();
        let previous = before
            .last()
            .filter(|s| s.range.end == segment.range.start)
            .unwrap_or(&plain);
        // An adjacent next segment separates itself from this one in its turn.
        let next = after
            .first()
            .is_none_or(|s| s.range.start != segment.range.end)
            .then_some(&plain);
        let merges = |segment: &Segment| {
            [Some(previous), next].into_iter().flatten().any(|other| {
                other.features != segment.features
                    && other.family == segment.family
                    && other.weight == segment.weight
                    && other.slant == segment.slant
                    && other.stretch == segment.stretch
            })
        };
        if !merges(segment) {
            continue;
        }
        let requested = segment.stretch;
        let face = segment.face(db);
        let separated = WIDTHS.into_iter().any(|width| {
            segment.stretch = width;
            !merges(segment) && segment.face(db) == face
        });
        if !separated {
            segment.stretch = requested;
        }
    }
}
const WIDTHS: [FontStretch; 9] = [
    FontStretch::Normal,
    FontStretch::SemiCondensed,
    FontStretch::SemiExpanded,
    FontStretch::Condensed,
    FontStretch::Expanded,
    FontStretch::ExtraCondensed,
    FontStretch::ExtraExpanded,
    FontStretch::UltraCondensed,
    FontStretch::UltraExpanded,
];
impl Segment {
    /// The faces the backend can prefer for this segment: the database's match, and
    /// the family's closest face in the backend's own fallback order.
    fn face(&self, db: &cosmic::fontdb::Database) -> [Option<cosmic::fontdb::ID>; 2] {
        let family = self.family.backend();
        let (weight, style) = (cosmic::Weight(self.weight), self.slant.backend());
        let query = db.query(&cosmic::fontdb::Query {
            families: &[family],
            weight,
            stretch: self.stretch,
            style,
        });
        let name = db.family_name(&family);
        let closest = db
            .faces()
            .filter(|face| face.families.iter().any(|(n, _)| n == name))
            .min_by_key(|face| {
                let width = face.stretch.to_number();
                (
                    face.weight.0.abs_diff(self.weight),
                    width.abs_diff(self.stretch.to_number()),
                    face.style != style,
                    face.weight.0,
                    width,
                    face.id,
                )
            });
        [query, closest.map(|face| face.id)]
    }
}

/// Attribute list for one paragraph at `paragraph` in the whole buffer.
pub(crate) fn paragraph_attrs(
    base: &TextStyle,
    defaults: &cosmic::Attrs<'_>,
    segments: &[Segment],
    paragraph: Range<usize>,
) -> cosmic::AttrsList {
    let mut list = cosmic::AttrsList::new(defaults);
    let first = segments.partition_point(|segment| segment.range.end <= paragraph.start);
    // The backend ignores text without a span when it looks for style changes in an
    // ASCII word, so the text between segments needs one too.
    if segments
        .get(first)
        .is_some_and(|segment| segment.range.start < paragraph.end)
    {
        list.add_span(0..paragraph.len(), defaults);
    }
    for (index, segment) in segments.iter().enumerate().skip(first) {
        if segment.range.start >= paragraph.end {
            break;
        }
        let start = segment.range.start.max(paragraph.start);
        let end = segment.range.end.min(paragraph.end);
        if start < end {
            list.add_span(
                start - paragraph.start..end - paragraph.start,
                &segment.attrs(base, index + 1),
            );
        }
    }
    list
}

#[cfg(test)]
mod sweep_tests {
    use super::*;
    fn reference_segments(text_len: usize, base: &TextStyle, spans: &[TextSpan]) -> Vec<Segment> {
        let mut bounds: Vec<usize> = spans
            .iter()
            .flat_map(|s| [s.range.start, s.range.end])
            .chain([0, text_len])
            .collect();
        bounds.sort_unstable();
        bounds.dedup();
        let mut result: Vec<Segment> = Vec::new();
        for pair in bounds.windows(2) {
            let range = pair[0]..pair[1];
            let mut covering = spans
                .iter()
                .filter(|s| s.range.start <= range.start && range.end <= s.range.end)
                .peekable();
            if covering.peek().is_none() {
                continue;
            }
            let mut segment = Segment {
                range: range.clone(),
                family: base.family.clone(),
                metrics: None,
                weight: base.weight,
                slant: base.slant,
                stretch: base.stretch,
                letter_spacing: base.letter_spacing,
                features: base.features.clone(),
                color: None,
                underline: false,
                strikethrough: false,
            };
            let (mut size, mut line_height) = (None, None);
            for span in covering {
                if let Some(family) = &span.family {
                    segment.family = family.clone();
                }
                size = span.font_size.or(size);
                line_height = span.line_height.or(line_height);
                segment.weight = span.weight.unwrap_or(segment.weight);
                segment.slant = span.slant.unwrap_or(segment.slant);
                segment.stretch = span.stretch.unwrap_or(segment.stretch);
                segment.letter_spacing = span.letter_spacing.unwrap_or(segment.letter_spacing);
                for &(tag, value) in &span.features {
                    set_feature(&mut segment.features, tag, value);
                }
                segment.color = span.color.or(segment.color);
                segment.underline = span.underline.unwrap_or(segment.underline);
                segment.strikethrough = span.strikethrough.unwrap_or(segment.strikethrough);
            }
            if size.is_some() || line_height.is_some() {
                let size = size.unwrap_or(base.font_size);
                let line_height = line_height.unwrap_or(base.line_height * size / base.font_size);
                segment.metrics = Some((size, line_height));
            }
            // Merge with an identical neighbour so shaping runs stay long.
            let same_style = |last: &Segment| {
                let mut candidate = segment.clone();
                candidate.range = last.range.clone();
                candidate == *last
            };
            if let Some(last) = result.last_mut()
                && last.range.end == range.start
                && same_style(last)
            {
                last.range.end = range.end;
            } else {
                result.push(segment);
            }
        }
        result
    }

    #[test]
    fn sweep_matches_reference_for_overlaps_and_field_precedence() {
        let base = TextStyle::new();
        let mut seed = 19u64;
        let mut random = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) as usize
        };
        for count in [0, 1, 2, 10, 100, 1000] {
            for _ in 0..12 {
                let mut spans = Vec::new();
                for _ in 0..count {
                    let a = random() % 101;
                    let b = random() % 101;
                    let mask = random();
                    let mut span = TextSpan::new(a.min(b)..a.max(b));
                    if mask & 1 != 0 {
                        span.family = Some(FontFamily::from("Menlo"));
                    }
                    if mask & 2 != 0 {
                        span.font_size = Some(10. + (random() % 20) as f32);
                    }
                    if mask & 4 != 0 {
                        span.line_height = Some(20. + (random() % 20) as f32);
                    }
                    if mask & 8 != 0 {
                        span.weight = Some(400 + (random() % 300) as u16);
                    }
                    if mask & 16 != 0 {
                        span.slant = Some(FontSlant::Italic);
                    }
                    if mask & 32 != 0 {
                        span.stretch = Some(FontStretch::Condensed);
                    }
                    if mask & 64 != 0 {
                        span.letter_spacing = Some((random() % 3) as f32);
                    }
                    if mask & 128 != 0 {
                        span.color = Some([0.2, (random() % 10) as f32 / 10., 0.5, 1.]);
                    }
                    if mask & 256 != 0 {
                        span.underline = Some(random() % 2 == 0);
                    }
                    if mask & 512 != 0 {
                        span.strikethrough = Some(random() % 2 == 0);
                    }
                    if mask & 1024 != 0 {
                        let tag = [*b"liga", *b"tnum"][random() % 2];
                        span = span.feature(tag, (random() % 2) as u32);
                    }
                    spans.push(span);
                }
                assert_eq!(
                    segments(100, &base, &spans),
                    reference_segments(100, &base, &spans)
                );
            }
        }
    }
}
