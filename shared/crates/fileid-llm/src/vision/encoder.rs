// SPDX-License-Identifier: Apache-2.0
//! The Qwen3-VL vision tower: patch embedding, learned positions, bidirectional transformer blocks
//! with 2-D rotary positions, deepstack taps, and the 2x2 token merger.

use std::io::{Read, Seek};

mod gpu;
mod rms;

use super::attention::{HeadMajor, attend_all, attend_all_llama};
use super::config::{Projector, VisionConfig};
use super::image::Preprocessed;
use super::math::{gelu_in_place, layer_norm_rows, layer_norm_rows_llama};
use super::posembed::resample;
use crate::error::{LlmError, Result};
use crate::gguf::{GgmlType, Gguf};
use crate::kernel::{Input, Isa, Pool, QMatrix};
use crate::quant::{self, activation::QuantizedActivation};

struct Linear {
    w: QMatrix,
    b: Vec<f32>,
}

struct Norm {
    w: Vec<f32>,
    b: Vec<f32>,
}

struct Block {
    ln1: Norm,
    qkv: Linear,
    out: Linear,
    ln2: Norm,
    up: Linear,
    down: Linear,
}

struct Branch {
    norm: Norm,
    fc1: Linear,
    fc2: Linear,
}

struct Qwen3Tower {
    config: VisionConfig,
    patch: QMatrix,
    patch_pair: super::patch::Kernels,
    patch_bias: Vec<f32>,
    positions: Vec<f32>,
    position_side: usize,
    pre_norm: Option<Norm>,
    blocks: Vec<Block>,
    post_norm: Norm,
    merger: (Linear, Linear),
    deepstack: Vec<Branch>,
    pool: Pool,
    isa: Isa,
    llama_arithmetic: bool,
}

/// Image features ready for the language model.
#[derive(Debug, Clone)]
pub struct ImageEmbeddings {
    /// Merged-token grid: `grid_w` columns by `grid_h` rows, row-major.
    pub grid_w: usize,
    pub grid_h: usize,
    pub width: usize,
    /// `tokens * width` floats.
    pub main: Vec<f32>,
    /// One `tokens * width` buffer per deepstack branch, added after language-model layers 0, 1, ...
    pub deepstack: Vec<Vec<f32>>,
}

impl ImageEmbeddings {
    pub fn tokens(&self) -> usize {
        self.main.len().checked_div(self.width).unwrap_or(0)
    }

    /// The layout llama.cpp hands to the language model: per token, the main vector then each
    /// deepstack vector.
    pub fn interleaved(&self) -> Vec<f32> {
        let w = self.width;
        let mut out = Vec::with_capacity(self.tokens() * w * (1 + self.deepstack.len()));
        for t in 0..self.tokens() {
            out.extend_from_slice(&self.main[t * w..(t + 1) * w]);
            for branch in &self.deepstack {
                out.extend_from_slice(&branch[t * w..(t + 1) * w]);
            }
        }
        out
    }
}

/// A vision tower of any supported projector type.
pub struct VisionEncoder(Tower);

enum Tower {
    Qwen3(Box<Qwen3Tower>),
    Rms(Box<rms::RmsTower>),
    Gpu(Box<gpu::GpuTower>),
}

impl VisionEncoder {
    pub fn load<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        threads: usize,
        isa: Option<Isa>,
    ) -> Result<Self> {
        Self::load_with(gguf, source, threads, isa, false)
    }

    /// `exact` expands every weight to f32 so activations are not rounded to int8; slow and large,
    /// meant for measuring how much of a difference to another runtime is quantisation noise.
    /// Only the Qwen3-VL tower supports it.
    pub fn load_with<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        threads: usize,
        isa: Option<Isa>,
        exact: bool,
    ) -> Result<Self> {
        Self::load_any(gguf, source, threads, isa, exact, false)
    }

    /// Loads for number-for-number comparison with llama.cpp's CPU kernels: Q8_0 products
    /// accumulate in its portable order and normalisation, attention, the patch embedding and
    /// the position resize follow its rounding. Much slower and larger than `load`.
    pub fn load_llama_compatible<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        threads: usize,
        isa: Option<Isa>,
    ) -> Result<Self> {
        Self::load_any(gguf, source, threads, isa, false, true)
    }

    fn load_any<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        threads: usize,
        isa: Option<Isa>,
        exact: bool,
        llama: bool,
    ) -> Result<Self> {
        let config = VisionConfig::from_gguf(gguf)?;
        Ok(Self(match config.projector {
            Projector::Qwen3 => Tower::Qwen3(Box::new(Qwen3Tower::load_inner(
                gguf, source, threads, isa, exact, llama,
            )?)),
            _ if exact => {
                return Err(LlmError::Unsupported(
                    "exact mode for this projector".into(),
                ));
            }
            _ => Tower::Rms(Box::new(rms::RmsTower::load(
                gguf, source, config, threads, isa, llama,
            )?)),
        }))
    }

    /// Loads the tower onto the Vulkan device behind `context`; every projector type runs there.
    /// The host keeps only the position grid and does the patch layout.
    pub fn load_vulkan<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        context: std::sync::Arc<crate::vulkan::Context>,
        threads: usize,
    ) -> Result<Self> {
        let config = VisionConfig::from_gguf(gguf)?;
        Ok(Self(Tower::Gpu(Box::new(gpu::GpuTower::load(
            gguf, source, config, context, threads,
        )?))))
    }

    pub fn config(&self) -> &VisionConfig {
        match &self.0 {
            Tower::Qwen3(t) => t.config(),
            Tower::Rms(t) => t.config(),
            Tower::Gpu(t) => t.config(),
        }
    }

    pub fn threads(&self) -> usize {
        match &self.0 {
            Tower::Qwen3(t) => t.threads(),
            Tower::Rms(t) => t.threads(),
            Tower::Gpu(t) => t.threads(),
        }
    }

    /// The Vulkan device the tower runs on, if it is not on the CPU.
    pub fn vulkan_device(&self) -> Option<&crate::vulkan::DeviceInfo> {
        match &self.0 {
            Tower::Gpu(t) => Some(t.device()),
            _ => None,
        }
    }

    pub fn encode(&self, image: &Preprocessed) -> Result<ImageEmbeddings> {
        self.encode_traced(image, None)
    }

    /// Like `encode`, and with a trace also records named intermediate tensors (on the CPU
    /// towers only).
    pub fn encode_traced(
        &self,
        image: &Preprocessed,
        trace: Option<&mut Vec<(String, Vec<f32>)>>,
    ) -> Result<ImageEmbeddings> {
        match &self.0 {
            Tower::Qwen3(t) => t.encode_traced(image, trace),
            Tower::Rms(t) => t.encode(image, trace),
            Tower::Gpu(t) => t.encode(image),
        }
    }
}

/// How llama.cpp's convolution reads this file's patch kernel; `Single` when not following it.
fn kernel_form(gguf: &Gguf, llama: bool) -> super::patch::KernelForm {
    use super::patch::KernelForm;
    match gguf.tensor("v.patch_embd.weight").map(|t| t.dtype) {
        _ if !llama => KernelForm::Single,
        Some(GgmlType::F16) => KernelForm::Half,
        Some(GgmlType::BF16) => KernelForm::Single,
        _ => KernelForm::HalfPixels,
    }
}

struct Loader<'a, R> {
    gguf: &'a Gguf,
    source: &'a mut R,
    exact: bool,
    plain: bool,
}

impl<R: Read + Seek> Loader<'_, R> {
    fn raw(&mut self, name: &str, dims: &[u64]) -> Result<(GgmlType, Vec<u8>)> {
        let info = self
            .gguf
            .tensor(name)
            .ok_or_else(|| LlmError::Missing(name.to_string()))?;
        if info.dims != dims {
            return Err(LlmError::Shape(format!(
                "{name} is {:?}, expected {dims:?}",
                info.dims
            )));
        }
        Ok((info.dtype, self.gguf.read_tensor(self.source, info)?))
    }

    fn floats(&mut self, name: &str, dims: &[u64]) -> Result<Vec<f32>> {
        let (dtype, data) = self.raw(name, dims)?;
        let count: u64 = dims.iter().product();
        let mut out = vec![0f32; count as usize];
        quant::dequantize_row(dtype, &data, &mut out)?;
        Ok(out)
    }

    fn matrix(&mut self, name: &str, rows: usize, cols: usize) -> Result<QMatrix> {
        let (dtype, data) = self.raw(name, &[cols as u64, rows as u64])?;
        if !cols.is_multiple_of(32) && !matches!(dtype, GgmlType::F16 | GgmlType::F32) {
            return Err(LlmError::Shape(format!("{name} has {cols} columns")));
        }
        if self.plain && dtype == GgmlType::Q8_0 {
            return QMatrix::new_plain_q8_0(rows, cols, data);
        }
        if self.plain && dtype == GgmlType::F16 {
            return QMatrix::new_plain_f16(rows, cols, data);
        }
        let matrix = QMatrix::new(dtype, rows, cols, data)?;
        if !self.exact {
            return Ok(matrix);
        }
        let mut values = vec![0f32; rows * cols];
        for (r, row) in values.chunks_exact_mut(cols).enumerate() {
            matrix.dequantize_row(r, row)?;
        }
        QMatrix::from_f32(GgmlType::F32, rows, cols, &values)
    }

    fn linear(&mut self, base: &str, rows: usize, cols: usize) -> Result<Linear> {
        Ok(Linear {
            w: self.matrix(&format!("{base}.weight"), rows, cols)?,
            b: self.floats(&format!("{base}.bias"), &[rows as u64])?,
        })
    }

    fn norm(&mut self, base: &str, width: usize) -> Result<Norm> {
        Ok(Norm {
            w: self.floats(&format!("{base}.weight"), &[width as u64])?,
            b: self.floats(&format!("{base}.bias"), &[width as u64])?,
        })
    }
}

impl Qwen3Tower {
    fn load_inner<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        threads: usize,
        isa: Option<Isa>,
        exact: bool,
        llama: bool,
    ) -> Result<Self> {
        let config = VisionConfig::from_gguf(gguf)?;
        let c = &config;
        let mut l = Loader {
            gguf,
            source,
            exact,
            plain: llama,
        };
        let (hidden, ps) = (c.hidden, c.patch_size);

        let kernel = [ps as u64, ps as u64, 3, hidden as u64];
        let first = l.floats("v.patch_embd.weight", &kernel)?;
        let second = l.floats("v.patch_embd.weight.1", &kernel)?;
        let summed: Vec<f32> = first.iter().zip(&second).map(|(a, b)| a + b).collect();
        let patch = QMatrix::from_f32(GgmlType::F32, hidden, c.patch_pixels(), &summed)?;
        let patch_pair =
            super::patch::Kernels::new(first, Some(second), hidden, kernel_form(gguf, llama))?;
        let patch_bias = l.floats("v.patch_embd.bias", &[hidden as u64])?;

        let side = c.image_size / ps;
        let positions = l.floats(
            "v.position_embd.weight",
            &[hidden as u64, (side * side) as u64],
        )?;

        let pre_norm = if gguf.tensor("v.pre_ln.weight").is_some() {
            Some(l.norm("v.pre_ln", hidden)?)
        } else {
            None
        };
        let blocks = (0..c.n_layers)
            .map(|i| {
                let b = |part: &str| format!("v.blk.{i}.{part}");
                Ok(Block {
                    ln1: l.norm(&b("ln1"), hidden)?,
                    qkv: l.linear(&b("attn_qkv"), 3 * hidden, hidden)?,
                    out: l.linear(&b("attn_out"), hidden, hidden)?,
                    ln2: l.norm(&b("ln2"), hidden)?,
                    up: l.linear(&b("ffn_up"), c.ffn, hidden)?,
                    down: l.linear(&b("ffn_down"), hidden, c.ffn)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let merged = hidden * c.merge_size * c.merge_size;
        let post_norm = l.norm("v.post_ln", hidden)?;
        let merger = (
            l.linear("mm.0", merged, merged)?,
            l.linear("mm.2", c.projection_dim, merged)?,
        );
        let deepstack = c
            .deepstack_layers
            .iter()
            .map(|layer| {
                let base = format!("v.deepstack.{layer}");
                Ok(Branch {
                    norm: l.norm(&format!("{base}.norm"), merged)?,
                    fc1: l.linear(&format!("{base}.fc1"), merged, merged)?,
                    fc2: l.linear(&format!("{base}.fc2"), c.projection_dim, merged)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            patch,
            patch_pair,
            patch_bias,
            positions,
            position_side: side,
            pre_norm,
            blocks,
            post_norm,
            merger,
            deepstack,
            pool: Pool::new(threads),
            isa: isa.unwrap_or_else(Isa::detect),
            llama_arithmetic: llama,
            config,
        })
    }

    pub fn config(&self) -> &VisionConfig {
        &self.config
    }

    pub fn threads(&self) -> usize {
        self.pool.threads()
    }

    fn apply(&self, lin: &Linear, x: &[f32], width: usize) -> Vec<f32> {
        let n = x.len() / width;
        let mut acts = vec![QuantizedActivation::default(); n];
        let super_form = lin.w.reads_super_activation();
        self.pool
            .for_each_chunk_mut(&mut acts, 32, &|chunk, piece| {
                for (i, act) in piece.iter_mut().enumerate() {
                    act.quantize_for(&x[(chunk * 32 + i) * width..][..width], super_form);
                }
            });
        let inputs: Vec<Input> = x
            .chunks_exact(width)
            .zip(&acts)
            .map(|(x, q)| Input { x, q })
            .collect();
        let rows = lin.w.rows;
        let mut out = vec![0f32; n * rows];
        lin.w.matmul(&inputs, &mut out, &self.pool, self.isa);
        self.pool
            .for_each_chunk_mut(&mut out, rows * 16, &|_, piece| {
                for row in piece.chunks_exact_mut(rows) {
                    row.iter_mut().zip(&lin.b).for_each(|(v, b)| *v += b);
                }
            });
        out
    }

    fn norm(&self, n: &Norm, x: &[f32], width: usize) -> Vec<f32> {
        if self.llama_arithmetic {
            layer_norm_rows_llama(&self.pool, x, width, &n.w, &n.b, self.config.eps)
        } else {
            layer_norm_rows(&self.pool, x, width, &n.w, &n.b, self.config.eps)
        }
    }

    fn mlp(&self, up: &Linear, down: &Linear, x: &[f32], width: usize) -> Vec<f32> {
        let mut hidden = self.apply(up, x, width);
        gelu_in_place(&self.pool, &mut hidden);
        self.apply(down, &hidden, up.w.rows)
    }

    /// Like `encode`, and with a trace also records the named intermediate tensors (llama.cpp's
    /// graph names: `patch_bias`, `inp_pos_emb`, then `ln1-N`, `Qcur_rope-N`, `Kcur_rope-N`,
    /// `attn_out-N`, `ffn_inp-N`, `ffn_out-N`, `layer_out-N`), each `tokens * width` floats in
    /// merge order.
    pub fn encode_traced(
        &self,
        image: &Preprocessed,
        mut trace: Option<&mut Vec<(String, Vec<f32>)>>,
    ) -> Result<ImageEmbeddings> {
        let tracing = trace.is_some();
        let mut tap = |name: String, data: &[f32]| {
            if let Some(trace) = trace.as_deref_mut() {
                trace.push((name, data.to_vec()));
            }
        };
        let c = &self.config;
        let (ps, hidden) = (c.patch_size, c.hidden);
        check_image(c, image)?;
        let (grid_w, grid_h) = (image.width / ps, image.height / ps);
        let n = grid_w * grid_h;
        let order = token_order(grid_w, grid_h);
        let patches = gather_patches(&self.pool, image, &order, ps);
        let mut x = match self.llama_arithmetic {
            true => {
                let mut x = super::patch::embed(
                    &self.pool,
                    &patches,
                    c.patch_pixels(),
                    &self.patch_pair,
                    hidden,
                );
                x.chunks_exact_mut(hidden).for_each(|row| {
                    row.iter_mut()
                        .zip(&self.patch_bias)
                        .for_each(|(v, b)| *v += b)
                });
                x
            }
            false => self.apply(
                &Linear {
                    w: self.patch.clone(),
                    b: self.patch_bias.clone(),
                },
                &patches,
                c.patch_pixels(),
            ),
        };
        drop(patches);
        tap("patch_bias".into(), &x);

        let table = resample(&self.positions, self.position_side, hidden, grid_w, grid_h);
        for (t, (py, px)) in order.iter().enumerate() {
            let pos = &table[(py * grid_w + px) * hidden..][..hidden];
            x[t * hidden..(t + 1) * hidden]
                .iter_mut()
                .zip(pos)
                .for_each(|(a, b)| *a += b);
        }
        tap("inp_pos_emb".into(), &x);
        if let Some(norm) = &self.pre_norm {
            x = self.norm(norm, &x, hidden);
        }

        let (cos, sin) = rotary_tables(c, &order);
        let mut taps = Vec::new();
        let (mut qs, mut ks, mut raw_q) = (Vec::new(), Vec::new(), Vec::new());
        let merged = hidden * 4;
        for (index, block) in self.blocks.iter().enumerate() {
            let normed = self.norm(&block.ln1, &x, hidden);
            tap(format!("ln1-{index}"), &normed);
            let qkv = self.apply(&block.qkv, &normed, hidden);
            drop(normed);
            let mut heads = HeadMajor::new(n, c.n_heads, c.head_dim);
            let (mut all_q, mut all_k, mut all_v) = (Vec::new(), Vec::new(), Vec::new());
            for t in 0..n {
                let row = &qkv[t * 3 * hidden..(t + 1) * 3 * hidden];
                let (mut q, mut k) = (row[..hidden].to_vec(), row[hidden..2 * hidden].to_vec());
                if tracing {
                    raw_q.extend_from_slice(&q);
                }
                rotate(
                    &mut q,
                    &cos[t * c.head_dim / 2..],
                    &sin[t * c.head_dim / 2..],
                    c.head_dim,
                );
                rotate(
                    &mut k,
                    &cos[t * c.head_dim / 2..],
                    &sin[t * c.head_dim / 2..],
                    c.head_dim,
                );
                if self.llama_arithmetic {
                    all_q.extend_from_slice(&q);
                    all_k.extend_from_slice(&k);
                    all_v.extend_from_slice(&row[2 * hidden..]);
                } else {
                    heads.set_token(t, &q, &k, &row[2 * hidden..]);
                }
                if tracing {
                    qs.extend_from_slice(&q);
                    ks.extend_from_slice(&k);
                }
            }
            tap(format!("Qraw-{index}"), &raw_q);
            raw_q.clear();
            tap(format!("Qcur_rope-{index}"), &qs);
            tap(format!("Kcur_rope-{index}"), &ks);
            qs.clear();
            ks.clear();
            drop(qkv);
            let scale = 1.0 / (c.head_dim as f32).sqrt();
            let attended = if self.llama_arithmetic {
                attend_all_llama(
                    &self.pool, c.n_heads, c.head_dim, &all_q, &all_k, &all_v, scale,
                )
            } else {
                attend_all(&self.pool, &heads, scale)
            };
            drop(heads);
            let projected = self.apply(&block.out, &attended, hidden);
            tap(format!("attn_out-{index}"), &projected);
            x.iter_mut().zip(&projected).for_each(|(a, b)| *a += b);
            tap(format!("ffn_inp-{index}"), &x);
            let normed = self.norm(&block.ln2, &x, hidden);
            let mut act = self.apply(&block.up, &normed, hidden);
            tap(format!("ffn_up_b-{index}"), &act);
            gelu_in_place(&self.pool, &mut act);
            tap(format!("ffn_gelu-{index}"), &act);
            let down = self.apply(&block.down, &act, block.up.w.rows);
            tap(format!("ffn_out-{index}"), &down);
            x.iter_mut().zip(&down).for_each(|(a, b)| *a += b);
            tap(format!("layer_out-{index}"), &x);
            if let Some(branch) = c
                .deepstack_layers
                .iter()
                .position(|layer| *layer == index)
                .map(|i| &self.deepstack[i])
            {
                let normed = self.norm(&branch.norm, &x, merged);
                taps.push(self.mlp(&branch.fc1, &branch.fc2, &normed, merged));
            }
        }
        let normed = self.norm(&self.post_norm, &x, hidden);
        let main = self.mlp(&self.merger.0, &self.merger.1, &normed, merged);
        Ok(ImageEmbeddings {
            grid_w: grid_w / 2,
            grid_h: grid_h / 2,
            width: c.projection_dim,
            main,
            deepstack: taps,
        })
    }
}

/// Merge-order patch coordinates: 2x2 blocks in raster order, each block row by row.
fn token_order(grid_w: usize, grid_h: usize) -> Vec<(usize, usize)> {
    let mut order = Vec::with_capacity(grid_w * grid_h);
    for by in 0..grid_h / 2 {
        for bx in 0..grid_w / 2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    order.push((2 * by + dy, 2 * bx + dx));
                }
            }
        }
    }
    order
}

/// Cosine and sine per token and rotary pair. The first half of each head's pairs follow the
/// patch row, the second half the patch column; both use the same frequency ladder.
fn rotary_tables(config: &VisionConfig, order: &[(usize, usize)]) -> (Vec<f32>, Vec<f32>) {
    let pairs = config.head_dim / 2;
    let per_axis = pairs / 2;
    let step = 10_000f32.powf(-2.0 / (config.head_dim / 2) as f32);
    let mut cos = vec![0f32; order.len() * pairs];
    let mut sin = vec![0f32; order.len() * pairs];
    for (t, (y, x)) in order.iter().enumerate() {
        for (axis, position) in [*y, *x].into_iter().enumerate() {
            let mut theta = position as f32;
            for j in 0..per_axis {
                let at = t * pairs + axis * per_axis + j;
                cos[at] = theta.cos();
                sin[at] = theta.sin();
                theta *= step;
            }
        }
    }
    (cos, sin)
}

/// Whether `image` is a whole number of merged tokens of this tower.
fn check_image(config: &VisionConfig, image: &Preprocessed) -> Result<()> {
    if !image.width.is_multiple_of(config.token_edge())
        || !image.height.is_multiple_of(config.token_edge())
        || image.width == 0
        || image.height == 0
        || image.planes.len() != 3 * image.width * image.height
    {
        return Err(LlmError::Shape(format!(
            "image {}x{} is not a whole number of merged tokens",
            image.width, image.height
        )));
    }
    Ok(())
}

/// Copies the patches at `order` (patch row, patch column) out of the image planes, one
/// `3 * patch * patch` row each, channel by channel and line by line.
fn gather_patches(
    pool: &Pool,
    image: &Preprocessed,
    order: &[(usize, usize)],
    ps: usize,
) -> Vec<f32> {
    let pixels = 3 * ps * ps;
    let mut patches = vec![0f32; order.len() * pixels];
    pool.for_each_chunk_mut(&mut patches, pixels * 8, &|chunk, piece| {
        for (i, dst) in piece.chunks_exact_mut(pixels).enumerate() {
            let (py, px) = order[chunk * 8 + i];
            for ch in 0..3 {
                for ky in 0..ps {
                    let from =
                        ch * image.width * image.height + (py * ps + ky) * image.width + px * ps;
                    dst[(ch * ps + ky) * ps..][..ps]
                        .copy_from_slice(&image.planes[from..from + ps]);
                }
            }
        }
    });
    patches
}

/// Rotates every head of `x` in place: element `i` pairs with `i + head_dim / 2`.
fn rotate(x: &mut [f32], cos: &[f32], sin: &[f32], head_dim: usize) {
    let half = head_dim / 2;
    for head in x.chunks_exact_mut(head_dim) {
        let (a, b) = head.split_at_mut(half);
        for i in 0..half {
            let (x0, x1) = (a[i], b[i]);
            a[i] = x0.mul_add(cos[i], -(x1 * sin[i]));
            b[i] = x0.mul_add(sin[i], x1 * cos[i]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_follow_two_by_two_blocks_in_raster_order() {
        let order = token_order(4, 2);
        assert_eq!(
            order,
            [
                (0, 0),
                (0, 1),
                (1, 0),
                (1, 1),
                (0, 2),
                (0, 3),
                (1, 2),
                (1, 3)
            ]
        );
    }

    #[test]
    fn rotation_preserves_length_and_pairs_with_the_far_half() {
        let mut x = [1.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let cos = [0.0f32; 4];
        let sin = [1.0f32; 4];
        rotate(&mut x, &cos, &sin, 8);
        assert_eq!(x, [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    }
}
