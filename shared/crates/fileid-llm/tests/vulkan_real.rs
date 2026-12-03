// SPDX-License-Identifier: Apache-2.0
//! The Vulkan path on real weights, against the CPU path. Runs only when `FILEID_LLM_GGUF` names
//! a Qwen3 GGUF and a Vulkan device is available (`FILEID_VULKAN_LIB` for MoltenVK).

use std::fs::File;
use std::io::BufReader;

use fileid_llm::gguf::Gguf;
use fileid_llm::model::{Model, ModelOptions};
use fileid_llm::sampler::argmax;
use fileid_llm::tokenizer::Tokenizer;

const PROMPT: &str = "The quick brown fox jumps over the lazy dog. The capital of France is";

fn load(gpu: bool) -> Option<(Model, Tokenizer)> {
    let path = std::env::var_os("FILEID_LLM_GGUF")?;
    let len = std::fs::metadata(&path).ok()?.len();
    let gguf = Gguf::read(BufReader::new(File::open(&path).ok()?), len).ok()?;
    let mut source = BufReader::with_capacity(1 << 20, File::open(&path).ok()?);
    let options = ModelOptions {
        threads: 4,
        max_ctx: 256,
        isa: None,
    };
    let model = if gpu {
        match Model::load_vulkan(&gguf, &mut source, options, true) {
            Ok(model) => model,
            Err(e) => {
                assert!(std::env::var_os("FILEID_REQUIRE_VULKAN").is_none(), "{e}");
                eprintln!("skipped: {e}");
                return None;
            }
        }
    } else {
        Model::load(&gguf, &mut source, options).ok()?
    };
    Some((model, Tokenizer::from_gguf(&gguf).ok()?))
}

fn relative_difference(a: &[f32], b: &[f32]) -> f32 {
    let scale = a.iter().fold(0f32, |m, v| m.max(v.abs()));
    a.iter().zip(b).fold(0f32, |m, (x, y)| m.max((x - y).abs())) / scale
}

#[test]
fn vulkan_residual_stream_tracks_the_cpu_layer_by_layer() {
    let Some((mut gpu, tokenizer)) = load(true) else {
        return;
    };
    let Some((mut cpu, _)) = load(false) else {
        eprintln!("skipped: the CPU path cannot load this file");
        return;
    };
    cpu.set_llama_attention(false);
    let ids = tokenizer.encode(PROMPT);
    cpu.trace_layers(true);
    gpu.trace_layers(true);
    cpu.forward(&ids).unwrap();
    gpu.forward(&ids).unwrap();
    let (c, g) = (cpu.take_layer_trace(), gpu.take_layer_trace());
    assert_eq!(c.len(), g.len());
    for (i, (a, b)) in c.iter().zip(&g).enumerate() {
        eprintln!(
            "layer {i}: max |diff| / max |cpu| = {:.2e}",
            relative_difference(a, b)
        );
    }
    assert!(relative_difference(&c[0], &g[0]) < 2e-3);
}

#[test]
fn vulkan_prefill_and_decode_agree_and_name_paris() {
    let Some((mut gpu, tokenizer)) = load(true) else {
        return;
    };
    let ids = tokenizer.encode(PROMPT);
    let batched = gpu.forward(&ids).unwrap().to_vec();
    assert_eq!(tokenizer.decode(&[argmax(&batched)]), " Paris");
    gpu.reset();
    let mut stepped = Vec::new();
    for id in &ids {
        stepped = gpu.forward(&[*id]).unwrap().to_vec();
    }
    let worst = batched
        .iter()
        .zip(&stepped)
        .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    eprintln!("prefill vs token-by-token on Vulkan: max |diff| {worst}");
    assert_eq!(argmax(&batched), argmax(&stepped));
    assert!(worst < 1.0);
}
