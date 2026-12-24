//! Short single-style text without the shaper.
//!
//! cosmic-text shapes each word of a line on its own. Within a word, most neighbors in Latin
//! text only change the space between them. So a table per font keeps the glyph of each
//! character, and its advance before each other character. The shaper fills the table the first
//! time a pair appears. [`FontRules`] tells which pairs need the shaper every time.
//!
//! The arithmetic follows cosmic-text step by step, since layouts must not depend on the path.

use super::{
    FontFamily, FontId, FontSlant, FontStretch, TextAlign, TextFont, TextGlyph, TextLayout,
    TextLine, TextLineMetrics, TextStyle, TextSystem, TextWrap, cosmic,
    font_rules::{CHARS, FontRules, char_index},
};
use std::{ops::Range, sync::Arc};

/// Longer text is likely to wrap, which cosmic-text lays out.
const MAX_LEN: usize = 256;
/// Styles with a table. Each takes at most 330 KB, and below 100 KB for ASCII text.
const MAX_FACES: usize = 32;
/// Rules of faces to keep, for more styles than have a table. Most take about 20 KB.
const MAX_RULES: usize = 128;

/// The advance of a character before another one, in font units.
#[derive(Clone, Copy, Debug)]
struct Pair {
    advance: i16,
    /// Added to the offset and advance of the second character. Only old `kern` tables do so.
    second: i16,
}
const UNKNOWN: Pair = Pair {
    advance: i16::MIN,
    second: 0,
};
/// In place of the next character at the end of a word.
const END: u8 = CHARS as u8;

/// Glyphs and pairs learned from the shaper for one script of a face.
#[derive(Debug)]
struct Table {
    glyphs: [u16; CHARS],
    rows: [Option<Box<[Pair; CHARS + 1]>>; CHARS],
}
impl Default for Table {
    fn default() -> Self {
        Self {
            glyphs: [0; CHARS],
            rows: [const { None }; CHARS],
        }
    }
}
impl Table {
    #[inline]
    fn pair(&self, first: u8, second: u8) -> Pair {
        self.rows[first as usize]
            .as_ref()
            .map_or(UNKNOWN, |row| row[second as usize])
    }
}

#[derive(Debug)]
struct Face {
    font: TextFont,
    units_per_em: f32,
    ascent: f32,
    descent: f32,
    synthetic_italic: bool,
    attrs: cosmic::AttrsList,
    /// Shaping a word needs the text direction, whose type cosmic-text does not export.
    span: cosmic::ShapeSpan,
    rules: Arc<FontRules>,
    /// For words without and with Latin letters: a font can have separate rules for them.
    tables: [Table; 2],
}

/// What selects a face, as in [`TextStyle`].
#[derive(Debug)]
struct Request {
    family: FontFamily,
    weight: u16,
    slant: FontSlant,
    stretch: FontStretch,
    features: Vec<([u8; 4], u32)>,
}
impl Request {
    fn matches(&self, style: &TextStyle) -> bool {
        self.weight == style.weight
            && self.slant == style.slant
            && self.stretch == style.stretch
            && self.family == style.family
            && self.features == style.features
    }
}
#[derive(Debug)]
struct Entry {
    request: Request,
    /// `None` if text of this style always needs cosmic-text.
    face: Option<Box<Face>>,
    used: u64,
}

/// Reading the rules of a font costs far more than a layout, so they outlive its tables.
#[derive(Debug)]
struct RulesEntry {
    face: cosmic::fontdb::ID,
    features: Vec<([u8; 4], u32)>,
    rules: Arc<FontRules>,
    used: u64,
}

/// The tables of a [`TextSystem`], which clears them when its fonts change.
#[derive(Debug, Default)]
pub(crate) struct SimpleFaces {
    entries: Vec<Entry>,
    rules: Vec<RulesEntry>,
    clock: u64,
    chars: Vec<Char>,
}
#[cfg(test)]
impl SimpleFaces {
    pub(super) fn face_count(&self) -> usize {
        self.entries.len()
    }
    pub(super) fn rules(&self) -> Vec<Arc<FontRules>> {
        self.rules.iter().map(|e| e.rules.clone()).collect()
    }
}
impl SimpleFaces {
    fn rules_of(
        &mut self,
        font: &cosmic::Font,
        (face, face_index): (cosmic::fontdb::ID, u32),
        features: &[([u8; 4], u32)],
    ) -> Arc<FontRules> {
        let used = self.clock;
        let mut entries = self.rules.iter_mut();
        if let Some(entry) = entries.find(|e| e.face == face && e.features == features) {
            entry.used = used;
            return entry.rules.clone();
        }
        let rules = Arc::new(FontRules::new(font, face_index, features));
        if self.rules.len() == MAX_RULES
            && let Some((oldest, _)) = self.rules.iter().enumerate().min_by_key(|(_, e)| e.used)
        {
            self.rules.swap_remove(oldest);
        }
        self.rules.push(RulesEntry {
            face,
            features: features.into(),
            rules: rules.clone(),
            used,
        });
        rules
    }
}
#[derive(Clone, Copy, Debug)]
struct Char {
    index: u8,
    start: u16,
}

#[derive(Clone, Debug)]
struct Glyph {
    id: u16,
    start: u16,
    end: u16,
    /// In EM units, like [`Self::offset`].
    advance: f32,
    offset: f32,
}
#[derive(Clone, Debug)]
struct Word {
    /// Index after the last glyph.
    end: u16,
    blank: bool,
}

/// One shaped paragraph in a single face, before its size and width are known.
#[derive(Debug)]
pub(super) struct SimpleText {
    glyphs: Vec<Glyph>,
    words: Vec<Word>,
    font: TextFont,
    ascent: f32,
    descent: f32,
    synthetic_italic: bool,
}

/// How to place a [`SimpleText`].
pub(super) struct Placement<'a> {
    pub style: &'a TextStyle,
    pub width: Option<f32>,
    pub wrap: TextWrap,
    pub align: TextAlign,
    pub minimum: Option<TextLineMetrics>,
}

/// Width and number of the lines of a text.
struct Lines {
    count: usize,
    width: f32,
    /// Whether the last line starts with the first word.
    whole: bool,
}

/// Shapes text if it is simple. `reuse` gives its storage to the result.
pub(super) fn shape(
    system: &mut TextSystem,
    text: &str,
    style: &TextStyle,
    reuse: Option<SimpleText>,
) -> Option<SimpleText> {
    if text.is_empty() || text.len() > MAX_LEN || style.letter_spacing != 0. {
        return None;
    }
    // The face for generic monospace text depends on the characters. A missing one can come
    // from two glyphs, so the shaped text does not tell.
    if style.family == FontFamily::Monospace
        && !text.is_ascii()
        && system
            .monospace(text, (style.weight, style.slant, style.stretch))
            .is_none()
    {
        return None;
    }
    let mut chars = std::mem::take(&mut system.simple.chars);
    chars.clear();
    let simple = text.char_indices().all(|(start, c)| {
        char_index(c).is_some_and(|index| {
            chars.push(Char {
                index,
                start: start as u16,
            });
            true
        })
    });
    chars.push(Char {
        index: END,
        start: text.len() as u16,
    });
    let result = simple
        .then(|| {
            let index = find_face(system, style)?;
            let face = system.simple.entries[index].face.as_mut()?;
            let (mut glyphs, mut words) = reuse.map_or_else(Default::default, |old| {
                let (mut glyphs, mut words) = (old.glyphs, old.words);
                glyphs.clear();
                words.clear();
                (glyphs, words)
            });
            face.shape(&mut system.backend, text, &chars, &mut glyphs, &mut words)?;
            Some(SimpleText {
                glyphs,
                words,
                font: face.font.clone(),
                ascent: face.ascent,
                descent: face.descent,
                synthetic_italic: face.synthetic_italic,
            })
        })
        .flatten();
    system.simple.chars = chars;
    result
}

fn find_face(system: &mut TextSystem, style: &TextStyle) -> Option<usize> {
    system.simple.clock += 1;
    let used = system.simple.clock;
    let entries = &mut system.simple.entries;
    if let Some(index) = entries.iter().position(|e| e.request.matches(style)) {
        entries[index].used = used;
        return Some(index);
    }
    let face = Face::new(system, style).map(Box::new);
    let entries = &mut system.simple.entries;
    if entries.len() == MAX_FACES
        && let Some((oldest, _)) = entries.iter().enumerate().min_by_key(|(_, e)| e.used)
    {
        entries.swap_remove(oldest);
    }
    entries.push(Entry {
        request: Request {
            family: style.family.clone(),
            weight: style.weight,
            slant: style.slant,
            stretch: style.stretch,
            features: style.features.clone(),
        },
        face,
        used,
    });
    Some(entries.len() - 1)
}

impl Face {
    fn new(system: &mut TextSystem, style: &TextStyle) -> Option<Self> {
        let mut style = style.clone();
        if style.family == FontFamily::Monospace {
            // Without this face, cosmic-text searches a font for each word.
            let (family, weight) =
                system.monospace("", (style.weight, style.slant, style.stretch))?;
            style.family = FontFamily::Named(family);
            style.weight = weight;
        }
        let attrs = cosmic::AttrsList::new(&style.attrs());
        let shaping = cosmic::Shaping::Advanced;
        let line = cosmic::ShapeLine::new(&mut system.backend, " ", &attrs, shaping, 8);
        let span = line.spans.into_iter().next()?;
        let glyph = span.words.first()?.glyphs.first()?.clone();
        let font = system.backend.get_font(glyph.font_id, glyph.font_weight)?;
        let face_index = system.backend.db().face(glyph.font_id)?.index;
        let rules = system
            .simple
            .rules_of(&font, (glyph.font_id, face_index), &style.features);
        Some(Self {
            units_per_em: f32::from(font.metrics().units_per_em),
            ascent: glyph.ascent,
            descent: glyph.descent,
            synthetic_italic: glyph
                .cache_key_flags
                .contains(cosmic::CacheKeyFlags::FAKE_ITALIC),
            font: TextFont {
                id: FontId {
                    system: system.id,
                    face: glyph.font_id,
                },
                face_index,
                weight: glyph.font_weight.0,
                backend: font,
            },
            attrs,
            span,
            rules,
            tables: Default::default(),
        })
    }
    /// Splits text into words as cosmic-text does and shapes each. `chars` has one more
    /// entry at the end of the text.
    fn shape(
        &mut self,
        backend: &mut cosmic::FontSystem,
        text: &str,
        chars: &[Char],
        glyphs: &mut Vec<Glyph>,
        words: &mut Vec<Word>,
    ) -> Option<()> {
        const SPACE: u8 = 0;
        let mut start = 0;
        for (end, _) in unicode_linebreak::linebreaks(text) {
            let mut next = start;
            while chars[next].start < end as u16 {
                next += 1;
            }
            let (last, following) = (chars[next - 1].index, chars[next].index);
            // cosmic-text does not end a word between punctuation that the font joins.
            if following != END
                && self.rules.joins(last, following)
                && is_punctuation(last)
                && is_punctuation(following)
            {
                return None;
            }
            let mut blank = next;
            while blank > start && chars[blank - 1].index == SPACE {
                blank -= 1;
            }
            if start < blank {
                self.word(backend, text, chars, start..blank, glyphs)?;
                words.push(Word {
                    end: glyphs.len() as u16,
                    blank: false,
                });
            }
            for space in blank..next {
                self.word(backend, text, chars, space..space + 1, glyphs)?;
                words.push(Word {
                    end: glyphs.len() as u16,
                    blank: true,
                });
            }
            start = next;
        }
        Some(())
    }
    fn word(
        &mut self,
        backend: &mut cosmic::FontSystem,
        text: &str,
        chars: &[Char],
        range: Range<usize>,
        glyphs: &mut Vec<Glyph>,
    ) -> Option<()> {
        let word = &chars[range.start..range.end];
        let latin = word.iter().any(|c| is_latin(c.index));
        let table = &self.tables[latin as usize];
        let begin = glyphs.len();
        let mut moved = 0;
        for (i, char) in word.iter().enumerate() {
            let next = word.get(i + 1).map_or(END, |next| next.index);
            let pair = table.pair(char.index, next);
            if pair.advance == UNKNOWN.advance {
                glyphs.truncate(begin);
                return self.shape_word(backend, text, chars, range, latin, glyphs);
            }
            glyphs.push(Glyph {
                id: table.glyphs[char.index as usize],
                start: char.start,
                end: chars[range.start + i + 1].start,
                advance: (i32::from(pair.advance) + moved) as f32 / self.units_per_em,
                offset: moved as f32 / self.units_per_em,
            });
            moved = i32::from(pair.second);
        }
        Some(())
    }
    /// Shapes a word with cosmic-text, and learns its pairs unless the font has a rule for
    /// one of them.
    #[cold]
    fn shape_word(
        &mut self,
        backend: &mut cosmic::FontSystem,
        text: &str,
        chars: &[Char],
        range: Range<usize>,
        latin: bool,
        glyphs: &mut Vec<Glyph>,
    ) -> Option<()> {
        let word = &chars[range.start..range.end];
        let shaped = cosmic::ShapeWord::new(
            backend,
            text,
            &self.attrs,
            word[0].start as usize..chars[range.end].start as usize,
            self.span.level,
            false,
            cosmic::Shaping::Advanced,
        )
        .glyphs;
        // Another font can have another height, and vertical offsets are rare.
        if shaped.iter().any(|glyph| {
            glyph.font_id != self.font.id.face
                || glyph.glyph_id == 0
                || glyph.y_offset != 0.
                || glyph.y_advance != 0.
        }) {
            return None;
        }
        glyphs.extend(shaped.iter().map(|glyph| Glyph {
            id: glyph.glyph_id,
            start: glyph.start as u16,
            end: glyph.end as u16,
            advance: glyph.x_advance,
            offset: glyph.x_offset,
        }));
        let rules = &self.rules;
        let simple = shaped.len() == word.len()
            && !word.iter().any(|c| rules.blocks(c.index))
            && !word.windows(2).any(|c| rules.joins(c[0].index, c[1].index))
            && word.iter().zip(&shaped).all(|(char, glyph)| {
                glyph.start == char.start as usize && rules.has_glyph(char.index, glyph.glyph_id)
            })
            && shaped[0].x_offset == 0.;
        if !simple {
            return Some(());
        }
        let units = |em: f32| (em * self.units_per_em).round();
        let table = &mut self.tables[latin as usize];
        for (i, (char, glyph)) in word.iter().zip(&shaped).enumerate() {
            let next = shaped.get(i + 1);
            let advance = units(glyph.x_advance) - units(glyph.x_offset);
            let second = next.map_or(0., |next| units(next.x_offset));
            let fits = |v: f32| v.abs() < f32::from(i16::MAX);
            if fits(advance) && fits(second) {
                let row = table.rows[char.index as usize]
                    .get_or_insert_with(|| Box::new([UNKNOWN; CHARS + 1]));
                row[word.get(i + 1).map_or(END, |next| next.index) as usize] = Pair {
                    advance: advance as i16,
                    second: second as i16,
                };
                table.glyphs[char.index as usize] = glyph.glyph_id;
            }
        }
        Some(())
    }
}

/// Whether a character selects the font's rules for the Latin script.
fn is_latin(index: u8) -> bool {
    // Letters of ASCII, and of Latin-1 apart from the micro sign, multiplication and division.
    matches!(index, 33..=58 | 65..=90) || {
        let latin1 = index.wrapping_sub(95);
        matches!(latin1, 0x09 | 0x19 | 0x1f..=0x35 | 0x37..=0x55 | 0x57..=0x5e)
    }
}
fn is_punctuation(index: u8) -> bool {
    index < 95 && (index + b' ').is_ascii_punctuation()
}

impl SimpleText {
    /// Size at the width, and the baseline of the first line. `None` if cosmic-text has to
    /// break the lines.
    pub(super) fn measure(&self, placement: &Placement<'_>) -> Option<([f32; 2], f32)> {
        let lines = self.lines(placement)?;
        let mut width = lines.width;
        if placement.align == TextAlign::Justified {
            if lines.count > 1 || !lines.whole {
                return None;
            }
            width = self
                .glyphs
                .iter()
                .fold(0., |x, glyph| x + placement.style.font_size * glyph.advance);
        }
        let line_height = placement.style.line_height;
        let height = line_height.max(placement.minimum.map_or(0., |minimum| minimum.height));
        let size = [
            0f32.max(width),
            (0..lines.count).fold(0., |sum, _| sum + height),
        ];
        Some((size, self.line_metrics(placement).0))
    }
    /// Baseline, ascent, descent and height of the first line.
    fn line_metrics(&self, placement: &Placement<'_>) -> (f32, f32, f32, f32) {
        let TextStyle {
            font_size,
            line_height,
            ..
        } = *placement.style;
        let ascent = 0f32.max(font_size * self.ascent);
        let descent = 0f32.max(font_size * self.descent);
        let baseline = (line_height - (ascent + descent)) / 2. + ascent;
        super::buffer::adjusted_metrics(
            0.,
            baseline,
            ascent,
            descent,
            line_height,
            placement.minimum,
        )
    }
    /// Breaks lines between words. `None` if a word itself breaks.
    fn lines(&self, placement: &Placement<'_>) -> Option<Lines> {
        let limit = match placement.wrap {
            TextWrap::None => f32::INFINITY,
            _ => placement.width.unwrap_or(f32::INFINITY),
        };
        let font_size = placement.style.font_size;
        let mut lines = Lines {
            count: 0,
            // Kerning can make a whole line negative.
            width: f32::NEG_INFINITY,
            whole: true,
        };
        let (mut width, mut before_blank) = (0., 0.);
        let mut line_start = 0;
        let mut glyph_start = 0;
        for (index, word) in self.words.iter().enumerate() {
            let glyphs = &self.glyphs[glyph_start..word.end as usize];
            glyph_start = word.end as usize;
            let word_width = glyphs
                .iter()
                .fold(0., |sum, glyph| sum + font_size * glyph.advance);
            // One space may exceed the limit.
            if width + word_width <= limit
                || placement.wrap == TextWrap::None
                || (word.blank && width <= limit)
            {
                if word.blank {
                    before_blank = width;
                }
                width += word_width;
                continue;
            }
            if placement.wrap != TextWrap::Word {
                return None;
            }
            if width > 0. {
                let after_blank = index > 0 && self.words[index - 1].blank;
                let (end, line_width) = if after_blank {
                    (index - 1, before_blank)
                } else {
                    (index, width)
                };
                if end != line_start {
                    lines.count += 1;
                    lines.width = lines.width.max(line_width);
                }
            }
            (line_start, width) = if word.blank {
                (index + 1, 0.)
            } else {
                (index, word_width)
            };
        }
        if line_start != self.words.len() {
            lines.count += 1;
            lines.width = lines.width.max(width);
        }
        lines.whole = line_start == 0;
        (lines.count > 0).then_some(lines)
    }
    /// The complete layout, or `None` if the text needs several lines or leaves the range of
    /// finite numbers.
    pub(super) fn layout(&self, text: &Arc<str>, placement: &Placement<'_>) -> Option<TextLayout> {
        let lines = self.lines(placement)?;
        if lines.count != 1 || !lines.whole {
            return None;
        }
        let room = (placement.width.unwrap_or(0f32.max(lines.width)) - lines.width).max(0.);
        let mut x = match placement.align {
            TextAlign::Start | TextAlign::Left | TextAlign::Justified => 0.,
            TextAlign::End | TextAlign::Right => room,
            TextAlign::Center => room / 2.,
        };
        let (baseline, ascent, descent, height) = self.line_metrics(placement);
        let font_size = placement.style.font_size;
        let start = x;
        let mut left = f32::INFINITY;
        let mut finite = true;
        let glyphs: Vec<_> = self
            .glyphs
            .iter()
            .map(|glyph| {
                let advance = font_size * glyph.advance;
                let offset = [font_size * glyph.offset, -font_size * 0.];
                let origin = [x, baseline];
                let position = [x + offset[0], baseline + offset[1]];
                left = left.min(x.min(x + advance));
                x += advance;
                finite &= position[0].is_finite() && x.is_finite();
                TextGlyph {
                    font_index: 0,
                    glyph_id: glyph.id,
                    cluster: glyph.start as usize..glyph.end as usize,
                    line_index: 0,
                    position,
                    advance_origin: origin,
                    advance,
                    offset,
                    font_size,
                    bidi_level: 0,
                    synthetic_italic: self.synthetic_italic,
                    color: None,
                }
            })
            .collect();
        if !finite || !baseline.is_finite() || !height.is_finite() || !lines.width.is_finite() {
            return None;
        }
        let width = match placement.align {
            TextAlign::Justified => x - start,
            _ => lines.width,
        };
        let source = 0..text.len();
        Some(TextLayout {
            system_id: self.font.id.system,
            text: text.clone(),
            style: placement.style.clone(),
            lines: vec![TextLine {
                paragraph_index: 0,
                source: source.clone(),
                glyph_range: 0..glyphs.len(),
                top: 0.,
                baseline,
                ascent,
                descent,
                height,
                width,
                left,
                rtl: false,
            }],
            glyphs,
            fonts: vec![self.font.clone()],
            missing: Vec::new(),
            decorations: Vec::new(),
            size: [0f32.max(width), height],
            interaction: Default::default(),
            viewport: None,
            line_sources: vec![source],
            line_offset: 0,
            total_lines: 1,
        })
    }
}
