// SPDX-License-Identifier: Apache-2.0
use std::io::{Read, Seek};

use super::config::{Arch, Config};
use crate::error::{LlmError, Result};
use crate::gguf::{GgmlType, Gguf};
use crate::kernel::QMatrix;
use crate::quant;

pub struct Layer {
    pub attn_norm: Vec<f32>,
    pub wq: QMatrix,
    pub wk: QMatrix,
    pub wv: QMatrix,
    pub wo: QMatrix,
    pub q_norm: Vec<f32>,
    pub k_norm: Vec<f32>,
    pub bq: Vec<f32>,
    pub bk: Vec<f32>,
    pub bv: Vec<f32>,
    pub ffn_norm: Vec<f32>,
    /// Gemma normalises each sub-layer's output before adding it back to the residual stream.
    pub post_attn_norm: Option<Vec<f32>>,
    pub post_ffn_norm: Option<Vec<f32>>,
    pub w_gate: QMatrix,
    pub w_up: QMatrix,
    pub w_down: QMatrix,
}

pub struct Weights {
    pub tok_embd: QMatrix,
    pub output_norm: Vec<f32>,
    /// `None` when the output head is tied to the embedding table.
    pub output: Option<QMatrix>,
    pub layers: Vec<Layer>,
}

impl Weights {
    pub fn load<R: Read + Seek>(gguf: &Gguf, config: &Config, source: &mut R) -> Result<Self> {
        let mut loader = Loader { gguf, source };
        let post_norm = config.arch == Arch::Gemma3;
        let layers = (0..config.n_layers)
            .map(|i| {
                let name = |part: &str| format!("blk.{i}.{part}.weight");
                Ok(Layer {
                    attn_norm: loader.vector(&name("attn_norm"), config.hidden)?,
                    wq: loader.matrix(&name("attn_q"), config.q_width(), config.hidden)?,
                    wk: loader.matrix(&name("attn_k"), config.kv_width(), config.hidden)?,
                    wv: loader.matrix(&name("attn_v"), config.kv_width(), config.hidden)?,
                    wo: loader.matrix(&name("attn_output"), config.hidden, config.q_width())?,
                    q_norm: if config.qk_norm {
                        loader.vector(&name("attn_q_norm"), config.head_dim)?
                    } else {
                        Vec::new()
                    },
                    k_norm: if config.qk_norm {
                        loader.vector(&name("attn_k_norm"), config.head_dim)?
                    } else {
                        Vec::new()
                    },
                    bq: if config.qkv_bias {
                        loader.vector(&format!("blk.{i}.attn_q.bias"), config.q_width())?
                    } else {
                        Vec::new()
                    },
                    bk: if config.qkv_bias {
                        loader.vector(&format!("blk.{i}.attn_k.bias"), config.kv_width())?
                    } else {
                        Vec::new()
                    },
                    bv: if config.qkv_bias {
                        loader.vector(&format!("blk.{i}.attn_v.bias"), config.kv_width())?
                    } else {
                        Vec::new()
                    },
                    ffn_norm: loader.vector(&name("ffn_norm"), config.hidden)?,
                    post_attn_norm: post_norm
                        .then(|| loader.vector(&name("post_attention_norm"), config.hidden))
                        .transpose()?,
                    post_ffn_norm: post_norm
                        .then(|| loader.vector(&name("post_ffw_norm"), config.hidden))
                        .transpose()?,
                    w_gate: loader.matrix(&name("ffn_gate"), config.ffn, config.hidden)?,
                    w_up: loader.matrix(&name("ffn_up"), config.ffn, config.hidden)?,
                    w_down: loader.matrix(&name("ffn_down"), config.hidden, config.ffn)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let output = if gguf.tensor("output.weight").is_some() {
            Some(loader.matrix("output.weight", config.vocab, config.hidden)?)
        } else {
            None
        };
        Ok(Self {
            tok_embd: loader.matrix("token_embd.weight", config.vocab, config.hidden)?,
            output_norm: loader.vector("output_norm.weight", config.hidden)?,
            output,
            layers,
        })
    }

    pub fn output_head(&self) -> &QMatrix {
        self.output.as_ref().unwrap_or(&self.tok_embd)
    }

    /// Whether any product reads the per-256 activation quantisation.
    pub fn reads_super_activation(&self) -> bool {
        self.layers.iter().any(|l| {
            [&l.wq, &l.wk, &l.wv, &l.wo, &l.w_gate, &l.w_up, &l.w_down]
                .iter()
                .any(|m| m.reads_super_activation())
        }) || self.output_head().reads_super_activation()
    }

    pub fn weight_bytes(&self) -> usize {
        let layers: usize = self
            .layers
            .iter()
            .map(|l| {
                [&l.wq, &l.wk, &l.wv, &l.wo, &l.w_gate, &l.w_up, &l.w_down]
                    .iter()
                    .map(|m| m.byte_len())
                    .sum::<usize>()
            })
            .sum();
        layers + self.tok_embd.byte_len() + self.output.as_ref().map_or(0, QMatrix::byte_len)
    }
}

struct Loader<'a, R> {
    gguf: &'a Gguf,
    source: &'a mut R,
}

impl<R: Read + Seek> Loader<'_, R> {
    fn bytes(&mut self, name: &str, dims: &[u64]) -> Result<(GgmlType, Vec<u8>)> {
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

    fn matrix(&mut self, name: &str, rows: usize, cols: usize) -> Result<QMatrix> {
        let (dtype, data) = self.bytes(name, &[cols as u64, rows as u64])?;
        QMatrix::new(dtype, rows, cols, data)
    }

    fn vector(&mut self, name: &str, len: usize) -> Result<Vec<f32>> {
        let (dtype, data) = self.bytes(name, &[len as u64])?;
        let mut out = vec![0f32; len];
        quant::dequantize_row(dtype, &data, &mut out)?;
        Ok(out)
    }
}
