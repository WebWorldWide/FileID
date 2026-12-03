// SPDX-License-Identifier: Apache-2.0
use crate::error::{LlmError, Result};
use crate::gguf::{Gguf, MetaValue};

const MAX_LAYERS: usize = 256;
const MAX_WIDTH: usize = 16_384;

/// Which vision tower and projector a projector file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Projector {
    /// Qwen3-VL: learned positions, layer norms, fused qkv, deepstack taps.
    Qwen3,
    /// Qwen2.5-VL: RMS norms, window attention, gated feed-forward, no learned positions.
    Qwen25,
    /// Pixtral and Mistral-Small 3: RMS norms, 2-D rotary on adjacent pairs, 2x2 merger.
    Pixtral,
}

/// Hyper-parameters of a vision tower read from an mmproj GGUF (`general.architecture = clip`).
#[derive(Debug, Clone, PartialEq)]
pub struct VisionConfig {
    pub projector: Projector,
    /// Window attention: every layer except each `window_pattern`-th (1-based) attends only within
    /// its window of `window_tokens` merged tokens per side. Zero means global attention.
    pub window_pattern: usize,
    pub window_tokens: usize,
    pub n_layers: usize,
    pub hidden: usize,
    pub n_heads: usize,
    pub head_dim: usize,
    pub ffn: usize,
    pub patch_size: usize,
    pub merge_size: usize,
    pub image_size: usize,
    /// Width of one projected token, equal to the language model's hidden size.
    pub projection_dim: usize,
    pub eps: f32,
    pub mean: [f32; 3],
    pub std: [f32; 3],
    /// Layers whose output feeds a deepstack branch, in order.
    pub deepstack_layers: Vec<usize>,
}

impl VisionConfig {
    pub fn from_gguf(gguf: &Gguf) -> Result<Self> {
        let text = |key: &str| gguf.meta(key).and_then(MetaValue::as_str);
        if text("general.architecture") != Some("clip") {
            return Err(LlmError::Unsupported(
                "not a projector file (general.architecture is not clip)".into(),
            ));
        }
        let projector = match text("clip.projector_type") {
            Some("qwen3vl_merger") => Projector::Qwen3,
            Some("qwen2.5vl_merger") => Projector::Qwen25,
            Some("pixtral") => Projector::Pixtral,
            Some(other) => {
                return Err(LlmError::Unsupported(format!("projector type {other}")));
            }
            None => return Err(LlmError::Missing("clip.projector_type".into())),
        };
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
            let mut out = [0f32; 3];
            if items.len() != 3 {
                return Err(LlmError::Shape(format!(
                    "{key} has {} entries",
                    items.len()
                )));
            }
            for (slot, item) in out.iter_mut().zip(items) {
                *slot = item
                    .as_f32()
                    .ok_or_else(|| LlmError::format(format!("{key} holds a non-number")))?;
            }
            Ok(out)
        };
        let n_layers = uint("clip.vision.block_count")?;
        let flags = gguf
            .meta("clip.vision.is_deepstack_layers")
            .and_then(MetaValue::as_array);
        let deepstack_layers = match flags {
            None => Vec::new(),
            Some(items) => {
                if items.len() != n_layers {
                    return Err(LlmError::Shape(
                        "is_deepstack_layers does not match block_count".into(),
                    ));
                }
                items
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| matches!(v, MetaValue::Bool(true)))
                    .map(|(i, _)| i)
                    .collect()
            }
        };
        let hidden = uint("clip.vision.embedding_length")?;
        let n_heads = uint("clip.vision.attention.head_count")?;
        let window_pattern = if projector == Projector::Qwen25 {
            uint("clip.vision.n_wa_pattern")?
        } else {
            0
        };
        let patch_size = uint("clip.vision.patch_size")?;
        let window_pixels = uint("clip.vision.window_size").unwrap_or(112);
        let config = Self {
            projector,
            window_pattern,
            window_tokens: window_pixels
                .checked_div(patch_size * 2)
                .unwrap_or(0),
            n_layers,
            hidden,
            n_heads,
            head_dim: hidden.checked_div(n_heads).unwrap_or(0),
            ffn: uint("clip.vision.feed_forward_length")?,
            patch_size,
            merge_size: uint("clip.vision.spatial_merge_size").unwrap_or(2),
            image_size: uint("clip.vision.image_size")?,
            projection_dim: uint("clip.vision.projection_dim")?,
            eps: gguf
                .meta("clip.vision.attention.layer_norm_epsilon")
                .and_then(MetaValue::as_f32)
                .unwrap_or(1e-6),
            mean: triple("clip.vision.image_mean")?,
            std: triple("clip.vision.image_std")?,
            deepstack_layers,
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
            || !self.head_dim.is_multiple_of(16)
        {
            return bad("head count must divide the width and leave a head size divisible by 16");
        }
        if self.patch_size == 0
            || self.patch_size > 256
            || !self.image_size.is_multiple_of(self.patch_size)
        {
            return bad("patch size does not divide the image size");
        }
        if self.merge_size != 2 {
            return Err(LlmError::Unsupported(format!(
                "spatial merge size {}",
                self.merge_size
            )));
        }
        if self.window_pattern > 0 && (self.window_tokens == 0 || self.window_pattern > self.n_layers)
        {
            return bad("window attention parameters");
        }
        if !self.hidden.is_multiple_of(32)
            || (self.projector == Projector::Qwen3 && !self.ffn.is_multiple_of(32))
            || !(self.hidden * 4).is_multiple_of(32)
        {
            return bad("widths must be multiples of 32");
        }
        if !self.eps.is_finite() || self.eps < 0.0 || self.std.iter().any(|s| !s.is_normal()) {
            return bad("epsilon or normalisation constants are not usable");
        }
        if self.deepstack_layers.iter().any(|l| *l >= self.n_layers) {
            return bad("deepstack layer out of range");
        }
        Ok(())
    }

    /// The resampling filter that mirrors the multimodal loader's resize for this projector;
    /// `None` keeps the single-precision bilinear resize Qwen3-VL has always used here.
    pub fn resize_filter(&self) -> Option<super::resample::Filter> {
        match self.projector {
            Projector::Qwen3 => None,
            Projector::Qwen25 | Projector::Pixtral => Some(super::resample::Filter::Bicubic),
        }
    }

    /// Qwen2.5-VL resizes straight to the aligned size, with Python's rounding and no border;
    /// the others keep the aspect ratio on a black border.
    pub fn stretch_to_grid(&self) -> bool {
        self.projector == Projector::Qwen25
    }

    pub fn patch_pixels(&self) -> usize {
        3 * self.patch_size * self.patch_size
    }

    /// Edge, in pixels, that image sizes are aligned to: one merged token.
    pub fn token_edge(&self) -> usize {
        self.patch_size * self.merge_size
    }

    /// Width of the vectors handed to the language model per image token.
    pub fn output_width(&self) -> usize {
        self.projection_dim * (1 + self.deepstack_layers.len())
    }
}
