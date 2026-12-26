//! The loops over pixels that take most of the time.
use super::{
    Format,
    light::{Ink, Light, ONE, Over, part},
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
pub(super) fn mix_shares(light: &Light, row: &mut [u32], ink: &Ink, shares: &[u32]) {
    let mut over = Over::new(light, ink, u32::MAX);
    let mut last = (0, 0);
    let mut out = 0;
    for (pixel, share) in row.iter_mut().zip(shares) {
        if *share == 0 {
            continue;
        }
        if last != (*pixel, *share) {
            last = (*pixel, *share);
            out = over.mix(light, ink, *pixel, *share);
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

/// Copies a glyph on an untouched background. Most letters fit in two vector stores.
/// The last one may overlap the first.
#[inline(never)]
pub(super) fn copy_glyph(
    pixels: &mut [u32],
    stride: usize,
    ready: &[u32],
    pitch: usize,
    [width, height]: [usize; 2],
) {
    use super::simd::narrow_copy;
    match width {
        4..=8 => narrow_copy::<4>(pixels, stride, ready, pitch, width, height),
        2..=3 => narrow_copy::<2>(pixels, stride, ready, pitch, width, height),
        9..=16 => narrow_copy::<8>(pixels, stride, ready, pitch, width, height),
        _ => {
            for y in 0..height {
                pixels[y * stride..][..width].copy_from_slice(&ready[y * pitch..][..width]);
            }
        }
    }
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

/// Linear light of an image, premultiplied: red, green, blue and alpha.
pub(super) type Texel = [u16; 4];
/// The texel of a row that a pixel starts with, and the weights of this one and the next one, which
/// are 256 together.
#[derive(Clone, Copy, Debug)]
pub(super) struct Column {
    pub at: u32,
    pub weights: [u16; 2],
}
/// The columns of [`narrow`].
#[derive(Debug, Default)]
pub(super) struct Columns {
    all: Vec<Column>,
    /// Holds for each column, so that no loop has to look.
    texels: usize,
}
impl Columns {
    pub fn replace(&mut self, columns: impl Iterator<Item = Column>) {
        self.all.clear();
        self.all.extend(columns);
        let needed = self.all.iter().map(|column| column.at as usize + 2);
        self.texels = needed.max().unwrap_or(0);
    }
    pub fn all(&self) -> &[Column] {
        &self.all
    }
    /// The texels that a row needs to have: at least two from each column on.
    pub fn texels(&self) -> usize {
        self.texels
    }
}
/// The weights of [`blend`] are so many together. No single one can have all.
pub(super) const WEIGHT: u16 = 1 << 15;
/// The mean of some texels, whose weights are `1 << SHIFT` together.
#[inline(always)]
fn mean<const N: usize, const SHIFT: u32>(texels: [&Texel; N], weights: [u16; N]) -> Texel {
    let half = 1 << (SHIFT - 1);
    std::array::from_fn(|i| {
        let parts = texels.iter().zip(weights);
        let sum: u32 = parts.map(|(t, w)| u32::from(t[i]) * u32::from(w)).sum();
        ((sum + half) >> SHIFT) as u16
    })
}
/// Brings texels to linear light.
pub(super) fn decode(light: &Light, texels: &[[u8; 4]], out: &mut Vec<Texel>) {
    out.resize(texels.len(), [0; 4]);
    let done = simd::decode(light, texels, out);
    decode_plain(light, &texels[done..], &mut out[done..]);
}
fn decode_plain(light: &Light, texels: &[[u8; 4]], out: &mut [Texel]) {
    let of = |v: u8| light.decode[usize::from(v)];
    for (out, &[r, g, b, a]) in out.iter_mut().zip(texels) {
        *out = [of(r), of(g), of(b), u16::from(a) * 257];
    }
}
/// Makes a pixel of each column.
pub(super) fn narrow(texels: &[Texel], columns: &Columns, out: &mut Vec<Texel>) {
    out.resize(columns.all.len(), [0; 4]);
    let done = simd::narrow(texels, columns, out);
    narrow_plain(texels, &columns.all[done..], &mut out[done..]);
}
fn narrow_plain(texels: &[Texel], columns: &[Column], out: &mut [Texel]) {
    for (out, column) in out.iter_mut().zip(columns) {
        let next = texels[column.at as usize..].first_chunk::<2>();
        let next = next.expect("there is one more than needed");
        *out = mean::<2, 8>(next.each_ref(), column.weights);
    }
}
/// The mean of some rows, whose weights are [`WEIGHT`] together.
pub(super) fn blend<const N: usize>(rows: [&[Texel]; N], weights: [u16; N], out: &mut Vec<Texel>) {
    out.resize(rows[0].len(), [0; 4]);
    let done = simd::blend(rows, weights, out);
    blend_plain(rows.map(|row| &row[done..]), weights, &mut out[done..]);
}
fn blend_plain<const N: usize>(rows: [&[Texel]; N], weights: [u16; N], out: &mut [Texel]) {
    for (i, out) in out.iter_mut().enumerate() {
        *out = mean::<N, 15>(rows.map(|row| &row[i]), weights);
    }
}
/// Replaces pixels by light without alpha.
pub(super) fn encode(light: &Light, format: Format, texels: &[Texel], row: &mut [u32]) {
    // So the loops do not choose the order for each pixel.
    match format {
        Format::Rgba => encode_as(light, Format::Rgba, texels, row),
        Format::Bgra => encode_as(light, Format::Bgra, texels, row),
    }
}
#[inline(always)]
fn encode_as(light: &Light, format: Format, texels: &[Texel], row: &mut [u32]) {
    // The loop itself would be a fifth of the work for one pixel.
    let (fours, rest) = row.as_chunks_mut::<4>();
    let (texel_fours, texel_rest) = texels.as_chunks::<4>();
    for (pixels, texels) in fours.iter_mut().zip(texel_fours) {
        *pixels = texels.each_ref().map(|texel| light.pixel(format, texel));
    }
    for (pixel, texel) in rest.iter_mut().zip(texel_rest) {
        *pixel = light.pixel(format, texel);
    }
}

/// Puts a share of light above each pixel.
#[inline(always)]
pub(super) fn add(
    light: &Light,
    format: Format,
    texels: &[Texel],
    shares: impl Iterator<Item = u32>,
    row: &mut [u32],
) {
    for ((pixel, own), share) in row.iter_mut().zip(texels).zip(shares) {
        if share == 0 || own[3] == 0 {
            continue;
        }
        *pixel = if share < ONE {
            let own = own.map(|v| part(u32::from(v), share));
            light.add(*pixel, &format.ordered(own))
        } else if own[3] < u16::MAX {
            light.add(*pixel, &format.ordered(own.map(u32::from)))
        } else {
            light.pixel(format, own)
        };
    }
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
    fn all_processors_scale_an_image_in_the_same_way() {
        let texels = |start: usize, count: usize| -> Vec<Texel> {
            let light = |n: u32| match n % 9 {
                0 => 0,
                1 => u16::MAX,
                _ => n as u16,
            };
            let all: Vec<_> = numbers(start + count * 4).skip(start).map(light).collect();
            all.as_chunks().0.to_vec()
        };
        let light = Light::new();
        let row: Vec<_> = numbers(1001).map(u32::to_ne_bytes).collect();
        let (mut fast, mut plain) = (Vec::new(), vec![[0; 4]; 1001]);
        decode(&light, &row, &mut fast);
        decode_plain(&light, &row, &mut plain);
        assert_eq!(fast, plain);

        let row = texels(0, 300);
        let mut columns = Columns::default();
        columns.replace(numbers(1001).map(|n| {
            let weight = (n >> 13 & 255) as u16;
            Column {
                at: n % 299,
                weights: [256 - weight, weight],
            }
        }));
        narrow(&row, &columns, &mut fast);
        narrow_plain(&row, columns.all(), &mut plain);
        assert_eq!(fast, plain);

        let rows = [1, 2, 3, 4].map(|start| texels(start, 1001));
        let [a, b, c, d] = rows.each_ref().map(Vec::as_slice);
        for n in numbers(300).chain([0, u32::MAX]) {
            let parts = |all: u16, n: u32| {
                let second = (u32::from(all) * (n & 255) / 256) as u16;
                [all - second, second]
            };
            let two = parts(WEIGHT, n | 1);
            blend([a, b], two, &mut fast);
            blend_plain([a, b], two, &mut plain);
            assert_eq!(fast, plain, "{two:?}");
            let [[e, f], [g, h]] = [parts(two[0], n >> 8), parts(two[1], n >> 16)];
            blend([a, b, c, d], [e, f, g, h], &mut fast);
            blend_plain([a, b, c, d], [e, f, g, h], &mut plain);
            assert_eq!(fast, plain, "{:?}", [e, f, g, h]);
        }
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

#[test]
fn a_cached_glyph_copy_obeys_stride_and_clipping() {
    for width in 1..=48 {
        let (pitch, stride, height) = (width + 2, width + 5, 13);
        let input = (1..=pitch * height).map(|v| v as u32).collect::<Vec<_>>();
        let mut output = vec![0; stride * height];
        copy_glyph(&mut output, stride, &input, pitch, [width, height]);
        for y in 0..height {
            assert_eq!(&output[y * stride..][..width], &input[y * pitch..][..width]);
            assert_eq!(&output[y * stride + width..][..5], &[0; 5]);
        }
    }
}
