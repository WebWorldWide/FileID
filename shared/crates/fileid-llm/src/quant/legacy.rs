// SPDX-License-Identifier: Apache-2.0
//! Q4_0, Q4_1, Q5_0 and Q5_1: blocks of 32 weights with one f16 scale, plus an f16 minimum in the
//! `_1` forms.
//!
//! Layout: `d`, then `m` (`_1` only), then the four high bits `qh` as a little-endian u32 (`Q5_*`
//! only), then 16 bytes of low nibbles. Weight `j < 16` is the low nibble of byte `j`, weight
//! `j + 16` its high nibble; bit `j` of `qh` is the fifth bit of weight `j`, bit `j + 16` that of
//! weight `j + 16`. Q4_0 and Q5_0 decode as `d * (q - 8)` and `d * (q - 16)`, the `_1` forms as
//! `d * q + m`.

use super::f16::{f16_to_f32, f32_to_f16};
use crate::gguf::GgmlType;

pub const BLOCK_ELEMS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Q4_0,
    Q4_1,
    Q5_0,
    Q5_1,
}

impl Kind {
    pub fn of(dtype: GgmlType) -> Option<Self> {
        match dtype {
            GgmlType::Q4_0 => Some(Self::Q4_0),
            GgmlType::Q4_1 => Some(Self::Q4_1),
            GgmlType::Q5_0 => Some(Self::Q5_0),
            GgmlType::Q5_1 => Some(Self::Q5_1),
            _ => None,
        }
    }

    pub fn has_minimum(self) -> bool {
        matches!(self, Self::Q4_1 | Self::Q5_1)
    }

    pub fn five_bit(self) -> bool {
        matches!(self, Self::Q5_0 | Self::Q5_1)
    }

    pub fn block_bytes(self) -> usize {
        16 + 2 + 2 * usize::from(self.has_minimum()) + 4 * usize::from(self.five_bit())
    }

    fn qs_at(self) -> usize {
        self.block_bytes() - 16
    }

    fn levels(self) -> f32 {
        if self.five_bit() { 31.0 } else { 15.0 }
    }

    /// The value subtracted from an unsigned weight to centre it; zero for the `_1` forms.
    pub fn offset(self) -> i32 {
        match self {
            Self::Q4_0 => 8,
            Self::Q5_0 => 16,
            _ => 0,
        }
    }
}

/// One decoded block: raw f16 scale and minimum bits and the 32 unsigned weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub d: u16,
    pub m: u16,
    pub q: [u8; BLOCK_ELEMS],
}

pub fn parse(kind: Kind, block: &[u8]) -> Block {
    let half = |at: usize| u16::from_le_bytes([block[at], block[at + 1]]);
    let m = if kind.has_minimum() { half(2) } else { 0 };
    let qs = &block[kind.qs_at()..];
    let qh = if kind.five_bit() {
        let at = kind.qs_at() - 4;
        u32::from_le_bytes([block[at], block[at + 1], block[at + 2], block[at + 3]])
    } else {
        0
    };
    let mut q = [0u8; BLOCK_ELEMS];
    for j in 0..16 {
        q[j] = (qs[j] & 0xf) | ((((qh >> j) & 1) as u8) << 4);
        q[j + 16] = (qs[j] >> 4) | ((((qh >> (j + 16)) & 1) as u8) << 4);
    }
    Block { d: half(0), m, q }
}

pub fn write(kind: Kind, block: &Block, out: &mut Vec<u8>) {
    out.extend_from_slice(&block.d.to_le_bytes());
    if kind.has_minimum() {
        out.extend_from_slice(&block.m.to_le_bytes());
    }
    if kind.five_bit() {
        let qh = block
            .q
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, q)| acc | (u32::from(q >> 4) << i));
        out.extend_from_slice(&qh.to_le_bytes());
    }
    out.extend((0..16).map(|j| (block.q[j] & 0xf) | (block.q[j + 16] << 4)));
}

pub fn dequantize_row(kind: Kind, bytes: &[u8], out: &mut [f32]) {
    for (block, dst) in bytes
        .chunks_exact(kind.block_bytes())
        .zip(out.chunks_exact_mut(BLOCK_ELEMS))
    {
        let b = parse(kind, block);
        let d = f16_to_f32(b.d);
        if kind.has_minimum() {
            let m = f16_to_f32(b.m);
            for (o, q) in dst.iter_mut().zip(&b.q) {
                *o = f32::from(*q) * d + m;
            }
        } else {
            for (o, q) in dst.iter_mut().zip(&b.q) {
                *o = (i32::from(*q) - kind.offset()) as f32 * d;
            }
        }
    }
}

pub fn quantize_row(kind: Kind, x: &[f32], out: &mut Vec<u8>) {
    debug_assert!(x.len().is_multiple_of(BLOCK_ELEMS));
    let top = kind.levels();
    for group in x.chunks_exact(BLOCK_ELEMS) {
        let mut block = Block {
            d: 0,
            m: 0,
            q: [0; BLOCK_ELEMS],
        };
        if kind.has_minimum() {
            let lo = group.iter().fold(f32::MAX, |m, v| m.min(*v));
            let hi = group.iter().fold(f32::MIN, |m, v| m.max(*v));
            let d = (hi - lo) / top;
            let inv = if d == 0.0 { 0.0 } else { 1.0 / d };
            block.d = f32_to_f16(d);
            block.m = f32_to_f16(lo);
            for (q, v) in block.q.iter_mut().zip(group) {
                *q = (((v - lo) * inv + 0.5) as i32).clamp(0, top as i32) as u8;
            }
        } else {
            let mut largest = 0f32;
            for v in group {
                if v.abs() > largest.abs() {
                    largest = *v;
                }
            }
            let centre = kind.offset() as f32;
            let d = largest / -centre;
            let inv = if d == 0.0 { 0.0 } else { 1.0 / d };
            block.d = f32_to_f16(d);
            for (q, v) in block.q.iter_mut().zip(group) {
                *q = ((v * inv + centre + 0.5) as i32).clamp(0, top as i32) as u8;
            }
        }
        write(kind, &block, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    const KINDS: [Kind; 4] = [Kind::Q4_0, Kind::Q4_1, Kind::Q5_0, Kind::Q5_1];

    #[test]
    fn block_sizes_match_the_gguf_layouts() {
        for (kind, bytes) in KINDS.iter().zip([18, 20, 22, 24]) {
            assert_eq!(kind.block_bytes(), bytes);
        }
    }

    #[test]
    fn parse_and_write_are_inverse_on_random_blocks() {
        let mut rng = Rng::new(21);
        for kind in KINDS {
            for _ in 0..200 {
                let bytes: Vec<u8> = (0..kind.block_bytes())
                    .map(|_| rng.next_u64() as u8)
                    .collect();
                let mut again = Vec::new();
                write(kind, &parse(kind, &bytes), &mut again);
                assert_eq!(again, bytes, "{kind:?}");
            }
        }
    }

    #[test]
    fn known_q5_0_block_decodes_to_hand_computed_values() {
        let mut block = vec![0u8; 22];
        block[..2].copy_from_slice(&f32_to_f16(0.5).to_le_bytes());
        let qh: u32 = (1 << 0) | (1 << 17);
        block[2..6].copy_from_slice(&qh.to_le_bytes());
        block[6] = 0xa3;
        block[7] = 0x0f;
        let mut out = [0f32; 32];
        dequantize_row(Kind::Q5_0, &block, &mut out);
        assert_eq!(out[0], 0.5 * (19.0 - 16.0));
        assert_eq!(out[16], 0.5 * (10.0 - 16.0));
        assert_eq!(out[1], 0.5 * (15.0 - 16.0));
        assert_eq!(out[17], 0.5 * (16.0 - 16.0));
        assert_eq!(out[2], 0.5 * -16.0);
    }

    #[test]
    fn known_q4_1_block_decodes_to_hand_computed_values() {
        let mut block = vec![0u8; 20];
        block[..2].copy_from_slice(&f32_to_f16(0.25).to_le_bytes());
        block[2..4].copy_from_slice(&f32_to_f16(-1.0).to_le_bytes());
        block[4] = 0x7c;
        let mut out = [0f32; 32];
        dequantize_row(Kind::Q4_1, &block, &mut out);
        assert_eq!(out[0], 0.25 * 12.0 - 1.0);
        assert_eq!(out[16], 0.25 * 7.0 - 1.0);
        assert_eq!(out[5], -1.0);
    }

    #[test]
    fn quantised_rows_reconstruct_within_one_step() {
        let mut rng = Rng::new(22);
        let x: Vec<f32> = (0..32 * 30).map(|_| rng.next_normal()).collect();
        for kind in KINDS {
            let mut bytes = Vec::new();
            quantize_row(kind, &x, &mut bytes);
            assert_eq!(bytes.len(), 30 * kind.block_bytes());
            let mut back = vec![0f32; x.len()];
            dequantize_row(kind, &bytes, &mut back);
            for (xb, bb) in x.chunks(32).zip(back.chunks(32)) {
                let range = xb.iter().fold(f32::MIN, |m, v| m.max(*v))
                    - xb.iter().fold(f32::MAX, |m, v| m.min(*v));
                let step = range / kind.levels();
                for (a, b) in xb.iter().zip(bb) {
                    assert!((a - b).abs() <= step * 1.05 + 1e-3, "{kind:?}: {a} vs {b}");
                }
            }
        }
    }
}
