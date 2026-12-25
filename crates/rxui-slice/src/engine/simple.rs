//! Short text without the shaper, as in 0.2.
//!
//! cosmic-text shapes each word on its own. Within a word, most neighbors in Latin text only
//! change the space between them. So a table per font keeps the glyph of each character, and
//! its advance before each other character. The shaper fills the table the first time a pair
//! appears. [`FontRules`] tells which pairs need the shaper every time.
//!
//! The arithmetic follows cosmic-text step by step, since layouts must not depend on the path.
use super::{
    Caret, FontStyle, Request, cosmic,
    font_rules::{CHARS, FontRules, char_index},
    fonts::{Fonts, Set},
    images::{Face, Images, Pen},
    request,
};
use std::ops::Range;

/// Longer text is likely to wrap, which cosmic-text lays out.
const MAX_LEN: usize = 256;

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
const SPACE: u8 = 0;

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

/// The face of a weight, and what it has learned.
#[derive(Debug)]
struct Learned {
    /// The fonts that have the face.
    set: Set,
    font: cosmic::fontdb::ID,
    weight: u16,
    italic: bool,
    units_per_em: f32,
    ascent: f32,
    descent: f32,
    attrs: cosmic::AttrsList,
    /// Shaping a word needs the text direction, whose type cosmic-text does not export.
    span: cosmic::ShapeSpan,
    rules: FontRules,
    /// For words without and with Latin letters: a font can have separate rules for them.
    tables: [Table; 2],
}

/// Tables by family, weight and so on, and the last text.
#[derive(Debug, Default)]
pub(super) struct Simple {
    /// `None` if text of this style always needs cosmic-text.
    faces: Vec<(Request, Option<Box<Learned>>)>,
    chars: Vec<Char>,
    glyphs: Vec<Glyph>,
    /// The last glyph of each word, and whether the word is a space.
    words: Vec<(u16, bool)>,
    /// What `glyphs` and `words` hold: a text and the index of its face.
    text: String,
    face: Option<usize>,
}
#[derive(Clone, Copy, Debug)]
struct Char {
    index: u8,
    start: u16,
}
#[derive(Clone, Copy, Debug)]
struct Glyph {
    id: u16,
    /// In EM units, like [`Self::offset`].
    advance: f32,
    offset: f32,
}

/// One shaped line in a single face.
pub(super) struct Run<'a> {
    glyphs: &'a [Glyph],
    words: &'a [(u16, bool)],
    face: &'a Learned,
}

impl Simple {
    /// The text of the last [`Run`].
    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }
    /// Shapes text if it is simple.
    pub fn shape(&mut self, fonts: &mut Fonts, text: &str, style: &FontStyle) -> Option<Run<'_>> {
        if text.is_empty() || text.len() > MAX_LEN {
            return None;
        }
        let request = request(style);
        let index = match self.faces.iter().position(|(key, _)| *key == request) {
            Some(index) => index,
            None => {
                let face = Learned::new(fonts, style);
                self.faces.push((request, face.map(Box::new)));
                self.faces.len() - 1
            }
        };
        let face = self.faces[index].1.as_mut()?;
        if self.face != Some(index) || self.text != text {
            self.face = None;
            self.chars.clear();
            for (start, c) in text.char_indices() {
                self.chars.push(Char {
                    index: char_index(c)?,
                    start: start as u16,
                });
            }
            self.chars.push(Char {
                index: END,
                start: text.len() as u16,
            });
            self.glyphs.clear();
            self.words.clear();
            face.shape(fonts, text, &self.chars, &mut self.glyphs, &mut self.words)?;
            self.text.clear();
            self.text.push_str(text);
            self.face = Some(index);
        }
        Some(Run {
            glyphs: &self.glyphs,
            words: &self.words,
            face,
        })
    }
}

impl Learned {
    fn new(fonts: &mut Fonts, style: &FontStyle) -> Option<Self> {
        let (set, _) = fonts.face(style);
        let attrs = cosmic::AttrsList::new(&fonts.attrs(style));
        let fonts = fonts.set(set);
        let line = cosmic::ShapeLine::new(fonts, " ", &attrs, cosmic::Shaping::Advanced, 8);
        let span = line.spans.into_iter().next()?;
        let glyph = span.words.first()?.glyphs.first()?.clone();
        let font = fonts.get_font(glyph.font_id, glyph.font_weight)?;
        let index = fonts.db().face(glyph.font_id)?.index;
        let features: &[_] = if style.tabular { &[(*b"tnum", 1)] } else { &[] };
        Some(Self {
            set,
            font: glyph.font_id,
            weight: glyph.font_weight.0,
            italic: glyph
                .cache_key_flags
                .contains(cosmic::CacheKeyFlags::FAKE_ITALIC),
            units_per_em: f32::from(font.metrics().units_per_em),
            ascent: glyph.ascent,
            descent: glyph.descent,
            attrs,
            span,
            rules: FontRules::new(&font, index, features),
            tables: Default::default(),
        })
    }
    /// Splits text into words as cosmic-text does and shapes each. `chars` has one more
    /// entry at the end of the text.
    fn shape(
        &mut self,
        fonts: &mut Fonts,
        text: &str,
        chars: &[Char],
        glyphs: &mut Vec<Glyph>,
        words: &mut Vec<(u16, bool)>,
    ) -> Option<()> {
        let mut breaks = (!has_plain_breaks(chars)).then(|| unicode_linebreak::linebreaks(text));
        let mut start = 0;
        while start + 1 < chars.len() {
            let next = match &mut breaks {
                None => plain_break(chars, start),
                Some(breaks) => {
                    let (end, _) = breaks.next()?;
                    let after = chars[start..].iter().position(|c| c.start >= end as u16)?;
                    start + after
                }
            };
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
                self.word(fonts, text, chars, start..blank, glyphs)?;
                words.push((glyphs.len() as u16, false));
            }
            for space in blank..next {
                self.word(fonts, text, chars, space..space + 1, glyphs)?;
                words.push((glyphs.len() as u16, true));
            }
            start = next;
        }
        Some(())
    }
    fn word(
        &mut self,
        fonts: &mut Fonts,
        text: &str,
        chars: &[Char],
        range: Range<usize>,
        glyphs: &mut Vec<Glyph>,
    ) -> Option<()> {
        let word = &chars[range.clone()];
        let latin = word.iter().any(|c| is_latin(c.index));
        let table = &self.tables[latin as usize];
        let begin = glyphs.len();
        let mut moved = 0;
        for (i, char) in word.iter().enumerate() {
            let next = word.get(i + 1).map_or(END, |next| next.index);
            let pair = table.pair(char.index, next);
            if pair.advance == UNKNOWN.advance {
                glyphs.truncate(begin);
                return self.shape_word(fonts, text, chars, range, latin, glyphs);
            }
            glyphs.push(Glyph {
                id: table.glyphs[char.index as usize],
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
        fonts: &mut Fonts,
        text: &str,
        chars: &[Char],
        range: Range<usize>,
        latin: bool,
        glyphs: &mut Vec<Glyph>,
    ) -> Option<()> {
        let word = &chars[range.clone()];
        let shaped = cosmic::ShapeWord::new(
            fonts.set(self.set),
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
            glyph.font_id != self.font
                || glyph.glyph_id == 0
                || glyph.y_offset != 0.
                || glyph.y_advance != 0.
        }) {
            return None;
        }
        glyphs.extend(shaped.iter().map(|glyph| Glyph {
            id: glyph.glyph_id,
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

/// Whether a text breaks only after spaces, so that the rules of Unicode need not be asked. This is so
/// for letters and digits of ASCII, for a full stop or a comma that follows one, and for a minus
/// before a digit. `chars` ends with an entry for the end of the text.
fn has_plain_breaks(chars: &[Char]) -> bool {
    let mut before = b' ';
    chars[..chars.len() - 1]
        .iter()
        .zip(&chars[1..])
        .all(|(c, next)| {
            let [c, next] = [c, next].map(|c| c.index.wrapping_add(b' '));
            let is_plain = match c {
                b' ' => true,
                b'.' | b',' => before != b' ',
                b'-' => before == b' ' && next.is_ascii_digit(),
                _ => c.is_ascii_alphanumeric(),
            };
            before = c;
            is_plain
        })
}
/// The first place after `start` where such a text can break, or its end.
fn plain_break(chars: &[Char], start: usize) -> usize {
    let is_break = |c: &[Char]| c[0].index == SPACE && c[1].index != SPACE;
    let after = chars[start..].windows(2).position(is_break);
    after.map_or(chars.len() - 1, |after| start + after + 1)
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

impl Run<'_> {
    /// The width of each word and whether it is a space.
    fn word_widths(&self, size: f32) -> impl Iterator<Item = (f32, bool)> {
        let mut start = 0;
        self.words.iter().map(move |&(end, blank)| {
            let glyphs = &self.glyphs[start..end as usize];
            start = end as usize;
            let width = glyphs.iter().fold(0., |sum, g| sum + size * g.advance);
            (width, blank)
        })
    }
    pub fn width(&self, size: f32) -> f32 {
        self.word_widths(size)
            .fold(0., |sum, (width, _)| sum + width)
    }
    /// Whether the text stays on one line within a width. A space may exceed it.
    pub fn fits(&self, size: f32, limit: f32) -> bool {
        let mut width = 0.;
        limit == f32::INFINITY
            || self.word_widths(size).all(|(word, blank)| {
                let fits = width + word <= limit || blank && width <= limit;
                width += word;
                fits
            })
    }
    /// Appends the places of the characters. Returns false, without a change, if a glyph can stand for several characters.
    pub fn carets(&self, text: &str, size: f32, out: &mut Vec<Caret>) -> bool {
        if text.chars().count() != self.glyphs.len() {
            return false;
        }
        let mut x = 0.;
        for ((at, _), glyph) in text.char_indices().zip(self.glyphs) {
            let end = x + size * glyph.advance;
            out.push(Caret { at, x, end });
            x = end;
        }
        true
    }
    pub fn draw(
        &self,
        style: &FontStyle,
        images: &mut Images,
        fonts: &mut Fonts,
        pen: &mut Pen<'_>,
    ) {
        let face = Face {
            font: self.face.font,
            weight: self.face.weight,
            italic: self.face.italic,
            size: (style.size * pen.scale).to_bits(),
        };
        let ascent = (style.size * self.face.ascent).max(0.);
        let descent = (style.size * self.face.descent).max(0.);
        let baseline = (style.line_height - (ascent + descent)) / 2. + ascent;
        let mut line = images.line(face, baseline, pen.scale);
        let mut x = pen.start_of_line(self.width(style.size));
        for glyph in self.glyphs {
            let left = x + style.size * glyph.offset;
            images.draw_in_line(fonts, &mut line, glyph.id, left, pen.out);
            x += style.size * glyph.advance;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_breaks_as_unicode_says() {
        const LETTERS: [char; 7] = ['a', 'B', '1', '.', ',', '-', ' '];
        let mut plain = 0;
        for length in 1..=6 {
            for mut number in 0..LETTERS.len().pow(length) {
                let mut text = String::new();
                for _ in 0..length {
                    text.push(LETTERS[number % LETTERS.len()]);
                    number /= LETTERS.len();
                }
                let ends = text.char_indices().map(|(at, c)| (char_index(c), at));
                let mut chars: Vec<_> = ends
                    .map(|(index, at)| Char {
                        index: index.unwrap(),
                        start: at as u16,
                    })
                    .collect();
                chars.push(Char {
                    index: END,
                    start: text.len() as u16,
                });
                if !has_plain_breaks(&chars) {
                    continue;
                }
                plain += 1;
                let mut start = 0;
                for (end, _) in unicode_linebreak::linebreaks(&text) {
                    start = plain_break(&chars, start);
                    assert_eq!(start, end, "{text:?}");
                }
                assert_eq!(start, text.len(), "{text:?}");
            }
        }
        assert!(plain > 10_000);
    }
}
