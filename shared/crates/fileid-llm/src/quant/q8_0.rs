// SPDX-License-Identifier: Apache-2.0
//! Q8_0: blocks of 32 weights, one f16 scale followed by 32 signed bytes (34 bytes).

use super::f16::{f16_to_f32, f32_to_f16};

pub const BLOCK_ELEMS: usize = 32;
pub const BLOCK_BYTES: usize = 34;

pub fn quantize_row(x: &[f32], out: &mut Vec<u8>) {
    debug_assert!(x.len().is_multiple_of(BLOCK_ELEMS));
    for block in x.chunks_exact(BLOCK_ELEMS) {
        let amax = block.iter().fold(0f32, |m, v| m.max(v.abs()));
        let scale = f32_to_f16(amax / 127.0);
        let d = f16_to_f32(scale);
        let inv = if d == 0.0 { 0.0 } else { 1.0 / d };
        out.extend_from_slice(&scale.to_le_bytes());
        out.extend(
            block
                .iter()
                .map(|v| (v * inv).round().clamp(-127.0, 127.0) as i8 as u8),
        );
    }
}

pub fn dequantize_row(bytes: &[u8], out: &mut [f32]) {
    for (block, dst) in bytes
        .chunks_exact(BLOCK_BYTES)
        .zip(out.chunks_exact_mut(BLOCK_ELEMS))
    {
        let d = f16_to_f32(u16::from_le_bytes([block[0], block[1]]));
        for (o, q) in dst.iter_mut().zip(&block[2..]) {
            *o = d * f32::from(*q as i8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn known_block_decodes_to_hand_computed_values() {
        let mut block = vec![0u8; BLOCK_BYTES];
        block[..2].copy_from_slice(&f32_to_f16(0.5).to_le_bytes());
        block[2] = 4;
        block[3] = (-6i8) as u8;
        block[33] = 127;
        let mut out = [0f32; 32];
        dequantize_row(&block, &mut out);
        assert_eq!(out[0], 2.0);
        assert_eq!(out[1], -3.0);
        assert_eq!(out[2], 0.0);
        assert_eq!(out[31], 63.5);
    }

    #[test]
    fn quantised_values_land_within_half_a_step() {
        let mut rng = Rng::new(3);
        let x: Vec<f32> = (0..32 * 50).map(|_| rng.next_normal()).collect();
        let mut bytes = Vec::new();
        quantize_row(&x, &mut bytes);
        assert_eq!(bytes.len(), 50 * BLOCK_BYTES);
        let mut back = vec![0f32; x.len()];
        dequantize_row(&bytes, &mut back);
        for (xb, bb) in x.chunks(32).zip(back.chunks(32)) {
            let amax = xb.iter().fold(0f32, |m, v| m.max(v.abs()));
            let step = amax / 127.0;
            for (a, b) in xb.iter().zip(bb) {
                assert!((a - b).abs() <= step * 0.51 + 1e-6, "{a} vs {b}");
            }
        }
    }

    #[test]
    fn all_zero_block_stays_zero() {
        let mut bytes = Vec::new();
        quantize_row(&[0.0; 32], &mut bytes);
        let mut back = [1.0f32; 32];
        dequantize_row(&bytes, &mut back);
        assert!(back.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn half_steps_round_away_from_zero_as_ggml_does() {
        let mut block = [0f32; 32];
        block[..6].copy_from_slice(&[127.0, 0.5, -0.5, 1.5, -1.5, 2.5]);
        let mut bytes = Vec::new();
        quantize_row(&block, &mut bytes);
        assert_eq!(&bytes[2..8], &[127u8, 1, 255, 2, 254, 3]);
        assert!(bytes[8..].iter().all(|b| *b == 0));
    }
}
