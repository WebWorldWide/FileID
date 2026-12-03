// SPDX-License-Identifier: Apache-2.0
//! Weights regrouped four rows at a time so one pass over memory feeds four dot products.
//! Every weight is widened to at least one byte so the integer dot kernels need no unpacking.
//!
//! Q8_0 group, per 32-column block (136 bytes): four f16 scales, then the weights in runs of four
//! columns, `[run][row][4]`, so one `sdot` by lane accumulates all four rows at once.
//!
//! Q4_K group, per 256-column super-block (592 bytes): four f16 `d`, four f16 `dmin`, the eight
//! unpacked 6-bit scales as `[sub][row]` bytes, the eight minimums likewise, then the nibble
//! bytes as `[pair][run][row][4]` where a pair is 32 bytes (64 columns) of a row.
//!
//! Offset group (Q4_1, Q5_1), per 32-column block (144 bytes): four f16 scales, four f16 minimums,
//! then the unsigned weights laid out as in the Q8_0 group.
//!
//! Q5_K group, per super-block (1104 bytes): the Q4_K header, then the 256 weights per row as
//! `[sub][run][row][4]` bytes. Q6_K group (1096 bytes): four f16 `d`, the sixteen i8 scales as
//! `[sub16][row]`, then the centred weights laid out as in Q5_K.
//!
//! Q4_0 and Q5_0 use the Q8_0 group with centred weights.
//!
//! The last group is padded with zero rows when the row count is not a multiple of four.

use super::Input;
use crate::gguf::GgmlType;
use crate::quant::f16::f16_to_f32;
use crate::quant::{legacy, q4_k, q5_k, q6_k};

pub const GROUP_ROWS: usize = 4;
pub const Q8_PACKED_BLOCK: usize = 8 + 4 * 32;
pub const OFFSET_PACKED_BLOCK: usize = 16 + 4 * 32;
pub const Q4K_PACKED_BLOCK: usize = 16 + 64 + 4 * 128;
pub const Q5K_PACKED_BLOCK: usize = 16 + 64 + 4 * 256;
pub const Q6K_PACKED_BLOCK: usize = 8 + 64 + 4 * 256;

/// How a weight type is stored in a group of four rows. Q8_0, Q4_0 and Q5_0 share `Int8` (the
/// centred weights are exact in eight bits); Q4_1 and Q5_1 share `Offset` (unsigned weights and
/// a per-block minimum); Q4_K, Q5_K and Q6_K keep their super-block structure with the weights
/// widened to one byte each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Int8,
    Offset,
    Q4K,
    Q5K,
    Q6K,
}

impl Layout {
    pub fn of(dtype: GgmlType) -> Option<Self> {
        match dtype {
            GgmlType::Q8_0 | GgmlType::Q4_0 | GgmlType::Q5_0 => Some(Self::Int8),
            GgmlType::Q4_1 | GgmlType::Q5_1 => Some(Self::Offset),
            GgmlType::Q4K => Some(Self::Q4K),
            GgmlType::Q5K => Some(Self::Q5K),
            GgmlType::Q6K => Some(Self::Q6K),
            _ => None,
        }
    }

    pub fn packed_block(self) -> usize {
        match self {
            Self::Int8 => Q8_PACKED_BLOCK,
            Self::Offset => OFFSET_PACKED_BLOCK,
            Self::Q4K => Q4K_PACKED_BLOCK,
            Self::Q5K => Q5K_PACKED_BLOCK,
            Self::Q6K => Q6K_PACKED_BLOCK,
        }
    }

    /// Whether products read the activation's per-256 quantisation.
    pub fn reads_super_activation(self) -> bool {
        matches!(self, Self::Q4K | Self::Q5K | Self::Q6K)
    }
}

#[derive(Debug, Clone)]
pub struct Packed {
    pub kind: GgmlType,
    pub layout: Layout,
    pub group_bytes: usize,
    pub data: Vec<u8>,
}

pub fn supports(dtype: GgmlType) -> bool {
    Layout::of(dtype).is_some()
}

impl Packed {
    /// `rows_data` holds `rows` consecutive rows in the file layout of `dtype`.
    pub fn pack(dtype: GgmlType, rows: usize, row_bytes: usize, rows_data: &[u8]) -> Self {
        let layout = Layout::of(dtype).expect("a packable type");
        let block_in = dtype.block_layout().expect("a sized type").1;
        let block_out = layout.packed_block();
        let blocks = row_bytes / block_in;
        let groups = rows.div_ceil(GROUP_ROWS);
        let group_bytes = blocks * block_out;
        let zero_block = [0u8; q6_k::BLOCK_BYTES];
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
                match dtype {
                    GgmlType::Q8_0 => pack_q8_block(source, out),
                    GgmlType::Q4_0 | GgmlType::Q5_0 => pack_centred_block(dtype, source, out),
                    GgmlType::Q4_1 | GgmlType::Q5_1 => pack_offset_block(dtype, source, out),
                    GgmlType::Q4K => pack_q4k_block(source, out),
                    GgmlType::Q5K => pack_q5k_block(source, out),
                    _ => pack_q6k_block(source, out),
                }
            }
        }
        Self {
            kind: dtype,
            layout,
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
        for block in group.chunks_exact(self.layout.packed_block()) {
            match self.kind {
                GgmlType::Q8_0 => unpack_q8_block(block, r, &mut out),
                GgmlType::Q4_0 | GgmlType::Q5_0 => {
                    unpack_centred_block(self.kind, block, r, &mut out);
                }
                GgmlType::Q4_1 | GgmlType::Q5_1 => {
                    unpack_offset_block(self.kind, block, r, &mut out);
                }
                GgmlType::Q4K => unpack_q4k_block(block, r, &mut out),
                GgmlType::Q5K => unpack_q5k_block(block, r, &mut out),
                _ => unpack_q6k_block(block, r, &mut out),
            }
        }
        out
    }
}

/// Offset of column `i` (0..32) of row `r` within a 32-column run area of four rows.
fn run_at(i: usize, r: usize) -> usize {
    16 * (i / 4) + 4 * r + i % 4
}

fn pack_q8_block(source: [&[u8]; 4], out: &mut [u8]) {
    for (r, row) in source.iter().enumerate() {
        out[2 * r..2 * r + 2].copy_from_slice(&row[..2]);
        for i in 0..32 {
            out[8 + run_at(i, r)] = row[2 + i];
        }
    }
}

fn unpack_q8_block(block: &[u8], r: usize, out: &mut Vec<u8>) {
    out.extend_from_slice(&block[2 * r..2 * r + 2]);
    out.extend((0..32).map(|i| block[8 + run_at(i, r)]));
}

fn pack_centred_block(dtype: GgmlType, source: [&[u8]; 4], out: &mut [u8]) {
    let kind = legacy::Kind::of(dtype).expect("a legacy type");
    for (r, row) in source.iter().enumerate() {
        let block = legacy::parse(kind, row);
        out[2 * r..2 * r + 2].copy_from_slice(&block.d.to_le_bytes());
        for (i, q) in block.q.iter().enumerate() {
            out[8 + run_at(i, r)] = (i32::from(*q) - kind.offset()) as i8 as u8;
        }
    }
}

fn unpack_centred_block(dtype: GgmlType, block: &[u8], r: usize, out: &mut Vec<u8>) {
    let kind = legacy::Kind::of(dtype).expect("a legacy type");
    let q =
        std::array::from_fn(|i| (i32::from(block[8 + run_at(i, r)] as i8) + kind.offset()) as u8);
    let d = u16::from_le_bytes([block[2 * r], block[2 * r + 1]]);
    legacy::write(kind, &legacy::Block { d, m: 0, q }, out);
}

fn pack_offset_block(dtype: GgmlType, source: [&[u8]; 4], out: &mut [u8]) {
    let kind = legacy::Kind::of(dtype).expect("a legacy type");
    for (r, row) in source.iter().enumerate() {
        let block = legacy::parse(kind, row);
        out[2 * r..2 * r + 2].copy_from_slice(&block.d.to_le_bytes());
        out[8 + 2 * r..8 + 2 * r + 2].copy_from_slice(&block.m.to_le_bytes());
        for (i, q) in block.q.iter().enumerate() {
            out[16 + run_at(i, r)] = *q;
        }
    }
}

fn unpack_offset_block(dtype: GgmlType, block: &[u8], r: usize, out: &mut Vec<u8>) {
    let kind = legacy::Kind::of(dtype).expect("a legacy type");
    let half = |at: usize| u16::from_le_bytes([block[at], block[at + 1]]);
    let q = std::array::from_fn(|i| block[16 + run_at(i, r)]);
    legacy::write(
        kind,
        &legacy::Block {
            d: half(2 * r),
            m: half(8 + 2 * r),
            q,
        },
        out,
    );
}

/// Offset of column `i` (0..256) of row `r` in the byte-per-weight area of a super-block.
fn wide_at(i: usize, r: usize) -> usize {
    128 * (i / 32) + run_at(i % 32, r)
}

fn pack_k_header(source: [&[u8]; 4], out: &mut [u8]) {
    for (r, row) in source.iter().enumerate() {
        out[2 * r..2 * r + 2].copy_from_slice(&row[..2]);
        out[8 + 2 * r..8 + 2 * r + 2].copy_from_slice(&row[2..4]);
        let (sc, mins) = q4_k::unpack_scales(&row[4..16]);
        for s in 0..8 {
            out[16 + s * 4 + r] = sc[s];
            out[48 + s * 4 + r] = mins[s];
        }
    }
}

fn unpack_k_header(block: &[u8], r: usize, out: &mut Vec<u8>) {
    out.extend_from_slice(&block[2 * r..2 * r + 2]);
    out.extend_from_slice(&block[8 + 2 * r..8 + 2 * r + 2]);
    let sc: [u8; 8] = std::array::from_fn(|s| block[16 + s * 4 + r]);
    let mins: [u8; 8] = std::array::from_fn(|s| block[48 + s * 4 + r]);
    out.extend_from_slice(&q4_k::pack_scales(&sc, &mins));
}

fn pack_q4k_block(source: [&[u8]; 4], out: &mut [u8]) {
    pack_k_header(source, out);
    for (r, row) in source.iter().enumerate() {
        for i in 0..128 {
            out[80 + 128 * (i / 32) + 16 * (i % 32 / 4) + 4 * r + i % 4] = row[16 + i];
        }
    }
}

fn unpack_q4k_block(block: &[u8], r: usize, out: &mut Vec<u8>) {
    unpack_k_header(block, r, out);
    out.extend((0..128).map(|i| block[80 + 128 * (i / 32) + 16 * (i % 32 / 4) + 4 * r + i % 4]));
}

fn pack_q5k_block(source: [&[u8]; 4], out: &mut [u8]) {
    pack_k_header(source, out);
    for (r, row) in source.iter().enumerate() {
        for (i, q) in q5_k::unpack_values(row).iter().enumerate() {
            out[80 + wide_at(i, r)] = *q;
        }
    }
}

fn unpack_q5k_block(block: &[u8], r: usize, out: &mut Vec<u8>) {
    unpack_k_header(block, r, out);
    let q = std::array::from_fn(|i| block[80 + wide_at(i, r)]);
    q5_k::pack_values(&q, out);
}

fn pack_q6k_block(source: [&[u8]; 4], out: &mut [u8]) {
    for (r, row) in source.iter().enumerate() {
        out[2 * r..2 * r + 2].copy_from_slice(&row[208..210]);
        for (j, sc) in q6_k::scales(row).iter().enumerate() {
            out[8 + j * 4 + r] = *sc as u8;
        }
        for (i, q) in q6_k::unpack_values(row).iter().enumerate() {
            out[72 + wide_at(i, r)] = *q as u8;
        }
    }
}

fn unpack_q6k_block(block: &[u8], r: usize, out: &mut Vec<u8>) {
    let values = std::array::from_fn(|i| block[72 + wide_at(i, r)] as i8);
    q6_k::pack_values(&values, out);
    out.extend((0..16).map(|j| block[8 + j * 4 + r]));
    out.extend_from_slice(&block[2 * r..2 * r + 2]);
}

/// Row `row` of a group against one input, in the accumulation order the vector kernels use.
/// `single` selects the Q6_K arithmetic llama.cpp uses for the trailing tokens of a batch.
pub fn dot(layout: Layout, group: &[u8], row: usize, input: &Input, single: bool) -> f32 {
    match layout {
        Layout::Int8 => dot_int8(group, row, input),
        Layout::Offset => dot_offset(group, row, input),
        Layout::Q4K => dot_q4_k(group, row, input),
        Layout::Q5K => dot_q5_k(group, row, input),
        Layout::Q6K => dot_q6_k(group, row, input, single),
    }
}

/// The accumulation order is the one the NEON kernels use: the block's integer dot product is
/// exact, then one fused multiply-add per block.
pub fn dot_int8(group: &[u8], row: usize, input: &Input) -> f32 {
    let mut acc = 0f32;
    for (b, block) in group.chunks_exact(Q8_PACKED_BLOCK).enumerate() {
        let d = half(block, 2 * row) * input.q.scales[b];
        let act = &input.q.qs[b * 32..(b + 1) * 32];
        let int: i32 = (0..32)
            .map(|i| i32::from(block[8 + run_at(i, row)] as i8) * i32::from(act[i]))
            .sum();
        acc = (int as f32).mul_add(d, acc);
    }
    acc
}

/// As [`dot_int8`], plus the weights' per-block minimum times the activation group's sum.
pub fn dot_offset(group: &[u8], row: usize, input: &Input) -> f32 {
    let mut acc = 0f32;
    let mut minimum = 0f32;
    for (b, block) in group.chunks_exact(OFFSET_PACKED_BLOCK).enumerate() {
        let d = half(block, 2 * row) * input.q.scales[b];
        let act = &input.q.qs[b * 32..(b + 1) * 32];
        let int: i32 = (0..32)
            .map(|i| i32::from(block[16 + run_at(i, row)]) * i32::from(act[i]))
            .sum();
        acc = (int as f32).mul_add(d, acc);
        minimum = half(block, 8 + 2 * row).mul_add(input.q.sums[b], minimum);
    }
    acc + minimum
}

/// Each pair of sub-blocks (64 weights) multiplies its exact integer sum by the combined float
/// scale with one fused multiply-add, and the minimums, also exact integers, are subtracted once
/// per super-block: the order of llama.cpp's repacked Q4_K kernels.
pub fn dot_q4_k(group: &[u8], row: usize, input: &Input) -> f32 {
    dot_k(group, row, input, Q4K_PACKED_BLOCK, |block, sub, i| {
        let byte = block[80 + 128 * (sub / 2) + 16 * (i / 4) + 4 * row + i % 4];
        (byte >> (4 * (sub % 2))) & 0xf
    })
}

pub fn dot_q5_k(group: &[u8], row: usize, input: &Input) -> f32 {
    dot_k(group, row, input, Q5K_PACKED_BLOCK, |block, sub, i| {
        block[80 + 128 * sub + run_at(i, row)]
    })
}

fn dot_k(
    group: &[u8],
    row: usize,
    input: &Input,
    packed_block: usize,
    weight: impl Fn(&[u8], usize, usize) -> u8,
) -> f32 {
    let k = &input.q.k;
    let mut acc = 0f32;
    for (b, block) in group.chunks_exact(packed_block).enumerate() {
        let scale = half(block, 2 * row) * k.scales[b];
        let min_scale = half(block, 8 + 2 * row) * k.scales[b];
        let mut offsets = 0i32;
        for pair in 0..4 {
            let mut weighted = 0i32;
            for sub in 2 * pair..2 * pair + 2 {
                let g = b * 8 + sub;
                let act = &k.qs[g * 32..(g + 1) * 32];
                let int: i32 = (0..32)
                    .map(|i| i32::from(weight(block, sub, i)) * i32::from(act[i]))
                    .sum();
                weighted += i32::from(block[16 + sub * 4 + row]) * int;
                offsets += i32::from(block[48 + sub * 4 + row]) * k.sums[g];
            }
            acc = (weighted as f32).mul_add(scale, acc);
        }
        acc = (-(offsets as f32)).mul_add(min_scale, acc);
    }
    acc
}

/// Signed eight-bit scales per sixteen weights multiply exact integer sums of centred weights.
/// llama.cpp scales the block sum and adds it for its single-vector kernel (`single`) and fuses
/// the two for the four-token kernel.
pub fn dot_q6_k(group: &[u8], row: usize, input: &Input, single: bool) -> f32 {
    let k = &input.q.k;
    let mut acc = 0f32;
    for (b, block) in group.chunks_exact(Q6K_PACKED_BLOCK).enumerate() {
        let scale = half(block, 2 * row) * k.scales[b];
        let mut weighted = 0i32;
        for sub in 0..8 {
            let g = b * 8 + sub;
            let act = &k.qs[g * 32..(g + 1) * 32];
            for part in 0..2 {
                let int: i32 = (16 * part..16 * part + 16)
                    .map(|i| {
                        i32::from(block[72 + 128 * sub + run_at(i, row)] as i8) * i32::from(act[i])
                    })
                    .sum();
                weighted += i32::from(block[8 + (2 * sub + part) * 4 + row] as i8) * int;
            }
        }
        acc = if single {
            acc + weighted as f32 * scale
        } else {
            (weighted as f32).mul_add(scale, acc)
        };
    }
    acc
}

fn half(block: &[u8], at: usize) -> f32 {
    f16_to_f32(u16::from_le_bytes([block[at], block[at + 1]]))
}
