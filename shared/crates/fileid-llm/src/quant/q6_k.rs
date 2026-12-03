// SPDX-License-Identifier: Apache-2.0
//! Q6_K: super-blocks of 256 weights in sixteen sub-blocks of 16.
//!
//! Layout (210 bytes): 128 bytes of low nibbles, 64 bytes of high bit pairs, sixteen signed
//! 8-bit scales, then the f16 `d`. Each half of 128 weights uses 64 low bytes and 32 high bytes:
//! weight `l` of the half takes its low nibble from byte `l % 32` (low half-byte for `l / 32`
//! even, high otherwise) and its two high bits from byte `l % 32` of the high bytes, at bit
//! pair `l / 32`. Weight = `d * scale * (q - 32)`.

use super::f16::{f16_to_f32, f32_to_f16};

pub const BLOCK_ELEMS: usize = 256;
pub const BLOCK_BYTES: usize = 210;
pub const SCALES_AT: usize = 192;
const D_AT: usize = 208;

/// The 6-bit value (0..64) of weight `index` of a block.
pub fn quant_of(block: &[u8], index: usize) -> u8 {
    let (half, l) = (index / 128, index % 128);
    let (pair, byte) = (l / 32, l % 32);
    let low = block[half * 64 + byte + if pair % 2 == 1 { 32 } else { 0 }];
    let low = if pair >= 2 { low >> 4 } else { low & 0xf };
    let high = (block[128 + half * 32 + byte] >> (2 * pair)) & 3;
    low | (high << 4)
}

pub fn dequantize_row(bytes: &[u8], out: &mut [f32]) {
    for (block, dst) in bytes
        .chunks_exact(BLOCK_BYTES)
        .zip(out.chunks_exact_mut(BLOCK_ELEMS))
    {
        let d = f16_to_f32(u16::from_le_bytes([block[D_AT], block[D_AT + 1]]));
        for (i, v) in dst.iter_mut().enumerate() {
            let scale = f32::from(block[SCALES_AT + i / 16] as i8);
            *v = d * scale * (i32::from(quant_of(block, i)) - 32) as f32;
        }
    }
}

pub fn quantize_row(x: &[f32], out: &mut Vec<u8>) {
    debug_assert!(x.len().is_multiple_of(BLOCK_ELEMS));
    for block in x.chunks_exact(BLOCK_ELEMS) {
        let steps: Vec<f32> = block
            .chunks_exact(16)
            .map(|g| {
                let amax = g.iter().fold(0f32, |m, v| m.max(v.abs()));
                amax / 31.0
            })
            .collect();
        let widest = steps.iter().fold(0f32, |m, v| m.max(*v));
        let d = f16_to_f32(f32_to_f16(widest / 127.0));
        let mut scales = [0i8; 16];
        let mut q = [0u8; BLOCK_ELEMS];
        for (g, step) in steps.iter().enumerate() {
            scales[g] = if d == 0.0 {
                0
            } else {
                (step / d).round().clamp(0.0, 127.0) as i8
            };
            let unit = d * f32::from(scales[g]);
            for i in 0..16 {
                let v = block[g * 16 + i];
                q[g * 16 + i] = if unit == 0.0 {
                    32
                } else {
                    ((v / unit).round() + 32.0).clamp(0.0, 63.0) as u8
                };
            }
        }
        let mut low = [0u8; 128];
        let mut high = [0u8; 64];
        for half in 0..2 {
            for l in 0..128 {
                let (pair, byte) = (l / 32, l % 32);
                let v = q[half * 128 + l];
                let at = half * 64 + byte + if pair % 2 == 1 { 32 } else { 0 };
                low[at] |= (v & 0xf) << if pair >= 2 { 4 } else { 0 };
                high[half * 32 + byte] |= (v >> 4) << (2 * pair);
            }
        }
        out.extend_from_slice(&low);
        out.extend_from_slice(&high);
        out.extend(scales.iter().map(|s| *s as u8));
        out.extend_from_slice(&f32_to_f16(d).to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn known_block_decodes_to_hand_computed_values() {
        let mut block = vec![0u8; BLOCK_BYTES];
        block[0] = 0x5a;
        block[32] = 0x0c;
        block[64] = 0x07;
        block[128] = 0b1110_0001;
        block[SCALES_AT] = 3;
        block[SCALES_AT + 2] = 0xfe;
        block[D_AT..].copy_from_slice(&f32_to_f16(0.5).to_le_bytes());
        let mut out = [0f32; 256];
        dequantize_row(&block, &mut out);
        assert_eq!(out[0], 0.5 * 3.0 * ((0xa | (1 << 4)) as f32 - 32.0));
        assert_eq!(out[32], 0.5 * -2.0 * ((0xc | (0 << 4)) as f32 - 32.0));
        assert_eq!(out[64], 0.5 * 0.0);
        assert_eq!(quant_of(&block, 64), 0x5 | (2 << 4));
        assert_eq!(quant_of(&block, 96), 3 << 4);
        assert_eq!(quant_of(&block, 128), 7);
    }

    #[test]
    fn quantised_rows_reconstruct_within_a_few_percent() {
        let mut rng = Rng::new(31);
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

    #[test]
    fn zero_rows_round_trip() {
        let mut bytes = Vec::new();
        quantize_row(&[0.0; 256], &mut bytes);
        let mut back = [1f32; 256];
        dequantize_row(&bytes, &mut back);
        assert!(back.iter().all(|v| *v == 0.0));
    }
}
