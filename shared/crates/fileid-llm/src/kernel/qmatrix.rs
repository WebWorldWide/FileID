// SPDX-License-Identifier: Apache-2.0
use super::packed::{self, Layout, Packed};
use super::{Input, Isa, Pool, dot_scalar, tiny_q8};
use crate::error::{LlmError, Result};
use crate::gguf::GgmlType;
use crate::quant;

#[derive(Debug, Clone)]
pub struct QMatrix {
    pub dtype: GgmlType,
    pub rows: usize,
    pub cols: usize,
    row_bytes: usize,
    store: Store,
    llama_order: bool,
}

#[derive(Debug, Clone)]
enum Store {
    Rows(Vec<u8>),
    Packed(Packed),
}

fn f16_row(row: &[u8], input: &Input) -> f32 {
    dot_scalar::dot_f16(row, input.x)
}

fn f32_row(row: &[u8], input: &Input) -> f32 {
    dot_scalar::dot_f32_row(row, input.x)
}

/// The kernels of one x86 instruction set, picked by layout.
#[cfg(target_arch = "x86_64")]
macro_rules! x86_tile {
    ($module:ident, $layout:expr, $bytes:expr, $inputs:expr, $single:expr) => {
        match $layout {
            Layout::Int8 => super::gemm_x86::$module::tile_q8_0($bytes, $inputs),
            Layout::Offset => super::gemm_x86::$module::tile_offset($bytes, $inputs),
            Layout::Q4K => super::gemm_x86::$module::tile_q4_k($bytes, $inputs),
            Layout::Q5K => super::gemm_x86::$module::tile_q5_k($bytes, $inputs),
            Layout::Q6K => super::gemm_x86::$module::tile_q6_k($bytes, $inputs, $single),
        }
    };
}

/// Four rows of one weight group against `T` inputs: `[token][row]`.
fn packed_tile<const T: usize>(
    packed: &Packed,
    group: usize,
    inputs: [&Input; T],
    isa: Isa,
    single: bool,
) -> [[f32; 4]; T] {
    let bytes = packed.group(group);
    let layout = packed.layout;
    match isa {
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => match layout {
            Layout::Int8 => super::gemm_neon::tile_q8_0(bytes, inputs),
            Layout::Offset => super::gemm_neon::tile_offset(bytes, inputs),
            Layout::Q4K => super::gemm_neon::tile_q4_k(bytes, inputs),
            Layout::Q5K => super::gemm_neon::tile_q5_k(bytes, inputs),
            Layout::Q6K => super::gemm_neon::tile_q6_k(bytes, inputs, single),
        },
        #[cfg(target_arch = "x86_64")]
        Isa::Avx2 => x86_tile!(avx2, layout, bytes, inputs, single),
        #[cfg(target_arch = "x86_64")]
        Isa::Avx512Vnni => x86_tile!(avx512_vnni, layout, bytes, inputs, single),
        #[cfg(target_arch = "x86_64")]
        Isa::AvxVnni => x86_tile!(avx_vnni, layout, bytes, inputs, single),
        Isa::Scalar => inputs
            .map(|input| std::array::from_fn(|r| packed::dot(layout, bytes, r, input, single))),
    }
}

/// Tokens whose quantised activations stay in the L1 cache while one group's weights stream by.
const TOKEN_BLOCK: usize = 32;

/// Weight rows one pool chunk handles.
fn chunk_rows(rows: usize, threads: usize) -> usize {
    rows.div_ceil(threads * 16)
        .next_multiple_of(packed::GROUP_ROWS * 4)
}

/// Write access to the output for chunks that each own a disjoint range of rows.
struct Output {
    base: *mut f32,
    rows: usize,
}

// SAFETY: chunks write only the columns `first..first + count` of every token's row, and the
// pool hands out each chunk once while the output stays borrowed.
unsafe impl Sync for Output {}

impl Output {
    /// # Safety
    /// `first + values.len()` must not exceed `rows`, no other chunk may write the same range,
    /// and the buffer must hold `(token + 1) * rows` values.
    unsafe fn write(&self, token: usize, first: usize, values: &[f32]) {
        debug_assert!(first + values.len() <= self.rows);
        // SAFETY: the caller guarantees the range is in bounds and exclusively ours.
        unsafe {
            std::ptr::copy_nonoverlapping(
                values.as_ptr(),
                self.base.add(token * self.rows + first),
                values.len(),
            );
        }
    }
}

impl QMatrix {
    pub fn new(dtype: GgmlType, rows: usize, cols: usize, data: Vec<u8>) -> Result<Self> {
        Self::build(dtype, rows, cols, data, false)
    }

    fn build(
        dtype: GgmlType,
        rows: usize,
        cols: usize,
        data: Vec<u8>,
        plain: bool,
    ) -> Result<Self> {
        if matches!(dtype, GgmlType::Other(_)) {
            return Err(LlmError::Unsupported(format!("tensor type {}", dtype.id())));
        }
        if rows == 0 || cols == 0 {
            return Err(LlmError::Shape(format!("a {rows}x{cols} matrix is empty")));
        }
        let row_bytes = dtype.row_bytes(cols)?;
        if rows.checked_mul(row_bytes).is_none() {
            return Err(LlmError::Shape(format!("{rows}x{cols} overflows")));
        }
        if dtype == GgmlType::BF16 && !cols.is_multiple_of(8) {
            return Err(LlmError::Shape(format!(
                "{cols} columns is not a supported width"
            )));
        }
        if data.len() != rows * row_bytes {
            return Err(LlmError::Shape(format!(
                "{} bytes for a {rows}x{cols} {dtype:?} matrix",
                data.len()
            )));
        }
        let store = if !plain && packed::supports(dtype) {
            Store::Packed(Packed::pack(dtype, rows, row_bytes, &data))
        } else {
            Store::Rows(data)
        };
        Ok(Self {
            dtype,
            rows,
            cols,
            row_bytes,
            store,
            llama_order: plain,
        })
    }

    /// A Q8_0 matrix kept in the file layout and multiplied with the accumulation order of
    /// llama.cpp's portable kernel instead of the packed tiles; slower, but comparable bit for
    /// bit with that runtime.
    pub fn new_plain_q8_0(rows: usize, cols: usize, data: Vec<u8>) -> Result<Self> {
        Self::build(GgmlType::Q8_0, rows, cols, data, true)
    }

    /// An F16 matrix whose products widen each weight row and follow llama.cpp's
    /// half-by-single-precision dot product ([`super::dot_f16_f32`]); its activations are not
    /// rounded to half precision.
    pub fn new_plain_f16(rows: usize, cols: usize, data: Vec<u8>) -> Result<Self> {
        Self::build(GgmlType::F16, rows, cols, data, true)
    }

    pub fn from_f32(dtype: GgmlType, rows: usize, cols: usize, values: &[f32]) -> Result<Self> {
        let mut data = Vec::new();
        for row in values.chunks_exact(cols) {
            quant::quantize_row(dtype, row, &mut data)?;
        }
        Self::new(dtype, rows, cols, data)
    }

    /// Whether products read the activation's per-256 quantisation (`QuantizedActivation::k`).
    pub fn reads_super_activation(&self) -> bool {
        Layout::of(self.dtype).is_some_and(Layout::reads_super_activation)
    }

    /// Size of the weights in the file layout.
    pub fn byte_len(&self) -> usize {
        self.rows * self.row_bytes
    }

    /// Every row in the file layout.
    #[cfg(test)]
    pub fn file_bytes(&self) -> Vec<u8> {
        (0..self.rows)
            .flat_map(|r| match &self.store {
                Store::Rows(data) => data[r * self.row_bytes..(r + 1) * self.row_bytes].to_vec(),
                Store::Packed(packed) => packed.row_bytes(r),
            })
            .collect()
    }

    pub fn dequantize_row(&self, index: usize, out: &mut [f32]) -> Result<()> {
        match &self.store {
            Store::Rows(data) => quant::dequantize_row(
                self.dtype,
                &data[index * self.row_bytes..(index + 1) * self.row_bytes],
                out,
            ),
            Store::Packed(packed) => {
                quant::dequantize_row(self.dtype, &packed.row_bytes(index), out)
            }
        }
    }

    /// Products of rows `first..first + count` with every input, written as `out[t * rows + r]`.
    fn rows_block(
        &self,
        (first, count): (usize, usize),
        inputs: &[Input],
        out: &Output,
        (isa, alone): (Isa, bool),
    ) {
        match &self.store {
            Store::Rows(data) if self.dtype == GgmlType::F32 => {
                // SAFETY: only reinterprets bytes as f32; misaligned or odd-sized data is rejected below.
                let (head, floats, tail) = unsafe { data.align_to::<f32>() };
                if head.is_empty() && tail.is_empty() {
                    self.float_rows(floats, first, count, inputs, out);
                    return;
                }
                for r in first..first + count {
                    let row = &data[r * self.row_bytes..][..self.row_bytes];
                    for (t, input) in inputs.iter().enumerate() {
                        // SAFETY: `r` belongs to this chunk's range.
                        unsafe { out.write(t, r, &[f32_row(row, input)]) };
                    }
                }
            }
            Store::Rows(data) if self.dtype == GgmlType::F16 && self.llama_order => {
                let mut widened = vec![0f32; self.cols];
                for r in first..first + count {
                    let row = &data[r * self.row_bytes..][..self.row_bytes];
                    for (w, b) in widened.iter_mut().zip(row.chunks_exact(2)) {
                        *w = quant::f16::f16_to_f32(u16::from_le_bytes([b[0], b[1]]));
                    }
                    for (t, input) in inputs.iter().enumerate() {
                        let value = super::dot_f16_f32(&widened, input.x);
                        // SAFETY: `r` belongs to this chunk's range.
                        unsafe { out.write(t, r, &[value]) };
                    }
                }
            }
            Store::Rows(data) => {
                for r in first..first + count {
                    let row = &data[r * self.row_bytes..][..self.row_bytes];
                    for (t, input) in inputs.iter().enumerate() {
                        let value = match self.dtype {
                            GgmlType::F16 => f16_row(row, input),
                            GgmlType::Q8_0 => tiny_q8::dot_row(row, input),
                            GgmlType::BF16 => super::bf16::dot(isa, row, input.x),
                            _ => f32_row(row, input),
                        };
                        // SAFETY: `r` belongs to this chunk's range.
                        unsafe { out.write(t, r, &[value]) };
                    }
                }
            }
            Store::Packed(packed) => {
                debug_assert_eq!(first % packed::GROUP_ROWS, 0);
                let single_from = if alone {
                    0
                } else {
                    inputs.len() - inputs.len() % 4
                };
                for (block, chunk) in inputs.chunks(TOKEN_BLOCK).enumerate() {
                    let token = block * TOKEN_BLOCK;
                    for local in (0..count).step_by(packed::GROUP_ROWS) {
                        let group = (first + local) / packed::GROUP_ROWS;
                        let live = (count - local).min(packed::GROUP_ROWS);
                        let at = (token, (first + local, live), single_from);
                        let mut t = 0;
                        // Eight-token tiles of the super-block layouts need more vector registers
                        // than exist and spill.
                        if matches!(packed.layout, Layout::Int8 | Layout::Offset) {
                            t = sweep::<8>(packed, group, chunk, t, at, out, isa);
                        }
                        t = sweep::<4>(packed, group, chunk, t, at, out, isa);
                        sweep::<1>(packed, group, chunk, t, at, out, isa);
                    }
                }
            }
        }
    }

    fn float_rows(
        &self,
        floats: &[f32],
        first: usize,
        count: usize,
        inputs: &[Input],
        out: &Output,
    ) {
        let cols = self.cols;
        for r in (first..first + count).step_by(4) {
            let live = (first + count - r).min(4);
            let w: [&[f32]; 4] =
                std::array::from_fn(|i| &floats[(r + i.min(live - 1)) * cols..][..cols]);
            let mut t = 0;
            while t + 4 <= inputs.len() {
                let tile = super::gemm_f32::tile::<4>(w, std::array::from_fn(|i| inputs[t + i].x));
                for (i, rows) in tile.iter().enumerate() {
                    // SAFETY: rows `r..r + live` belong to the calling chunk.
                    unsafe { out.write(t + i, r, &rows[..live]) };
                }
                t += 4;
            }
            while t < inputs.len() {
                let tile = super::gemm_f32::tile::<1>(w, [inputs[t].x]);
                // SAFETY: as above.
                unsafe { out.write(t, r, &tile[0][..live]) };
                t += 1;
            }
        }
    }

    /// `out[t * rows + r] = dot(row r, inputs[t])`.
    pub fn matmul(&self, inputs: &[Input], out: &mut [f32], pool: &Pool, isa: Isa) {
        Self::matmul_group(&[self], &mut [out], inputs, pool, isa);
    }

    /// Several products with the same inputs in one pass over the pool, so a layer's
    /// independent projections cost one synchronisation instead of one each.
    pub fn matmul_group(
        matrices: &[&QMatrix],
        outs: &mut [&mut [f32]],
        inputs: &[Input],
        pool: &Pool,
        isa: Isa,
    ) {
        Self::matmul_group_with(matrices, outs, inputs, pool, (isa, false));
    }

    /// Like `matmul_group`, but every input's products are bit for bit what a call with that
    /// input alone gives, so rows of independent sequences can share one pass over the weights.
    pub fn matmul_group_alone(
        matrices: &[&QMatrix],
        outs: &mut [&mut [f32]],
        inputs: &[Input],
        pool: &Pool,
        isa: Isa,
    ) {
        Self::matmul_group_with(matrices, outs, inputs, pool, (isa, true));
    }

    fn matmul_group_with(
        matrices: &[&QMatrix],
        outs: &mut [&mut [f32]],
        inputs: &[Input],
        pool: &Pool,
        (isa, alone): (Isa, bool),
    ) {
        assert_eq!(matrices.len(), outs.len());
        let tokens = inputs.len();
        let mut jobs = Vec::with_capacity(matrices.len());
        let mut total = 0;
        for (m, out) in matrices.iter().zip(outs.iter_mut()) {
            assert_eq!(
                out.len(),
                tokens * m.rows,
                "output buffer does not fit the product"
            );
            let per_chunk = chunk_rows(m.rows, pool.threads());
            jobs.push((
                *m,
                Output {
                    base: out.as_mut_ptr(),
                    rows: m.rows,
                },
                per_chunk,
                total,
            ));
            total += m.rows.div_ceil(per_chunk);
        }
        pool.run(total, &|chunk| {
            let (m, out, per_chunk, start) = jobs
                .iter()
                .rev()
                .find(|job| job.3 <= chunk)
                .expect("chunk index below the total");
            let first = (chunk - start) * per_chunk;
            let count = (*per_chunk).min(m.rows - first);
            m.rows_block((first, count), inputs, out, (isa, alone));
        });
    }
}

/// Runs whole tiles of `T` tokens from `start` while they fit and returns the next token index.
/// Tokens from `single_from` on (global index) are the trailing ones llama.cpp multiplies one at a
/// time; no tile straddles that boundary.
fn sweep<const T: usize>(
    packed: &Packed,
    group: usize,
    inputs: &[Input],
    start: usize,
    (token, (first_row, live), single_from): (usize, (usize, usize), usize),
    out: &Output,
    isa: Isa,
) -> usize {
    let mut t = start;
    while t + T <= inputs.len() {
        let tile = std::array::from_fn(|i| &inputs[t + i]);
        for (i, rows) in packed_tile::<T>(packed, group, tile, isa, token + t >= single_from)
            .iter()
            .enumerate()
        {
            // SAFETY: rows `first_row..first_row + live` belong to the calling chunk.
            unsafe { out.write(token + t + i, first_row, &rows[..live]) };
        }
        t += T;
    }
    t
}
