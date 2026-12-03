// SPDX-License-Identifier: Apache-2.0
use crate::error::{LlmError, Result};
use crate::gguf::Gguf;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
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
    pub fn from_gguf(gguf: &Gguf) -> Result<Self> {
        let arch = gguf
            .meta("general.architecture")
            .and_then(|v| v.as_str())
            .ok_or_else(|| LlmError::Missing("general.architecture".into()))?;
        if !matches!(arch, "qwen3" | "qwen3vl" | "qwen2vl" | "llama") {
            return Err(LlmError::Unsupported(format!("architecture {arch}")));
        }
        if gguf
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
        if arch == "llama"
            && uint("rope.dimension_count").is_ok_and(|n| n != head_dim)
        {
            return Err(LlmError::Unsupported("partial rotary dimensions".into()));
        }
        let config = Self {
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
            qk_norm: matches!(arch, "qwen3" | "qwen3vl"),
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

    pub fn q_width(&self) -> usize {
        self.n_heads * self.head_dim
    }

    pub fn kv_width(&self) -> usize {
        self.n_kv_heads * self.head_dim
    }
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
}
