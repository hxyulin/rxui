//! What the core needs from text layout.
pub use crate::rich::Span;
use crate::{
    icon::Icon,
    scene::{GlyphUpload, Kind},
    style::Ellipsis,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// How a text looks, as far as it changes glyphs and sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontStyle {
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

impl Default for FontStyle {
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
/// # extern crate rxui_core as rxui;
/// use rxui::FontFamily;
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
    /// Breaks lines, and cuts the last one if there are more. In a single line, line breaks of the
    /// text are spaces.
    Lines {
        /// The width.
        width: f32,
        /// The largest number of lines, at least one.
        lines: u32,
        /// Where the last line is cut.
        ellipsis: Ellipsis,
    },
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
    pub style: FontStyle,
    /// How it fits.
    pub fit: Fit,
    /// With [`Fit::Wrap`] and [`Fit::Lines`], the part of the free room of each line that is at its left. `None` is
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
            Fit::Wrap(width) | Fit::Lines { width, .. } if share > 0. => {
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
    fn measure(&mut self, text: &str, style: &FontStyle, fit: Fit) -> [f32; 2];
    /// Appends the glyphs of a text, for drawing at `raster_scale` physical per logical pixel,
    /// and returns its size. Spaces give no glyph.
    fn glyphs(
        &mut self,
        text: &str,
        style: &FontStyle,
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
        style: &FontStyle,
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
    /// Where the first line of a text stands, from its top. An empty text has the place that a first
    /// letter would have. This version says one font size below the top.
    fn baseline(&mut self, text: &RichText<'_>) -> f32 {
        text.style.size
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
    /// Appends the lines of a text with several styles, as [`Self::rich_glyphs`] draws them. See
    /// [`Self::caret_lines`]. This version ignores the styles.
    fn rich_caret_lines(&mut self, text: &RichText<'_>, out: &mut Vec<CaretLine>) {
        let share = text.share.unwrap_or(0.);
        self.caret_lines(text.text, &text.style, text.fit, share, out);
    }
    /// Appends the lines of a text with the places of their characters, as [`Self::glyphs`] draws
    /// them, or [`Self::aligned_glyphs`] if `share` is not zero. An ellipsis cuts nothing here, so
    /// the characters that it hides are at the end of the line.
    ///
    /// This version is slow and only right for text from left to right.
    fn caret_lines(
        &mut self,
        text: &str,
        style: &FontStyle,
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
    /// Whether a glyph had no room in the textures since the last call. The core then writes all glyphs
    /// again with the next change, because there may be room by then.
    fn take_missing(&mut self) -> bool {
        false
    }
    /// Increases when texels moved, so that all glyphs of all windows have to be written again.
    /// Each window compares it in its next frame. Until then, its last picture stays right.
    fn generation(&self) -> u32;
    /// Differs after a font was added or a family got another one, so that all texts have to be
    /// measured again.
    fn fonts(&mut self) -> u32 {
        0
    }
}
