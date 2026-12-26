//! Short text in one line and one font, which `rxui-text` mostly shapes with a table. So only the
//! last text is kept, and its glyphs need no layout.
use super::{
    Caret, FontStyle, Request,
    fonts::{Fonts, Set},
    images::{Face, Images, Pen},
};

/// Longer text is likely to wrap.
const MAX_LEN: usize = 256;

/// Styles to keep. When there are more, all go. A font can look different in each size.
const MAX_STYLES: usize = 64;

/// The styles of text, and the last text.
#[derive(Debug, Default)]
pub(super) struct Simple {
    /// Which fonts shape text of a style.
    styles: Vec<(Request, Set, rxui_text::AttrsList)>,
    line: rxui_text::ShapeLine,
    /// What `line` holds: a text and the index of its style.
    text: String,
    style: Option<usize>,
}

/// One shaped line in a single face.
pub(super) struct Run<'a> {
    line: &'a rxui_text::ShapeLine,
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
        let request = fonts.request(style);
        let index = match self.styles.iter().position(|(key, ..)| *key == request) {
            Some(index) => index,
            None => {
                if self.styles.len() >= MAX_STYLES {
                    self.style = None;
                    self.styles.clear();
                }
                let (set, _) = fonts.face(style);
                let attrs = rxui_text::AttrsList::new(&fonts.attrs(style));
                self.styles.push((request, set, attrs));
                self.styles.len() - 1
            }
        };
        if self.style != Some(index) || self.text != text {
            self.style = None;
            if !rxui_text::is_simple(text) {
                return None;
            }
            let (_, set, attrs) = &self.styles[index];
            self.line.shape(fonts.set(*set), text, attrs, 8);
            // Another font can have another height, and vertical offsets are rare.
            let is_plain = self.line.faces().len() == 1
                && (self.line.glyphs().iter())
                    .all(|g| g.glyph_id != 0 && (g.y_offset, g.y_advance) == (0., 0.));
            if !is_plain {
                return None;
            }
            self.text.clear();
            self.text.push_str(text);
            self.style = Some(index);
        }
        Some(Run { line: &self.line })
    }
}

impl Run<'_> {
    /// The width of each word and whether it is a space.
    fn word_widths(&self, size: f32) -> impl Iterator<Item = (f32, bool)> {
        self.line.words().map(move |(glyphs, blank)| {
            let width = glyphs.iter().fold(0., |sum, g| sum + size * g.x_advance);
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
        if text.chars().count() != self.line.glyphs().len() {
            return false;
        }
        let mut x = 0.;
        for ((at, _), glyph) in text.char_indices().zip(self.line.glyphs()) {
            let end = x + size * glyph.x_advance;
            out.push(Caret { at, x, end });
            x = end;
        }
        true
    }
    pub fn draw(
        &self,
        style: &FontStyle,
        width: f32,
        images: &mut Images,
        fonts: &mut Fonts,
        pen: &mut Pen<'_>,
    ) {
        let used = self.line.faces()[0];
        let face = Face {
            font: used.font_id,
            instance: used.instance,
            italic: used.fake_italic,
            size: (style.size * pen.scale).to_bits(),
        };
        let ascent = (style.size * used.ascent).max(0.);
        let descent = (style.size * used.descent).max(0.);
        let baseline = (style.line_height - (ascent + descent)) / 2. + ascent;
        let mut line = images.line(face, baseline, pen.scale);
        let mut x = pen.start_of_line(width);
        pen.out.reserve(self.line.glyphs().len());
        for glyph in self.line.glyphs() {
            let left = x + style.size * glyph.x_offset;
            images.draw_in_line(fonts, &mut line, glyph.glyph_id, left, pen.out);
            x += style.size * glyph.x_advance;
        }
    }
}
