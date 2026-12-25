//! The loops over pixels that take most of the time.
use super::{
    light::{Ink, Light, ONE},
    paint::glyph_share,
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
fn each_run(row: &mut [u32], new: impl Fn(u32) -> u32) {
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
    for (pixel, cover) in row.iter_mut().zip(cover) {
        if *cover == 0 {
            continue;
        }
        *pixel = if *pixel == under {
            table[usize::from(*cover)]
        } else {
            light.mix(*pixel, &ink.light, glyph_share(ink, *cover))
        };
    }
}
