//! Pictures of videos: two planes that become colors in each frame.
use super::{
    CpuError, Format, LIMIT,
    area::Area,
    kernel,
    light::{Light, share},
    paint::Canvas,
    shape::Place,
};
use crate::{scene::Nv12, valid::picture_is_valid};

/// The last picture of a video.
#[derive(Debug, Default)]
pub(super) struct Picture {
    pub size: [u32; 2],
    luma: Vec<u8>,
    chroma: Vec<u8>,
    /// Differs for each picture.
    pub version: u64,
    /// The window system shows it below the content, which has a hole at its place.
    pub is_below: bool,
}
impl Picture {
    pub fn put_below(&mut self, size: [u32; 2]) {
        if !self.is_below || self.size != size {
            *self = Self {
                size,
                version: self.version + 1,
                is_below: true,
                ..Self::default()
            };
        }
    }
    pub fn replace(&mut self, new: &Nv12<'_>) {
        self.is_below = false;
        self.size = new.size;
        self.version += 1;
        for (plane, new) in [(&mut self.luma, new.luma), (&mut self.chroma, new.chroma)] {
            plane.clear();
            plane.extend_from_slice(new);
        }
    }
}
impl Picture {
    pub fn planes(&self) -> Nv12<'_> {
        Nv12 {
            size: self.size,
            luma: &self.luma,
            chroma: &self.chroma,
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
        // Not a number is no size either.
        let mut new = (size[0] > 0. && size[1] > 0.).then_some(Self {
            low,
            size,
            opacity: place.opacity,
            area: place.clip,
        })?;
        new.area = new.area.and(new.whole());
        Some(new)
    }
    /// All pixels of the picture, also those that are clipped.
    pub fn whole(&self) -> Area {
        let first = |v: f32| (v - 0.5).ceil();
        let [left, top] = self.low;
        let [right, bottom] = [left + self.size[0], top + self.size[1]];
        Area::new([left, top, right, bottom].map(first))
    }
    /// Makes a hole in the content, through which the picture shows.
    pub fn punch(&self, light: &Light, area: Area, canvas: &mut Canvas<'_>) {
        if area.is_empty() {
            return;
        }
        let share = share(self.opacity);
        let Area([left, top, right, bottom]) = area;
        for y in top..bottom {
            let row = canvas.row(y, left, right);
            if share == super::light::ONE {
                row.fill(0);
                continue;
            }
            for pixel in row {
                *pixel = light.less(*pixel, share);
            }
        }
    }
}

/// Brightness and color differences have this many steps per step of the picture, so that the
/// means of neighbors are exact.
pub(super) const STEPS: i32 = 16;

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
    near: Vec<[i16; 2]>,
    picks: [Vec<Pick>; 2],
    colors: Vec<u32>,
}
impl VideoRows {
    pub fn paint(
        &mut self,
        picture: &Nv12<'_>,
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
            // Color differences come in pairs.
            row.resize(count.next_multiple_of(2), 0);
        }
        let share = share(place.opacity);
        let red_first = canvas.format == Format::Rgba;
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
                mean_of_rows(&mut self.mean, picture.luma, width, at);
                for (to, pick) in luma.iter_mut().zip(&self.picks[0]) {
                    *to = pick.of(&self.mean, 1, 0);
                }
            }
            mean_of_rows(
                &mut self.mean,
                picture.chroma,
                width,
                pick(y, 1, size[1] / 2),
            );
            if is_exact && first.first.is_multiple_of(2) {
                between(
                    &self.mean,
                    first.first as usize / 2,
                    &mut self.near,
                    [blue, red],
                );
            } else {
                for ((blue, red), pick) in blue.iter_mut().zip(red).zip(&self.picks[1]) {
                    *blue = pick.of(&self.mean, 2, 0);
                    *red = pick.of(&self.mean, 2, 1);
                }
            }
            let row = canvas.row(y, left, right);
            if share == super::light::ONE {
                kernel::convert(&self.rows, red_first, row);
                continue;
            }
            self.colors.resize(count, 0);
            kernel::convert(&self.rows, red_first, &mut self.colors);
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
/// Turns pictures into pixels of the same size, for a window system that takes no planes.
#[derive(Debug)]
pub struct Converter {
    rows: VideoRows,
    light: Light,
}
impl Default for Converter {
    fn default() -> Self {
        Self {
            rows: VideoRows::default(),
            light: Light::new(),
        }
    }
}
impl Converter {
    /// Writes a picture as blue, green, red and alpha, with `stride` bytes from one row to the
    /// next.
    ///
    /// # Errors
    ///
    /// Fails if the picture is not valid or if `pixels` has another size.
    pub fn convert(
        &mut self,
        picture: &Nv12<'_>,
        pixels: &mut [u8],
        stride: usize,
    ) -> Result<(), CpuError> {
        if !picture_is_valid(picture, LIMIT) {
            return Err(CpuError::InvalidPicture);
        }
        let [width, height] = picture.size.map(|v| v as usize);
        if stride < width * 4
            || !stride.is_multiple_of(4)
            || stride.checked_mul(height) != Some(pixels.len())
        {
            return Err(CpuError::InvalidTarget);
        }
        let pixels = bytemuck::try_cast_slice_mut(pixels).map_err(|_| CpuError::InvalidTarget)?;
        let area = Area::of_size(picture.size);
        let place = VideoPlace {
            low: [0.; 2],
            size: picture.size.map(|v| v as f32),
            opacity: 1.,
            area,
        };
        let mut canvas = Canvas {
            pixels,
            stride: stride / 4,
            top: 0,
            format: Format::Bgra,
            is_layer: false,
        };
        (self.rows).paint(picture, &place, &self.light, area, &mut canvas);
        Ok(())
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
/// quarter of a texel from the center of its own. The first pixel belongs to texel `first`.
fn between(mean: &[i16], first: usize, near: &mut Vec<[i16; 2]>, [blue, red]: [&mut [i16]; 2]) {
    let (texels, _) = mean.as_chunks::<2>();
    let blue = blue.as_chunks_mut::<2>().0;
    let red = red.as_chunks_mut::<2>().0;
    // With a neighbor on both sides, the loop has no conditions.
    let inside = first.saturating_sub(1)..(first + blue.len() + 1).min(texels.len());
    near.clear();
    near.extend((first == 0).then_some(texels[0]));
    near.extend_from_slice(&texels[inside]);
    near.resize(blue.len() + 2, texels[texels.len() - 1]);
    let one = |own: i16, other: i16| (own * 3 + other + 2) >> 2;
    for ((blue, red), [before, own, after]) in blue.iter_mut().zip(red).zip(near.array_windows()) {
        *blue = [one(own[0], before[0]), one(own[0], after[0])];
        *red = [one(own[1], before[1]), one(own[1], after[1])];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_converter_writes_bgra_and_leaves_the_space_after_rows() {
        let picture = |luma| Nv12 {
            size: [4, 2],
            luma,
            // Red on the left, no color on the right.
            chroma: &[102, 240, 128, 128],
        };
        let mut converter = Converter::default();
        let mut pixels = vec![7_u8; 20 * 2];
        let luma = [63, 63, 16, 235, 63, 63, 126, 16];
        (converter.convert(&picture(&luma), &mut pixels, 20)).unwrap();
        let [b, g, r, a] = pixels.as_chunks::<4>().0[0];
        assert!(r > 250 && g < 5 && b < 5 && a == 255, "{:?}", [b, g, r, a]);
        assert_eq!(pixels[16..20], [7; 4]);
        for (stride, bytes) in [(12, 24), (20, 39), (18, 36), (usize::MAX / 2 + 1, 0)] {
            let result = converter.convert(&picture(&luma), &mut pixels[..bytes], stride);
            assert_eq!(result, Err(CpuError::InvalidTarget));
        }
        let result = converter.convert(&picture(&luma[1..]), &mut pixels, 20);
        assert_eq!(result, Err(CpuError::InvalidPicture));
    }
}
