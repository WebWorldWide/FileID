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

/// One tensor of a generated projector: name, GGUF dimensions, type, and the standard deviation
/// of its random values (`None` for a norm weight around one).
type Spec = (String, Vec<u64>, GgmlType, Option<f32>);

fn write_projector(
    metadata: Vec<(String, MetaValue)>,
    specs: &[Spec],
    seed: u64,
) -> Result<Vec<u8>> {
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
        let n = dims.iter().product::<u64>() as usize;
        let values: Vec<f32> = match scale {
            None => (0..n).map(|_| 1.0 + 0.1 * rng.next_normal()).collect(),
            Some(s) => (0..n).map(|_| s * rng.next_normal()).collect(),
        };
        let mut bytes = Vec::new();
        for row in values.chunks_exact(dims[0] as usize) {
            quant::quantize_row(*dtype, row, &mut bytes)?;
        }
        Ok(bytes)
    })?;
    Ok(out)
}

fn clip_metadata(
    projector: &str,
    (layers, hidden, heads, ffn): (usize, usize, usize, usize),
    (patch, image, projection): (usize, usize, usize),
) -> Vec<(String, MetaValue)> {
    vec![
        (
            "general.architecture".to_string(),
            MetaValue::Str("clip".into()),
        ),
        (
            "clip.projector_type".to_string(),
            MetaValue::Str(projector.into()),
        ),
        uint("clip.vision.block_count", layers),
        uint("clip.vision.embedding_length", hidden),
        uint("clip.vision.feed_forward_length", ffn),
        uint("clip.vision.attention.head_count", heads),
        uint("clip.vision.patch_size", patch),
        uint("clip.vision.image_size", image),
        uint("clip.vision.projection_dim", projection),
        (
            "clip.vision.attention.layer_norm_epsilon".to_string(),
            MetaValue::F32(1e-5),
        ),
        (
            "clip.vision.image_mean".to_string(),
            MetaValue::Array(vec![MetaValue::F32(0.5); 3]),
        ),
        (
            "clip.vision.image_std".to_string(),
            MetaValue::Array(vec![MetaValue::F32(0.5); 3]),
        ),
    ]
}

fn weight(name: String, (rows, cols): (usize, usize), dtype: GgmlType, scale: f32) -> Spec {
    (name, vec![cols as u64, rows as u64], dtype, Some(scale))
}

fn vector(name: String, n: usize, scale: Option<f32>) -> Spec {
    (name, vec![n as u64], GgmlType::F32, scale)
}

/// A miniature Qwen2.5-VL projector: RMS norms, separate projections with biases, a gated
/// feed-forward with Q8_0 weights, window attention on every first of two layers.
pub fn synthetic_qwen25_mmproj(seed: u64) -> Result<Vec<u8>> {
    let (hidden, ffn, merged) = (HIDDEN, 96, HIDDEN * 4);
    let mut metadata = clip_metadata(
        "qwen2.5vl_merger",
        (LAYERS, hidden, HEADS, ffn),
        (PATCH, IMAGE_SIZE, PROJECTION),
    );
    metadata.push(uint("clip.vision.n_wa_pattern", 2));
    metadata.push(uint("clip.vision.window_size", 2 * 2 * PATCH));
    let q8 = GgmlType::Q8_0;
    let mut specs = Vec::new();
    for suffix in ["weight", "weight.1"] {
        specs.push((
            format!("v.patch_embd.{suffix}"),
            vec![PATCH as u64, PATCH as u64, 3, hidden as u64],
            GgmlType::F32,
            Some(0.1),
        ));
    }
    for i in 0..LAYERS {
        let b = |part: &str| format!("v.blk.{i}.{part}");
        specs.push(vector(b("ln1.weight"), hidden, None));
        specs.push(vector(b("ln2.weight"), hidden, None));
        for part in ["attn_q", "attn_k", "attn_v", "attn_out"] {
            specs.push(weight(
                b(&format!("{part}.weight")),
                (hidden, hidden),
                q8,
                0.08,
            ));
            specs.push(vector(b(&format!("{part}.bias")), hidden, Some(0.05)));
        }
        for part in ["ffn_gate", "ffn_up"] {
            specs.push(weight(
                b(&format!("{part}.weight")),
                (ffn, hidden),
                q8,
                0.08,
            ));
            specs.push(vector(b(&format!("{part}.bias")), ffn, Some(0.05)));
        }
        specs.push(weight(b("ffn_down.weight"), (hidden, ffn), q8, 0.08));
        specs.push(vector(b("ffn_down.bias"), hidden, Some(0.05)));
    }
    specs.push(vector("v.post_ln.weight".into(), hidden, None));
    specs.push(weight("mm.0.weight".into(), (merged, merged), q8, 0.05));
    specs.push(vector("mm.0.bias".into(), merged, Some(0.05)));
    specs.push(weight("mm.2.weight".into(), (PROJECTION, merged), q8, 0.05));
    specs.push(vector("mm.2.bias".into(), PROJECTION, Some(0.05)));
    write_projector(metadata, &specs, seed)
}

/// A miniature Pixtral projector: half-precision weights without biases, a pre-norm, 2-D rotary
/// on adjacent pairs, the unfolding patch merger and a row-break token.
pub fn synthetic_pixtral_mmproj(seed: u64) -> Result<Vec<u8>> {
    let (hidden, ffn, merged) = (HIDDEN, 80, HIDDEN * 4);
    let metadata = clip_metadata(
        "pixtral",
        (LAYERS, hidden, HEADS, ffn),
        (PATCH, IMAGE_SIZE, PROJECTION),
    );
    let f16 = GgmlType::F16;
    let mut specs = vec![(
        "v.patch_embd.weight".to_string(),
        vec![PATCH as u64, PATCH as u64, 3, hidden as u64],
        f16,
        Some(0.1),
    )];
    specs.push(vector("v.pre_ln.weight".into(), hidden, None));
    for i in 0..LAYERS {
        let b = |part: &str| format!("v.blk.{i}.{part}");
        specs.push(vector(b("ln1.weight"), hidden, None));
        specs.push(vector(b("ln2.weight"), hidden, None));
        for part in ["attn_q", "attn_k", "attn_v", "attn_out"] {
            specs.push(weight(
                b(&format!("{part}.weight")),
                (hidden, hidden),
                f16,
                0.08,
            ));
        }
        specs.push(weight(b("ffn_gate.weight"), (ffn, hidden), f16, 0.08));
        specs.push(weight(b("ffn_up.weight"), (ffn, hidden), f16, 0.08));
        specs.push(weight(b("ffn_down.weight"), (hidden, ffn), f16, 0.08));
    }
    specs.push(vector("mm.input_norm.weight".into(), hidden, None));
    specs.push(weight(
        "mm.patch_merger.weight".into(),
        (hidden, merged),
        f16,
        0.05,
    ));
    specs.push(weight(
        "mm.1.weight".into(),
        (PROJECTION, hidden),
        f16,
        0.08,
    ));
    specs.push(vector("mm.1.bias".into(), PROJECTION, Some(0.05)));
    specs.push(weight(
        "mm.2.weight".into(),
        (PROJECTION, PROJECTION),
        f16,
        0.08,
    ));
    specs.push(vector("mm.2.bias".into(), PROJECTION, Some(0.05)));
    specs.push(vector(
        "v.token_embd.img_break".into(),
        PROJECTION,
        Some(0.5),
    ));
    write_projector(metadata, &specs, seed)
}

pub const SIGLIP_HIDDEN: usize = 72;
pub const SIGLIP_PATCH: usize = 4;
pub const SIGLIP_IMAGE: usize = 32;
pub const SIGLIP_POOL: usize = 2;

/// A miniature Gemma 3 SigLIP projector: half-precision weights, a head size that is not a
/// multiple of 16 and a feed-forward width that is not a multiple of 32.
pub fn synthetic_siglip_mmproj(seed: u64) -> Result<Vec<u8>> {
    let (hidden, heads, ffn) = (SIGLIP_HIDDEN, 2, 104);
    let mut metadata = clip_metadata(
        "gemma3",
        (LAYERS, hidden, heads, ffn),
        (SIGLIP_PATCH, SIGLIP_IMAGE, PROJECTION),
    );
    metadata.push(uint("clip.vision.projector.scale_factor", SIGLIP_POOL));
    let f16 = GgmlType::F16;
    let grid = SIGLIP_IMAGE / SIGLIP_PATCH;
    let mut specs = vec![
        (
            "v.patch_embd.weight".to_string(),
            vec![SIGLIP_PATCH as u64, SIGLIP_PATCH as u64, 3, hidden as u64],
            f16,
            Some(0.1),
        ),
        vector("v.patch_embd.bias".into(), hidden, Some(0.05)),
        (
            "v.position_embd.weight".to_string(),
            vec![hidden as u64, (grid * grid) as u64],
            GgmlType::F32,
            Some(0.1),
        ),
    ];
    for i in 0..LAYERS {
        let b = |part: &str| format!("v.blk.{i}.{part}");
        for norm in ["ln1", "ln2"] {
            specs.push(vector(b(&format!("{norm}.weight")), hidden, None));
            specs.push(vector(b(&format!("{norm}.bias")), hidden, Some(0.05)));
        }
        for part in ["attn_q", "attn_k", "attn_v", "attn_out"] {
            specs.push(weight(
                b(&format!("{part}.weight")),
                (hidden, hidden),
                f16,
                0.08,
            ));
            specs.push(vector(b(&format!("{part}.bias")), hidden, Some(0.05)));
        }
        specs.push(weight(b("ffn_up.weight"), (ffn, hidden), f16, 0.08));
        specs.push(vector(b("ffn_up.bias"), ffn, Some(0.05)));
        specs.push(weight(b("ffn_down.weight"), (hidden, ffn), f16, 0.08));
        specs.push(vector(b("ffn_down.bias"), hidden, Some(0.05)));
    }
    specs.push(vector("v.post_ln.weight".into(), hidden, None));
    specs.push(vector("v.post_ln.bias".into(), hidden, Some(0.05)));
    specs.push(vector("mm.soft_emb_norm.weight".into(), hidden, None));
    specs.push((
        "mm.input_projection.weight".to_string(),
        vec![PROJECTION as u64, hidden as u64],
        f16,
        Some(0.08),
    ));
    write_projector(metadata, &specs, seed)
}
