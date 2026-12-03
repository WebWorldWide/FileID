// SPDX-License-Identifier: Apache-2.0
//! Q6_K row products with the per-256 activation: each super-block's integer dot product is exact
//! and one fused multiply-add per super-block brings in the float scales, the order of llama.cpp's
//! AArch64 kernel.

use super::Input;
use crate::quant::f16::f16_to_f32;
use crate::quant::q6_k::{BLOCK_BYTES, BLOCK_ELEMS, SCALES_AT, quant_of};

pub fn dot_row(row: &[u8], input: &Input) -> f32 {
    let blocks = row.len() / BLOCK_BYTES;
    let act = &input.q.k;
    assert!(
        blocks * BLOCK_ELEMS <= act.qs.len() && blocks <= act.scales.len(),
        "activation shorter than the weight row"
    );
    #[cfg(target_arch = "aarch64")]
    if std::arch::is_aarch64_feature_detected!("dotprod") {
        // SAFETY: the CPU feature was just detected and the lengths were checked above.
        return unsafe { neon::dot_row(row, blocks, input) };
    }
    scalar(row, blocks, input)
}

fn super_block_scale(block: &[u8], activation_scale: f32) -> f32 {
    f16_to_f32(u16::from_le_bytes([block[208], block[209]])) * activation_scale
}

fn scalar(row: &[u8], blocks: usize, input: &Input) -> f32 {
    let act = &input.q.k;
    let mut sum = 0f32;
    for b in 0..blocks {
        let block = &row[b * BLOCK_BYTES..][..BLOCK_BYTES];
        let q8 = &act.qs[b * BLOCK_ELEMS..][..BLOCK_ELEMS];
        let mut isum = 0i32;
        let mut mins = 0i32;
        for g in 0..16 {
            let scale = i32::from(block[SCALES_AT + g] as i8);
            let mut group = 0i32;
            let mut group_sum = 0i32;
            for i in g * 16..(g + 1) * 16 {
                let a = i32::from(q8[i]);
                group += i32::from(quant_of(block, i)) * a;
                group_sum += a;
            }
            isum += group * scale;
            mins += group_sum * scale;
        }
        let combined = super_block_scale(block, act.scales[b]);
        sum = combined.mul_add((isum - 32 * mins) as f32, sum);
    }
    sum
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use std::arch::aarch64::{
        vaddlvq_s8, vaddvq_s32, vandq_u8, vdotq_s32, vdupq_n_s32, vdupq_n_u8, vld1q_s8, vld1q_u8,
        vorrq_u8, vreinterpretq_s8_u8, vshlq_n_u8, vshrq_n_u8,
    };

    use super::{BLOCK_BYTES, BLOCK_ELEMS, Input, SCALES_AT, super_block_scale};

    /// # Safety
    /// The CPU must support `dotprod`, and the activation must hold `blocks` super-blocks.
    #[target_feature(enable = "neon,dotprod")]
    pub unsafe fn dot_row(row: &[u8], blocks: usize, input: &Input) -> f32 {
        let act = &input.q.k;
        let m4 = vdupq_n_u8(0xf);
        let m3 = vdupq_n_u8(3);
        let zero = vdupq_n_s32(0);
        let mut sum = 0f32;
        for b in 0..blocks {
            let block = &row[b * BLOCK_BYTES..][..BLOCK_BYTES];
            let q8 = &act.qs[b * BLOCK_ELEMS..][..BLOCK_ELEMS];
            let scales = &block[SCALES_AT..SCALES_AT + 16];
            let mut mins = 0i32;
            for g in 0..16 {
                // SAFETY: `q8` holds 256 bytes, so group `g` has 16 readable bytes.
                let group_sum = i32::from(unsafe { vaddlvq_s8(vld1q_s8(q8.as_ptr().add(g * 16))) });
                mins += group_sum * i32::from(scales[g] as i8);
            }
            let mut isum = 0i32;
            for half in 0..2 {
                let low = &block[half * 64..][..64];
                let high = &block[128 + half * 32..][..32];
                let acts = &q8[half * 128..][..128];
                let sc = &scales[half * 8..][..8];
                // SAFETY: the slices above are 64, 32 and 128 bytes long and every load stays in them.
                unsafe {
                    let h = [vld1q_u8(high.as_ptr()), vld1q_u8(high.as_ptr().add(16))];
                    let l = [
                        vld1q_u8(low.as_ptr()),
                        vld1q_u8(low.as_ptr().add(16)),
                        vld1q_u8(low.as_ptr().add(32)),
                        vld1q_u8(low.as_ptr().add(48)),
                    ];
                    let a = |i: usize| vld1q_s8(acts.as_ptr().add(16 * i));
                    let top = |v, shift: i32| match shift {
                        0 => vshlq_n_u8::<4>(vandq_u8(m3, v)),
                        2 => vshlq_n_u8::<4>(vandq_u8(m3, vshrq_n_u8::<2>(v))),
                        4 => vshlq_n_u8::<4>(vandq_u8(m3, vshrq_n_u8::<4>(v))),
                        _ => vshlq_n_u8::<4>(vandq_u8(m3, vshrq_n_u8::<6>(v))),
                    };
                    let first = [
                        vorrq_u8(vandq_u8(l[0], m4), top(h[0], 0)),
                        vorrq_u8(vandq_u8(l[1], m4), top(h[1], 0)),
                        vorrq_u8(vandq_u8(l[2], m4), top(h[0], 2)),
                        vorrq_u8(vandq_u8(l[3], m4), top(h[1], 2)),
                    ];
                    let second = [
                        vorrq_u8(vshrq_n_u8::<4>(l[0]), top(h[0], 4)),
                        vorrq_u8(vshrq_n_u8::<4>(l[1]), top(h[1], 4)),
                        vorrq_u8(vshrq_n_u8::<4>(l[2]), top(h[0], 6)),
                        vorrq_u8(vshrq_n_u8::<4>(l[3]), top(h[1], 6)),
                    ];
                    for (k, w) in first.iter().enumerate() {
                        let dot = vaddvq_s32(vdotq_s32(zero, vreinterpretq_s8_u8(*w), a(k)));
                        isum += dot * i32::from(sc[k] as i8);
                    }
                    for (k, w) in second.iter().enumerate() {
                        let dot = vaddvq_s32(vdotq_s32(zero, vreinterpretq_s8_u8(*w), a(4 + k)));
                        isum += dot * i32::from(sc[4 + k] as i8);
                    }
                }
            }
            let combined = super_block_scale(block, act.scales[b]);
            sum = combined.mul_add((isum - 32 * mins) as f32, sum);
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::activation::QuantizedActivation;
    use crate::quant::q6_k;
    use crate::rng::Rng;

    fn row(blocks: usize, seed: u64) -> Vec<u8> {
        let mut rng = Rng::new(seed);
        let x: Vec<f32> = (0..blocks * 256).map(|_| rng.next_normal() * 0.05).collect();
        let mut bytes = Vec::new();
        q6_k::quantize_row(&x, &mut bytes);
        bytes
    }

    #[test]
    fn the_vector_and_portable_paths_agree_to_the_last_bit() {
        let mut rng = Rng::new(7);
        for blocks in [1usize, 3, 10] {
            let weights = row(blocks, blocks as u64);
            let x: Vec<f32> = (0..blocks * 256).map(|_| rng.next_normal()).collect();
            let mut act = QuantizedActivation::default();
            act.quantize(&x);
            let input = Input { x: &x, q: &act };
            let want = scalar(&weights, blocks, &input);
            assert_eq!(dot_row(&weights, &input).to_bits(), want.to_bits());
        }
    }

    #[test]
    fn the_product_matches_the_dequantised_dot_product() {
        let blocks = 4;
        let weights = row(blocks, 99);
        let mut rng = Rng::new(5);
        let x: Vec<f32> = (0..blocks * 256).map(|_| rng.next_normal()).collect();
        let mut act = QuantizedActivation::default();
        act.quantize(&x);
        let input = Input { x: &x, q: &act };
        let mut w = vec![0f32; blocks * 256];
        q6_k::dequantize_row(&weights, &mut w);
        let exact: f64 = w.iter().zip(&x).map(|(a, b)| f64::from(*a) * f64::from(*b)).sum();
        let got = f64::from(dot_row(&weights, &input));
        assert!((got - exact).abs() < 0.05 * exact.abs().max(1.0), "{got} vs {exact}");
    }
}
