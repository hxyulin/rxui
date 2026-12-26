//! Loops that use the instructions of a processor for many pixels at once.
//!
//! Each has the maths of a plain loop in [`super::kernel`], and does the first pixels of a row.
//! It returns how many. Tests compare both.
#![allow(unsafe_code)]

#[cfg(target_arch = "aarch64")]
mod neon {
    use super::super::kernel::factor::{BLUE, GREEN, LUMA, RED};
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
}

#[cfg(target_arch = "x86_64")]
mod sse2 {
    use super::super::kernel::factor::{BLUE, GREEN, LUMA, RED};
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
