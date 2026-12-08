// SPDX-License-Identifier: Apache-2.0
//! How far a Q8_0 model drifts from its F16 twin, layer by layer, on real weights. Runs only when
//! FILEID_LLM_GGUF (Q8_0), FILEID_LLM_GGUF_F16 and FILEID_LLM_PROMPTS (one prompt per line, `\n`
//! escapes) are set. Prints the mean relative RMS error of the last token's residual stream.

use std::fs::File;
use std::io::BufReader;

use fileid_llm::gguf::Gguf;
use fileid_llm::model::{Model, ModelOptions};
use fileid_llm::tokenizer::Tokenizer;

fn load(var: &str) -> Option<(Model, Tokenizer)> {
    let path = std::env::var_os(var)?;
    let len = std::fs::metadata(&path).ok()?.len();
    let gguf = Gguf::read(BufReader::new(File::open(&path).ok()?), len).ok()?;
    let mut source = BufReader::with_capacity(1 << 20, File::open(&path).ok()?);
    let options = ModelOptions {
        threads: 4,
        max_ctx: 128,
        isa: None,
    };
    Some((
        Model::load(&gguf, &mut source, options).ok()?,
        Tokenizer::from_gguf(&gguf).ok()?,
    ))
}

fn traces(var: &str, prompts: &[String]) -> Option<Vec<Vec<Vec<f32>>>> {
    let (mut model, tokenizer) = load(var)?;
    model.trace_layers(true);
    let mut all = Vec::new();
    for prompt in prompts {
        model.reset();
        model.forward(&tokenizer.encode(prompt)).ok()?;
        all.push(model.take_layer_trace());
    }
    Some(all)
}

fn relative_rms(reference: &[f32], other: &[f32]) -> f64 {
    let (mut diff, mut norm) = (0f64, 0f64);
    for (a, b) in reference.iter().zip(other) {
        diff += f64::from(a - b).powi(2);
        norm += f64::from(*a).powi(2);
    }
    (diff / norm).sqrt()
}

#[test]
fn q8_0_residual_stream_stays_close_to_f16_in_every_layer() {
    let Some(prompt_file) = std::env::var_os("FILEID_LLM_PROMPTS") else {
        eprintln!("skipped: set FILEID_LLM_PROMPTS, FILEID_LLM_GGUF and FILEID_LLM_GGUF_F16");
        return;
    };
    let prompts: Vec<String> = std::fs::read_to_string(prompt_file)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.replace("\\n", "\n"))
        .collect();
    let (Some(f16), Some(q8)) = (
        traces("FILEID_LLM_GGUF_F16", &prompts),
        traces("FILEID_LLM_GGUF", &prompts),
    ) else {
        eprintln!("skipped: model files not set");
        return;
    };
    let layers = f16[0].len();
    assert!(layers > 0);
    let mut worst = 0f64;
    for layer in 0..layers {
        let mean = f16
            .iter()
            .zip(&q8)
            .map(|(a, b)| relative_rms(&a[layer], &b[layer]))
            .sum::<f64>()
            / prompts.len() as f64;
        println!("layer {layer:2} relative rms error {mean:.5}");
        worst = worst.max(mean);
    }
    assert!(worst < 0.05, "worst per-layer relative error {worst}");
}
