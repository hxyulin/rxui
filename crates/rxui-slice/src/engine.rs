//! A [`TextEngine`] on cosmic-text and swash, which gives the same glyphs as RXUI 0.2.
//!
//! Short text in Latin letters takes its glyphs from a table that the shaper fills once; see
//! `simple`. Other text is shaped by cosmic-text, and the result is kept without its size and
//! width. Glyph images are drawn for quarter pixels and kept in two textures.
mod atlas;
mod drawn;
mod families;
mod images;
mod rich;
mod shaped;
mod simple;

// The rules that decide which text can use the table are the file of 0.2, unchanged.
#[path = "../../rxui-draw/src/text/font_rules.rs"]
mod font_rules;

use crate::{
    icon::Icon,
    scene::GlyphUpload,
    text::{FontFamily, Fit, Glyph, RichText, TextEngine, TextPart, TextStyle},
};
use cosmic_text as cosmic;
use families::Families;
pub(crate) use families::add_font;
use images::{Images, Pen};
use shaped::ShapedLines;
use simple::Simple;
use std::borrow::Cow;
use unicode_segmentation::UnicodeSegmentation;

/// The font data has no face that can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidFontError;
impl std::fmt::Display for InvalidFontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("font data contains no usable faces")
    }
}
impl std::error::Error for InvalidFontError {}

/// Places where text was cut to add an ellipsis, by a hash of what decides it.
const MAX_CUTS: usize = 1024;

/// Fonts, shaped text and glyph images.
///
/// It starts without fonts. Text without a usable font has a height but no glyphs.
#[derive(Debug)]
pub struct Engine {
    fonts: cosmic::FontSystem,
    families: Families,
    /// Counts changes of the fonts.
    version: u32,
    /// How many of the fonts that were added later are here.
    added: usize,
    simple: Simple,
    shaped: ShapedLines,
    images: Images,
    cuts: rustc_hash::FxHashMap<u64, Cut>,
    rich: rustc_hash::FxHashMap<u64, rich::Shaped>,
    scratch: cosmic::ShapeBuffer,
    laid: Vec<cosmic::LayoutLine>,
}
#[derive(Debug)]
struct Cut {
    text: Box<str>,
    /// Bytes shown before the ellipsis, or `None` if not even the ellipsis fits.
    shown: Option<usize>,
}
impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}
impl Engine {
    /// Creates an engine without fonts.
    pub fn new() -> Self {
        Self {
            fonts: cosmic::FontSystem::new_with_locale_and_db(
                "en-US".into(),
                cosmic::fontdb::Database::new(),
            ),
            families: Families::default(),
            version: 1,
            added: 0,
            simple: Simple::default(),
            shaped: ShapedLines::default(),
            images: Images::default(),
            cuts: Default::default(),
            rich: Default::default(),
            scratch: Default::default(),
            laid: Vec::new(),
        }
    }
    /// Adds the faces of a font file. All text has to be measured again.
    ///
    /// # Errors
    ///
    /// Fails if no face can be used. The engine stays as it was.
    pub fn load_font(&mut self, data: Vec<u8>) -> Result<(), InvalidFontError> {
        let mut db = self.fonts.db().clone();
        let faces = db.load_font_source(cosmic::fontdb::Source::Binary(std::sync::Arc::new(data)));
        if faces.is_empty() {
            return Err(InvalidFontError);
        }
        self.set_fonts(db);
        Ok(())
    }
    /// Adds the installed fonts. All text has to be measured again.
    pub fn load_system_fonts(&mut self) {
        let mut db = self.fonts.db().clone();
        db.load_system_fonts();
        self.set_fonts(db);
    }
    /// Selects the usual family of text. Same as [`Self::font_family`] with
    /// [`FontFamily::SANS_SERIF`].
    pub fn set_family(&mut self, family: impl Into<String>) {
        self.font_family(FontFamily::SANS_SERIF, [family]);
    }
    /// Selects the font of a family by its name. With several names, the first one with a font
    /// counts, also if that font comes later. All text has to be measured again.
    ///
    /// Without this, [`FontFamily::SANS_SERIF`] and [`FontFamily::MONOSPACE`] are the families that
    /// the system uses itself.
    pub fn font_family<S: Into<String>>(
        &mut self,
        family: FontFamily,
        names: impl IntoIterator<Item = S>,
    ) {
        let names = names.into_iter().map(Into::into).collect();
        self.families.set(family, names, self.fonts.db());
        self.forget_shaped();
    }
    fn set_fonts(&mut self, db: cosmic::fontdb::Database) {
        self.fonts = cosmic::FontSystem::new_with_locale_and_db("en-US".into(), db);
        self.families.find(self.fonts.db());
        self.forget_shaped();
    }
    fn forget_shaped(&mut self) {
        self.simple = Simple::default();
        self.shaped = ShapedLines::default();
        self.cuts.clear();
        self.rich.clear();
        self.version += 1;
    }

    /// Lays text out, and gives its glyphs to a pen if there is one.
    fn lay_out(
        &mut self,
        text: &str,
        style: &TextStyle,
        fit: Fit,
        mut pen: Option<Pen<'_>>,
    ) -> [f32; 2] {
        if text.is_empty() {
            return [0., style.line_height];
        }
        let text = match fit {
            Fit::Wrap(_) => Cow::Borrowed(text),
            Fit::Line | Fit::Ellipsis(_) => one_line(text),
        };
        if self.fonts.db().is_empty() {
            let lines = shaped::paragraphs(&text).count();
            return [0., lines as f32 * style.line_height];
        }
        let family = self.families.of(style.family);
        let limit = match fit {
            Fit::Line => f32::INFINITY,
            Fit::Wrap(width) | Fit::Ellipsis(width) => width,
        };
        if let Some(run) = self.simple.shape(&mut self.fonts, family, &text, style) {
            if run.fits(style.size, limit) {
                if let Some(pen) = &mut pen {
                    run.draw(style, &mut self.images, &mut self.fonts, pen);
                }
                return [run.width(style.size).max(0.), style.line_height];
            }
        } else if let Fit::Ellipsis(width) = fit {
            let size = self.shaped.lay_out(
                &mut self.fonts,
                family,
                &text,
                style,
                None,
                &mut self.images,
                None,
            );
            if size[0] <= width {
                return match pen {
                    Some(pen) => self.lay_out(&text, style, Fit::Line, Some(pen)),
                    None => size,
                };
            }
        }
        match fit {
            Fit::Ellipsis(width) => {
                let Some(shown) = self.cut(&text, style, width) else {
                    return [0., style.line_height];
                };
                let shown = [&text[..shown], "…"].concat();
                self.lay_out(&shown, style, Fit::Line, pen)
            }
            Fit::Line | Fit::Wrap(_) => self.shaped.lay_out(
                &mut self.fonts,
                family,
                &text,
                style,
                limit.is_finite().then_some(limit),
                &mut self.images,
                pen.as_mut(),
            ),
        }
    }
    /// How many bytes of a text that is too wide can stay before an ellipsis.
    fn cut(&mut self, text: &str, style: &TextStyle, width: f32) -> Option<usize> {
        use std::hash::{BuildHasher, Hash};
        let mut key = rustc_hash::FxBuildHasher.build_hasher();
        text.hash(&mut key);
        [style.size, width].map(f32::to_bits).hash(&mut key);
        request(style).hash(&mut key);
        let key = std::hash::Hasher::finish(&key);
        if let Some(cut) = self.cuts.get(&key)
            && *cut.text == *text
        {
            return cut.shown;
        }
        let ends: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).collect();
        // The largest number of graphemes that fits is in `low..high`, plus one.
        let (mut low, mut high) = (0, ends.len());
        let mut candidate = String::with_capacity(text.len() + 3);
        // Text is nearly as wide per grapheme everywhere, so the first guess is close.
        let mut guess = Some(ends.len() as f32 * width / self.natural_width(text, style).max(1.));
        while low < high {
            let at = guess
                .take()
                .map_or(low + (high - low) / 2, |guess| guess as usize)
                .clamp(low, high - 1);
            candidate.clear();
            candidate.push_str(&text[..ends[at]]);
            candidate.push('…');
            if self.natural_width(&candidate, style) <= width {
                low = at + 1;
            } else {
                high = at;
            }
        }
        let shown = low.checked_sub(1).map(|at| ends[at]);
        if self.cuts.len() >= MAX_CUTS {
            self.cuts.clear();
        }
        let text = text.into();
        self.cuts.insert(key, Cut { text, shown });
        shown
    }
    fn natural_width(&mut self, text: &str, style: &TextStyle) -> f32 {
        let family = self.families.of(style.family);
        match self.simple.shape(&mut self.fonts, family, text, style) {
            Some(run) => run.width(style.size),
            None => self.shaped.width(&mut self.fonts, family, text, style),
        }
    }
}

/// Text without line breaks, which become spaces.
fn one_line(text: &str) -> Cow<'_, str> {
    if text.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        let text = text.replace("\r\n", " ");
        text.replace(['\n', '\r', '\u{2028}', '\u{2029}'], " ")
            .into()
    } else {
        text.into()
    }
}

fn blank_line_break(c: char) -> char {
    match c {
        '\n' | '\r' | '\u{2028}' | '\u{2029}' => ' ',
        c => c,
    }
}

/// What decides the glyphs of a text, apart from its size.
type Request = (u16, FontFamily, bool, bool);
fn request(style: &TextStyle) -> Request {
    (style.weight, style.family, style.italic, style.tabular)
}
/// How cosmic-text finds the font of a style.
fn attrs<'a>(family: cosmic::Family<'a>, style: &TextStyle) -> cosmic::Attrs<'a> {
    let mut features = cosmic::FontFeatures::new();
    if style.tabular {
        features.set(cosmic::FeatureTag::new(b"tnum"), 1);
    }
    cosmic::Attrs::new()
        .family(family)
        .weight(cosmic::Weight(style.weight))
        .style(match style.italic {
            true => cosmic::Style::Italic,
            false => cosmic::Style::Normal,
        })
        .font_features(features)
}

fn usable(style: &TextStyle) -> bool {
    style.size.is_finite() && style.size > 0. && style.line_height.is_finite()
}

impl TextEngine for Engine {
    fn measure(&mut self, text: &str, style: &TextStyle, fit: Fit) -> [f32; 2] {
        if !usable(style) {
            return [0.; 2];
        }
        self.lay_out(text, style, fit, None)
    }
    fn glyphs(
        &mut self,
        text: &str,
        style: &TextStyle,
        fit: Fit,
        raster_scale: f32,
        out: &mut Vec<Glyph>,
    ) -> [f32; 2] {
        if !usable(style) || !raster_scale.is_finite() || raster_scale <= 0. {
            return self.measure(text, style, fit);
        }
        let pen = Pen {
            scale: raster_scale,
            out,
            aligned: None,
        };
        self.lay_out(text, style, fit, Some(pen))
    }
    fn aligned_glyphs(
        &mut self,
        text: &str,
        style: &TextStyle,
        width: f32,
        share: f32,
        raster_scale: f32,
        out: &mut Vec<Glyph>,
    ) -> [f32; 2] {
        // The sum of a text and its padding is rounded.
        let fit = Fit::Wrap(width + 0.01);
        if !usable(style) || !raster_scale.is_finite() || raster_scale <= 0. {
            return self.measure(text, style, fit);
        }
        let pen = Pen {
            scale: raster_scale,
            out,
            aligned: Some((width, share)),
        };
        self.lay_out(text, style, fit, Some(pen))
    }
    fn measure_rich(&mut self, text: &RichText<'_>) -> [f32; 2] {
        match usable(&text.style) {
            true => self.lay_out_rich(text, None),
            false => [0.; 2],
        }
    }
    fn rich_glyphs(
        &mut self,
        text: &RichText<'_>,
        raster_scale: f32,
        out: &mut Vec<Glyph>,
        parts: &mut Vec<TextPart>,
    ) -> [f32; 2] {
        if !usable(&text.style) || !raster_scale.is_finite() || raster_scale <= 0. {
            return self.measure_rich(text);
        }
        let width = match text.fit {
            Fit::Wrap(width) => width,
            _ => 0.,
        };
        let mut pen = Pen {
            scale: raster_scale,
            out,
            aligned: text.share.map(|share| (width, share)),
        };
        self.lay_out_rich(text, Some((&mut pen, parts)))
    }
    fn carets(&mut self, text: &str, style: &TextStyle, out: &mut Vec<(usize, f32)>) {
        let family = self.families.of(style.family);
        if text.is_empty() || !usable(style) || self.fonts.db().is_empty() {
            out.push((0, 0.));
            if !text.is_empty() {
                out.push((text.len(), 0.));
            }
            return;
        }
        // Line breaks become spaces of another length, which keep the number of characters.
        let line: Cow<'_, str> = match one_line(text) {
            Cow::Borrowed(text) => text.into(),
            Cow::Owned(_) => text.chars().map(blank_line_break).collect(),
        };
        let start = out.len();
        let simple = self.simple.shape(&mut self.fonts, family, &line, style);
        if !simple.is_some_and(|run| run.carets(&line, style.size, out)) {
            self.shaped
                .carets(&mut self.fonts, family, &line, style, out);
        }
        if line.len() != text.len() {
            let ends = text.char_indices().map(|c| c.0).chain([text.len()]);
            let mut both = line
                .char_indices()
                .map(|c| c.0)
                .chain([line.len()])
                .zip(ends);
            for caret in &mut out[start..] {
                caret.0 = both.find(|b| b.0 == caret.0).map_or(text.len(), |b| b.1);
            }
        }
    }
    fn icon(&mut self, icon: Icon, size: f32, raster_scale: f32) -> Option<Glyph> {
        let pixels = size * raster_scale;
        (pixels.is_finite() && pixels > 0.).then(|| self.images.icon(icon, size, raster_scale))?
    }
    fn shadow(&mut self, glyph: &Glyph, blur: f32, spread: f32) -> Option<Glyph> {
        self.images.shadow(glyph, blur, spread)
    }
    fn texture_size(&self) -> u32 {
        self.images.texture_size()
    }
    fn take_uploads(&mut self) -> Vec<GlyphUpload> {
        self.images.take_uploads()
    }
    fn upload_again(&mut self) {
        self.images.upload_again();
    }
    fn generation(&self) -> u32 {
        self.images.generation()
    }
    fn fonts(&mut self) -> u32 {
        if self.added != families::added() {
            for font in families::added_after(self.added) {
                self.load_font(font).expect("it was checked before");
            }
            self.added = families::added();
        }
        self.version
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
