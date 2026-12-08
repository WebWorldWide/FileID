// SPDX-License-Identifier: Apache-2.0
//! Row products of bfloat16 weights with f32 activations. Every path keeps eight running lanes,
//! multiplies and adds separately (no fused multiply-add) and sums the lanes in order, so the
//! vector kernels equal the portable one bit for bit.

use super::Isa;
use crate::quant::bf16::bf16_to_f32;

pub fn dot(isa: Isa, row: &[u8], x: &[f32]) -> f32 {
    assert!(
        row.len() >= 2 * x.len() && x.len().is_multiple_of(8),
        "row and activation lengths disagree"
    );
    match isa {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: NEON is part of the AArch64 baseline; the lengths were checked above.
        Isa::Neon => unsafe { neon::dot(row, x) },
        #[cfg(target_arch = "x86_64")]
        // SAFETY: the variant is chosen only after AVX2 was detected; lengths were checked above.
        Isa::Avx2 | Isa::Avx512Vnni | Isa::AvxVnni => unsafe { avx2::dot(row, x) },
        _ => dot_scalar(row, x),
    }
}

pub fn dot_scalar(row: &[u8], x: &[f32]) -> f32 {
    let mut lanes = [0f32; 8];
    for (w, xs) in row.chunks_exact(16).zip(x.chunks_exact(8)) {
        for i in 0..8 {
            lanes[i] += bf16_to_f32(u16::from_le_bytes([w[2 * i], w[2 * i + 1]])) * xs[i];
        }
    }
    lanes.iter().sum()
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use std::arch::aarch64::{
        vaddq_f32, vdupq_n_f32, vget_low_u16, vld1q_f32, vld1q_u16, vmulq_f32,
        vreinterpretq_f32_u32, vshll_high_n_u16, vshll_n_u16, vst1q_f32,
    };

    /// # Safety
    /// `row` must hold `x.len()` bf16 values.
    #[target_feature(enable = "neon")]
    pub unsafe fn dot(row: &[u8], x: &[f32]) -> f32 {
        let mut lo = vdupq_n_f32(0.0);
        let mut hi = vdupq_n_f32(0.0);
        for c in 0..x.len() / 8 {
            // SAFETY: the caller guarantees `row` covers eight values from `c * 8`.
            unsafe {
                let w = vld1q_u16(row.as_ptr().add(16 * c).cast());
                let w_lo = vreinterpretq_f32_u32(vshll_n_u16::<16>(vget_low_u16(w)));
                let w_hi = vreinterpretq_f32_u32(vshll_high_n_u16::<16>(w));
                lo = vaddq_f32(lo, vmulq_f32(w_lo, vld1q_f32(x.as_ptr().add(8 * c))));
                hi = vaddq_f32(hi, vmulq_f32(w_hi, vld1q_f32(x.as_ptr().add(8 * c + 4))));
            }
        }
        let mut lanes = [0f32; 8];
        // SAFETY: `lanes` holds eight f32 values.
        unsafe {
            vst1q_f32(lanes.as_mut_ptr(), lo);
            vst1q_f32(lanes.as_mut_ptr().add(4), hi);
        }
        lanes.iter().sum()
    }
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use std::arch::x86_64::{
        _mm_loadu_si128, _mm256_add_ps, _mm256_castsi256_ps, _mm256_cvtepu16_epi32,
        _mm256_loadu_ps, _mm256_mul_ps, _mm256_setzero_ps, _mm256_slli_epi32, _mm256_storeu_ps,
    };

    /// # Safety
    /// The CPU must support AVX2; `row` must hold `x.len()` bf16 values.
    #[target_feature(enable = "avx2")]
    pub unsafe fn dot(row: &[u8], x: &[f32]) -> f32 {
        let mut acc = _mm256_setzero_ps();
        for c in 0..x.len() / 8 {
            // SAFETY: the caller guarantees `row` covers eight values from `c * 8`.
            unsafe {
                let w = _mm_loadu_si128(row.as_ptr().add(16 * c).cast());
                let w = _mm256_castsi256_ps(_mm256_slli_epi32::<16>(_mm256_cvtepu16_epi32(w)));
                acc = _mm256_add_ps(
                    acc,
                    _mm256_mul_ps(w, _mm256_loadu_ps(x.as_ptr().add(8 * c))),
                );
            }
        }
        let mut lanes = [0f32; 8];
        // SAFETY: `lanes` holds eight f32 values.
        unsafe { _mm256_storeu_ps(lanes.as_mut_ptr(), acc) };
        lanes.iter().sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::bf16::f32_to_bf16;
    use crate::rng::Rng;

    #[test]
    fn every_instruction_set_equals_the_portable_sum_on_ragged_lengths() {
        let mut rng = Rng::new(71);
        for chunks in [1usize, 2, 3, 5, 8, 13, 33] {
            let len = chunks * 8;
            let row: Vec<u8> = (0..len)
                .flat_map(|_| f32_to_bf16(rng.next_normal() * 0.3).to_le_bytes())
                .collect();
            let x: Vec<f32> = (0..len).map(|_| rng.next_normal() * 2.0).collect();
            let want = dot_scalar(&row, &x).to_bits();
            for isa in Isa::available() {
                assert_eq!(dot(isa, &row, &x).to_bits(), want, "{len} values {isa:?}");
            }
        }
    }

    #[test]
    fn the_portable_sum_is_the_exact_widened_product() {
        let row: Vec<u8> = [1.0f32, 2.0, -3.0, 0.5, 0.0, 4.0, 1.5, -2.0]
            .iter()
            .flat_map(|v| f32_to_bf16(*v).to_le_bytes())
            .collect();
        let x = [1.0f32; 8];
        assert_eq!(dot_scalar(&row, &x), 4.0);
    }
}
