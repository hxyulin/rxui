//! From BT.709 to BT.601, for a compositor that cannot be told which one a picture uses.
//!
//! Such a compositor takes BT.601. Pictures here have BT.709, so without a change, strong colors
//! would be wrong by up to a tenth.
use crate::scene::Nv12;

/// Writes a picture to two planes with `stride` bytes from one row to the next.
pub(super) fn to_bt601(picture: &Nv12<'_>, luma: &mut [u8], stride: usize, chroma: &mut [u8]) {
    let width = picture.size[0] as usize;
    let rows = (picture.chroma.chunks_exact(width)).zip(chroma.chunks_mut(stride));
    let luma = luma.chunks_mut(stride * 2);
    // What each pair of pixels gets, in a row that is used again.
    let mut change = vec![[0_i16; 2]; width / 2];
    for (((from, to), out), old) in rows.zip(luma).zip(picture.luma.chunks_exact(width * 2)) {
        let from = from.as_chunks::<2>().0;
        let pairs = from.iter().zip(to.as_chunks_mut::<2>().0);
        for (([blue, red], to), change) in pairs.zip(&mut change) {
            let (u, v) = (i16::from(*blue) - 128, i16::from(*red) - 128);
            // All products stay within 16 bits.
            *change = [(u * 52 + v * 100 + 256) >> 9; 2];
            to[0] = (u - ((u * 21 + v * 227 + 1024) >> 11) + 128).clamp(0, 255) as u8;
            to[1] = (v - ((u * 148 + v * 34 + 1024) >> 11) + 128).clamp(0, 255) as u8;
        }
        for (out, old) in out.chunks_mut(stride).zip(old.chunks_exact(width)) {
            for ((out, old), change) in out.iter_mut().zip(old).zip(change.as_flattened()) {
                *out = (i16::from(*old) + change).clamp(0, 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red, green and blue for the shares of red and blue in the brightness.
    fn color([y, u, v]: [u8; 3], red: f64, blue: f64) -> [f64; 3] {
        let y = (f64::from(y) - 16.) / 219.;
        let [u, v] = [u, v].map(|c| (f64::from(c) - 128.) / 224.);
        let (r, b) = (y + v * 2. * (1. - red), y + u * 2. * (1. - blue));
        [r, (y - red * r - blue * b) / (1. - red - blue), b]
    }
    #[test]
    fn a_picture_keeps_its_colors() {
        let size = [64, 4];
        for step in 0..=20_u8 {
            let at = |i: usize| [60 + step * 8, 80 + i as u8 * 4, 176 - i as u8 * 4];
            let chroma: Vec<_> = (0..32).flat_map(|i| [at(i)[1], at(i)[2]]).collect();
            let old = Nv12 {
                size,
                luma: &[60 + step * 8; 256],
                chroma: &chroma.repeat(2),
            };
            let (mut luma, mut chroma) = ([0; 256], [0; 128]);
            to_bt601(&old, &mut luma, 64, &mut chroma);
            for i in 0..32 {
                let want = color(at(i), 0.2126, 0.0722);
                for y in [luma[i * 2], luma[64 * 3 + i * 2 + 1]] {
                    let got = color([y, chroma[i * 2], chroma[i * 2 + 1]], 0.299, 0.114);
                    let error = (0..3).map(|c| (got[c] - want[c]).abs());
                    assert!(error.fold(0., f64::max) < 2.5 / 255., "{want:?} {got:?}");
                }
            }
        }
    }
}
