//! Images: pixels in full color, filtered as a GPU does it with two levels.
use super::{
    Format,
    area::Area,
    light::{Light, ONE, part, share},
    paint::Canvas,
    shape::{Place, Shape},
};
use crate::{image::Image, scene::Instance};
use std::ops::Range;

/// An image of a frame.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shown {
    /// Its instance.
    pub at: u32,
    pub image: Image,
    pub levels: Range<u32>,
}

/// The two texels next to a pixel along an axis, and the weight of the second one of 256.
#[derive(Clone, Copy, Debug)]
struct Pick {
    first: u32,
    second: u32,
    weight: u32,
}
type Texel = [u32; 4];
fn mean(a: &Texel, b: &Texel, weight: u32) -> Texel {
    std::array::from_fn(|i| (a[i] * (256 - weight) + b[i] * weight + 128) >> 8)
}
/// Texels that a row of pixels needs from one row of a level.
#[derive(Debug, Default)]
struct Row {
    /// The row of the level, if it is known.
    y: Option<u32>,
    light: Vec<Texel>,
}
/// One level of an image, for some columns of pixels.
#[derive(Debug, Default)]
struct Sampler {
    columns: Vec<Pick>,
    /// Neighbors have a place of their own, so the next row of pixels finds them again.
    rows: [Row; 2],
    light: Vec<Texel>,
}
impl Sampler {
    fn start(&mut self, columns: impl Iterator<Item = Pick>) {
        self.columns.clear();
        self.columns.extend(columns);
        self.rows.iter_mut().for_each(|row| row.y = None);
    }
    fn row(&mut self, light: &Light, texels: &[[u8; 4]], width: u32, pick: Pick) {
        for y in [pick.first, pick.second] {
            let row = &mut self.rows[(y & 1) as usize];
            if row.y == Some(y) {
                continue;
            }
            row.y = Some(y);
            let texels = &texels[y as usize * width as usize..][..width as usize];
            let texel = |x: u32| {
                let [r, g, b, a] = texels[x as usize];
                let of = |v: u8| u32::from(light.decode[usize::from(v)]);
                [of(r), of(g), of(b), u32::from(a) * 257]
            };
            row.light.clear();
            row.light
                .extend(self.columns.iter().map(|pick| match pick.weight {
                    0 => texel(pick.first),
                    weight => mean(&texel(pick.first), &texel(pick.second), weight),
                }));
        }
        let [first, second] = [pick.first, pick.second].map(|y| &self.rows[(y & 1) as usize]);
        self.light.clear();
        if pick.weight == 0 {
            self.light.extend_from_slice(&first.light);
        } else {
            let both = first.light.iter().zip(&second.light);
            self.light
                .extend(both.map(|(a, b)| mean(a, b, pick.weight)));
        }
    }
}

/// Memory that is used again for the next image.
#[derive(Debug, Default)]
pub(super) struct ImageRows {
    levels: [Sampler; 2],
    shares: Vec<[u32; 2]>,
}
impl ImageRows {
    pub fn paint(
        &mut self,
        shown: &Shown,
        instance: &Instance,
        place: &Place,
        light: &Light,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        let Some(shape) = Shape::new(instance, place) else {
            return;
        };
        let image = &shown.image;
        let levels = shown.levels.clone();
        let ([width, height], texels) = image.level(levels.start);
        let (texels, _) = texels.as_chunks::<4>();
        let part_shown = [instance.color, instance.border_color].map(|v| f32::from_bits(v.0));
        let [low, size] = shape.bounds();
        // The numbers of `image_color` in the shader.
        let per_pixel = [
            width as f32 * part_shown[0] / size[0],
            height as f32 * part_shown[1] / size[1],
        ];
        let level = per_pixel[0].max(per_pixel[1]).log2();
        let is_near = level <= 1. / 256.;
        let pick = |pixel: i32, axis: usize, side: u32| {
            let at = (pixel as f32 + 0.5 - low[axis]) / size[axis];
            let side_f = side as f32;
            let texel = (at - 0.5) * part_shown[axis] * side_f + side_f * 0.5 - 0.5;
            let whole = texel.round();
            // With one texel per pixel, a small error of the place would mix two texels.
            let texel = match is_near && (texel - whole).abs() < 1. / 64. {
                true => whole,
                false => texel,
            };
            // A GPU has 256 steps between two texels.
            let steps = (texel * 256.).round() as i32;
            let limit = |v: i32| v.clamp(0, side as i32 - 1) as u32;
            Pick {
                first: limit(steps >> 8),
                second: limit((steps >> 8) + 1),
                weight: (steps & 255) as u32,
            }
        };
        let Area([left, top, right, bottom]) = area;
        let opacity = share(place.opacity);
        // All of it has the same share.
        let whole = shape.plain().is_some_and(|plain| plain.contains(area));
        // The second level is only there if the size is between both.
        let mix = match levels.end - levels.start {
            2 => (level.clamp(0., 1.) * 256.).round() as u32,
            _ => 0,
        };
        self.levels[0].start((left..right).map(|x| pick(x, 0, width)));
        let is_exact = mix == 0
            && opacity == ONE
            && image.is_opaque()
            && level.abs() <= 1. / 256.
            && self.levels[0].columns.iter().all(|c| c.weight == 0);
        let second = (mix > 0).then(|| image.level(levels.start + 1));
        if let Some(([width, _], _)) = second {
            self.levels[1].start((left..right).map(|x| pick(x, 0, width)));
        }
        for y in top..bottom {
            let at = pick(y, 1, height);
            if whole && is_exact && at.weight == 0 {
                let texels = &texels[at.first as usize * width as usize..][..width as usize];
                let first = self.levels[0].columns[0].first as usize;
                // A step of one texel at the edge can repeat it.
                if first + (right - left) as usize <= texels.len() {
                    copy(canvas.format, canvas.row(y, left, right), &texels[first..]);
                    continue;
                }
            }
            self.levels[0].row(light, texels, width, at);
            if let Some(([width, height], pixels)) = second {
                let (texels, _) = pixels.as_chunks::<4>();
                self.levels[1].row(light, texels, width, pick(y, 1, height));
                let [first, second] = &mut self.levels;
                for (a, b) in first.light.iter_mut().zip(&second.light) {
                    *a = mean(a, b, mix);
                }
            }
            self.shares.clear();
            if whole {
                self.shares.resize((right - left) as usize, [opacity, 0]);
            } else {
                shape.image_row(y, [left, right], place.opacity, &mut self.shares);
            }
            let format = canvas.format;
            let row = canvas.row(y, left, right);
            for ((pixel, own), [share, _]) in
                row.iter_mut().zip(&self.levels[0].light).zip(&self.shares)
            {
                let own = match share {
                    0 => continue,
                    &ONE => *own,
                    share => own.map(|v| part(v, *share)),
                };
                *pixel = light.add(*pixel, &format.ordered(own));
            }
        }
    }
}
fn copy(format: Format, row: &mut [u32], texels: &[[u8; 4]]) {
    for (pixel, texel) in row.iter_mut().zip(texels) {
        *pixel = u32::from_ne_bytes(format.ordered(*texel));
    }
}
