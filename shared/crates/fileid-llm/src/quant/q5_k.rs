// SPDX-License-Identifier: Apache-2.0
//! Q5_K: Q4_K with a fifth bit per weight.
//!
//! Layout (176 bytes): f16 `d`, f16 `dmin`, the 12 scale bytes of Q4_K, 32 bytes `qh`, then 128
//! bytes of low nibbles. Weights `64c + l` and `64c + 32 + l` share low-nibble byte `32c + l`
//! (low and high nibble); their fifth bits are bits `2c` and `2c + 1` of `qh[l]`. Weight =
//! `d*sc*q - dmin*m`, with the scales laid out as in Q4_K.

use super::f16::f16_to_f32;
use super::q4_k::{SUB, quantize_block, unpack_scales};

pub const BLOCK_ELEMS: usize = 256;
pub const BLOCK_BYTES: usize = 176;

/// The 256 unsigned weights (0..=31) of one block in column order.
pub fn unpack_values(block: &[u8]) -> [u8; BLOCK_ELEMS] {
    let qh = &block[16..48];
    let qs = &block[48..];
    let mut q = [0u8; BLOCK_ELEMS];
    for c in 0..4 {
        for l in 0..SUB {
            let byte = qs[32 * c + l];
            q[64 * c + l] = (byte & 0xf) | (((qh[l] >> (2 * c)) & 1) << 4);
            q[64 * c + SUB + l] = (byte >> 4) | (((qh[l] >> (2 * c + 1)) & 1) << 4);
        }
    }
    q
}

/// Writes the `qh` and nibble bytes (160 bytes) for 256 weights of 0..=31.
pub fn pack_values(q: &[u8; BLOCK_ELEMS], out: &mut Vec<u8>) {
    let mut qh = [0u8; SUB];
    let mut qs = [0u8; 128];
    for c in 0..4 {
        for l in 0..SUB {
            let (lo, hi) = (q[64 * c + l], q[64 * c + SUB + l]);
            qs[32 * c + l] = (lo & 0xf) | ((hi & 0xf) << 4);
            qh[l] |= ((lo >> 4) << (2 * c)) | ((hi >> 4) << (2 * c + 1));
        }
    }
    out.extend_from_slice(&qh);
    out.extend_from_slice(&qs);
}

pub fn quantize_row(x: &[f32], out: &mut Vec<u8>) {
    debug_assert!(x.len().is_multiple_of(BLOCK_ELEMS));
    for block in x.chunks_exact(BLOCK_ELEMS) {
        let (header, q) = quantize_block(block, 31.0);
        out.extend_from_slice(&header);
        pack_values(&q, out);
    }
}

pub fn dequantize_row(bytes: &[u8], out: &mut [f32]) {
    for (block, dst) in bytes
        .chunks_exact(BLOCK_BYTES)
        .zip(out.chunks_exact_mut(BLOCK_ELEMS))
    {
        let d = f16_to_f32(u16::from_le_bytes([block[0], block[1]]));
        let dmin = f16_to_f32(u16::from_le_bytes([block[2], block[3]]));
        let (sc, mins) = unpack_scales(&block[4..16]);
        let q = unpack_values(block);
        for (j, (values, dst)) in q
            .chunks_exact(SUB)
            .zip(dst.chunks_exact_mut(SUB))
            .enumerate()
        {
            let step = d * f32::from(sc[j]);
            let shift = dmin * f32::from(mins[j]);
            for (o, v) in dst.iter_mut().zip(values) {
                *o = step * f32::from(*v) - shift;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::f16::f32_to_f16;
    use crate::quant::q4_k;
    use crate::rng::Rng;

    #[test]
    fn values_pack_and_unpack_through_the_fifth_bit_layout() {
        let mut rng = Rng::new(31);
        for _ in 0..100 {
            let q: [u8; 256] = std::array::from_fn(|_| (rng.next_u64() & 31) as u8);
            let mut bytes = vec![0u8; 16];
            pack_values(&q, &mut bytes);
            assert_eq!(bytes.len(), BLOCK_BYTES);
            assert_eq!(unpack_values(&bytes), q);
        }
    }

    #[test]
    fn known_block_decodes_to_hand_computed_values() {
        let mut block = vec![0u8; BLOCK_BYTES];
        block[..2].copy_from_slice(&f32_to_f16(0.5).to_le_bytes());
        block[2..4].copy_from_slice(&f32_to_f16(0.25).to_le_bytes());
        let sc = [2, 3, 4, 5, 6, 7, 8, 9];
        let mins = [1, 0, 0, 0, 0, 0, 0, 2];
        block[4..16].copy_from_slice(&q4_k::pack_scales(&sc, &mins));
        block[16] = 0b0000_0101;
        block[16 + 3] = 0b0000_1000;
        block[48] = 0x3a;
        block[48 + 32 + 3] = 0xf1;
        let mut out = [0f32; 256];
        dequantize_row(&block, &mut out);
        assert_eq!(out[0], 0.5 * 2.0 * 26.0 - 0.25 * 1.0);
        assert_eq!(out[32], 0.5 * 3.0 * 3.0);
        assert_eq!(out[64], 0.5 * 4.0 * 16.0);
        assert_eq!(out[64 + 3], 0.5 * 4.0 * 1.0);
        assert_eq!(out[64 + 32 + 3], 0.5 * 5.0 * 31.0);
    }

    #[test]
    fn quantised_rows_reconstruct_within_a_few_percent() {
        let mut rng = Rng::new(32);
        let x: Vec<f32> = (0..256 * 20).map(|_| rng.next_normal() * 0.05).collect();
        let mut bytes = Vec::new();
        quantize_row(&x, &mut bytes);
        assert_eq!(bytes.len(), 20 * BLOCK_BYTES);
        let mut back = vec![0f32; x.len()];
        dequantize_row(&bytes, &mut back);
        let err: f32 = x.iter().zip(&back).map(|(a, b)| (a - b).powi(2)).sum();
        let energy: f32 = x.iter().map(|a| a * a).sum();
        assert!((err / energy).sqrt() < 0.04, "{}", (err / energy).sqrt());
    }
}
