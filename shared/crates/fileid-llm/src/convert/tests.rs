// SPDX-License-Identifier: Apache-2.0
use std::io::Cursor;
use std::path::{Path, PathBuf};

use super::testing::write_file;
use super::*;
use crate::model::{Model, ModelOptions};
use crate::rng::Rng;
use crate::tokenizer::{ByteMap, Tokenizer};

const HIDDEN: usize = 64;
const HEAD_DIM: usize = 32;
const FFN: usize = 128;
const VOCAB: usize = 260;

type Tensor = (String, &'static str, Vec<usize>, Vec<u8>);

fn bf16(v: f32) -> [u8; 2] {
    ((v.to_bits() >> 16) as u16).to_le_bytes()
}

fn mlx_matrix(
    prefix: &str,
    rows: usize,
    cols: usize,
    rng: &mut Rng,
    expected: &mut Vec<(String, Vec<f32>)>,
) -> Vec<Tensor> {
    let groups = cols / 64;
    let scales: Vec<f32> = (0..rows * groups)
        .map(|_| [0.03125, 0.0625, 0.125][(rng.next_u64() % 3) as usize])
        .collect();
    let mut words = Vec::new();
    let mut dequantized = Vec::new();
    for r in 0..rows {
        for w in 0..cols / 8 {
            let mut word = 0u32;
            for j in 0..8 {
                let q = (rng.next_u64() % 16) as u32;
                word |= q << (4 * j);
                let scale = scales[r * groups + (w * 8 + j) / 64];
                dequantized.push(scale * (q as f32 - 8.0));
            }
            words.extend_from_slice(&word.to_le_bytes());
        }
    }
    expected.push((prefix.to_string(), dequantized));
    vec![
        (
            format!("{prefix}.weight"),
            "U32",
            vec![rows, cols / 8],
            words,
        ),
        (
            format!("{prefix}.scales"),
            "BF16",
            vec![rows, groups],
            scales.iter().flat_map(|s| bf16(*s)).collect(),
        ),
        (
            format!("{prefix}.biases"),
            "BF16",
            vec![rows, groups],
            scales.iter().flat_map(|s| bf16(-8.0 * s)).collect(),
        ),
    ]
}

fn norm(name: &str, len: usize) -> Tensor {
    (
        name.to_string(),
        "BF16",
        vec![len],
        (0..len).flat_map(|_| bf16(1.0)).collect(),
    )
}

fn write_checkpoint(dir: &Path) -> Vec<(String, Vec<f32>)> {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("config.json"),
        format!(
            r#"{{"quantization":{{"group_size":64,"bits":4}},"text_config":{{"vocab_size":{VOCAB},"max_position_embeddings":512,
            "hidden_size":{HIDDEN},"intermediate_size":{FFN},"num_hidden_layers":1,"num_attention_heads":2,"num_key_value_heads":1,
            "head_dim":{HEAD_DIM},"rms_norm_eps":1e-6,"rope_theta":10000,"bos_token_id":257,"eos_token_id":258}}}}"#
        ),
    )
    .unwrap();
    let map = ByteMap::new();
    let vocab: Vec<String> = (0..=255u8)
        .map(|b| format!("{:?}:{b}", map.char_of(b).to_string()))
        .collect();
    std::fs::write(
        dir.join("tokenizer.json"),
        format!(
            r#"{{"added_tokens":[{{"id":256,"content":"<|im_start|>","special":true}},{{"id":257,"content":"<|im_end|>","special":true}}],
            "model":{{"type":"BPE","vocab":{{{}}},"merges":[]}}}}"#,
            vocab.join(",")
        ),
    )
    .unwrap();

    let mut rng = Rng::new(404);
    let mut expected = Vec::new();
    let mut tensors: Vec<Tensor> = mlx_matrix(
        "language_model.model.embed_tokens",
        VOCAB,
        HIDDEN,
        &mut rng,
        &mut expected,
    );
    tensors.push(norm("language_model.model.norm.weight", HIDDEN));
    let l = "language_model.model.layers.0";
    tensors.push(norm(&format!("{l}.input_layernorm.weight"), HIDDEN));
    tensors.push(norm(
        &format!("{l}.post_attention_layernorm.weight"),
        HIDDEN,
    ));
    tensors.push(norm(&format!("{l}.self_attn.q_norm.weight"), HEAD_DIM));
    tensors.push(norm(&format!("{l}.self_attn.k_norm.weight"), HEAD_DIM));
    for (part, rows, cols) in [
        ("self_attn.q_proj", 2 * HEAD_DIM, HIDDEN),
        ("self_attn.k_proj", HEAD_DIM, HIDDEN),
        ("self_attn.v_proj", HEAD_DIM, HIDDEN),
        ("self_attn.o_proj", HIDDEN, 2 * HEAD_DIM),
        ("mlp.gate_proj", FFN, HIDDEN),
        ("mlp.up_proj", FFN, HIDDEN),
        ("mlp.down_proj", HIDDEN, FFN),
    ] {
        tensors.extend(mlx_matrix(
            &format!("{l}.{part}"),
            rows,
            cols,
            &mut rng,
            &mut expected,
        ));
    }
    let borrowed: Vec<(&str, &str, Vec<usize>, Vec<u8>)> = tensors
        .iter()
        .map(|(n, d, s, b)| (n.as_str(), *d, s.clone(), b.clone()))
        .collect();
    write_file(&dir.join("model.safetensors"), &borrowed);
    expected
}

fn scratch(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("fileid-llm-{tag}-{}", std::process::id()))
}

fn read_back(gguf: &crate::gguf::Gguf, bytes: &[u8], name: &str) -> Vec<f32> {
    let info = gguf.tensor(name).unwrap();
    let raw = gguf.read_tensor(&mut Cursor::new(bytes), info).unwrap();
    let cols = info.dims[0] as usize;
    let row_bytes = info.dtype.row_bytes(cols).unwrap();
    let mut out = Vec::new();
    for row in raw.chunks_exact(row_bytes) {
        let mut values = vec![0f32; cols];
        crate::quant::dequantize_row(info.dtype, row, &mut values).unwrap();
        out.extend(values);
    }
    out
}

#[test]
fn converted_weights_match_the_mlx_dequantisation_and_the_model_runs() {
    let dir = scratch("convert");
    let expected = write_checkpoint(&dir);
    for (dtype, tolerance) in [(GgmlType::Q8_0, 0.125 * 8.0 / 127.0), (GgmlType::F16, 1e-3)] {
        let out = dir.join("out.gguf");
        let report = convert(&dir, &out, dtype).unwrap();
        assert_eq!(report.tensors, 2 + 11);
        let bytes = std::fs::read(&out).unwrap();
        let gguf = crate::gguf::Gguf::read(Cursor::new(&bytes), bytes.len() as u64).unwrap();
        let lm = "language_model.model";
        let names = [
            (format!("{lm}.embed_tokens"), "token_embd.weight"),
            (
                format!("{lm}.layers.0.self_attn.q_proj"),
                "blk.0.attn_q.weight",
            ),
            (
                format!("{lm}.layers.0.mlp.down_proj"),
                "blk.0.ffn_down.weight",
            ),
        ];
        for (prefix, gguf_name) in names {
            let want = &expected.iter().find(|(p, _)| *p == prefix).unwrap().1;
            let got = read_back(&gguf, &bytes, gguf_name);
            let worst = want
                .iter()
                .zip(&got)
                .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(
                worst <= tolerance,
                "{dtype:?} {gguf_name}: worst error {worst}"
            );
        }
        assert_eq!(
            gguf.meta("general.architecture").unwrap().as_str(),
            Some("qwen3")
        );
        assert_eq!(
            gguf.tensor("output_norm.weight").unwrap().dtype,
            GgmlType::F32
        );

        let tokenizer = Tokenizer::from_gguf(&gguf).unwrap();
        assert_eq!(tokenizer.vocab_size(), VOCAB);
        let ids = tokenizer.encode("hi<|im_end|>");
        assert_eq!(tokenizer.decode(&ids), "hi<|im_end|>");
        let mut model = Model::load(
            &gguf,
            &mut Cursor::new(&bytes),
            ModelOptions {
                threads: 2,
                max_ctx: 32,
                isa: None,
            },
        )
        .unwrap();
        let logits = model.forward(&ids).unwrap();
        assert_eq!(logits.len(), VOCAB);
        assert!(logits.iter().all(|v| v.is_finite()));
    }
    assert!(
        convert(&dir, &dir.join("q4.gguf"), GgmlType::Q4K).is_err(),
        "64-wide rows cannot hold Q4_K blocks"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn missing_or_mismatched_inputs_are_errors() {
    let dir = scratch("convert-bad");
    std::fs::create_dir_all(&dir).unwrap();
    assert!(convert(&dir, &dir.join("o.gguf"), GgmlType::Q8_0).is_err());
    write_checkpoint(&dir);
    std::fs::write(dir.join("config.json"), "{}").unwrap();
    assert!(convert(&dir, &dir.join("o.gguf"), GgmlType::Q8_0).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
