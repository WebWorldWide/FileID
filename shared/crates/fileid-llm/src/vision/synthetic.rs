// SPDX-License-Identifier: Apache-2.0
//! Random-weight miniature projector GGUF for tests that must run without real weights.

use crate::error::Result;
use crate::gguf::{GgmlType, MetaValue, TensorDesc, write_gguf};
use crate::quant;
use crate::rng::Rng;

pub const HIDDEN: usize = 64;
pub const HEADS: usize = 4;
pub const FFN: usize = 128;
pub const PATCH: usize = 8;
pub const IMAGE_SIZE: usize = 32;
pub const PROJECTION: usize = 32;
pub const LAYERS: usize = 2;
pub const DEEPSTACK_LAYER: usize = 1;

fn uint(key: &str, v: usize) -> (String, MetaValue) {
    (key.to_string(), MetaValue::U32(v as u32))
}

pub fn synthetic_mmproj(seed: u64) -> Result<Vec<u8>> {
    let merged = HIDDEN * 4;
    let metadata = vec![
        (
            "general.architecture".to_string(),
            MetaValue::Str("clip".into()),
        ),
        (
            "clip.projector_type".to_string(),
            MetaValue::Str("qwen3vl_merger".into()),
        ),
        uint("clip.vision.block_count", LAYERS),
        uint("clip.vision.embedding_length", HIDDEN),
        uint("clip.vision.feed_forward_length", FFN),
        uint("clip.vision.attention.head_count", HEADS),
        uint("clip.vision.patch_size", PATCH),
        uint("clip.vision.image_size", IMAGE_SIZE),
        uint("clip.vision.projection_dim", PROJECTION),
        uint("clip.vision.spatial_merge_size", 2),
        (
            "clip.vision.attention.layer_norm_epsilon".to_string(),
            MetaValue::F32(1e-6),
        ),
        (
            "clip.vision.image_mean".to_string(),
            MetaValue::Array(vec![MetaValue::F32(0.5); 3]),
        ),
        (
            "clip.vision.image_std".to_string(),
            MetaValue::Array(vec![MetaValue::F32(0.5); 3]),
        ),
        (
            "clip.vision.is_deepstack_layers".to_string(),
            MetaValue::Array(
                (0..LAYERS)
                    .map(|i| MetaValue::Bool(i == DEEPSTACK_LAYER))
                    .collect(),
            ),
        ),
    ];
    let mut specs: Vec<(String, Vec<u64>, GgmlType, f32)> = Vec::new();
    let mut vector = |name: String, n: usize, scale: f32| {
        specs.push((name, vec![n as u64], GgmlType::F32, scale));
    };
    let mut names = Vec::new();
    for suffix in ["weight", "weight.1"] {
        names.push((
            format!("v.patch_embd.{suffix}"),
            vec![PATCH as u64, PATCH as u64, 3, HIDDEN as u64],
            GgmlType::F32,
            0.1,
        ));
    }
    names.push((
        "v.position_embd.weight".into(),
        vec![HIDDEN as u64, ((IMAGE_SIZE / PATCH).pow(2)) as u64],
        GgmlType::F32,
        0.1,
    ));
    let matrix = |name: String, cols: usize, rows: usize| {
        (name, vec![cols as u64, rows as u64], GgmlType::Q8_0, 0.05)
    };
    let linear = |base: String, cols: usize, rows: usize, out: &mut Vec<_>| {
        out.push(matrix(format!("{base}.weight"), cols, rows));
        out.push((
            format!("{base}.bias"),
            vec![rows as u64],
            GgmlType::F32,
            0.05,
        ));
    };
    let mut pairs: Vec<(String, usize)> = vec![("v.patch_embd.bias".into(), HIDDEN)];
    for i in 0..LAYERS {
        for norm in ["ln1", "ln2"] {
            pairs.push((format!("v.blk.{i}.{norm}.weight"), HIDDEN));
            pairs.push((format!("v.blk.{i}.{norm}.bias"), HIDDEN));
        }
        linear(
            format!("v.blk.{i}.attn_qkv"),
            HIDDEN,
            3 * HIDDEN,
            &mut names,
        );
        linear(format!("v.blk.{i}.attn_out"), HIDDEN, HIDDEN, &mut names);
        linear(format!("v.blk.{i}.ffn_up"), HIDDEN, FFN, &mut names);
        linear(format!("v.blk.{i}.ffn_down"), FFN, HIDDEN, &mut names);
    }
    pairs.push(("v.post_ln.weight".into(), HIDDEN));
    pairs.push(("v.post_ln.bias".into(), HIDDEN));
    linear("mm.0".into(), merged, merged, &mut names);
    linear("mm.2".into(), merged, PROJECTION, &mut names);
    let ds = format!("v.deepstack.{DEEPSTACK_LAYER}");
    pairs.push((format!("{ds}.norm.weight"), merged));
    pairs.push((format!("{ds}.norm.bias"), merged));
    linear(format!("{ds}.fc1"), merged, merged, &mut names);
    linear(format!("{ds}.fc2"), merged, PROJECTION, &mut names);
    for (name, n) in pairs {
        let scale = if name.ends_with(".weight") { 0.0 } else { 0.05 };
        vector(name, n, scale);
    }
    specs.extend(names);

    let descs: Vec<TensorDesc> = specs
        .iter()
        .map(|(name, dims, dtype, _)| TensorDesc {
            name: name.clone(),
            dims: dims.clone(),
            dtype: *dtype,
        })
        .collect();
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    write_gguf(&mut out, &metadata, &descs, |i| {
        let (_, dims, dtype, scale) = &specs[i];
        let n: usize = dims.iter().product::<u64>() as usize;
        let is_scale = *scale == 0.0;
        let values: Vec<f32> = if is_scale {
            (0..n).map(|_| 1.0 + 0.1 * rng.next_normal()).collect()
        } else {
            (0..n).map(|_| scale * rng.next_normal()).collect()
        };
        let mut bytes = Vec::new();
        for row in values.chunks_exact(dims[0] as usize) {
            quant::quantize_row(*dtype, row, &mut bytes)?;
        }
        Ok(bytes)
    })?;
    Ok(out)
}
