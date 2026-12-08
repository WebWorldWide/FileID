// SPDX-License-Identifier: Apache-2.0
//! Q6_K: super-blocks of 256 weights in sixteen sub-blocks of 16 with signed 8-bit scales.
//!
//! Layout (210 bytes): 128 bytes `ql` of low nibbles, 64 bytes `qh` of high bit pairs, sixteen
//! i8 scales, f16 `d`. Within each half of 128 weights, weights `l`, `l + 32`, `l + 64` and
//! `l + 96` share `ql[l]` and `ql[l + 32]` (low and high nibble of each) and `qh[l]` (two bits
//! each). Weight = `d * scale * (q - 32)` with `q` in 0..=63.

use super::f16::{f16_to_f32, f32_to_f16};

pub const BLOCK_ELEMS: usize = 256;
pub const BLOCK_BYTES: usize = 210;
pub const SUB: usize = 16;

pub fn scales(block: &[u8]) -> [i8; 16] {
    std::array::from_fn(|j| block[192 + j] as i8)
}

/// The 256 signed weights (`q - 32`, in -32..=31) of one block in column order.
pub fn unpack_values(block: &[u8]) -> [i8; BLOCK_ELEMS] {
    let mut out = [0i8; BLOCK_ELEMS];
    for half in 0..2 {
        let ql = &block[64 * half..];
        let qh = &block[128 + 32 * half..];
        for l in 0..32 {
            let at = 128 * half + l;
            out[at] = ((ql[l] & 0xf) | ((qh[l] & 3) << 4)) as i8 - 32;
            out[at + 32] = ((ql[l + 32] & 0xf) | (((qh[l] >> 2) & 3) << 4)) as i8 - 32;
            out[at + 64] = ((ql[l] >> 4) | (((qh[l] >> 4) & 3) << 4)) as i8 - 32;
            out[at + 96] = ((ql[l + 32] >> 4) | (((qh[l] >> 6) & 3) << 4)) as i8 - 32;
        }
    }
    out
}

/// Writes `ql` and `qh` (192 bytes) for 256 weights of -32..=31.
pub fn pack_values(values: &[i8; BLOCK_ELEMS], out: &mut Vec<u8>) {
    let mut ql = [0u8; 128];
    let mut qh = [0u8; 64];
    for half in 0..2 {
        for l in 0..32 {
            let at = 128 * half + l;
            let q = |i: usize| (values[i] + 32) as u8;
            let (a, b, c, d) = (q(at), q(at + 32), q(at + 64), q(at + 96));
            ql[64 * half + l] = (a & 0xf) | ((c & 0xf) << 4);
            ql[64 * half + l + 32] = (b & 0xf) | ((d & 0xf) << 4);
            qh[32 * half + l] = (a >> 4) | ((b >> 4) << 2) | ((c >> 4) << 4) | ((d >> 4) << 6);
        }
    }
    out.extend_from_slice(&ql);
    out.extend_from_slice(&qh);
}

pub fn quantize_row(x: &[f32], out: &mut Vec<u8>) {
    debug_assert!(x.len().is_multiple_of(BLOCK_ELEMS));
    for block in x.chunks_exact(BLOCK_ELEMS) {
        let mut steps = [0f32; 16];
        for (step, sub) in steps.iter_mut().zip(block.chunks_exact(SUB)) {
            let mut largest = 0f32;
            for v in sub {
                if v.abs() > largest.abs() {
                    largest = *v;
                }
            }
            *step = largest / -32.0;
        }
        let widest = steps.iter().fold(0f32, |m, v| m.max(v.abs()));
        let d = f16_to_f32(f32_to_f16(widest / 127.0));
        let sc: [i8; 16] = std::array::from_fn(|j| {
            if d == 0.0 {
                0
            } else {
                (steps[j] / d).round().clamp(-128.0, 127.0) as i8
            }
        });
        let mut values = [0i8; BLOCK_ELEMS];
        for (j, sub) in block.chunks_exact(SUB).enumerate() {
            let step = d * f32::from(sc[j]);
            for (dst, v) in values[j * SUB..(j + 1) * SUB].iter_mut().zip(sub) {
                *dst = if step == 0.0 {
                    0
                } else {
                    (v / step).round().clamp(-32.0, 31.0) as i8
                };
            }
        }
        pack_values(&values, out);
        out.extend(sc.iter().map(|s| *s as u8));
        out.extend_from_slice(&f32_to_f16(d).to_le_bytes());
    }
}

pub fn dequantize_row(bytes: &[u8], out: &mut [f32]) {
    for (block, dst) in bytes
        .chunks_exact(BLOCK_BYTES)
        .zip(out.chunks_exact_mut(BLOCK_ELEMS))
    {
        let d = f16_to_f32(u16::from_le_bytes([block[208], block[209]]));
        let sc = scales(block);
        let values = unpack_values(block);
        for (j, (q, dst)) in values
            .chunks_exact(SUB)
            .zip(dst.chunks_exact_mut(SUB))
            .enumerate()
        {
            let step = d * f32::from(sc[j]);
            for (o, v) in dst.iter_mut().zip(q) {
                *o = step * f32::from(*v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn values_pack_and_unpack_through_the_two_bit_layout() {
        let mut rng = Rng::new(41);
        for _ in 0..100 {
            let values: [i8; 256] = std::array::from_fn(|_| (rng.next_u64() % 64) as i8 - 32);
            let mut bytes = Vec::new();
            pack_values(&values, &mut bytes);
            bytes.extend_from_slice(&[0; 18]);
            assert_eq!(unpack_values(&bytes), values);
        }
    }

    #[test]
    fn known_block_decodes_to_hand_computed_values() {
        let mut block = vec![0u8; BLOCK_BYTES];
        block[0] = 0x5a;
        block[32] = 0x0b;
        block[64 + 1] = 0xf3;
        block[128] = 0b11_01_10_11;
        block[128 + 33] = 1;
        block[192] = 3;
        block[192 + 2] = (-2i8) as u8;
        block[192 + 8] = 5;
        block[192 + 12] = 2;
        block[208..].copy_from_slice(&f32_to_f16(0.5).to_le_bytes());
        let mut out = [0f32; 256];
        dequantize_row(&block, &mut out);
        assert_eq!(out[0], 0.5 * 3.0 * 26.0);
        assert_eq!(out[32], 0.5 * -2.0 * 11.0);
        assert_eq!(out[64], 0.0);
        assert_eq!(out[129], 0.5 * 5.0 * -13.0);
        assert_eq!(out[193], 0.5 * 2.0 * -17.0);
    }

    #[test]
    fn quantised_rows_reconstruct_within_a_few_percent() {
        let mut rng = Rng::new(42);
        let x: Vec<f32> = (0..256 * 20).map(|_| rng.next_normal() * 0.05).collect();
        let mut bytes = Vec::new();
        quantize_row(&x, &mut bytes);
        assert_eq!(bytes.len(), 20 * BLOCK_BYTES);
        let mut back = vec![0f32; x.len()];
        dequantize_row(&bytes, &mut back);
        let err: f32 = x.iter().zip(&back).map(|(a, b)| (a - b).powi(2)).sum();
        let energy: f32 = x.iter().map(|a| a * a).sum();
        assert!((err / energy).sqrt() < 0.03, "{}", (err / energy).sqrt());
    }
}
