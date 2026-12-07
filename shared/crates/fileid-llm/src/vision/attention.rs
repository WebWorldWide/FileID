// SPDX-License-Identifier: Apache-2.0
//! Bidirectional multi-head attention over every image patch.
//!
//! Queries are processed four at a time against sixteen keys at a time, so each loaded key vector
//! feeds four fused multiply-adds. AArch64 uses explicit NEON for the two product loops; other
//! targets use plain loops over small fixed arrays.

use super::math::fast_exp;
use crate::flash::{TiledKv, attend_block, attend_row_window};
use crate::kernel::Pool;

const QB: usize = 4;
const KB: usize = 16;
const DB: usize = 16;

/// Per-head operands in the layouts the kernel reads: queries and values row-major
/// (`[head][token][dim]`), keys transposed (`[head][dim][token]`).
pub struct HeadMajor {
    pub n: usize,
    pub n_heads: usize,
    pub head_dim: usize,
    pub n_queries_padded: usize,
    pub n_keys_padded: usize,
    pub q: Vec<f32>,
    pub kt: Vec<f32>,
    pub v: Vec<f32>,
}

impl HeadMajor {
    pub fn new(n: usize, n_heads: usize, head_dim: usize) -> Self {
        let n_queries_padded = n.next_multiple_of(QB);
        let n_keys_padded = n.next_multiple_of(KB);
        Self {
            n,
            n_heads,
            head_dim,
            n_queries_padded,
            n_keys_padded,
            q: vec![0.0; n_heads * n_queries_padded * head_dim],
            kt: vec![0.0; n_heads * head_dim * n_keys_padded],
            v: vec![0.0; n_heads * n_keys_padded * head_dim],
        }
    }

    /// Stores token `t`'s query, key and value (each `n_heads * head_dim`, head after head).
    pub fn set_token(&mut self, t: usize, q: &[f32], k: &[f32], v: &[f32]) {
        let d = self.head_dim;
        for h in 0..self.n_heads {
            let src = h * d..(h + 1) * d;
            let at = (h * self.n_queries_padded + t) * d;
            self.q[at..at + d].copy_from_slice(&q[src.clone()]);
            let at = (h * self.n_keys_padded + t) * d;
            self.v[at..at + d].copy_from_slice(&v[src.clone()]);
            for (i, x) in k[src].iter().enumerate() {
                self.kt[(h * d + i) * self.n_keys_padded + t] = *x;
            }
        }
    }
}

/// Attention output as `n` rows of `n_heads * head_dim`, with softmax scale `scale`.
pub fn attend_all(pool: &Pool, operands: &HeadMajor, scale: f32) -> Vec<f32> {
    let HeadMajor {
        n,
        n_heads,
        head_dim: d,
        n_queries_padded: nq,
        n_keys_padded: nk,
        ..
    } = *operands;
    assert!(d.is_multiple_of(DB), "head size must be a multiple of {DB}");
    let blocks = nq / QB;
    let mut head_major = vec![0f32; n_heads * nq * d];
    pool.for_each_chunk_mut(&mut head_major, QB * d, &|task, out| {
        let (head, block) = (task / blocks, task % blocks);
        let first = block * QB;
        let q = &operands.q[(head * nq + first) * d..][..QB * d];
        let kt = &operands.kt[head * d * nk..][..d * nk];
        let v = &operands.v[head * nk * d..][..nk * d];
        let mut scores = vec![0f32; QB * nk];
        score_block(q, kt, d, nk, scale, &mut scores);
        for row in scores.chunks_exact_mut(nk) {
            let (live, padding) = row.split_at_mut(n);
            softmax_row(live, padding);
        }
        weigh_values(&scores, v, d, nk, out);
    });
    let mut result = vec![0f32; n * n_heads * d];
    for head in 0..n_heads {
        for t in 0..n {
            let from = (head * nq + t) * d;
            let to = (t * n_heads + head) * d;
            result[to..to + d].copy_from_slice(&head_major[from..from + d]);
        }
    }
    result
}

/// Queries of one head handled by one task; the head's keys and values are read once per block.
const QUERY_BLOCK: usize = 32;

/// Bidirectional attention evaluated like llama.cpp's tiled flash-attention kernel: queries stay
/// in single precision, keys and values are rounded to half precision. `q`, `k` and `v` hold `n`
/// rows of `n_heads * head_dim`; the result has the same layout.
pub fn attend_all_llama(
    pool: &Pool,
    n_heads: usize,
    head_dim: usize,
    q: &[f32],
    k: &[f32],
    v: &[f32],
    scale: f32,
) -> Vec<f32> {
    let n = q.len() / (n_heads * head_dim);
    attend_windows_llama(pool, n_heads, head_dim, q, k, v, scale, &[(0, n)])
}

/// [`attend_all_llama`] with each token attending only within its window. `windows` are
/// contiguous spans that cover every row; llama.cpp masks the other keys rather than cutting
/// the sequence, so the key tiles stay aligned to the first row.
#[allow(clippy::too_many_arguments)]
pub fn attend_windows_llama(
    pool: &Pool,
    n_heads: usize,
    head_dim: usize,
    q: &[f32],
    k: &[f32],
    v: &[f32],
    scale: f32,
    windows: &[(usize, usize)],
) -> Vec<f32> {
    let width = n_heads * head_dim;
    let n = q.len() / width;
    let mut heads: Vec<Option<TiledKv>> = (0..n_heads).map(|_| None).collect();
    pool.for_each_chunk_mut(&mut heads, 1, &|h, slot| {
        slot[0] = Some(TiledKv::from_f32(
            head_dim,
            head_dim,
            n,
            |t| &k[t * width + h * head_dim..][..head_dim],
            |t| &v[t * width + h * head_dim..][..head_dim],
        ));
    });
    let heads: Vec<TiledKv> = heads.into_iter().flatten().collect();
    if windows == [(0, n)] {
        let blocks = n.div_ceil(QUERY_BLOCK);
        let mut head_major = vec![0f32; n_heads * blocks * QUERY_BLOCK * head_dim];
        pool.for_each_chunk_mut(&mut head_major, QUERY_BLOCK * head_dim, &|task, dst| {
            let (head, first) = (task / blocks, task % blocks * QUERY_BLOCK);
            let count = QUERY_BLOCK.min(n - first);
            let queries: Vec<&[f32]> = (first..first + count)
                .map(|t| &q[t * width + head * head_dim..][..head_dim])
                .collect();
            let mut outs: Vec<&mut [f32]> = dst.chunks_exact_mut(head_dim).take(count).collect();
            attend_block(&heads[head], &queries, n, scale, &mut outs);
        });
        let mut out = vec![0f32; n * width];
        pool.for_each_chunk_mut(&mut out, width * 64, &|chunk, rows| {
            for (i, row) in rows.chunks_exact_mut(width).enumerate() {
                let t = chunk * 64 + i;
                for (head, dst) in row.chunks_exact_mut(head_dim).enumerate() {
                    dst.copy_from_slice(
                        &head_major[(head * blocks * QUERY_BLOCK + t) * head_dim..][..head_dim],
                    );
                }
            }
        });
        return out;
    }
    let mut window_of = vec![(0, 0); n];
    for &(start, end) in windows {
        window_of[start..end].fill((start, end));
    }
    assert!(
        window_of.iter().all(|(start, end)| start < end),
        "the windows must cover every row"
    );
    let mut out = vec![0f32; n * width];
    pool.for_each_chunk_mut(&mut out, head_dim, &|index, dst| {
        let (t, head) = (index / n_heads, index % n_heads);
        let query = &q[t * width + head * head_dim..][..head_dim];
        let (start, end) = window_of[t];
        attend_row_window(&heads[head], query, start, end, scale, dst);
    });
    out
}

fn score_block(q: &[f32], kt: &[f32], d: usize, nk: usize, scale: f32, scores: &mut [f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        assert!(
            q.len() >= QB * d
                && kt.len() >= d * nk
                && scores.len() >= QB * nk
                && d.is_multiple_of(4)
                && nk.is_multiple_of(KB),
            "operands do not fit the score tile"
        );
        // SAFETY: `neon` is baseline on aarch64 and the assertion above bounds every read and
        // write the kernel makes.
        unsafe { neon::score_block(q, kt, d, nk, scale, scores) };
    }
    #[cfg(not(target_arch = "aarch64"))]
    score_block_portable(q, kt, d, nk, scale, scores);
}

#[cfg(not(target_arch = "aarch64"))]
fn score_block_portable(
    q: &[f32],
    kt: &[f32],
    d: usize,
    nk: usize,
    scale: f32,
    scores: &mut [f32],
) {
    for j in (0..nk).step_by(KB) {
        let mut acc = [[0f32; KB]; QB];
        for dim in 0..d {
            let keys: &[f32; KB] = kt[dim * nk + j..][..KB].try_into().expect("key tile");
            for (qi, row) in acc.iter_mut().enumerate() {
                let qv = q[qi * d + dim];
                for (a, k) in row.iter_mut().zip(keys) {
                    *a += qv * k;
                }
            }
        }
        for (qi, row) in acc.iter().enumerate() {
            for (c, a) in row.iter().enumerate() {
                scores[qi * nk + j + c] = a * scale;
            }
        }
    }
}

/// Softmax over the real keys; padded key slots become zero.
fn softmax_row(live: &mut [f32], padding: &mut [f32]) {
    let max = live.iter().fold(f32::NEG_INFINITY, |m, v| m.max(*v));
    let mut sum = 0f32;
    for v in live.iter_mut() {
        *v = fast_exp(*v - max);
        sum += *v;
    }
    let inv = 1.0 / sum;
    for v in live.iter_mut() {
        *v *= inv;
    }
    padding.fill(0.0);
}

fn weigh_values(scores: &[f32], v: &[f32], d: usize, nk: usize, out: &mut [f32]) {
    #[cfg(target_arch = "aarch64")]
    {
        assert!(
            scores.len() >= QB * nk
                && v.len() >= nk * d
                && out.len() >= QB * d
                && d.is_multiple_of(DB),
            "operands do not fit the value tile"
        );
        // SAFETY: as for `score_block`.
        unsafe { neon::weigh_values(scores, v, d, nk, out) };
    }
    #[cfg(not(target_arch = "aarch64"))]
    weigh_values_portable(scores, v, d, nk, out);
}

#[cfg(not(target_arch = "aarch64"))]
fn weigh_values_portable(scores: &[f32], v: &[f32], d: usize, nk: usize, out: &mut [f32]) {
    for dim0 in (0..d).step_by(DB) {
        let mut acc = [[0f32; DB]; QB];
        for j in 0..nk {
            let vals: &[f32; DB] = v[j * d + dim0..][..DB].try_into().expect("value tile");
            for (qi, row) in acc.iter_mut().enumerate() {
                let p = scores[qi * nk + j];
                for (a, x) in row.iter_mut().zip(vals) {
                    *a += p * x;
                }
            }
        }
        for (qi, row) in acc.iter().enumerate() {
            out[qi * d + dim0..][..DB].copy_from_slice(row);
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use std::arch::aarch64::{
        float32x4_t, vdupq_n_f32, vfmaq_laneq_f32, vld1q_f32, vmulq_n_f32, vst1q_f32,
    };

    use super::{DB, KB, QB};

    /// `acc[qi][c] += lane * x[lane][c]` over the four lanes of `by[qi]`. A macro so the
    /// intrinsics expand inside the callers' `neon` context.
    macro_rules! fma_lanes {
        ($acc:expr, $x:expr, $by:expr) => {
            for (qi, row) in $acc.iter_mut().enumerate() {
                for (c, a) in row.iter_mut().enumerate() {
                    *a = vfmaq_laneq_f32::<0>(*a, $x[0][c], $by[qi]);
                    *a = vfmaq_laneq_f32::<1>(*a, $x[1][c], $by[qi]);
                    *a = vfmaq_laneq_f32::<2>(*a, $x[2][c], $by[qi]);
                    *a = vfmaq_laneq_f32::<3>(*a, $x[3][c], $by[qi]);
                }
            }
        };
    }

    /// `scores[qi * nk + j]` = `scale` times the dot product of query `qi` with key `j`, summed
    /// over dimensions in order with one fused multiply-add each. `d` is a multiple of four.
    #[target_feature(enable = "neon")]
    pub unsafe fn score_block(
        q: &[f32],
        kt: &[f32],
        d: usize,
        nk: usize,
        scale: f32,
        scores: &mut [f32],
    ) {
        for j in (0..nk).step_by(KB) {
            let mut acc = [[vdupq_n_f32(0.0); KB / 4]; QB];
            for dim in (0..d).step_by(4) {
                // SAFETY: the caller guarantees `q` holds `QB * d` values, `kt` holds `d * nk`,
                // `dim + 4 <= d` and `j + KB <= nk`.
                let (queries, keys): ([float32x4_t; QB], [[float32x4_t; KB / 4]; 4]) = unsafe {
                    (
                        std::array::from_fn(|qi| vld1q_f32(q.as_ptr().add(qi * d + dim))),
                        std::array::from_fn(|l| {
                            std::array::from_fn(|c| {
                                vld1q_f32(kt.as_ptr().add((dim + l) * nk + j + 4 * c))
                            })
                        }),
                    )
                };
                fma_lanes!(acc, keys, queries);
            }
            for (qi, row) in acc.iter().enumerate() {
                for (c, a) in row.iter().enumerate() {
                    // SAFETY: the caller guarantees `scores` holds `QB * nk` values.
                    unsafe {
                        vst1q_f32(
                            scores.as_mut_ptr().add(qi * nk + j + 4 * c),
                            vmulq_n_f32(*a, scale),
                        );
                    }
                }
            }
        }
    }

    /// `out[qi * d + dim]` = sum over keys of `scores[qi * nk + j] * v[j * d + dim]`, in key order.
    /// `nk` is a multiple of four.
    #[target_feature(enable = "neon")]
    pub unsafe fn weigh_values(scores: &[f32], v: &[f32], d: usize, nk: usize, out: &mut [f32]) {
        for dim0 in (0..d).step_by(DB) {
            let mut acc = [[vdupq_n_f32(0.0); DB / 4]; QB];
            for j in (0..nk).step_by(4) {
                // SAFETY: the caller guarantees `v` holds `nk * d` values, `scores` holds
                // `QB * nk`, `j + 4 <= nk` and `dim0 + DB <= d`.
                let (weights, vals): ([float32x4_t; QB], [[float32x4_t; DB / 4]; 4]) = unsafe {
                    (
                        std::array::from_fn(|qi| vld1q_f32(scores.as_ptr().add(qi * nk + j))),
                        std::array::from_fn(|l| {
                            std::array::from_fn(|c| {
                                vld1q_f32(v.as_ptr().add((j + l) * d + dim0 + 4 * c))
                            })
                        }),
                    )
                };
                fma_lanes!(acc, vals, weights);
            }
            for (qi, row) in acc.iter().enumerate() {
                for (c, a) in row.iter().enumerate() {
                    // SAFETY: the caller guarantees `out` holds `QB * d` values.
                    unsafe { vst1q_f32(out.as_mut_ptr().add(qi * d + dim0 + 4 * c), *a) };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::f16::f32_to_f16;
    use crate::rng::Rng;

    fn naive(q: &[f32], k: &[f32], v: &[f32], n: usize, heads: usize, d: usize) -> Vec<f32> {
        let w = heads * d;
        let mut out = vec![0f32; n * w];
        for h in 0..heads {
            for i in 0..n {
                let qi = &q[i * w + h * d..][..d];
                let scores: Vec<f64> = (0..n)
                    .map(|j| {
                        let kj = &k[j * w + h * d..][..d];
                        qi.iter()
                            .zip(kj)
                            .map(|(a, b)| f64::from(*a) * f64::from(*b))
                            .sum::<f64>()
                            / (d as f64).sqrt()
                    })
                    .collect();
                let max = scores.iter().fold(f64::MIN, |m, s| m.max(*s));
                let exps: Vec<f64> = scores.iter().map(|s| (s - max).exp()).collect();
                let total: f64 = exps.iter().sum();
                for dim in 0..d {
                    out[i * w + h * d + dim] = (0..n)
                        .map(|j| exps[j] / total * f64::from(v[j * w + h * d + dim]))
                        .sum::<f64>() as f32;
                }
            }
        }
        out
    }

    fn run(n: usize, heads: usize, d: usize, threads: usize) {
        let mut rng = Rng::new(5);
        let w = heads * d;
        let mut random = |len: usize| -> Vec<f32> { (0..len).map(|_| rng.next_normal()).collect() };
        let (q, k, v) = (random(n * w), random(n * w), random(n * w));
        let mut operands = HeadMajor::new(n, heads, d);
        for t in 0..n {
            operands.set_token(t, &q[t * w..][..w], &k[t * w..][..w], &v[t * w..][..w]);
        }
        let got = attend_all(&Pool::new(threads), &operands, 1.0 / (d as f32).sqrt());
        let want = naive(&q, &k, &v, n, heads, d);
        for (g, e) in got.iter().zip(&want) {
            assert!((g - e).abs() < 2e-5, "n={n}: {g} vs {e}");
        }
    }

    #[test]
    fn the_llama_evaluation_equals_one_row_at_a_time_to_the_last_bit() {
        use crate::flash::attend_row_portable;
        for (n, heads, d, threads) in [(70, 3, 72, 3), (33, 2, 16, 2), (5, 1, 8, 1), (129, 2, 6, 4)]
        {
            let mut rng = Rng::new(11);
            let w = heads * d;
            let mut random =
                |len: usize| -> Vec<f32> { (0..len).map(|_| rng.next_normal() * 2.0).collect() };
            let (q, k, v) = (random(n * w), random(n * w), random(n * w));
            let scale = 1.0 / (d as f32).sqrt();
            let got = attend_all_llama(&Pool::new(threads), heads, d, &q, &k, &v, scale);
            for h in 0..heads {
                let half = |rows: &[f32]| -> Vec<u16> {
                    (0..n)
                        .flat_map(|t| rows[t * w + h * d..][..d].iter())
                        .map(|x| f32_to_f16(*x))
                        .collect()
                };
                let (keys, values) = (half(&k), half(&v));
                let kv = TiledKv::new(d, d, n, |t| &keys[t * d..][..d], |t| &values[t * d..][..d]);
                for t in 0..n {
                    let mut want = vec![0f32; d];
                    attend_row_portable(&kv, &q[t * w + h * d..][..d], n, scale, &mut want);
                    let got = &got[t * w + h * d..][..d];
                    assert!(
                        got.iter()
                            .zip(&want)
                            .all(|(a, b)| a.to_bits() == b.to_bits()),
                        "n {n} head {h} token {t}"
                    );
                }
            }
        }
    }

    #[test]
    fn matches_a_naive_softmax_for_sizes_that_do_and_do_not_fill_the_tiles() {
        run(32, 2, 16, 1);
        run(37, 3, 32, 3);
        run(5, 1, 16, 2);
        run(1, 2, 16, 1);
        for n in [15, 16, 17, 31, 33, 47, 49] {
            run(n, 2, 48, 2);
        }
    }
}
