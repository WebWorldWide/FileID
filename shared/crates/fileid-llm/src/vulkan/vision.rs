// SPDX-License-Identifier: Apache-2.0
//! The vision towers on the GPU: Qwen3-VL, Qwen2.5-VL, Pixtral and Gemma 3's SigLIP. Weights are
//! uploaded once; every activation stays on the device from the patch embedding to the projected
//! image tokens. The host prepares the per-image inputs (patches in processing order, rotary
//! angles, position embeddings, attention windows) and reads back only the final embeddings.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::{Arc, Mutex};

use super::device::{Bindings, Buffer, Context, DescriptorPool, DeviceInfo, Kind, Recorder};
use super::kernels::VisionKernels;
use super::matrix::{Format, repack};
use crate::error::{LlmError, Result};
use crate::gguf::{GgmlType, Gguf};
use crate::quant;
use crate::vision::{Projector, SiglipConfig, VisionConfig};

/// Most tokens one image may have: one workgroup per row in the norms.
pub const MAX_TOKENS: usize = 65_535;
const MAX_HEAD_DIM: usize = 128;
const SHARED_BYTES: u32 = 28 << 10;
pub(super) const GEMM_TILE: usize = 128;
const ATTENTION_QUERIES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WeightFormat {
    F32,
    F16,
    Q8_0,
}

struct Part {
    rows: usize,
    first_row: usize,
    main: Buffer,
    aux: Buffer,
}

struct Linear {
    format: WeightFormat,
    rows: usize,
    cols: usize,
    parts: Vec<Part>,
    bias: Option<Buffer>,
}

/// A layer norm when it has a bias, an RMS norm otherwise.
struct Norm {
    w: Buffer,
    b: Option<Buffer>,
}

enum Ffn {
    Gelu {
        up: Linear,
        down: Linear,
    },
    Gated {
        gate: Linear,
        up: Linear,
        down: Linear,
    },
}

struct Block {
    ln1: Norm,
    qkv: Linear,
    out: Linear,
    ln2: Norm,
    ffn: Ffn,
}

struct Branch {
    layer: usize,
    norm: Norm,
    fc1: Linear,
    fc2: Linear,
}

enum Head {
    Qwen3 {
        post: Norm,
        mm0: Linear,
        mm2: Linear,
        deepstack: Vec<Branch>,
    },
    Qwen25 {
        post: Option<Norm>,
        mm0: Linear,
        mm2: Linear,
    },
    Pixtral {
        post: Option<Norm>,
        merge_norm: Norm,
        merger: Linear,
        mm1: Linear,
        mm2: Linear,
    },
    Siglip {
        post: Norm,
        pool: usize,
        grid: usize,
        soft: Norm,
        projection: Linear,
    },
}

#[derive(Debug, Clone, Copy)]
struct Shape {
    hidden: usize,
    heads: usize,
    head_dim: usize,
    ffn: usize,
    patch_pixels: usize,
    projection: usize,
    eps: f32,
    window_pattern: usize,
    /// `Some(adjacent)` when the tower rotates queries and keys.
    rope: Option<bool>,
}

/// What the host hands the GPU tower for one image.
pub struct TowerInput {
    /// Patch tokens, in the order the tower processes them.
    pub tokens: usize,
    /// `tokens * patch_pixels` floats.
    pub patches: Vec<f32>,
    /// `tokens * hidden` floats added after the patch embedding (Qwen3-VL).
    pub positions: Option<Vec<f32>>,
    /// `tokens * head_dim / 2` cosines, then as many sines.
    pub rotary: Option<Vec<f32>>,
    /// Per token, the `[start, end)` token range its windowed layers attend to.
    pub spans: Option<Vec<u32>>,
}

pub struct TowerOutput {
    pub main: Vec<f32>,
    pub deepstack: Vec<Vec<f32>>,
}

struct Work {
    capacity: usize,
    inputs: Buffer,
    readback: Buffer,
    patches: Buffer,
    x: Buffer,
    normed: Buffer,
    qkv: Buffer,
    attn: Buffer,
    wide_a: Buffer,
    wide_b: Buffer,
    rot: Buffer,
    spans: Buffer,
    out: Buffer,
}

/// Descriptor sets for one set of work buffers, made on first use.
struct Sets {
    pool: DescriptorPool,
    made: HashMap<Vec<u64>, Bindings>,
}

impl Sets {
    fn get(&mut self, buffers: &[&Buffer]) -> Result<Bindings> {
        let key: Vec<u64> = buffers.iter().map(|b| b.handle).collect();
        if let Some(set) = self.made.get(&key) {
            return Ok(*set);
        }
        let set = self.pool.bindings(buffers)?;
        self.made.insert(key, set);
        Ok(set)
    }
}

struct State {
    work: Work,
    sets: Sets,
}

pub struct VisionTower {
    ctx: Arc<Context>,
    kernels: VisionKernels,
    shape: Shape,
    patch: Linear,
    positions: Option<Buffer>,
    pre_norm: Option<Norm>,
    blocks: Vec<Block>,
    head: Head,
    img_break: Vec<f32>,
    state: Mutex<Option<State>>,
}

fn floats_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn groups(n: usize, per: usize) -> u32 {
    n.div_ceil(per) as u32
}

struct Loader<'a, R> {
    ctx: &'a Arc<Context>,
    gguf: &'a Gguf,
    source: &'a mut R,
}

impl<R: Read + Seek> Loader<'_, R> {
    fn has(&self, name: &str) -> bool {
        self.gguf.tensor(name).is_some()
    }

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
        let mut out = vec![0f32; dims.iter().product::<u64>() as usize];
        quant::dequantize_row(dtype, &data, &mut out)?;
        Ok(out)
    }

    fn buffer(&self, values: &[f32]) -> Result<Buffer> {
        let buffer = Buffer::new(self.ctx, values.len() * 4, Kind::Device)?;
        self.ctx.upload(&buffer, 0, &floats_bytes(values))?;
        Ok(buffer)
    }

    fn vector(&mut self, name: &str, len: usize) -> Result<Buffer> {
        let values = self.floats(name, &[len as u64])?;
        self.buffer(&values)
    }

    fn optional_vector(&mut self, name: &str, len: usize) -> Result<Option<Vec<f32>>> {
        if self.has(name) {
            Ok(Some(self.floats(name, &[len as u64])?))
        } else {
            Ok(None)
        }
    }

    fn layer_norm(&mut self, base: &str, width: usize) -> Result<Norm> {
        let w = floats_bytes(&self.floats(&format!("{base}.weight"), &[width as u64])?);
        let b = floats_bytes(&self.floats(&format!("{base}.bias"), &[width as u64])?);
        let (wb, bb) = (
            Buffer::new(self.ctx, w.len(), Kind::Device)?,
            Buffer::new(self.ctx, b.len(), Kind::Device)?,
        );
        self.ctx.upload_all(&[(&wb, &w), (&bb, &b)])?;
        Ok(Norm { w: wb, b: Some(bb) })
    }

    fn rms_norm(&mut self, name: &str, width: usize) -> Result<Norm> {
        Ok(Norm {
            w: self.vector(name, width)?,
            b: None,
        })
    }

    fn optional_rms_norm(&mut self, name: &str, width: usize) -> Result<Option<Norm>> {
        if self.has(name) {
            Ok(Some(self.rms_norm(name, width)?))
        } else {
            Ok(None)
        }
    }

    /// `base.weight` (rows x cols) with `base.bias` if the file has one.
    fn linear(&mut self, base: &str, rows: usize, cols: usize) -> Result<Linear> {
        let (dtype, data) = self.raw(&format!("{base}.weight"), &[cols as u64, rows as u64])?;
        let bias = self.optional_vector(&format!("{base}.bias"), rows)?;
        self.upload(dtype, (rows, cols), data, bias)
    }

    fn required_bias(&mut self, base: &str, rows: usize, cols: usize) -> Result<Linear> {
        if !self.has(&format!("{base}.bias")) {
            return Err(LlmError::Missing(format!("{base}.bias")));
        }
        self.linear(base, rows, cols)
    }

    /// Several `width x cols` projections stacked into one matrix, rows in the order given.
    fn stacked(&mut self, bases: &[String], width: usize, cols: usize) -> Result<Linear> {
        let mut parts = Vec::with_capacity(bases.len());
        for base in bases {
            parts.push(self.raw(&format!("{base}.weight"), &[cols as u64, width as u64])?);
        }
        let rows = width * bases.len();
        let same = parts.iter().all(|(t, _)| *t == parts[0].0);
        let (dtype, data) = if same {
            (
                parts[0].0,
                parts.iter().flat_map(|(_, d)| d.iter().copied()).collect(),
            )
        } else {
            let mut values = vec![0f32; rows * cols];
            for ((dtype, data), dst) in parts.iter().zip(values.chunks_exact_mut(width * cols)) {
                quant::dequantize_row(*dtype, data, dst)?;
            }
            (GgmlType::F32, floats_bytes(&values))
        };
        let biases: Vec<Option<Vec<f32>>> = bases
            .iter()
            .map(|base| self.optional_vector(&format!("{base}.bias"), width))
            .collect::<Result<_>>()?;
        let bias = match biases.iter().filter(|b| b.is_some()).count() {
            0 => None,
            n if n == bases.len() => Some(biases.into_iter().flatten().flatten().collect()),
            _ => {
                return Err(LlmError::Unsupported(
                    "vulkan: some but not all stacked projections have a bias".into(),
                ));
            }
        };
        self.upload(dtype, (rows, cols), data, bias)
    }

    fn f32_linear(
        &self,
        (rows, cols): (usize, usize),
        values: &[f32],
        bias: Option<Vec<f32>>,
    ) -> Result<Linear> {
        self.upload(GgmlType::F32, (rows, cols), floats_bytes(values), bias)
    }

    fn upload(
        &self,
        dtype: GgmlType,
        (rows, cols): (usize, usize),
        data: Vec<u8>,
        bias: Option<Vec<f32>>,
    ) -> Result<Linear> {
        let (format, data) = match dtype {
            GgmlType::F32 => (WeightFormat::F32, data),
            GgmlType::F16 => (WeightFormat::F16, data),
            GgmlType::Q8_0 if cols.is_multiple_of(32) => (WeightFormat::Q8_0, data),
            other => {
                let mut values = vec![0f32; rows * cols];
                let row_bytes = other.row_bytes(cols)?;
                if data.len() != rows * row_bytes {
                    return Err(LlmError::Shape(
                        "weight bytes do not match the shape".into(),
                    ));
                }
                for (src, dst) in data
                    .chunks_exact(row_bytes)
                    .zip(values.chunks_exact_mut(cols))
                {
                    quant::dequantize_row(other, src, dst)?;
                }
                (WeightFormat::F32, floats_bytes(&values))
            }
        };
        let (file_row, stored_row) = match format {
            WeightFormat::F32 => (cols * 4, cols * 4),
            WeightFormat::F16 => (cols * 2, cols * 2),
            WeightFormat::Q8_0 => (cols / 32 * 34, cols),
        };
        if data.len() != rows * file_row || bias.as_ref().is_some_and(|b| b.len() != rows) {
            return Err(LlmError::Shape(
                "weight bytes do not match the shape".into(),
            ));
        }
        let limit = (self.ctx.info().max_storage_buffer_range as usize).min(256 << 20);
        let mut per_part = (limit / stored_row.max(1)).clamp(1, 65_535 * GEMM_TILE);
        if format == WeightFormat::F16 && !cols.is_multiple_of(2) && per_part > 1 {
            per_part -= per_part % 2;
        }
        let mut parts = Vec::new();
        let mut contents = Vec::new();
        let mut first = 0;
        while first < rows {
            let count = per_part.min(rows - first);
            let slice = &data[first * file_row..(first + count) * file_row];
            let (mut main, aux) = match format {
                WeightFormat::Q8_0 => repack(Format::Q8_0, cols, count, slice),
                _ => (slice.to_vec(), Vec::new()),
            };
            main.resize(main.len().next_multiple_of(4), 0);
            parts.push(Part {
                rows: count,
                first_row: first,
                main: Buffer::new(self.ctx, main.len(), Kind::Device)?,
                aux: Buffer::new(self.ctx, aux.len().max(16), Kind::Device)?,
            });
            contents.push((main, aux));
            first += count;
        }
        let bias = match bias {
            Some(values) => Some((
                Buffer::new(self.ctx, values.len() * 4, Kind::Device)?,
                floats_bytes(&values),
            )),
            None => None,
        };
        let mut items: Vec<(&Buffer, &[u8])> = Vec::new();
        for (part, (main, aux)) in parts.iter().zip(&contents) {
            items.push((&part.main, main));
            if !aux.is_empty() {
                items.push((&part.aux, aux));
            }
        }
        if let Some((buffer, values)) = &bias {
            items.push((buffer, values));
        }
        self.ctx.upload_all(&items)?;
        drop(items);
        let bias = bias.map(|(buffer, _)| buffer);
        Ok(Linear {
            format,
            rows,
            cols,
            parts,
            bias,
        })
    }
}

fn check_device(ctx: &Context, head_dim: usize) -> Result<()> {
    let info = ctx.info();
    if info.max_compute_invocations < 256 || info.max_shared_memory < SHARED_BYTES {
        return Err(LlmError::Unsupported(
            "vulkan: device limits too small for the vision tower".into(),
        ));
    }
    if head_dim > MAX_HEAD_DIM || !head_dim.is_multiple_of(4) {
        return Err(LlmError::Unsupported(format!(
            "vulkan: vision head size {head_dim}"
        )));
    }
    Ok(())
}

impl VisionTower {
    /// A Qwen3-VL, Qwen2.5-VL or Pixtral tower.
    pub fn load_qwen<R: Read + Seek>(
        ctx: Arc<Context>,
        gguf: &Gguf,
        source: &mut R,
        c: &VisionConfig,
    ) -> Result<Self> {
        check_device(&ctx, c.head_dim)?;
        let kernels = VisionKernels::new(&ctx)?;
        let mut l = Loader {
            ctx: &ctx,
            gguf,
            source,
        };
        let (hidden, ps) = (c.hidden, c.patch_size);
        let kernel = [ps as u64, ps as u64, 3, hidden as u64];
        let mut summed = l.floats("v.patch_embd.weight", &kernel)?;
        if c.projector == Projector::Qwen3 || l.has("v.patch_embd.weight.1") {
            let second = l.floats("v.patch_embd.weight.1", &kernel)?;
            summed.iter_mut().zip(&second).for_each(|(a, b)| *a += b);
        }
        let merged = hidden * 4;
        let shape = Shape {
            hidden,
            heads: c.n_heads,
            head_dim: c.head_dim,
            ffn: c.ffn,
            patch_pixels: c.patch_pixels(),
            projection: c.projection_dim,
            eps: c.eps,
            window_pattern: c.window_pattern,
            rope: Some(c.projector == Projector::Pixtral),
        };
        let mut img_break = Vec::new();
        let (patch, pre_norm, blocks, head) = if c.projector == Projector::Qwen3 {
            let bias = l.floats("v.patch_embd.bias", &[hidden as u64])?;
            let patch = l.f32_linear((hidden, c.patch_pixels()), &summed, Some(bias))?;
            let pre_norm = if l.has("v.pre_ln.weight") {
                Some(l.layer_norm("v.pre_ln", hidden)?)
            } else {
                None
            };
            let blocks = (0..c.n_layers)
                .map(|i| {
                    let b = |part: &str| format!("v.blk.{i}.{part}");
                    Ok(Block {
                        ln1: l.layer_norm(&b("ln1"), hidden)?,
                        qkv: l.required_bias(&b("attn_qkv"), 3 * hidden, hidden)?,
                        out: l.required_bias(&b("attn_out"), hidden, hidden)?,
                        ln2: l.layer_norm(&b("ln2"), hidden)?,
                        ffn: Ffn::Gelu {
                            up: l.required_bias(&b("ffn_up"), c.ffn, hidden)?,
                            down: l.required_bias(&b("ffn_down"), hidden, c.ffn)?,
                        },
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            let post = l.layer_norm("v.post_ln", hidden)?;
            let mm0 = l.required_bias("mm.0", merged, merged)?;
            let mm2 = l.required_bias("mm.2", c.projection_dim, merged)?;
            let deepstack = c
                .deepstack_layers
                .iter()
                .map(|layer| {
                    let base = format!("v.deepstack.{layer}");
                    Ok(Branch {
                        layer: *layer,
                        norm: l.layer_norm(&format!("{base}.norm"), merged)?,
                        fc1: l.required_bias(&format!("{base}.fc1"), merged, merged)?,
                        fc2: l.required_bias(&format!("{base}.fc2"), c.projection_dim, merged)?,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            let head = Head::Qwen3 {
                post,
                mm0,
                mm2,
                deepstack,
            };
            (patch, pre_norm, blocks, head)
        } else {
            let patch = l.f32_linear((hidden, c.patch_pixels()), &summed, None)?;
            let pre_norm = l.optional_rms_norm("v.pre_ln.weight", hidden)?;
            let post = l.optional_rms_norm("v.post_ln.weight", hidden)?;
            let blocks = (0..c.n_layers)
                .map(|i| {
                    let b = |part: &str| format!("v.blk.{i}.{part}");
                    let qkv = ["q", "k", "v"].map(|p| b(&format!("attn_{p}")));
                    Ok(Block {
                        ln1: l.rms_norm(&b("ln1.weight"), hidden)?,
                        qkv: l.stacked(&qkv, hidden, hidden)?,
                        out: l.linear(&b("attn_out"), hidden, hidden)?,
                        ln2: l.rms_norm(&b("ln2.weight"), hidden)?,
                        ffn: Ffn::Gated {
                            gate: l.linear(&b("ffn_gate"), c.ffn, hidden)?,
                            up: l.linear(&b("ffn_up"), c.ffn, hidden)?,
                            down: l.linear(&b("ffn_down"), hidden, c.ffn)?,
                        },
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            let head = if c.projector == Projector::Qwen25 {
                Head::Qwen25 {
                    post,
                    mm0: l.linear("mm.0", merged, merged)?,
                    mm2: l.linear("mm.2", c.projection_dim, merged)?,
                }
            } else {
                let (dtype, data) =
                    l.raw("mm.patch_merger.weight", &[merged as u64, hidden as u64])?;
                let mut values = vec![0f32; hidden * merged];
                quant::dequantize_row(dtype, &data, &mut values)?;
                // The CPU unfolds each 2x2 unit channel-major; here the unit's four patch rows
                // sit next to each other, so the columns are reordered to match.
                let mut permuted = vec![0f32; hidden * merged];
                for (dst, src) in permuted
                    .chunks_exact_mut(merged)
                    .zip(values.chunks_exact(merged))
                {
                    for ch in 0..hidden {
                        for k in 0..4 {
                            dst[k * hidden + ch] = src[ch * 4 + k];
                        }
                    }
                }
                let bias = l.optional_vector("mm.patch_merger.bias", hidden)?;
                img_break = l.floats("v.token_embd.img_break", &[c.projection_dim as u64])?;
                Head::Pixtral {
                    post,
                    merge_norm: l.rms_norm("mm.input_norm.weight", hidden)?,
                    merger: l.f32_linear((hidden, merged), &permuted, bias)?,
                    mm1: l.linear("mm.1", c.projection_dim, hidden)?,
                    mm2: l.linear("mm.2", c.projection_dim, c.projection_dim)?,
                }
            };
            (patch, pre_norm, blocks, head)
        };
        Ok(Self {
            ctx,
            kernels,
            shape,
            patch,
            positions: None,
            pre_norm,
            blocks,
            head,
            img_break,
            state: Mutex::new(None),
        })
    }

    /// Gemma 3's SigLIP tower with its pooling projector.
    pub fn load_siglip<R: Read + Seek>(
        ctx: Arc<Context>,
        gguf: &Gguf,
        source: &mut R,
        c: &SiglipConfig,
    ) -> Result<Self> {
        check_device(&ctx, c.head_dim)?;
        if c.grid() * c.grid() > MAX_TOKENS {
            return Err(LlmError::Unsupported("vulkan: too many patches".into()));
        }
        let kernels = VisionKernels::new(&ctx)?;
        let mut l = Loader {
            ctx: &ctx,
            gguf,
            source,
        };
        let hidden = c.hidden;
        let (dtype, data) = l.raw(
            "v.patch_embd.weight",
            &[c.patch_size as u64, c.patch_size as u64, 3, hidden as u64],
        )?;
        let bias = l.floats("v.patch_embd.bias", &[hidden as u64])?;
        let patch = l.upload(dtype, (hidden, c.patch_pixels()), data, Some(bias))?;
        let positions = l.floats(
            "v.position_embd.weight",
            &[hidden as u64, (c.grid() * c.grid()) as u64],
        )?;
        let positions = l.buffer(&positions)?;
        let swapped = gguf
            .tensor("v.blk.0.ffn_up.weight")
            .is_some_and(|t| t.dims.first() != Some(&(hidden as u64)));
        let (up_name, down_name) = if swapped {
            ("ffn_down", "ffn_up")
        } else {
            ("ffn_up", "ffn_down")
        };
        let blocks = (0..c.n_layers)
            .map(|i| {
                let b = |part: &str| format!("v.blk.{i}.{part}");
                let qkv = ["q", "k", "v"].map(|p| b(&format!("attn_{p}")));
                Ok(Block {
                    ln1: l.layer_norm(&b("ln1"), hidden)?,
                    qkv: l.stacked(&qkv, hidden, hidden)?,
                    out: l.required_bias(&b("attn_out"), hidden, hidden)?,
                    ln2: l.layer_norm(&b("ln2"), hidden)?,
                    ffn: Ffn::Gelu {
                        up: l.required_bias(&b(up_name), c.ffn, hidden)?,
                        down: l.required_bias(&b(down_name), hidden, c.ffn)?,
                    },
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let post = l.layer_norm("v.post_ln", hidden)?;
        let soft = l.rms_norm("mm.soft_emb_norm.weight", hidden)?;
        let (dtype, data) = l.raw(
            "mm.input_projection.weight",
            &[c.projection_dim as u64, hidden as u64],
        )?;
        let mut values = vec![0f32; hidden * c.projection_dim];
        quant::dequantize_row(dtype, &data, &mut values)?;
        let mut flipped = vec![0f32; values.len()];
        for i in 0..hidden {
            for o in 0..c.projection_dim {
                flipped[o * hidden + i] = values[i * c.projection_dim + o];
            }
        }
        let projection = l.f32_linear((c.projection_dim, hidden), &flipped, None)?;
        Ok(Self {
            ctx,
            kernels,
            shape: Shape {
                hidden,
                heads: c.n_heads,
                head_dim: c.head_dim,
                ffn: c.ffn,
                patch_pixels: c.patch_pixels(),
                projection: c.projection_dim,
                eps: c.eps,
                window_pattern: 0,
                rope: None,
            },
            patch,
            positions: Some(positions),
            pre_norm: None,
            blocks,
            head: Head::Siglip {
                post,
                pool: c.pool,
                grid: c.grid(),
                soft,
                projection,
            },
            img_break: Vec::new(),
            state: Mutex::new(None),
        })
    }

    pub fn info(&self) -> &DeviceInfo {
        self.ctx.info()
    }

    /// Pixtral's row-break embedding, appended by the host after every row but the last.
    pub fn img_break(&self) -> &[f32] {
        &self.img_break
    }

    fn linears(&self) -> Vec<&Linear> {
        let mut all = vec![&self.patch];
        for b in &self.blocks {
            all.extend([&b.qkv, &b.out]);
            match &b.ffn {
                Ffn::Gelu { up, down } => all.extend([up, down]),
                Ffn::Gated { gate, up, down } => all.extend([gate, up, down]),
            }
        }
        match &self.head {
            Head::Qwen3 {
                mm0,
                mm2,
                deepstack,
                ..
            } => {
                all.extend([mm0, mm2]);
                for d in deepstack {
                    all.extend([&d.fc1, &d.fc2]);
                }
            }
            Head::Qwen25 { mm0, mm2, .. } => all.extend([mm0, mm2]),
            Head::Pixtral {
                merger, mm1, mm2, ..
            } => all.extend([merger, mm1, mm2]),
            Head::Siglip { projection, .. } => all.push(projection),
        }
        all
    }

    fn output_floats(&self, tokens: usize) -> usize {
        let s = &self.shape;
        match &self.head {
            Head::Qwen3 { deepstack, .. } => tokens / 4 * s.projection * (1 + deepstack.len()),
            Head::Qwen25 { .. } | Head::Pixtral { .. } => tokens / 4 * s.projection,
            Head::Siglip { pool, grid, .. } => (grid / pool).pow(2) * s.projection,
        }
    }

    fn new_state(&self, capacity: usize) -> Result<State> {
        let s = &self.shape;
        let ctx = &self.ctx;
        let device = |floats: usize| Buffer::new(ctx, floats.max(4) * 4, Kind::Device);
        let wide = capacity * s.ffn.max(s.hidden);
        let input_floats = capacity * (s.patch_pixels + s.hidden + s.head_dim + 2) + 64;
        let out = self.output_floats(capacity).max(capacity * s.projection);
        let work = Work {
            capacity,
            inputs: Buffer::new(ctx, input_floats * 4, Kind::Upload)?,
            readback: Buffer::new(ctx, out * 4, Kind::Readback)?,
            patches: device(capacity * s.patch_pixels)?,
            x: device(capacity * s.hidden)?,
            normed: device(capacity * s.hidden)?,
            qkv: device(capacity * 3 * s.hidden)?,
            attn: device(capacity * s.hidden)?,
            wide_a: device(wide)?,
            wide_b: device(wide)?,
            rot: device(capacity * s.head_dim)?,
            spans: device(capacity * 2)?,
            out: device(out)?,
        };
        let parts: usize = self.linears().iter().map(|l| l.parts.len()).sum();
        let sets = Sets {
            pool: DescriptorPool::new(ctx, (64 + self.blocks.len() * 24 + parts) as u32)?,
            made: HashMap::new(),
        };
        Ok(State { work, sets })
    }

    pub fn encode(&self, input: &TowerInput) -> Result<TowerOutput> {
        let s = self.shape;
        let n = input.tokens;
        let pairs = s.head_dim / 2;
        let bad = |what: &str| Err(LlmError::Shape(format!("vulkan vision input: {what}")));
        if n == 0 || n > MAX_TOKENS || !n.is_multiple_of(4) {
            return bad("token count");
        }
        if input.patches.len() != n * s.patch_pixels
            || input
                .positions
                .as_ref()
                .is_some_and(|p| p.len() != n * s.hidden)
            || input
                .rotary
                .as_ref()
                .is_some_and(|r| r.len() != 2 * n * pairs)
            || input.rotary.is_some() != s.rope.is_some()
            || input.spans.as_ref().is_some_and(|w| {
                w.len() != 2 * n || w.chunks_exact(2).any(|p| p[0] > p[1] || p[1] as usize > n)
            })
            || (s.window_pattern > 0) != input.spans.is_some()
        {
            return bad("sizes");
        }
        if let Head::Siglip { grid, .. } = &self.head
            && n != grid * grid
        {
            return bad("patch grid");
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_none_or(|st| st.work.capacity < n) {
            *guard = None;
            *guard = Some(self.new_state(n.next_multiple_of(256).min(MAX_TOKENS))?);
        }
        let State { work, sets } = guard.as_mut().expect("state allocated");

        let mut offset = 0;
        let mut place = |values: &[f32]| {
            let at = offset;
            work.inputs.write(at, &floats_bytes(values));
            offset = (at + values.len() * 4).next_multiple_of(16);
            (at, values.len() * 4)
        };
        let patches = place(&input.patches);
        let positions = input.positions.as_deref().map(&mut place);
        let rotary = input.rotary.as_deref().map(&mut place);
        let spans: Option<Vec<f32>> = input
            .spans
            .as_ref()
            .map(|w| w.iter().map(|v| f32::from_bits(*v)).collect());
        let spans = spans.as_deref().map(&mut place);

        let w = &*work;
        self.ctx.run(|r| {
            r.copy(&w.inputs, patches.0, &w.patches, 0, patches.1);
            if let Some((at, len)) = rotary {
                r.copy(&w.inputs, at, &w.rot, 0, len);
            }
            if let Some((at, len)) = spans {
                r.copy(&w.inputs, at, &w.spans, 0, len);
            }
            let added = match (positions, &self.positions) {
                (Some((at, len)), _) => {
                    r.copy(&w.inputs, at, &w.x, 0, len);
                    true
                }
                (None, Some(constant)) => {
                    r.copy(constant, 0, &w.x, 0, n * s.hidden * 4);
                    true
                }
                (None, None) => false,
            };
            self.gemm(
                r,
                sets,
                &self.patch,
                (&w.patches, n),
                (&w.x, s.hidden, 0),
                added,
            )?;
            if let Some(norm) = &self.pre_norm {
                self.norm(r, sets, norm, (&w.x, &w.normed), n, s.hidden)?;
                r.copy(&w.normed, 0, &w.x, 0, n * s.hidden * 4);
            }
            Ok(())
        })?;
        for index in 0..self.blocks.len() {
            self.ctx.run(|r| self.block(r, sets, w, index, n))?;
        }
        let out_floats = self.output_floats(n);
        self.ctx.run(|r| {
            self.head(r, sets, w, n)?;
            r.copy(&w.out, 0, &w.readback, 0, out_floats * 4);
            Ok(())
        })?;
        let mut bytes = vec![0u8; out_floats * 4];
        w.readback.read(0, &mut bytes);
        let all: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        let per = match &self.head {
            Head::Qwen3 { deepstack, .. } => out_floats / (1 + deepstack.len()),
            _ => out_floats,
        };
        let mut chunks = all.chunks_exact(per).map(<[f32]>::to_vec);
        let main = chunks.next().unwrap_or_default();
        Ok(TowerOutput {
            main,
            deepstack: chunks.collect(),
        })
    }

    fn block(
        &self,
        r: &mut Recorder<'_>,
        sets: &mut Sets,
        w: &Work,
        index: usize,
        n: usize,
    ) -> Result<()> {
        let s = &self.shape;
        let h = s.hidden;
        let b = &self.blocks[index];
        self.norm(r, sets, &b.ln1, (&w.x, &w.normed), n, h)?;
        self.gemm(r, sets, &b.qkv, (&w.normed, n), (&w.qkv, 3 * h, 0), false)?;
        if let Some(adjacent) = s.rope {
            let set = sets.get(&[&w.qkv, &w.rot])?;
            r.dispatch(
                &self.kernels.rope,
                set,
                &[
                    n as u32,
                    s.heads as u32,
                    s.head_dim as u32,
                    (3 * h) as u32,
                    0,
                    h as u32,
                    u32::from(adjacent),
                ],
                [groups(s.heads * s.head_dim / 2, 64), n as u32, 1],
            );
            r.barrier();
        }
        let windowed = s.window_pattern > 0 && !(index + 1).is_multiple_of(s.window_pattern);
        let set = sets.get(&[&w.qkv, &w.attn, &w.spans])?;
        let scale = 1.0f32 / (s.head_dim as f32).sqrt();
        r.dispatch(
            &self.kernels.attention,
            set,
            &[
                n as u32,
                s.head_dim as u32,
                (3 * h) as u32,
                0,
                h as u32,
                (2 * h) as u32,
                h as u32,
                scale.to_bits(),
                u32::from(windowed),
            ],
            [groups(n, ATTENTION_QUERIES), s.heads as u32, 1],
        );
        r.barrier();
        self.gemm(r, sets, &b.out, (&w.attn, n), (&w.x, h, 0), true)?;
        self.norm(r, sets, &b.ln2, (&w.x, &w.normed), n, h)?;
        match &b.ffn {
            Ffn::Gelu { up, down } => {
                self.gemm(r, sets, up, (&w.normed, n), (&w.wide_a, s.ffn, 0), false)?;
                self.gelu(r, sets, &w.wide_a, n, s.ffn)?;
                self.gemm(r, sets, down, (&w.wide_a, n), (&w.x, h, 0), true)?;
            }
            Ffn::Gated { gate, up, down } => {
                self.gemm(r, sets, gate, (&w.normed, n), (&w.wide_a, s.ffn, 0), false)?;
                self.gemm(r, sets, up, (&w.normed, n), (&w.wide_b, s.ffn, 0), false)?;
                let set = sets.get(&[&w.wide_a, &w.wide_b])?;
                r.dispatch(
                    &self.kernels.act,
                    set,
                    &[s.ffn as u32, 1],
                    [groups(s.ffn, 256), n as u32, 1],
                );
                r.barrier();
                self.gemm(r, sets, down, (&w.wide_a, n), (&w.x, h, 0), true)?;
            }
        }
        if let Head::Qwen3 { deepstack, .. } = &self.head
            && let Some((k, branch)) = deepstack.iter().enumerate().find(|(_, d)| d.layer == index)
        {
            let (units, merged) = (n / 4, 4 * h);
            self.norm(r, sets, &branch.norm, (&w.x, &w.normed), units, merged)?;
            self.gemm(
                r,
                sets,
                &branch.fc1,
                (&w.normed, units),
                (&w.wide_a, merged, 0),
                false,
            )?;
            self.gelu(r, sets, &w.wide_a, units, merged)?;
            let base = (k + 1) * units * s.projection;
            self.gemm(
                r,
                sets,
                &branch.fc2,
                (&w.wide_a, units),
                (&w.out, s.projection, base),
                false,
            )?;
        }
        Ok(())
    }

    fn head(&self, r: &mut Recorder<'_>, sets: &mut Sets, w: &Work, n: usize) -> Result<()> {
        let s = &self.shape;
        let (h, units, proj) = (s.hidden, n / 4, s.projection);
        match &self.head {
            Head::Qwen3 { post, mm0, mm2, .. } => {
                self.norm(r, sets, post, (&w.x, &w.normed), n, h)?;
                self.merger_mlp(r, sets, w, (mm0, mm2), &w.normed, units)?;
            }
            Head::Qwen25 { post, mm0, mm2 } => {
                let src = match post {
                    Some(norm) => {
                        self.norm(r, sets, norm, (&w.x, &w.normed), n, h)?;
                        &w.normed
                    }
                    None => &w.x,
                };
                self.merger_mlp(r, sets, w, (mm0, mm2), src, units)?;
            }
            Head::Pixtral {
                post,
                merge_norm,
                merger,
                mm1,
                mm2,
            } => {
                let src = match post {
                    Some(norm) => {
                        self.norm(r, sets, norm, (&w.x, &w.normed), n, h)?;
                        &w.normed
                    }
                    None => &w.x,
                };
                self.norm(r, sets, merge_norm, (src, &w.attn), n, h)?;
                self.gemm(r, sets, merger, (&w.attn, units), (&w.wide_a, h, 0), false)?;
                self.gemm(
                    r,
                    sets,
                    mm1,
                    (&w.wide_a, units),
                    (&w.wide_b, proj, 0),
                    false,
                )?;
                self.gelu(r, sets, &w.wide_b, units, proj)?;
                self.gemm(r, sets, mm2, (&w.wide_b, units), (&w.out, proj, 0), false)?;
            }
            Head::Siglip {
                post,
                pool,
                grid,
                soft,
                projection,
            } => {
                self.norm(r, sets, post, (&w.x, &w.normed), n, h)?;
                let pooled = (grid / pool).pow(2);
                let set = sets.get(&[&w.normed, &w.attn])?;
                r.dispatch(
                    &self.kernels.pool,
                    set,
                    &[h as u32, *grid as u32, *pool as u32],
                    [groups(h, 256), pooled as u32, 1],
                );
                r.barrier();
                self.norm(r, sets, soft, (&w.attn, &w.x), pooled, h)?;
                self.gemm(
                    r,
                    sets,
                    projection,
                    (&w.x, pooled),
                    (&w.out, proj, 0),
                    false,
                )?;
            }
        }
        Ok(())
    }

    fn merger_mlp(
        &self,
        r: &mut Recorder<'_>,
        sets: &mut Sets,
        w: &Work,
        (first, second): (&Linear, &Linear),
        src: &Buffer,
        units: usize,
    ) -> Result<()> {
        let s = &self.shape;
        self.gemm(
            r,
            sets,
            first,
            (src, units),
            (&w.wide_a, first.rows, 0),
            false,
        )?;
        self.gelu(r, sets, &w.wide_a, units, first.rows)?;
        self.gemm(
            r,
            sets,
            second,
            (&w.wide_a, units),
            (&w.out, s.projection, 0),
            false,
        )
    }

    fn gelu(
        &self,
        r: &mut Recorder<'_>,
        sets: &mut Sets,
        buffer: &Buffer,
        rows: usize,
        cols: usize,
    ) -> Result<()> {
        let set = sets.get(&[buffer])?;
        r.dispatch(
            &self.kernels.act,
            set,
            &[cols as u32, 0],
            [groups(cols, 256), rows as u32, 1],
        );
        r.barrier();
        Ok(())
    }

    fn norm(
        &self,
        r: &mut Recorder<'_>,
        sets: &mut Sets,
        norm: &Norm,
        (src, dst): (&Buffer, &Buffer),
        rows: usize,
        width: usize,
    ) -> Result<()> {
        let eps = self.shape.eps.to_bits();
        match &norm.b {
            Some(bias) => {
                let set = sets.get(&[src, &norm.w, bias, dst])?;
                r.dispatch(
                    &self.kernels.layernorm,
                    set,
                    &[width as u32, eps],
                    [rows as u32, 1, 1],
                );
            }
            None => {
                let set = sets.get(&[src, &norm.w, dst])?;
                r.dispatch(
                    &self.kernels.rmsnorm,
                    set,
                    &[width as u32, eps, 0, 0],
                    [rows as u32, 1, 1],
                );
            }
        }
        r.barrier();
        Ok(())
    }

    /// `out[t][base + row] (+)= lin[row] . x[t] + bias[row]` for `tokens` rows of `x`, the
    /// output rows `stride` floats apart.
    #[allow(clippy::too_many_arguments)]
    fn gemm(
        &self,
        r: &mut Recorder<'_>,
        sets: &mut Sets,
        lin: &Linear,
        (x, tokens): (&Buffer, usize),
        (out, stride, base): (&Buffer, usize, usize),
        accumulate: bool,
    ) -> Result<()> {
        let pipeline = match lin.format {
            WeightFormat::F32 => &self.kernels.gemm_f32,
            WeightFormat::F16 => &self.kernels.gemm_f16,
            WeightFormat::Q8_0 => &self.kernels.gemm_q8_0,
        };
        let bias = lin.bias.as_ref().unwrap_or(x);
        for part in &lin.parts {
            let set = sets.get(&[&part.main, &part.aux, x, out, bias])?;
            let flags = u32::from(accumulate) | if lin.bias.is_some() { 2 } else { 0 };
            r.dispatch(
                pipeline,
                set,
                &[
                    part.rows as u32,
                    lin.cols as u32,
                    tokens as u32,
                    stride as u32,
                    (base + part.first_row) as u32,
                    flags,
                    part.first_row as u32,
                ],
                [groups(part.rows, GEMM_TILE), groups(tokens, GEMM_TILE), 1],
            );
        }
        r.barrier();
        Ok(())
    }
}
