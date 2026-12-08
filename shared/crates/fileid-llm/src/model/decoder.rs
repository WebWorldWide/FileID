// SPDX-License-Identifier: Apache-2.0
use std::io::{Read, Seek};

use super::attention::{AttentionShape, attend, attend_sequences};
use super::attention_half;
use super::config::{Arch, Config, RopeMode};
use super::gpu::Backend;
use super::ops::{Rope, rms_norm, rms_norm_heads, silu};
use super::weights::Weights;
use crate::error::{LlmError, Result};
use crate::gguf::{GgmlType, Gguf};
use crate::kernel::{Input, Isa, Pool, QMatrix};
use crate::kv_cache::KvCache;
use crate::quant;
use crate::quant::activation::QuantizedActivation;
use crate::vision::math::{gelu_table, gelu_with};
use crate::vulkan::{Context, GpuModel};

#[path = "batch.rs"]
mod batch;
#[path = "prefix.rs"]
mod prefix;

pub use batch::Sequence;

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
    rope_local: Rope,
    pool: Pool,
    isa: Isa,
    cache: KvCache,
    next_position: usize,
    logits: Vec<f32>,
    layer_trace: Option<Vec<Vec<f32>>>,
    row_trace: Option<Vec<(String, Vec<f32>)>>,
    llama_attention: bool,
    super_form: bool,
    scratch: Scratch,
    gpu: Option<Gpu>,
    prefix: prefix::PrefixCache,
}

/// The language model running on a GPU instead of the CPU kernels. Token embeddings are looked
/// up on the host: from `embedding`, or from the device's own copy when it shares memory.
struct Gpu {
    model: Backend,
    embedding: Option<Embedding>,
    failed: Option<LlmError>,
}

struct Embedding {
    dtype: GgmlType,
    row_bytes: usize,
    data: Vec<u8>,
}

/// Buffers reused by every layer and every call, so a long prompt does not fault in fresh pages
/// for each projection.
#[derive(Default)]
struct Scratch {
    acts: Vec<QuantizedActivation>,
    normed: Vec<f32>,
    q: Vec<f32>,
    k: Vec<f32>,
    v: Vec<f32>,
    attn: Vec<f32>,
    projected: Vec<f32>,
    gate: Vec<f32>,
    up: Vec<f32>,
    hidden: Vec<f32>,
    down: Vec<f32>,
}

fn rows_per_chunk(pool: &Pool, rows: usize) -> usize {
    rows.div_ceil(pool.threads() * 2).max(1)
}

fn quantize_rows(
    pool: &Pool,
    acts: &mut [QuantizedActivation],
    x: &[f32],
    width: usize,
    super_form: bool,
) {
    let per = rows_per_chunk(pool, acts.len());
    pool.for_each_chunk_mut(acts, per, &|chunk, piece| {
        for (i, act) in piece.iter_mut().enumerate() {
            let row = chunk * per + i;
            act.quantize_for(&x[row * width..(row + 1) * width], super_form);
        }
    });
}

/// Normalises every row of `x` into `normed` and quantises the result in the same pass.
fn norm_quantize_rows(
    pool: &Pool,
    x: &[f32],
    weight: &[f32],
    eps: f32,
    normed: &mut [f32],
    acts: &mut [QuantizedActivation],
    super_form: bool,
) {
    let width = weight.len();
    let per = rows_per_chunk(pool, acts.len());
    pool.for_each_chunk_pair_mut(normed, per * width, acts, per, &|chunk, out, acts| {
        let first = chunk * per;
        for (i, (dst, act)) in out.chunks_exact_mut(width).zip(acts).enumerate() {
            let at = (first + i) * width;
            rms_norm(&x[at..at + width], weight, eps, dst);
            act.quantize_for(dst, super_form);
        }
    });
}

#[derive(Clone, Copy)]
enum Gate {
    Silu,
    GeluTanh(&'static [f32]),
}

impl Gate {
    fn of(arch: Arch) -> Self {
        match arch {
            Arch::Qwen3 => Self::Silu,
            Arch::Gemma3 => Self::GeluTanh(gelu_table()),
        }
    }

    fn apply(self, gate: f32, up: f32) -> f32 {
        match self {
            Self::Silu => silu(gate) * up,
            Self::GeluTanh(table) => gelu_with(table, gate) * up,
        }
    }
}

/// `act(gate) * up` into `hidden`, quantised for the next product. Fewer rows than chunks
/// cannot split by rows, so that case splits the elements and quantises afterwards.
fn gate_quantize_rows(
    pool: &Pool,
    (gate, up): (&[f32], &[f32]),
    hidden: &mut [f32],
    acts: &mut [QuantizedActivation],
    (kind, super_form): (Gate, bool),
) {
    let width = gate.len() / acts.len();
    if acts.len() < pool.threads() * 2 {
        let per = gate.len().div_ceil(pool.threads() * 2).max(1);
        pool.for_each_chunk_mut(hidden, per, &|chunk, piece| {
            let first = chunk * per;
            for (i, o) in piece.iter_mut().enumerate() {
                *o = kind.apply(gate[first + i], up[first + i]);
            }
        });
        quantize_rows(pool, acts, hidden, width, super_form);
        return;
    }
    let per = rows_per_chunk(pool, acts.len());
    pool.for_each_chunk_pair_mut(hidden, per * width, acts, per, &|chunk, out, acts| {
        let first = chunk * per * width;
        for (i, (dst, act)) in out.chunks_exact_mut(width).zip(acts).enumerate() {
            let at = first + i * width;
            for (j, o) in dst.iter_mut().enumerate() {
                *o = kind.apply(gate[at + j], up[at + j]);
            }
            act.quantize_for(dst, super_form);
        }
    });
}

fn add_bias_rows(pool: &Pool, x: &mut [f32], bias: &[f32]) {
    let width = bias.len();
    let per = x.len().div_ceil(width * pool.threads() * 2).max(1) * width;
    pool.for_each_chunk_mut(x, per, &|_, piece| {
        for row in piece.chunks_exact_mut(width) {
            row.iter_mut().zip(bias).for_each(|(v, b)| *v += b);
        }
    });
}

/// Normalises every `weight.len()`-wide row of `x` in place.
fn norm_rows(x: &mut [f32], weight: &[f32], eps: f32) {
    let mut row = vec![0f32; weight.len()];
    for chunk in x.chunks_exact_mut(weight.len()) {
        rms_norm(chunk, weight, eps, &mut row);
        chunk.copy_from_slice(&row);
    }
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
    outs: [&mut Vec<f32>; N],
    (pool, isa): (&Pool, Isa),
) {
    let rows = inputs(x, width, acts);
    let mut slices: Vec<&mut [f32]> = Vec::with_capacity(N);
    for (m, out) in matrices.iter().zip(outs) {
        out.resize(rows.len() * m.rows, 0.0);
        slices.push(out.as_mut_slice());
    }
    QMatrix::matmul_group(&matrices, &mut slices, &rows, pool, isa);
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
            rope_local: Rope::new(config.head_dim, config.rope_theta_local),
            pool: Pool::new(options.threads),
            isa: options.isa.unwrap_or_else(Isa::detect),
            cache: KvCache::new(config.n_layers, config.n_kv_heads, config.head_dim, max_ctx),
            next_position: 0,
            logits: vec![0.0; config.vocab],
            layer_trace: None,
            row_trace: None,
            llama_attention: false,
            super_form: weights.reads_super_activation(),
            scratch: Scratch::default(),
            gpu: None,
            prefix: prefix::PrefixCache::default(),
            config,
            weights,
        }
    }

    /// Loads the model onto a Vulkan device (`FILEID_VULKAN_LIB` or the system loader). Only
    /// the token embedding table and the small vectors stay in host memory; the CPU kernels are
    /// not set up. `allow_software` accepts a CPU Vulkan implementation such as lavapipe.
    pub fn load_vulkan<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        options: ModelOptions,
        allow_software: bool,
    ) -> Result<Self> {
        Self::load_vulkan_on(Context::open(allow_software)?, gguf, source, options)
    }

    /// Like `load_vulkan`, on a device another part (such as the vision tower) also uses.
    pub fn load_vulkan_on<R: Read + Seek>(
        context: std::sync::Arc<Context>,
        gguf: &Gguf,
        source: &mut R,
        options: ModelOptions,
    ) -> Result<Self> {
        let config = Config::from_gguf(gguf)?;
        let max_ctx = options.max_ctx.min(config.max_ctx).max(1);
        let gpu_model = GpuModel::load(context, gguf, &config, source, max_ctx)?;
        let info = gguf
            .tensor("token_embd.weight")
            .ok_or_else(|| LlmError::Missing("token_embd.weight".into()))?;
        let data = gguf.read_tensor(source, info)?;
        let embedding = Embedding {
            dtype: info.dtype,
            row_bytes: info.dtype.row_bytes(config.hidden)?,
            data,
        };
        let output_norm = {
            let info = gguf
                .tensor("output_norm.weight")
                .ok_or_else(|| LlmError::Missing("output_norm.weight".into()))?;
            let mut out = vec![0f32; config.hidden];
            quant::dequantize_row(info.dtype, &gguf.read_tensor(source, info)?, &mut out)?;
            out
        };
        Self::on_gpu(
            config,
            output_norm,
            ModelOptions { max_ctx, ..options },
            Backend::Vulkan(Box::new(gpu_model)),
            Some(embedding),
        )
    }

    fn on_gpu(
        config: Config,
        output_norm: Vec<f32>,
        options: ModelOptions,
        backend: Backend,
        embedding: Option<Embedding>,
    ) -> Result<Self> {
        let weights = Weights {
            tok_embd: QMatrix::new(GgmlType::F32, 1, config.hidden, vec![0; config.hidden * 4])?,
            output_norm,
            output: None,
            layers: Vec::new(),
        };
        let max_ctx = options.max_ctx;
        let mut model = Self::new(config, weights, options);
        model.gpu = Some(Gpu {
            model: backend,
            embedding,
            failed: None,
        });
        model.cache = model.new_cache(max_ctx);
        Ok(model)
    }

    /// Loads the model onto the Metal GPU (Apple7 family or later). The weights live once, in
    /// memory the CPU and GPU share; the token embedding rows are read from that copy.
    #[cfg(all(feature = "metal", target_os = "macos"))]
    pub fn load_metal<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        options: ModelOptions,
    ) -> Result<Self> {
        let config = Config::from_gguf(gguf)?;
        let max_ctx = options.max_ctx.min(config.max_ctx).max(1);
        let metal = crate::metal::MetalModel::load(gguf, &config, source, max_ctx)?;
        Self::on_gpu(
            config,
            Vec::new(),
            ModelOptions { max_ctx, ..options },
            Backend::Metal(Box::new(metal)),
            None,
        )
    }

    /// Feeds `tokens` and returns the greedy pick after the last one, computed on the device
    /// when it can.
    pub fn forward_greedy(&mut self, tokens: &[u32]) -> Result<u32> {
        self.forward(tokens)?;
        Ok(match self.gpu.as_ref().and_then(|g| g.model.argmax()) {
            Some(pick) => pick,
            None => crate::sampler::argmax(&self.logits),
        })
    }

    /// The Vulkan device in use, if this model runs on one.
    pub fn vulkan_device(&self) -> Option<&crate::vulkan::DeviceInfo> {
        self.gpu.as_ref().and_then(|g| g.model.vulkan_info())
    }

    pub fn vulkan_resident_bytes(&self) -> Option<usize> {
        self.gpu.as_ref().map(|g| g.model.resident_bytes())
    }

    fn new_cache(&self, max_ctx: usize) -> KvCache {
        let c = &self.config;
        let layers = if self.gpu.is_some() { 0 } else { c.n_layers };
        KvCache::new(layers, c.n_kv_heads, c.head_dim, max_ctx)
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
        self.cache = self.new_cache(max_ctx);
        self.next_position = 0;
        self.prefix.cache_restarted(self.gpu.is_some());
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.failed = gpu.model.ensure_capacity(max_ctx).err();
        }
    }

    pub fn kv_bytes(&self) -> usize {
        self.cache.bytes()
    }

    /// Evaluates attention for small batches the way llama.cpp's CPU kernel does, in half
    /// precision, for token-for-token agreement with that runtime. Off by default on a bare
    /// `Model`; `Vlm` turns it on.
    pub fn set_llama_attention(&mut self, on: bool) {
        self.llama_attention = on && self.config.head_dim.is_multiple_of(32);
        self.prefix.clear();
    }

    /// Records the last token's residual stream after every layer of each following `forward`.
    pub fn trace_layers(&mut self, on: bool) {
        self.layer_trace = on.then(Vec::new);
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.model.trace_layers(on);
        }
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
        self.prefix.cache_restarted(self.gpu.is_some());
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
        self.run(x, &positions, &[], next_position, (true, false))?;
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
            match &self.gpu {
                Some(Gpu {
                    embedding: Some(e), ..
                }) => {
                    let at = *token as usize * e.row_bytes;
                    quant::dequantize_row(e.dtype, &e.data[at..at + e.row_bytes], row)?;
                }
                Some(gpu) => gpu
                    .model
                    .embed_row(*token, row)
                    .unwrap_or_else(|| Err(LlmError::Missing("token embeddings".into())))?,
                None => self.weights.tok_embd.dequantize_row(*token as usize, row)?,
            }
        }
        if self.config.embed_scale != 1.0 {
            x.iter_mut().for_each(|v| *v *= self.config.embed_scale);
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
        self.forward_embeddings_with(
            embeddings,
            positions,
            deepstack,
            next_position,
            (want_logits, false),
        )
    }

    /// Like `forward_embeddings`; with `bidirectional` set every row also attends to the later rows
    /// of this call, as the rows of one image do.
    pub fn forward_embeddings_with(
        &mut self,
        embeddings: &[f32],
        positions: &[[u32; 4]],
        deepstack: &[&[f32]],
        next_position: usize,
        (want_logits, bidirectional): (bool, bool),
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
            (want_logits, bidirectional),
        )?;
        Ok(want_logits.then_some(&self.logits[..]))
    }

    fn run(
        &mut self,
        mut x: Vec<f32>,
        positions: &[[u32; 4]],
        deepstack: &[&[f32]],
        next_position: usize,
        (want_logits, bidirectional): (bool, bool),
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
            .map(|p| match c.rope_mode {
                RopeMode::Neox | RopeMode::Adjacent if c.arch == Arch::Gemma3 => {
                    self.rope.angles_scaled(p[0] as usize, c.rope_scale)
                }
                RopeMode::Neox | RopeMode::Adjacent => self.rope.angles(p[0] as usize),
                RopeMode::Interleaved => self.rope.angles_interleaved(*p, c.rope_sections),
                RopeMode::Sectioned => self.rope.angles_sectioned(*p, c.rope_sections),
            })
            .collect();
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some(error) = gpu.failed.take() {
                return Err(error);
            }
            let logits = gpu.model.run(
                &x,
                &rotations,
                deepstack,
                start,
                (want_logits, bidirectional),
            )?;
            if let Some(logits) = logits {
                self.logits.copy_from_slice(&logits);
            }
            if let Some(trace) = self.layer_trace.as_mut() {
                trace.extend(gpu.model.take_layer_trace());
            }
            self.cache.commit(start + t);
            self.next_position = next_position;
            return Ok(());
        }
        let local_rotations: Vec<_> = if c.has_local_rope() {
            positions
                .iter()
                .map(|p| self.rope_local.angles(p[0] as usize))
                .collect()
        } else {
            Vec::new()
        };
        let mut scratch = std::mem::take(&mut self.scratch);
        let Scratch {
            acts,
            normed,
            q,
            k,
            v,
            attn,
            projected,
            gate,
            up,
            hidden,
            down,
        } = &mut scratch;
        acts.resize_with(t, QuantizedActivation::default);
        normed.resize(t * h, 0.0);
        let (pool, isa, super_form) = (&self.pool, self.isa, self.super_form);

        let n_layers = self.weights.layers.len();
        for (index, layer) in self.weights.layers.iter().enumerate() {
            let sliding = c.is_sliding(index);
            let rotations = if sliding {
                &local_rotations
            } else {
                &rotations
            };
            let shape = AttentionShape {
                n_heads: c.n_heads,
                n_kv_heads: c.n_kv_heads,
                head_dim: c.head_dim,
                window: if sliding { c.sliding_window } else { 0 },
                bidirectional,
            };
            let last_layer = index + 1 == n_layers;
            let skip_rows = last_layer
                && self.row_trace.is_none()
                && deepstack.get(index).is_none()
                && (t > 1 || (!want_logits && self.layer_trace.is_none()));
            norm_quantize_rows(
                pool,
                &x,
                &layer.attn_norm,
                c.rms_eps,
                normed,
                acts,
                super_form,
            );
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("attn_norm-{index}"), normed.clone()));
            }
            if skip_rows {
                let (q_width, kv_width) = (c.q_width(), c.kv_width());
                let want_last = want_logits || self.layer_trace.is_some();
                project_group(
                    [&layer.wk, &layer.wv],
                    normed,
                    h,
                    acts,
                    [&mut *k, &mut *v],
                    (pool, isa),
                );
                if c.qkv_bias {
                    add_bias_rows(pool, k, &layer.bk);
                    add_bias_rows(pool, v, &layer.bv);
                }
                let per = rows_per_chunk(pool, t);
                pool.for_each_chunk_mut(k, per * kv_width, &|chunk, k_rows| {
                    for (i, k_row) in k_rows.chunks_exact_mut(kv_width).enumerate() {
                        let (cos, sin) = &rotations[chunk * per + i];
                        if c.qk_norm {
                            rms_norm_heads(k_row, &layer.k_norm, c.rms_eps);
                        }
                        if c.rope_mode == RopeMode::Adjacent {
                            self.rope.apply_adjacent(k_row, cos, sin);
                        } else {
                            self.rope.apply(k_row, cos, sin);
                        }
                    }
                });
                if !want_last {
                    self.cache.write_rows(pool, index, start, k, v)?;
                    break;
                }
                project_group(
                    [&layer.wq],
                    &normed[(t - 1) * h..],
                    h,
                    &acts[t - 1..],
                    [&mut *q],
                    (pool, isa),
                );
                if c.qkv_bias {
                    add_bias_rows(pool, q, &layer.bq);
                }
                let (cos, sin) = &rotations[t - 1];
                if c.qk_norm {
                    rms_norm_heads(q, &layer.q_norm, c.rms_eps);
                }
                if c.rope_mode == RopeMode::Adjacent {
                    self.rope.apply_adjacent(q, cos, sin);
                } else {
                    self.rope.apply(q, cos, sin);
                }
                self.cache.write_rows(pool, index, start, k, v)?;
                attn.resize(q_width, 0.0);
                // The final row at `start + t - 1` has identical causal and bidirectional visibility.
                let last_shape = AttentionShape {
                    bidirectional: false,
                    ..shape
                };
                if self.llama_attention && c.arch == Arch::Qwen3 && t <= attention_half::MAX_BATCH {
                    attention_half::attend_half(
                        pool,
                        &self.cache,
                        index,
                        last_shape,
                        q,
                        start + t - 1,
                        attn,
                    );
                } else if self.llama_attention && c.arch == Arch::Qwen3 {
                    attention_half::attend_tiled(
                        pool,
                        &self.cache,
                        index,
                        last_shape,
                        q,
                        start + t - 1,
                        attn,
                    );
                } else {
                    attend(
                        pool,
                        isa,
                        &self.cache,
                        index,
                        last_shape,
                        q,
                        start + t - 1,
                        attn,
                    );
                }
                let last_act = &mut acts[..1];
                last_act[0].quantize_for(attn, super_form);
                project_group(
                    [&layer.wo],
                    attn,
                    q_width,
                    last_act,
                    [&mut *projected],
                    (pool, isa),
                );
                if let Some(weight) = &layer.post_attn_norm {
                    norm_rows(projected, weight, c.rms_eps);
                }
                let last_x = &mut x[(t - 1) * h..];
                last_x
                    .iter_mut()
                    .zip(&*projected)
                    .for_each(|(a, b)| *a += b);
                let last_normed = &mut normed[..h];
                rms_norm(last_x, &layer.ffn_norm, c.rms_eps, last_normed);
                last_act[0].quantize_for(last_normed, super_form);
                project_group(
                    [&layer.w_gate, &layer.w_up],
                    last_normed,
                    h,
                    last_act,
                    [&mut *gate, &mut *up],
                    (pool, isa),
                );
                hidden.resize(gate.len(), 0.0);
                gate_quantize_rows(
                    pool,
                    (gate, up),
                    hidden,
                    last_act,
                    (Gate::of(c.arch), super_form),
                );
                project_group(
                    [&layer.w_down],
                    hidden,
                    c.ffn,
                    last_act,
                    [&mut *down],
                    (pool, isa),
                );
                if let Some(weight) = &layer.post_ffn_norm {
                    norm_rows(down, weight, c.rms_eps);
                }
                last_x.iter_mut().zip(&*down).for_each(|(a, b)| *a += b);
                if let Some(trace) = self.layer_trace.as_mut() {
                    trace.push(last_x.to_vec());
                }
                break;
            }
            project_group(
                [&layer.wq, &layer.wk, &layer.wv],
                normed,
                h,
                acts,
                [&mut *q, &mut *k, &mut *v],
                (pool, isa),
            );
            if c.qkv_bias {
                add_bias_rows(pool, q, &layer.bq);
                add_bias_rows(pool, k, &layer.bk);
                add_bias_rows(pool, v, &layer.bv);
            }
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("Qraw-{index}"), q.clone()));
            }
            let (q_width, kv_width) = (c.q_width(), c.kv_width());
            let per = rows_per_chunk(pool, t);
            pool.for_each_chunk_pair_mut(
                q,
                per * q_width,
                k,
                per * kv_width,
                &|chunk, q_rows, k_rows| {
                    let rows = q_rows
                        .chunks_exact_mut(q_width)
                        .zip(k_rows.chunks_exact_mut(kv_width));
                    for (i, (q_row, k_row)) in rows.enumerate() {
                        let (cos, sin) = &rotations[chunk * per + i];
                        if c.qk_norm {
                            rms_norm_heads(q_row, &layer.q_norm, c.rms_eps);
                            rms_norm_heads(k_row, &layer.k_norm, c.rms_eps);
                        }
                        if c.rope_mode == RopeMode::Adjacent {
                            self.rope.apply_adjacent(q_row, cos, sin);
                            self.rope.apply_adjacent(k_row, cos, sin);
                        } else {
                            self.rope.apply(q_row, cos, sin);
                            self.rope.apply(k_row, cos, sin);
                        }
                    }
                },
            );
            self.cache.write_rows(pool, index, start, k, v)?;
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("Vcur-{index}"), v.clone()));
                trace.push((format!("Qcur-{index}"), q.clone()));
                trace.push((format!("Kcur-{index}"), k.clone()));
            }
            attn.resize(t * q_width, 0.0);
            if self.llama_attention && c.arch == Arch::Qwen3 && t <= attention_half::MAX_BATCH {
                attention_half::attend_half(pool, &self.cache, index, shape, q, start, attn);
            } else if self.llama_attention && c.arch == Arch::Qwen3 {
                attention_half::attend_tiled(pool, &self.cache, index, shape, q, start, attn);
            } else {
                attend(pool, isa, &self.cache, index, shape, q, start, attn);
            }
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("kqv_out-{index}"), attn.clone()));
            }
            quantize_rows(pool, acts, attn, q_width, super_form);
            project_group(
                [&layer.wo],
                attn,
                q_width,
                acts,
                [&mut *projected],
                (pool, isa),
            );
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("attn_out-{index}"), projected.clone()));
            }
            if let Some(weight) = &layer.post_attn_norm {
                norm_rows(projected, weight, c.rms_eps);
            }
            x.iter_mut().zip(&*projected).for_each(|(a, b)| *a += b);
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("ffn_inp-{index}"), x.clone()));
            }

            norm_quantize_rows(
                pool,
                &x,
                &layer.ffn_norm,
                c.rms_eps,
                normed,
                acts,
                super_form,
            );
            project_group(
                [&layer.w_gate, &layer.w_up],
                normed,
                h,
                acts,
                [&mut *gate, &mut *up],
                (pool, isa),
            );
            hidden.resize(gate.len(), 0.0);
            gate_quantize_rows(
                pool,
                (gate, up),
                hidden,
                acts,
                (Gate::of(c.arch), super_form),
            );
            project_group(
                [&layer.w_down],
                hidden,
                c.ffn,
                acts,
                [&mut *down],
                (pool, isa),
            );
            if let Some(trace) = self.row_trace.as_mut() {
                trace.push((format!("ffn_norm-{index}"), normed.clone()));
                trace.push((format!("ffn_gate-{index}"), gate.clone()));
                trace.push((format!("ffn_up-{index}"), up.clone()));
                trace.push((format!("ffn_swiglu-{index}"), hidden.clone()));
                trace.push((format!("ffn_out-{index}"), down.clone()));
            }
            if let Some(weight) = &layer.post_ffn_norm {
                norm_rows(down, weight, c.rms_eps);
            }
            x.iter_mut().zip(&*down).for_each(|(a, b)| *a += b);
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
        self.scratch = scratch;
        self.cache.commit(start + t);
        self.next_position = next_position;
        if !want_logits {
            return Ok(());
        }

        let last = &x[(t - 1) * h..];
        let mut final_norm = vec![0f32; h];
        rms_norm(last, &self.weights.output_norm, c.rms_eps, &mut final_norm);
        let mut act = QuantizedActivation::default();
        act.quantize_for(&final_norm, self.super_form);
        let input = Input {
            x: &final_norm,
            q: &act,
        };
        self.weights
            .output_head()
            .matmul(&[input], &mut self.logits, &self.pool, self.isa);
        if c.final_softcap != 0.0 {
            for v in &mut self.logits {
                *v = (*v * (1.0 / c.final_softcap)).tanh() * c.final_softcap;
            }
        }
        Ok(())
    }
}
