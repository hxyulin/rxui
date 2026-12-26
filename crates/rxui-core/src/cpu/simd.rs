//! Loops that use the instructions of a processor for many pixels at once.
//!
//! Each has the maths of a plain loop in [`super::kernel`], and does the first pixels of a row.
//! It returns how many. Tests compare both.
#![allow(unsafe_code)]
use super::{
    kernel::{Columns, Texel},
    light::Light,
};

/// Two fixed-width loads and stores per row, with a single bounds check per image.
#[inline(always)]
pub(super) fn narrow_copy<const N: usize>(
    pixels: &mut [u32],
    stride: usize,
    ready: &[u32],
    pitch: usize,
    width: usize,
    height: usize,
) {
    assert!((N..=2 * N).contains(&width) && height > 0 && stride >= width && pitch >= width);
    let fits =
        |length: usize, step: usize| length >= width && (length - width) / step >= height - 1;
    assert!(fits(pixels.len(), stride) && fits(ready.len(), pitch));
    let tail = width - N;
    for y in 0..height {
        // SAFETY: The checks cover both ends of the last row, and both strides
        // are positive. Source and destination are disjoint slices. The writes
        // can overlap each other and always agree in the overlap.
        unsafe {
            let from = ready.as_ptr().add(y * pitch);
            let to = pixels.as_mut_ptr().add(y * stride);
            std::ptr::copy_nonoverlapping(from, to, N);
            std::ptr::copy_nonoverlapping(from.add(tail), to.add(tail), N);
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use super::super::kernel::{
        Column, Columns, Texel,
        factor::{BLUE, GREEN, LUMA, RED},
    };
    use super::super::light::Planes;
    use std::arch::aarch64::*;

    /// See [`super::super::kernel::convert`].
    #[target_feature(enable = "neon")]
    pub fn convert([luma, blue, red]: [&[i16]; 3], red_first: bool, out: &mut [u32]) -> usize {
        let out = out.as_chunks_mut::<8>().0;
        let rows = [luma, blue, red].map(|row| row.as_chunks::<8>().0);
        let count = out
            .len()
            .min(rows[0].len())
            .min(rows[1].len())
            .min(rows[2].len());
        let [ys, us, vs] = rows;
        for (((out, y), u), v) in out.iter_mut().zip(ys).zip(us).zip(vs) {
            // SAFETY: Each array has the 16 bytes that the load reads.
            let [y, u, v] = unsafe { [y, u, v].map(|a| vld1q_s16(a.as_ptr())) };
            let y = vshlq_n_s16::<3>(vsubq_s16(y, vdupq_n_s16(256)));
            // This doubles the product, so the factors are halved.
            let y = vaddq_s16(vqdmulhq_n_s16(y, LUMA / 2), vdupq_n_s16(16));
            let middle = vdupq_n_s16(2048);
            let u = vshlq_n_s16::<4>(vsubq_s16(u, middle));
            let v = vshlq_n_s16::<4>(vsubq_s16(v, middle));
            let r = vaddq_s16(y, vqdmulhq_n_s16(v, RED / 2));
            let g = vsubq_s16(y, vqdmulhq_n_s16(u, GREEN[0] / 2));
            let g = vsubq_s16(g, vqdmulhq_n_s16(v, GREEN[1] / 2));
            let b = vaddq_s16(y, vqdmulhq_n_s16(u, BLUE / 2));
            let [r, g, b] = [r, g, b].map(|c| vqshrun_n_s16::<5>(c));
            let (first, third) = if red_first { (r, b) } else { (b, r) };
            let pixels = uint8x8x4_t(first, g, third, vdup_n_u8(255));
            // SAFETY: The array has the 32 bytes that the store writes.
            unsafe { vst4_u8(out.as_mut_ptr().cast(), pixels) };
        }
        count * 8
    }

    /// See [`super::super::kernel::decode`].
    #[target_feature(enable = "neon")]
    pub fn decode(tables: &Planes, texels: &[[u8; 4]], out: &mut [Texel]) -> usize {
        let (out, texels) = (out.as_chunks_mut::<16>().0, texels.as_chunks::<16>().0);
        for (out, texels) in out.iter_mut().zip(texels) {
            // SAFETY: The array has the 64 bytes that the load reads.
            let uint8x16x4_t(r, g, b, alpha) = unsafe { vld4q_u8(texels.as_ptr().cast()) };
            let mut at = [r, g, b];
            let mut light = [[vdupq_n_u8(0); 2]; 3];
            // They have no room in the registers together, so each lookup loads its table.
            for table in tables {
                // SAFETY: Each array has the 64 bytes that the load reads.
                let [low, high] = unsafe { table.each_ref().map(|t| vld1q_u8_x4(t.as_ptr())) };
                for (at, light) in at.iter_mut().zip(&mut light) {
                    // A value outside of these 64 changes nothing.
                    light[0] = vqtbx4q_u8(light[0], low, *at);
                    light[1] = vqtbx4q_u8(light[1], high, *at);
                    *at = vsubq_u8(*at, vdupq_n_u8(64));
                }
            }
            let [r, g, b] = light;
            let all = [r, g, b, [alpha; 2]];
            let first = all.map(|[low, high]| vreinterpretq_u16_u8(vzip1q_u8(low, high)));
            let second = all.map(|[low, high]| vreinterpretq_u16_u8(vzip2q_u8(low, high)));
            for (out, [r, g, b, a]) in out.as_chunks_mut::<8>().0.iter_mut().zip([first, second]) {
                // SAFETY: The array has the 64 bytes that the store writes.
                unsafe { vst4q_u16(out.as_mut_ptr().cast(), uint16x8x4_t(r, g, b, a)) };
            }
        }
        out.len().min(texels.len()) * 16
    }
    /// See [`super::super::kernel::narrow`].
    #[target_feature(enable = "neon")]
    pub fn narrow(texels: &[Texel], columns: &Columns, out: &mut [Texel]) -> usize {
        assert!(
            columns.texels() <= texels.len(),
            "each column has two texels"
        );
        let wide = |column: &Column| {
            // SAFETY: The slice has two texels from each column on.
            let texels = unsafe { vld1q_u16(texels.as_ptr().add(column.at as usize).cast()) };
            let [a, b] = column.weights;
            vmlal_high_n_u16(vmull_n_u16(vget_low_u16(texels), a), texels, b)
        };
        let (out, columns) = (out.as_chunks_mut::<4>().0, columns.all().as_chunks::<4>().0);
        for (out, [a, b, c, d]) in out.iter_mut().zip(columns) {
            let [a, b, c, d] = [wide(a), wide(b), wide(c), wide(d)];
            let first = vrshrn_high_n_u32::<8>(vrshrn_n_u32::<8>(a), b);
            let second = vrshrn_high_n_u32::<8>(vrshrn_n_u32::<8>(c), d);
            store(first, second, out);
        }
        out.len().min(columns.len()) * 4
    }
    #[inline]
    #[target_feature(enable = "neon")]
    fn store(first: uint16x8_t, second: uint16x8_t, out: &mut [Texel; 4]) {
        // SAFETY: The array has the 32 bytes that the store writes.
        unsafe { vst1q_u16_x2(out.as_mut_ptr().cast(), uint16x8x2_t(first, second)) }
    }
    /// See [`super::super::kernel::blend`].
    #[target_feature(enable = "neon")]
    pub fn blend<const N: usize>(
        rows: [&[Texel]; N],
        weights: [u16; N],
        out: &mut [Texel],
    ) -> usize {
        assert!(
            rows.iter().all(|row| row.len() == out.len()),
            "all have the same length"
        );
        let out = out.as_chunks_mut::<4>().0;
        let count = out.len() * 4;
        for (i, out) in out.iter_mut().enumerate() {
            let mut sums = [vdupq_n_u32(0); 4];
            for (row, weight) in rows.iter().zip(weights) {
                // SAFETY: The row is as long as `out`, which has four texels from here on.
                let texels = unsafe { vld1q_u16_x2(row.as_ptr().add(i * 4).cast()) };
                let uint16x8x2_t(first, second) = texels;
                sums[0] = vmlal_n_u16(sums[0], vget_low_u16(first), weight);
                sums[1] = vmlal_high_n_u16(sums[1], first, weight);
                sums[2] = vmlal_n_u16(sums[2], vget_low_u16(second), weight);
                sums[3] = vmlal_high_n_u16(sums[3], second, weight);
            }
            let [a, b, c, d] = sums;
            let first = vrshrn_high_n_u32::<15>(vrshrn_n_u32::<15>(a), b);
            let second = vrshrn_high_n_u32::<15>(vrshrn_n_u32::<15>(c), d);
            store(first, second, out);
        }
        count
    }
}

#[cfg(target_arch = "x86_64")]
mod sse2 {
    use super::super::kernel::{
        Columns, Texel,
        factor::{BLUE, GREEN, LUMA, RED},
    };
    use std::arch::x86_64::*;

    /// See [`super::super::kernel::convert`].
    #[target_feature(enable = "sse2")]
    pub fn convert([luma, blue, red]: [&[i16]; 3], red_first: bool, out: &mut [u32]) -> usize {
        let out = out.as_chunks_mut::<8>().0;
        let rows = [luma, blue, red].map(|row| row.as_chunks::<8>().0);
        let count = out
            .len()
            .min(rows[0].len())
            .min(rows[1].len())
            .min(rows[2].len());
        let [ys, us, vs] = rows;
        let of = |v: i16| _mm_set1_epi16(v);
        for (((out, y), u), v) in out.iter_mut().zip(ys).zip(us).zip(vs) {
            // SAFETY: Each array has the 16 bytes that the load reads. They need no alignment.
            let [y, u, v] = unsafe { [y, u, v].map(|a| _mm_loadu_si128(a.as_ptr().cast())) };
            let y = _mm_slli_epi16::<3>(_mm_sub_epi16(y, of(256)));
            let y = _mm_add_epi16(_mm_mulhi_epi16(y, of(LUMA)), of(16));
            let u = _mm_slli_epi16::<4>(_mm_sub_epi16(u, of(2048)));
            let v = _mm_slli_epi16::<4>(_mm_sub_epi16(v, of(2048)));
            let r = _mm_add_epi16(y, _mm_mulhi_epi16(v, of(RED)));
            let g = _mm_sub_epi16(y, _mm_mulhi_epi16(u, of(GREEN[0])));
            let g = _mm_sub_epi16(g, _mm_mulhi_epi16(v, of(GREEN[1])));
            let b = _mm_add_epi16(y, _mm_mulhi_epi16(u, of(BLUE)));
            let bytes = |c| {
                let c = _mm_srai_epi16::<5>(c);
                _mm_packus_epi16(c, c)
            };
            let (first, third) = if red_first { (r, b) } else { (b, r) };
            let low = _mm_unpacklo_epi8(bytes(first), bytes(g));
            let high = _mm_unpacklo_epi8(bytes(third), _mm_set1_epi8(-1));
            let pixels = [_mm_unpacklo_epi16(low, high), _mm_unpackhi_epi16(low, high)];
            for (to, pixels) in out.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                // SAFETY: The array has the 16 bytes that the store writes.
                unsafe { _mm_storeu_si128(to.as_mut_ptr().cast(), pixels) };
            }
        }
        count * 8
    }

    /// Texels less half of the largest number, because the products are those of signed numbers.
    /// The weights have the same sum everywhere, so [`store`] can add the half again.
    ///
    /// # Safety
    ///
    /// There have to be two texels.
    #[inline]
    #[target_feature(enable = "sse2")]
    unsafe fn load(texels: *const Texel) -> __m128i {
        // SAFETY: The caller promises the 16 bytes. They need no alignment.
        let texels = unsafe { _mm_loadu_si128(texels.cast()) };
        _mm_xor_si128(texels, _mm_set1_epi16(i16::MIN))
    }
    #[inline]
    #[target_feature(enable = "sse2")]
    fn store(first: __m128i, second: __m128i, out: &mut [Texel; 2]) {
        let texels = _mm_xor_si128(_mm_packs_epi32(first, second), _mm_set1_epi16(i16::MIN));
        // SAFETY: The array has the 16 bytes that the store writes. They need no alignment.
        unsafe { _mm_storeu_si128(out.as_mut_ptr().cast(), texels) }
    }
    /// Two weights for [`_mm_madd_epi16`].
    #[inline]
    #[target_feature(enable = "sse2")]
    fn weights([a, b]: [u16; 2]) -> __m128i {
        _mm_set1_epi32((u32::from(b) << 16 | u32::from(a)) as i32)
    }
    /// See [`super::super::kernel::decode`]. There is no lookup, but a register can take values one
    /// by one from the table.
    #[target_feature(enable = "sse2")]
    pub fn decode(table: &[u16; 256], texels: &[[u8; 4]], out: &mut [Texel]) -> usize {
        let of = |v: u8| i32::from(table[usize::from(v)]);
        let (out, texels) = (out.as_chunks_mut::<2>().0, texels.as_chunks::<2>().0);
        for (out, [[r, g, b, a], [r2, g2, b2, a2]]) in out.iter_mut().zip(texels) {
            let light = _mm_cvtsi32_si128(of(*r));
            let light = _mm_insert_epi16::<1>(light, of(*g));
            let light = _mm_insert_epi16::<2>(light, of(*b));
            let light = _mm_insert_epi16::<3>(light, i32::from(*a) * 257);
            let light = _mm_insert_epi16::<4>(light, of(*r2));
            let light = _mm_insert_epi16::<5>(light, of(*g2));
            let light = _mm_insert_epi16::<6>(light, of(*b2));
            let light = _mm_insert_epi16::<7>(light, i32::from(*a2) * 257);
            // SAFETY: The array has the 16 bytes that the store writes. They need no alignment.
            unsafe { _mm_storeu_si128(out.as_mut_ptr().cast(), light) }
        }
        out.len().min(texels.len()) * 2
    }
    /// See [`super::super::kernel::narrow`].
    #[target_feature(enable = "sse2")]
    pub fn narrow(texels: &[Texel], columns: &Columns, out: &mut [Texel]) -> usize {
        assert!(
            columns.texels() <= texels.len(),
            "each column has two texels"
        );
        let (out, columns) = (out.as_chunks_mut::<2>().0, columns.all().as_chunks::<2>().0);
        for (out, both) in out.iter_mut().zip(columns) {
            let [first, second] = both.each_ref().map(|column| {
                // SAFETY: The slice has two texels from each column on.
                let texels = unsafe { load(texels.as_ptr().add(column.at as usize)) };
                let pairs = _mm_unpacklo_epi16(texels, _mm_unpackhi_epi64(texels, texels));
                let sum = _mm_madd_epi16(pairs, weights(column.weights));
                _mm_srai_epi32::<8>(_mm_add_epi32(sum, _mm_set1_epi32(1 << 7)))
            });
            store(first, second, out);
        }
        out.len().min(columns.len()) * 2
    }
    /// See [`super::super::kernel::blend`]. The number of rows is even.
    #[target_feature(enable = "sse2")]
    pub fn blend<const N: usize>(rows: [&[Texel]; N], all: [u16; N], out: &mut [Texel]) -> usize {
        assert!(
            rows.iter().all(|row| row.len() == out.len()),
            "all have the same length"
        );
        let out = out.as_chunks_mut::<2>().0;
        let count = out.len() * 2;
        for (i, out) in out.iter_mut().enumerate() {
            let [mut low, mut high] = [_mm_set1_epi32(1 << 14); 2];
            let pairs = rows.as_chunks::<2>().0.iter();
            for (pair, both) in pairs.zip(all.as_chunks::<2>().0) {
                // SAFETY: The rows are as long as `out`, which has two texels from here on.
                let [a, b] = pair.map(|row| unsafe { load(row.as_ptr().add(i * 2)) });
                let both = weights(*both);
                low = _mm_add_epi32(low, _mm_madd_epi16(_mm_unpacklo_epi16(a, b), both));
                high = _mm_add_epi32(high, _mm_madd_epi16(_mm_unpackhi_epi16(a, b), both));
            }
            store(_mm_srai_epi32::<15>(low), _mm_srai_epi32::<15>(high), out);
        }
        count
    }
}

#[cfg(target_arch = "aarch64")]
pub(super) fn convert(rows: [&[i16]; 3], red_first: bool, out: &mut [u32]) -> usize {
    // SAFETY: The targets of Rust for this architecture that have a system have NEON.
    unsafe { neon::convert(rows, red_first, out) }
}
#[cfg(target_arch = "x86_64")]
pub(super) fn convert(rows: [&[i16]; 3], red_first: bool, out: &mut [u32]) -> usize {
    // SAFETY: This architecture always has SSE2.
    unsafe { sse2::convert(rows, red_first, out) }
}
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
pub(super) fn convert(_: [&[i16]; 3], _: bool, _: &mut [u32]) -> usize {
    0
}

#[cfg(target_arch = "aarch64")]
pub(super) fn narrow(texels: &[Texel], columns: &Columns, out: &mut [Texel]) -> usize {
    // SAFETY: The targets of Rust for this architecture that have a system have NEON.
    unsafe { neon::narrow(texels, columns, out) }
}
#[cfg(target_arch = "aarch64")]
pub(super) fn blend<const N: usize>(
    rows: [&[Texel]; N],
    weights: [u16; N],
    out: &mut [Texel],
) -> usize {
    // SAFETY: The targets of Rust for this architecture that have a system have NEON.
    unsafe { neon::blend(rows, weights, out) }
}
#[cfg(target_arch = "x86_64")]
pub(super) fn narrow(texels: &[Texel], columns: &Columns, out: &mut [Texel]) -> usize {
    // SAFETY: This architecture always has SSE2.
    unsafe { sse2::narrow(texels, columns, out) }
}
#[cfg(target_arch = "x86_64")]
pub(super) fn blend<const N: usize>(
    rows: [&[Texel]; N],
    weights: [u16; N],
    out: &mut [Texel],
) -> usize {
    // SAFETY: This architecture always has SSE2.
    unsafe { sse2::blend(rows, weights, out) }
}
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
pub(super) fn narrow(_: &[Texel], _: &Columns, _: &mut [Texel]) -> usize {
    0
}
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
pub(super) fn blend<const N: usize>(_: [&[Texel]; N], _: [u16; N], _: &mut [Texel]) -> usize {
    0
}

#[cfg(target_arch = "aarch64")]
pub(super) fn decode(light: &Light, texels: &[[u8; 4]], out: &mut [Texel]) -> usize {
    // SAFETY: The targets of Rust for this architecture that have a system have NEON.
    unsafe { neon::decode(&light.planes, texels, out) }
}
#[cfg(target_arch = "x86_64")]
pub(super) fn decode(light: &Light, texels: &[[u8; 4]], out: &mut [Texel]) -> usize {
    // SAFETY: This architecture always has SSE2.
    unsafe { sse2::decode(&light.decode, texels, out) }
}
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
pub(super) fn decode(_: &Light, _: &[[u8; 4]], _: &mut [Texel]) -> usize {
    0
}
