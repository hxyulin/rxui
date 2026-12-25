//! What the core needs from text layout.
use crate::scene::{GlyphUpload, Kind};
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
    /// Appends the places where a caret can be in a text of one line: a byte of the text, and
    /// the distance from the left. The bytes increase, and the last one is the length.
    ///
    /// This version is slow and only right for text from left to right.
    fn carets(&mut self, text: &str, style: &TextStyle, out: &mut Vec<(usize, f32)>) {
        let ends = text.grapheme_indices(true).map(|(at, _)| at);
        for at in ends.chain([text.len()]) {
            out.push((at, self.measure(&text[..at], style, Fit::Line)[0]));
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
