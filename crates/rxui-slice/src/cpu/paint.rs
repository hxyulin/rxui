//! Draws the entries of a scene that touch an area.
use super::{
    Format, Stock,
    area::Area,
    kernel,
    light::{Ink, Light, ONE, part, share},
    scene::{CpuScene, Found},
    shape::{Image, Shape, kind, space},
    video::{VideoPlace, VideoRows},
};
use crate::scene::{Kind, VideoId};

/// Rows of a target.
pub(super) struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    /// Pixels from one row to the next.
    pub stride: usize,
    /// The row that `pixels` start with.
    pub top: i32,
    pub format: Format,
}
impl Canvas<'_> {
    pub fn row(&mut self, y: i32, left: i32, right: i32) -> &mut [u32] {
        let start = (y - self.top) as usize * self.stride;
        &mut self.pixels[start + left as usize..start + right as usize]
    }
    /// Brings red, green and blue into the order of the target.
    pub fn ordered<T: Copy>(&self, [r, g, b, a]: [T; 4]) -> [T; 4] {
        match self.format {
            Format::Rgba => [r, g, b, a],
            Format::Bgra => [b, g, r, a],
        }
    }
}

/// An area is drawn in parts of so many rows, so that all layers of a part stay in the cache.
const PART: i32 = 64;
/// With fewer pixels, a table for each value of a channel is more work than it saves.
const MANY: usize = 2000;
/// Kept tables for glyphs.
const TABLES: usize = 24;

/// The pixels of one text color on one background, for each coverage.
#[derive(Debug)]
struct GlyphTable {
    ink: Ink,
    under: u32,
    pixels: Box<[u32; 256]>,
}
/// Memory that is used again for the next area.
#[derive(Debug, Default)]
pub(super) struct Painter {
    hits: Vec<Hit>,
    tables: Vec<GlyphTable>,
    /// The table of the last glyph, and the one to replace next.
    last: usize,
    next: usize,
    row: Vec<f32>,
    shares: Vec<u32>,
    pairs: Vec<[u32; 2]>,
    video: VideoRows,
}
#[derive(Clone, Copy, Debug)]
enum Hit {
    Instance(usize, Area),
    Video(VideoId, VideoPlace),
}

impl Painter {
    /// Draws all entries that touch an area.
    pub fn paint(&mut self, scene: &CpuScene, stock: &Stock, area: Area, canvas: &mut Canvas<'_>) {
        let Area([left, top, right, bottom]) = area;
        for start in (top..bottom).step_by(PART as usize) {
            let part = Area([left, start, right, bottom.min(start + PART)]);
            self.paint_part(scene, stock, part, canvas);
        }
    }
    fn paint_part(&mut self, scene: &CpuScene, stock: &Stock, area: Area, canvas: &mut Canvas<'_>) {
        let light = &stock.light;
        let mut hits = std::mem::take(&mut self.hits);
        hits.clear();
        let mut is_hidden = false;
        scene.look_up(area, |found| match found {
            Found::Instance(i, own) => {
                let own = own.and(area);
                if own == area && hides(scene, light, i, area) {
                    hits.clear();
                    is_hidden = true;
                }
                hits.push(Hit::Instance(i, own));
            }
            Found::Video(id, place) => hits.push(Hit::Video(id, *place)),
        });
        if !is_hidden {
            let back = Light::of_theme(scene.background);
            let back = light.mix(0, &canvas.ordered(back.light), back.alpha);
            for y in area.0[1]..area.0[3] {
                canvas.row(y, area.0[0], area.0[2]).fill(back);
            }
        }
        for hit in &hits {
            match hit {
                Hit::Instance(i, area) => self.instance(scene, stock, *i, *area, canvas),
                Hit::Video(id, place) => {
                    if let Some(picture) = stock.videos.get(id) {
                        let area = place.area.and(area);
                        self.video.paint(picture, place, light, area, canvas);
                    }
                }
            }
        }
        self.hits = hits;
    }
    fn instance(
        &mut self,
        scene: &CpuScene,
        stock: &Stock,
        index: usize,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        let Stock { light, glyphs, .. } = stock;
        let instance = &scene.instances[index];
        // An instance with an area has a place.
        let place = &scene.places[space(instance)];
        let ink = |paint| {
            let ink = light.ink(paint, &scene.inks);
            Ink {
                light: canvas.ordered(ink.light),
                alpha: part(ink.alpha, share(place.opacity)),
            }
        };
        let fill = ink(instance.color);
        match kind(instance) {
            Kind::Empty => {}
            Kind::Glyph => {
                let image = Image::new(instance, place);
                let at = [instance.shape[0], instance.shape[1]];
                if image.exact {
                    self.glyph(stock, &image, at, fill, area, canvas);
                } else if !glyphs.mask.is_empty() {
                    let texels = Texels::new(&glyphs.mask, glyphs.size, &image, instance.shape);
                    for y in area.0[1]..area.0[3] {
                        for (x, pixel) in (area.0[0]..).zip(canvas.row(y, area.0[0], area.0[2])) {
                            let [cover] = texels.at(x, y, |[v]| [u32::from(v) * 257]);
                            let share = part(fill.alpha, cover + cover / 65535);
                            *pixel = light.mix(*pixel, &fill.light, share);
                        }
                    }
                }
            }
            Kind::ColorGlyph => {
                if glyphs.color.is_empty() {
                    return;
                }
                let image = Image::new(instance, place);
                let texels = Texels::new(&glyphs.color, glyphs.size, &image, instance.shape);
                let decode = |[r, g, b, a]: [u8; 4]| {
                    let light = |v: u8| u32::from(light.decode[usize::from(v)]);
                    [light(r), light(g), light(b), u32::from(a) * 257]
                };
                for y in area.0[1]..area.0[3] {
                    for x in area.0[0]..area.0[2] {
                        let texel = canvas.ordered(texels.at(x, y, decode));
                        let texel = texel.map(|v| part(v, fill.alpha));
                        let pixel = &mut canvas.row(y, x, x + 1)[0];
                        *pixel = light.add(*pixel, &texel);
                    }
                }
            }
            Kind::Box | Kind::Shadow => {
                let Some(shape) = Shape::new(instance, place) else {
                    return;
                };
                if let Some(plain) = shape.plain() {
                    // The corners that are weaker than the rest get their color afterwards.
                    let weak = shape.weak_corners().filter(|[x, y]| area.has(*x, *y));
                    let weak: Vec<_> = weak
                        .map(|[x, y]| (x, y, canvas.row(y, x, x + 1)[0]))
                        .collect();
                    even(light, &fill, fill.alpha, plain.and(area), canvas);
                    for (x, y, under) in weak {
                        let share = part(fill.alpha, ONE / 4 * 3);
                        canvas.row(y, x, x + 1)[0] = light.mix(under, &fill.light, share);
                    }
                } else if shape.is_shadow {
                    self.shadow(light, &shape, &fill, area, canvas);
                } else {
                    let border = ink(instance.border_color);
                    self.rounded(light, &shape, [&fill, &border], area, canvas);
                }
            }
        }
    }
    fn shadow(
        &mut self,
        light: &Light,
        shape: &Shape,
        fill: &Ink,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        let Area([left, top, right, bottom]) = area;
        let [start, end] = shape.columns().map(|x| x.clamp(left, right));
        let rows = shape.rows();
        let alpha = fill.alpha as f32;
        let to_share = |cover: &f32| (cover.clamp(0., 1.) * alpha + 0.5) as u32;
        let mut middle = 0;
        let mut is_same = false;
        for y in top..bottom {
            // All rows between the corners are the same.
            if !(is_same && (rows[0]..rows[1]).contains(&y)) {
                self.shares.clear();
                for (from, to) in [(left, start), (end, right)] {
                    self.row.resize((to - from) as usize, 0.);
                    shape.shadow_row(y, from, &mut self.row);
                    self.shares.extend(self.row.iter().map(to_share));
                }
                let mut cover = [0.];
                shape.shadow_row(y, shape.columns()[0], &mut cover);
                middle = to_share(&cover[0]);
                is_same = (rows[0]..rows[1]).contains(&y);
            }
            let (before, after) = self.shares.split_at((start - left) as usize);
            kernel::mix_shares(light, canvas.row(y, left, start), &fill.light, before);
            kernel::mix_even(light, canvas.row(y, start, end), &fill.light, middle);
            kernel::mix_shares(light, canvas.row(y, end, right), &fill.light, after);
        }
    }
    /// A box that is not plain: with radii, a border, or edges between pixels.
    fn rounded(
        &mut self,
        light: &Light,
        shape: &Shape,
        [fill, border]: [&Ink; 2],
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        let Area([left, top, right, bottom]) = area;
        let [start, end] = shape.columns().map(|x| x.clamp(left, right));
        let rows = shape.rows();
        let alphas = [fill, border].map(|ink| ink.alpha as f32 / ONE as f32);
        let mut is_same = false;
        for y in top..bottom {
            let is_even = (rows[0]..rows[1]).contains(&y);
            if !(is_same && is_even) {
                self.pairs.clear();
                let columns = (left..start).chain(end..right);
                (self.pairs).extend(columns.map(|x| shape.shares(x, y, alphas)));
                is_same = is_even;
            }
            let (before, after) = self.pairs.split_at((start - left) as usize);
            for (from, pairs) in [(left, before), (end, after)] {
                let row = canvas.row(y, from, from + pairs.len() as i32);
                for (pixel, [inner, outer]) in row.iter_mut().zip(pairs) {
                    if inner | outer != 0 {
                        let layers = [(&fill.light, *inner), (&border.light, *outer)];
                        *pixel = light.layers(*pixel, layers);
                    }
                }
            }
            if is_even {
                continue;
            }
            let [inner, outer] = shape.shares(shape.columns()[0], y, alphas);
            if outer == 0 {
                kernel::mix_even(light, canvas.row(y, start, end), &fill.light, inner);
            } else {
                for pixel in canvas.row(y, start, end) {
                    let layers = [(&fill.light, inner), (&border.light, outer)];
                    *pixel = light.layers(*pixel, layers);
                }
            }
        }
        // The largest part is one area, which can be worth a table.
        let middle = Area([start, top.max(rows[0]), end, bottom.min(rows[1])]);
        even(light, fill, fill.alpha, middle, canvas);
    }
    /// A glyph image with one texel per pixel.
    fn glyph(
        &mut self,
        stock: &Stock,
        image: &Image,
        at: [f32; 2],
        ink: Ink,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        let Stock { light, glyphs, .. } = stock;
        if glyphs.mask.is_empty() || ink.alpha == 0 {
            return;
        }
        let Area([left, top, right, bottom]) = area;
        let [x, y] = [0, 1].map(|i| at[i] as i32 - image.low[i] as i32);
        let side = glyphs.size as i32;
        // The texture has no more texels than this.
        let inside = [left + x, top + y].iter().all(|v| *v >= 0);
        if !(inside && right + x <= side && bottom + y <= side) {
            return;
        }
        let table = self.table(light, ink, area, canvas);
        for row in top..bottom {
            let start = ((row + y) * side + left + x) as usize;
            let cover = &glyphs.mask[start..start + (right - left) as usize];
            kernel::glyph_row(light, canvas.row(row, left, right), cover, &ink, table);
        }
    }
    /// The table for a glyph whose background has one color, if that is so.
    fn table(
        &mut self,
        light: &Light,
        ink: Ink,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) -> Option<(u32, &[u32; 256])> {
        let Area([left, top, right, bottom]) = area;
        let first = canvas.row(top, left, right);
        let under = first[0];
        let is_it = |table: &GlyphTable| table.under == under && table.ink == ink;
        if !self.tables.get(self.last).is_some_and(is_it) {
            if let Some(at) = self.tables.iter().position(is_it) {
                self.last = at;
            } else {
                let is_even = first.iter().all(|p| *p == under)
                    && canvas
                        .row(bottom - 1, left, right)
                        .iter()
                        .all(|p| *p == under);
                if !is_even {
                    return None;
                }
                let pixel = |cover| light.mix(under, &ink.light, glyph_share(&ink, cover as u8));
                let table = GlyphTable {
                    ink,
                    under,
                    pixels: Box::new(std::array::from_fn(pixel)),
                };
                if self.tables.len() < TABLES {
                    self.last = self.tables.len();
                    self.tables.push(table);
                } else {
                    self.last = self.next;
                    self.next = (self.next + 1) % TABLES;
                    self.tables[self.last] = table;
                }
            }
        }
        Some((under, &self.tables[self.last].pixels))
    }
}
/// The share of a pixel that a texel covers.
#[inline(always)]
pub(super) fn glyph_share(ink: &Ink, cover: u8) -> u32 {
    (ink.alpha * u32::from(cover) + 127) / 255
}
/// Puts one color above all pixels of an area.
fn even(light: &Light, ink: &Ink, share: u32, area: Area, canvas: &mut Canvas<'_>) {
    if area.is_empty() || share == 0 {
        return;
    }
    let Area([left, top, right, bottom]) = area;
    if share < ONE && area.pixels() >= MANY {
        let map = kernel::Map::new(light, &ink.light, share);
        for y in top..bottom {
            kernel::map(light, canvas.row(y, left, right), &map);
        }
        return;
    }
    for y in top..bottom {
        kernel::mix_even(light, canvas.row(y, left, right), &ink.light, share);
    }
}
/// Whether an instance gives all pixels of an area one color that hides all below it.
fn hides(scene: &CpuScene, light: &Light, index: usize, area: Area) -> bool {
    let instance = &scene.instances[index];
    let place = &scene.places[space(instance)];
    kind(instance) == Kind::Box
        && place.opacity >= 1.
        && light.ink(instance.color, &scene.inks).alpha == ONE
        && Shape::new(instance, place).is_some_and(|s| !s.is_shadow && s.is_flat_in(area))
}

/// A part of a glyph texture with another size than its pixels, filtered as a GPU does it.
struct Texels<'a> {
    texels: &'a [u8],
    side: i32,
    low: [f32; 2],
    /// Texels per pixel.
    step: [f32; 2],
    first: [f32; 2],
}
impl<'a> Texels<'a> {
    fn new(texels: &'a [u8], side: usize, image: &Image, [x, y, w, h]: [f32; 4]) -> Self {
        Self {
            texels,
            side: side as i32,
            low: image.low,
            step: [w / image.size[0], h / image.size[1]],
            first: [x, y],
        }
    }
    /// The mean of four texels, after `decode` made light of their bytes.
    fn at<const N: usize, const M: usize>(
        &self,
        x: i32,
        y: i32,
        decode: impl Fn([u8; N]) -> [u32; M],
    ) -> [u32; M] {
        let [(x0, x1, right), (y0, y1, below)] = [(x, 0), (y, 1)].map(|(v, i)| {
            let texel = (v as f32 + 0.5 - self.low[i]) * self.step[i] + self.first[i] - 0.5;
            // A GPU has 256 steps between two texels.
            let steps = (texel * 256.).round() as i32;
            let limit = |v: i32| v.clamp(0, self.side - 1);
            let first = steps >> 8;
            (limit(first), limit(first + 1), (steps & 255) as u32)
        });
        let texel = |x: i32, y: i32| {
            let start = (y * self.side + x) as usize * N;
            decode(std::array::from_fn(|i| self.texels[start + i]))
        };
        let all = [texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1)];
        std::array::from_fn(|i| {
            let row = |a: usize| all[a][i] * (256 - right) + all[a + 1][i] * right;
            let (above, under) = (row(0) >> 4, row(2) >> 4);
            (above * (256 - below) + under * below + (1 << 11)) >> 12
        })
    }
}
