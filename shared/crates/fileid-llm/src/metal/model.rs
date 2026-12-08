// SPDX-License-Identifier: Apache-2.0
//! The Qwen3 / Qwen3-VL language model on a Metal GPU. Weights stay in their GGUF block layout
//! in shared memory, the f16 key/value cache and every activation stay on the device, and each
//! call (a prompt chunk or one decode token) is one command buffer ending in the greedy pick.

use std::io::{Read, Seek, SeekFrom};

use super::device::{Buffer, Commands, Device, GpuTime};
use super::kernels::{
    ATTN_CHUNK, AttnShape, FLASH_HEAD_DIM, Format, Kernels, Matrix, RopeShape, SMALL_BATCH,
};
use crate::error::{LlmError, Result};
use crate::gguf::{Gguf, TensorInfo};
use crate::model::{Arch, Config, RopeMode};
use crate::quant;

/// Rows per command buffer.
pub const CHUNK: usize = 512;
const MIN_CAPACITY: usize = 1024;

struct Layer {
    attn_norm: Buffer,
    ffn_norm: Buffer,
    qk_norm: Buffer,
    wq: Matrix,
    wk: Matrix,
    wv: Matrix,
    wo: Matrix,
    gate: Matrix,
    up: Matrix,
    down: Matrix,
}

struct Cache {
    keys: Buffer,
    values: Buffer,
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
    pick: Buffer,
    trace: Buffer,
}

pub struct MetalModel {
    device: Device,
    kernels: Kernels,
    config: Config,
    layers: Vec<Layer>,
    embedding: Matrix,
    output: Option<Matrix>,
    output_norm: Buffer,
    work: Work,
    caches: Vec<Cache>,
    partial: Buffer,
    capacity: usize,
    tracing: bool,
    trace: Vec<Vec<f32>>,
    gpu_seconds: f64,
}

struct TensorReader<'a, R> {
    gguf: &'a Gguf,
    source: &'a mut R,
}

impl<R: Read + Seek> TensorReader<'_, R> {
    fn info(&self, name: &str, dims: &[u64]) -> Result<&TensorInfo> {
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
        Ok(info)
    }

    fn vector(&mut self, device: &Device, name: &str, len: usize) -> Result<Buffer> {
        let info = self.info(name, &[len as u64])?.clone();
        let data = self.gguf.read_tensor(self.source, &info)?;
        let mut out = vec![0f32; len];
        quant::dequantize_row(info.dtype, &data, &mut out)?;
        let buffer = device.buffer(len * 4)?;
        buffer.write_f32(0, &out);
        Ok(buffer)
    }

    /// Reads a weight matrix straight into device-visible memory.
    fn matrix(
        &mut self,
        device: &Device,
        name: &str,
        (rows, cols): (usize, usize),
    ) -> Result<Matrix> {
        let info = self.info(name, &[cols as u64, rows as u64])?.clone();
        let mut m = Matrix::new(device, Format::of(info.dtype)?, (rows, cols))?;
        let len =
            usize::try_from(info.byte_len()?).map_err(|_| LlmError::format("tensor too large"))?;
        if len != m.bytes() {
            return Err(LlmError::Shape(format!("{name}: {len} bytes")));
        }
        self.source
            .seek(SeekFrom::Start(self.gguf.data_offset + info.offset))?;
        self.source.read_exact(&mut m.buffer.bytes_mut()[..len])?;
        Ok(m)
    }
}

fn check_supported(c: &Config) -> Result<()> {
    let unsupported = |what: &str| Err(LlmError::Unsupported(format!("metal: {what}")));
    if c.arch != Arch::Qwen3
        || !c.qk_norm
        || c.qkv_bias
        || !matches!(c.rope_mode, RopeMode::Neox | RopeMode::Interleaved)
    {
        return unsupported("only the Qwen3 and Qwen3-VL layouts run on the GPU");
    }
    let group = c.n_heads / c.n_kv_heads;
    if c.head_dim != FLASH_HEAD_DIM || group > 8 || group * c.head_dim > 1024 {
        return unsupported("head shape");
    }
    if !c.hidden.is_multiple_of(256) || !c.ffn.is_multiple_of(256) {
        return unsupported("layer widths that are not whole 256-wide blocks");
    }
    Ok(())
}

impl MetalModel {
    pub fn load<R: Read + Seek>(
        gguf: &Gguf,
        config: &Config,
        source: &mut R,
        capacity: usize,
    ) -> Result<Self> {
        let c = config;
        check_supported(c)?;
        let device = Device::new()?;
        let kernels = Kernels::new(&device)?;
        let mut reader = TensorReader { gguf, source };
        let (q_width, kv_width) = (c.q_width(), c.kv_width());
        let mut layers = Vec::with_capacity(c.n_layers);
        for i in 0..c.n_layers {
            let name = |part: &str| format!("blk.{i}.{part}.weight");
            let q_norm = reader.vector(&device, &name("attn_q_norm"), c.head_dim)?;
            let k_norm = reader.vector(&device, &name("attn_k_norm"), c.head_dim)?;
            let qk_norm = device.buffer(2 * c.head_dim * 4)?;
            qk_norm.write(0, &q_norm.bytes()[..c.head_dim * 4]);
            qk_norm.write(c.head_dim * 4, &k_norm.bytes()[..c.head_dim * 4]);
            layers.push(Layer {
                attn_norm: reader.vector(&device, &name("attn_norm"), c.hidden)?,
                ffn_norm: reader.vector(&device, &name("ffn_norm"), c.hidden)?,
                qk_norm,
                wq: reader.matrix(&device, &name("attn_q"), (q_width, c.hidden))?,
                wk: reader.matrix(&device, &name("attn_k"), (kv_width, c.hidden))?,
                wv: reader.matrix(&device, &name("attn_v"), (kv_width, c.hidden))?,
                wo: reader.matrix(&device, &name("attn_output"), (c.hidden, q_width))?,
                gate: reader.matrix(&device, &name("ffn_gate"), (c.ffn, c.hidden))?,
                up: reader.matrix(&device, &name("ffn_up"), (c.ffn, c.hidden))?,
                down: reader.matrix(&device, &name("ffn_down"), (c.hidden, c.ffn))?,
            });
        }
        let embedding = reader.matrix(&device, "token_embd.weight", (c.vocab, c.hidden))?;
        let output = if gguf.tensor("output.weight").is_some() {
            Some(reader.matrix(&device, "output.weight", (c.vocab, c.hidden))?)
        } else {
            None
        };
        let output_norm = reader.vector(&device, "output_norm.weight", c.hidden)?;
        let work = Work::new(&device, c)?;
        let mut model = Self {
            partial: device.buffer(16)?,
            device,
            kernels,
            config: c.clone(),
            layers,
            embedding,
            output,
            output_norm,
            work,
            caches: Vec::new(),
            capacity: 0,
            tracing: false,
            trace: Vec::new(),
            gpu_seconds: 0.0,
        };
        model.ensure_capacity(capacity.max(1))?;
        Ok(model)
    }

    pub fn device_name(&self) -> &str {
        self.device.name()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// GPU time of every command buffer so far, in seconds.
    pub fn gpu_seconds(&self) -> f64 {
        self.gpu_seconds
    }

    /// Bytes of weights and cache held in GPU-visible memory.
    pub fn resident_bytes(&self) -> usize {
        let weights: usize = self
            .layers
            .iter()
            .flat_map(|l| [&l.wq, &l.wk, &l.wv, &l.wo, &l.gate, &l.up, &l.down])
            .chain([&self.embedding])
            .chain(&self.output)
            .map(Matrix::bytes)
            .sum();
        weights
            + self
                .caches
                .iter()
                .map(|c| c.keys.len() + c.values.len())
                .sum::<usize>()
    }

    /// Dequantises the embedding row of `token` on the CPU, reading the device copy in place.
    pub fn embed_row(&self, token: u32, out: &mut [f32]) -> Result<()> {
        let m = &self.embedding;
        let row = m.row_bytes();
        let at = token as usize * row;
        let bytes =
            m.buffer.bytes().get(at..at + row).ok_or_else(|| {
                LlmError::Shape(format!("token {token} is outside the vocabulary"))
            })?;
        quant::dequantize_row(m.format.dtype(), bytes, out)
    }

    pub fn trace_layers(&mut self, on: bool) {
        self.tracing = on;
    }

    pub fn take_layer_trace(&mut self) -> Vec<Vec<f32>> {
        std::mem::take(&mut self.trace)
    }

    /// Makes room for `positions` cached tokens. Growing drops what the cache held.
    pub fn ensure_capacity(&mut self, positions: usize) -> Result<()> {
        if positions <= self.capacity {
            return Ok(());
        }
        let c = &self.config;
        let capacity = positions.max(MIN_CAPACITY).next_power_of_two();
        let bytes = c.n_kv_heads * capacity * c.head_dim * 2;
        self.caches.clear();
        for _ in 0..c.n_layers {
            self.caches.push(Cache {
                keys: self.device.buffer(bytes)?,
                values: self.device.buffer(bytes)?,
            });
        }
        let chunks = capacity.div_ceil(ATTN_CHUNK);
        self.partial = self
            .device
            .buffer(SMALL_BATCH * c.n_heads * chunks * (c.head_dim + 2) * 4)?;
        self.capacity = capacity;
        Ok(())
    }

    /// The last row's logits of the last `run` that asked for them.
    pub fn logits(&self) -> &[f32] {
        self.work.logits.f32s(0, self.config.vocab)
    }

    /// The greedy pick over `logits()`, computed on the GPU.
    pub fn argmax(&self) -> u32 {
        let bytes = &self.work.pick.bytes()[..4];
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    }

    /// Runs `x` (`rows * hidden` floats, one rotation `(cos, sin)` per row) through every layer
    /// with the cache already holding `start` positions. With `want_logits`, the last row's
    /// logits and their argmax are left in `logits()` and `argmax()`. `deepstack[k]` is added to
    /// every row after layer `k`; `bidirectional` lets the rows see each other's later positions.
    pub fn run(
        &mut self,
        x: &[f32],
        rotations: &[(Vec<f32>, Vec<f32>)],
        deepstack: &[&[f32]],
        start: usize,
        (want_logits, bidirectional): (bool, bool),
    ) -> Result<()> {
        let c = &self.config;
        let hidden = c.hidden;
        let rows = rotations.len();
        if x.len() != rows * hidden || deepstack.iter().any(|d| d.len() != x.len()) {
            return Err(LlmError::Shape("metal: input rows disagree".into()));
        }
        if start + rows > self.capacity {
            return Err(LlmError::ContextFull {
                capacity: self.capacity,
            });
        }
        if bidirectional && rows > CHUNK {
            return Err(LlmError::Unsupported(format!(
                "metal: more than {CHUNK} bidirectional rows in one call"
            )));
        }
        let pairs = c.head_dim / 2;
        if self.tracing {
            self.trace.clear();
        }
        for first in (0..rows).step_by(CHUNK) {
            let t = CHUNK.min(rows - first);
            let last = first + t == rows;
            self.work
                .x
                .write_f32(0, &x[first * hidden..(first + t) * hidden]);
            let mut rot = Vec::with_capacity(t * 2 * pairs);
            for (cos, sin) in &rotations[first..first + t] {
                rot.extend_from_slice(&cos[..pairs]);
                rot.extend_from_slice(&sin[..pairs]);
            }
            self.work.rot.write_f32(0, &rot);
            for (k, d) in deepstack.iter().enumerate() {
                self.work
                    .deepstack
                    .write_f32(k * t * hidden * 4, &d[first * hidden..(first + t) * hidden]);
            }
            let mut commands = self.device.commands(false);
            self.record(
                &mut commands,
                (t, start + first),
                deepstack.len(),
                (want_logits && last, bidirectional),
            );
            let GpuTime(seconds) = commands.finish()?;
            self.gpu_seconds += seconds;
            if self.tracing && last {
                let all = self.work.trace.f32s(0, c.n_layers * hidden);
                self.trace = all.chunks_exact(hidden).map(<[f32]>::to_vec).collect();
            }
        }
        Ok(())
    }

    fn record(
        &self,
        r: &mut Commands<'_>,
        (t, start): (usize, usize),
        deepstack: usize,
        (logits, bidirectional): (bool, bool),
    ) {
        let c = &self.config;
        let k = &self.kernels;
        let w = &self.work;
        let (h, q_width, kv_width) = (c.hidden, c.q_width(), c.kv_width());
        for (index, layer) in self.layers.iter().enumerate() {
            let cache = &self.caches[index];
            k.rms_norm(
                r,
                at(&w.x),
                at(&layer.attn_norm),
                at(&w.normed),
                (h, c.rms_eps),
                (0, t),
            );
            r.barrier();
            k.matmul(
                r,
                &layer.wq,
                at(&w.normed),
                at(&w.q),
                t,
                (h, q_width),
                false,
            );
            k.matmul(
                r,
                &layer.wk,
                at(&w.normed),
                at(&w.k),
                t,
                (h, kv_width),
                false,
            );
            k.matmul(
                r,
                &layer.wv,
                at(&w.normed),
                at(&w.v),
                t,
                (h, kv_width),
                false,
            );
            r.barrier();
            k.qk_norm_rope(
                r,
                (at(&w.q), at(&w.k), at(&w.v)),
                (at(&layer.qk_norm), at(&w.rot)),
                (at(&cache.keys), at(&cache.values)),
                RopeShape {
                    n_heads: c.n_heads,
                    n_kv_heads: c.n_kv_heads,
                    head_dim: c.head_dim,
                    start,
                    tokens: t,
                    capacity: self.capacity,
                    eps: c.rms_eps,
                    adjacent: false,
                },
            );
            r.barrier();
            k.attention(
                r,
                at(&w.q),
                (at(&cache.keys), at(&cache.values)),
                (at(&self.partial), at(&w.attn)),
                AttnShape {
                    n_heads: c.n_heads,
                    n_kv_heads: c.n_kv_heads,
                    head_dim: c.head_dim,
                    start,
                    tokens: t,
                    capacity: self.capacity,
                    bidirectional,
                },
            );
            r.barrier();
            k.matmul(r, &layer.wo, at(&w.attn), at(&w.x), t, (q_width, h), true);
            r.barrier();
            k.rms_norm(
                r,
                at(&w.x),
                at(&layer.ffn_norm),
                at(&w.normed),
                (h, c.rms_eps),
                (0, t),
            );
            r.barrier();
            if Kernels::fused_glu(&layer.gate, &layer.up, t) {
                k.glu(
                    r,
                    (&layer.gate, &layer.up),
                    at(&w.normed),
                    at(&w.hidden),
                    t,
                    (h, c.ffn),
                );
            } else {
                k.matmul(
                    r,
                    &layer.gate,
                    at(&w.normed),
                    at(&w.gate),
                    t,
                    (h, c.ffn),
                    false,
                );
                k.matmul(r, &layer.up, at(&w.normed), at(&w.up), t, (h, c.ffn), false);
                r.barrier();
                k.swiglu(r, at(&w.gate), at(&w.up), at(&w.hidden), t * c.ffn);
            }
            r.barrier();
            k.matmul(r, &layer.down, at(&w.hidden), at(&w.x), t, (c.ffn, h), true);
            r.barrier();
            if index < deepstack {
                k.add_into(r, at(&w.x), at(&w.deepstack), t * h, index * t * h);
                r.barrier();
            }
            if self.tracing {
                k.copy_floats(r, (&w.x, (t - 1) * h * 4), (&w.trace, index * h * 4), h);
            }
        }
        if logits {
            k.rms_norm(
                r,
                at(&w.x),
                at(&self.output_norm),
                at(&w.normed),
                (h, c.rms_eps),
                (t - 1, 1),
            );
            r.barrier();
            let head = self.output.as_ref().unwrap_or(&self.embedding);
            k.matmul(
                r,
                head,
                at(&w.normed),
                at(&w.logits),
                1,
                (h, c.vocab),
                false,
            );
            r.barrier();
            k.argmax(r, at(&w.logits), at(&w.pick), c.vocab);
        }
    }
}

fn at(b: &Buffer) -> (&Buffer, usize) {
    (b, 0)
}

impl Work {
    fn new(device: &Device, c: &Config) -> Result<Self> {
        let floats = |n: usize| device.buffer(n * 4);
        let (q_width, kv_width) = (c.q_width(), c.kv_width());
        Ok(Self {
            x: floats(CHUNK * c.hidden)?,
            normed: floats(CHUNK * c.hidden)?,
            q: floats(CHUNK * q_width)?,
            k: floats(CHUNK * kv_width)?,
            v: floats(CHUNK * kv_width)?,
            attn: floats(CHUNK * q_width)?,
            gate: floats(CHUNK * c.ffn)?,
            up: floats(CHUNK * c.ffn)?,
            hidden: floats(CHUNK * c.ffn)?,
            rot: floats(CHUNK * c.head_dim)?,
            deepstack: floats(c.n_deepstack.max(1) * CHUNK * c.hidden)?,
            logits: floats(c.vocab)?,
            pick: device.buffer(8)?,
            trace: floats(c.n_layers * c.hidden)?,
        })
    }
}
