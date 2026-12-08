// SPDX-License-Identifier: Apache-2.0
use std::io::Cursor;

use super::synthetic::{VOCAB, synthetic_gguf};
use super::{Model, ModelOptions};
use crate::error::LlmError;
use crate::gguf::{GgmlType, Gguf};
use crate::kernel::Isa;

fn model(dtype: GgmlType, threads: usize, max_ctx: usize, isa: Option<Isa>) -> Model {
    let bytes = synthetic_gguf(dtype, 77).unwrap();
    let gguf = Gguf::read(Cursor::new(&bytes), bytes.len() as u64).unwrap();
    Model::load(
        &gguf,
        &mut Cursor::new(&bytes),
        ModelOptions {
            threads,
            max_ctx,
            isa,
        },
    )
    .unwrap()
}

const ALL_TYPES: [GgmlType; 11] = [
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

fn prompt(n: usize) -> Vec<u32> {
    (0..n).map(|i| ((i * 37 + 11) % 250) as u32).collect()
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).fold(0.0, |m, (x, y)| m.max((x - y).abs()))
}

fn argmax(x: &[f32]) -> usize {
    x.iter()
        .enumerate()
        .fold(
            (0, f32::MIN),
            |m, (i, v)| if *v > m.1 { (i, *v) } else { m },
        )
        .0
}

#[test]
fn config_is_read_from_metadata() {
    let m = model(GgmlType::Q8_0, 1, 64, None);
    let c = m.config();
    assert_eq!(
        (
            c.n_layers,
            c.hidden,
            c.n_heads,
            c.n_kv_heads,
            c.head_dim,
            c.vocab
        ),
        (2, 256, 4, 2, 64, VOCAB)
    );
    assert_eq!(c.rope_theta, 10_000.0);
    assert_eq!(m.context_capacity(), 64);
}

#[test]
fn prefill_equals_token_by_token_decode() {
    for dtype in ALL_TYPES {
        let tokens = prompt(19);
        let mut batched = model(dtype, 2, 64, None);
        let from_prefill = batched.forward(&tokens).unwrap().to_vec();
        let mut stepped = model(dtype, 2, 64, None);
        let mut from_decode = Vec::new();
        for t in &tokens {
            from_decode = stepped.forward(&[*t]).unwrap().to_vec();
        }
        let tolerance = 1e-3;
        assert!(
            max_diff(&from_prefill, &from_decode) < tolerance,
            "{dtype:?}: {}",
            max_diff(&from_prefill, &from_decode)
        );
        assert_eq!(argmax(&from_prefill), argmax(&from_decode), "{dtype:?}");
        assert_eq!(batched.position(), tokens.len());
    }
}

#[test]
fn splitting_a_prefill_across_calls_gives_the_same_logits() {
    let tokens = prompt(24);
    let mut whole = model(GgmlType::F16, 3, 64, None);
    let want = whole.forward(&tokens).unwrap().to_vec();
    let mut split = model(GgmlType::F16, 3, 64, None);
    split.forward(&tokens[..10]).unwrap();
    let got = split.forward(&tokens[10..]).unwrap().to_vec();
    assert!(max_diff(&want, &got) < 1e-3);
}

#[test]
fn thread_count_does_not_change_logits() {
    for dtype in ALL_TYPES {
        let tokens = prompt(12);
        let reference = model(dtype, 1, 64, None).forward(&tokens).unwrap().to_vec();
        for threads in [2, 5, 8] {
            let got = model(dtype, threads, 64, None)
                .forward(&tokens)
                .unwrap()
                .to_vec();
            assert!(
                max_diff(&reference, &got) <= 1e-5,
                "{dtype:?} {threads} threads"
            );
            assert_eq!(argmax(&reference), argmax(&got));
        }
    }
}

#[cfg(target_arch = "aarch64")]
#[test]
fn neon_and_scalar_paths_give_identical_logits() {
    if Isa::detect() != Isa::Neon {
        return;
    }
    let tokens = prompt(10);
    for dtype in ALL_TYPES {
        let neon = model(dtype, 2, 64, Some(Isa::Neon))
            .forward(&tokens)
            .unwrap()
            .to_vec();
        let scalar = model(dtype, 2, 64, Some(Isa::Scalar))
            .forward(&tokens)
            .unwrap()
            .to_vec();
        assert_eq!(
            neon.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            scalar.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            "{dtype:?}"
        );
    }
}

#[test]
fn output_is_deterministic_and_context_matters() {
    let a = model(GgmlType::Q8_0, 2, 64, None)
        .forward(&prompt(8))
        .unwrap()
        .to_vec();
    let b = model(GgmlType::Q8_0, 2, 64, None)
        .forward(&prompt(8))
        .unwrap()
        .to_vec();
    assert_eq!(a, b);
    let mut other = prompt(8);
    other[0] += 1;
    let c = model(GgmlType::Q8_0, 2, 64, None)
        .forward(&other)
        .unwrap()
        .to_vec();
    assert!(max_diff(&a, &c) > 1e-4);
    assert!(a.iter().all(|v| v.is_finite()));
}

#[test]
fn reset_forgets_the_prompt() {
    let mut m = model(GgmlType::Q8_0, 1, 64, None);
    let first = m.forward(&prompt(6)).unwrap().to_vec();
    m.reset();
    assert_eq!(m.position(), 0);
    let again = m.forward(&prompt(6)).unwrap().to_vec();
    assert_eq!(first, again);
}

#[test]
fn overflowing_the_context_and_bad_tokens_are_errors() {
    let mut m = model(GgmlType::Q8_0, 1, 8, None);
    assert!(matches!(
        m.forward(&prompt(9)),
        Err(LlmError::ContextFull { capacity: 8 })
    ));
    assert!(m.forward(&[]).is_err());
    assert!(m.forward(&[VOCAB as u32]).is_err());
    m.forward(&prompt(8)).unwrap();
    assert!(matches!(m.forward(&[1]), Err(LlmError::ContextFull { .. })));
}

#[test]
fn last_layer_skip_is_exact_across_want_logits_and_prefix_reuse() {
    for dtype in [GgmlType::Q8_0, GgmlType::F16] {
        let tokens = prompt(20);
        let embs = model(dtype, 2, 64, None).embed_tokens(&tokens).unwrap();
        let h = model(dtype, 2, 64, None).config().hidden;
        let split = 12;

        // Reference via single-token incremental decode.
        let mut stepped = model(dtype, 2, 64, None);
        let mut expected = Vec::new();
        for t in &tokens {
            expected = stepped.forward(&[*t]).unwrap().to_vec();
        }

        // Prefix without logits (`want_logits = false`) followed by remaining tokens (`want_logits = true`).
        let mut fast = model(dtype, 2, 64, None);
        let prefix_pos: Vec<[u32; 4]> = (0..split).map(super::text_position).collect();
        let suffix_pos: Vec<[u32; 4]> = (split..tokens.len()).map(super::text_position).collect();
        assert!(
            fast.forward_embeddings(&embs[..split * h], &prefix_pos, &[], split, false)
                .unwrap()
                .is_none()
        );
        let got = fast
            .forward_embeddings(&embs[split * h..], &suffix_pos, &[], tokens.len(), true)
            .unwrap()
            .unwrap()
            .to_vec();

        assert!(max_diff(&expected, &got) < 1e-3, "{dtype:?}");
        assert_eq!(argmax(&expected), argmax(&got), "{dtype:?}");
    }
}
