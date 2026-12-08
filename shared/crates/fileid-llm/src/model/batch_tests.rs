// SPDX-License-Identifier: Apache-2.0
use std::io::Cursor;

use crate::gguf::{GgmlType, Gguf};
use crate::kernel::{Input, Isa, Pool, QMatrix};
use crate::model::synthetic::{HIDDEN, VOCAB, synthetic_gguf};
use crate::model::{Arch, Config, Model, ModelOptions, RopeMode, Weights, text_position};
use crate::quant::activation::QuantizedActivation;
use crate::rng::Rng;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Variant {
    Qwen3,
    Qwen3Vl,
    Qwen2Vl,
    Llama,
    Gemma3,
}

const VARIANTS: [Variant; 5] = [
    Variant::Qwen3,
    Variant::Qwen3Vl,
    Variant::Qwen2Vl,
    Variant::Llama,
    Variant::Gemma3,
];

fn noise(rng: &mut Rng, n: usize, scale: f32, offset: f32) -> Vec<f32> {
    (0..n).map(|_| offset + scale * rng.next_normal()).collect()
}

fn model(dtype: GgmlType, variant: Variant, llama_attention: bool, isa: Isa) -> Model {
    model_with_context(dtype, variant, llama_attention, isa, 256)
}

fn model_with_context(
    dtype: GgmlType,
    variant: Variant,
    llama_attention: bool,
    isa: Isa,
    max_ctx: usize,
) -> Model {
    let bytes = synthetic_gguf(dtype, 77).unwrap();
    let gguf = Gguf::read(Cursor::new(&bytes), bytes.len() as u64).unwrap();
    let mut config = Config::from_gguf(&gguf).unwrap();
    config.max_ctx = max_ctx;
    let mut weights = Weights::load(&gguf, &config, &mut Cursor::new(&bytes)).unwrap();
    let mut rng = Rng::new(9);
    match variant {
        Variant::Qwen3 => {}
        Variant::Qwen3Vl => {
            config.rope_mode = RopeMode::Interleaved;
            config.rope_sections = [10, 11, 11, 0];
        }
        Variant::Qwen2Vl => {
            config.rope_mode = RopeMode::Sectioned;
            config.rope_sections = [8, 12, 12, 0];
            config.qkv_bias = true;
            config.qk_norm = false;
            for layer in &mut weights.layers {
                layer.bq = noise(&mut rng, config.q_width(), 0.1, 0.0);
                layer.bk = noise(&mut rng, config.kv_width(), 0.1, 0.0);
                layer.bv = noise(&mut rng, config.kv_width(), 0.1, 0.0);
            }
        }
        Variant::Llama => {
            config.rope_mode = RopeMode::Adjacent;
            config.qk_norm = false;
        }
        Variant::Gemma3 => {
            config.arch = Arch::Gemma3;
            config.sliding_window = 3;
            config.sliding_pattern = 2;
            config.rope_scale = 0.5;
            config.embed_scale = 4.0;
            config.final_softcap = 30.0;
            for layer in &mut weights.layers {
                layer.post_attn_norm = Some(noise(&mut rng, HIDDEN, 0.1, 1.0));
                layer.post_ffn_norm = Some(noise(&mut rng, HIDDEN, 0.1, 1.0));
            }
        }
    }
    let mut model = Model::new(
        config,
        weights,
        ModelOptions {
            threads: 3,
            max_ctx,
            isa: Some(isa),
        },
    );
    model.set_llama_attention(llama_attention);
    model
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

fn prompt(n: usize, salt: usize) -> Vec<u32> {
    (0..n)
        .map(|i| ((i * 37 + salt * 11 + 5) % 250) as u32)
        .collect()
}

#[test]
fn products_of_inputs_alone_match_products_of_each_input_by_itself() {
    let mut rng = Rng::new(3);
    let (rows, cols) = (37, 512);
    let types = [
        GgmlType::Q8_0,
        GgmlType::Q4_0,
        GgmlType::Q4_1,
        GgmlType::Q5_0,
        GgmlType::Q5_1,
        GgmlType::Q4K,
        GgmlType::Q5K,
        GgmlType::Q6K,
        GgmlType::F16,
        GgmlType::BF16,
        GgmlType::F32,
    ];
    let pool = Pool::new(3);
    for dtype in types {
        let m =
            QMatrix::from_f32(dtype, rows, cols, &noise(&mut rng, rows * cols, 0.05, 0.0)).unwrap();
        for isa in Isa::available() {
            for batch in 1..=9 {
                let xs: Vec<Vec<f32>> = (0..batch)
                    .map(|_| noise(&mut rng, cols, 1.0, 0.0))
                    .collect();
                let acts: Vec<QuantizedActivation> = xs
                    .iter()
                    .map(|x| {
                        let mut a = QuantizedActivation::default();
                        a.quantize_for(x, m.reads_super_activation());
                        a
                    })
                    .collect();
                let inputs: Vec<Input> =
                    xs.iter().zip(&acts).map(|(x, q)| Input { x, q }).collect();
                let mut together = vec![0f32; batch * rows];
                QMatrix::matmul_group_alone(&[&m], &mut [&mut together], &inputs, &pool, isa);
                for (t, input) in inputs.iter().enumerate() {
                    let mut alone = vec![0f32; rows];
                    m.matmul(std::slice::from_ref(input), &mut alone, &pool, isa);
                    assert_eq!(
                        bits(&together[t * rows..(t + 1) * rows]),
                        bits(&alone),
                        "{dtype:?} {isa:?} batch {batch} input {t}"
                    );
                }
            }
        }
    }
}

/// Feeds every sequence its prompt, then `steps[s]` forced tokens, and returns the logits after
/// each fed token: once one sequence at a time through `forward`, once through `decode_batch`.
fn decode_both_ways(model: &mut Model, prompts: &[Vec<u32>], steps: &[usize]) {
    let token = |s: usize, step: usize| ((s * 31 + step * 7 + 3) % VOCAB) as u32;
    let room = prompts.iter().map(Vec::len).max().unwrap() + steps.iter().max().unwrap() + 1;
    let mut alone: Vec<Vec<Vec<u32>>> = Vec::new();
    for (s, prompt) in prompts.iter().enumerate() {
        model.resize_context(room);
        let mut rows = vec![bits(model.forward(prompt).unwrap())];
        for step in 0..steps[s] {
            rows.push(bits(model.forward(&[token(s, step)]).unwrap()));
        }
        alone.push(rows);
    }
    let mut sequences = Vec::new();
    for (s, prompt) in prompts.iter().enumerate() {
        model.resize_context(room);
        assert_eq!(bits(model.forward(prompt).unwrap()), alone[s][0]);
        sequences.push(model.detach_sequence().unwrap());
    }
    let vocab = model.config().vocab;
    for step in 0..*steps.iter().max().unwrap() {
        let live: Vec<usize> = (0..prompts.len()).filter(|s| step < steps[*s]).collect();
        let tokens: Vec<u32> = live.iter().map(|s| token(*s, step)).collect();
        let mut batch: Vec<&mut super::Sequence> = sequences
            .iter_mut()
            .enumerate()
            .filter(|(s, _)| live.contains(s))
            .map(|(_, sequence)| sequence)
            .collect();
        let logits = model.decode_batch(&mut batch, &tokens).unwrap();
        for (row, s) in live.iter().enumerate() {
            assert_eq!(
                bits(&logits[row * vocab..(row + 1) * vocab]),
                alone[*s][step + 1],
                "sequence {s} step {step} of {} together",
                live.len()
            );
        }
    }
    for (s, sequence) in sequences.iter().enumerate() {
        assert_eq!(sequence.len(), prompts[s].len() + steps[s]);
    }
}

#[test]
fn batched_decoding_gives_every_sequence_the_logits_it_gets_alone() {
    let prompts: Vec<Vec<u32>> = [3, 7, 1, 12, 5]
        .iter()
        .enumerate()
        .map(|(s, n)| prompt(*n, s))
        .collect();
    let steps = [6, 2, 4, 6, 1];
    for variant in VARIANTS {
        for dtype in [
            GgmlType::Q8_0,
            GgmlType::Q4_1,
            GgmlType::Q4K,
            GgmlType::Q6K,
            GgmlType::F16,
            GgmlType::F32,
        ] {
            for isa in Isa::available() {
                for llama_attention in [false, true] {
                    let mut m = model(dtype, variant, llama_attention, isa);
                    decode_both_ways(&mut m, &prompts, &steps);
                }
            }
        }
    }
}

#[test]
fn long_contexts_split_attention_the_same_way_in_a_batch() {
    let prompts: Vec<Vec<u32>> = [700, 480, 1]
        .iter()
        .enumerate()
        .map(|(s, n)| prompt(*n, s))
        .collect();
    for variant in [Variant::Qwen3Vl, Variant::Gemma3] {
        for llama_attention in [false, true] {
            let mut m = model_with_context(
                GgmlType::Q8_0,
                variant,
                llama_attention,
                Isa::detect(),
                1024,
            );
            decode_both_ways(&mut m, &prompts, &[3, 40, 2]);
        }
    }
}

#[test]
fn a_batch_of_one_and_a_bad_batch() {
    let mut m = model(GgmlType::Q8_0, Variant::Qwen3, false, Isa::detect());
    decode_both_ways(&mut m, &[prompt(4, 1)], &[3]);
    m.resize_context(5);
    m.forward(&prompt(4, 0)).unwrap();
    let mut sequence = m.detach_sequence().unwrap();
    assert_eq!(m.position(), 0);
    assert!(m.decode_batch(&mut [], &[]).is_err());
    assert!(m.decode_batch(&mut [&mut sequence], &[1, 2]).is_err());
    m.decode_batch(&mut [&mut sequence], &[1]).unwrap();
    assert!(matches!(
        m.decode_batch(&mut [&mut sequence], &[1]),
        Err(crate::LlmError::ContextFull { capacity: 5 })
    ));
}

/// One request shaped like a description: an opening run, image rows, a closing run, then a few
/// greedy tokens. Returns the reused count and every logit row it produced.
fn request(
    model: &mut Model,
    variant: Variant,
    head: &[u32],
    image: u64,
) -> (usize, Vec<Vec<u32>>) {
    let (grid_w, grid_h) = (3, 2);
    let rows = grid_w * grid_h;
    let embeddings = noise(&mut Rng::new(image), rows * HIDDEN, 0.5, 0.0);
    let tail = prompt(4, 9);
    let reused = model.start_with_prefix(head, 64).unwrap();
    let origin = model.next_position();
    let (positions, after): (Vec<[u32; 4]>, usize) = if variant == Variant::Qwen3Vl {
        let t = origin as u32;
        (
            (0..rows)
                .map(|i| [t, t + (i / grid_w) as u32, t + (i % grid_w) as u32, 0])
                .collect(),
            origin + grid_w.max(grid_h),
        )
    } else {
        (
            (0..rows).map(|i| text_position(origin + i)).collect(),
            origin + rows,
        )
    };
    model
        .forward_embeddings_with(
            &embeddings,
            &positions,
            &[],
            after,
            (false, variant == Variant::Gemma3),
        )
        .unwrap();
    let tail_rows = model.embed_tokens(&tail).unwrap();
    let base = model.next_position();
    let tail_positions: Vec<[u32; 4]> = (0..tail.len()).map(|i| text_position(base + i)).collect();
    let mut logits = model
        .forward_embeddings(&tail_rows, &tail_positions, &[], base + tail.len(), true)
        .unwrap()
        .unwrap()
        .to_vec();
    let mut out = vec![bits(&logits)];
    for _ in 0..4 {
        let next = crate::sampler::argmax(&logits);
        logits = model.forward(&[next]).unwrap().to_vec();
        out.push(bits(&logits));
    }
    (reused, out)
}

#[test]
fn a_reused_opening_run_gives_the_logits_of_computing_it_again() {
    let (a, b) = (prompt(9, 1), prompt(9, 2));
    let shorter = prompt(5, 1);
    let schedule: [(&[u32], u64, usize); 6] = [
        (&a, 1, 0),
        (&a, 2, 9),
        (&b, 1, 0),
        (&shorter, 3, 0),
        (&a, 3, 0),
        (&a, 1, 9),
    ];
    for variant in [Variant::Qwen3Vl, Variant::Llama, Variant::Gemma3] {
        for dtype in [GgmlType::Q8_0, GgmlType::Q6K] {
            for llama_attention in [false, true] {
                let isa = Isa::detect();
                let mut cached = model(dtype, variant, llama_attention, isa);
                let mut plain = model(dtype, variant, llama_attention, isa);
                plain.set_prefix_cache(false);
                for (head, image, reused) in schedule {
                    let (hit, with_cache) = request(&mut cached, variant, head, image);
                    let (miss, without) = request(&mut plain, variant, head, image);
                    assert_eq!((hit, miss), (reused, 0), "{variant:?} {dtype:?}");
                    assert_eq!(with_cache, without, "{variant:?} {dtype:?} image {image}");
                }
                cached.set_llama_attention(!llama_attention);
                cached.set_llama_attention(llama_attention);
                assert_eq!(request(&mut cached, variant, &a, 1).0, 0);
            }
        }
    }
}

#[test]
fn a_reused_opening_run_can_leave_for_a_batch() {
    let new = || model(GgmlType::Q8_0, Variant::Qwen3Vl, true, Isa::detect());
    let head = prompt(6, 4);
    let mut m = new();
    let mut sequences = Vec::new();
    for want in [0, 6, 6] {
        assert_eq!(m.start_with_prefix(&head, 64).unwrap(), want);
        sequences.push(m.detach_sequence().unwrap());
    }
    let tokens = [7, 8, 9];
    let mut batch: Vec<&mut super::Sequence> = sequences.iter_mut().collect();
    let logits = m.decode_batch(&mut batch, &tokens).unwrap();
    let vocab = m.config().vocab;
    for (row, token) in tokens.iter().enumerate() {
        let mut alone = new();
        alone.set_prefix_cache(false);
        alone.start_with_prefix(&head, 64).unwrap();
        assert_eq!(
            bits(&logits[row * vocab..(row + 1) * vocab]),
            bits(alone.forward(&[*token]).unwrap())
        );
    }
}
