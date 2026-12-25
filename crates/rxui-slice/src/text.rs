//! What the core needs from text layout.
use crate::scene::{GlyphUpload, Kind};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// How a text looks, as far as it changes glyphs and sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Size in logical pixels.
    pub size: f32,
    /// Distance between lines in logical pixels.
    pub line_height: f32,
    /// CSS weight, such as 400 or 700.
    pub weight: u16,
    /// All digits have the same width.
    pub tabular: bool,
}

/// How a text fits into a width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// One line of any width.
    Line,
    /// Breaks lines at this width.
    Wrap(f32),
    /// One line that ends with an ellipsis if it is wider.
    Ellipsis(f32),
}

/// One glyph of a text, ready for the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    /// Left, top, width and height in logical pixels from the top left of the text.
    pub rect: [f32; 4],
    /// Left, top, width and height in texels of its glyph texture.
    pub texels: [f32; 4],
    /// [`Kind::Glyph`] or [`Kind::ColorGlyph`].
    pub kind: Kind,
}

/// A place where a caret can be, and the character after it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Caret {
    /// The byte of the text.
    pub at: usize,
    /// Distance of the caret from the left of the text.
    pub x: f32,
    /// The other side of the character, which is to the left in text from right to left. At the end
    /// of a line, this is [`Self::x`].
    pub end: f32,
}
/// The characters of one line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaretLine {
    /// The bytes of the line, without a line break. A line that wraps ends where the next begins.
    pub range: Range<usize>,
    /// One for each character in the order of the text, and one for the end of the line.
    pub carets: Vec<Caret>,
}
impl CaretLine {
    /// Adds the caret at the end, and moves the line to where it is drawn.
    pub(crate) fn finish(&mut self, end: usize, fit: Fit, share: f32) {
        self.range.end = end;
        let x = self.carets.last().map_or(0., |c| c.end);
        self.carets.push(Caret { at: end, x, end: x });
        let sides = self.carets.iter().flat_map(|c| [c.x, c.end]);
        match fit {
            Fit::Wrap(width) if share > 0. => {
                let [left, right] = sides.fold([f32::INFINITY, f32::NEG_INFINITY], |s, x| {
                    [s[0].min(x), s[1].max(x)]
                });
                let by = ((width - (right - left)) * share).max(0.) - left;
                for caret in &mut self.carets {
                    (caret.x, caret.end) = (caret.x + by, caret.end + by);
                }
            }
            Fit::Ellipsis(width) => {
                for caret in &mut self.carets {
                    (caret.x, caret.end) = (caret.x.min(width), caret.end.min(width));
                }
            }
            _ => {}
        }
    }
}

/// Shapes text and keeps the glyph textures. One engine serves all windows of a thread.
pub trait TextEngine {
    /// Size of a text in logical pixels. It needs no glyph images.
    fn measure(&mut self, text: &str, style: &TextStyle, fit: Fit) -> [f32; 2];
    /// Appends the glyphs of a text, for drawing at `raster_scale` physical per logical pixel,
    /// and returns its size. Spaces give no glyph.
    fn glyphs(
        &mut self,
        text: &str,
        style: &TextStyle,
        fit: Fit,
        raster_scale: f32,
        out: &mut Vec<Glyph>,
    ) -> [f32; 2];
    /// Appends the glyphs of a text that breaks lines at `width`, as [`Self::glyphs`]. `share` is
    /// the part of the free room of each line that is at its left: 0.5 centers the lines, and 1
    /// aligns them to the right.
    ///
    /// This version moves all lines together, by the free room of the longest one.
    fn aligned_glyphs(
        &mut self,
        text: &str,
        style: &TextStyle,
        width: f32,
        share: f32,
        raster_scale: f32,
        out: &mut Vec<Glyph>,
    ) -> [f32; 2] {
        let first = out.len();
        let size = self.glyphs(text, style, Fit::Wrap(width), raster_scale, out);
        let by = ((width - size[0]) * share * raster_scale).round() / raster_scale;
        for glyph in &mut out[first..] {
            glyph.rect[0] += by.max(0.);
        }
        size
    }
    /// Appends the lines of a text with the places of their characters, as [`Self::glyphs`] draws
    /// them, or [`Self::aligned_glyphs`] if `share` is not zero. An ellipsis cuts nothing here, so
    /// the characters that it hides are at the end of the line.
    ///
    /// This version is slow and only right for text from left to right.
    fn caret_lines(
        &mut self,
        text: &str,
        style: &TextStyle,
        fit: Fit,
        share: f32,
        out: &mut Vec<CaretLine>,
    ) {
        let mut start = 0;
        let wraps = matches!(fit, Fit::Wrap(_));
        let paragraphs = text.split(|c| wraps && c == '\n');
        for paragraph in paragraphs {
            let mut line = CaretLine::default();
            (line.range, line.carets) = (start..start, Vec::new());
            let mut before = 1;
            for (at, part) in paragraph.grapheme_indices(true) {
                if wraps {
                    let height = self.measure(&paragraph[..at + part.len()], style, fit)[1];
                    let number = (height / style.line_height).round() as u32;
                    if number > before {
                        before = number;
                        let next = start + at..start + at;
                        line.finish(next.start, fit, share);
                        let carets = Vec::new();
                        out.push(std::mem::replace(
                            &mut line,
                            CaretLine {
                                range: next,
                                carets,
                            },
                        ));
                    }
                }
                let from = line.range.start - start;
                let [x, end] = [at, at + part.len()]
                    .map(|to| self.measure(&paragraph[from..to], style, Fit::Line)[0]);
                line.carets.push(Caret {
                    at: start + at,
                    x,
                    end,
                });
            }
            line.finish(start + paragraph.len(), fit, share);
            out.push(line);
            start += paragraph.len() + 1;
        }
    }
    /// Side length of the glyph textures.
    fn texture_size(&self) -> u32;
    /// Takes the glyph images that are new since the last call, for
    /// [`Backend::set_glyphs`](crate::scene::Backend::set_glyphs).
    fn take_uploads(&mut self) -> Vec<GlyphUpload>;
    /// Gives all glyph images again with the next [`Self::take_uploads`], for a new backend.
    fn upload_again(&mut self);
    /// Whether a glyph had no room in the textures since the last call. The core then writes all glyphs
    /// again with the next change, because there may be room by then.
    fn take_missing(&mut self) -> bool {
        false
    }
    /// Increases when texels moved, so that all glyphs of all windows have to be written again.
    /// Each window compares it in its next frame. Until then, its last picture stays right.
    fn generation(&self) -> u32;
}
