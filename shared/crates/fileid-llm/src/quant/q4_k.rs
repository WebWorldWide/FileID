// SPDX-License-Identifier: Apache-2.0
//! Q4_K: super-blocks of 256 weights in eight sub-blocks of 32.
//!
//! Layout (144 bytes): f16 `d`, f16 `dmin`, 12 bytes holding eight 6-bit scales and eight
//! 6-bit minimums, then 128 bytes of nibbles. Sub-blocks `2c` and `2c+1` share bytes
//! `32c..32c+32` of the nibble area (low and high nibble). Weight = `d*sc*q - dmin*m`.

use super::f16::{f16_to_f32, f32_to_f16};

pub const BLOCK_ELEMS: usize = 256;
pub const BLOCK_BYTES: usize = 144;
pub(super) const SUB: usize = 32;

pub fn pack_scales(sc: &[u8; 8], mins: &[u8; 8]) -> [u8; 12] {
    let mut q = [0u8; 12];
    for j in 0..4 {
        q[j] = (sc[j] & 63) | ((sc[j + 4] >> 4) << 6);
        q[j + 4] = (mins[j] & 63) | ((mins[j + 4] >> 4) << 6);
        q[j + 8] = (sc[j + 4] & 0xf) | ((mins[j + 4] & 0xf) << 4);
    }
    q
}

pub fn unpack_scales(q: &[u8]) -> ([u8; 8], [u8; 8]) {
    let mut sc = [0u8; 8];
    let mut mins = [0u8; 8];
    for j in 0..4 {
        sc[j] = q[j] & 63;
        mins[j] = q[j + 4] & 63;
        sc[j + 4] = (q[j + 8] & 0xf) | ((q[j] >> 6) << 4);
        mins[j + 4] = (q[j + 8] >> 4) | ((q[j + 4] >> 6) << 4);
    }
    (sc, mins)
}

/// The 16-byte block header (`d`, `dmin`, packed scales) and the weights `0..=levels` of one
/// 256-weight block.
pub(super) fn quantize_block(block: &[f32], levels: f32) -> ([u8; 16], [u8; BLOCK_ELEMS]) {
    let mut scales = [0f32; 8];
    let mut offsets = [0f32; 8];
    for (j, sub) in block.chunks_exact(SUB).enumerate() {
        let lo = sub.iter().fold(f32::MAX, |m, v| m.min(*v)).min(0.0);
        let hi = sub.iter().fold(f32::MIN, |m, v| m.max(*v));
        scales[j] = (hi - lo) / levels;
        offsets[j] = -lo;
    }
    let d = f16_to_f32(f32_to_f16(
        scales.iter().fold(0f32, |m, v| m.max(*v)) / 63.0,
    ));
    let dmin = f16_to_f32(f32_to_f16(
        offsets.iter().fold(0f32, |m, v| m.max(*v)) / 63.0,
    ));
    let mut sc = [0u8; 8];
    let mut mins = [0u8; 8];
    for j in 0..8 {
        sc[j] = if d == 0.0 {
            0
        } else {
            (scales[j] / d).round().min(63.0) as u8
        };
        mins[j] = if dmin == 0.0 {
            0
        } else {
            (offsets[j] / dmin).round().min(63.0) as u8
        };
    }
    let mut header = [0u8; 16];
    header[..2].copy_from_slice(&f32_to_f16(d).to_le_bytes());
    header[2..4].copy_from_slice(&f32_to_f16(dmin).to_le_bytes());
    header[4..].copy_from_slice(&pack_scales(&sc, &mins));

    let mut q = [0u8; BLOCK_ELEMS];
    for (j, sub) in block.chunks_exact(SUB).enumerate() {
        let step = d * f32::from(sc[j]);
        let shift = dmin * f32::from(mins[j]);
        for (dst, v) in q[j * SUB..(j + 1) * SUB].iter_mut().zip(sub) {
            *dst = if step == 0.0 {
                0
            } else {
                ((v + shift) / step).round().clamp(0.0, levels) as u8
            };
        }
    }
    (header, q)
}

pub fn quantize_row(x: &[f32], out: &mut Vec<u8>) {
    debug_assert!(x.len().is_multiple_of(BLOCK_ELEMS));
    for block in x.chunks_exact(BLOCK_ELEMS) {
        let (header, q) = quantize_block(block, 15.0);
        out.extend_from_slice(&header);
        for pair in q.chunks_exact(2 * SUB) {
            out.extend((0..SUB).map(|l| pair[l] | (pair[l + SUB] << 4)));
        }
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
        for (c, (nibbles, dst)) in block[16..]
            .chunks_exact(SUB)
            .zip(dst.chunks_exact_mut(2 * SUB))
            .enumerate()
        {
            let (lo, hi) = dst.split_at_mut(SUB);
            for l in 0..SUB {
                lo[l] = d * f32::from(sc[2 * c]) * f32::from(nibbles[l] & 0xf)
                    - dmin * f32::from(mins[2 * c]);
                hi[l] = d * f32::from(sc[2 * c + 1]) * f32::from(nibbles[l] >> 4)
                    - dmin * f32::from(mins[2 * c + 1]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn scales_pack_to_hand_computed_bytes() {
        let sc = [1, 2, 3, 4, 5, 6, 7, 8];
        let mins = [9, 10, 11, 12, 13, 14, 15, 16];
        assert_eq!(
            pack_scales(&sc, &mins),
            [1, 2, 3, 4, 9, 10, 11, 76, 213, 230, 247, 8]
        );
    }

    #[test]
    fn six_bit_scales_round_trip_exhaustively_per_slot() {
        let mut rng = Rng::new(5);
        for _ in 0..2000 {
            let sc: [u8; 8] = std::array::from_fn(|_| (rng.next_u64() & 63) as u8);
            let mins: [u8; 8] = std::array::from_fn(|_| (rng.next_u64() & 63) as u8);
            assert_eq!(unpack_scales(&pack_scales(&sc, &mins)), (sc, mins));
        }
    }

    #[test]
    fn known_block_decodes_to_hand_computed_values() {
        let mut block = vec![0u8; BLOCK_BYTES];
        block[..2].copy_from_slice(&f32_to_f16(0.5).to_le_bytes());
        block[2..4].copy_from_slice(&f32_to_f16(0.25).to_le_bytes());
        let sc = [2, 3, 4, 5, 6, 7, 8, 9];
        let mins = [1, 0, 0, 0, 0, 0, 0, 2];
        block[4..16].copy_from_slice(&pack_scales(&sc, &mins));
        block[16] = 0x3a;
        block[16 + 33] = 0xf1;
        let mut out = [0f32; 256];
        dequantize_row(&block, &mut out);
        assert_eq!(out[0], 0.5 * 2.0 * 10.0 - 0.25 * 1.0);
        assert_eq!(out[32], 0.5 * 3.0 * 3.0);
        assert_eq!(out[64 + 1], 0.5 * 4.0 * 1.0);
        assert_eq!(out[64 + 32 + 1], 0.5 * 5.0 * 15.0);
        assert_eq!(out[255], 0.0 - 0.25 * 2.0);
    }

    #[test]
    fn quantised_rows_reconstruct_within_a_few_percent() {
        let mut rng = Rng::new(9);
        let x: Vec<f32> = (0..256 * 40).map(|_| rng.next_normal() * 0.05).collect();
        let mut bytes = Vec::new();
        quantize_row(&x, &mut bytes);
        assert_eq!(bytes.len(), 40 * BLOCK_BYTES);
        let mut back = vec![0f32; x.len()];
        dequantize_row(&bytes, &mut back);
        let err: f32 = x.iter().zip(&back).map(|(a, b)| (a - b).powi(2)).sum();
        let energy: f32 = x.iter().map(|a| a * a).sum();
        assert!(
            (err / energy).sqrt() < 0.08,
            "relative rms error {}",
            (err / energy).sqrt()
        );
        for (xb, bb) in x.chunks(256).zip(back.chunks(256)) {
            let range = xb.iter().fold(0f32, |m, v| m.max(v.abs())) * 2.0;
            assert!(xb.iter().zip(bb).all(|(a, b)| (a - b).abs() <= range * 0.1));
        }
    }

    #[test]
    fn constant_and_zero_blocks_are_handled() {
        for value in [0.0f32, 0.7, -0.7] {
            let x = [value; 256];
            let mut bytes = Vec::new();
            quantize_row(&x, &mut bytes);
            let mut back = [9f32; 256];
            dequantize_row(&bytes, &mut back);
            assert!(
                back.iter()
                    .all(|b| (b - value).abs() <= value.abs() * 0.02 + 1e-6),
                "{value}: {}",
                back[0]
            );
        }
    }
}
