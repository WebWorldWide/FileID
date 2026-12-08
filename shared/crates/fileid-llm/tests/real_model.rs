// SPDX-License-Identifier: Apache-2.0
//! Gate G4 on real weights. Runs only when FILEID_LLM_GGUF names a converted Qwen3 GGUF.

use std::fs::File;
use std::io::BufReader;

use fileid_llm::gguf::Gguf;
use fileid_llm::model::{Model, ModelOptions};
use fileid_llm::sampler::argmax;
use fileid_llm::tokenizer::Tokenizer;

fn load(threads: usize) -> Option<(Model, Tokenizer)> {
    let path = std::env::var_os("FILEID_LLM_GGUF")?;
    let len = std::fs::metadata(&path).ok()?.len();
    let gguf = Gguf::read(BufReader::new(File::open(&path).ok()?), len).ok()?;
    let mut source = BufReader::with_capacity(1 << 20, File::open(&path).ok()?);
    let model = Model::load(
        &gguf,
        &mut source,
        ModelOptions {
            threads,
            max_ctx: 128,
            isa: None,
        },
    )
    .ok()?;
    Some((model, Tokenizer::from_gguf(&gguf).ok()?))
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).fold(0.0, |m, (x, y)| m.max((x - y).abs()))
}

#[test]
fn real_model_prefill_decode_and_thread_invariance() {
    let Some((mut batched, tokenizer)) = load(4) else {
        eprintln!("skipped: set FILEID_LLM_GGUF to a converted Qwen3 GGUF");
        return;
    };
    let ids =
        tokenizer.encode("The quick brown fox jumps over the lazy dog. The capital of France is");
    let from_prefill = batched.forward(&ids).unwrap().to_vec();
    assert_eq!(tokenizer.decode(&[argmax(&from_prefill)]), " Paris");

    let (mut stepped, _) = load(4).unwrap();
    let mut from_decode = Vec::new();
    for id in &ids {
        from_decode = stepped.forward(&[*id]).unwrap().to_vec();
    }
    assert!(
        max_diff(&from_prefill, &from_decode) < 1e-2,
        "prefill vs decode {}",
        max_diff(&from_prefill, &from_decode)
    );
    assert_eq!(argmax(&from_prefill), argmax(&from_decode));

    let (mut single, _) = load(1).unwrap();
    let (mut many, _) = load(8).unwrap();
    let one = single.forward(&ids).unwrap().to_vec();
    let eight = many.forward(&ids).unwrap().to_vec();
    assert!(
        max_diff(&one, &eight) <= 1e-5,
        "threads 1 vs 8 {}",
        max_diff(&one, &eight)
    );
    assert!(max_diff(&one, &from_prefill) <= 1e-5);
}
