// SPDX-License-Identifier: Apache-2.0
//! The Gemma 3 vision tower: a SigLIP transformer over 14-pixel patches, average pooling of the
//! patch grid, an RMS norm and a linear projection into the language model's width.

use std::io::{Read, Seek};
use std::sync::Arc;

use super::attention::attend_all_llama;
use super::image::{Preprocessed, RgbImage, fit_on_black};
use super::math::{gelu_in_place, layer_norm_rows, layer_norm_rows_llama};
use super::resample::Filter;
use crate::error::{LlmError, Result};
use crate::gguf::{GgmlType, Gguf, MetaValue};
use crate::kernel::{F16Matrix, Isa, Pool};
use crate::model::rms_norm;
use crate::quant;
use crate::vulkan::{Context, DeviceInfo, TowerInput, VisionTower};

const MAX_LAYERS: usize = 256;
const MAX_WIDTH: usize = 16_384;

#[derive(Debug, Clone, PartialEq)]
pub struct SiglipConfig {
    pub n_layers: usize,
    pub hidden: usize,
    pub n_heads: usize,
    pub head_dim: usize,
    pub ffn: usize,
    pub patch_size: usize,
    pub image_size: usize,
    /// Patches per output token along one side.
    pub pool: usize,
    pub projection_dim: usize,
    pub eps: f32,
    pub mean: [f32; 3],
    pub std: [f32; 3],
}

impl SiglipConfig {
    pub fn from_gguf(gguf: &Gguf) -> Result<Self> {
        let text = |key: &str| gguf.meta(key).and_then(MetaValue::as_str);
        if text("general.architecture") != Some("clip") {
            return Err(LlmError::Unsupported(
                "not a projector file (general.architecture is not clip)".into(),
            ));
        }
        if text("clip.projector_type") != Some("gemma3") {
            return Err(LlmError::Unsupported("projector type is not gemma3".into()));
        }
        let uint = |key: &str| -> Result<usize> {
            gguf.meta(key)
                .and_then(MetaValue::as_u64)
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| LlmError::Missing(key.to_string()))
        };
        let triple = |key: &str| -> Result<[f32; 3]> {
            let items = gguf
                .meta(key)
                .and_then(MetaValue::as_array)
                .ok_or_else(|| LlmError::Missing(key.to_string()))?;
            let values: Vec<f32> = items.iter().filter_map(MetaValue::as_f32).collect();
            values
                .try_into()
                .map_err(|_| LlmError::Shape(format!("{key} does not hold three numbers")))
        };
        let hidden = uint("clip.vision.embedding_length")?;
        let n_heads = uint("clip.vision.attention.head_count")?;
        let config = Self {
            n_layers: uint("clip.vision.block_count")?,
            hidden,
            n_heads,
            head_dim: hidden.checked_div(n_heads).unwrap_or(0),
            ffn: uint("clip.vision.feed_forward_length")?,
            patch_size: uint("clip.vision.patch_size")?,
            image_size: uint("clip.vision.image_size")?,
            pool: uint("clip.vision.projector.scale_factor").unwrap_or(4),
            projection_dim: uint("clip.vision.projection_dim")?,
            eps: gguf
                .meta("clip.vision.attention.layer_norm_epsilon")
                .and_then(MetaValue::as_f32)
                .unwrap_or(1e-6),
            mean: triple("clip.vision.image_mean")?,
            std: triple("clip.vision.image_std")?,
        };
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        let bad = |what: &str| Err(LlmError::Shape(format!("vision config: {what}")));
        if self.n_layers == 0 || self.n_layers > MAX_LAYERS {
            return bad("block count out of range");
        }
        for width in [self.hidden, self.ffn, self.projection_dim, self.image_size] {
            if width == 0 || width > MAX_WIDTH {
                return bad("a width is zero or too large");
            }
        }
        if self.n_heads == 0
            || !self.hidden.is_multiple_of(self.n_heads)
            || !self.head_dim.is_multiple_of(4)
        {
            return bad("head count must divide the width and leave a head size divisible by 4");
        }
        if self.patch_size == 0
            || !self.image_size.is_multiple_of(self.patch_size)
            || self.pool == 0
            || !(self.image_size / self.patch_size).is_multiple_of(self.pool)
        {
            return bad("patch size and pooling do not divide the image size");
        }
        if !self.hidden.is_multiple_of(8)
            || !self.ffn.is_multiple_of(8)
            || !self.eps.is_finite()
            || self.eps < 0.0
            || self.std.iter().any(|s| !s.is_normal())
        {
            return bad("widths or normalisation constants are not usable");
        }
        Ok(())
    }

    pub fn patch_pixels(&self) -> usize {
        3 * self.patch_size * self.patch_size
    }

    /// Patches along one side of the image.
    pub fn grid(&self) -> usize {
        self.image_size / self.patch_size
    }

    /// Tokens the language model receives per image.
    pub fn tokens(&self) -> usize {
        (self.grid() / self.pool).pow(2)
    }
}

struct Linear {
    w: F16Matrix,
    b: Option<Vec<f32>>,
}

struct Norm {
    w: Vec<f32>,
    b: Vec<f32>,
}

struct Block {
    ln1: Norm,
    q: Linear,
    k: Linear,
    v: Linear,
    out: Linear,
    ln2: Norm,
    up: Linear,
    down: Linear,
}

pub struct SiglipEncoder {
    config: SiglipConfig,
    tower: Tower,
    pool: Pool,
}

enum Tower {
    Cpu(Box<CpuWeights>),
    Gpu(Box<VisionTower>),
}

struct CpuWeights {
    patch: Linear,
    positions: Vec<f32>,
    blocks: Vec<Block>,
    post_norm: Norm,
    soft_norm: Vec<f32>,
    projection: Linear,
}

struct Loader<'a, R> {
    gguf: &'a Gguf,
    source: &'a mut R,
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
        let mut out = vec![0f32; dims.iter().product::<u64>() as usize];
        quant::dequantize_row(dtype, &data, &mut out)?;
        Ok(out)
    }

    fn matrix(&mut self, name: &str, rows: usize, cols: usize) -> Result<F16Matrix> {
        self.matrix_of(name, &[cols as u64, rows as u64], rows, cols)
    }

    /// A `rows x cols` matrix stored under other dimensions with the same element order, such as
    /// the patch convolution's `[patch, patch, 3, hidden]` kernel.
    fn matrix_of(
        &mut self,
        name: &str,
        dims: &[u64],
        rows: usize,
        cols: usize,
    ) -> Result<F16Matrix> {
        let (dtype, data) = self.raw(name, dims)?;
        let matrix = if dtype == GgmlType::F16 {
            F16Matrix::from_bytes(rows, cols, &data)
        } else {
            let mut values = vec![0f32; rows * cols];
            quant::dequantize_row(dtype, &data, &mut values)?;
            F16Matrix::from_f32(rows, cols, &values)
        };
        matrix.ok_or_else(|| LlmError::Shape(format!("{name} is not a {rows}x{cols} matrix")))
    }

    fn linear(&mut self, base: &str, rows: usize, cols: usize) -> Result<Linear> {
        Ok(Linear {
            w: self.matrix(&format!("{base}.weight"), rows, cols)?,
            b: Some(self.floats(&format!("{base}.bias"), &[rows as u64])?),
        })
    }

    fn norm(&mut self, base: &str, width: usize) -> Result<Norm> {
        Ok(Norm {
            w: self.floats(&format!("{base}.weight"), &[width as u64])?,
            b: self.floats(&format!("{base}.bias"), &[width as u64])?,
        })
    }
}

impl SiglipEncoder {
    pub fn load<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        threads: usize,
        _isa: Option<Isa>,
    ) -> Result<Self> {
        let config = SiglipConfig::from_gguf(gguf)?;
        let c = &config;
        let mut l = Loader { gguf, source };
        let hidden = c.hidden;

        let patch = Linear {
            w: l.matrix_of(
                "v.patch_embd.weight",
                &[c.patch_size as u64, c.patch_size as u64, 3, hidden as u64],
                hidden,
                c.patch_pixels(),
            )?,
            b: Some(l.floats("v.patch_embd.bias", &[hidden as u64])?),
        };
        let positions = l.floats(
            "v.position_embd.weight",
            &[hidden as u64, (c.grid() * c.grid()) as u64],
        )?;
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
                Ok(Block {
                    ln1: l.norm(&b("ln1"), hidden)?,
                    q: l.linear(&b("attn_q"), hidden, hidden)?,
                    k: l.linear(&b("attn_k"), hidden, hidden)?,
                    v: l.linear(&b("attn_v"), hidden, hidden)?,
                    out: l.linear(&b("attn_out"), hidden, hidden)?,
                    ln2: l.norm(&b("ln2"), hidden)?,
                    up: l.linear(&b(up_name), c.ffn, hidden)?,
                    down: l.linear(&b(down_name), hidden, c.ffn)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let post_norm = l.norm("v.post_ln", hidden)?;
        let soft_norm = l.floats("mm.soft_emb_norm.weight", &[hidden as u64])?;
        let projection = Linear {
            w: transposed_matrix(
                &mut l,
                "mm.input_projection.weight",
                hidden,
                c.projection_dim,
            )?,
            b: None,
        };
        Ok(Self {
            tower: Tower::Cpu(Box::new(CpuWeights {
                patch,
                positions,
                blocks,
                post_norm,
                soft_norm,
                projection,
            })),
            pool: Pool::new(threads),
            config,
        })
    }

    /// Loads the tower onto the Vulkan device behind `context`.
    pub fn load_vulkan<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        context: Arc<Context>,
        threads: usize,
    ) -> Result<Self> {
        let config = SiglipConfig::from_gguf(gguf)?;
        let tower = VisionTower::load_siglip(context, gguf, source, &config)?;
        Ok(Self {
            tower: Tower::Gpu(Box::new(tower)),
            pool: Pool::new(threads),
            config,
        })
    }

    pub fn config(&self) -> &SiglipConfig {
        &self.config
    }

    /// The Vulkan device the tower runs on, if it is not on the CPU.
    pub fn vulkan_device(&self) -> Option<&DeviceInfo> {
        match &self.tower {
            Tower::Gpu(t) => Some(t.info()),
            Tower::Cpu(_) => None,
        }
    }

    /// Resizes to the model's square, keeping the aspect ratio and padding with black, and
    /// normalises; there is no tiling of large images.
    pub fn preprocess(&self, image: &RgbImage) -> Preprocessed {
        let c = &self.config;
        let fitted = fit_on_black(image, c.image_size, c.image_size, Some(Filter::Bilinear));
        let plane = c.image_size * c.image_size;
        let mut planes = vec![0f32; 3 * plane];
        for (i, pixel) in fitted.data.chunks_exact(3).enumerate() {
            for ch in 0..3 {
                planes[ch * plane + i] = (f32::from(pixel[ch]) / 255.0 - c.mean[ch]) / c.std[ch];
            }
        }
        Preprocessed {
            width: c.image_size,
            height: c.image_size,
            planes,
        }
    }

    fn apply(&self, lin: &Linear, x: &[f32]) -> Vec<f32> {
        self.apply_half(lin, &F16Matrix::half_activations(&self.pool, lin.w.cols, x))
    }

    fn apply_half(&self, lin: &Linear, half: &[u16]) -> Vec<f32> {
        let rows = lin.w.rows;
        let mut out = lin.w.matmul_half(&self.pool, half);
        if let Some(bias) = &lin.b {
            self.pool
                .for_each_chunk_mut(&mut out, rows * 16, &|_, piece| {
                    for row in piece.chunks_exact_mut(rows) {
                        row.iter_mut().zip(bias).for_each(|(v, b)| *v += b);
                    }
                });
        }
        out
    }

    fn norm(&self, n: &Norm, x: &[f32]) -> Vec<f32> {
        let width = n.w.len();
        if cfg!(target_arch = "aarch64") {
            layer_norm_rows_llama(&self.pool, x, width, &n.w, &n.b, self.config.eps)
        } else {
            layer_norm_rows(&self.pool, x, width, &n.w, &n.b, self.config.eps)
        }
    }

    /// Image tokens for the language model: `tokens() * projection_dim` floats.
    pub fn encode(&self, image: &Preprocessed) -> Result<Vec<f32>> {
        let c = &self.config;
        let (ps, hidden, grid) = (c.patch_size, c.hidden, c.grid());
        if image.width != c.image_size
            || image.height != c.image_size
            || image.planes.len() != 3 * c.image_size * c.image_size
        {
            return Err(LlmError::Shape(format!(
                "image {}x{} does not match the tower's {}x{}",
                image.width, image.height, c.image_size, c.image_size
            )));
        }
        let n = grid * grid;
        let mut patches = vec![0f32; n * c.patch_pixels()];
        let plane = image.width * image.height;
        self.pool
            .for_each_chunk_mut(&mut patches, c.patch_pixels() * 8, &|chunk, piece| {
                for (i, dst) in piece.chunks_exact_mut(c.patch_pixels()).enumerate() {
                    let t = chunk * 8 + i;
                    let (py, px) = (t / grid, t % grid);
                    for ch in 0..3 {
                        for ky in 0..ps {
                            let from = ch * plane + (py * ps + ky) * image.width + px * ps;
                            dst[(ch * ps + ky) * ps..][..ps]
                                .copy_from_slice(&image.planes[from..from + ps]);
                        }
                    }
                }
            });
        let w = match &self.tower {
            Tower::Cpu(w) => w,
            Tower::Gpu(tower) => {
                return Ok(tower
                    .encode(&TowerInput {
                        tokens: n,
                        patches,
                        positions: None,
                        rotary: None,
                        spans: None,
                    })?
                    .main);
            }
        };
        let mut x = self.apply(&w.patch, &patches);
        drop(patches);
        x.iter_mut().zip(&w.positions).for_each(|(a, b)| *a += b);

        let scale = 1.0 / (c.head_dim as f32).sqrt();
        for block in &w.blocks {
            let normed = self.norm(&block.ln1, &x);
            let normed = F16Matrix::half_activations(&self.pool, hidden, &normed);
            let (q, k, v) = (
                self.apply_half(&block.q, &normed),
                self.apply_half(&block.k, &normed),
                self.apply_half(&block.v, &normed),
            );
            drop(normed);
            let attended = attend_all_llama(&self.pool, c.n_heads, c.head_dim, &q, &k, &v, scale);
            let projected = self.apply(&block.out, &attended);
            x.iter_mut().zip(&projected).for_each(|(a, b)| *a += b);
            let normed = self.norm(&block.ln2, &x);
            let mut act = self.apply(&block.up, &normed);
            gelu_in_place(&self.pool, &mut act);
            let down = self.apply(&block.down, &act);
            x.iter_mut().zip(&down).for_each(|(a, b)| *a += b);
        }
        let x = self.norm(&w.post_norm, &x);

        let side = grid / c.pool;
        let mut pooled = vec![0f32; side * side * hidden];
        let area = (c.pool * c.pool) as f32;
        for oy in 0..side {
            for ox in 0..side {
                let dst = &mut pooled[(oy * side + ox) * hidden..][..hidden];
                for (d, slot) in dst.iter_mut().enumerate() {
                    let mut sum = 0f32;
                    for ky in 0..c.pool {
                        for kx in 0..c.pool {
                            let patch = (oy * c.pool + ky) * grid + ox * c.pool + kx;
                            sum += x[patch * hidden + d];
                        }
                    }
                    *slot = sum / area;
                }
                let mut normed = vec![0f32; hidden];
                rms_norm(dst, &w.soft_norm, c.eps, &mut normed);
                dst.copy_from_slice(&normed);
            }
        }
        Ok(self.apply(&w.projection, &pooled))
    }
}

/// A weight stored input-major (`[in][out]`, as ggml's `mm.input_projection`) as an output-major
/// matrix.
fn transposed_matrix<R: Read + Seek>(
    l: &mut Loader<'_, R>,
    name: &str,
    inputs: usize,
    outputs: usize,
) -> Result<F16Matrix> {
    let (dtype, data) = l.raw(name, &[outputs as u64, inputs as u64])?;
    let mut values = vec![0f32; inputs * outputs];
    quant::dequantize_row(dtype, &data, &mut values)?;
    let mut flipped = vec![0f32; inputs * outputs];
    for i in 0..inputs {
        for o in 0..outputs {
            flipped[o * inputs + i] = values[i * outputs + o];
        }
    }
    F16Matrix::from_f32(outputs, inputs, &flipped)
        .ok_or_else(|| LlmError::Shape(format!("{name} is not a {outputs}x{inputs} matrix")))
}
