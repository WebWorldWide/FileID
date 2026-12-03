// SPDX-License-Identifier: Apache-2.0
//! Vision towers built from RMS-normalised blocks with separate query, key and value projections
//! and a gated feed-forward: Qwen2.5-VL (window attention, 2-D rotary over merge-ordered patches,
//! 2x2 merger) and Pixtral / Mistral-Small 3 (raster patches, 2-D rotary on adjacent pairs,
//! unfolding 2x2 merger, row-break tokens).

use std::io::{Read, Seek};

use super::super::attention::{HeadMajor, attend_all, attend_windows_llama};
use super::super::config::{Projector, VisionConfig};
use super::super::image::Preprocessed;
use super::super::math::{gelu_in_place, rms_norm_rows};
use super::super::patch::Kernels;
use super::{ImageEmbeddings, Loader, rotate};
use crate::error::{LlmError, Result};
use crate::gguf::{GgmlType, Gguf};
use crate::kernel::{Input, Isa, Pool, QMatrix};
use crate::quant::activation::QuantizedActivation;

struct Linear {
    w: QMatrix,
    b: Vec<f32>,
}

struct Block {
    ln1: Vec<f32>,
    qkv: Linear,
    out: Linear,
    ln2: Vec<f32>,
    gate: Linear,
    up: Linear,
    down: Linear,
}

pub(super) struct RmsTower {
    config: VisionConfig,
    patch: Kernels,
    pre_norm: Vec<f32>,
    post_norm: Vec<f32>,
    blocks: Vec<Block>,
    /// Qwen2.5: the two merger layers. Pixtral: patch merger, then the two projector layers.
    merger: Vec<Linear>,
    merge_norm: Vec<f32>,
    img_break: Vec<f32>,
    pool: Pool,
    isa: Isa,
    llama_arithmetic: bool,
}

impl<R: Read + Seek> Loader<'_, R> {
    fn linear_opt(&mut self, base: &str, rows: usize, cols: usize) -> Result<Linear> {
        let w = self.float_matrix(&format!("{base}.weight"), rows, cols)?;
        let bias = format!("{base}.bias");
        let b = if self.gguf.tensor(&bias).is_some() {
            self.floats(&bias, &[rows as u64])?
        } else {
            Vec::new()
        };
        Ok(Linear { w, b })
    }

    /// Half-precision weights are widened to single precision, which the tiled float product
    /// reads without a conversion per element, unless products follow llama.cpp's order.
    fn float_matrix(&mut self, name: &str, rows: usize, cols: usize) -> Result<QMatrix> {
        let matrix = self.matrix(name, rows, cols)?;
        if matrix.dtype != GgmlType::F16 || self.plain {
            return Ok(matrix);
        }
        let mut values = vec![0f32; rows * cols];
        for (r, row) in values.chunks_exact_mut(cols).enumerate() {
            matrix.dequantize_row(r, row)?;
        }
        QMatrix::from_f32(GgmlType::F32, rows, cols, &values)
    }

    /// Query, key and value projections stacked into one matrix so the three products share one
    /// pass; the rows are `q | k | v`.
    fn qkv(&mut self, base: &str, hidden: usize) -> Result<Linear> {
        let mut data = Vec::new();
        let mut bias = Vec::new();
        let mut dtype = None;
        for part in ["q", "k", "v"] {
            let name = format!("{base}.attn_{part}.weight");
            let (ty, bytes) = self.raw(&name, &[hidden as u64, hidden as u64])?;
            if dtype.is_some_and(|d| d != ty) {
                return Err(LlmError::Unsupported(
                    "mixed projection types in one layer".into(),
                ));
            }
            dtype = Some(ty);
            data.extend_from_slice(&bytes);
            let bias_name = format!("{base}.attn_{part}.bias");
            if self.gguf.tensor(&bias_name).is_some() {
                bias.extend(self.floats(&bias_name, &[hidden as u64])?);
            }
        }
        let dtype = dtype.unwrap_or(GgmlType::F16);
        let w = if self.plain && dtype == GgmlType::Q8_0 {
            QMatrix::new_plain_q8_0(3 * hidden, hidden, data)?
        } else if self.plain && dtype == GgmlType::F16 {
            QMatrix::new_plain_f16(3 * hidden, hidden, data)?
        } else {
            let stacked = QMatrix::new(dtype, 3 * hidden, hidden, data)?;
            if dtype == GgmlType::F16 {
                let mut values = vec![0f32; 3 * hidden * hidden];
                for (r, row) in values.chunks_exact_mut(hidden).enumerate() {
                    stacked.dequantize_row(r, row)?;
                }
                QMatrix::from_f32(GgmlType::F32, 3 * hidden, hidden, &values)?
            } else {
                stacked
            }
        };
        Ok(Linear { w, b: bias })
    }
}

impl RmsTower {
    pub(super) fn load<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        config: VisionConfig,
        threads: usize,
        isa: Option<Isa>,
        llama: bool,
    ) -> Result<Self> {
        let c = &config;
        let mut l = Loader {
            gguf,
            source,
            exact: false,
            plain: llama,
        };
        let (hidden, ps) = (c.hidden, c.patch_size);
        let kernel = [ps as u64, ps as u64, 3, hidden as u64];
        let first = l.floats("v.patch_embd.weight", &kernel)?;
        let second = if gguf.tensor("v.patch_embd.weight.1").is_some() {
            Some(l.floats("v.patch_embd.weight.1", &kernel)?)
        } else {
            None
        };
        let patch = Kernels::new(first, second, hidden, super::kernel_form(gguf, llama))?;
        let norm = |l: &mut Loader<'_, R>, name: &str| -> Result<Vec<f32>> {
            if gguf.tensor(name).is_some() {
                l.floats(name, &[hidden as u64])
            } else {
                Ok(Vec::new())
            }
        };
        let pre_norm = norm(&mut l, "v.pre_ln.weight")?;
        let post_norm = norm(&mut l, "v.post_ln.weight")?;
        let blocks = (0..c.n_layers)
            .map(|i| {
                let b = |part: &str| format!("v.blk.{i}.{part}");
                Ok(Block {
                    ln1: l.floats(&b("ln1.weight"), &[hidden as u64])?,
                    qkv: l.qkv(&format!("v.blk.{i}"), hidden)?,
                    out: l.linear_opt(&b("attn_out"), hidden, hidden)?,
                    ln2: l.floats(&b("ln2.weight"), &[hidden as u64])?,
                    gate: l.linear_opt(&b("ffn_gate"), c.ffn, hidden)?,
                    up: l.linear_opt(&b("ffn_up"), c.ffn, hidden)?,
                    down: l.linear_opt(&b("ffn_down"), hidden, c.ffn)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let merged = hidden * c.merge_size * c.merge_size;
        let (merger, merge_norm, img_break) = match c.projector {
            Projector::Qwen25 => (
                vec![
                    l.linear_opt("mm.0", merged, merged)?,
                    l.linear_opt("mm.2", c.projection_dim, merged)?,
                ],
                Vec::new(),
                Vec::new(),
            ),
            Projector::Pixtral => (
                vec![
                    l.linear_opt("mm.patch_merger", hidden, merged)?,
                    l.linear_opt("mm.1", c.projection_dim, hidden)?,
                    l.linear_opt("mm.2", c.projection_dim, c.projection_dim)?,
                ],
                l.floats("mm.input_norm.weight", &[hidden as u64])?,
                l.floats("v.token_embd.img_break", &[c.projection_dim as u64])?,
            ),
            Projector::Qwen3 => {
                return Err(LlmError::Unsupported("projector type".into()));
            }
        };
        Ok(Self {
            patch,
            pre_norm,
            post_norm,
            blocks,
            merger,
            merge_norm,
            img_break,
            pool: Pool::new(threads),
            isa: isa.unwrap_or_else(Isa::detect),
            llama_arithmetic: llama,
            config,
        })
    }

    pub(super) fn config(&self) -> &VisionConfig {
        &self.config
    }

    pub(super) fn threads(&self) -> usize {
        self.pool.threads()
    }

    fn apply(&self, lin: &Linear, x: &[f32], width: usize) -> Vec<f32> {
        let n = x.len() / width;
        let rows = lin.w.rows;
        let float_weights = matches!(lin.w.dtype, GgmlType::F16 | GgmlType::F32);
        let mut acts = vec![QuantizedActivation::default(); if float_weights { 1 } else { n }];
        if !float_weights {
            let super_form = lin.w.reads_super_activation();
            self.pool
                .for_each_chunk_mut(&mut acts, 32, &|chunk, piece| {
                    for (i, act) in piece.iter_mut().enumerate() {
                        act.quantize_for(&x[(chunk * 32 + i) * width..][..width], super_form);
                    }
                });
        }
        let inputs: Vec<Input> = x
            .chunks_exact(width)
            .enumerate()
            .map(|(i, x)| Input {
                x,
                q: &acts[if float_weights { 0 } else { i }],
            })
            .collect();
        let mut out = vec![0f32; n * rows];
        lin.w.matmul(&inputs, &mut out, &self.pool, self.isa);
        if !lin.b.is_empty() {
            self.pool
                .for_each_chunk_mut(&mut out, rows * 16, &|_, piece| {
                    for row in piece.chunks_exact_mut(rows) {
                        row.iter_mut().zip(&lin.b).for_each(|(v, b)| *v += b);
                    }
                });
        }
        out
    }

    fn norm(&self, x: &[f32], weight: &[f32]) -> Vec<f32> {
        rms_norm_rows(&self.pool, x, weight, self.config.eps)
    }

    fn feed_forward(&self, block: &Block, x: &[f32]) -> Vec<f32> {
        let hidden = self.config.hidden;
        let gate = self.apply(&block.gate, x, hidden);
        let up = self.apply(&block.up, x, hidden);
        let mut act = gate;
        self.pool
            .for_each_chunk_mut(&mut act, 8192, &|chunk, piece| {
                for (i, g) in piece.iter_mut().enumerate() {
                    *g = crate::model::silu(*g) * up[chunk * 8192 + i];
                }
            });
        self.apply(&block.down, &act, self.config.ffn)
    }

    fn mlp(&self, first: &Linear, second: &Linear, x: &[f32], width: usize) -> Vec<f32> {
        let mut hidden = self.apply(first, x, width);
        gelu_in_place(&self.pool, &mut hidden);
        self.apply(second, &hidden, first.w.rows)
    }

    /// Two-axis rotary tables for one token, `pairs = head_dim / 2` entries. Pixtral gives the
    /// first half to the row and the second to the column with the column on the odd steps of the
    /// frequency ladder; Qwen2.5 gives both halves the same ladder.
    fn rotary(&self, y: usize, x: usize) -> (Vec<f32>, Vec<f32>) {
        let pairs = self.config.head_dim / 2;
        let per_axis = pairs / 2;
        let ratio = 10_000f32.powf(-2.0 / (self.config.head_dim / 2) as f32);
        let odd = if self.config.projector == Projector::Pixtral {
            10_000f32.powf(-2.0 / self.config.head_dim as f32)
        } else {
            1.0
        };
        let (mut cos, mut sin) = (vec![0f32; pairs], vec![0f32; pairs]);
        for (axis, (position, scale)) in [(y, 1.0f32), (x, odd)].into_iter().enumerate() {
            let mut theta = position as f32;
            for j in 0..per_axis {
                let angle = scale * theta;
                cos[axis * per_axis + j] = angle.cos();
                sin[axis * per_axis + j] = angle.sin();
                theta *= ratio;
            }
        }
        (cos, sin)
    }

    pub(super) fn encode(
        &self,
        image: &Preprocessed,
        mut trace: Option<&mut Vec<(String, Vec<f32>)>>,
    ) -> Result<ImageEmbeddings> {
        let mut tap = |name: String, data: &[f32]| {
            if let Some(trace) = trace.as_deref_mut() {
                trace.push((name, data.to_vec()));
            }
        };
        let c = &self.config;
        let ps = c.patch_size;
        if !image.width.is_multiple_of(c.token_edge())
            || !image.height.is_multiple_of(c.token_edge())
            || image.width == 0
            || image.height == 0
            || image.planes.len() != 3 * image.width * image.height
        {
            return Err(LlmError::Shape(format!(
                "image {}x{} is not a whole number of merged tokens",
                image.width, image.height
            )));
        }
        let (grid_w, grid_h) = (image.width / ps, image.height / ps);
        let n = grid_w * grid_h;
        let pixtral = c.projector == Projector::Pixtral;
        // Patch coordinates in the order tokens are processed.
        let mut order = Vec::with_capacity(n);
        if pixtral {
            for y in 0..grid_h {
                for x in 0..grid_w {
                    order.push((y, x));
                }
            }
        } else {
            for by in 0..grid_h / 2 {
                for bx in 0..grid_w / 2 {
                    for dy in 0..2 {
                        for dx in 0..2 {
                            order.push((2 * by + dy, 2 * bx + dx));
                        }
                    }
                }
            }
        }
        // Qwen2.5 window attention regroups merged units so each window is contiguous.
        let (units_w, units_h) = (grid_w / 2, grid_h / 2);
        let mut windows: Vec<(usize, usize)> = Vec::new();
        if c.window_pattern == 0 {
            return self.run(image, order, windows, None, grid_w, grid_h, &mut tap);
        }
        let mut regrouped = Vec::with_capacity(n);
        let mut sources = Vec::with_capacity(units_w * units_h);
        let side = c.window_tokens;
        for y in (0..units_h).step_by(side) {
            for x in (0..units_w).step_by(side) {
                let (wh, ww) = (side.min(units_h - y), side.min(units_w - x));
                let start = regrouped.len();
                for dy in 0..wh {
                    for dx in 0..ww {
                        let unit = (y + dy) * units_w + x + dx;
                        sources.push(unit);
                        regrouped.extend_from_slice(&order[unit * 4..unit * 4 + 4]);
                    }
                }
                windows.push((start, regrouped.len()));
            }
        }
        self.unit_permutation_check(&sources, units_w * units_h)?;
        self.run(
            image,
            regrouped,
            windows,
            Some(sources),
            grid_w,
            grid_h,
            &mut tap,
        )
    }

    fn unit_permutation_check(&self, sources: &[usize], count: usize) -> Result<()> {
        let mut seen = vec![false; count];
        for s in sources {
            if *s >= count || std::mem::replace(&mut seen[*s], true) {
                return Err(LlmError::Shape(
                    "window grouping is not a permutation".into(),
                ));
            }
        }
        if sources.len() != count {
            return Err(LlmError::Shape("window grouping misses units".into()));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        image: &Preprocessed,
        order: Vec<(usize, usize)>,
        windows: Vec<(usize, usize)>,
        sources: Option<Vec<usize>>,
        grid_w: usize,
        grid_h: usize,
        tap: &mut dyn FnMut(String, &[f32]),
    ) -> Result<ImageEmbeddings> {
        let c = &self.config;
        let (ps, hidden) = (c.patch_size, c.hidden);
        let n = order.len();
        let pixtral = c.projector == Projector::Pixtral;

        let mut patches = vec![0f32; n * c.patch_pixels()];
        self.pool
            .for_each_chunk_mut(&mut patches, c.patch_pixels() * 8, &|chunk, piece| {
                for (i, dst) in piece.chunks_exact_mut(c.patch_pixels()).enumerate() {
                    let (py, px) = order[chunk * 8 + i];
                    for ch in 0..3 {
                        for ky in 0..ps {
                            let from = ch * image.width * image.height
                                + (py * ps + ky) * image.width
                                + px * ps;
                            dst[(ch * ps + ky) * ps..][..ps]
                                .copy_from_slice(&image.planes[from..from + ps]);
                        }
                    }
                }
            });
        let mut x =
            super::super::patch::embed(&self.pool, &patches, c.patch_pixels(), &self.patch, hidden);
        drop(patches);
        tap("patch_embed".into(), &x);
        if !self.pre_norm.is_empty() {
            x = self.norm(&x, &self.pre_norm);
        }
        tap("pre_ln".into(), &x);

        let tables: Vec<(Vec<f32>, Vec<f32>)> =
            order.iter().map(|(y, xx)| self.rotary(*y, *xx)).collect();
        let scale = 1.0 / (c.head_dim as f32).sqrt();
        let width = hidden;
        for (index, block) in self.blocks.iter().enumerate() {
            let normed = self.norm(&x, &block.ln1);
            tap(format!("ln1-{index}"), &normed);
            let qkv = self.apply(&block.qkv, &normed, hidden);
            drop(normed);
            let global = c.window_pattern == 0 || (index + 1) % c.window_pattern == 0;
            let (mut all_q, mut all_k, mut all_v) = (
                Vec::with_capacity(n * width),
                Vec::with_capacity(n * width),
                Vec::with_capacity(n * width),
            );
            for t in 0..n {
                let row = &qkv[t * 3 * width..(t + 1) * 3 * width];
                let (mut q, mut k) = (row[..width].to_vec(), row[width..2 * width].to_vec());
                let (cos, sin) = &tables[t];
                if pixtral {
                    rotate_adjacent_halves(&mut q, cos, sin, c.head_dim);
                    rotate_adjacent_halves(&mut k, cos, sin, c.head_dim);
                } else {
                    rotate(&mut q, cos, sin, c.head_dim);
                    rotate(&mut k, cos, sin, c.head_dim);
                }
                all_q.extend_from_slice(&q);
                all_k.extend_from_slice(&k);
                all_v.extend_from_slice(&row[2 * width..]);
            }
            drop(qkv);
            tap(format!("Qcur_rope-{index}"), &all_q);
            tap(format!("Kcur_rope-{index}"), &all_k);
            let spans: Vec<(usize, usize)> = if global || windows.is_empty() {
                vec![(0, n)]
            } else {
                windows.clone()
            };
            let attended = if self.llama_arithmetic {
                attend_windows_llama(
                    &self.pool, c.n_heads, c.head_dim, &all_q, &all_k, &all_v, scale, &spans,
                )
            } else {
                let mut attended = Vec::with_capacity(n * width);
                for (start, end) in spans {
                    let (q, k, v) = (
                        &all_q[start * width..end * width],
                        &all_k[start * width..end * width],
                        &all_v[start * width..end * width],
                    );
                    let mut heads = HeadMajor::new(end - start, c.n_heads, c.head_dim);
                    for t in 0..end - start {
                        heads.set_token(
                            t,
                            &q[t * width..(t + 1) * width],
                            &k[t * width..(t + 1) * width],
                            &v[t * width..(t + 1) * width],
                        );
                    }
                    attended.extend(attend_all(&self.pool, &heads, scale));
                }
                attended
            };
            drop((all_q, all_k, all_v));
            let projected = self.apply(&block.out, &attended, hidden);
            tap(format!("attn_out-{index}"), &projected);
            x.iter_mut().zip(&projected).for_each(|(a, b)| *a += b);
            tap(format!("ffn_inp-{index}"), &x);
            let normed = self.norm(&x, &block.ln2);
            let down = self.feed_forward(block, &normed);
            tap(format!("ffn_out-{index}"), &down);
            x.iter_mut().zip(&down).for_each(|(a, b)| *a += b);
            tap(format!("layer_out-{index}"), &x);
        }
        if !self.post_norm.is_empty() {
            x = self.norm(&x, &self.post_norm);
        }

        let (units_w, units_h) = (grid_w / 2, grid_h / 2);
        if !pixtral {
            let merged = hidden * 4;
            let mut main = self.mlp(&self.merger[0], &self.merger[1], &x, merged);
            if let Some(sources) = sources {
                let w = c.projection_dim;
                let mut restored = vec![0f32; main.len()];
                for (dst_position, source_unit) in sources.iter().enumerate() {
                    restored[source_unit * w..(source_unit + 1) * w]
                        .copy_from_slice(&main[dst_position * w..(dst_position + 1) * w]);
                }
                main = restored;
            }
            return Ok(ImageEmbeddings {
                grid_w: units_w,
                grid_h: units_h,
                width: c.projection_dim,
                main,
                deepstack: Vec::new(),
            });
        }

        let normed = self.norm(&x, &self.merge_norm);
        let mut unfolded = vec![0f32; units_w * units_h * 4 * hidden];
        for uy in 0..units_h {
            for ux in 0..units_w {
                let dst = &mut unfolded[(uy * units_w + ux) * 4 * hidden..][..4 * hidden];
                for ch in 0..hidden {
                    for ky in 0..2 {
                        for kx in 0..2 {
                            let patch = (2 * uy + ky) * grid_w + 2 * ux + kx;
                            dst[ch * 4 + ky * 2 + kx] = normed[patch * hidden + ch];
                        }
                    }
                }
            }
        }
        let merged = self.apply(&self.merger[0], &unfolded, 4 * hidden);
        let projected = self.mlp(&self.merger[1], &self.merger[2], &merged, hidden);
        let w = c.projection_dim;
        let mut main = Vec::with_capacity((units_w * units_h + units_h) * w);
        for row in 0..units_h {
            main.extend_from_slice(&projected[row * units_w * w..(row + 1) * units_w * w]);
            if row + 1 < units_h {
                main.extend_from_slice(&self.img_break);
            }
        }
        Ok(ImageEmbeddings {
            grid_w: units_w,
            grid_h: units_h,
            width: w,
            main,
            deepstack: Vec::new(),
        })
    }
}

/// Rotates every head in two halves: adjacent elements `2j`, `2j + 1` of the first half use
/// the first `pairs / 2` table entries, those of the second half the rest.
fn rotate_adjacent_halves(x: &mut [f32], cos: &[f32], sin: &[f32], head_dim: usize) {
    for head in x.chunks_exact_mut(head_dim) {
        for (j, pair) in head.chunks_exact_mut(2).enumerate() {
            let (x0, x1) = (pair[0], pair[1]);
            pair[0] = x0.mul_add(cos[j], -(x1 * sin[j]));
            pair[1] = x0.mul_add(sin[j], x1 * cos[j]);
        }
    }
}
