// SPDX-License-Identifier: Apache-2.0
//! Quantised weight matrices resident on the GPU, split into row ranges that fit one storage
//! buffer, and the activation buffers they read.

use std::sync::Arc;

use super::device::{Bindings, Buffer, Context, Kind};
use crate::error::{LlmError, Result};
use crate::gguf::GgmlType;

/// Most weight rows one part holds; keeps a dispatch within the 65535-workgroup guarantee.
const MAX_PART_ROWS: usize = 100_000;
const Q6_K_BLOCK: usize = 210;
const Q6_K_PACKED: usize = 208;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Q8_0,
    Q4K,
    Q6K,
}

impl Format {
    pub fn of(dtype: GgmlType) -> Result<Self> {
        match dtype {
            GgmlType::Q8_0 => Ok(Self::Q8_0),
            GgmlType::Q4K => Ok(Self::Q4K),
            GgmlType::Q6K => Ok(Self::Q6K),
            other => Err(LlmError::Unsupported(format!(
                "vulkan: tensor type {} has no GPU kernel",
                other.id()
            ))),
        }
    }

    /// Whether products read the per-256 activation form.
    pub fn reads_super_activation(self) -> bool {
        self != Self::Q8_0
    }

    fn main_row_bytes(self, cols: usize) -> usize {
        match self {
            Self::Q8_0 => cols,
            Self::Q4K => cols / 256 * 144,
            Self::Q6K => cols / 256 * Q6_K_PACKED,
        }
    }
}

/// An activation matrix quantised on the GPU in both forms a product can read.
pub struct Act {
    pub width: usize,
    pub qa: Buffer,
    pub sa: Buffer,
    pub qb: Buffer,
    pub sb: Buffer,
    pub sums: Buffer,
}

impl Act {
    pub fn new(ctx: &Arc<Context>, rows: usize, width: usize) -> Result<Self> {
        if !width.is_multiple_of(32) {
            return Err(LlmError::Shape(format!(
                "activation width {width} is not a multiple of 32"
            )));
        }
        let bytes = rows * width;
        Ok(Self {
            width,
            qa: Buffer::new(ctx, bytes, Kind::Device)?,
            sa: Buffer::new(ctx, bytes / 32 * 4, Kind::Device)?,
            qb: Buffer::new(ctx, bytes, Kind::Device)?,
            sb: Buffer::new(ctx, bytes / 256 * 4, Kind::Device)?,
            sums: Buffer::new(ctx, bytes / 32 * 4, Kind::Device)?,
        })
    }
}

pub struct Part {
    pub rows: usize,
    pub first_row: usize,
    pub set: Bindings,
    _main: Buffer,
    _aux: Buffer,
}

pub struct Matrix {
    pub format: Format,
    pub rows: usize,
    pub cols: usize,
    pub parts: Vec<Part>,
}

impl Matrix {
    /// Uploads `data` (the GGUF layout, `rows` rows of `cols` weights) and binds each part to the
    /// activation `act` and the output buffer `out`.
    pub fn new(
        ctx: &Arc<Context>,
        dtype: GgmlType,
        (rows, cols): (usize, usize),
        data: &[u8],
        (act, out): (&Act, &Buffer),
    ) -> Result<Self> {
        let format = Format::of(dtype)?;
        let unit = if format == Format::Q8_0 { 32 } else { 256 };
        if !cols.is_multiple_of(unit) || act.width != cols {
            return Err(LlmError::Shape(format!(
                "a {rows}x{cols} {format:?} matrix does not fit"
            )));
        }
        let row_bytes = dtype.row_bytes(cols)?;
        if data.len() != rows * row_bytes {
            return Err(LlmError::Shape(
                "weight bytes do not match the shape".into(),
            ));
        }
        let limit = (ctx.info().max_storage_buffer_range as usize).min(256 << 20);
        let per_part = (limit / format.main_row_bytes(cols).max(1))
            .min(MAX_PART_ROWS)
            .max(1);
        let mut parts = Vec::new();
        let mut first = 0;
        while first < rows {
            let count = per_part.min(rows - first);
            let slice = &data[first * row_bytes..(first + count) * row_bytes];
            let (main, aux) = repack(format, cols, count, slice);
            let main_buffer = Buffer::new(ctx, main.len(), Kind::Device)?;
            ctx.upload(&main_buffer, 0, &main)?;
            let aux_buffer = Buffer::new(ctx, aux.len().max(16), Kind::Device)?;
            if !aux.is_empty() {
                ctx.upload(&aux_buffer, 0, &aux)?;
            }
            let (q, s, sums) = if format.reads_super_activation() {
                (&act.qb, &act.sb, &act.sums)
            } else {
                (&act.qa, &act.sa, &act.sa)
            };
            let set = ctx.bindings(&[&main_buffer, &aux_buffer, q, s, sums, out])?;
            parts.push(Part {
                rows: count,
                first_row: first,
                set,
                _main: main_buffer,
                _aux: aux_buffer,
            });
            first += count;
        }
        Ok(Self {
            format,
            rows,
            cols,
            parts,
        })
    }
}

/// Rearranges file-layout blocks into word-aligned arrays the shaders read directly.
fn repack(format: Format, cols: usize, rows: usize, data: &[u8]) -> (Vec<u8>, Vec<u8>) {
    match format {
        Format::Q8_0 => {
            let blocks = rows * cols / 32;
            let mut qs = Vec::with_capacity(blocks * 32);
            let mut scales = Vec::with_capacity((blocks * 2).next_multiple_of(4));
            for block in data.chunks_exact(34) {
                scales.extend_from_slice(&block[..2]);
                qs.extend_from_slice(&block[2..]);
            }
            scales.resize(scales.len().next_multiple_of(4), 0);
            (qs, scales)
        }
        Format::Q4K => (data.to_vec(), Vec::new()),
        Format::Q6K => {
            let blocks = rows * cols / 256;
            let mut main = Vec::with_capacity(blocks * Q6_K_PACKED);
            let mut d = Vec::with_capacity((blocks * 2).next_multiple_of(4));
            for block in data.chunks_exact(Q6_K_BLOCK) {
                main.extend_from_slice(&block[..Q6_K_PACKED]);
                d.extend_from_slice(&block[Q6_K_PACKED..]);
            }
            d.resize(d.len().next_multiple_of(4), 0);
            (main, d)
        }
    }
}
