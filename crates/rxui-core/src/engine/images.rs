//! Glyph images: draws them, keeps them in the textures, and places them on the pixel grid.
use super::{atlas::Atlas, drawn};
use crate::{
    icon::Icon,
    scene::{GlyphTexture, GlyphUpload, Kind},
    text::Glyph,
};
use rustc_hash::FxHashMap;
use swash::{
    scale::{Render, ScaleContext, Source, StrikeWith, image::Content},
    zeno,
};

const FIRST_SIZE: u32 = 512;
/// Every GPU that wgpu supports by default has textures of twice this size.
const LAST_SIZE: u32 = 4096;
/// Larger glyphs are drawn at this size and scaled.
const MAX_RASTER: f32 = 512.;

/// Where glyphs go.
#[derive(Debug)]
pub(super) struct Pen<'a> {
    /// Physical per logical pixel.
    pub scale: f32,
    pub out: &'a mut Vec<Glyph>,
    /// The width for the lines, and the part of the free room that is at their left.
    pub aligned: Option<(f32, f32)>,
}
impl Pen<'_> {
    /// Where a line of some width starts, on a whole physical pixel.
    pub fn start_of_line(&self, width: f32) -> f32 {
        self.aligned.map_or(0., |(room, share)| {
            ((room - width).max(0.) * share * self.scale).round() / self.scale
        })
    }
}

/// Font and size of consecutive glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Face {
    pub font: rxui_text::fontdb::ID,
    pub instance: rxui_text::Instance,
    pub italic: bool,
    /// Bits of the font size in physical pixels.
    pub size: u32,
}
impl Face {
    pub fn of(glyph: &rxui_text::LayoutGlyph, scale: f32) -> Self {
        Self {
            font: glyph.font_id,
            instance: glyph.instance,
            italic: glyph.fake_italic,
            size: (glyph.font_size * scale).to_bits(),
        }
    }
}

/// See [`Images::line`].
#[derive(Debug)]
pub(super) struct Line {
    face: Face,
    index: u32,
    /// Physical per logical pixel.
    scale: f32,
    /// In physical pixels.
    baseline: f32,
    /// See [`quarter`].
    quarter: (f32, u8),
}
/// A place in a texture, and the place of the image next to the origin of the glyph.
#[derive(Clone, Copy, Debug)]
struct Image {
    texels: [u16; 4],
    left: i16,
    top: i16,
    kind: Kind,
    /// Physical size of a texel, if the image has no phase and is not aligned to pixels.
    free: Option<f32>,
}

/// The same glyph in the same column often recurs across labels and log lines.
/// Retain its final rectangle, including the exact rounding at this origin.
#[derive(Debug, Clone, Copy)]
struct Positioned {
    face: u32,
    glyph: u16,
    origin: [f32; 2],
    scale: f32,
    placed: Glyph,
}
const POSITIONS: usize = 1024;

/// All glyph images.
#[derive(Debug)]
pub(super) struct Images {
    mask: Atlas,
    color: Atlas,
    size: u32,
    generation: u32,
    /// The textures were emptied since the last upload. They are not emptied twice for one
    /// frame, because its first glyphs would then be lost.
    cleared: bool,
    faces: FxHashMap<Face, u32>,
    last: Option<(Face, u32)>,
    /// By face, glyph and phase. `None` for a glyph without an image.
    images: FxHashMap<u64, Option<Image>>,
    positions: Vec<Option<Positioned>>,
    /// By icon and size in physical pixels.
    icons: FxHashMap<(Icon, u32), Option<Image>>,
    /// By the image that has the shadow, with whether it is in the texture for colors, its place in the texture, and by blur and spread in
    /// 64ths of a texel.
    shadows: FxHashMap<(bool, [u16; 2], [u32; 2]), Option<Image>>,
    raster: Raster,
    /// Those of `images` that had no room. They get another chance after the next upload.
    without_room: Vec<u64>,
    is_missing: bool,
    has_warned: bool,
}
/// The textures have no room for an image.
struct NoRoom;
impl Default for Images {
    fn default() -> Self {
        Self::with_size(FIRST_SIZE)
    }
}
/// A face in the high half, then the glyph, then the phase.
fn key(face: u32, glyph: u16, phase: u8) -> u64 {
    u64::from(face) << 32 | u64::from(glyph) << 8 | u64::from(phase)
}
/// Whole pixel and quarter of a position, rounded as in 0.2: half of a quarter goes up, so
/// that a text looks the same when it moves by whole pixels.
#[inline]
fn quarter(position: f32) -> (f32, u8) {
    let quantized = (f64::from(position) * 4. + 0.5).floor() * 0.25;
    let pixel = quantized.floor();
    (pixel as f32, ((quantized - pixel) * 4.) as u8)
}
impl Images {
    pub fn with_size(size: u32) -> Self {
        Self {
            mask: Atlas::new(GlyphTexture::Mask, size),
            color: Atlas::new(GlyphTexture::Color, size),
            size,
            generation: 0,
            cleared: false,
            faces: FxHashMap::default(),
            last: None,
            images: FxHashMap::default(),
            positions: Vec::new(),
            icons: FxHashMap::default(),
            shadows: FxHashMap::default(),
            raster: Raster::default(),
            without_room: Vec::new(),
            is_missing: false,
            has_warned: false,
        }
    }
    pub fn texture_size(&self) -> u32 {
        self.size
    }
    pub fn generation(&self) -> u32 {
        self.generation
    }
    pub fn upload_again(&mut self) {
        self.mask.upload_again();
        self.color.upload_again();
    }
    pub fn take_uploads(&mut self) -> Vec<GlyphUpload> {
        self.cleared = false;
        self.raster.shapes.clear();
        for key in self.without_room.drain(..) {
            self.images.remove(&key);
        }
        let atlases = [&mut self.mask, &mut self.color];
        atlases.into_iter().filter_map(Atlas::take_upload).collect()
    }
    pub fn take_missing(&mut self) -> bool {
        std::mem::take(&mut self.is_missing)
    }
    fn face(&mut self, face: Face) -> u32 {
        if let Some((last, index)) = self.last
            && last == face
        {
            return index;
        }
        let next = self.faces.len() as u32;
        let index = *self.faces.entry(face).or_insert(next);
        self.last = Some((face, index));
        index
    }
    /// Appends a glyph whose origin is at a position in logical pixels.
    #[inline]
    pub fn draw(
        &mut self,
        fonts: &mut super::fonts::Fonts,
        face: Face,
        glyph: u16,
        position: [f32; 2],
        pen: &mut Pen<'_>,
    ) {
        let mut line = self.line(face, position[1], pen.scale);
        self.draw_in_line(fonts, &mut line, glyph, position[0], pen.out);
    }
    /// What all glyphs of one face at one height share. `baseline` is in logical pixels.
    #[inline]
    pub fn line(&mut self, face: Face, baseline: f32, scale: f32) -> Line {
        Line {
            face,
            index: self.face(face),
            scale,
            baseline: baseline * scale,
            quarter: quarter(baseline * scale),
        }
    }
    /// Appends a glyph whose origin is this far to the right, in logical pixels.
    #[inline]
    pub fn draw_in_line(
        &mut self,
        fonts: &mut super::fonts::Fonts,
        line: &mut Line,
        glyph: u16,
        left: f32,
        out: &mut Vec<Glyph>,
    ) {
        // Positions of mask glyphs are quantized just as in `quarter`.
        let normalized = (f64::from(left * line.scale) * 4. + 0.5).floor() as f32;
        let origin = [normalized, line.baseline];
        let hash = (normalized as i32 as u32) ^ (u32::from(glyph) << 12);
        let slot = (hash.wrapping_mul(0x9e37_79b1) >> (32 - POSITIONS.ilog2())) as usize;
        if let Some(Some(known)) = self.positions.get(slot)
            && known.face == line.index
            && known.glyph == glyph
            && known.origin == origin
            && known.scale == line.scale
        {
            out.push(known.placed);
            return;
        }
        self.place(fonts, line, glyph, left, (origin, slot), out);
    }
    #[inline(never)]
    fn place(
        &mut self,
        fonts: &mut super::fonts::Fonts,
        line: &mut Line,
        glyph: u16,
        left: f32,
        (origin, slot): ([f32; 2], usize),
        out: &mut Vec<Glyph>,
    ) {
        let (y, py) = line.quarter;
        let physical = [left * line.scale, line.baseline];
        let (x, px) = quarter(physical[0]);
        let image = match self.images.get(&key(line.index, glyph, px | py << 2)) {
            Some(image) => *image,
            None => {
                let image = self.load(fonts, line.face, glyph, [px, py]);
                // The faces can have got other numbers.
                line.index = self.face(line.face);
                image
            }
        };
        let Some(image) = image else {
            return;
        };
        let ([x, y], texel) = match image.free {
            None => ([x, y], 1.),
            Some(texel) => (physical, texel),
        };
        let inverse = 1. / line.scale;
        let texels = image.texels.map(f32::from);
        let rect = [
            (x + f32::from(image.left) * texel) * inverse,
            (y - f32::from(image.top) * texel) * inverse,
            texels[2] * texel * inverse,
            texels[3] * texel * inverse,
        ];
        if rect.iter().all(|v| v.is_finite()) {
            let placed = Glyph {
                rect,
                texels,
                kind: image.kind,
            };
            if image.free.is_none() && x.abs() < 1e6 && y.abs() < 1e6 {
                if self.positions.is_empty() {
                    self.positions.resize(POSITIONS, None);
                }
                self.positions[slot] = Some(Positioned {
                    face: line.index,
                    glyph,
                    origin,
                    scale: line.scale,
                    placed,
                });
            }
            out.push(placed);
        }
    }
    #[cold]
    fn load(
        &mut self,
        fonts: &mut super::fonts::Fonts,
        face: Face,
        glyph: u16,
        [px, py]: [u8; 2],
    ) -> Option<Image> {
        let size = f32::from_bits(face.size);
        let phase = (size <= MAX_RASTER).then_some([px, py]);
        let font = fonts.font(face.font, face.instance);
        let drawn = font.and_then(|font| {
            let aligned = phase.map(|phase| self.raster.draw(&font, face, size, phase, glyph));
            match aligned {
                Some(Drawn::Image(image)) => Some((image, None)),
                Some(Drawn::Blank) => None,
                // A color glyph or a bitmap has no phase. As in 0.2, sizes that differ
                // by less than a quarter pixel share an image.
                Some(Drawn::Unaligned) | None => {
                    let raster = ((size * 4.).round() / 4.).clamp(0.25, MAX_RASTER);
                    let image = self.raster.draw_free(&font, face, raster, glyph)?;
                    Some((image, Some(size / raster)))
                }
            }
        });
        let image = drawn.map_or(Ok(None), |(image, free)| self.store(&image, free));
        // The textures may have been emptied, and the faces with them.
        let index = self.face(face);
        let key = key(index, glyph, px | py << 2);
        let image = image.unwrap_or_else(|NoRoom| {
            self.without_room.push(key);
            self.miss()
        });
        self.images.insert(key, image);
        image
    }
    /// Notes that an image had no room. What it belongs to is written again in the next frame.
    fn miss<T>(&mut self) -> Option<T> {
        self.is_missing = true;
        if !std::mem::replace(&mut self.has_warned, true) {
            log::warn!(
                "a glyph is not shown, because the glyphs of one frame need more than a texture of \
                 {LAST_SIZE} by {LAST_SIZE} pixels"
            );
        }
        None
    }
    pub fn icon(&mut self, icon: Icon, size: f32, scale: f32) -> Option<Glyph> {
        let pixels = (size * scale).round().max(1.);
        let drawn = pixels.min(MAX_RASTER);
        let key = (icon, drawn as u32);
        let image = match self.icons.get(&key) {
            Some(image) => *image,
            None => {
                let image = drawn::icon(icon, drawn);
                match self.store(&image, None) {
                    Ok(image) => *self.icons.entry(key).insert_entry(image).get(),
                    Err(NoRoom) => return self.miss(),
                }
            }
        }?;
        let texel = pixels / drawn / scale;
        let texels = image.texels.map(f32::from);
        Some(Glyph {
            rect: [
                f32::from(image.left) * texel,
                f32::from(image.top) * texel,
                texels[2] * texel,
                texels[3] * texel,
            ],
            texels,
            kind: image.kind,
        })
    }
    /// The shadow of an image that is in a texture.
    pub fn shadow(&mut self, glyph: &Glyph, blur: f32, spread: f32) -> Option<Glyph> {
        let [x, y, width, height] = glyph.texels.map(|v| v as usize);
        let texel = glyph.rect[2] / glyph.texels[2];
        let steps = [blur, spread].map(|v| (v.max(0.) / texel * 64.).round() as u32);
        let key = (glyph.kind == Kind::ColorGlyph, [x as u16, y as u16], steps);
        let image = match self.shadows.get(&key) {
            Some(image) => *image,
            None => {
                let atlas = match glyph.kind {
                    Kind::ColorGlyph => &self.color,
                    _ => &self.mask,
                };
                let texels = atlas.coverage([x, y, width, height]);
                let [blur, spread] = steps.map(|v| v as f32 / 64.);
                let image = drawn::shadow(&texels, [width, height], blur / 2., spread);
                let generation = self.generation;
                let image = match image.map_or(Ok(None), |image| self.store(&image, None)) {
                    Ok(image) => image,
                    Err(NoRoom) => return self.miss(),
                };
                if self.generation != generation {
                    // The glyph is gone too, so the whole frame is written again.
                    return None;
                }
                self.shadows.insert(key, image);
                image
            }
        }?;
        let texels = image.texels.map(f32::from);
        Some(Glyph {
            rect: [
                glyph.rect[0] + f32::from(image.left) * texel,
                glyph.rect[1] + f32::from(image.top) * texel,
                texels[2] * texel,
                texels[3] * texel,
            ],
            texels,
            kind: image.kind,
        })
    }
    fn store(
        &mut self,
        image: &swash::scale::image::Image,
        free: Option<f32>,
    ) -> Result<Option<Image>, NoRoom> {
        let place = image.placement;
        let size = [place.width, place.height];
        // Some fonts have an outline for the space that covers nothing.
        if size.iter().any(|&v| v + 2 > LAST_SIZE) || image.data.iter().all(|&v| v == 0) {
            return Ok(None);
        }
        let color = image.content == Content::Color;
        let at = loop {
            let atlas = if color {
                &mut self.color
            } else {
                &mut self.mask
            };
            if let Some(at) = atlas.place(size, &image.data) {
                break at;
            }
            if self.size < LAST_SIZE {
                self.size *= 2;
                self.mask.grow(self.size);
                self.color.grow(self.size);
            } else if !self.cleared {
                self.cleared = true;
                self.generation += 1;
                self.mask.clear();
                self.color.clear();
                self.images.clear();
                self.positions.clear();
                self.icons.clear();
                self.shadows.clear();
                self.faces.clear();
                self.without_room.clear();
                self.last = None;
            } else {
                return Err(NoRoom);
            }
        };
        let (Ok(left), Ok(top)) = (place.left.try_into(), place.top.try_into()) else {
            return Ok(None);
        };
        Ok(Some(Image {
            // Textures have at most 4096 texels per side.
            texels: [at[0], at[1], size[0], size[1]].map(|v| v as u16),
            left,
            top,
            kind: if color { Kind::ColorGlyph } else { Kind::Glyph },
            free,
        }))
    }
}

enum Drawn {
    Image(swash::scale::image::Image),
    Blank,
    /// The glyph has a color or bitmap image, which cannot start at a part of a pixel.
    Unaligned,
}
/// What the images of a glyph at all parts of a pixel are drawn from.
enum Shape {
    Outline(swash::scale::outline::Outline),
    Blank,
    Unaligned,
}
/// Outlines to keep. When there are more, all go.
const MAX_SHAPES: usize = 512;

/// Draws glyphs with swash, as 0.2 does.
struct Raster {
    context: ScaleContext,
    keys: FxHashMap<rxui_text::fontdb::ID, swash::CacheKey>,
    /// Those of this frame. A letter has up to four images in a text, and its outline with the
    /// hints takes most of the time of each.
    shapes: FxHashMap<(Face, u16), Shape>,
    scratch: zeno::Scratch,
}
impl Default for Raster {
    fn default() -> Self {
        Self {
            context: ScaleContext::new(),
            keys: FxHashMap::default(),
            shapes: FxHashMap::default(),
            scratch: zeno::Scratch::new(),
        }
    }
}
impl std::fmt::Debug for Raster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Raster").finish_non_exhaustive()
    }
}
impl Raster {
    fn draw(
        &mut self,
        font: &rxui_text::Font,
        face: Face,
        size: f32,
        phase: [u8; 2],
        glyph: u16,
    ) -> Drawn {
        if !self.shapes.contains_key(&(face, glyph)) {
            if self.shapes.len() >= MAX_SHAPES {
                self.shapes.clear();
            }
            let shape = self.shape(font, face, size, glyph);
            self.shapes.insert((face, glyph), shape);
        }
        let outline = match &self.shapes[&(face, glyph)] {
            Shape::Outline(outline) => outline,
            Shape::Blank => return Drawn::Blank,
            Shape::Unaligned => return Drawn::Unaligned,
        };
        // As in `Render`, which would make the outline again.
        let [x, y] = phase.map(|quarter| f32::from(quarter) * 0.25);
        let mut image = swash::scale::image::Image::new();
        image.content = Content::Mask;
        image.source = Source::Outline;
        let data = &mut image.data;
        image.placement = zeno::Mask::with_scratch(outline.path(), &mut self.scratch)
            .format(zeno::Format::Alpha)
            .origin(zeno::Origin::BottomLeft)
            .offset(zeno::Vector::new(x, y))
            .render_offset(zeno::Vector::new(x, y))
            .inspect(|format, w, h| data.resize(format.buffer_size(w, h), 0))
            .render_into(&mut data[..], None);
        match image.placement.width == 0 || image.placement.height == 0 {
            true => Drawn::Blank,
            false => Drawn::Image(image),
        }
    }
    fn shape(&mut self, font: &rxui_text::Font, face: Face, size: f32, glyph: u16) -> Shape {
        let font_ref = font.as_swash();
        let ppem = size as u16;
        let mut scaler = scaler(&mut self.context, &mut self.keys, font, face, size);
        if scaler.scale_color_outline(glyph).is_some()
            || (font_ref.color_strikes())
                .find_by_nearest_ppem(ppem, glyph)
                .is_some()
        {
            return Shape::Unaligned;
        }
        let Some(mut outline) = scaler.scale_outline(glyph) else {
            let strike = font_ref.alpha_strikes().find_by_nearest_ppem(ppem, glyph);
            return match strike {
                Some(_) => Shape::Unaligned,
                None => Shape::Blank,
            };
        };
        if face.italic {
            outline.transform(&slant());
        }
        Shape::Outline(outline)
    }
    fn draw_free(
        &mut self,
        font: &rxui_text::Font,
        face: Face,
        size: f32,
        glyph: u16,
    ) -> Option<swash::scale::image::Image> {
        let mut scaler = scaler(&mut self.context, &mut self.keys, font, face, size);
        let mut image = render(&mut scaler, face, glyph)?;
        if image.content == Content::Color {
            premultiply(
                &mut image.data,
                matches!(image.source, Source::ColorOutline(_)),
            );
        }
        Some(image)
    }
}
fn scaler<'a>(
    context: &'a mut ScaleContext,
    keys: &mut FxHashMap<rxui_text::fontdb::ID, swash::CacheKey>,
    font: &'a rxui_text::Font,
    face: Face,
    size: f32,
) -> swash::scale::Scaler<'a> {
    let mut font = font.as_swash();
    font.key = *keys.entry(face.font).or_default();
    let coords = font.variations().normalized_coords(
        face.instance
            .axes()
            .map(|(tag, value)| (swash::Tag::from_be_bytes(tag), value)),
    );
    context
        .builder(font)
        .size(size)
        .hint(true)
        .normalized_coords(coords)
        .build()
}
/// For a font without an italic face.
fn slant() -> zeno::Transform {
    zeno::Transform::skew(
        zeno::Angle::from_degrees(14.),
        zeno::Angle::from_degrees(0.),
    )
}
fn render(
    scaler: &mut swash::scale::Scaler<'_>,
    face: Face,
    glyph: u16,
) -> Option<swash::scale::image::Image> {
    let mut render = Render::new(&[
        Source::ColorOutline(0),
        Source::ColorBitmap(StrikeWith::BestFit),
        Source::Outline,
        Source::Bitmap(StrikeWith::BestFit),
    ]);
    render.format(zeno::Format::Alpha);
    if face.italic {
        render.transform(Some(slant()));
    }
    let image = render.render(scaler, glyph)?;
    let empty = image.placement.width == 0 || image.placement.height == 0;
    (!empty && image.content != Content::SubpixelMask).then_some(image)
}

/// Multiplies linear light by alpha, and stores the result as sRGB. The texture then gives
/// linear premultiplied color. 0.2 stores the linear values in 8 bits, which is less exact in
/// dark colors.
fn premultiply(data: &mut [u8], premultiplied: bool) {
    for texel in data.as_chunks_mut::<4>().0 {
        let alpha = f32::from(texel[3]) / 255.;
        for channel in &mut texel[..3] {
            let mut s = f32::from(*channel) / 255.;
            if premultiplied {
                s = if alpha > 0. { (s / alpha).min(1.) } else { 0. };
            }
            let linear = if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            } * alpha;
            let encoded = if linear <= 0.003_130_8 {
                linear * 12.92
            } else {
                1.055 * linear.powf(1. / 2.4) - 0.055
            };
            *channel = (encoded * 255.).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::tests::engine,
        text::{Fit, FontStyle, TextEngine},
    };

    /// An outline that several images share gives those of `Render`, which makes its own for each.
    #[test]
    fn images_from_kept_outlines_are_those_of_swash() {
        let mut engine = engine();
        let style = FontStyle {
            size: 14.,
            line_height: 20.,
            ..FontStyle::default()
        };
        engine.glyphs("a", &style, Fit::Line, 2., &mut Vec::new());
        let (upright, _) = engine.images.last.unwrap();
        let font = engine.fonts.font(upright.font, upright.instance).unwrap();
        let mut raster = Raster::default();
        let mut drawn = 0;
        for (italic, size) in [(false, 28f32), (true, 28.), (false, 11.5)] {
            let face = Face {
                italic,
                size: size.to_bits(),
                ..upright
            };
            for (glyph, phase) in (0..120).flat_map(|g| (0..16).map(move |p| (g, [p % 4, p / 4]))) {
                let mut scaler = scaler(&mut raster.context, &mut raster.keys, &font, face, size);
                let sources = [Source::Outline];
                let mut render = Render::new(&sources);
                render.format(zeno::Format::Alpha);
                let [x, y] = phase.map(|quarter| f32::from(quarter) * 0.25);
                render.offset(zeno::Vector::new(x, y));
                render.transform(italic.then(slant));
                let expected = render.render(&mut scaler, glyph);
                let expected = expected.filter(|i| i.placement.width > 0 && i.placement.height > 0);
                match (raster.draw(&font, face, size, phase, glyph), expected) {
                    (Drawn::Image(image), Some(expected)) => {
                        let places = [image.placement, expected.placement]
                            .map(|p| (p.left, p.top, p.width, p.height));
                        assert_eq!(places[0], places[1], "{glyph} {phase:?}");
                        assert!(image.data == expected.data, "{glyph} {phase:?}");
                        drawn += 1;
                    }
                    (Drawn::Blank, None) => {}
                    _ => panic!("only one of them draws {glyph} at {phase:?}"),
                }
            }
        }
        assert!(drawn > 4000, "{drawn}");
    }
}
