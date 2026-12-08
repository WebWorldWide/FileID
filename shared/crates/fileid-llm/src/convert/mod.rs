// SPDX-License-Identifier: Apache-2.0
//! Developer tool: converts an MLX 4-bit Qwen3(-VL) checkpoint into a text-only GGUF.

mod mlx;
mod safetensors;
mod vocab;

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use crate::error::{LlmError, Result};
use crate::gguf::{GgmlType, MetaValue, TensorDesc, write_gguf};
use crate::json::Json;
use crate::quant;
use mlx::MlxQuantized;
use safetensors::Safetensors;

#[derive(Debug, Clone)]
pub struct ConvertReport {
    pub tensors: usize,
    pub bytes: u64,
    pub dtype: GgmlType,
}

struct Dims {
    layers: usize,
    hidden: usize,
    heads: usize,
    kv_heads: usize,
    head_dim: usize,
    ffn: usize,
    vocab: usize,
    context: usize,
    theta: f64,
    eps: f64,
    group_size: usize,
}

fn dims(config: &Json) -> Result<Dims> {
    let text = config.get("text_config").unwrap_or(config);
    let num = |key: &str| {
        text.get(key)
            .and_then(Json::as_f64)
            .ok_or_else(|| LlmError::Missing(format!("config {key}")))
    };
    let group_size = config
        .get("quantization")
        .and_then(|q| q.get("group_size"))
        .and_then(Json::as_f64)
        .ok_or_else(|| LlmError::Missing("config quantization.group_size".into()))?
        as usize;
    Ok(Dims {
        layers: num("num_hidden_layers")? as usize,
        hidden: num("hidden_size")? as usize,
        heads: num("num_attention_heads")? as usize,
        kv_heads: num("num_key_value_heads")? as usize,
        head_dim: num("head_dim")? as usize,
        ffn: num("intermediate_size")? as usize,
        vocab: num("vocab_size")? as usize,
        context: num("max_position_embeddings")? as usize,
        theta: num("rope_theta")?,
        eps: num("rms_norm_eps")?,
        group_size,
    })
}

enum Source {
    Matrix { prefix: String, dtype: GgmlType },
    Vector { name: String },
}

fn plan(d: &Dims, dtype: GgmlType) -> Vec<(TensorDesc, Source)> {
    let lm = "language_model.model";
    let matrix = |name: String, prefix: String, rows: usize, cols: usize, ty: GgmlType| {
        (
            TensorDesc {
                name,
                dims: vec![cols as u64, rows as u64],
                dtype: ty,
            },
            Source::Matrix { prefix, dtype: ty },
        )
    };
    let vector = |name: String, source: String, len: usize| {
        (
            TensorDesc {
                name,
                dims: vec![len as u64],
                dtype: GgmlType::F32,
            },
            Source::Vector { name: source },
        )
    };
    let embed_type = if dtype == GgmlType::Q4K {
        GgmlType::Q8_0
    } else {
        dtype
    };
    let mut plan = vec![
        matrix(
            "token_embd.weight".into(),
            format!("{lm}.embed_tokens"),
            d.vocab,
            d.hidden,
            embed_type,
        ),
        vector(
            "output_norm.weight".into(),
            format!("{lm}.norm.weight"),
            d.hidden,
        ),
    ];
    let (q_width, kv_width) = (d.heads * d.head_dim, d.kv_heads * d.head_dim);
    for i in 0..d.layers {
        let l = format!("{lm}.layers.{i}");
        let b = |part: &str| format!("blk.{i}.{part}.weight");
        plan.push(vector(
            b("attn_norm"),
            format!("{l}.input_layernorm.weight"),
            d.hidden,
        ));
        plan.push(matrix(
            b("attn_q"),
            format!("{l}.self_attn.q_proj"),
            q_width,
            d.hidden,
            dtype,
        ));
        plan.push(matrix(
            b("attn_k"),
            format!("{l}.self_attn.k_proj"),
            kv_width,
            d.hidden,
            dtype,
        ));
        plan.push(matrix(
            b("attn_v"),
            format!("{l}.self_attn.v_proj"),
            kv_width,
            d.hidden,
            dtype,
        ));
        plan.push(matrix(
            b("attn_output"),
            format!("{l}.self_attn.o_proj"),
            d.hidden,
            q_width,
            dtype,
        ));
        plan.push(vector(
            b("attn_q_norm"),
            format!("{l}.self_attn.q_norm.weight"),
            d.head_dim,
        ));
        plan.push(vector(
            b("attn_k_norm"),
            format!("{l}.self_attn.k_norm.weight"),
            d.head_dim,
        ));
        plan.push(vector(
            b("ffn_norm"),
            format!("{l}.post_attention_layernorm.weight"),
            d.hidden,
        ));
        plan.push(matrix(
            b("ffn_gate"),
            format!("{l}.mlp.gate_proj"),
            d.ffn,
            d.hidden,
            dtype,
        ));
        plan.push(matrix(
            b("ffn_up"),
            format!("{l}.mlp.up_proj"),
            d.ffn,
            d.hidden,
            dtype,
        ));
        plan.push(matrix(
            b("ffn_down"),
            format!("{l}.mlp.down_proj"),
            d.hidden,
            d.ffn,
            dtype,
        ));
    }
    plan
}

fn file_type(dtype: GgmlType) -> u32 {
    match dtype {
        GgmlType::F32 => 0,
        GgmlType::F16 => 1,
        GgmlType::Q8_0 => 7,
        _ => 14,
    }
}

pub fn convert(model_dir: &Path, output: &Path, dtype: GgmlType) -> Result<ConvertReport> {
    let config = Json::parse(&std::fs::read_to_string(model_dir.join("config.json"))?)?;
    let d = dims(&config)?;
    let tokenizer = Json::parse(&std::fs::read_to_string(model_dir.join("tokenizer.json"))?)?;
    let vocabulary = vocab::from_tokenizer_json(&tokenizer, d.vocab)?;
    let mut st = Safetensors::open(&model_dir.join("model.safetensors"))?;

    let u32_meta = |key: &str, v: usize| (format!("qwen3.{key}"), MetaValue::U32(v as u32));
    let mut metadata = vec![
        (
            "general.architecture".to_string(),
            MetaValue::Str("qwen3".into()),
        ),
        (
            "general.name".to_string(),
            MetaValue::Str("Qwen3 text tower (converted from MLX 4-bit)".into()),
        ),
        (
            "general.file_type".to_string(),
            MetaValue::U32(file_type(dtype)),
        ),
        u32_meta("context_length", d.context),
        u32_meta("embedding_length", d.hidden),
        u32_meta("block_count", d.layers),
        u32_meta("feed_forward_length", d.ffn),
        u32_meta("attention.head_count", d.heads),
        u32_meta("attention.head_count_kv", d.kv_heads),
        u32_meta("attention.key_length", d.head_dim),
        u32_meta("attention.value_length", d.head_dim),
        (
            "qwen3.attention.layer_norm_rms_epsilon".to_string(),
            MetaValue::F32(d.eps as f32),
        ),
        (
            "qwen3.rope.freq_base".to_string(),
            MetaValue::F32(d.theta as f32),
        ),
    ];
    metadata.extend(vocabulary.metadata());
    for (key, field) in [
        ("bos_token_id", "bos_token_id"),
        ("eos_token_id", "eos_token_id"),
    ] {
        if let Some(id) = config
            .get("text_config")
            .and_then(|t| t.get(field))
            .and_then(Json::as_f64)
        {
            metadata.push((format!("tokenizer.ggml.{key}"), MetaValue::U32(id as u32)));
        }
    }
    if let Ok(template) = std::fs::read_to_string(model_dir.join("chat_template.jinja")) {
        metadata.push((
            "tokenizer.chat_template".to_string(),
            MetaValue::Str(template),
        ));
    }

    let plan = plan(&d, dtype);
    let descs: Vec<TensorDesc> = plan.iter().map(|(desc, _)| desc.clone()).collect();
    let writer = BufWriter::with_capacity(1 << 20, File::create(output)?);
    write_gguf(writer, &metadata, &descs, |i| match &plan[i].1 {
        Source::Matrix { prefix, dtype } => {
            let source = MlxQuantized::load(&mut st, prefix, d.group_size)?;
            let mut row = vec![0f32; source.cols];
            let mut out = Vec::with_capacity(source.rows * dtype.row_bytes(source.cols)?);
            for r in 0..source.rows {
                source.dequantize_row(r, &mut row);
                quant::quantize_row(*dtype, &row, &mut out)?;
            }
            Ok(out)
        }
        Source::Vector { name } => {
            let (_, values) = st.read_f32(name)?;
            Ok(values.iter().flat_map(|v| v.to_le_bytes()).collect())
        }
    })?;
    Ok(ConvertReport {
        tensors: plan.len(),
        bytes: std::fs::metadata(output)?.len(),
        dtype,
    })
}
