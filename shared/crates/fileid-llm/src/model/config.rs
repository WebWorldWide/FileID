// SPDX-License-Identifier: Apache-2.0
use crate::error::{LlmError, Result};
use crate::gguf::Gguf;

/// Which transformer layout the weights follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    /// Qwen3, also Qwen2 and Llama through the `rope_mode`, `qk_norm` and `qkv_bias` flags.
    Qwen3,
    Gemma3,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub arch: Arch,
    pub n_layers: usize,
    pub hidden: usize,
    pub n_heads: usize,
    pub n_kv_heads: usize,
    pub head_dim: usize,
    pub ffn: usize,
    pub vocab: usize,
    pub rope_theta: f32,
    pub rms_eps: f32,
    pub max_ctx: usize,
    /// Interleaved multi-axis rotary sections (time, height, width, extra); all zero for plain RoPE.
    pub rope_sections: [usize; 4],
    /// Number of early layers that receive extra vision features (Qwen3-VL "deepstack").
    pub n_deepstack: usize,
    pub rope_mode: RopeMode,
    /// Per-head RMS normalisation of queries and keys (Qwen3).
    pub qk_norm: bool,
    /// Bias vectors on the query, key and value projections (Qwen2).
    pub qkv_bias: bool,
    /// Keys a sliding-window layer can see, counting the query's own position; 0 when no layer slides.
    pub sliding_window: usize,
    /// Every `sliding_pattern`-th layer attends to the whole context, the others slide.
    pub sliding_pattern: usize,
    /// Rotary base of the sliding-window layers.
    pub rope_theta_local: f32,
    /// Position multiplier of the layers that attend to the whole context (linear rope scaling).
    pub rope_scale: f32,
    /// Factor applied to token embeddings (not to image embeddings).
    pub embed_scale: f32,
    /// Logits become `cap * tanh(logit / cap)` when non-zero.
    pub final_softcap: f32,
}

/// How rotary angles are chosen and which elements rotate together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RopeMode {
    /// One position, element `i` pairs with `i + head_dim / 2`.
    Neox,
    /// One position, element `2i` pairs with `2i + 1`.
    Adjacent,
    /// Qwen3-VL: axes interleaved t, h, w, t, h, w, ...
    Interleaved,
    /// Qwen2-VL: contiguous sections of pairs per axis.
    Sectioned,
}

impl Config {
    pub fn is_sliding(&self, layer: usize) -> bool {
        self.sliding_window > 0
            && self.sliding_pattern > 0
            && layer % self.sliding_pattern < self.sliding_pattern - 1
    }

    pub fn from_gguf(gguf: &Gguf) -> Result<Self> {
        let arch = gguf
            .meta("general.architecture")
            .and_then(|v| v.as_str())
            .ok_or_else(|| LlmError::Missing("general.architecture".into()))?;
        let kind = match arch {
            "qwen3" | "qwen3vl" | "qwen2vl" | "llama" => Arch::Qwen3,
            "gemma3" => Arch::Gemma3,
            _ => return Err(LlmError::Unsupported(format!("architecture {arch}"))),
        };
        let gemma = kind == Arch::Gemma3;
        let linear_scale = gemma_scaling(gguf, arch).filter(|_| gemma);
        if linear_scale.is_none()
            && gguf
                .meta(&format!("{arch}.rope.scaling.type"))
                .and_then(|v| v.as_str())
                .is_some_and(|t| t != "none")
        {
            return Err(LlmError::Unsupported("rope scaling".into()));
        }
        let uint = |key: &str| -> Result<usize> {
            gguf.meta(&format!("{arch}.{key}"))
                .and_then(|v| v.as_u64())
                .map(|v| v as usize)
                .ok_or_else(|| LlmError::Missing(format!("{arch}.{key}")))
        };
        let float = |key: &str, default: f32| {
            gguf.meta(&format!("{arch}.{key}"))
                .and_then(|v| v.as_f32())
                .unwrap_or(default)
        };
        let n_heads = uint("attention.head_count")?;
        let hidden = uint("embedding_length")?;
        let head_dim =
            uint("attention.key_length").unwrap_or(hidden.checked_div(n_heads).unwrap_or(0));
        let vocab =
            gguf.tensor("token_embd.weight")
                .and_then(|t| t.dims.get(1).copied())
                .ok_or_else(|| LlmError::Missing("token_embd.weight".into()))? as usize;
        let rope_sections = if matches!(arch, "qwen3vl" | "qwen2vl") {
            rope_sections(gguf, arch)?
        } else {
            [0; 4]
        };
        let rope_mode = match arch {
            "qwen3vl" => RopeMode::Interleaved,
            "qwen2vl" => RopeMode::Sectioned,
            "llama" => RopeMode::Adjacent,
            _ => RopeMode::Neox,
        };
        if arch == "llama" && uint("rope.dimension_count").is_ok_and(|n| n != head_dim) {
            return Err(LlmError::Unsupported("partial rotary dimensions".into()));
        }
        let sliding_window = if gemma {
            uint("attention.sliding_window").unwrap_or(0)
        } else {
            0
        };
        let rope_scale = linear_scale.map_or(1.0, |factor| 1.0 / factor);
        let config = Self {
            arch: kind,
            sliding_window,
            sliding_pattern: if gemma {
                uint("attention.sliding_window_pattern").unwrap_or(6)
            } else {
                0
            },
            rope_theta_local: float("rope.freq_base_swa", 10_000.0),
            rope_scale,
            embed_scale: if gemma { (hidden as f32).sqrt() } else { 1.0 },
            final_softcap: if gemma {
                float("final_logit_softcapping", 0.0)
            } else {
                0.0
            },
            n_layers: uint("block_count")?,
            hidden,
            n_heads,
            n_kv_heads: uint("attention.head_count_kv").unwrap_or(n_heads),
            head_dim,
            ffn: uint("feed_forward_length")?,
            vocab,
            rope_theta: float("rope.freq_base", 10_000.0),
            rms_eps: float("attention.layer_norm_rms_epsilon", 1e-6),
            max_ctx: uint("context_length").unwrap_or(4096),
            rope_sections,
            n_deepstack: uint("n_deepstack_layers").unwrap_or(0),
            rope_mode,
            qk_norm: matches!(arch, "qwen3" | "qwen3vl" | "gemma3"),
            qkv_bias: arch == "qwen2vl",
        };
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        let pairs = self.head_dim / 2;
        let sections_fit = self.rope_sections.iter().all(|s| *s <= pairs)
            && self.rope_sections.iter().sum::<usize>() <= pairs
            && (self.rope_sections != [0; 4]
                || !matches!(self.rope_mode, RopeMode::Interleaved | RopeMode::Sectioned));
        if !sections_fit || self.n_deepstack > self.n_layers {
            return Err(LlmError::Shape(format!(
                "inconsistent model configuration {self:?}"
            )));
        }
        if self.arch == Arch::Gemma3 && self.n_layers == 62 {
            return Err(LlmError::Unsupported(
                "gemma3 27B scales queries by hidden / heads, which this runtime does not".into(),
            ));
        }
        let positive = [
            self.n_layers,
            self.hidden,
            self.n_heads,
            self.n_kv_heads,
            self.head_dim,
            self.ffn,
            self.vocab,
        ];
        if positive.contains(&0)
            || !self.n_heads.is_multiple_of(self.n_kv_heads)
            || !self.head_dim.is_multiple_of(2)
        {
            return Err(LlmError::Shape(format!(
                "inconsistent model configuration {self:?}"
            )));
        }
        Ok(())
    }

    /// Number of rotary angle sets a token needs: one, or two when sliding layers use another base.
    pub fn has_local_rope(&self) -> bool {
        self.sliding_window > 0
    }

    pub fn q_width(&self) -> usize {
        self.n_heads * self.head_dim
    }

    pub fn kv_width(&self) -> usize {
        self.n_kv_heads * self.head_dim
    }
}

fn gemma_scaling(gguf: &Gguf, arch: &str) -> Option<f32> {
    let kind = gguf.meta(&format!("{arch}.rope.scaling.type"))?.as_str()?;
    if kind != "linear" {
        return None;
    }
    gguf.meta(&format!("{arch}.rope.scaling.factor"))?
        .as_f32()
        .filter(|f| *f > 0.0)
}

fn rope_sections(gguf: &Gguf, arch: &str) -> Result<[usize; 4]> {
    let key = format!("{arch}.rope.dimension_sections");
    let items = gguf
        .meta(&key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| LlmError::Missing(key.clone()))?;
    if items.len() < 3 || items.len() > 4 {
        return Err(LlmError::Shape(format!(
            "{key} has {} entries",
            items.len()
        )));
    }
    let mut sections = [0usize; 4];
    for (slot, item) in sections.iter_mut().zip(items) {
        *slot = item
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(|| LlmError::format(format!("{key} holds a non-integer")))?;
    }
    Ok(sections)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::{GgmlType, MetaValue, TensorInfo};

    fn gguf(head_count: u32, key_length: Option<u32>) -> Gguf {
        let mut metadata = vec![
            (
                "general.architecture".to_string(),
                MetaValue::Str("qwen3".into()),
            ),
            ("qwen3.block_count".to_string(), MetaValue::U32(2)),
            ("qwen3.embedding_length".to_string(), MetaValue::U32(256)),
            (
                "qwen3.attention.head_count".to_string(),
                MetaValue::U32(head_count),
            ),
            ("qwen3.feed_forward_length".to_string(), MetaValue::U32(512)),
        ];
        if let Some(len) = key_length {
            metadata.push((
                "qwen3.attention.key_length".to_string(),
                MetaValue::U32(len),
            ));
        }
        Gguf {
            version: 3,
            metadata,
            tensors: vec![TensorInfo {
                name: "token_embd.weight".into(),
                dims: vec![256, 300],
                dtype: GgmlType::F32,
                offset: 0,
            }],
            alignment: 32,
            data_offset: 0,
        }
    }

    #[test]
    fn head_dim_defaults_to_hidden_over_heads() {
        let config = Config::from_gguf(&gguf(4, None)).unwrap();
        assert_eq!(config.head_dim, 64);
        assert_eq!(config.vocab, 300);
    }

    #[test]
    fn a_zero_head_count_is_an_error_with_or_without_a_key_length() {
        assert!(Config::from_gguf(&gguf(0, None)).is_err());
        assert!(Config::from_gguf(&gguf(0, Some(64))).is_err());
    }

    #[test]
    fn rotary_sections_that_would_overflow_are_refused() {
        let mut config = Config::from_gguf(&gguf(4, None)).unwrap();
        config.rope_sections = [usize::MAX, 1, 0, 0];
        assert!(config.validate().is_err());
    }

    #[test]
    fn a_zero_key_length_is_an_error() {
        assert!(Config::from_gguf(&gguf(4, Some(0))).is_err());
    }

    fn gemma(n_layers: u32) -> Gguf {
        let mut file = gguf(8, Some(256));
        let metadata = [
            ("general.architecture", MetaValue::Str("gemma3".into())),
            ("gemma3.block_count", MetaValue::U32(n_layers)),
            ("gemma3.embedding_length", MetaValue::U32(256)),
            ("gemma3.attention.head_count", MetaValue::U32(8)),
            ("gemma3.attention.head_count_kv", MetaValue::U32(4)),
            ("gemma3.attention.key_length", MetaValue::U32(32)),
            ("gemma3.feed_forward_length", MetaValue::U32(512)),
            ("gemma3.attention.sliding_window", MetaValue::U32(1024)),
            ("gemma3.rope.freq_base", MetaValue::F32(1_000_000.0)),
            ("gemma3.rope.scaling.type", MetaValue::Str("linear".into())),
            ("gemma3.rope.scaling.factor", MetaValue::F32(8.0)),
        ];
        file.metadata = metadata
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        file
    }

    #[test]
    fn gemma_layers_slide_except_every_sixth_and_scale_their_positions_linearly() {
        let config = Config::from_gguf(&gemma(12)).unwrap();
        assert_eq!(config.arch, Arch::Gemma3);
        let global: Vec<usize> = (0..12).filter(|l| !config.is_sliding(*l)).collect();
        assert_eq!(global, [5, 11]);
        assert_eq!(config.rope_scale, 0.125);
        assert_eq!(config.rope_theta, 1_000_000.0);
        assert_eq!(config.rope_theta_local, 10_000.0);
        assert_eq!(config.embed_scale, 16.0);
        assert_eq!(config.final_softcap, 0.0);
    }

    #[test]
    fn qwen_layers_never_slide() {
        let config = Config::from_gguf(&gguf(4, None)).unwrap();
        assert_eq!(config.arch, Arch::Qwen3);
        assert!((0..config.n_layers).all(|l| !config.is_sliding(l)));
        assert_eq!((config.rope_scale, config.embed_scale), (1.0, 1.0));
    }

    #[test]
    fn the_27b_query_scale_is_refused() {
        assert!(Config::from_gguf(&gemma(62)).is_err());
    }
}
