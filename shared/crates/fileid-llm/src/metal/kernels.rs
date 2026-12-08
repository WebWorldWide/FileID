// SPDX-License-Identifier: Apache-2.0
//! The compiled kernels and the code that records them.
//!
//! The Metal Shading Language source is compiled when the model loads (`newLibraryWithSource`)
//! rather than shipped as a precompiled `.metallib`: the OS compiler is always present, whereas
//! the offline `metal` tool needs Xcode's separately downloaded Metal toolchain on every build
//! machine; the source stays the single reviewed artefact (no binary blob to drift from it); and
//! the OS caches compiled pipelines, so the cost (tens of milliseconds) is paid once per load.

use super::device::{Buffer, Commands, Device, Pipeline};
use crate::error::{LlmError, Result};
use crate::gguf::GgmlType;

pub const SOURCE: &str = concat!(
    include_str!("shaders/common.metal"),
    include_str!("shaders/matvec.metal"),
    include_str!("shaders/gemm.metal"),
    include_str!("shaders/ops.metal"),
    include_str!("shaders/attention.metal"),
);

/// Activation rows up to which products use the matrix-vector kernels, whose per-row result does
/// not depend on the row count.
pub const SMALL_BATCH: usize = 16;
pub const ATTN_CHUNK: usize = 128;
const MV_ROWS_PER_GROUP: usize = 8;
const MM_ROWS: usize = 64;
const MM_TOKENS: usize = 32;
const NORM_THREADS: usize = 256;
const ARGMAX_THREADS: usize = 1024;
pub const FLASH_HEAD_DIM: usize = 128;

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
            other => Err(LlmError::Unsupported(format!("metal: {other:?} weights"))),
        }
    }

    fn index(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        match self {
            Self::Q8_0 => "q8_0",
            Self::Q4K => "q4_k",
            Self::Q6K => "q6_k",
        }
    }

    pub fn block(self) -> (usize, usize) {
        match self {
            Self::Q8_0 => (32, 34),
            Self::Q4K => (256, 144),
            Self::Q6K => (256, 210),
        }
    }

    pub fn dtype(self) -> GgmlType {
        match self {
            Self::Q8_0 => GgmlType::Q8_0,
            Self::Q4K => GgmlType::Q4K,
            Self::Q6K => GgmlType::Q6K,
        }
    }
}

/// A quantised weight matrix, `rows` output features by `cols` inputs, in GGUF block layout.
pub struct Matrix {
    pub buffer: Buffer,
    pub format: Format,
    pub rows: usize,
    pub cols: usize,
}

impl Matrix {
    pub fn new(device: &Device, format: Format, (rows, cols): (usize, usize)) -> Result<Self> {
        let (elems, bytes) = format.block();
        if rows == 0 || cols == 0 || !cols.is_multiple_of(elems) {
            return Err(LlmError::Unsupported(format!(
                "metal: {cols} columns are not whole {} blocks",
                format.name()
            )));
        }
        let size = rows
            .checked_mul(cols / elems * bytes)
            .ok_or_else(|| LlmError::Shape("matrix too large".into()))?;
        Ok(Self {
            buffer: device.buffer(size)?,
            format,
            rows,
            cols,
        })
    }

    pub fn row_bytes(&self) -> usize {
        let (elems, bytes) = self.format.block();
        self.cols / elems * bytes
    }

    pub fn bytes(&self) -> usize {
        self.rows * self.row_bytes()
    }
}

/// A buffer and a byte offset into it.
pub type At<'a> = (&'a Buffer, usize);

pub struct Kernels {
    mv: Vec<[Pipeline; 3]>,
    glu: Vec<[Pipeline; 3]>,
    mm: Vec<Pipeline>,
    rms_norm: Pipeline,
    qk_norm_rope: Pipeline,
    swiglu: Pipeline,
    add_into: Pipeline,
    copy_floats: Pipeline,
    argmax: Pipeline,
    attn_split: Pipeline,
    attn_merge: Pipeline,
    attn_flash: Pipeline,
}

/// Shapes of one attention call.
#[derive(Debug, Clone, Copy)]
pub struct AttnShape {
    pub n_heads: usize,
    pub n_kv_heads: usize,
    pub head_dim: usize,
    pub start: usize,
    pub tokens: usize,
    pub capacity: usize,
    pub bidirectional: bool,
}

impl AttnShape {
    pub fn chunks(&self) -> usize {
        (self.start + self.tokens).div_ceil(ATTN_CHUNK)
    }

    fn args(&self, chunks: usize) -> [u32; 11] {
        let q_width = self.n_heads * self.head_dim;
        [
            self.n_heads as u32,
            self.n_kv_heads as u32,
            self.head_dim as u32,
            self.start as u32,
            self.tokens as u32,
            self.capacity as u32,
            (1.0f32 / (self.head_dim as f32).sqrt()).to_bits(),
            u32::from(self.bidirectional),
            chunks as u32,
            q_width as u32,
            q_width as u32,
        ]
    }
}

/// Shapes of one rotary/cache-write call.
#[derive(Debug, Clone, Copy)]
pub struct RopeShape {
    pub n_heads: usize,
    pub n_kv_heads: usize,
    pub head_dim: usize,
    pub start: usize,
    pub tokens: usize,
    pub capacity: usize,
    pub eps: f32,
    pub adjacent: bool,
}

impl Kernels {
    pub fn new(device: &Device) -> Result<Self> {
        let library = device.library(SOURCE)?;
        let get = |name: &str| device.pipeline(&library, name);
        let formats = [Format::Q8_0, Format::Q4K, Format::Q6K];
        let family = |prefix: &str| -> Result<Vec<[Pipeline; 3]>> {
            formats
                .iter()
                .map(|f| {
                    Ok([
                        get(&format!("{prefix}_{}_1", f.name()))?,
                        get(&format!("{prefix}_{}_4", f.name()))?,
                        get(&format!("{prefix}_{}_8", f.name()))?,
                    ])
                })
                .collect()
        };
        Ok(Self {
            mv: family("mv")?,
            glu: family("glu")?,
            mm: formats
                .iter()
                .map(|f| get(&format!("mm_{}", f.name())))
                .collect::<Result<_>>()?,
            rms_norm: get("rms_norm")?,
            qk_norm_rope: get("qk_norm_rope")?,
            swiglu: get("swiglu")?,
            add_into: get("add_into")?,
            copy_floats: get("copy_floats")?,
            argmax: get("argmax")?,
            attn_split: get("attn_split")?,
            attn_merge: get("attn_merge")?,
            attn_flash: get("attn_flash")?,
        })
    }

    fn small_batch(tokens: usize) -> (usize, usize) {
        match tokens {
            1 => (0, 1),
            2..=4 => (1, 4),
            _ => (2, 8),
        }
    }

    /// `y[t] = m · x[t]` (or `+=` with `accumulate`) for `tokens` rows; strides in floats.
    #[allow(clippy::too_many_arguments)]
    pub fn matmul(
        &self,
        c: &mut Commands<'_>,
        m: &Matrix,
        x: At<'_>,
        y: At<'_>,
        tokens: usize,
        (x_stride, y_stride): (usize, usize),
        accumulate: bool,
    ) {
        let args = [
            m.rows as u32,
            m.cols as u32,
            tokens as u32,
            u32::from(accumulate),
            x_stride as u32,
            y_stride as u32,
        ];
        if tokens > SMALL_BATCH && m.rows.is_multiple_of(MM_ROWS) {
            c.dispatch(
                &self.mm[m.format.index()],
                &[(&m.buffer, 0), x, y],
                &args,
                [m.rows / MM_ROWS, tokens.div_ceil(MM_TOKENS), 1],
                [128, 1, 1],
            );
            return;
        }
        let (variant, per) = Self::small_batch(tokens);
        c.dispatch(
            &self.mv[m.format.index()][variant],
            &[(&m.buffer, 0), (&m.buffer, 0), x, y],
            &args,
            [m.rows.div_ceil(MV_ROWS_PER_GROUP), tokens.div_ceil(per), 1],
            [64, 1, 1],
        );
    }

    /// Whether `glu` runs as one fused kernel for this many rows.
    pub fn fused_glu(gate: &Matrix, up: &Matrix, tokens: usize) -> bool {
        tokens <= SMALL_BATCH && gate.format == up.format
    }

    /// `out[t] = silu(gate · x[t]) * (up · x[t])` in one dispatch (see `fused_glu`).
    pub fn glu(
        &self,
        c: &mut Commands<'_>,
        (gate, up): (&Matrix, &Matrix),
        x: At<'_>,
        out: At<'_>,
        tokens: usize,
        (x_stride, y_stride): (usize, usize),
    ) {
        let (variant, per) = Self::small_batch(tokens);
        c.dispatch(
            &self.glu[gate.format.index()][variant],
            &[(&gate.buffer, 0), (&up.buffer, 0), x, out],
            &[
                gate.rows as u32,
                gate.cols as u32,
                tokens as u32,
                0,
                x_stride as u32,
                y_stride as u32,
            ],
            [
                gate.rows.div_ceil(MV_ROWS_PER_GROUP),
                tokens.div_ceil(per),
                1,
            ],
            [64, 1, 1],
        );
    }

    pub fn swiglu(&self, c: &mut Commands<'_>, gate: At<'_>, up: At<'_>, out: At<'_>, n: usize) {
        c.dispatch(
            &self.swiglu,
            &[gate, up, out],
            &[n as u32],
            [n.div_ceil(256), 1, 1],
            [256, 1, 1],
        );
    }

    /// Normalises `rows` rows of `x` starting at row `src_row` into consecutive rows of `out`.
    #[allow(clippy::too_many_arguments)]
    pub fn rms_norm(
        &self,
        c: &mut Commands<'_>,
        x: At<'_>,
        weight: At<'_>,
        out: At<'_>,
        (width, eps): (usize, f32),
        (src_row, rows): (usize, usize),
    ) {
        c.dispatch(
            &self.rms_norm,
            &[x, weight, out],
            &[
                width as u32,
                eps.to_bits(),
                src_row as u32,
                width as u32,
                width as u32,
            ],
            [rows, 1, 1],
            [NORM_THREADS, 1, 1],
        );
    }

    /// Per-head norm and rotation of queries and keys, and the f16 cache write of keys and
    /// values. `qkv` are the projection outputs, `norms` the query then key norm weights, `rot`
    /// the per-row cosines then sines.
    pub fn qk_norm_rope(
        &self,
        c: &mut Commands<'_>,
        (q, k, v): (At<'_>, At<'_>, At<'_>),
        (norms, rot): (At<'_>, At<'_>),
        (keys, values): (At<'_>, At<'_>),
        s: RopeShape,
    ) {
        c.dispatch(
            &self.qk_norm_rope,
            &[q, k, v, norms, rot, keys, values],
            &[
                s.n_heads as u32,
                s.n_kv_heads as u32,
                s.head_dim as u32,
                s.start as u32,
                s.capacity as u32,
                s.eps.to_bits(),
                u32::from(s.adjacent),
                (s.n_heads * s.head_dim) as u32,
                (s.n_kv_heads * s.head_dim) as u32,
            ],
            [s.n_heads + 2 * s.n_kv_heads, s.tokens, 1],
            [s.head_dim / 2, 1, 1],
        );
    }

    /// Attention of `s.tokens` query rows over the cache into `out`. Few rows take the split
    /// kernel and its merge (`partial` holds the chunks; a barrier is recorded between them),
    /// more rows the flash kernel.
    pub fn attention(
        &self,
        c: &mut Commands<'_>,
        q: At<'_>,
        (keys, values): (At<'_>, At<'_>),
        (partial, out): (At<'_>, At<'_>),
        s: AttnShape,
    ) {
        if s.tokens > SMALL_BATCH && s.head_dim == FLASH_HEAD_DIM {
            c.dispatch(
                &self.attn_flash,
                &[q, keys, values, out],
                &s.args(0),
                [s.tokens.div_ceil(32), s.n_heads, 1],
                [128, 1, 1],
            );
            return;
        }
        let chunks = s.chunks();
        let args = s.args(chunks);
        c.dispatch(
            &self.attn_split,
            &[q, keys, values, partial],
            &args,
            [chunks, s.n_kv_heads, s.tokens],
            [ATTN_CHUNK, 1, 1],
        );
        c.barrier();
        c.dispatch(
            &self.attn_merge,
            &[partial, out],
            &args,
            [s.n_heads, s.tokens, 1],
            [s.head_dim, 1, 1],
        );
    }

    /// `x[i] += src[src_offset + i]` for `n` floats.
    pub fn add_into(
        &self,
        c: &mut Commands<'_>,
        x: At<'_>,
        src: At<'_>,
        n: usize,
        src_offset: usize,
    ) {
        c.dispatch(
            &self.add_into,
            &[x, src],
            &[n as u32, src_offset as u32],
            [n.div_ceil(256), 1, 1],
            [256, 1, 1],
        );
    }

    pub fn copy_floats(&self, c: &mut Commands<'_>, src: At<'_>, dst: At<'_>, n: usize) {
        c.dispatch(
            &self.copy_floats,
            &[src, dst],
            &[n as u32, 0, 0],
            [n.div_ceil(256), 1, 1],
            [256, 1, 1],
        );
    }

    /// Writes the index of the largest of `n` floats (lowest index among ties) and its bits.
    pub fn argmax(&self, c: &mut Commands<'_>, x: At<'_>, out: At<'_>, n: usize) {
        c.dispatch(
            &self.argmax,
            &[x, out],
            &[n as u32],
            [1, 1, 1],
            [ARGMAX_THREADS, 1, 1],
        );
    }
}
