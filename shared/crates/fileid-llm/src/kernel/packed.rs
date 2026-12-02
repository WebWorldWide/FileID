// SPDX-License-Identifier: Apache-2.0
//! Weights regrouped four rows at a time so one pass over memory feeds four dot products.
//!
//! Q8_0 group, per 32-column block (136 bytes): four f16 scales, then the weights in runs of four
//! columns, `[run][row][4]`, so one `sdot` by lane accumulates all four rows at once.
//!
//! Q4_K group, per 256-column super-block (592 bytes): four f16 `d`, four f16 `dmin`, the eight
//! unpacked 6-bit scales as `[sub][row]` bytes, the eight minimums likewise, then the nibble
//! bytes as `[pair][run][row][4]` where a pair is 32 bytes (64 columns) of a row.
//!
//! The last group is padded with zero rows when the row count is not a multiple of four.

use super::Input;
use crate::gguf::GgmlType;
use crate::quant::f16::f16_to_f32;
use crate::quant::{q4_k, q8_0};

pub const GROUP_ROWS: usize = 4;
pub const Q8_PACKED_BLOCK: usize = 8 + 4 * 32;
pub const Q4K_PACKED_BLOCK: usize = 16 + 64 + 4 * 128;

#[derive(Debug, Clone)]
pub struct Packed {
    pub kind: GgmlType,
    pub group_bytes: usize,
    pub data: Vec<u8>,
}

pub fn supports(dtype: GgmlType) -> bool {
    matches!(dtype, GgmlType::Q8_0 | GgmlType::Q4K)
}

impl Packed {
    /// `rows_data` holds `rows` consecutive rows in the file layout of `dtype`.
    pub fn pack(dtype: GgmlType, rows: usize, row_bytes: usize, rows_data: &[u8]) -> Self {
        let (block_in, block_out) = match dtype {
            GgmlType::Q8_0 => (q8_0::BLOCK_BYTES, Q8_PACKED_BLOCK),
            _ => (q4_k::BLOCK_BYTES, Q4K_PACKED_BLOCK),
        };
        let blocks = row_bytes / block_in;
        let groups = rows.div_ceil(GROUP_ROWS);
        let group_bytes = blocks * block_out;
        let zero_block = [0u8; q4_k::BLOCK_BYTES];
        let mut data = vec![0u8; groups * group_bytes];
        for (g, group) in data.chunks_exact_mut(group_bytes).enumerate() {
            for (b, out) in group.chunks_exact_mut(block_out).enumerate() {
                let source: [&[u8]; 4] = std::array::from_fn(|r| {
                    let row = g * GROUP_ROWS + r;
                    if row < rows {
                        &rows_data[row * row_bytes + b * block_in..][..block_in]
                    } else {
                        &zero_block[..block_in]
                    }
                });
                if dtype == GgmlType::Q8_0 {
                    pack_q8_block(source, out);
                } else {
                    pack_q4k_block(source, out);
                }
            }
        }
        Self {
            kind: dtype,
            group_bytes,
            data,
        }
    }

    pub fn group(&self, index: usize) -> &[u8] {
        &self.data[index * self.group_bytes..(index + 1) * self.group_bytes]
    }

    /// Rebuilds row `row` in the file layout.
    pub fn row_bytes(&self, row: usize) -> Vec<u8> {
        let group = self.group(row / GROUP_ROWS);
        let r = row % GROUP_ROWS;
        let mut out = Vec::new();
        if self.kind == GgmlType::Q8_0 {
            for block in group.chunks_exact(Q8_PACKED_BLOCK) {
                out.extend_from_slice(&block[2 * r..2 * r + 2]);
                out.extend((0..32).map(|i| block[8 + 16 * (i / 4) + 4 * r + i % 4]));
            }
        } else {
            for block in group.chunks_exact(Q4K_PACKED_BLOCK) {
                out.extend_from_slice(&block[2 * r..2 * r + 2]);
                out.extend_from_slice(&block[8 + 2 * r..8 + 2 * r + 2]);
                let sc: [u8; 8] = std::array::from_fn(|s| block[16 + s * 4 + r]);
                let mins: [u8; 8] = std::array::from_fn(|s| block[48 + s * 4 + r]);
                out.extend_from_slice(&q4_k::pack_scales(&sc, &mins));
                out.extend(
                    (0..128)
                        .map(|i| block[80 + 128 * (i / 32) + 16 * (i % 32 / 4) + 4 * r + i % 4]),
                );
            }
        }
        out
    }
}

fn pack_q8_block(source: [&[u8]; 4], out: &mut [u8]) {
    for (r, row) in source.iter().enumerate() {
        out[2 * r..2 * r + 2].copy_from_slice(&row[..2]);
        for i in 0..32 {
            out[8 + 16 * (i / 4) + 4 * r + i % 4] = row[2 + i];
        }
    }
}

fn pack_q4k_block(source: [&[u8]; 4], out: &mut [u8]) {
    for (r, row) in source.iter().enumerate() {
        out[2 * r..2 * r + 2].copy_from_slice(&row[..2]);
        out[8 + 2 * r..8 + 2 * r + 2].copy_from_slice(&row[2..4]);
        let (sc, mins) = q4_k::unpack_scales(&row[4..16]);
        for s in 0..8 {
            out[16 + s * 4 + r] = sc[s];
            out[48 + s * 4 + r] = mins[s];
        }
        for i in 0..128 {
            out[80 + 128 * (i / 32) + 16 * (i % 32 / 4) + 4 * r + i % 4] = row[16 + i];
        }
    }
}

/// The accumulation order is the one the NEON kernels use: the block's integer dot product is
/// exact, then one fused multiply-add per block.
pub fn dot_q8_0(group: &[u8], row: usize, input: &Input) -> f32 {
    let mut acc = 0f32;
    for (b, block) in group.chunks_exact(Q8_PACKED_BLOCK).enumerate() {
        let d = half(block, 2 * row) * input.q.scales[b];
        let act = &input.q.qs[b * 32..(b + 1) * 32];
        let int: i32 = (0..32)
            .map(|i| i32::from(block[8 + 16 * (i / 4) + 4 * row + i % 4] as i8) * i32::from(act[i]))
            .sum();
        acc = (int as f32).mul_add(d, acc);
    }
    acc
}

/// Each super-block's weight scales and minimums multiply exact integer sums; one fused
/// multiply-add per super-block then brings in the float scales.
pub fn dot_q4_k(group: &[u8], row: usize, input: &Input) -> f32 {
    let k = &input.q.k;
    let mut acc = 0f32;
    let mut minimum = 0f32;
    for (b, block) in group.chunks_exact(Q4K_PACKED_BLOCK).enumerate() {
        let d = half(block, 2 * row);
        let dmin = half(block, 8 + 2 * row);
        let mut weighted = 0i32;
        let mut offsets = 0i32;
        for sub in 0..8 {
            let g = b * 8 + sub;
            let shift = 4 * (sub % 2);
            let act = &k.qs[g * 32..(g + 1) * 32];
            let int: i32 = (0..32)
                .map(|i| {
                    let byte = block[80 + 128 * (sub / 2) + 16 * (i / 4) + 4 * row + i % 4];
                    i32::from((byte >> shift) & 0xf) * i32::from(act[i])
                })
                .sum();
            weighted += i32::from(block[16 + sub * 4 + row]) * int;
            offsets += i32::from(block[48 + sub * 4 + row]) * k.sums[g];
        }
        acc = (weighted as f32).mul_add(d * k.scales[b], acc);
        minimum = (offsets as f32).mul_add(dmin * k.scales[b], minimum);
    }
    acc - minimum
}

fn half(block: &[u8], at: usize) -> f32 {
    f16_to_f32(u16::from_le_bytes([block[at], block[at + 1]]))
}
