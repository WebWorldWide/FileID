// SPDX-License-Identifier: Apache-2.0
//! Grouped-query causal attention over the f16 KV cache.

use super::ops::softmax_in_place;
use crate::kernel::{Isa, Pool, axpy_f16, dot_f32_f16};
use crate::kv_cache::KvCache;

/// Below this many multiply-adds waking the pool costs more than the attention itself.
const INLINE_BELOW: usize = 200_000;

#[derive(Debug, Clone, Copy)]
pub struct AttentionShape {
    pub n_heads: usize,
    pub n_kv_heads: usize,
    pub head_dim: usize,
    /// Keys a query can see, itself included; 0 for the whole context.
    pub window: usize,
    /// Every token of the batch also sees the later ones of the same batch.
    pub bidirectional: bool,
}

impl AttentionShape {
    /// The cached positions token `token` of a batch of `tokens` starting at `first_pos` attends to.
    pub fn visible(&self, first_pos: usize, token: usize, tokens: usize) -> std::ops::Range<usize> {
        let end = if self.bidirectional {
            first_pos + tokens
        } else {
            first_pos + token + 1
        };
        let start = if self.window == 0 {
            0
        } else {
            (first_pos + token + 1).saturating_sub(self.window)
        };
        start..end
    }
}

/// `q` and `out` hold `tokens` rows of `n_heads * head_dim`; token `t` sits at position
/// `first_pos + t` and sees every cached position up to and including its own.
#[allow(clippy::too_many_arguments)]
pub fn attend(
    pool: &Pool,
    isa: Isa,
    cache: &KvCache,
    layer: usize,
    shape: AttentionShape,
    q: &[f32],
    first_pos: usize,
    out: &mut [f32],
) {
    let AttentionShape {
        n_heads, head_dim, ..
    } = shape;
    let tokens = out.len() / (n_heads * head_dim);
    let row = |index: usize, dst: &mut [f32]| {
        let (token, head) = (index / n_heads, index % n_heads);
        let query = &q[index * head_dim..(index + 1) * head_dim];
        let visible = shape.visible(first_pos, token, tokens);
        attend_head(isa, cache, (layer, head), shape, query, visible, dst);
    };
    let multiply_adds = 2 * tokens * n_heads * (first_pos + tokens) * head_dim;
    if multiply_adds < INLINE_BELOW {
        out.chunks_exact_mut(head_dim)
            .enumerate()
            .for_each(|(index, dst)| row(index, dst));
    } else {
        pool.for_each_chunk_mut(out, head_dim, &row);
    }
}

/// One query token for each of several sequences, `caches[s]` holding `starts[s]` earlier
/// positions of sequence `s`: every row is what `attend` gives for that sequence alone, in one
/// pass over the pool.
pub fn attend_sequences(
    pool: &Pool,
    isa: Isa,
    caches: &[&KvCache],
    (layer, shape): (usize, AttentionShape),
    q: &[f32],
    starts: &[usize],
    out: &mut [f32],
) {
    let head_dim = shape.head_dim;
    pool.for_each_chunk_mut(out, head_dim, &|index, dst| {
        let (sequence, head) = (index / shape.n_heads, index % shape.n_heads);
        let query = &q[index * head_dim..(index + 1) * head_dim];
        let visible = shape.visible(starts[sequence], 0, 1);
        attend_head(
            isa,
            caches[sequence],
            (layer, head),
            shape,
            query,
            visible,
            dst,
        );
    });
}

fn attend_head(
    isa: Isa,
    cache: &KvCache,
    (layer, head): (usize, usize),
    shape: AttentionShape,
    query: &[f32],
    visible: std::ops::Range<usize>,
    dst: &mut [f32],
) {
    let kv_head = head / (shape.n_heads / shape.n_kv_heads);
    let scale = 1.0 / (shape.head_dim as f32).sqrt();
    let mut scores: Vec<f32> = visible
        .clone()
        .map(|pos| dot_f32_f16(isa, query, cache.key(layer, kv_head, pos)) * scale)
        .collect();
    softmax_in_place(&mut scores);
    dst.fill(0.0);
    for (pos, weight) in visible.zip(&scores) {
        axpy_f16(isa, *weight, cache.value(layer, kv_head, pos), dst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive(q: &[f32], keys: &[Vec<f32>], values: &[Vec<f32>]) -> Vec<f32> {
        let scale = 1.0 / (q.len() as f64).sqrt();
        let scores: Vec<f64> = keys
            .iter()
            .map(|k| {
                k.iter()
                    .zip(q)
                    .map(|(a, b)| f64::from(*a) * f64::from(*b))
                    .sum::<f64>()
                    * scale
            })
            .collect();
        let max = scores.iter().fold(f64::MIN, |m, v| m.max(*v));
        let exps: Vec<f64> = scores.iter().map(|s| (s - max).exp()).collect();
        let total: f64 = exps.iter().sum();
        (0..q.len())
            .map(|d| {
                exps.iter()
                    .zip(values)
                    .map(|(e, v)| e / total * f64::from(v[d]))
                    .sum::<f64>() as f32
            })
            .collect()
    }

    #[test]
    fn two_heads_sharing_one_kv_head_match_a_naive_softmax() {
        let (head_dim, positions) = (4, 3);
        let mut cache = KvCache::new(1, 1, head_dim, 8);
        let keys: Vec<Vec<f32>> = (0..positions)
            .map(|p| {
                (0..head_dim)
                    .map(|d| ((p * 3 + d) as f32 * 0.37).sin())
                    .collect()
            })
            .collect();
        let values: Vec<Vec<f32>> = (0..positions)
            .map(|p| {
                (0..head_dim)
                    .map(|d| ((p + d * 5) as f32 * 0.21).cos())
                    .collect()
            })
            .collect();
        for p in 0..positions {
            cache.write(0, p, &keys[p], &values[p]).unwrap();
        }
        cache.commit(positions);
        let queries = [vec![0.5f32, -0.25, 0.8, 0.1], vec![-0.6f32, 0.9, 0.2, -0.4]];
        let q: Vec<f32> = queries.concat();
        let mut out = vec![0f32; 2 * head_dim];
        let shape = AttentionShape {
            n_heads: 2,
            n_kv_heads: 1,
            head_dim,
            window: 0,
            bidirectional: false,
        };
        attend(
            &Pool::new(2),
            Isa::detect(),
            &cache,
            0,
            shape,
            &q,
            positions - 1,
            &mut out,
        );
        for (h, query) in queries.iter().enumerate() {
            let want = naive(query, &keys, &values);
            for d in 0..head_dim {
                assert!(
                    (out[h * head_dim + d] - want[d]).abs() < 2e-3,
                    "head {h} dim {d}"
                );
            }
        }
    }

    #[test]
    fn earlier_tokens_do_not_see_later_positions() {
        let head_dim = 2;
        let mut cache = KvCache::new(1, 1, head_dim, 4);
        for p in 0..3 {
            cache
                .write(0, p, &[1.0, 0.0], &[p as f32 * 10.0, 0.0])
                .unwrap();
        }
        cache.commit(3);
        let shape = AttentionShape {
            n_heads: 1,
            n_kv_heads: 1,
            head_dim,
            window: 0,
            bidirectional: false,
        };
        let q = vec![1.0f32; 3 * head_dim];
        let mut out = vec![0f32; 3 * head_dim];
        attend(
            &Pool::new(1),
            Isa::detect(),
            &cache,
            0,
            shape,
            &q,
            0,
            &mut out,
        );
        assert!((out[0] - 0.0).abs() < 1e-3);
        assert!((out[2] - 5.0).abs() < 1e-2);
        assert!((out[4] - 10.0).abs() < 1e-2);
    }
}
