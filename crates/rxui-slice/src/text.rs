//! What the core needs from text layout.
pub use crate::rich::Span;
use crate::{
    icon::Icon,
    scene::{GlyphUpload, Kind},
};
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
    /// The font.
    pub family: FontFamily,
    /// Slanted. A font without such letters is slanted by the engine.
    pub italic: bool,
    /// All digits have the same width.
    pub tabular: bool,
}

impl Default for TextStyle {
    /// The usual text of a window, 13 pixels high.
    fn default() -> Self {
        Self {
            size: 13.,
            line_height: 18.,
            weight: 400,
            family: FontFamily::SANS_SERIF,
            italic: false,
            tabular: false,
        }
    }
}

/// A font family, whose font [`Engine::font_family`](crate::engine::Engine::font_family) selects.
///
/// ```
/// use rxui_slice::FontFamily;
///
/// const BRAND: FontFamily = FontFamily::own(0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontFamily(pub(crate) u16);
impl FontFamily {
    /// The usual font for text. By default it is one of the system.
    pub const SANS_SERIF: Self = Self(0);
    /// A font whose letters all have the same width.
    pub const MONOSPACE: Self = Self(1);
    /// A family of the application, which gives the numbers from 0 itself. Without a font, it
    /// looks like [`Self::SANS_SERIF`].
    pub const fn own(number: u16) -> Self {
        Self(number + 2)
    }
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

/// A text with several styles, and how it is laid out.
#[derive(Clone, Copy, Debug)]
pub struct RichText<'a> {
    /// The text.
    pub text: &'a str,
    /// Its parts from the start. What follows the last one has only `style`.
    pub spans: &'a [Span],
    /// The style of the text, which the spans change.
    pub style: TextStyle,
    /// How it fits.
    pub fit: Fit,
    /// With [`Fit::Wrap`], the part of the free room of each line that is at its left. `None` is
    /// for lines that start where their direction says.
    pub share: Option<f32>,
}
/// Glyphs next to each other in one line that belong to one span.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextPart {
    /// Which span. The number of the spans means what follows the last one.
    pub span: usize,
    /// Left, top, width and height in logical pixels from the top left of the text. The height
    /// is the one of the line.
    pub rect: [f32; 4],
    /// From the top of the text.
    pub baseline: f32,
    /// How many of the glyphs belong to this part and to those before it.
    pub glyphs: usize,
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
    /// Size of a text with several styles. This version ignores the styles.
    fn measure_rich(&mut self, text: &RichText<'_>) -> [f32; 2] {
        self.measure(text.text, &text.style, text.fit)
    }
    /// Appends the glyphs of a text with several styles as [`Self::glyphs`], and its parts.
    ///
    /// This version ignores the styles, and its links have no place.
    fn rich_glyphs(
        &mut self,
        text: &RichText<'_>,
        raster_scale: f32,
        out: &mut Vec<Glyph>,
        parts: &mut Vec<TextPart>,
    ) -> [f32; 2] {
        let first = out.len();
        let size = self.glyphs(text.text, &text.style, text.fit, raster_scale, out);
        parts.push(TextPart {
            span: text.spans.len(),
            rect: [0., 0., size[0], size[1]],
            baseline: text.style.size,
            glyphs: out.len() - first,
        });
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
    /// The image of an icon in a square of this size, whose top left is a whole physical pixel.
    /// Nothing for an engine without icons.
    fn icon(&mut self, _icon: Icon, _size: f32, _raster_scale: f32) -> Option<Glyph> {
        None
    }
    /// The shadow of a glyph or an icon that this engine gave in the same frame, wider by `spread`
    /// and with a soft edge of `blur` as in CSS, both in logical pixels. It lies directly below the
    /// glyph. Nothing for an engine without shadows of text.
    fn shadow(&mut self, _glyph: &Glyph, _blur: f32, _spread: f32) -> Option<Glyph> {
        None
    }
    /// Side length of the glyph textures.
    fn texture_size(&self) -> u32;
    /// Takes the glyph images that are new since the last call, for
    /// [`Backend::set_glyphs`](crate::scene::Backend::set_glyphs).
    fn take_uploads(&mut self) -> Vec<GlyphUpload>;
    /// Gives all glyph images again with the next [`Self::take_uploads`], for a new backend.
    fn upload_again(&mut self);
    /// Increases when texels moved, so that all glyphs of all windows have to be written again.
    /// Each window compares it in its next frame. Until then, its last picture stays right.
    fn generation(&self) -> u32;
    /// Differs after a font was added or a family got another one, so that all texts have to be
    /// measured again.
    fn fonts(&mut self) -> u32 {
        0
    }
}
