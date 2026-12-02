// SPDX-License-Identifier: Apache-2.0
use std::io::{Read, Seek};

use super::attention::{AttentionShape, attend};
use super::attention_half;
use super::config::Config;
use super::ops::{Rope, rms_norm, rms_norm_heads, silu};
use super::weights::Weights;
use crate::error::{LlmError, Result};
use crate::gguf::Gguf;
use crate::kernel::{Input, Isa, Pool, QMatrix};
use crate::kv_cache::KvCache;
use crate::quant::activation::QuantizedActivation;

#[derive(Debug, Clone, Copy)]
pub struct ModelOptions {
    pub threads: usize,
    pub max_ctx: usize,
    /// `None` picks the best instruction set the CPU supports.
    pub isa: Option<Isa>,
}

impl Default for ModelOptions {
    fn default() -> Self {
        Self {
            threads: 4,
            max_ctx: 2048,
            isa: None,
        }
    }
}

/// Rotary positions of a text token: time, height and width advance together and the extra axis
/// stays zero.
pub fn text_position(position: usize) -> [u32; 4] {
    let p = position as u32;
    [p, p, p, 0]
}

pub struct Model {
    config: Config,
    weights: Weights,
    rope: Rope,
    pool: Pool,
    isa: Isa,
    cache: KvCache,
    next_position: usize,
    logits: Vec<f32>,
    layer_trace: Option<Vec<Vec<f32>>>,
    row_trace: Option<Vec<(String, Vec<f32>)>>,
    llama_attention: bool,
}

fn quantize_rows(pool: &Pool, acts: &mut [QuantizedActivation], x: &[f32], width: usize) {
    let per = acts.len().div_ceil(pool.threads() * 2).max(1);
    pool.for_each_chunk_mut(acts, per, &|chunk, piece| {
        for (i, act) in piece.iter_mut().enumerate() {
            let row = chunk * per + i;
            act.quantize(&x[row * width..(row + 1) * width]);
        }
    });
}

fn norm_rows(pool: &Pool, x: &[f32], weight: &[f32], eps: f32, out: &mut [f32]) {
    let width = weight.len();
    let per = (x.len() / width).div_ceil(pool.threads() * 2).max(1);
    pool.for_each_chunk_mut(out, per * width, &|chunk, piece| {
        let first = chunk * per * width;
        for (i, dst) in piece.chunks_exact_mut(width).enumerate() {
            let at = first + i * width;
            rms_norm(&x[at..at + width], weight, eps, dst);
        }
    });
}

fn gated(pool: &Pool, gate: &[f32], up: &[f32]) -> Vec<f32> {
    let mut out = vec![0f32; gate.len()];
    let per = gate.len().div_ceil(pool.threads() * 2).max(1);
    pool.for_each_chunk_mut(&mut out, per, &|chunk, piece| {
        let first = chunk * per;
        for (i, o) in piece.iter_mut().enumerate() {
            *o = silu(gate[first + i]) * up[first + i];
        }
    });
    out
}

fn inputs<'a>(x: &'a [f32], width: usize, acts: &'a [QuantizedActivation]) -> Vec<Input<'a>> {
    x.chunks_exact(width)
        .zip(acts)
        .map(|(x, q)| Input { x, q })
        .collect()
}

fn project_group<const N: usize>(
    matrices: [&QMatrix; N],
    x: &[f32],
    width: usize,
    acts: &[QuantizedActivation],
    pool: &Pool,
    isa: Isa,
) -> [Vec<f32>; N] {
    let rows = inputs(x, width, acts);
    let mut outs: [Vec<f32>; N] = matrices.map(|m| vec![0f32; rows.len() * m.rows]);
    let mut slices: Vec<&mut [f32]> = outs.iter_mut().map(Vec::as_mut_slice).collect();
    QMatrix::matmul_group(&matrices, &mut slices, &rows, pool, isa);
    outs
}

fn project(
    m: &QMatrix,
    x: &[f32],
    width: usize,
    acts: &[QuantizedActivation],
    pool: &Pool,
    isa: Isa,
) -> Vec<f32> {
    let rows = inputs(x, width, acts);
    let mut out = vec![0f32; rows.len() * m.rows];
    m.matmul(&rows, &mut out, pool, isa);
    out
}

impl Model {
    pub fn load<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        options: ModelOptions,
    ) -> Result<Self> {
        let config = Config::from_gguf(gguf)?;
        let weights = Weights::load(gguf, &config, source)?;
        Ok(Self::new(config, weights, options))
    }

    pub fn new(config: Config, weights: Weights, options: ModelOptions) -> Self {
        let max_ctx = options.max_ctx.min(config.max_ctx).max(1);
        Self {
            rope: Rope::new(config.head_dim, config.rope_theta),
            pool: Pool::new(options.threads),
            isa: options.isa.unwrap_or_else(Isa::detect),
            cache: KvCache::new(config.n_layers, config.n_kv_heads, config.head_dim, max_ctx),
            next_position: 0,
            logits: vec![0.0; config.vocab],
            layer_trace: None,
            row_trace: None,
            llama_attention: false,
            config,
            weights,
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn weights(&self) -> &Weights {
        &self.weights
    }

    pub fn isa(&self) -> Isa {
        self.isa
    }

    pub fn threads(&self) -> usize {
        self.pool.threads()
    }

    /// Number of cache slots in use.
    pub fn position(&self) -> usize {
        self.cache.len()
    }

    /// Rotary position the next text token will get. It runs ahead of `position` after an image,
    /// which takes as many positions as its longer side.
    pub fn next_position(&self) -> usize {
        self.next_position
    }

    pub fn context_capacity(&self) -> usize {
        self.cache.capacity()
    }

    /// Replaces the cache with one holding `max_ctx` positions (capped by the model's own limit).
    /// Everything fed so far is forgotten.
    pub fn resize_context(&mut self, max_ctx: usize) {
        let max_ctx = max_ctx.min(self.config.max_ctx).max(1);
        let c = &self.config;
        self.cache = KvCache::new(c.n_layers, c.n_kv_heads, c.head_dim, max_ctx);
        self.next_position = 0;
    }

    pub fn kv_bytes(&self) -> usize {
        self.cache.bytes()
    }

    /// Evaluates attention for small batches the way llama.cpp's CPU kernel does, in half
    /// precision, for token-for-token agreement with that runtime. Off by default on a bare
    /// `Model`; `Vlm` turns it on.
    pub fn set_llama_attention(&mut self, on: bool) {
        self.llama_attention = on && self.config.head_dim.is_multiple_of(32);
    }

    /// Records the last token's residual stream after every layer of each following `forward`.
    pub fn trace_layers(&mut self, on: bool) {
        self.layer_trace = on.then(Vec::new);
    }

    /// Records the residual stream of every row after each layer (`l_out-N`, before the deepstack
    /// addition) and after the deepstack addition (`deepstack_out-N`) of each following run.
    pub fn trace_rows(&mut self, on: bool) {
        self.row_trace = on.then(Vec::new);
    }

    pub fn take_row_trace(&mut self) -> Vec<(String, Vec<f32>)> {
        self.row_trace
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub fn take_layer_trace(&mut self) -> Vec<Vec<f32>> {
        self.layer_trace
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub fn reset(&mut self) {
        self.cache.reset();
        self.next_position = 0;
    }

    /// Feeds `tokens` after everything already in the cache and returns the logits of the last one.
    pub fn forward(&mut self, tokens: &[u32]) -> Result<&[f32]> {
        if tokens.is_empty() {
            return Err(LlmError::Shape("forward needs at least one token".into()));
        }
        let x = self.embed_tokens(tokens)?;
        let first = self.next_position;
        let positions: Vec<[u32; 4]> = (0..tokens.len())
            .map(|i| text_position(first + i))
            .collect();
        let next_position = first + tokens.len();
        self.run(x, &positions, &[], next_position, true)?;
        Ok(&self.logits)
    }

    /// Embeds `tokens` without running them, for splicing into `forward_embeddings`.
    pub fn embed_tokens(&self, tokens: &[u32]) -> Result<Vec<f32>> {
        let h = self.config.hidden;
        let mut x = vec![0f32; tokens.len() * h];
        for (token, row) in tokens.iter().zip(x.chunks_exact_mut(h)) {
            if *token as usize >= self.config.vocab {
                return Err(LlmError::Shape(format!(
                    "token {token} is outside the vocabulary"
                )));
            }
            self.weights.tok_embd.dequantize_row(*token as usize, row)?;
        }
        Ok(x)
    }

    /// Feeds precomputed input rows (`embeddings` is `rows * hidden`), each with its own four rotary
    /// positions. `deepstack[k]` is added to every row after layer `k`. The rotary position counter
    /// moves to `next_position`. Returns the logits of the last row when `want_logits` is set.
    pub fn forward_embeddings(
        &mut self,
        embeddings: &[f32],
        positions: &[[u32; 4]],
        deepstack: &[&[f32]],
        next_position: usize,
        want_logits: bool,
    ) -> Result<Option<&[f32]>> {
        let h = self.config.hidden;
        if embeddings.is_empty() || embeddings.len() != positions.len() * h {
            return Err(LlmError::Shape(
                "embeddings and positions disagree on the row count".into(),
            ));
        }
        if deepstack.len() > self.config.n_deepstack
            || deepstack.iter().any(|d| d.len() != embeddings.len())
        {
            return Err(LlmError::Shape("deepstack features do not fit".into()));
        }
        self.run(
            embeddings.to_vec(),
            positions,
            deepstack,
            next_position,
            want_logits,
        )?;
        Ok(want_logits.then_some(&self.logits[..]))
    }

    fn run(
        &mut self,
        mut x: Vec<f32>,
        positions: &[[u32; 4]],
        deepstack: &[&[f32]],
        next_position: usize,
        want_logits: bool,
    ) -> Result<()> {
        let start = self.cache.len();
        let t = positions.len();
        if start + t > self.cache.capacity() {
            return Err(LlmError::ContextFull {
                capacity: self.cache.capacity(),
            });
        }
        let c = &self.config;
        let h = c.hidden;
        let rotations: Vec<_> = positions
            .iter()
            .map(|p| {
                if c.rope_sections == [0; 4] {
                    self.rope.angles(p[0] as usize)
                } else {
                    self.rope.angles_interleaved(*p, c.rope_sections)
                }
            })
            .collect();
        let shape = AttentionShape {
            n_heads: c.n_heads,
            n_kv_heads: c.n_kv_heads,
            head_dim: c.head_dim,
        };
        let mut acts = vec![QuantizedActivation::default(); t];
        let mut normed = vec![0f32; t * h];

        for (index, layer) in self.weights.layers.iter().enumerate() {
            norm_rows(&self.pool, &x, &layer.attn_norm, c.rms_eps, &mut normed);
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("attn_norm-{index}"), normed.clone()));
            }
            quantize_rows(&self.pool, &mut acts, &normed, h);
            let (pool, isa) = (&self.pool, self.isa);
            let [mut q, mut k, v] = project_group(
                [&layer.wq, &layer.wk, &layer.wv],
                &normed,
                h,
                &acts,
                pool,
                isa,
            );
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("Qraw-{index}"), q.clone()));
            }
            for (i, (cos, sin)) in rotations.iter().enumerate() {
                let q_row = &mut q[i * c.q_width()..(i + 1) * c.q_width()];
                let k_row = &mut k[i * c.kv_width()..(i + 1) * c.kv_width()];
                rms_norm_heads(q_row, &layer.q_norm, c.rms_eps);
                rms_norm_heads(k_row, &layer.k_norm, c.rms_eps);
                self.rope.apply(q_row, cos, sin);
                self.rope.apply(k_row, cos, sin);
                self.cache.write(
                    index,
                    start + i,
                    k_row,
                    &v[i * c.kv_width()..(i + 1) * c.kv_width()],
                )?;
            }
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("Vcur-{index}"), v.clone()));
                trace.push((format!("Qcur-{index}"), q.clone()));
                trace.push((format!("Kcur-{index}"), k.clone()));
            }
            let mut attn = vec![0f32; t * c.q_width()];
            if self.llama_attention && t <= attention_half::MAX_BATCH {
                attention_half::attend_half(pool, &self.cache, index, shape, &q, start, &mut attn);
            } else if self.llama_attention {
                attention_half::attend_tiled(pool, &self.cache, index, shape, &q, start, &mut attn);
            } else {
                attend(pool, isa, &self.cache, index, shape, &q, start, &mut attn);
            }
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("kqv_out-{index}"), attn.clone()));
            }
            quantize_rows(pool, &mut acts, &attn, c.q_width());
            let projected = project(&layer.wo, &attn, c.q_width(), &acts, pool, isa);
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("attn_out-{index}"), projected.clone()));
            }
            x.iter_mut().zip(&projected).for_each(|(a, b)| *a += b);
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("ffn_inp-{index}"), x.clone()));
            }

            norm_rows(&self.pool, &x, &layer.ffn_norm, c.rms_eps, &mut normed);
            quantize_rows(pool, &mut acts, &normed, h);
            let [gate, up] =
                project_group([&layer.w_gate, &layer.w_up], &normed, h, &acts, pool, isa);
            let hidden = gated(pool, &gate, &up);
            quantize_rows(pool, &mut acts, &hidden, c.ffn);
            let down = project(&layer.w_down, &hidden, c.ffn, &acts, pool, isa);
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("ffn_norm-{index}"), normed.clone()));
                trace.push((format!("ffn_gate-{index}"), gate.clone()));
                trace.push((format!("ffn_up-{index}"), up.clone()));
                trace.push((format!("ffn_swiglu-{index}"), hidden.clone()));
                trace.push((format!("ffn_out-{index}"), down.clone()));
            }
            x.iter_mut().zip(&down).for_each(|(a, b)| *a += b);
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("l_out-{index}"), x.clone()));
            }
            if let Some(extra) = deepstack.get(index) {
                x.iter_mut().zip(*extra).for_each(|(a, b)| *a += b);
                if let Some(trace) = self.row_trace.as_mut() {
                    trace.push((format!("deepstack_out-{index}"), x.clone()));
                }
            }
            if let Some(trace) = self.layer_trace.as_mut() {
                trace.push(x[(t - 1) * h..].to_vec());
            }
        }
        self.cache.commit(start + t);
        self.next_position = next_position;
        if !want_logits {
            return Ok(());
        }

        let last = &x[(t - 1) * h..];
        let mut final_norm = vec![0f32; h];
        rms_norm(last, &self.weights.output_norm, c.rms_eps, &mut final_norm);
        let mut act = QuantizedActivation::default();
        act.quantize(&final_norm);
        let input = Input {
            x: &final_norm,
            q: &act,
        };
        self.weights
            .output_head()
            .matmul(&[input], &mut self.logits, &self.pool, self.isa);
        Ok(())
    }
}
