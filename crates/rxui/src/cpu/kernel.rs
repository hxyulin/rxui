//! The loops over pixels that take most of the time.
use super::{
    light::{Ink, Light, ONE},
    paint::glyph_share,
    simd,
};

/// Puts one color with one share above all pixels. Neighbors are often the same.
pub(super) fn mix_even(light: &Light, row: &mut [u32], color: &[u32; 4], share: u32) {
    match share {
        0 => {}
        ONE => row.fill(light.mix(0, color, ONE)),
        _ => each_run(row, |under| light.mix(under, color, share)),
    }
}
/// Puts one color with a share for each pixel above a row.
pub(super) fn mix_shares(light: &Light, row: &mut [u32], color: &[u32; 4], shares: &[u32]) {
    let mut last = (0, 0);
    let mut out = 0;
    for (pixel, share) in row.iter_mut().zip(shares) {
        if *share == 0 {
            continue;
        }
        if last != (*pixel, *share) {
            last = (*pixel, *share);
            out = light.mix(*pixel, color, *share);
        }
        *pixel = out;
    }
}

/// What becomes of each value of red, green and blue.
pub(super) struct Map {
    channels: [[u8; 256]; 3],
    light: [u32; 4],
    share: u32,
}
impl Map {
    pub fn new(light: &Light, color: &[u32; 4], share: u32) -> Self {
        let gray = |v: usize| light.mix(u32::from_ne_bytes([v as u8; 4]), color, share);
        let mut channels = [[0; 256]; 3];
        for v in 0..256 {
            let pixel = gray(v).to_ne_bytes();
            for (channel, new) in channels.iter_mut().zip(pixel) {
                channel[v] = new;
            }
        }
        Self {
            channels,
            light: *color,
            share,
        }
    }
}
/// Replaces the colors of a row.
pub(super) fn map(light: &Light, row: &mut [u32], map: &Map) {
    each_run(row, |under| {
        let [r, g, b, a] = under.to_ne_bytes();
        if a != 255 {
            return light.mix(under, &map.light, map.share);
        }
        let channel = |i: usize, v: u8| map.channels[i][usize::from(v)];
        u32::from_ne_bytes([channel(0, r), channel(1, g), channel(2, b), 255])
    });
}
/// Replaces pixels, and does eight at once if they are like the one before them.
#[inline(always)]
pub(super) fn each_run(row: &mut [u32], new: impl Fn(u32) -> u32) {
    let mut last = 0;
    let mut out = new(0);
    let mut one = |pixel: &mut u32| {
        if *pixel != last {
            last = *pixel;
            out = new(last);
        }
        *pixel = out;
        (last, out)
    };
    let (blocks, rest) = row.as_chunks_mut::<8>();
    let mut run = (0, new(0));
    for block in blocks {
        if *block == [run.0; 8] {
            *block = [run.1; 8];
        } else {
            for pixel in block {
                run = one(pixel);
            }
        }
    }
    for pixel in rest {
        one(pixel);
    }
}

/// Puts a row of a glyph above a row of pixels. The table has the pixels for one background.
pub(super) fn glyph_row(
    light: &Light,
    row: &mut [u32],
    cover: &[u8],
    ink: &Ink,
    table: Option<(u32, &[u32; 256])>,
) {
    let Some((under, table)) = table else {
        let mut last = (0, 0);
        let mut out = 0;
        for (pixel, cover) in row.iter_mut().zip(cover) {
            if *cover == 0 {
                continue;
            }
            if last != (*pixel, *cover) {
                last = (*pixel, *cover);
                out = light.mix(*pixel, &ink.light, glyph_share(ink, *cover));
            }
            *pixel = out;
        }
        return;
    };
    let one = |pixel: &mut u32, cover: u8| {
        if cover != 0 {
            *pixel = match *pixel == under {
                true => table[usize::from(cover)],
                false => light.mix(*pixel, &ink.light, glyph_share(ink, cover)),
            };
        }
    };
    let (blocks, rest) = row.as_chunks_mut::<4>();
    let (covers, cover_rest) = cover.as_chunks::<4>();
    for (block, cover) in blocks.iter_mut().zip(covers) {
        if *cover == [0; 4] {
            continue;
        }
        if *block == [under; 4] {
            // The table has the background itself for no cover.
            *block = cover.map(|c| table[usize::from(c)]);
        } else {
            block.iter_mut().zip(cover).for_each(|(p, c)| one(p, *c));
        }
    }
    rest.iter_mut()
        .zip(cover_rest)
        .for_each(|(p, c)| one(p, *c));
}

/// Copies rows of a glyph that was drawn above the color `under`, as long as all their pixels have
/// that color. Returns how many. `pixels` and `ready` start at the first pixel of the glyph, and the
/// strides are the pixels from one row to the next. Fewer than four pixels per row are not copied.
///
/// It is a function of its own because it is most of the work of a frame full of text, and has to
/// keep all it needs in registers.
#[inline(never)]
pub(super) fn ready_rows(
    mut pixels: &mut [u32],
    stride: usize,
    mut ready: &[u32],
    ready_stride: usize,
    width: usize,
    under: u32,
) -> usize {
    let even = [under; 4];
    let mut done = 0;
    while let (Some(row), Some(new)) = (pixels.get_mut(..width), ready.get(..width))
        && let (Some(first), Some(last)) = (new.first_chunk::<4>(), new.last_chunk::<4>())
    {
        // Both ends together are all pixels of a small glyph.
        if row.first_chunk() != Some(&even) || row.last_chunk() != Some(&even) {
            break;
        }
        if width > 8 {
            if row.as_chunks().0.iter().any(|block| *block != even) {
                break;
            }
            let blocks = row.as_chunks_mut::<4>().0.iter_mut().zip(new.as_chunks().0);
            blocks.for_each(|(to, from)| *to = *from);
        } else if let Some(to) = row.first_chunk_mut() {
            *to = *first;
        }
        if let Some(to) = row.last_chunk_mut() {
            *to = *last;
        }
        done += 1;
        pixels = pixels.get_mut(stride..).unwrap_or_default();
        ready = ready.get(ready_stride..).unwrap_or_default();
    }
    done
}

/// Factors of [`convert`], for numbers of a picture in 16 steps. The product with a number that
/// was shifted has 32 steps per value of a color, after it lost its lower 16 bits.
pub(super) mod factor {
    const fn factor(v: f64, steps: i32) -> i16 {
        // An even number, because NEON doubles the product.
        ((v * steps as f64 / 2. + 0.5) as i16) * 2
    }
    /// For brightness that is shifted by three.
    pub const LUMA: i16 = factor(255. / 219., 1 << 14);
    /// For color differences that are shifted by four.
    pub const RED: i16 = factor(1.5748 * 255. / 224., 1 << 13);
    pub const GREEN: [i16; 2] = [
        factor(0.1873 * 255. / 224., 1 << 13),
        factor(0.4681 * 255. / 224., 1 << 13),
    ];
    pub const BLUE: i16 = factor(1.8556 * 255. / 224., 1 << 13);
}
/// BT.709 in limited range to sRGB values, which are those of the picture. The rows have
/// brightness, blue and red difference, and `red_first` is the order of the target.
pub(super) fn convert(rows: &[Vec<i16>; 3], red_first: bool, out: &mut [u32]) {
    let rows = rows.each_ref().map(Vec::as_slice);
    let done = simd::convert(rows, red_first, out);
    convert_plain(rows.map(|row| &row[done..]), red_first, &mut out[done..]);
}
fn convert_plain([luma, blue, red]: [&[i16]; 3], red_first: bool, out: &mut [u32]) {
    let high = |a: i16, b: i16| ((i32::from(a) * i32::from(b)) >> 16) as i16;
    for (((out, y), u), v) in out.iter_mut().zip(luma).zip(blue).zip(red) {
        let y = high((y - 256) << 3, factor::LUMA) + 16;
        let (u, v) = ((u - 2048) << 4, (v - 2048) << 4);
        let limit = |v: i16| (v >> 5).clamp(0, 255) as u8;
        let r = limit(y + high(v, factor::RED));
        let g = limit(y - high(u, factor::GREEN[0]) - high(v, factor::GREEN[1]));
        let b = limit(y + high(u, factor::BLUE));
        *out = u32::from_ne_bytes(match red_first {
            true => [r, g, b, 255],
            false => [b, g, r, 255],
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that look random, and are the same in each run.
    fn numbers(count: usize) -> impl Iterator<Item = u32> {
        (0..count as u32).map(|i| i.wrapping_mul(0x9e37_79b9).rotate_left(13).wrapping_mul(97))
    }
    #[test]
    fn all_processors_convert_a_picture_in_the_same_way() {
        for red_first in [false, true] {
            let row = |shift: u32| {
                numbers(4000)
                    .map(|n| ((n >> shift) % 4081) as i16)
                    .collect()
            };
            let rows: [Vec<i16>; 3] = [row(0), row(7), row(15)];
            let (mut fast, mut plain) = (vec![0; 4000], vec![0; 4000]);
            convert(&rows, red_first, &mut fast);
            convert_plain(rows.each_ref().map(Vec::as_slice), red_first, &mut plain);
            assert_eq!(fast, plain);
        }
    }
}
