//! Work on the pixels of an image that does not depend on where it is shown.
use super::light::Light;
use std::sync::LazyLock;

/// Only programs with images need these tables.
static LIGHT: LazyLock<Light> = LazyLock::new(Light::new);

/// Multiplies colors with their alpha, in linear light. Returns whether nothing shows through.
pub(crate) fn premultiply(pixels: &mut [u8]) -> bool {
    let (pixels, _) = pixels.as_chunks_mut::<4>();
    let Some(first) = pixels.iter().position(|p| p[3] != 255) else {
        return true;
    };
    let light = &*LIGHT;
    for [r, g, b, a] in &mut pixels[first..] {
        let alpha = u32::from(*a);
        if alpha == 255 {
            continue;
        }
        for v in [r, g, b] {
            let part = (u32::from(light.decode[usize::from(*v)]) * alpha + 127) / 255;
            *v = light.encode[part as usize & 0xffff];
        }
    }
    false
}

/// Undoes [`premultiply`], as far as eight bits allow.
#[cfg(any(
    test,
    all(
        any(target_os = "linux", windows, target_os = "macos"),
        feature = "native"
    )
))]
pub(crate) fn unmultiply(pixels: &mut [u8]) {
    let light = &*LIGHT;
    for [r, g, b, a] in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(*a);
        if alpha == 0 || alpha == 255 {
            continue;
        }
        for v in [r, g, b] {
            let whole = (u32::from(light.decode[usize::from(*v)]) * 255 + alpha / 2) / alpha;
            *v = light.encode[whole.min(0xffff) as usize];
        }
    }
}

/// Weights are parts of this.
const WHOLE: u32 = 1 << 15;
/// The first pixel that a pixel of half the size covers, and the weights of the first three. An odd
/// side has no pairs, so there each new pixel covers a bit more than two.
fn covered(at: u32, side: u32) -> (usize, [u32; 3]) {
    let half = side / 2;
    if half == 0 {
        return (0, [WHOLE, 0, 0]);
    }
    if side.is_multiple_of(2) {
        return (at as usize * 2, [WHOLE / 2, WHOLE / 2, 0]);
    }
    let part = |count: u32| (u64::from(count) * u64::from(WHOLE) / u64::from(side)) as u32;
    let (first, last) = (part(half - at), part(at + 1));
    (at as usize * 2, [first, WHOLE - first - last, last])
}
/// The mean of up to three lights, whose weights are `WHOLE` together.
#[inline(always)]
fn mean([a, b, c]: [&[u32; 4]; 3], weights: [u32; 3]) -> [u32; 4] {
    std::array::from_fn(|i| {
        (a[i] * weights[0] + b[i] * weights[1] + c[i] * weights[2] + WHOLE / 2) / WHOLE
    })
}
/// An image with half of the width and height. Each pixel is the mean of what it covers, in linear
/// light.
pub(crate) fn halved([width, height]: [u32; 2], pixels: &[u8]) -> ([u32; 2], Vec<u8>) {
    let light = &*LIGHT;
    let size = [width, height].map(|v| (v / 2).max(1));
    let (pixels, _) = pixels.as_chunks::<4>();
    let columns: Vec<_> = (0..size[0]).map(|x| covered(x, width)).collect();
    let narrow = |y: usize, out: &mut Vec<[u32; 4]>| {
        let row = &pixels[y * width as usize..][..width as usize];
        let texel = |x: usize| {
            let [r, g, b, a] = row[x.min(row.len() - 1)];
            let of = |v: u8| u32::from(light.decode[usize::from(v)]);
            [of(r), of(g), of(b), u32::from(a) * 257]
        };
        out.clear();
        out.extend((columns.iter()).map(|&(x, weights)| {
            let third = if weights[2] == 0 {
                [0; 4]
            } else {
                texel(x + 2)
            };
            mean([&texel(x), &texel(x + 1), &third], weights)
        }));
    };
    let mut out = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
    let mut rows = [Vec::new(), Vec::new(), Vec::new()];
    for y in 0..size[1] {
        let (first, weights) = covered(y, height);
        for (i, row) in rows.iter_mut().enumerate() {
            if weights[i] > 0 || row.is_empty() {
                narrow((first + i).min(height as usize - 1), row);
            }
        }
        let [a, b, c] = &rows;
        for ((a, b), c) in a.iter().zip(b).zip(c) {
            let [r, g, b, a] = mean([a, b, c], weights);
            let of = |v: u32| light.encode[v as usize & 0xffff];
            out.extend_from_slice(&[of(r), of(g), of(b), ((a + 128) / 257) as u8]);
        }
    }
    (size, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmultiply_undoes_premultiply() {
        for alpha in [255, 200, 128, 64] {
            let mut pixels: Vec<u8> = (0..=255).flat_map(|v| [v, 255 - v, 90, alpha]).collect();
            let straight = pixels.clone();
            premultiply(&mut pixels);
            unmultiply(&mut pixels);
            // Dark values lose steps when they get less light.
            let most = if alpha == 255 { 0 } else { 4 };
            for (at, (a, b)) in straight.iter().zip(&pixels).enumerate() {
                assert!(
                    a.abs_diff(*b) <= most,
                    "{a} became {b} at {at}, alpha {alpha}"
                );
            }
        }
    }
    #[test]
    fn an_even_image_stays_even_at_each_size() {
        for size in [[1, 1], [2, 2], [3, 5], [7, 4], [1, 9], [640, 3], [33, 1]] {
            let pixel = [200, 100, 50, 255];
            let pixels = pixel.repeat((size[0] * size[1]) as usize);
            let (half, pixels) = halved(size, &pixels);
            assert_eq!(half, size.map(|v| (v / 2).max(1)));
            assert_eq!(pixels, pixel.repeat((half[0] * half[1]) as usize));
        }
    }
    #[test]
    fn a_smaller_copy_has_the_mean_light() {
        // Black and white in turn give half of the light, which is 188.
        let pixels: Vec<u8> = (0..16)
            .flat_map(|i| [[0, 0, 0, 255], [255; 4]][i % 2])
            .collect();
        let (size, pixels) = halved([4, 4], &pixels);
        assert_eq!((size, pixels), ([2, 2], [188, 188, 188, 255].repeat(4)));
        // Each of three pixels gets the same weight.
        let pixels = [[255; 4], [0, 0, 0, 255], [0, 0, 0, 255]]
            .as_flattened()
            .to_vec();
        assert_eq!(halved([3, 1], &pixels).1, [156, 156, 156, 255]);
        for at in 0..50 {
            assert_eq!(covered(at, 101).1.iter().sum::<u32>(), WHOLE);
        }
    }
    #[test]
    fn colors_get_their_alpha_in_linear_light() {
        let mut pixels = vec![255, 255, 255, 128, 10, 20, 30, 255, 9, 9, 9, 0];
        assert!(!premultiply(&mut pixels));
        assert_eq!(pixels, [188, 188, 188, 128, 10, 20, 30, 255, 0, 0, 0, 0]);
        assert!(premultiply(&mut pixels[4..8]));
    }
}
