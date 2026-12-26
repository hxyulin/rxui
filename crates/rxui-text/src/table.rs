//! Words without the shaper. This file is not from cosmic-text.
//!
//! Each word is shaped on its own. Within a word, most neighbors in Latin text only change the
//! space between them. So a table per font keeps the glyph of each character, and its advance
//! before each other character. The shaper fills the table the first time a pair appears.
//! [`FontRules`] tells which pairs need the shaper every time.
use crate::{self as cosmic, AttrsList, AttrsOwned, FontSystem, Instance, ShapeFace, ShapeGlyph};
use font_rules::{CHARS, FontRules, char_index};
use std::{ops::Range, sync::Arc};

mod font_rules;

/// More styles or fonts than this are rare. When there are more, all are learned again.
const MAX: usize = 64;

/// The advance of a character before another one, in font units.
#[derive(Clone, Copy, Debug)]
struct Pair {
    advance: i16,
    /// Added to the offset and advance of the second character. Only old `kern` tables do so.
    second: i16,
}
impl Pair {
    #[inline]
    fn glyph(
        self,
        bytes: Range<u32>,
        glyph_id: u16,
        face: u32,
        moved: i32,
        units: f32,
    ) -> ShapeGlyph {
        ShapeGlyph {
            start: bytes.start,
            end: bytes.end,
            x_advance: (i32::from(self.advance) + moved) as f32 / units,
            y_advance: 0.,
            x_offset: moved as f32 / units,
            y_offset: 0.,
            glyph_id,
            face,
        }
    }
}
const UNKNOWN: Pair = Pair {
    advance: i16::MIN,
    second: 0,
};
/// In place of the next character at the end of a word.
const END: u8 = CHARS as u8;

/// Glyphs and pairs learned from the shaper for one script of a font.
struct Pairs {
    glyphs: [u16; CHARS],
    rows: [Option<Box<[Pair; CHARS + 1]>>; CHARS],
}
impl Default for Pairs {
    fn default() -> Self {
        Self {
            glyphs: [0; CHARS],
            rows: [const { None }; CHARS],
        }
    }
}

/// What a font in one look has taught.
pub(crate) struct Table {
    font: fontdb::ID,
    instance: Instance,
    features: cosmic::FontFeatures,
    units_per_em: f32,
    /// The same for all looks.
    rules: Arc<FontRules>,
    /// For words without and with Latin letters: a font can have separate rules for them.
    pairs: [Pairs; 2],
}

/// The tables of a [`FontSystem`]. They stay right if other fonts come.
#[derive(Default)]
pub(crate) struct Tables {
    all: Vec<Table>,
    /// The face and the table of each style.
    styles: Vec<(AttrsOwned, Option<(usize, ShapeFace)>)>,
}
impl Tables {
    /// Another font can suit a style better now.
    pub fn forget_styles(&mut self) {
        self.styles.clear();
    }
    /// Lets all go if there are too many. The places of tables are only valid until then.
    pub fn limit(&mut self) {
        if self.styles.len() > MAX || self.all.len() > MAX {
            *self = Self::default();
        }
    }
    pub fn get(&mut self, at: usize) -> &mut Table {
        &mut self.all[at]
    }
}

impl FontSystem {
    /// The place of the table for a style, and the face that text of the style has.
    pub(crate) fn table_of(&mut self, attrs: &AttrsOwned) -> Option<(usize, ShapeFace)> {
        let is_same = |known: &AttrsOwned| {
            known.compatible(attrs) && known.font_features == attrs.font_features
        };
        let found = match self.tables.styles.iter().find(|known| is_same(&known.0)) {
            Some((_, found)) => *found,
            None => {
                let found = self.find_table(attrs);
                self.tables.styles.push((attrs.clone(), found));
                found
            }
        };
        let metadata = attrs.metadata;
        found.map(|(at, face)| (at, ShapeFace { metadata, ..face }))
    }
    fn find_table(&mut self, attrs: &AttrsOwned) -> Option<(usize, ShapeFace)> {
        let (mut glyphs, mut faces) = (Vec::new(), Vec::new());
        let list = AttrsList::new(&attrs.as_attrs());
        let ltr = unicode_bidi::Level::ltr();
        crate::shape::shape_word(self, " ", &list, 0..1, ltr, &mut glyphs, &mut faces);
        let face = faces[glyphs.first()?.face as usize];
        let (font, instance) = (face.font_id, face.instance);
        let features = &attrs.font_features;
        let known = self.tables.all.iter().position(|table| {
            (table.font, table.instance) == (font, instance) && table.features == *features
        });
        if let Some(at) = known {
            return Some((at, face));
        }
        let opened = self.get_font(font, instance)?;
        let index = self.db().face(font)?.index;
        let mut same = self.tables.all.iter();
        let rules = match same.find(|table| table.font == font && table.features == *features) {
            Some(table) => table.rules.clone(),
            None => {
                let tags = features.features.iter();
                let tags: Vec<_> = tags.map(|f| (*f.tag.as_bytes(), f.value)).collect();
                Arc::new(FontRules::new(&opened, index, &tags))
            }
        };
        self.tables.all.push(Table {
            font,
            instance,
            features: features.clone(),
            units_per_em: f32::from(opened.metrics().units_per_em),
            rules,
            pairs: Default::default(),
        });
        Some((self.tables.all.len() - 1, face))
    }
}

/// A single word under the rules of `breaks_at_spaces`, and whether it uses Latin pairs.
pub(crate) fn ascii_word(text: &str) -> Option<bool> {
    let mut latin = false;
    for (i, byte) in text.bytes().enumerate() {
        match byte {
            b'0'..=b'9' => {}
            b'.' | b',' if i > 0 => {}
            b'A'..=b'Z' | b'a'..=b'z' => latin = true,
            _ => return None,
        }
    }
    Some(latin)
}

impl Table {
    /// A whole line consisting of one ASCII word. Byte offsets are character indices.
    pub fn push_ascii(&self, word: &str, latin: bool, glyphs: &mut Vec<ShapeGlyph>) -> bool {
        let pairs = &self.pairs[usize::from(latin)];
        let mut moved = 0;
        for (i, byte) in word.bytes().enumerate() {
            let first = usize::from(byte - b' ');
            let second = word
                .as_bytes()
                .get(i + 1)
                .map_or(CHARS, |b| usize::from(*b - b' '));
            let pair = pairs.rows[first]
                .as_ref()
                .map_or(UNKNOWN, |row| row[second]);
            if pair.advance == UNKNOWN.advance {
                glyphs.clear();
                return false;
            }
            glyphs.push(pair.glyph(
                i as u32..i as u32 + 1,
                pairs.glyphs[first],
                0,
                moved,
                self.units_per_em,
            ));
            moved = i32::from(pair.second);
        }
        true
    }
    /// Appends the glyphs of a word that starts at a byte of its line. Returns false, without a
    /// change, if the word needs the shaper.
    pub fn push(&self, word: &str, start: usize, face: u32, glyphs: &mut Vec<ShapeGlyph>) -> bool {
        let pairs = &self.pairs[usize::from(is_latin(word))];
        let begin = glyphs.len();
        let mut moved = 0;
        let mut chars = word.chars();
        let mut at = start as u32;
        let mut next = chars.next();
        while let Some(c) = next {
            next = chars.next();
            let second = next.map_or(Some(END), char_index);
            let first = char_index(c).map_or(CHARS, usize::from);
            let row = pairs.rows.get(first).and_then(Option::as_ref);
            let pair = second.zip(row).map_or(UNKNOWN, |(c, row)| row[c as usize]);
            if pair.advance == UNKNOWN.advance {
                glyphs.truncate(begin);
                return false;
            }
            let end = at + c.len_utf8() as u32;
            glyphs.push(pair.glyph(at..end, pairs.glyphs[first], face, moved, self.units_per_em));
            moved = i32::from(pair.second);
            at = end;
        }
        true
    }
    /// Keeps the pairs of a word that the shaper has shaped, unless the font has a rule for one of
    /// them.
    pub fn learn(&mut self, word: &str, shaped: &[ShapeGlyph], faces: &[ShapeFace]) {
        let mut chars = Vec::with_capacity(shaped.len());
        for (at, c) in word.char_indices() {
            let Some(index) = char_index(c) else { return };
            chars.push((at as u32, index));
        }
        let rules = &self.rules;
        let is_simple = shaped.len() == chars.len()
            && !chars.iter().any(|c| rules.blocks(c.1))
            && !chars.windows(2).any(|c| rules.joins(c[0].1, c[1].1))
            && chars.iter().zip(shaped).all(|(&(at, index), glyph)| {
                faces[glyph.face as usize].font_id == self.font
                    && glyph.glyph_id != 0
                    && (glyph.y_offset, glyph.y_advance) == (0., 0.)
                    && glyph.start == shaped[0].start + at
                    && rules.has_glyph(index, glyph.glyph_id)
            })
            && shaped.first().is_some_and(|glyph| glyph.x_offset == 0.);
        if !is_simple {
            return;
        }
        let units = |em: f32| (em * self.units_per_em).round();
        let pairs = &mut self.pairs[usize::from(is_latin(word))];
        for (i, (&(_, index), glyph)) in chars.iter().zip(shaped).enumerate() {
            let advance = units(glyph.x_advance) - units(glyph.x_offset);
            let second = shaped.get(i + 1).map_or(0., |next| units(next.x_offset));
            let fits = |v: f32| v.abs() < f32::from(i16::MAX);
            if fits(advance) && fits(second) {
                let row = pairs.rows[index as usize]
                    .get_or_insert_with(|| Box::new([UNKNOWN; CHARS + 1]));
                row[chars.get(i + 1).map_or(END, |next| next.1) as usize] = Pair {
                    advance: advance as i16,
                    second: second as i16,
                };
                pairs.glyphs[index as usize] = glyph.glyph_id;
            }
        }
    }
    /// Whether the font could draw two characters in another way if they are next to each other.
    pub fn joins(&self, first: char, second: char) -> bool {
        match (char_index(first), char_index(second)) {
            (Some(first), Some(second)) => self.rules.joins(first, second),
            _ => true,
        }
    }
}

/// Whether a table can hold all characters of a text. They run from left to right, and none
/// combines with another.
pub fn is_simple(text: &str) -> bool {
    is_visible_ascii(text) || text.chars().all(|c| char_index(c).is_some())
}
/// Whether a text only has spaces and what ASCII can show. This looks at many bytes at once.
pub(crate) fn is_visible_ascii(text: &str) -> bool {
    (text.bytes()).fold(true, |all, b| all & (b' '..=b'~').contains(&b))
}
/// Whether a word has a letter that selects the font's rules for the Latin script.
fn is_latin(word: &str) -> bool {
    // Letters of ASCII, and of Latin-1 apart from the micro sign, multiplication and division.
    word.chars()
        .any(|c| matches!(c, 'a'..='z' | 'A'..='Z' | 'ª' | 'º' | 'À'..='Ö' | 'Ø'..='ö' | 'ø'..='ÿ'))
}
/// Whether a text only breaks after spaces, so that the rules of Unicode need not be asked. This is
/// so for letters and digits of ASCII, for a full stop or a comma that follows one, and for a minus
/// before a digit.
pub(crate) fn breaks_at_spaces(text: &str) -> bool {
    let mut before = b' ';
    let next = text.bytes().skip(1).chain([0]);
    text.bytes().zip(next).all(|(c, next)| {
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
/// The words of such a text, and whether each is a space.
pub(crate) fn split_at_spaces(text: &str) -> impl Iterator<Item = (Range<usize>, bool)> {
    let mut start = 0;
    std::iter::from_fn(move || {
        let rest = &text.as_bytes()[start..];
        let blank = *rest.first()? == b' ';
        let length = match blank {
            true => 1,
            false => rest.iter().position(|b| *b == b' ').unwrap_or(rest.len()),
        };
        let word = start..start + length;
        start = word.end;
        Some((word, blank))
    })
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
                if breaks_at_spaces(&text) {
                    plain += 1;
                    // The last of several spaces, or the end.
                    let words: Vec<_> = split_at_spaces(&text).collect();
                    let next = words.iter().skip(1).map(|word| word.1).chain([false]);
                    let last = |end| end == text.len();
                    let ends = (words.iter().zip(next))
                        .filter(|((word, blank), next)| last(word.end) || *blank && !next)
                        .map(|((word, _), _)| word.end);
                    let breaks = unicode_linebreak::linebreaks(&text).map(|(at, _)| at);
                    assert!(ends.eq(breaks), "{text:?}");
                }
            }
        }
        assert!(plain > 10_000);
    }
}
