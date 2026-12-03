// SPDX-License-Identifier: Apache-2.0
//! Q8_0 row products accumulated the way llama.cpp's portable matrix kernel does it for weights
//! that are not repacked: each 32-value block contributes four integer lane sums, converted to
//! single precision and added to four running lanes with one fused multiply-add by the block's
//! combined scale; the lanes are added pairwise at the end.

use super::Input;
#[cfg(target_arch = "x86_64")]
use super::Isa;
use crate::quant::f16::f16_to_f32;

const BLOCK_BYTES: usize = 34;

pub fn dot_row(row: &[u8], input: &Input) -> f32 {
    let blocks = row.len() / BLOCK_BYTES;
    assert!(
        blocks * 32 <= input.q.qs.len() && blocks <= input.q.scales.len(),
        "activation shorter than the weight row"
    );
    #[cfg(target_arch = "aarch64")]
    if std::arch::is_aarch64_feature_detected!("dotprod") {
        // SAFETY: the CPU feature was just detected and the lengths were checked above.
        return unsafe { neon::dot_row(row, blocks, input) };
    }
    #[cfg(target_arch = "x86_64")]
    if let Some(isa) = x86_isa() {
        return match isa {
            Isa::Avx512Vnni => super::gemm_x86::avx512_vnni::dot_row(row, blocks, input),
            Isa::AvxVnni => super::gemm_x86::avx_vnni::dot_row(row, blocks, input),
            _ => super::gemm_x86::avx2::dot_row(row, blocks, input),
        };
    }
    scalar(row, blocks, input)
}

#[cfg(target_arch = "x86_64")]
fn x86_isa() -> Option<Isa> {
    static DETECTED: std::sync::OnceLock<Isa> = std::sync::OnceLock::new();
    match *DETECTED.get_or_init(Isa::detect) {
        Isa::Scalar => None,
        isa => Some(isa),
    }
}

fn scalar(row: &[u8], blocks: usize, input: &Input) -> f32 {
    let mut lanes = [0f32; 4];
    for b in 0..blocks {
        let block = &row[b * BLOCK_BYTES..][..BLOCK_BYTES];
        let scale = f16_to_f32(u16::from_le_bytes([block[0], block[1]])) * input.q.scales[b];
        let weights = &block[2..];
        let acts = &input.q.qs[b * 32..][..32];
        for (l, lane) in lanes.iter_mut().enumerate() {
            let mut sum = 0i32;
            for half in 0..2 {
                for k in 0..4 {
                    let at = half * 16 + l * 4 + k;
                    sum += i32::from(weights[at] as i8) * i32::from(acts[at]);
                }
            }
            *lane = (sum as f32).mul_add(scale, *lane);
        }
    }
    (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use super::{BLOCK_BYTES, Input, f16_to_f32};
    use std::arch::aarch64::{
        vaddvq_f32, vcvtq_f32_s32, vdotq_s32, vdupq_n_f32, vdupq_n_s32, vfmaq_f32, vld1q_s8,
    };

    /// # Safety
    /// The CPU must support `dotprod`; `row` must hold `blocks` blocks and the activation
    /// `blocks * 32` values and `blocks` scales.
    #[target_feature(enable = "neon,dotprod")]
    pub unsafe fn dot_row(row: &[u8], blocks: usize, input: &Input) -> f32 {
        let mut acc = vdupq_n_f32(0.0);
        for b in 0..blocks {
            // SAFETY: the caller guarantees both operands cover block `b`.
            unsafe {
                let p = row.as_ptr().add(b * BLOCK_BYTES);
                let scale = f16_to_f32(u16::from_le_bytes([*p, *p.add(1)])) * input.q.scales[b];
                let a = input.q.qs.as_ptr().add(b * 32);
                let lanes = vdotq_s32(
                    vdotq_s32(vdupq_n_s32(0), vld1q_s8(p.add(2).cast()), vld1q_s8(a)),
                    vld1q_s8(p.add(18).cast()),
                    vld1q_s8(a.add(16)),
                );
                acc = vfmaq_f32(acc, vcvtq_f32_s32(lanes), vdupq_n_f32(scale));
            }
        }
        vaddvq_f32(acc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::activation::QuantizedActivation;
    use crate::quant::f16::f32_to_f16;
    use crate::rng::Rng;

    #[test]
    fn the_vector_and_portable_paths_agree_to_the_last_bit() {
        let mut rng = Rng::new(61);
        let blocks = 24;
        let mut row = Vec::new();
        for _ in 0..blocks {
            row.extend_from_slice(&f32_to_f16(rng.next_normal() * 0.02).to_le_bytes());
            row.extend((0..32).map(|_| (rng.next_normal() * 40.0) as i8 as u8));
        }
        let x: Vec<f32> = (0..blocks * 32).map(|_| rng.next_normal()).collect();
        let mut q = QuantizedActivation::default();
        q.quantize(&x);
        let input = Input { x: &x, q: &q };
        assert_eq!(dot_row(&row, &input), scalar(&row, blocks, &input));
    }

    #[test]
    fn extreme_weights_and_activations_agree_with_the_portable_path() {
        let blocks = 8;
        for weight in [0x80u8, 0x7f, 0x81] {
            for value in [127.0f32, -127.0] {
                let mut row = Vec::new();
                for _ in 0..blocks {
                    row.extend_from_slice(&f32_to_f16(0.01).to_le_bytes());
                    row.extend(std::iter::repeat_n(weight, 32));
                }
                let x = vec![value; blocks * 32];
                let mut q = QuantizedActivation::default();
                q.quantize(&x);
                let input = Input { x: &x, q: &q };
                assert_eq!(dot_row(&row, &input), scalar(&row, blocks, &input));
            }
        }
    }
}
