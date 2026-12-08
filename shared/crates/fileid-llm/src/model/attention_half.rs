// SPDX-License-Identifier: Apache-2.0
//! Attention evaluated step for step like llama.cpp's CPU flash-attention kernel for small
//! batches: each score is the half-precision key against the single-precision query
//! ([`crate::kernel::dot_f16_f32`]), the softmax is online with the library exponential, and the
//! running value sum stays in single precision, advanced by one fused multiply-add per value.
//! Slow; it exists so the runtime can be compared with llama.cpp token for token.

use super::attention::AttentionShape;
use crate::flash::{TiledKv, attend_row};
use crate::kernel::{Pool, dot_f16_f32};
use crate::kv_cache::KvCache;
use crate::quant::f16::f16_to_f32;

/// Largest batch llama.cpp still sends through this kernel; bigger batches use a tiled
/// single-precision kernel.
pub const MAX_BATCH: usize = 63;

fn widen(half: &[u16], out: &mut [f32]) {
    for (o, h) in out.iter_mut().zip(half) {
        *o = f16_to_f32(*h);
    }
}

/// Online softmax over `positions` of one head: the running maximum, the sum of weights and the
/// weighted sum of values.
struct Partial {
    max: f32,
    sum: f32,
    acc: Vec<f32>,
}

fn run_chunk(
    cache: &KvCache,
    layer: usize,
    kv_head: usize,
    query: &[f32],
    scale: f32,
    positions: std::ops::Range<usize>,
) -> Partial {
    let mut partial = Partial {
        max: f32::NEG_INFINITY,
        sum: 0.0,
        acc: vec![0f32; query.len()],
    };
    let mut row = vec![0f32; query.len()];
    for pos in positions {
        widen(cache.key(layer, kv_head, pos), &mut row);
        let score = dot_f16_f32(&row, query) * scale;
        let (shrink, weight) = if score > partial.max {
            let shrink = (partial.max - score).exp();
            partial.max = score;
            partial.acc.iter_mut().for_each(|a| *a *= shrink);
            (shrink, 1.0)
        } else {
            (1.0, (score - partial.max).exp())
        };
        widen(cache.value(layer, kv_head, pos), &mut row);
        partial
            .acc
            .iter_mut()
            .zip(&row)
            .for_each(|(a, v)| *a = v.mul_add(weight, *a));
        partial.sum = partial.sum.mul_add(shrink, weight);
    }
    partial
}

/// llama.cpp pads the number of cached positions it hands to attention to a multiple of this.
const CACHE_PADDING: usize = 256;

/// With at least this many padded positions a single-token step splits the positions across
/// its threads and merges the partial results.
const SPLIT_FROM: usize = 512;

#[allow(clippy::too_many_arguments)]
pub fn attend_half(
    pool: &Pool,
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
    let chunks = pool.threads();
    pool.for_each_chunk_mut(out, head_dim, &|index, dst| {
        let (token, head) = (index / n_heads, index % n_heads);
        let query = &q[index * head_dim..(index + 1) * head_dim];
        let visible = shape.visible(first_pos, token, tokens);
        attend_head(
            chunks,
            cache,
            (layer, head),
            shape,
            query,
            (visible, tokens == 1),
            dst,
        );
    });
}

/// One query token for each of several sequences, `caches[s]` holding `starts[s]` earlier
/// positions of sequence `s`: every row is what `attend_half` gives for that sequence alone, in
/// one pass over the pool.
pub fn attend_half_sequences(
    pool: &Pool,
    caches: &[&KvCache],
    (layer, shape): (usize, AttentionShape),
    q: &[f32],
    starts: &[usize],
    out: &mut [f32],
) {
    let AttentionShape {
        n_heads, head_dim, ..
    } = shape;
    let chunks = pool.threads();
    pool.for_each_chunk_mut(out, head_dim, &|index, dst| {
        let (sequence, head) = (index / n_heads, index % n_heads);
        let query = &q[index * head_dim..(index + 1) * head_dim];
        let visible = shape.visible(starts[sequence], 0, 1);
        attend_head(
            chunks,
            caches[sequence],
            (layer, head),
            shape,
            query,
            (visible, true),
            dst,
        );
    });
}

/// One head of one query token over the positions `visible`; a single-token step with enough
/// padded positions splits them into `chunks` partial results and merges them.
fn attend_head(
    chunks: usize,
    cache: &KvCache,
    (layer, head): (usize, usize),
    shape: AttentionShape,
    query: &[f32],
    (visible, single): (std::ops::Range<usize>, bool),
    dst: &mut [f32],
) {
    let kv_head = head / (shape.n_heads / shape.n_kv_heads);
    let scale = 1.0 / (shape.head_dim as f32).sqrt();
    let context = visible.end;
    let padded = context.div_ceil(CACHE_PADDING) * CACHE_PADDING;
    if single && padded >= SPLIT_FROM {
        let size = padded.div_ceil(chunks);
        let partials: Vec<Partial> = (0..chunks)
            .map(|c| {
                let (from, to) = ((c * size).max(visible.start), ((c + 1) * size).min(context));
                run_chunk(cache, layer, kv_head, query, scale, from.min(to)..to)
            })
            .collect();
        merge(&partials, dst);
    } else {
        let whole = run_chunk(cache, layer, kv_head, query, scale, visible);
        let inverse = if whole.sum == 0.0 {
            0.0
        } else {
            1.0 / whole.sum
        };
        for (d, a) in dst.iter_mut().zip(&whole.acc) {
            *d = a * inverse;
        }
    }
}

fn merge(partials: &[Partial], dst: &mut [f32]) {
    let mut max = f32::NEG_INFINITY;
    let mut sum = 0f32;
    let mut acc = vec![0f32; dst.len()];
    for partial in partials.iter().filter(|p| p.sum != 0.0) {
        let new_max = max.max(partial.max);
        let old_scale = (max - new_max).exp();
        let new_scale = (partial.max - new_max).exp();
        for (a, p) in acc.iter_mut().zip(&partial.acc) {
            *a = a.mul_add(old_scale, p * new_scale);
        }
        sum = sum.mul_add(old_scale, partial.sum * new_scale);
        max = new_max;
    }
    let inverse = if sum == 0.0 { 0.0 } else { 1.0 / sum };
    for (d, a) in dst.iter_mut().zip(&acc) {
        *d = a * inverse;
    }
}

/// Attention for batches of more than `MAX_BATCH` tokens, evaluated like llama.cpp's tiled
/// single-precision kernel.
pub fn attend_tiled(
    pool: &Pool,
    cache: &KvCache,
    layer: usize,
    shape: AttentionShape,
    q: &[f32],
    first_pos: usize,
    out: &mut [f32],
) {
    let AttentionShape {
        n_heads,
        n_kv_heads,
        head_dim,
        ..
    } = shape;
    assert!(
        shape.window == 0 && !shape.bidirectional,
        "the tiled kernel here handles plain causal attention only"
    );
    let group = n_heads / n_kv_heads;
    let scale = 1.0 / (head_dim as f32).sqrt();
    let tokens = out.len() / (n_heads * head_dim);
    let n_kv = first_pos + tokens;
    let heads: Vec<TiledKv> = (0..n_kv_heads)
        .map(|h| {
            TiledKv::new(
                head_dim,
                head_dim,
                n_kv,
                |p| cache.key(layer, h, p),
                |p| cache.value(layer, h, p),
            )
        })
        .collect();
    pool.for_each_chunk_mut(out, head_dim, &|index, dst| {
        let (token, head) = (index / n_heads, index % n_heads);
        let query = &q[index * head_dim..(index + 1) * head_dim];
        attend_row(
            &heads[head / group],
            query,
            first_pos + token + 1,
            scale,
            dst,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::Isa;
    use crate::model::attention::attend;
    use crate::rng::Rng;

    fn filled(positions: usize, head_dim: usize) -> (KvCache, Vec<f32>) {
        let mut rng = Rng::new(3);
        let mut cache = KvCache::new(1, 1, head_dim, positions + 1);
        for p in 0..positions {
            let k: Vec<f32> = (0..head_dim).map(|_| rng.next_normal()).collect();
            let v: Vec<f32> = (0..head_dim).map(|_| rng.next_normal()).collect();
            cache.write(0, p, &k, &v).unwrap();
        }
        cache.commit(positions);
        let q: Vec<f32> = (0..head_dim).map(|_| rng.next_normal()).collect();
        (cache, q)
    }

    #[test]
    fn a_single_key_returns_its_value_unchanged() {
        let (cache, q) = filled(1, 64);
        let shape = AttentionShape {
            n_heads: 1,
            n_kv_heads: 1,
            head_dim: 64,
            window: 0,
            bidirectional: false,
        };
        let mut out = vec![0f32; 64];
        attend_half(&Pool::new(1), &cache, 0, shape, &q, 0, &mut out);
        for (d, got) in out.iter().enumerate() {
            assert_eq!(*got, f16_to_f32(cache.value(0, 0, 0)[d]));
        }
    }

    /// The order this module claims, written out without its helpers.
    fn transcribed(cache: &KvCache, q: &[f32], positions: usize) -> Vec<f32> {
        let d = q.len();
        let scale = 1.0 / (d as f32).sqrt();
        let (mut max, mut sum, mut acc) = (f32::NEG_INFINITY, 0f32, vec![0f32; d]);
        for pos in 0..positions {
            let key: Vec<f32> = cache
                .key(0, 0, pos)
                .iter()
                .map(|h| f16_to_f32(*h))
                .collect();
            let score = dot_f16_f32(&key, q) * scale;
            let (shrink, weight) = if score > max {
                let shrink = (max - score).exp();
                max = score;
                acc.iter_mut().for_each(|a| *a *= shrink);
                (shrink, 1.0)
            } else {
                (1.0, (score - max).exp())
            };
            for (a, v) in acc.iter_mut().zip(cache.value(0, 0, pos)) {
                *a = f16_to_f32(*v).mul_add(weight, *a);
            }
            sum = sum.mul_add(shrink, weight);
        }
        acc.iter().map(|a| a * (1.0 / sum)).collect()
    }

    #[test]
    fn small_batches_keep_the_query_and_the_running_sum_in_single_precision() {
        let (cache, q) = filled(40, 128);
        let shape = AttentionShape {
            n_heads: 1,
            n_kv_heads: 1,
            head_dim: 128,
            window: 0,
            bidirectional: false,
        };
        let mut out = vec![0f32; 128];
        attend_half(&Pool::new(3), &cache, 0, shape, &q, 39, &mut out);
        assert_eq!(out, transcribed(&cache, &q, 40));
        let rounded: Vec<f32> = q
            .iter()
            .map(|v| f16_to_f32(crate::quant::f16::f32_to_f16(*v)))
            .collect();
        assert_ne!(out, transcribed(&cache, &rounded, 40));
    }

    #[test]
    fn llama_ordered_attention_stays_close_to_the_fast_path_but_is_not_identical() {
        let (cache, q) = filled(200, 128);
        let shape = AttentionShape {
            n_heads: 1,
            n_kv_heads: 1,
            head_dim: 128,
            window: 0,
            bidirectional: false,
        };
        let (mut half, mut full) = (vec![0f32; 128], vec![0f32; 128]);
        attend_half(&Pool::new(2), &cache, 0, shape, &q, 199, &mut half);
        attend(
            &Pool::new(2),
            Isa::detect(),
            &cache,
            0,
            shape,
            &q,
            199,
            &mut full,
        );
        let norm = full.iter().map(|v| v * v).sum::<f32>().sqrt();
        let diff = half
            .iter()
            .zip(&full)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
            .sqrt();
        assert!(diff / norm < 5e-3, "relative difference {}", diff / norm);
        assert!(half != full);
    }
}
