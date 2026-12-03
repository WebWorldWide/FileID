// SPDX-License-Identifier: Apache-2.0
//! The Qwen3 decoder stack on the GPU: weights, f16 key/value cache and activations all stay
//! resident, and one command buffer runs every layer of a chunk of tokens.

use std::io::{Read, Seek};
use std::sync::Arc;

use super::device::{Bindings, Buffer, Context, DeviceInfo, Kind, Recorder};
use super::kernels::Kernels;
use super::matrix::{Act, Format, Matrix};
use crate::error::{LlmError, Result};
use crate::gguf::{GgmlType, Gguf};
use crate::model::{Arch, Config, RopeMode};
use crate::quant;

/// Tokens run through the layers in one command buffer.
pub const CHUNK: usize = 256;
const MIN_CAPACITY: usize = 1024;

struct Layer {
    _attn_norm: Buffer,
    _ffn_norm: Buffer,
    qk_norm: Buffer,
    wq: Matrix,
    wk: Matrix,
    wv: Matrix,
    wo: Matrix,
    gate: Matrix,
    up: Matrix,
    down: Matrix,
    cache: Option<Cache>,
    norm_attn: Bindings,
    norm_ffn: Bindings,
}

struct Cache {
    _keys: Buffer,
    _values: Buffer,
    qk: Bindings,
    attend: Bindings,
}

struct Sets {
    quant_n: [Bindings; 2],
    quant_o: [Bindings; 2],
    quant_h: [Bindings; 2],
    swiglu: Bindings,
    final_norm: Bindings,
    deepstack: Bindings,
}

struct Work {
    x: Buffer,
    normed: Buffer,
    q: Buffer,
    k: Buffer,
    v: Buffer,
    attn: Buffer,
    gate: Buffer,
    up: Buffer,
    hidden: Buffer,
    rot: Buffer,
    deepstack: Buffer,
    logits: Buffer,
    act_n: Act,
    act_o: Act,
    act_h: Act,
    upload: Buffer,
    readback: Buffer,
    trace: Buffer,
    trace_readback: Buffer,
}

pub struct GpuModel {
    ctx: Arc<Context>,
    config: Config,
    kernels: Kernels,
    layers: Vec<Layer>,
    head: Matrix,
    _output_norm: Buffer,
    work: Work,
    sets: Sets,
    capacity: usize,
    uses_a: bool,
    uses_b: bool,
    tracing: bool,
    trace: Vec<Vec<f32>>,
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn grid(n: usize, per: usize) -> u32 {
    n.div_ceil(per) as u32
}

struct TensorReader<'a, R> {
    gguf: &'a Gguf,
    source: &'a mut R,
}

impl<R: Read + Seek> TensorReader<'_, R> {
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

    fn vector(&mut self, ctx: &Arc<Context>, name: &str, len: usize) -> Result<Buffer> {
        let (dtype, data) = self.raw(name, &[len as u64])?;
        let mut out = vec![0f32; len];
        quant::dequantize_row(dtype, &data, &mut out)?;
        let buffer = Buffer::new(ctx, len * 4, Kind::Device)?;
        ctx.upload(&buffer, 0, &floats(&out))?;
        Ok(buffer)
    }

    fn matrix(
        &mut self,
        ctx: &Arc<Context>,
        name: &str,
        (rows, cols): (usize, usize),
        io: (&Act, &Buffer),
    ) -> Result<Matrix> {
        let (dtype, data) = self.raw(name, &[cols as u64, rows as u64])?;
        Matrix::new(ctx, dtype, (rows, cols), &data, io)
    }
}

impl GpuModel {
    pub fn load<R: Read + Seek>(
        ctx: Arc<Context>,
        gguf: &Gguf,
        config: &Config,
        source: &mut R,
        capacity: usize,
    ) -> Result<Self> {
        let c = config;
        if c.arch != Arch::Qwen3
            || !c.qk_norm
            || c.qkv_bias
            || !matches!(c.rope_mode, RopeMode::Neox | RopeMode::Interleaved)
        {
            return Err(LlmError::Unsupported(
                "vulkan: only the Qwen3 and Qwen3-VL layouts run on the GPU".into(),
            ));
        }
        if c.head_dim > 256
            || !c.head_dim.is_multiple_of(2)
            || !c.n_heads.is_multiple_of(c.n_kv_heads)
        {
            return Err(LlmError::Unsupported("vulkan: head shape".into()));
        }
        if ctx.info().max_compute_invocations < 256 || ctx.info().max_shared_memory < 16384 {
            return Err(LlmError::Unsupported(
                "vulkan: device limits too small".into(),
            ));
        }
        let kernels = Kernels::new(&ctx)?;
        let work = Work::new(&ctx, c)?;
        let mut reader = TensorReader { gguf, source };

        let q_width = c.q_width();
        let kv_width = c.kv_width();
        let mut uses = (false, false);
        let mut layers = Vec::with_capacity(c.n_layers);
        for i in 0..c.n_layers {
            let name = |part: &str| format!("blk.{i}.{part}.weight");
            let q_norm = reader.raw(&name("attn_q_norm"), &[c.head_dim as u64])?;
            let k_norm = reader.raw(&name("attn_k_norm"), &[c.head_dim as u64])?;
            let mut both = vec![0f32; 2 * c.head_dim];
            quant::dequantize_row(q_norm.0, &q_norm.1, &mut both[..c.head_dim])?;
            quant::dequantize_row(k_norm.0, &k_norm.1, &mut both[c.head_dim..])?;
            let qk_norm = Buffer::new(&ctx, both.len() * 4, Kind::Device)?;
            ctx.upload(&qk_norm, 0, &floats(&both))?;
            let attn_norm = reader.vector(&ctx, &name("attn_norm"), c.hidden)?;
            let ffn_norm = reader.vector(&ctx, &name("ffn_norm"), c.hidden)?;
            let wq = reader.matrix(
                &ctx,
                &name("attn_q"),
                (q_width, c.hidden),
                (&work.act_n, &work.q),
            )?;
            let wk = reader.matrix(
                &ctx,
                &name("attn_k"),
                (kv_width, c.hidden),
                (&work.act_n, &work.k),
            )?;
            let wv = reader.matrix(
                &ctx,
                &name("attn_v"),
                (kv_width, c.hidden),
                (&work.act_n, &work.v),
            )?;
            let wo = reader.matrix(
                &ctx,
                &name("attn_output"),
                (c.hidden, q_width),
                (&work.act_o, &work.x),
            )?;
            let gate = reader.matrix(
                &ctx,
                &name("ffn_gate"),
                (c.ffn, c.hidden),
                (&work.act_n, &work.gate),
            )?;
            let up = reader.matrix(
                &ctx,
                &name("ffn_up"),
                (c.ffn, c.hidden),
                (&work.act_n, &work.up),
            )?;
            let down = reader.matrix(
                &ctx,
                &name("ffn_down"),
                (c.hidden, c.ffn),
                (&work.act_h, &work.x),
            )?;
            for m in [&wq, &wk, &wv, &wo, &gate, &up, &down] {
                if m.format.reads_super_activation() {
                    uses.1 = true;
                } else {
                    uses.0 = true;
                }
            }
            layers.push(Layer {
                norm_attn: ctx.bindings(&[&work.x, &attn_norm, &work.normed])?,
                norm_ffn: ctx.bindings(&[&work.x, &ffn_norm, &work.normed])?,
                _attn_norm: attn_norm,
                _ffn_norm: ffn_norm,
                qk_norm,
                wq,
                wk,
                wv,
                wo,
                gate,
                up,
                down,
                cache: None,
            });
        }
        let head_name = if gguf.tensor("output.weight").is_some() {
            "output.weight"
        } else {
            "token_embd.weight"
        };
        let head = reader.matrix(
            &ctx,
            head_name,
            (c.vocab, c.hidden),
            (&work.act_n, &work.logits),
        )?;
        if head.format.reads_super_activation() {
            uses.1 = true;
        } else {
            uses.0 = true;
        }
        let output_norm = reader.vector(&ctx, "output_norm.weight", c.hidden)?;

        let pair = |src: &Buffer, act: &Act| -> Result<[Bindings; 2]> {
            Ok([
                ctx.bindings(&[src, &act.qa, &act.sa])?,
                ctx.bindings(&[src, &act.qb, &act.sb, &act.sums])?,
            ])
        };
        let sets = Sets {
            quant_n: pair(&work.normed, &work.act_n)?,
            quant_o: pair(&work.attn, &work.act_o)?,
            quant_h: pair(&work.hidden, &work.act_h)?,
            swiglu: ctx.bindings(&[&work.gate, &work.up, &work.hidden])?,
            final_norm: ctx.bindings(&[&work.x, &output_norm, &work.normed])?,
            deepstack: ctx.bindings(&[&work.x, &work.deepstack])?,
        };
        let mut model = Self {
            ctx,
            config: c.clone(),
            kernels,
            layers,
            head,
            _output_norm: output_norm,
            work,
            sets,
            capacity: 0,
            uses_a: uses.0,
            uses_b: uses.1,
            tracing: false,
            trace: Vec::new(),
        };
        model.ensure_capacity(capacity.max(1))?;
        Ok(model)
    }

    /// Records the last row's residual stream after every layer of each following `run`.
    pub fn trace_layers(&mut self, on: bool) {
        self.tracing = on;
    }

    pub fn take_layer_trace(&mut self) -> Vec<Vec<f32>> {
        std::mem::take(&mut self.trace)
    }

    pub fn info(&self) -> &DeviceInfo {
        self.ctx.info()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn head_format(&self) -> Format {
        self.head.format
    }

    /// Makes room for `positions` cached tokens. Growing drops what the cache held.
    pub fn ensure_capacity(&mut self, positions: usize) -> Result<()> {
        if positions <= self.capacity && self.capacity > 0 {
            return Ok(());
        }
        let c = &self.config;
        let capacity = positions.max(MIN_CAPACITY).next_power_of_two();
        let bytes = c.n_kv_heads * capacity * c.head_dim * 2;
        let ctx = &self.ctx;
        for layer in &mut self.layers {
            layer.cache = None;
            let keys = Buffer::new(ctx, bytes, Kind::Device)?;
            let values = Buffer::new(ctx, bytes, Kind::Device)?;
            let w = &self.work;
            let qk = ctx.bindings(&[&w.q, &w.k, &w.v, &layer.qk_norm, &w.rot, &keys, &values])?;
            let attend = ctx.bindings(&[&w.q, &keys, &values, &w.attn])?;
            layer.cache = Some(Cache {
                _keys: keys,
                _values: values,
                qk,
                attend,
            });
        }
        self.capacity = capacity;
        Ok(())
    }

    /// Bytes of GPU memory the weights and cache occupy, for reports.
    pub fn resident_bytes(&self) -> usize {
        let c = &self.config;
        let weights: usize = self
            .layers
            .iter()
            .flat_map(|l| [&l.wq, &l.wk, &l.wv, &l.wo, &l.gate, &l.up, &l.down])
            .chain([&self.head])
            .map(|m| m.rows * m.cols * 9 / 8)
            .sum();
        weights + 2 * c.n_layers * c.n_kv_heads * self.capacity * c.head_dim * 2
    }

    /// Runs `x` (`rows * hidden` floats, one rotation `(cos, sin)` per row) through every layer
    /// with the cache already holding `start` positions, and returns the last row's logits when
    /// asked. `deepstack[k]` is added to every row after layer `k`.
    pub fn run(
        &mut self,
        x: &[f32],
        rotations: &[(Vec<f32>, Vec<f32>)],
        deepstack: &[&[f32]],
        start: usize,
        want_logits: bool,
    ) -> Result<Option<Vec<f32>>> {
        let hidden = self.config.hidden;
        let rows = rotations.len();
        if x.len() != rows * hidden || start + rows > self.capacity {
            return Err(LlmError::ContextFull {
                capacity: self.capacity,
            });
        }
        let pairs = self.config.head_dim / 2;
        let mut logits = None;
        for first in (0..rows).step_by(CHUNK) {
            let t = CHUNK.min(rows - first);
            let last = first + t == rows;
            let mut rot = Vec::with_capacity(t * 2 * pairs);
            for (cos, sin) in &rotations[first..first + t] {
                rot.extend_from_slice(cos);
                rot.extend_from_slice(sin);
            }
            let x_bytes = t * hidden * 4;
            let rot_at = x_bytes.next_multiple_of(16);
            let ds_at = (rot_at + rot.len() * 4).next_multiple_of(16);
            let up = &self.work.upload;
            up.write(0, &floats(&x[first * hidden..(first + t) * hidden]));
            up.write(rot_at, &floats(&rot));
            for (k, d) in deepstack.iter().enumerate() {
                up.write(
                    ds_at + k * t * hidden * 4,
                    &floats(&d[first * hidden..(first + t) * hidden]),
                );
            }
            let with_logits = want_logits && last;
            let this = &*self;
            this.ctx.run(|r| {
                let w = &this.work;
                r.copy(&w.upload, 0, &w.x, 0, x_bytes);
                r.copy(&w.upload, rot_at, &w.rot, 0, rot.len() * 4);
                if !deepstack.is_empty() {
                    r.copy(
                        &w.upload,
                        ds_at,
                        &w.deepstack,
                        0,
                        deepstack.len() * t * hidden * 4,
                    );
                }
                this.record(r, (t, start + first), deepstack.len(), with_logits);
                if with_logits {
                    r.copy(&w.logits, 0, &w.readback, 0, this.config.vocab * 4);
                }
                if this.tracing && last {
                    let bytes = this.config.n_layers * hidden * 4;
                    r.copy(&w.trace, 0, &w.trace_readback, 0, bytes);
                }
                Ok(())
            })?;
            if self.tracing && last {
                let mut bytes = vec![0u8; self.config.n_layers * hidden * 4];
                self.work.trace_readback.read(0, &mut bytes);
                let all: Vec<f32> = bytes
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .collect();
                self.trace = all.chunks_exact(hidden).map(<[f32]>::to_vec).collect();
            }
            if with_logits {
                let mut bytes = vec![0u8; self.config.vocab * 4];
                self.work.readback.read(0, &mut bytes);
                logits = Some(
                    bytes
                        .chunks_exact(4)
                        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                        .collect(),
                );
            }
        }
        Ok(logits)
    }

    fn matmul(&self, r: &mut Recorder<'_>, m: &Matrix, tokens: usize, accumulate: bool) {
        let (pipeline, tile) = self.kernels.product(m.format).select(tokens);
        for part in &m.parts {
            r.dispatch(
                pipeline,
                part.set,
                &[
                    part.rows as u32,
                    m.cols as u32,
                    tokens as u32,
                    m.rows as u32,
                    part.first_row as u32,
                    u32::from(accumulate),
                ],
                [
                    grid(part.rows, tile[0] as usize),
                    grid(tokens, tile[1] as usize),
                    1,
                ],
            );
        }
        r.barrier();
    }

    fn quantize(&self, r: &mut Recorder<'_>, sets: &[Bindings; 2], tokens: usize, width: usize) {
        if self.uses_a {
            let groups = tokens * width / 32;
            r.dispatch(
                &self.kernels.quant_a,
                sets[0],
                &[groups as u32],
                [grid(groups, 64), 1, 1],
            );
        }
        if self.uses_b {
            let blocks = tokens * width / 256;
            r.dispatch(
                &self.kernels.quant_b,
                sets[1],
                &[blocks as u32],
                [grid(blocks, 64), 1, 1],
            );
        }
        r.barrier();
    }

    fn norm(
        &self,
        r: &mut Recorder<'_>,
        set: Bindings,
        rows: usize,
        (src_row, dst_row): (usize, usize),
    ) {
        let c = &self.config;
        r.dispatch(
            &self.kernels.rmsnorm,
            set,
            &[
                c.hidden as u32,
                c.rms_eps.to_bits(),
                src_row as u32,
                dst_row as u32,
            ],
            [rows as u32, 1, 1],
        );
        r.barrier();
    }

    fn record(
        &self,
        r: &mut Recorder<'_>,
        (t, start): (usize, usize),
        deepstack: usize,
        logits: bool,
    ) {
        let c = &self.config;
        let q_width = c.q_width();
        let k = &self.kernels;
        let scale = 1.0f32 / (c.head_dim as f32).sqrt();
        for (index, layer) in self.layers.iter().enumerate() {
            let cache = layer.cache.as_ref().expect("cache allocated");
            self.norm(r, layer.norm_attn, t, (0, 0));
            self.quantize(r, &self.sets.quant_n, t, c.hidden);
            self.matmul(r, &layer.wq, t, false);
            self.matmul(r, &layer.wk, t, false);
            self.matmul(r, &layer.wv, t, false);
            r.dispatch(
                &k.qk_norm_rope,
                cache.qk,
                &[
                    c.n_heads as u32,
                    c.n_kv_heads as u32,
                    c.head_dim as u32,
                    start as u32,
                    self.capacity as u32,
                    c.rms_eps.to_bits(),
                ],
                [(c.n_heads + 2 * c.n_kv_heads) as u32, t as u32, 1],
            );
            r.barrier();
            r.dispatch(
                &k.attention,
                cache.attend,
                &[
                    c.n_heads as u32,
                    c.n_kv_heads as u32,
                    c.head_dim as u32,
                    start as u32,
                    self.capacity as u32,
                    scale.to_bits(),
                ],
                [c.n_heads as u32, t as u32, 1],
            );
            r.barrier();
            self.quantize(r, &self.sets.quant_o, t, q_width);
            self.matmul(r, &layer.wo, t, true);
            self.norm(r, layer.norm_ffn, t, (0, 0));
            self.quantize(r, &self.sets.quant_n, t, c.hidden);
            self.matmul(r, &layer.gate, t, false);
            self.matmul(r, &layer.up, t, false);
            let n = t * c.ffn;
            r.dispatch(
                &k.swiglu,
                self.sets.swiglu,
                &[n as u32],
                [grid(n, 256), 1, 1],
            );
            r.barrier();
            self.quantize(r, &self.sets.quant_h, t, c.ffn);
            self.matmul(r, &layer.down, t, true);
            if index < deepstack {
                let n = t * c.hidden;
                r.dispatch(
                    &k.add,
                    self.sets.deepstack,
                    &[n as u32, (index * n) as u32],
                    [grid(n, 256), 1, 1],
                );
                r.barrier();
            }
            if self.tracing {
                let w = &self.work;
                r.copy(
                    &w.x,
                    (t - 1) * c.hidden * 4,
                    &w.trace,
                    index * c.hidden * 4,
                    c.hidden * 4,
                );
            }
        }
        if logits {
            self.norm(r, self.sets.final_norm, 1, (t - 1, 0));
            self.quantize(r, &self.sets.quant_n, 1, c.hidden);
            self.matmul(r, &self.head, 1, false);
        }
    }
}

impl Work {
    fn new(ctx: &Arc<Context>, c: &Config) -> Result<Self> {
        let device = |floats: usize| Buffer::new(ctx, floats * 4, Kind::Device);
        let (q_width, kv_width) = (c.q_width(), c.kv_width());
        let upload_bytes = CHUNK * (c.hidden + c.head_dim + c.n_deepstack * c.hidden) * 4 + 64;
        Ok(Self {
            x: device(CHUNK * c.hidden)?,
            normed: device(CHUNK * c.hidden)?,
            q: device(CHUNK * q_width)?,
            k: device(CHUNK * kv_width)?,
            v: device(CHUNK * kv_width)?,
            attn: device(CHUNK * q_width)?,
            gate: device(CHUNK * c.ffn)?,
            up: device(CHUNK * c.ffn)?,
            hidden: device(CHUNK * c.ffn)?,
            rot: device(CHUNK * c.head_dim)?,
            deepstack: device(c.n_deepstack.max(1) * CHUNK * c.hidden)?,
            logits: device(c.vocab)?,
            act_n: Act::new(ctx, CHUNK, c.hidden)?,
            act_o: Act::new(ctx, CHUNK, q_width)?,
            act_h: Act::new(ctx, CHUNK, c.ffn)?,
            upload: Buffer::new(ctx, upload_bytes, Kind::Upload)?,
            readback: Buffer::new(ctx, c.vocab * 4, Kind::Readback)?,
            trace: device(c.n_layers * c.hidden)?,
            trace_readback: Buffer::new(ctx, c.n_layers * c.hidden * 4, Kind::Readback)?,
        })
    }
}
