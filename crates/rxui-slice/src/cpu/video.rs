//! Pictures of videos: two planes that become colors in each frame.
use super::{
    area::Area,
    light::{Light, share},
    paint::Canvas,
    shape::Place,
};
use crate::scene::Nv12;

/// The last picture of a video.
#[derive(Debug, Default)]
pub(super) struct Picture {
    pub size: [u32; 2],
    luma: Vec<u8>,
    chroma: Vec<u8>,
    /// Differs for each picture.
    pub version: u64,
}
impl Picture {
    pub fn replace(&mut self, new: &Nv12<'_>) {
        self.size = new.size;
        self.version += 1;
        for (plane, new) in [(&mut self.luma, new.luma), (&mut self.chroma, new.chroma)] {
            plane.clear();
            plane.extend_from_slice(new);
        }
    }
}
/// Where a picture is, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct VideoPlace {
    low: [f32; 2],
    size: [f32; 2],
    opacity: f32,
    pub area: Area,
}
impl VideoPlace {
    /// Fits a picture into a rectangle of a space, and keeps its aspect.
    pub fn new([x, y, w, h]: [f32; 4], picture: [u32; 2], place: &Place) -> Option<Self> {
        let picture = picture.map(|v| v as f32);
        let fit = (w / picture[0]).min(h / picture[1]);
        let size = picture.map(|v| v * fit);
        let low = place.at([x + (w - size[0]) * 0.5, y + (h - size[1]) * 0.5]);
        let size = size.map(|v| v * place.scale);
        let first = |v: f32| (v - 0.5).ceil();
        let (right, bottom) = (low[0] + size[0], low[1] + size[1]);
        let area = Area::new([first(low[0]), first(low[1]), first(right), first(bottom)]);
        // Not a number is no size either.
        (size[0] > 0. && size[1] > 0.).then_some(Self {
            low,
            size,
            opacity: place.opacity,
            area: area.and(place.clip),
        })
    }
}

/// Brightness and color differences have this many steps per step of the picture, so that the
/// means of neighbors are exact.
const STEPS: i32 = 16;

/// One value of a row that is made from two texels of a plane.
#[derive(Clone, Copy, Debug)]
struct Pick {
    first: u32,
    second: u32,
    /// Of 256.
    share: i32,
}
/// Rows that are used again.
#[derive(Debug, Default)]
pub(super) struct VideoRows {
    /// Brightness, blue difference and red difference for each pixel.
    rows: [Vec<i16>; 3],
    /// The mean of two rows of a plane.
    mean: Vec<i16>,
    picks: [Vec<Pick>; 2],
    colors: Vec<u32>,
}
impl VideoRows {
    pub fn paint(
        &mut self,
        picture: &Picture,
        place: &VideoPlace,
        light: &Light,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        if area.is_empty() {
            return;
        }
        let Area([left, top, right, bottom]) = area;
        let count = (right - left) as usize;
        let size = picture.size.map(|v| v as i32);
        // The texels for a pixel, in a plane with a number of texels along an axis.
        let pick = |v: i32, axis: usize, texels: i32| {
            let part = (v as f32 + 0.5 - place.low[axis]) / place.size[axis];
            let steps = ((part * texels as f32 - 0.5) * 256.).round() as i32;
            let limit = |v: i32| v.clamp(0, texels - 1) as u32;
            Pick {
                first: limit(steps >> 8),
                second: limit((steps >> 8) + 1),
                share: steps & 255,
            }
        };
        for (picks, texels) in self.picks.iter_mut().zip([size[0], size[0] / 2]) {
            picks.clear();
            picks.extend((left..right).map(|x| pick(x, 0, texels)));
        }
        let first = self.picks[0][0];
        let is_exact = picture
            .size
            .iter()
            .zip(place.size)
            .all(|(a, b)| *a as f32 == b)
            && first.share == 0
            && place.low[0].fract() == 0.
            && place.low[1].fract() == 0.;
        for row in &mut self.rows {
            row.resize(count, 0);
        }
        let share = share(place.opacity);
        let order = canvas.ordered([0, 1, 2, 3]);
        let width = size[0] as usize;
        for y in top..bottom {
            let [luma, blue, red] = &mut self.rows;
            let at = pick(y, 1, size[1]);
            if is_exact {
                let start = at.first as usize * width + first.first as usize;
                for (to, from) in luma.iter_mut().zip(&picture.luma[start..start + count]) {
                    *to = i16::from(*from) * STEPS as i16;
                }
            } else {
                mean_of_rows(&mut self.mean, &picture.luma, width, at);
                for (to, pick) in luma.iter_mut().zip(&self.picks[0]) {
                    *to = pick.of(&self.mean, 1, 0);
                }
            }
            mean_of_rows(
                &mut self.mean,
                &picture.chroma,
                width,
                pick(y, 1, size[1] / 2),
            );
            if is_exact {
                between(&self.mean, first.first as usize, blue, red);
            } else {
                for ((blue, red), pick) in blue.iter_mut().zip(red).zip(&self.picks[1]) {
                    *blue = pick.of(&self.mean, 2, 0);
                    *red = pick.of(&self.mean, 2, 1);
                }
            }
            let row = canvas.row(y, left, right);
            if share == super::light::ONE {
                convert(&self.rows, order, row);
                continue;
            }
            self.colors.resize(count, 0);
            convert(&self.rows, order, &mut self.colors);
            for (pixel, color) in row.iter_mut().zip(&self.colors) {
                let mut color = color
                    .to_ne_bytes()
                    .map(|v| u32::from(light.decode[usize::from(v)]));
                color[3] = 65535;
                *pixel = light.mix(*pixel, &color, share);
            }
        }
    }
}
impl Pick {
    fn of(&self, row: &[i16], step: usize, offset: usize) -> i16 {
        let at = |i: u32| i32::from(row[i as usize * step + offset]);
        ((at(self.first) * (256 - self.share) + at(self.second) * self.share + 128) >> 8) as i16
    }
}
fn mean_of_rows(out: &mut Vec<i16>, plane: &[u8], width: usize, pick: Pick) {
    let row = |i: u32| &plane[i as usize * width..][..width];
    let share = pick.share as i16 / 16;
    out.clear();
    out.extend(
        (row(pick.first).iter().zip(row(pick.second)))
            .map(|(a, b)| i16::from(*a) * (STEPS as i16 - share) + i16::from(*b) * share),
    );
}
/// The color differences between the texels of a plane that has half the size. A pixel is a
/// quarter of a texel from the center of its own.
fn between(mean: &[i16], first: usize, blue: &mut [i16], red: &mut [i16]) {
    let (texels, _) = mean.as_chunks::<2>();
    let last = texels.len() - 1;
    let mix = |near: [i16; 2], far: [i16; 2]| {
        let one = |i: usize| (near[i] * 3 + far[i] + 2) >> 2;
        [one(0), one(1)]
    };
    for (i, (blue, red)) in blue.iter_mut().zip(red).enumerate() {
        let x = first + i;
        let near = x / 2;
        let far = if x.is_multiple_of(2) {
            near.saturating_sub(1)
        } else {
            (near + 1).min(last)
        };
        [*blue, *red] = mix(texels[near], texels[far]);
    }
}
/// BT.709 in limited range to sRGB values, which are those of the picture.
fn convert(rows: &[Vec<i16>; 3], order: [usize; 4], out: &mut [u32]) {
    // For the steps of the rows, and with 16 bits after the point.
    const fn factor(v: f64) -> i32 {
        (v * 65536. / STEPS as f64 + 0.5) as i32
    }
    const Y: i32 = factor(255. / 219.);
    const RED: i32 = factor(1.5748 * 255. / 224.);
    const GREEN: [i32; 2] = [factor(0.1873 * 255. / 224.), factor(0.4681 * 255. / 224.)];
    const BLUE: i32 = factor(1.8556 * 255. / 224.);
    let shifts = order.map(|i| i as u32 * 8);
    let [luma, blue, red] = rows;
    for (((out, y), u), v) in out.iter_mut().zip(luma).zip(blue).zip(red) {
        let y = (i32::from(*y) - 16 * STEPS) * Y + (1 << 15);
        let (u, v) = (i32::from(*u) - 128 * STEPS, i32::from(*v) - 128 * STEPS);
        let limit = |v: i32| (v >> 16).clamp(0, 255) as u32;
        let red = limit(y + v * RED);
        let green = limit(y - u * GREEN[0] - v * GREEN[1]);
        let blue = limit(y + u * BLUE);
        *out = (red << shifts[0] | green << shifts[1] | blue << shifts[2] | 255 << 24).to_le();
    }
}
