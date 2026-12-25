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
        _ => Kind::Empty,
    }
}
pub(super) const fn space(instance: &Instance) -> usize {
    (instance.space_kind & 0xff_ffff) as usize
}
/// The first pixel whose center is not before an edge.
fn pixel(edge: f32) -> f32 {
    (edge - 0.5).ceil()
}
/// An edge after adding a place to an offset. The sum is not exact far down in a list, so one
/// that is nearly at a pixel is moved there. A scrolled box then looks the same.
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

/// A glyph image, or a part of one, in pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Image {
    pub low: [f32; 2],
    pub size: [f32; 2],
    /// One texel per pixel, on whole pixels.
    pub exact: bool,
}
impl Image {
    pub fn new(instance: &Instance, place: &Place) -> Self {
        let [x, y, w, h] = instance.rect;
        let low = place.at([x, y]);
        let size = [w * place.scale, h * place.scale];
        let texels = [instance.shape[2], instance.shape[3]];
        let near = |i: usize| (size[i] - texels[i]).abs() < 1. / 64.;
        if kind(instance) == Kind::Glyph && near(0) && near(1) {
            // As in the shader, so that all glyphs of a text are on the same side.
            let low = low.map(|v| (v + 0.5 - 1. / 128.).floor());
            return Self {
                low,
                size: texels,
                exact: true,
            };
        }
        Self {
            low,
            size,
            exact: false,
        }
    }
    pub fn area(&self) -> Area {
        let [x, y] = self.low;
        let [w, h] = self.size;
        Area::new([pixel(x), pixel(y), pixel(x + w), pixel(y + h)])
    }
}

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
    pub fn new(instance: &Instance, place: &Place) -> Option<Self> {
        let [x, y, w, h] = instance.rect;
        let low = [x, y].map(|v| v * place.scale);
        let high = [low[0] + w * place.scale, low[1] + h * place.scale];
        let [low, high] = [low, high].map(|v| [0, 1].map(|i| edge(place.offset[i], v[i])));
        let size = [high[0] - low[0], high[1] - low[1]];
        // This also leaves out what is not a number.
        if !(size[0] > 0. && size[1] > 0.) {
            return None;
        }
        let radii = match instance.shape == [0.; 4] {
            true => [0.; 4],
            false => fitted(instance.shape.map(|r| r * place.scale), size),
        };
        let border = (instance.border * place.scale).max(0.);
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
    /// The pixels that it can cover.
    pub fn area(&self) -> Area {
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
    /// A square box on whole pixels, without a border.
    fn is_plain(&self) -> bool {
        self.largest == 0.
            && self.border == 0.
            && [self.low, self.high]
                .as_flattened()
                .iter()
                .all(|v| v.fract() == 0.)
    }
    /// The pixels of a plain box.
    pub fn plain(&self) -> Option<Area> {
        let ([l, t], [r, b]) = (self.low, self.high);
        self.is_plain().then(|| Area::new([l, t, r, b]))
    }
    /// The part where all pixels have the same cover. For a plain box, corners are apart.
    pub fn flat(&self) -> Area {
        if let Some(area) = self.plain() {
            return area;
        }
        if self.is_shadow {
            return Area::NONE;
        }
        let ([l, t], [r, b]) = (self.low, self.high);
        let edge = self.zone();
        Area::new([l + edge, t + edge, r - edge, b - edge].map(f32::ceil))
    }
    /// The distance from an edge after which a row or column of pixels no longer changes.
    fn zone(&self) -> f32 {
        if self.is_shadow {
            // The sums get no closer to one here than 16 bits can show.
            self.largest + 4.5 * self.border + 1.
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
        let distance = |x, y| rounded_box_distance(self.local(x, y), half, radii);
        let here = distance(x, y);
        // `fwidth` compares the pixels of a block of two by two.
        let change = (distance(x ^ 1, y) - here).abs() + (distance(x, y ^ 1) - here).abs();
        let one =
            |i: usize| (half[i] - p[i] + 0.5).clamp(0., 1.) - (-half[i] - p[i] + 0.5).clamp(0., 1.);
        (0.5 - here / change.max(1e-6))
            .clamp(0., 1.)
            .min(one(0) * one(1))
    }
    /// The corner pixels of a plain box that `fwidth` makes weaker, with their cover. Both
    /// neighbors in the block of such a pixel are outside.
    pub fn weak_corners(&self) -> impl Iterator<Item = [i32; 2]> + use<> {
        let Area([l, t, r, b]) = self.plain().unwrap_or(Area::NONE);
        let xs = [Some(l), (r - 1 != l).then_some(r - 1)];
        let ys = [Some(t), (b - 1 != t).then_some(b - 1)];
        let is_out = |v: i32, low: i32, high: i32| !(low..high).contains(&(v ^ 1));
        let xs = xs.into_iter().flatten().filter(move |x| is_out(*x, l, r));
        xs.flat_map(move |x| {
            let ys = ys.into_iter().flatten().filter(move |y| is_out(*y, t, b));
            ys.map(move |y| [x, y])
        })
    }
    /// Whether a color that covers everything hides all below it in an area.
    pub fn is_flat_in(&self, area: Area) -> bool {
        self.flat().contains(area) && !self.weak_corners().any(|[x, y]| area.has(x, y))
    }
    /// Whether the picture stays the same when it moves by whole pixels.
    pub fn moves_exactly(&self, by: [i32; 2]) -> bool {
        let whole = |v: f32| v.fract() == 0.;
        let on_pixels = self.low.into_iter().chain(self.high).all(whole);
        // The blocks of `fwidth` do not move with it, so another corner can become weak.
        let same_blocks = by.iter().all(|v| v % 2 == 0);
        on_pixels && (self.is_shadow || same_blocks || !self.has_weak_corner(by))
    }
    /// Whether a corner is weak here or after a move. That of any other box can be.
    fn has_weak_corner(&self, by: [i32; 2]) -> bool {
        let moved = |by: [i32; 2]| Self {
            low: [self.low[0] + by[0] as f32, self.low[1] + by[1] as f32],
            high: [self.high[0] + by[0] as f32, self.high[1] + by[1] as f32],
            ..*self
        };
        let is_weak = |by| moved(by).weak_corners().next().is_some();
        !self.is_plain() || is_weak([0; 2]) || is_weak(by)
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
                    if !shape.area().has(x, y) {
                        assert_eq!(here, [0, 0], "{x} {y}");
                    }
                }
            }
        }
    }
}
