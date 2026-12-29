//! Where instances are in pixels, and how much of each pixel a box or shadow covers.
//!
//! The maths is that of `webgpu.wgsl`, with places in pixels. A pixel depends only on its place
//! and the instance, never on the part of the target that is drawn.
use super::{area::Area, light::share};
use crate::scene::{Instance, Kind, Space};

/// A [`Space`] in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub offset: [f32; 2],
    pub scale: f32,
    pub opacity: f32,
    pub clip: Area,
}
impl Place {
    pub fn new(space: &Space, factor: f32, size: [u32; 2]) -> Self {
        let [left, top, right, bottom] = space.clip;
        let low = |v: f32| (v * factor + 1. / 256.).floor();
        let high = |v: f32| (v * factor - 1. / 256.).ceil();
        let clip = Area::new([low(left), low(top), high(right), high(bottom)]);
        Self {
            offset: space.offset.map(|v| v * factor),
            scale: space.scale * factor,
            opacity: space.opacity,
            clip: clip.and(Area::of_size(size)),
        }
    }
    pub fn at(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [
            self.offset[0] + x * self.scale,
            self.offset[1] + y * self.scale,
        ]
    }
}
/// The kind of an instance, or `Empty` for one that draws nothing.
pub(super) fn kind(instance: &Instance) -> Kind {
    match instance.space_kind >> 24 {
        1 => Kind::Box,
        2 => Kind::Shadow,
        3 => Kind::Glyph,
        4 => Kind::ColorGlyph,
        5 => Kind::Line,
        6 => Kind::Arc,
        7 => Kind::Path,
        8 => Kind::Series,
        9 => Kind::Gradient,
        10 => Kind::Image,
        11 => Kind::Triangle,
        12 => Kind::TexturedTriangle,
        _ => Kind::Empty,
    }
}
pub(super) const fn space(instance: &Instance) -> usize {
    (instance.space_kind & 0xff_ffff) as usize
}
/// The first pixel whose center is not before an edge.
pub(super) fn pixel(edge: f32) -> f32 {
    (edge - 0.5).ceil()
}
/// An edge after adding a place to an offset. The sum is not exact far down in a list, so one
/// that is nearly at a pixel is moved there. A scrolled box then looks the same.
#[inline(always)]
fn edge(offset: f32, place: f32) -> f32 {
    let edge = offset + place;
    let whole = edge.round();
    let error = offset.abs().max(place.abs()) * 2. * f32::EPSILON + 1. / 4096.;
    if (edge - whole).abs() <= error {
        whole
    } else {
        (edge * 4096.).round() / 4096.
    }
}

/// Left, top, right and bottom of the box of an instance. All four at once, which a processor does
/// in one go.
#[inline(always)]
fn edges(instance: &Instance, place: &Place) -> [f32; 4] {
    let ([x, y, w, h], scale) = (instance.rect, place.scale);
    let [left, top] = place.offset;
    let [x, y, w, h] = [x * scale, y * scale, w * scale, h * scale];
    let (offsets, places) = ([left, top, left, top], [x, y, x + w, y + h]);
    std::array::from_fn(|i| near(edge(offsets[i], places[i])))
}
/// A box without radii and border: left, top, right and bottom in pixels. A chart can have very many
/// of them, so they have a shorter way than a [`Shape`].
#[derive(Clone, Copy, Debug)]
pub(super) struct Plain([f32; 4]);
impl Plain {
    /// None for everything else. One without pixels is possible.
    #[inline(always)]
    pub fn new(instance: &Instance, place: &Place) -> Option<Self> {
        let is_plain = matches!(kind(instance), Kind::Box | Kind::Shadow)
            && instance.shape == [0.; 4]
            && instance.border == 0.;
        is_plain.then(|| Self(edges(instance, place)))
    }
    /// The pixels that it can cover, if its picture only moved when its space moved by whole pixels.
    /// None where the answer needs more work.
    #[inline(always)]
    pub fn area_after(self, by: [i32; 2]) -> Option<Area> {
        let [l, t, r, b] = self.0;
        if !(r > l && b > t) {
            return Some(Area::NONE);
        }
        let [low, high] = [self.0.map(f32::floor), self.0.map(f32::ceil)];
        let is_whole = |a: usize| low[a] == high[a] && low[a + 2] == high[a + 2];
        let is_exact = (by[0] == 0 || is_whole(0)) && (by[1] == 0 || is_whole(1));
        // They are not too large after `near`.
        is_exact.then_some(Area([low[0], low[1], high[2], high[3]].map(|v| v as i32)))
    }
    /// The columns or rows, in up to three parts with the same cover each.
    #[inline]
    pub fn bands(self, axis: usize) -> [([i32; 2], f32); 3] {
        let (low, high) = (self.0[axis], self.0[axis + 2]);
        let [first, last] = [low.floor() as i32, high.ceil() as i32];
        let start = low.ceil() as i32;
        let end = (high.floor() as i32).max(start);
        [
            ([first, start], between([low, high], first)),
            ([start, end], 1.),
            ([end, last.max(end)], between([low, high], end)),
        ]
    }
}
/// How much of a column or row is between two edges.
#[inline(always)]
fn between([low, high]: [f32; 2], pixel: i32) -> f32 {
    let at = pixel as f32;
    ((high - at).clamp(0., 1.) - (low - at).clamp(0., 1.)).max(0.)
}

/// A glyph image, or a part of one, in pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Image {
    pub low: [f32; 2],
    pub size: [f32; 2],
    /// One texel per pixel, on whole pixels.
    pub exact: bool,
    /// Its place is not between two pixels, where the rounding can change if it moves.
    pub is_steady: bool,
}
impl Image {
    #[inline]
    pub fn one_to_one(size: [f32; 2], texels: [f32; 2]) -> bool {
        (size[0] - texels[0]).abs() < 1. / 64. && (size[1] - texels[1]).abs() < 1. / 64.
    }
    pub fn new(instance: &Instance, place: &Place) -> Self {
        let [x, y, w, h] = instance.rect;
        let low = place.at([x, y]);
        let size = [w * place.scale, h * place.scale];
        let texels = [instance.shape[2], instance.shape[3]];
        if kind(instance) == Kind::Glyph && Self::one_to_one(size, texels) {
            // As in the shader, so that all glyphs of a text are on the same side.
            let whole = low.map(|v| (v + 0.5 - 1. / 128.).floor());
            return Self {
                low: whole,
                size: texels,
                exact: true,
                is_steady: (low[0] - whole[0]).abs() < 0.25 && (low[1] - whole[1]).abs() < 0.25,
            };
        }
        Self {
            low,
            size,
            exact: false,
            is_steady: false,
        }
    }
    pub fn area(&self) -> Area {
        let [x, y] = self.low;
        let [w, h] = self.size;
        if self.exact {
            // They are whole, so this needs less than the general way. The size is that of texels.
            let [x, y] = [x, y].map(|v| v.clamp(-Area::FAR, Area::FAR) as i32);
            return Area([x, y, x.saturating_add(w as i32), y.saturating_add(h as i32)]).checked();
        }
        Area::new([pixel(x), pixel(y), pixel(x + w), pixel(y + h)])
    }
}

/// A position that no sum of whole pixels can take out of its range.
fn near(v: f32) -> f32 {
    v.clamp(-Area::FAR, Area::FAR)
}
/// Pixels of a row that get their cover at once.
const BLOCK: usize = 8;
/// Pixels of a row that get it one by one.
const FEW: i32 = 3;

/// A box or a shadow in pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shape {
    low: [f32; 2],
    high: [f32; 2],
    center: [f32; 2],
    half: [f32; 2],
    radii: [f32; 4],
    largest: f32,
    pub border: f32,
    pub is_shadow: bool,
}
impl Shape {
    #[inline]
    pub fn new(instance: &Instance, place: &Place) -> Option<Self> {
        let [left, top, right, bottom] = edges(instance, place);
        let (low, high) = ([left, top], [right, bottom]);
        let size = [high[0] - low[0], high[1] - low[1]];
        // This also leaves out what is not a number.
        if !(size[0] > 0. && size[1] > 0.) {
            return None;
        }
        let radii = if kind(instance) == Kind::Gradient && instance.shape[1] == -1. {
            [(instance.shape[0] * place.scale).min(size[0].min(size[1]) * 0.5); 4]
        } else if instance.shape == [0.; 4] {
            [0.; 4]
        } else {
            fitted(instance.shape.map(|r| r * place.scale), size)
        };
        let border = match kind(instance) {
            // It has the direction there.
            Kind::Gradient => 0.,
            _ => near(instance.border * place.scale).max(0.),
        };
        Some(Self {
            low,
            high,
            center: [0, 1].map(|i| (low[i] + high[i]) * 0.5),
            half: size.map(|v| v * 0.5),
            radii,
            largest: radii.into_iter().fold(0., f32::max),
            border,
            is_shadow: kind(instance) == Kind::Shadow && border > 0.,
        })
    }
    /// The left top and the size.
    pub fn bounds(&self) -> [[f32; 2]; 2] {
        [self.low, self.half.map(|v| v * 2.)]
    }
    /// The pixels that it can cover.
    pub fn area(&self) -> Area {
        if self.is_square() {
            let ([l, t], [r, b]) = (self.low, self.high);
            return Area::new([l.floor(), t.floor(), r.ceil(), b.ceil()]);
        }
        let more = if self.is_shadow {
            1. + 3. * self.border
        } else {
            1.
        };
        let ([l, t], [r, b]) = (self.low, self.high);
        Area::new([
            pixel(l - more),
            pixel(t - more),
            pixel(r + more),
            pixel(b + more),
        ])
    }
    /// How far a pixel is from the left or the top, from 0 to 1.
    pub fn part(&self, axis: usize, pixel: i32) -> f32 {
        let at = pixel as f32 + 0.5 - self.low[axis];
        (at / (self.high[axis] - self.low[axis])).clamp(0., 1.)
    }
    /// A box without radii. The cover of its pixels is that of the column times that of the row.
    pub fn is_square(&self) -> bool {
        self.largest == 0. && !self.is_shadow
    }
    /// How much of a column or row is between two edges that are `inset` inside of the box.
    #[inline(always)]
    fn band(&self, axis: usize, pixel: i32, inset: f32) -> f32 {
        between([self.low[axis] + inset, self.high[axis] - inset], pixel)
    }
    /// The same as a box without radii and border, if it is one.
    pub fn plain(&self) -> Option<Plain> {
        let ([l, t], [r, b]) = (self.low, self.high);
        (self.is_square() && self.border == 0.).then_some(Plain([l, t, r, b]))
    }
    /// The part where all pixels have the same cover.
    pub fn flat(&self) -> Area {
        if self.is_shadow {
            return Area::NONE;
        }
        let ([l, t], [r, b]) = (self.low, self.high);
        let edge = self.zone();
        let low = [l, t].map(|v| (v + edge).ceil());
        let high = [r, b].map(|v| (v - edge).floor());
        Area::new([low[0], low[1], high[0], high[1]])
    }
    /// The distance from an edge after which a row or column of pixels no longer changes.
    fn zone(&self) -> f32 {
        if self.is_shadow {
            // The sums get no closer to one here than 16 bits can show.
            self.largest + 4.5 * self.border + 1.
        } else if self.largest == 0. {
            self.border
        } else {
            (self.largest + self.border + 3.).ceil()
        }
    }
    /// The columns that can differ from their neighbors, on both sides of those that do not.
    pub fn columns(&self) -> [i32; 2] {
        self.inner(0)
    }
    /// The rows that are all the same.
    pub fn rows(&self) -> [i32; 2] {
        self.inner(1)
    }
    fn inner(&self, axis: usize) -> [i32; 2] {
        let edge = self.zone();
        let start = (self.low[axis] + edge).ceil() as i32;
        let end = (self.high[axis] - edge).floor() as i32;
        [start, end.max(start)]
    }
    /// The center of a pixel, from the center of the box.
    fn local(&self, x: i32, y: i32) -> [f32; 2] {
        [
            x as f32 + 0.5 - self.center[0],
            y as f32 + 0.5 - self.center[1],
        ]
    }
    /// The outer cover and that of the area inside the border.
    fn parts(&self, x: i32, y: i32) -> [f32; 2] {
        if self.is_square() {
            let cover = |inset| self.band(0, x, inset) * self.band(1, y, inset);
            return match self.border > 0. {
                true => [cover(0.), cover(self.border)],
                false => [cover(0.); 2],
            };
        }
        let outer = self.cover(x, y, self.half, self.radii);
        if self.border <= 0. {
            return [outer, outer];
        }
        let inner = self.half.map(|v| (v - self.border).max(0.));
        if inner[0] <= 0. || inner[1] <= 0. {
            return [outer, 0.];
        }
        let limit = inner[0].min(inner[1]);
        let radii = self.radii.map(|r| (r - self.border).max(0.).min(limit));
        [outer, self.cover(x, y, inner, radii)]
    }
    /// Shares of the fill and of the border above it, for colors with an alpha.
    pub fn shares(&self, x: i32, y: i32, [fill, border]: [f32; 2]) -> [u32; 2] {
        let [outer, inner] = self.parts(x, y);
        [share(fill * outer), share(border * (outer - inner).max(0.))]
    }
    fn cover(&self, x: i32, y: i32, half: [f32; 2], radii: [f32; 4]) -> f32 {
        let p = self.local(x, y);
        let one =
            |i: usize| (half[i] - p[i] + 0.5).clamp(0., 1.) - (-half[i] - p[i] + 0.5).clamp(0., 1.);
        let square = one(0) * one(1);
        if radii == [0.; 4] {
            return square;
        }
        let distance = |x, y| rounded_box_distance(self.local(x, y), half, radii);
        let here = distance(x, y);
        // `fwidth` compares the pixels of a block of two by two.
        let change = (distance(x ^ 1, y) - here).abs() + (distance(x, y ^ 1) - here).abs();
        (0.5 - here / change.max(1e-6)).clamp(0., 1.).min(square)
    }
    /// [`Self::shares`] of the pixels of a row from one column to another. Neighbors need the
    /// distances of each other, so this needs a third of them.
    pub fn share_row(
        &self,
        y: i32,
        [from, to]: [i32; 2],
        [fill, border]: [f32; 2],
        out: &mut Vec<[u32; 2]>,
    ) {
        if to - from <= FEW || self.is_square() {
            // A block would cost more, as for a thin line.
            return out.extend((from..to).map(|x| self.shares(x, y, [fill, border])));
        }
        let inner = self.half.map(|v| (v - self.border).max(0.));
        let limit = inner[0].min(inner[1]);
        let radii = self.radii.map(|r| (r - self.border).max(0.).min(limit));
        // The first pixel of a block of `fwidth`.
        let mut start = from & !1;
        while start < to {
            let outer = self.cover_block(start, y, self.half, self.radii);
            let line = match (self.border <= 0., limit <= 0.) {
                (true, _) => [0.; BLOCK],
                (_, true) => outer,
                _ => {
                    let inner = self.cover_block(start, y, inner, radii);
                    std::array::from_fn(|i| (outer[i] - inner[i]).max(0.))
                }
            };
            let shares: [_; BLOCK] =
                std::array::from_fn(|i| [share(fill * outer[i]), share(border * line[i])]);
            let first = (from - start).max(0) as usize;
            let last = (to - start).min(BLOCK as i32) as usize;
            out.extend_from_slice(&shares[first..last]);
            start += BLOCK as i32;
        }
    }
    /// [`Self::cover`] of some pixels of a row, from an even column on.
    fn cover_block(&self, x: i32, y: i32, half: [f32; 2], radii: [f32; 4]) -> [f32; BLOCK] {
        let xs: [f32; BLOCK] =
            std::array::from_fn(|i| (x + i as i32) as f32 + 0.5 - self.center[0]);
        let distances = |y: i32| {
            let y = y as f32 + 0.5 - self.center[1];
            let [left, right] = match y > 0. {
                true => [radii[3], radii[2]],
                false => [radii[0], radii[1]],
            };
            let top = y.abs() - half[1];
            // The maths of `rounded_box_distance`.
            let distance = |x: f32| {
                let radius = if x > 0. { right } else { left };
                let (x, y) = (x.abs() - half[0] + radius, top + radius);
                let most = x.max(y);
                let round = (x * x + y * y).sqrt();
                let is_corner = (x > 0.) & (y > 0.);
                let outside = if is_corner { round } else { most.max(0.) };
                outside + most.min(0.) - radius
            };
            xs.map(distance)
        };
        let one =
            |half: f32, p: f32| (half - p + 0.5).clamp(0., 1.) - (-half - p + 0.5).clamp(0., 1.);
        let row = one(half[1], y as f32 + 0.5 - self.center[1]);
        if radii == [0.; 4] {
            return xs.map(|x| one(half[0], x) * row);
        }
        let (here, below) = (distances(y), distances(y ^ 1));
        std::array::from_fn(|i| {
            let change = (here[i ^ 1] - here[i]).abs() + (below[i] - here[i]).abs();
            (0.5 - here[i] / change.max(1e-6))
                .clamp(0., 1.)
                .min(one(half[0], xs[i]) * row)
        })
    }
    /// Whether a color that covers everything hides all below it in an area.
    pub fn is_flat_in(&self, area: Area) -> bool {
        self.flat().contains(area)
    }
    /// Whether the picture stays the same after a move by whole pixels from the place where it was
    /// `old`.
    #[inline]
    pub fn moves_exactly(&self, by: [i32; 2], old: impl FnOnce() -> Option<Self>) -> bool {
        // The blocks of `fwidth` do not move with it, which changes round corners.
        let same_blocks = self.largest == 0. || self.is_shadow || by.iter().all(|v| v % 2 == 0);
        let is_whole = |i: usize| self.low[i].fract() == 0. && self.high[i].fract() == 0.;
        if !same_blocks {
            return false;
        }
        if (0..2).all(|i| by[i] == 0 || is_whole(i)) {
            return true;
        }
        // An edge between two pixels can be rounded in another way.
        self.is_square()
            && self.border.fract() == 0.
            && old().is_some_and(|old| {
                (0..2).all(|i| {
                    let is_same = |new: f32, old: f32| new - by[i] as f32 == old;
                    is_same(self.low[i], old.low[i]) && is_same(self.high[i], old.high[i])
                })
            })
    }

    /// Whether tables can have the cover of its corners: edges on whole pixels, and one radius.
    pub fn corners(&self) -> Option<Corners> {
        let is_whole = self
            .low
            .into_iter()
            .chain(self.high)
            .all(|v| v.fract() == 0.);
        if !is_whole || self.radii != [self.radii[0]; 4] {
            return None;
        }
        // The corner of a shadow starts at the first pixel that it can cover.
        let more = self.reach();
        let low = self.low.map(|v| v as i32 - more);
        let high = self.high.map(|v| v as i32 + more);
        // The last pixel of a side stands for all in the middle.
        let last = i32::from(self.is_square());
        let side = self.zone().ceil() as i32 + more + last;
        let size = [high[0] - low[0], high[1] - low[1]];
        let is_large = size.map(|v| v >= 2 * side);
        (side <= Corners::MOST).then_some(Corners {
            low,
            high,
            side,
            key: CornerKey {
                radius: self.radii[0].to_bits(),
                border: self.border.to_bits(),
                is_shadow: self.is_shadow,
                size: [0, 1].map(|i| if is_large[i] { 0 } else { size[i] }),
                odd: [false; 2],
            },
        })
    }
    /// Whole pixels around the box that a shadow covers.
    fn reach(&self) -> i32 {
        match self.is_shadow {
            true => pixel(1. + 3. * self.border) as i32,
            false => 0,
        }
    }
    /// The cover of a shadow in a row, from column `x` on. Exact along the row, and four rows
    /// within three standard deviations.
    pub fn shadow_row(&self, y: i32, x: i32, out: &mut [f32]) {
        out.fill(0.);
        let sigma = self.border;
        let [px, py] = self.local(x, y);
        let start = (-3. * sigma).max(py - self.half[1]).min(py + self.half[1]);
        let end = (3. * sigma).max(py - self.half[1]).min(py + self.half[1]);
        let step = (end - start) * 0.25;
        let per_sigma = std::f32::consts::FRAC_1_SQRT_2 / sigma;
        for i in 0..4 {
            let offset = start + step * (i as f32 + 0.5);
            let weight = exp(-offset * offset / (2. * sigma * sigma)) / (2.506_628_3 * sigma);
            let row = py - offset;
            let [left, right] = match row > 0. {
                true => [self.radii[3], self.radii[2]],
                false => [self.radii[0], self.radii[1]],
            };
            let reach = |radius: f32| {
                let d = (self.half[1] - radius - row.abs()).min(0.);
                self.half[0] - radius + (radius * radius - d * d).max(0.).sqrt()
            };
            let (left, right) = (reach(left), reach(right));
            let weight = weight * step * 0.5;
            for (i, out) in out.iter_mut().enumerate() {
                let x = px + i as f32;
                let sum = erf((x + left) * per_sigma) - erf((x - right) * per_sigma);
                *out += sum * weight;
            }
        }
    }
}

/// The corners of a box or a shadow. All with the same key look the same, also in the mirror.
#[derive(Clone, Copy, Debug)]
pub(super) struct Corners {
    pub low: [i32; 2],
    pub high: [i32; 2],
    /// Pixels from a corner after which nothing changes.
    pub side: i32,
    key: CornerKey,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CornerKey {
    radius: u32,
    border: u32,
    is_shadow: bool,
    /// The size along an axis on which both corners meet, or zero.
    size: [i32; 2],
    /// Whether the first pixel is the second one of its block for `fwidth`.
    odd: [bool; 2],
}
impl Corners {
    const MOST: i32 = 400;
    /// The key of the table for a corner, which is the right or lower one if `far` is set.
    pub fn key(&self, far: [bool; 2]) -> CornerKey {
        let odd = |i: usize| match far[i] {
            _ if self.key.is_shadow => false,
            true => self.high[i] % 2 != 0,
            false => self.low[i] % 2 != 0,
        };
        CornerKey {
            odd: [odd(0), odd(1)],
            ..self.key
        }
    }
    /// The columns or rows in which all pixels have the same cover.
    pub fn middle(&self, axis: usize) -> [i32; 2] {
        match self.key.size[axis] {
            0 => [self.low[axis] + self.side, self.high[axis] - self.side],
            _ => [self.high[axis]; 2],
        }
    }
    /// Where a pixel is in the table of its corner, and whether that is the far one.
    pub fn index(&self, axis: usize, v: i32) -> (i32, bool) {
        let near = v - self.low[axis];
        if self.key.size[axis] != 0 {
            return (near, false);
        }
        let far = self.high[axis] - 1 - v;
        (near.min(far).min(self.side - 1), far < near)
    }
    /// The columns and rows of its table.
    pub fn table_size(&self) -> [i32; 2] {
        self.key.size.map(|v| if v == 0 { self.side } else { v })
    }
    /// The cover of the outer shape and of the border, for all pixels of a table.
    pub fn table(&self, key: CornerKey) -> Vec<[u16; 2]> {
        let [width, height] = self.table_size();
        let radius = f32::from_bits(key.radius);
        let border = f32::from_bits(key.border);
        let mut shape = Shape {
            low: [0.; 2],
            high: [0.; 2],
            center: [0.; 2],
            half: [0.; 2],
            radii: [radius; 4],
            largest: radius,
            border,
            is_shadow: key.is_shadow,
        };
        let reach = shape.reach();
        // The first pixel is at zero or one, and the other corners are far away or in the table.
        let start = key.odd.map(i32::from);
        for i in 0..2 {
            let size = match key.size[i] {
                0 => 2 * self.side,
                both => both - 2 * reach,
            } as f32;
            shape.low[i] = (start[i] + reach) as f32;
            shape.high[i] = shape.low[i] + size;
            shape.half[i] = size * 0.5;
            shape.center[i] = shape.low[i] + shape.half[i];
        }
        let whole = |v: f32| (v.clamp(0., 1.) * 65535. + 0.5) as u16;
        let mut row = vec![0.; width as usize];
        let mut table = Vec::with_capacity(width as usize * height as usize);
        for y in start[1]..start[1] + height {
            if key.is_shadow {
                shape.shadow_row(y, start[0], &mut row);
                table.extend(row.iter().map(|v| [whole(*v), 0]));
                continue;
            }
            table.extend((start[0]..start[0] + width).map(|x| {
                let [outer, inner] = shape.parts(x, y);
                [whole(outer), whole(outer - inner)]
            }));
        }
        table
    }
}
/// Shrinks radii so that neighbors fit their side, then to half the shorter side.
fn fitted(r: [f32; 4], [w, h]: [f32; 2]) -> [f32; 4] {
    let room = |side: f32, sum: f32| side / sum.max(1e-6);
    let factor = room(w, r[0] + r[1])
        .min(room(w, r[3] + r[2]))
        .min(room(h, r[0] + r[3]))
        .min(room(h, r[1] + r[2]))
        .min(1.);
    r.map(|r| (r * factor).min(w.min(h) * 0.5).max(0.))
}
fn rounded_box_distance(p: [f32; 2], half: [f32; 2], r: [f32; 4]) -> f32 {
    let radius = match (p[0] > 0., p[1] > 0.) {
        (false, false) => r[0],
        (true, false) => r[1],
        (true, true) => r[2],
        (false, true) => r[3],
    };
    let x = p[0].abs() - half[0] + radius;
    let y = p[1].abs() - half[1] + radius;
    let outside = match (x > 0., y > 0.) {
        (true, true) => (x * x + y * y).sqrt(),
        _ => x.max(y).max(0.),
    };
    outside + x.max(y).min(0.) - radius
}
#[inline(always)]
fn erf(x: f32) -> f32 {
    let a = x.abs();
    let r = 1. + (0.278_393 + (0.230_389 + 0.000_972 * a + 0.078_108 * a * a) * a) * a;
    let r = r * r;
    (1. - 1. / (r * r)).copysign(x)
}
/// The exponential function for numbers from -5 to 0. That of the system differs between them.
fn exp(x: f32) -> f32 {
    let part = f64::from(x) / 1024.;
    let mut e = 1. + part * (1. + part * (0.5 + part / 6.));
    for _ in 0..10 {
        e *= e;
    }
    e as f32
}

#[cfg(test)]
mod tests {
    use super::{super::light::ONE, *};

    #[test]
    fn the_exponential_function_is_exact_enough() {
        for i in 0..=500 {
            let x = i as f32 / -100.;
            assert!((exp(x) - x.exp()).abs() < 1e-6, "{x}");
        }
    }
    #[test]
    fn a_full_share_is_one() {
        assert_eq!(share(1.), ONE);
        assert_eq!(share(0.), 0);
        assert_eq!(share(f32::NAN), 0);
    }
    /// Also where the box is shorter than its blurred corners, along one axis or both.
    #[test]
    fn the_tables_of_shadows_have_their_cover() {
        let place = Place {
            offset: [0.; 2],
            scale: 1.,
            opacity: 1.,
            clip: Area::of_size([200; 2]),
        };
        for size in [[20., 9.], [90., 12.], [7., 80.], [120., 120.]] {
            for (radius, blur) in [(0., 5.), (6., 3.), (30., 7.5)] {
                let instance = Instance {
                    rect: [31., 40., size[0], size[1]],
                    shape: [radius; 4],
                    border: blur,
                    space_kind: Instance::pack(0, Kind::Shadow),
                    ..Instance::default()
                };
                let shape = Shape::new(&instance, &place).unwrap();
                let corners = shape.corners().unwrap();
                let width = corners.table_size()[0];
                let table = corners.table(corners.key([false; 2]));
                let ([left, top], [right, bottom]) = (corners.low, corners.high);
                let mut row = vec![0.; (right - left) as usize];
                for y in top..bottom {
                    shape.shadow_row(y, left, &mut row);
                    for (x, cover) in (left..).zip(&row) {
                        let cell = corners.index(1, y).0 * width + corners.index(0, x).0;
                        let kept = f32::from(table[cell as usize][0]) / 65535.;
                        let cover = cover.clamp(0., 1.);
                        assert!((kept - cover).abs() < 1e-4, "{size:?} {blur} {x} {y}");
                    }
                }
            }
        }
    }
    #[test]
    fn a_row_has_the_shares_of_its_pixels() {
        let place = Place {
            offset: [0.; 2],
            scale: 1.,
            opacity: 1.,
            clip: Area::of_size([200; 2]),
        };
        let mut row = Vec::new();
        for i in 0..400 {
            let part = |n: i32, of: i32| (i * n % of) as f32;
            let instance = Instance {
                rect: [
                    part(7, 13) * 0.31 - 2.,
                    part(5, 11) * 0.27 - 1.,
                    part(3, 17) * 1.7 + 0.4,
                    part(11, 19) * 1.3 + 0.6,
                ],
                shape: [part(1, 4), part(3, 5), part(1, 7), part(5, 3)].map(|r| r * 1.1),
                border: part(1, 5) * 0.6,
                space_kind: Instance::pack(0, Kind::Box),
                ..Instance::default()
            };
            let shape = Shape::new(&instance, &place).unwrap();
            let alphas = [1., 0.7];
            for y in -4..32 {
                let start = i % 9 - 4;
                let columns = [start, start + (i + y).rem_euclid(39)];
                row.clear();
                shape.share_row(y, columns, alphas, &mut row);
                let each = (columns[0]..columns[1]).map(|x| shape.shares(x, y, alphas));
                assert_eq!(row, each.collect::<Vec<_>>(), "{instance:?} {y}");
            }
        }
    }
    #[test]
    fn the_flat_part_of_a_box_has_the_cover_of_its_center() {
        let place = Place {
            offset: [0.; 2],
            scale: 1.,
            opacity: 1.,
            clip: Area::of_size([200; 2]),
        };
        for (radius, border, x) in [(0., 0., 11.), (6., 1.5, 10.3), (0., 2., 10.), (9., 0., 10.)] {
            let instance = Instance {
                rect: [x, 10., 80., 60.4],
                shape: [radius; 4],
                border,
                space_kind: Instance::pack(0, Kind::Box),
                ..Instance::default()
            };
            let shape = Shape::new(&instance, &place).unwrap();
            let Area([l, t, r, b]) = shape.flat();
            assert!(l < r && t < b);
            let [columns, rows] = [shape.columns(), shape.rows()];
            for y in 0..100 {
                for x in 0..100 {
                    let here = shape.shares(x, y, [1.; 2]);
                    if shape.is_flat_in(Area([x, y, x + 1, y + 1])) {
                        assert_eq!(here, [ONE, 0], "{x} {y}");
                    }
                    if (columns[0]..columns[1]).contains(&x) {
                        assert_eq!(here, shape.shares(columns[0], y, [1.; 2]), "{x} {y}");
                    }
                    if (rows[0]..rows[1]).contains(&y) {
                        assert_eq!(here, shape.shares(x, rows[0], [1.; 2]), "{x} {y}");
                    }
                    if !shape.area().contains(Area([x, y, x + 1, y + 1])) {
                        assert_eq!(here, [0, 0], "{x} {y}");
                    }
                }
            }
        }
    }
}
