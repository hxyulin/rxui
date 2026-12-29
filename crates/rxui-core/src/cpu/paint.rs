//! Draws the entries of a scene that touch an area.
use super::{
    Format, Stock,
    area::Area,
    image::ImageRows,
    kernel,
    light::{Ink, Light, ONE, Over, part, share},
    ready::Ready,
    scene::{CpuScene, Found, corners, is_cut},
    series::Near,
    shape::{CornerKey, Corners, Image, Plain, Shape, kind, space},
    stroke::{Field, Shares},
    video::{VideoPlace, VideoRows},
};
use crate::scene::{Color, Kind, RoundClip, VideoId};

/// Rows of a target.
pub(super) struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    /// Pixels from one row to the next.
    pub stride: usize,
    /// The row that `pixels` start with.
    pub top: i32,
    pub format: Format,
    /// See [`CpuTarget::is_layer`](super::CpuTarget::is_layer).
    pub is_layer: bool,
}
impl Canvas<'_> {
    pub fn row(&mut self, y: i32, left: i32, right: i32) -> &mut [u32] {
        let start = (y - self.top) as usize * self.stride;
        &mut self.pixels[start + left as usize..start + right as usize]
    }
    /// The pixels from one on. Those below it are `stride` apart.
    #[inline]
    pub fn column(&mut self, x: i32, y: i32) -> &mut [u32] {
        let start = (y - self.top) as usize * self.stride + x as usize;
        &mut self.pixels[start..]
    }
    /// Brings red, green and blue into the order of the target.
    pub fn ordered<T: Copy>(&self, color: [T; 4]) -> [T; 4] {
        self.format.ordered(color)
    }
}
impl Format {
    /// Brings red, green and blue into this order.
    #[inline(always)]
    pub(super) fn ordered<T: Copy>(self, [r, g, b, a]: [T; 4]) -> [T; 4] {
        match self {
            Self::Rgba => [r, g, b, a],
            Self::Bgra => [b, g, r, a],
        }
    }
}

/// An area is drawn in parts of so many rows, so that all layers of a part stay in the cache.
pub(super) const PART: i32 = 64;
/// With fewer pixels, a table for each value of a channel is more work than it saves.
const MANY: usize = 2000;
/// Columns of a narrow part, such as a bar.
const NARROW: i32 = 8;
/// Kept tables for glyphs.
const TABLES: usize = 24;

/// The pixels of one text color on one background, for each coverage.
#[derive(Debug)]
struct GlyphTable {
    ink: Ink,
    under: u32,
    /// No other table of the same painter ever has it.
    number: u32,
    pixels: Box<[u32; 256]>,
}
/// The cover of the pixels in a corner.
#[derive(Debug)]
struct CornerTable {
    key: CornerKey,
    cover: Vec<[u16; 2]>,
}
/// Kept tables for corners.
const CORNERS: usize = 16;

/// Memory that is used again for the next area.
#[derive(Debug, Default)]
pub(super) struct Painter {
    corners: Vec<CornerTable>,
    /// The table of corners to replace next.
    next_corner: usize,
    hits: Vec<Hit>,
    tables: Vec<GlyphTable>,
    /// How many tables there were.
    table_count: u32,
    ready: Ready,
    /// The table of the last glyph, and the one to replace next.
    last: usize,
    next: usize,
    row: Vec<f32>,
    shares: Vec<u32>,
    pairs: Vec<[u32; 2]>,
    video: VideoRows,
    image: ImageRows,
    field: Field,
    near: Vec<Near>,
    /// Pixels in round corners, as they were before something that a corner cuts.
    kept: Vec<u32>,
}
#[derive(Clone, Copy, Debug)]
enum Hit {
    Instance(usize, Area),
    Video(VideoId, VideoPlace, u32),
}

/// The round corners that cut an instance.
fn rounds_of(scene: &CpuScene, index: usize) -> &[RoundClip] {
    let rounds = scene.rounds.as_ref();
    rounds.map_or(&[], |r| r.of(space(&scene.instances[index])))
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
        self.ready.follow(stock.uploads);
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
            Found::Video(id, place, space) => hits.push(Hit::Video(id, *place, space)),
        });
        let mut background = 0;
        if !is_hidden {
            let back = Light::of_theme(scene.background);
            let back = light.mix(0, &canvas.ordered(back.light), back.alpha);
            background = back;
            for y in area.0[1]..area.0[3] {
                canvas.row(y, area.0[0], area.0[2]).fill(back);
            }
        }
        // To the right of every hit so far the background is still untouched.
        // Text usually advances in this direction without overlapping.
        let mut right = if is_hidden { area.0[2] } else { area.0[0] };
        for (at, hit) in hits.iter().enumerate() {
            let clear = match hit {
                Hit::Instance(_, rect) => {
                    let clear = rect.0[0] >= right;
                    right = right.max(rect.0[2]);
                    clear
                }
                Hit::Video(..) => {
                    right = area.0[2];
                    false
                }
            };
            if scene.rounds.is_some() && self.cut(scene, stock, hit, area, canvas) {
                continue;
            }
            match hit {
                // Most entries are glyphs, so they take the shortest way.
                Hit::Instance(i, area) if kind(&scene.instances[*i]) == Kind::Glyph => {
                    if clear && self.copy_on_background(scene, stock, *i, *area, canvas, background)
                    {
                        continue;
                    }
                    self.glyph(scene, stock, *i, *area, canvas, clear);
                }
                Hit::Instance(i, area) => {
                    if let Some(Hit::Instance(next, own)) = hits.get(at + 1)
                        && is_shadow(scene, *i)
                    {
                        // Most of a shadow is below its box.
                        let hidden = hidden_by(scene, light, *next).and(*own).and(*area);
                        for area in area.without(hidden) {
                            self.instance(scene, stock, *i, area, canvas);
                        }
                    } else {
                        self.instance(scene, stock, *i, *area, canvas);
                    }
                }
                Hit::Video(id, place, _) => {
                    self.video(stock, *id, place, place.area.and(area), canvas);
                }
            }
        }
        self.hits = hits;
        if canvas.is_layer {
            for y in area.0[1]..area.0[3] {
                kernel::each_run(canvas.row(y, area.0[0], area.0[2]), |v| light.layer(v));
            }
        }
    }
    /// Draws something if a round corner cuts it, and returns whether one does. This draws all of
    /// it, and then brings back what was in the corners.
    #[cold]
    fn cut(
        &mut self,
        scene: &CpuScene,
        stock: &Stock,
        hit: &Hit,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) -> bool {
        let Some(rounds) = &scene.rounds else {
            return false;
        };
        let (clips, own) = match hit {
            Hit::Instance(i, own) => (rounds.of(space(&scene.instances[*i])), *own),
            Hit::Video(_, place, space) => (rounds.of(*space as usize), place.area.and(area)),
        };
        if own.is_empty() || !is_cut(clips, own) {
            return false;
        }
        // Two clips can have corners at the same place. So all of them count for a pixel.
        let mut kept = std::mem::take(&mut self.kept);
        kept.clear();
        for (_, part) in corners(clips, own) {
            for y in part.0[1]..part.0[3] {
                kept.extend_from_slice(canvas.row(y, part.0[0], part.0[2]));
            }
        }
        match hit {
            Hit::Instance(i, area) => self.instance(scene, stock, *i, *area, canvas),
            Hit::Video(id, place, _) => self.video(stock, *id, place, own, canvas),
        }
        let mut before = kept.iter();
        for (at, (clip, part)) in corners(clips, own).enumerate() {
            for y in part.0[1]..part.0[3] {
                for x in part.0[0]..part.0[2] {
                    let before = *before.next().expect("kept above");
                    let is_first = !(corners(clips, own).take(at))
                        .any(|(_, other)| other.contains(Area([x, y, x + 1, y + 1])));
                    if !is_first {
                        continue;
                    }
                    let cover = match clips {
                        [_] => rounds.coverage(clip, x, y),
                        _ => clips.iter().map(|c| rounds.coverage(c, x, y)).product(),
                    };
                    let cover = share(cover);
                    if cover < ONE {
                        let pixel = &mut canvas.row(y, x, x + 1)[0];
                        *pixel = stock.light.between(before, *pixel, cover);
                    }
                }
            }
        }
        self.kept = kept;
        true
    }
    fn video(
        &mut self,
        stock: &Stock,
        id: VideoId,
        place: &VideoPlace,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        let Some(picture) = stock.videos.get(&id) else {
            return;
        };
        if picture.is_below {
            place.punch(&stock.light, area, canvas);
        } else {
            (self.video).paint(&picture.planes(), place, &stock.light, area, canvas);
        }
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
        let ink = |paint| ink_of(scene, light, paint, place.opacity, canvas);
        let fill = ink(instance.color);
        match kind(instance) {
            Kind::Empty => {}
            Kind::TexturedTriangle => {
                if let Some(shown) = scene.image(index) {
                    let points = instance.triangle_positions().map(|p| place.at(p));
                    let texture = shown.image.level(shown.levels.start);
                    textured_triangle(
                        light,
                        points,
                        instance.triangle_uvs(),
                        texture,
                        place.opacity,
                        area,
                        canvas,
                    );
                }
            }
            Kind::Triangle => {
                let points = instance.triangle_positions().map(|p| place.at(p));
                let [_, second, third] = instance.triangle_colors();
                let colors = [fill, ink(second), ink(third)];
                triangle(light, points, colors, area, canvas);
            }
            Kind::Glyph => self.glyph(scene, stock, index, area, canvas, false),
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
            Kind::Series => {
                let columns = [area.0[0], area.0[2]];
                let line = (stock.series.lock().expect("lock poisoned")).get(
                    &scene.instances,
                    index,
                    place,
                    columns,
                );
                line.draw(area, light, &fill, &mut self.near, canvas);
            }
            kind @ (Kind::Line | Kind::Arc | Kind::Path) => {
                let border = ink(instance.border_color);
                let alphas = [fill.alpha, border.alpha];
                let instances = &scene.instances;
                (self.field).draw(
                    instances,
                    index,
                    kind,
                    place,
                    area,
                    alphas,
                    |y, x, shares| {
                        let width = match shares {
                            Shares::Fill(shares) | Shares::Line(shares) => shares.len(),
                            Shares::Both(pairs) => pairs.len(),
                        };
                        let row = canvas.row(y, x, x + width as i32);
                        match shares {
                            Shares::Fill(shares) => {
                                kernel::mix_shares(light, row, &fill, shares);
                            }
                            Shares::Line(shares) => {
                                kernel::mix_shares(light, row, &border, shares);
                            }
                            Shares::Both(pairs) => mix_pairs(light, row, [&fill, &border], pairs),
                        }
                    },
                );
            }
            Kind::Box | Kind::Shadow => {
                if let Some(plain) = Plain::new(instance, place) {
                    return square(light, plain, &fill, area, canvas);
                }
                let Some(shape) = Shape::new(instance, place) else {
                    return;
                };
                let border = match shape.border > 0. && !shape.is_shadow {
                    true => ink(instance.border_color),
                    false => fill,
                };
                self.shape(light, &shape, [&fill, &border], area, canvas);
            }
            Kind::Image => {
                if let Some(image) = scene.image(index) {
                    let image = (image, scene.copies.get(index));
                    (self.image).paint(image, instance, place, light, area, canvas);
                }
            }
            Kind::Gradient => {
                if let Some(shape) = Shape::new(instance, place) {
                    let inks = [fill, ink(instance.border_color)];
                    let [_, marker, start, end] = instance.shape;
                    let band = if marker == -1. {
                        [start, end]
                    } else {
                        [0., 1.]
                    };
                    if instance.border < 0. {
                        let Area([l, t, r, b]) = area;
                        for y in t..b {
                            let dy = 2. * shape.part(1, y) - 1.;
                            for (x, pixel) in (l..r).zip(canvas.row(y, l, r)) {
                                let dx = 2. * shape.part(0, x) - 1.;
                                let Some(t) = in_band((dx * dx + dy * dy).sqrt().min(1.), band)
                                else {
                                    continue;
                                };
                                let fill = between(inks, t);
                                let [cover, _] = shape.shares(x, y, [1., 0.]);
                                *pixel = light.mix(*pixel, &fill.light, part(cover, fill.alpha));
                            }
                        }
                    } else {
                        let axis = usize::from(instance.border == 0.);
                        self.gradient(light, &shape, inks, (axis, band), area, canvas);
                    }
                }
            }
        }
    }
    fn shape(
        &mut self,
        light: &Light,
        shape: &Shape,
        [fill, border]: [&Ink; 2],
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        if let Some(plain) = shape.plain() {
            square(light, plain, fill, area, canvas);
        } else if let Some(corners) = shape.corners() {
            self.cornered(light, &corners, [fill, border], area, canvas);
        } else if shape.is_shadow {
            self.shadow(light, shape, fill, area, canvas);
        } else {
            self.rounded(light, shape, [fill, border], area, canvas);
        }
    }
    /// Draws each row or column of a box with its own color. `axis` is 1 for a gradient that goes
    /// down.
    fn gradient(
        &mut self,
        light: &Light,
        shape: &Shape,
        inks: [Ink; 2],
        (axis, band): (usize, [f32; 2]),
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        let area = area.and(shape.area());
        if area.is_empty() {
            return;
        }
        let lines = |painter: &mut Self, area: Area, canvas: &mut Canvas<'_>| {
            for line in area.0[axis]..area.0[axis + 2] {
                let Some(t) = in_band(shape.part(axis, line), band) else {
                    continue;
                };
                let ink = between(inks, t);
                let mut own = area;
                (own.0[axis], own.0[axis + 2]) = (line, line + 1);
                painter.shape(light, shape, [&ink; 2], own, canvas);
            }
        };
        // Rows that hide what is below them are the same if the colors change to the right.
        let is_same = axis == 0 && band == [0., 1.] && inks.iter().all(|ink| ink.alpha == ONE);
        let same = shape.flat().and(area);
        if !is_same || same.is_empty() || same.0[3] - same.0[1] < 2 {
            return lines(self, area, canvas);
        }
        let Area([left, top, right, bottom]) = same;
        for other in area.without(same) {
            lines(self, other, canvas);
        }
        lines(self, Area([left, top, right, top + 1]), canvas);
        let mut row = std::mem::take(&mut self.shares);
        row.clear();
        row.extend_from_slice(canvas.row(top, left, right));
        for y in top + 1..bottom {
            canvas.row(y, left, right).copy_from_slice(&row);
        }
        self.shares = row;
    }
    /// The place of the table for a corner.
    fn corner(&mut self, corners: &Corners, far: [bool; 2]) -> usize {
        let key = corners.key(far);
        if let Some(at) = self.corners.iter().position(|c| c.key == key) {
            return at;
        }
        let cover = corners.table(key);
        let table = CornerTable { key, cover };
        if self.corners.len() < CORNERS {
            self.corners.push(table);
            return self.corners.len() - 1;
        }
        // Four tables in a row are never the same place, so a box keeps all of its own.
        self.next_corner = (self.next_corner + 1) % CORNERS;
        self.corners[self.next_corner] = table;
        self.next_corner
    }
    /// A box or a shadow with tables for its corners.
    fn cornered(
        &mut self,
        light: &Light,
        corners: &Corners,
        [fill, border]: [&Ink; 2],
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        let [[l, t], [r, b]] = [corners.low, corners.high];
        let area = area.and(Area([l, t, r, b]));
        if area.is_empty() {
            return;
        }
        let Area([left, top, right, bottom]) = area;
        let [start, end] = corners.middle(0).map(|x| x.clamp(left, right));
        let rows = corners.middle(1).map(|y| y.clamp(top, bottom));
        let width = corners.table_size()[0];
        let of = |alpha: u32, cover: u16| (alpha * u32::from(cover) + 32767) / 65535;
        let shares = |[outer, line]: [u16; 2]| [of(fill.alpha, outer), of(border.alpha, line)];
        let mut last = None;
        let mut middle = [0; 2];
        for y in top..bottom {
            let (row, is_low) = corners.index(1, y);
            // The rows between the corners are the same.
            if last != Some((row, is_low)) {
                last = Some((row, is_low));
                self.pairs.clear();
                for (from, to) in [(left, start), (end, right)] {
                    if from == to {
                        continue;
                    }
                    let (first, is_right) = corners.index(0, from);
                    let table = self.corner(corners, [is_right, is_low]);
                    let row = &self.corners[table].cover[(row * width) as usize..];
                    let count = (to - from) as usize;
                    if is_right {
                        let cells = row[..=first as usize].iter().rev().take(count);
                        self.pairs.extend(cells.map(|c| shares(*c)));
                    } else {
                        let cells = &row[first as usize..][..count];
                        self.pairs.extend(cells.iter().map(|c| shares(*c)));
                    }
                }
                if start < end {
                    let table = self.corner(corners, [false, is_low]);
                    let cell = (row * width + corners.side - 1) as usize;
                    middle = shares(self.corners[table].cover[cell]);
                }
            }
            let (before, after) = self.pairs.split_at((start - left) as usize);
            mix_pairs(light, canvas.row(y, left, start), [fill, border], before);
            mix_pairs(light, canvas.row(y, end, right), [fill, border], after);
            if (rows[0]..rows[1]).contains(&y) {
                continue;
            }
            let row = canvas.row(y, start, end);
            match middle {
                [inner, 0] => kernel::mix_even(light, row, &fill.light, inner),
                [inner, outer] => {
                    let layers = [(&fill.light, inner), (&border.light, outer)];
                    kernel::each_run(row, |under| light.layers(under, layers));
                }
            }
        }
        // The largest part is one area, which can be worth a table.
        if start < end && rows[0] < rows[1] {
            let (row, is_low) = corners.index(1, rows[0]);
            let table = self.corner(corners, [false, is_low]);
            let cell = (row * width + corners.side - 1) as usize;
            let [share, _] = shares(self.corners[table].cover[cell]);
            even(
                light,
                fill,
                share,
                Area([start, rows[0], end, rows[1]]),
                canvas,
            );
        }
    }
    /// A shadow with edges between pixels, or a small one.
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
            kernel::mix_shares(light, canvas.row(y, left, start), fill, before);
            kernel::mix_even(light, canvas.row(y, start, end), &fill.light, middle);
            kernel::mix_shares(light, canvas.row(y, end, right), fill, after);
        }
    }
    /// A box with several radii or edges between pixels.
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
                for columns in [[left, start], [end, right]] {
                    shape.share_row(y, columns, alphas, &mut self.pairs);
                }
                is_same = is_even;
            }
            let (before, after) = self.pairs.split_at((start - left) as usize);
            for (from, pairs) in [(left, before), (end, after)] {
                let row = canvas.row(y, from, from + pairs.len() as i32);
                mix_pairs(light, row, [fill, border], pairs);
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
    /// Try the last color table for a whole glyph on an untouched background.
    /// No need to examine destination pixels or compute clipping offsets.
    #[inline(always)]
    fn copy_on_background(
        &mut self,
        scene: &CpuScene,
        stock: &Stock,
        index: usize,
        area: Area,
        canvas: &mut Canvas<'_>,
        background: u32,
    ) -> bool {
        let instance = &scene.instances[index];
        let place = &scene.places[space(instance)];
        let Some(table) = self.tables.get(self.last) else {
            return false;
        };
        let [l, t, r, b] = area.0;
        let [x, y, w, h] = instance.shape;
        if w != (r - l) as f32
            || h != (b - t) as f32
            || x < 0.
            || y < 0.
            || table.under != background
            || table.ink != ink_of(scene, &stock.light, instance.color, place.opacity, canvas)
            || !Image::one_to_one(
                [
                    instance.rect[2] * place.scale,
                    instance.rect[3] * place.scale,
                ],
                [w, h],
            )
        {
            return false;
        }
        let Some(data) = self
            .ready
            .known(table.number, instance.shape.map(|v| v as u16))
        else {
            return false;
        };
        let stride = canvas.stride;
        let size = [(r - l) as usize, (b - t) as usize];
        kernel::copy_glyph(canvas.column(l, t), stride, data, size[0], size);
        true
    }
    #[inline(never)]
    fn glyph(
        &mut self,
        scene: &CpuScene,
        stock: &Stock,
        index: usize,
        area: Area,
        canvas: &mut Canvas<'_>,
        clear: bool,
    ) {
        let Stock { light, glyphs, .. } = stock;
        let instance = &scene.instances[index];
        let place = &scene.places[space(instance)];
        let ink = ink_of(scene, light, instance.color, place.opacity, canvas);
        let image = Image::new(instance, place);
        if glyphs.mask.is_empty() || ink.alpha == 0 {
            return;
        }
        if !image.exact {
            let texels = Texels::new(&glyphs.mask, glyphs.size, &image, instance.shape);
            for y in area.0[1]..area.0[3] {
                for (x, pixel) in (area.0[0]..).zip(canvas.row(y, area.0[0], area.0[2])) {
                    let [cover] = texels.at(x, y, |[v]| [u32::from(v) * 257]);
                    let share = part(ink.alpha, cover + cover / 65535);
                    *pixel = light.mix(*pixel, &ink.light, share);
                }
            }
            return;
        }
        let at = [instance.shape[0], instance.shape[1]];
        let Area([left, top, right, bottom]) = area;
        let [first_x, first_y] = at.map(|v| v as usize);
        let whole = image.size.map(|v| v as usize);
        // The texture has no more texels than this.
        if at.iter().any(|v| *v < 0.)
            || first_x + whole[0] > glyphs.size
            || first_y + whole[1] > glyphs.size
        {
            return;
        }
        let table = self.table(light, ink, area, canvas);
        let size = [right - left, bottom - top].map(|v| v as usize);
        // An area can cut the image.
        let [skip_x, skip_y] = [left - image.low[0] as i32, top - image.low[1] as i32];
        let [skip_x, skip_y] = [skip_x, skip_y].map(|v| v as usize);
        let cover = &glyphs.mask[first_y * glyphs.size + first_x..];
        let stride = canvas.stride;
        // The last row ends with the glyph.
        let pixels = &mut canvas.column(left, top)[..(size[1] - 1) * stride + size[0]];
        let skipped = skip_y * glyphs.size + skip_x;
        let mut ready = None;
        if let Some((under, at)) = table {
            let table = &self.tables[at];
            let texels = [first_x, first_y, whole[0], whole[1]].map(|v| v as u16);
            let table = (table.number, &*table.pixels);
            let all = self.ready.get(table, texels, (cover, glyphs.size));
            ready = all.map(|all| (under, &all[skip_y * whole[0] + skip_x..]));
        }
        if clear && let Some((_, all)) = ready {
            kernel::copy_glyph(pixels, stride, all, whole[0], size);
            return;
        }
        let mut row = 0;
        while row < size[1] {
            if let Some((under, all)) = ready {
                let (pixels, all) = (&mut pixels[row * stride..], &all[row * whole[0]..]);
                let done = kernel::ready_rows(pixels, stride, all, whole[0], size[0], under);
                row += done;
                if row == size[1] {
                    break;
                }
                // After two other rows, the next one is hardly better.
                ready = ready.filter(|_| done > 0);
            }
            // It has something else below it, such as the end of the glyph before.
            let cover = &cover[skipped + row * glyphs.size..];
            let table = table.map(|(under, at)| (under, &*self.tables[at].pixels));
            let pixels = &mut pixels[row * stride..][..size[0]];
            kernel::glyph_row(light, pixels, &cover[..size[0]], &ink, table);
            row += 1;
        }
    }
    /// The background of a glyph if it has one color, and the place of the table for it.
    fn table(
        &mut self,
        light: &Light,
        ink: Ink,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) -> Option<(u32, usize)> {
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
                self.table_count += 1;
                let table = GlyphTable {
                    ink,
                    under,
                    number: self.table_count,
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
        Some((under, self.last))
    }
}
/// A color in the order of the target, with the opacity of a space.
#[inline]
fn ink_of(scene: &CpuScene, light: &Light, paint: Color, opacity: f32, canvas: &Canvas<'_>) -> Ink {
    let ink = light.ink(paint, &scene.inks);
    Ink {
        light: canvas.ordered(ink.light),
        alpha: part(ink.alpha, share(opacity)),
    }
}
/// Pixel-center coverage with the GPU top-left rule. Visit shared edges in the
/// same direction in both faces so their rounded endpoints agree exactly.
fn triangle_span(edges: &[([f32; 2], [f32; 2]); 3], y: i32) -> [i32; 2] {
    let y = f64::from(y) + 0.5;
    let mut span = [i32::MAX, i32::MIN];
    for &(a, b) in edges {
        let (a, b) = if a[1] < b[1] { (a, b) } else { (b, a) };
        let [x0, y0] = a.map(f64::from);
        let [x1, y1] = b.map(f64::from);
        if (y0..y1).contains(&y) {
            let x = x0 + (y - y0) * (x1 - x0) / (y1 - y0);
            let pixel = (x - 0.5).ceil() as i32;
            span = [span[0].min(pixel), span[1].max(pixel)];
        }
    }
    span
}

fn textured_triangle(
    light: &Light,
    [a, b, c]: [[f32; 2]; 3],
    uv: [[f32; 2]; 3],
    ([w, h], pixels): ([u32; 2], &[u8]),
    opacity: f32,
    Area([left, top, right, bottom]): Area,
    canvas: &mut Canvas<'_>,
) {
    use crate::canvas::edge;
    let size = edge(a, b, c);
    if size <= 0. || !size.is_finite() {
        return;
    }
    let edges = [(b, c), (c, a), (a, b)];
    let format = canvas.format;
    let sample = |x: u32, y: u32| {
        let at = (y as usize * w as usize + x as usize) * 4;
        let color = |i: usize| f32::from(light.decode[pixels[at + i] as usize]);
        [
            color(0),
            color(1),
            color(2),
            f32::from(pixels[at + 3]) * 257.,
        ]
    };
    let mix = |a: [f32; 4], b: [f32; 4], t: f32| -> [f32; 4] {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
    };
    for y in top..bottom {
        let [start, end] = triangle_span(&edges, y);
        let (l, r) = (left.max(start), right.min(end));
        if l >= r {
            continue;
        }
        for (x, pixel) in (l..r).zip(canvas.row(y, l, r)) {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            let weights = edges.map(|(u, v)| (edge(u, v, p) / size) as f32);
            let coord = |i: usize, n: u32| {
                let at = weights[0] * uv[0][i] + weights[1] * uv[1][i] + weights[2] * uv[2][i];
                let f = (at * n as f32 - 0.5).clamp(0., (n - 1) as f32);
                (
                    f as u32,
                    (f as u32 + 1).min(n - 1),
                    (f.fract() * 256.).round() / 256.,
                )
            };
            let (x0, x1, dx) = coord(0, w);
            let (y0, y1, dy) = coord(1, h);
            let row = |y| mix(sample(x0, y), sample(x1, y), dx);
            let rgba = mix(row(y0), row(y1), dy).map(|v| (v * opacity + 0.5).min(65535.) as u32);
            *pixel = light.add(*pixel, &format.ordered(rgba));
        }
    }
}

fn triangle(
    light: &Light,
    [a, b, c]: [[f32; 2]; 3],
    inks: [Ink; 3],
    Area([left, top, right, bottom]): Area,
    canvas: &mut Canvas<'_>,
) {
    use crate::canvas::edge;
    let size = edge(a, b, c);
    if size <= 0. || !size.is_finite() {
        return;
    }
    let colors = inks.map(|ink| {
        ink.light
            .map(|v| v as f64 * ink.alpha as f64 / (ONE as f64 * size))
    });
    let edges = [(b, c), (c, a), (a, b)];
    let solid = inks[0] == inks[1] && inks[0] == inks[2];
    for y in top..bottom {
        let [start, end] = triangle_span(&edges, y);
        let (left, right) = (left.max(start), right.min(end));
        if left >= right {
            continue;
        }
        let row = canvas.row(y, left, right);
        if solid {
            kernel::mix_even(light, row, &inks[0].light, inks[0].alpha);
            continue;
        }
        for (x, pixel) in (left..right).zip(row) {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            let weights = edges.map(|(u, v)| edge(u, v, p));
            let rgba = std::array::from_fn(|i| {
                let sum = colors[0][i] * weights[0]
                    + colors[1][i] * weights[1]
                    + colors[2][i] * weights[2];
                (sum + 0.5).min(65535.) as u32
            });
            *pixel = light.add(*pixel, &rgba);
        }
    }
}
fn in_band(part: f32, [start, end]: [f32; 2]) -> Option<f32> {
    if part < start || (part >= end && end < 1.) {
        return None;
    }
    Some((part - start) / (end - start))
}

/// A color of a gradient. The colors mix after they were multiplied with their alpha.
fn between([a, b]: [Ink; 2], part: f32) -> Ink {
    let [from, to] = [a.alpha as f32 * (1. - part), b.alpha as f32 * part];
    let alpha = from + to;
    if alpha <= 0. {
        return Ink { alpha: 0, ..a };
    }
    let light = |i: usize| (a.light[i] as f32 * from + b.light[i] as f32 * to) / alpha;
    Ink {
        light: std::array::from_fn(|i| (light(i) + 0.5) as u32),
        alpha: (alpha + 0.5) as u32,
    }
}
/// The share of a pixel that a texel covers.
#[inline(always)]
pub(super) fn glyph_share(ink: &Ink, cover: u8) -> u32 {
    (ink.alpha * u32::from(cover) + 127) / 255
}
/// Puts a fill and a border above a row, each with a share for each pixel.
fn mix_pairs(light: &Light, row: &mut [u32], [fill, border]: [&Ink; 2], pairs: &[[u32; 2]]) {
    // Few pixels have a part of the border. Those of a shadow never do.
    let mut over = Over::new(light, fill, u32::MAX);
    let mut last = (0, [0; 2]);
    let mut out = 0;
    for (pixel, [inner, outer]) in row.iter_mut().zip(pairs) {
        if inner | outer == 0 {
            continue;
        }
        if last != (*pixel, [*inner, *outer]) {
            last = (*pixel, [*inner, *outer]);
            out = match outer {
                0 => over.mix(light, fill, *pixel, *inner),
                _ => {
                    let layers = [(&fill.light, *inner), (&border.light, *outer)];
                    light.layers(*pixel, layers)
                }
            };
        }
        *pixel = out;
    }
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
    if share < ONE && right - left <= NARROW {
        // The pixels above each other are often the same.
        let mut last = 0;
        let mut out = light.mix(last, &ink.light, share);
        let stride = canvas.stride;
        let rows = (bottom - top) as usize;
        for x in left..right {
            for pixel in canvas.column(x, top).iter_mut().step_by(stride).take(rows) {
                if *pixel != last {
                    last = *pixel;
                    out = light.mix(last, &ink.light, share);
                }
                *pixel = out;
            }
        }
        return;
    }
    for y in top..bottom {
        kernel::mix_even(light, canvas.row(y, left, right), &ink.light, share);
    }
}
/// A box without radii and border. Most are bars of a chart or lines, so a part that is narrow has
/// to cost little.
fn square(light: &Light, plain: Plain, fill: &Ink, area: Area, canvas: &mut Canvas<'_>) {
    let alpha = fill.alpha as f32 / ONE as f32;
    let [columns, rows] = [plain.bands(0), plain.bands(1)];
    for ([left, right], width) in columns {
        if left == right {
            continue;
        }
        for ([top, bottom], height) in rows {
            let part = Area([left, top, right, bottom]).and(area);
            even(light, fill, share(alpha * width * height), part, canvas);
        }
    }
}
fn is_shadow(scene: &CpuScene, index: usize) -> bool {
    kind(&scene.instances[index]) == Kind::Shadow
}
/// The box of an instance that hides all below it, apart from its edges.
fn cover_of(scene: &CpuScene, light: &Light, index: usize) -> Option<Shape> {
    let instance = &scene.instances[index];
    let place = &scene.places[space(instance)];
    let is_full = kind(instance) == Kind::Box
        && place.opacity >= 1.
        && light.ink(instance.color, &scene.inks).alpha == ONE;
    is_full.then(|| Shape::new(instance, place)).flatten()
}
/// Whether an instance gives all pixels of an area one color that hides all below it.
fn hides(scene: &CpuScene, light: &Light, index: usize, area: Area) -> bool {
    cover_of(scene, light, index).is_some_and(|s| s.is_flat_in(area))
        && !is_cut(rounds_of(scene, index), area)
}
/// An area in which an instance hides all below it.
fn hidden_by(scene: &CpuScene, light: &Light, index: usize) -> Area {
    let flat = cover_of(scene, light, index).map_or(Area::NONE, |s| s.flat());
    match is_cut(rounds_of(scene, index), flat) {
        true => Area::NONE,
        false => flat,
    }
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

#[test]
fn triangle_spans_match_pixel_center_edge_tests() {
    use crate::canvas::edge;
    let vertices = [
        [0.5, 0.5],
        [6.5, 0.5],
        [0.5, 6.5],
        [6.5, 6.5],
        [-2., 3.25],
        [7.5, 4.5],
        [2.25, 5.75],
        [3., 3.],
    ];
    for a in vertices {
        for b in vertices {
            for c in vertices {
                if edge(a, b, c) <= 0. {
                    continue;
                }
                let edges = [(b, c), (c, a), (a, b)];
                for y in -1..8 {
                    let [start, end] = triangle_span(&edges, y);
                    for x in -3..9 {
                        let p = [x as f32 + 0.5, y as f32 + 0.5];
                        let inside = edges.iter().all(|&(u, v)| {
                            let d = edge(u, v, p);
                            d > 0. || d == 0. && (v[1] < u[1] || (v[1] == u[1] && v[0] > u[0]))
                        });
                        assert_eq!((start..end).contains(&x), inside, "{edges:?} at {p:?}");
                    }
                }
            }
        }
    }
}
