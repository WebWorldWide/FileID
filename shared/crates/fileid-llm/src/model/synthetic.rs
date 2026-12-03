// SPDX-License-Identifier: Apache-2.0
//! Random-weight two-layer Qwen3 GGUF for tests and benches that must run without real weights.

use crate::error::Result;
use crate::gguf::{GgmlType, MetaValue, TensorDesc, write_gguf};
use crate::quant;
use crate::rng::Rng;
use crate::tokenizer::ByteMap;

pub const HIDDEN: usize = 256;
pub const HEADS: usize = 4;
pub const KV_HEADS: usize = 2;
pub const HEAD_DIM: usize = 64;
pub const FFN: usize = 512;
pub const VOCAB: usize = 300;
pub const LAYERS: usize = 2;

fn meta_u32(key: &str, v: u32) -> (String, MetaValue) {
    (key.to_string(), MetaValue::U32(v))
}

fn vocabulary() -> (Vec<MetaValue>, Vec<MetaValue>) {
    let map = ByteMap::new();
    let mut tokens: Vec<String> = (0..=255u8).map(|b| map.char_of(b).to_string()).collect();
    tokens.push("<|im_start|>".into());
    tokens.push("<|im_end|>".into());
    while tokens.len() < VOCAB {
        tokens.push(format!("<filler{}>", tokens.len()));
    }
    let types = (0..VOCAB)
        .map(|i| MetaValue::I32(if i == 256 || i == 257 { 3 } else { 1 }))
        .collect();
    (tokens.into_iter().map(MetaValue::Str).collect(), types)
}

pub fn synthetic_gguf(dtype: GgmlType, seed: u64) -> Result<Vec<u8>> {
    let (tokens, types) = vocabulary();
    let metadata = vec![
        (
            "general.architecture".to_string(),
            MetaValue::Str("qwen3".into()),
        ),
        meta_u32("qwen3.block_count", LAYERS as u32),
        meta_u32("qwen3.embedding_length", HIDDEN as u32),
        meta_u32("qwen3.attention.head_count", HEADS as u32),
        meta_u32("qwen3.attention.head_count_kv", KV_HEADS as u32),
        meta_u32("qwen3.attention.key_length", HEAD_DIM as u32),
        meta_u32("qwen3.feed_forward_length", FFN as u32),
        meta_u32("qwen3.context_length", 256),
        ("qwen3.rope.freq_base".to_string(), MetaValue::F32(10_000.0)),
        (
            "qwen3.attention.layer_norm_rms_epsilon".to_string(),
            MetaValue::F32(1e-6),
        ),
        (
            "tokenizer.ggml.tokens".to_string(),
            MetaValue::Array(tokens),
        ),
        (
            "tokenizer.ggml.token_type".to_string(),
            MetaValue::Array(types),
        ),
        (
            "tokenizer.ggml.merges".to_string(),
            MetaValue::Array(Vec::new()),
        ),
    ];

    let mut specs: Vec<(String, Vec<u64>, GgmlType, f32)> = vec![
        (
            "token_embd.weight".into(),
            vec![HIDDEN as u64, VOCAB as u64],
            dtype,
            0.5,
        ),
        (
            "output_norm.weight".into(),
            vec![HIDDEN as u64],
            GgmlType::F32,
            0.0,
        ),
    ];
    for i in 0..LAYERS {
        let matrix = |name: &str, cols: usize, rows: usize| {
            (
                format!("blk.{i}.{name}.weight"),
                vec![cols as u64, rows as u64],
                dtype,
                0.04,
            )
        };
        let norm = |name: &str, n: usize| {
            (
                format!("blk.{i}.{name}.weight"),
                vec![n as u64],
                GgmlType::F32,
                0.0,
            )
        };
        specs.push(norm("attn_norm", HIDDEN));
        specs.push(matrix("attn_q", HIDDEN, HEADS * HEAD_DIM));
        specs.push(matrix("attn_k", HIDDEN, KV_HEADS * HEAD_DIM));
        specs.push(matrix("attn_v", HIDDEN, KV_HEADS * HEAD_DIM));
        specs.push(matrix("attn_output", HEADS * HEAD_DIM, HIDDEN));
        specs.push(norm("attn_q_norm", HEAD_DIM));
        specs.push(norm("attn_k_norm", HEAD_DIM));
        specs.push(norm("ffn_norm", HIDDEN));
        specs.push(matrix("ffn_gate", HIDDEN, FFN));
        specs.push(matrix("ffn_up", HIDDEN, FFN));
        specs.push(matrix("ffn_down", FFN, HIDDEN));
    }
    let descs: Vec<TensorDesc> = specs
        .iter()
        .map(|(name, dims, ty, _)| TensorDesc {
            name: name.clone(),
            dims: dims.clone(),
            dtype: *ty,
        })
        .collect();
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    write_gguf(&mut out, &metadata, &descs, |i| {
        let (_, dims, ty, scale) = &specs[i];
        let n: usize = dims.iter().product::<u64>() as usize;
        let values: Vec<f32> = if *scale == 0.0 {
            (0..n).map(|_| 1.0 + 0.1 * rng.next_normal()).collect()
        } else {
            (0..n).map(|_| scale * rng.next_normal()).collect()
        };
        let mut bytes = Vec::new();
        for row in values.chunks_exact(dims[0] as usize) {
            quant::quantize_row(*ty, row, &mut bytes)?;
        }
        Ok(bytes)
    })?;
    Ok(out)
}
