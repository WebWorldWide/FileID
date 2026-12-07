// SPDX-License-Identifier: Apache-2.0
//! AArch64 evaluation of [`crate::flash::attend_row_portable`]: every result is bit for bit the
//! portable one. Queries that see the same number of keys are processed together so each key and
//! value vector loaded from the tile serves all of them.
#![allow(clippy::needless_range_loop)] // lane and query indices address several parallel arrays

use crate::flash::{TILE, TiledKv, approx_exp};
use std::arch::aarch64::{
    float32x4_t, vaddq_u32, vcaleq_f32, vdupq_n_f32, vdupq_n_u32, vfmaq_f32, vfmaq_laneq_f32,
    vld1q_f32, vmaxnmq_f32, vmaxnmvq_f32, vminvq_u32, vmulq_f32, vmulq_n_f32, vnegq_f32,
    vreinterpretq_f32_u32, vreinterpretq_u32_f32, vshlq_n_u32, vst1q_f32, vsubq_f32,
};

/// Queries evaluated together.
pub const GROUP: usize = 4;

/// The exponential approximation on four lanes. Lanes whose reduced argument leaves the fast
/// range take the scalar function, so the bits are the same.
#[target_feature(enable = "neon")]
fn exp4(x: float32x4_t) -> float32x4_t {
    let r = vdupq_n_f32(f32::from_bits(0x4b40_0000));
    let z = vfmaq_f32(r, x, vdupq_n_f32(f32::from_bits(0x3fb8_aa3b)));
    let n = vsubq_f32(z, r);
    if vminvq_u32(vcaleq_f32(n, vdupq_n_f32(126.0))) == 0 {
        let mut lanes = [0f32; 4];
        // SAFETY: the array holds four lanes.
        unsafe { vst1q_f32(lanes.as_mut_ptr(), x) };
        lanes = lanes.map(approx_exp);
        // SAFETY: as above.
        return unsafe { vld1q_f32(lanes.as_ptr()) };
    }
    let neg = vnegq_f32(n);
    let b = vfmaq_f32(
        vfmaq_f32(x, neg, vdupq_n_f32(f32::from_bits(0x3f31_7200))),
        neg,
        vdupq_n_f32(f32::from_bits(0x35bf_be8e)),
    );
    let e = vshlq_n_u32::<23>(vreinterpretq_u32_f32(z));
    let k = vreinterpretq_f32_u32(vaddq_u32(e, vdupq_n_u32(1.0f32.to_bits())));
    let u = vmulq_f32(b, b);
    let p_low = vfmaq_f32(
        vdupq_n_f32(f32::from_bits(0x3eff_fedb)),
        b,
        vdupq_n_f32(f32::from_bits(0x3e2a_af33)),
    );
    let p_high = vfmaq_f32(
        vdupq_n_f32(f32::from_bits(0x3d2b_9f17)),
        b,
        vdupq_n_f32(f32::from_bits(0x3c07_2010)),
    );
    let inner = vfmaq_f32(p_low, p_high, u);
    let j = vfmaq_f32(
        vmulq_f32(vdupq_n_f32(f32::from_bits(0x3f7f_fff6)), b),
        inner,
        u,
    );
    vfmaq_f32(k, j, k)
}

struct Row<'a> {
    query: &'a [f32],
    first: usize,
    visible: usize,
    max: f32,
    sum: f32,
    acc: Vec<f32>,
}

pub fn attend_group(
    kv: &TiledKv,
    queries: &[&[f32]],
    visibles: &[usize],
    scale: f32,
    outs: &mut [&mut [f32]],
) {
    assert!(queries.len() <= GROUP);
    for (q, v) in queries.iter().zip(visibles) {
        assert!(q.len() >= kv.dk && *v <= kv.n_kv);
    }
    assert!(outs.iter().all(|o| o.len() >= kv.dv));
    let firsts = [0; GROUP];
    // SAFETY: `neon` is baseline on aarch64 and the lengths were checked above.
    unsafe { group(kv, queries, &firsts[..queries.len()], visibles, scale, outs) }
}

/// [`crate::flash::attend_window_portable`], bit for bit.
pub fn attend_window(
    kv: &TiledKv,
    query: &[f32],
    first: usize,
    visible: usize,
    scale: f32,
    out: &mut [f32],
) {
    assert!(query.len() >= kv.dk && first < visible && visible <= kv.n_kv && out.len() >= kv.dv);
    // SAFETY: `neon` is baseline on aarch64 and the lengths were checked above.
    unsafe { group(kv, &[query], &[first], &[visible], scale, &mut [out]) }
}

#[target_feature(enable = "neon")]
unsafe fn group(
    kv: &TiledKv,
    queries: &[&[f32]],
    firsts: &[usize],
    visibles: &[usize],
    scale: f32,
    outs: &mut [&mut [f32]],
) {
    let mut rows: Vec<Row> = queries
        .iter()
        .zip(firsts.iter().zip(visibles))
        .map(|(query, (first, visible))| Row {
            query,
            first: *first,
            visible: *visible,
            max: f32::NEG_INFINITY,
            sum: 0.0,
            acc: vec![0f32; kv.dv],
        })
        .collect();
    let tiles = visibles.iter().max().map_or(0, |v| v.div_ceil(TILE));
    let mut scores = [[0f32; TILE]; GROUP];
    for tile in 0..tiles {
        let live: Vec<usize> = rows
            .iter()
            .map(|r| {
                if r.first >= (tile + 1) * TILE {
                    0
                } else {
                    r.visible.saturating_sub(tile * TILE).min(TILE)
                }
            })
            .collect();
        let before: Vec<usize> = rows
            .iter()
            .map(|r| r.first.saturating_sub(tile * TILE))
            .collect();
        if rows.len() == GROUP
            && live.iter().all(|l| *l == live[0])
            && before.iter().all(|b| *b == 0)
        {
            let queries: [&[f32]; GROUP] = std::array::from_fn(|i| rows[i].query);
            // SAFETY: the tile and every query were bounds-checked by `attend_group`.
            unsafe { block_scores::<GROUP, 4>(kv, tile, live[0], &queries, &mut scores) };
            for (row, s) in rows.iter_mut().zip(scores.iter_mut()) {
                soften(row, s, 0, live[0], scale);
            }
            let mut accs: [&mut [f32]; GROUP] = {
                let mut it = rows.iter_mut().map(|r| r.acc.as_mut_slice());
                std::array::from_fn(|_| it.next().expect("four rows"))
            };
            // SAFETY: as above.
            unsafe { block_values::<GROUP, 4>(kv, tile, live[0], &scores, &mut accs) };
        } else {
            for (i, row) in rows.iter_mut().enumerate() {
                if live[i] == 0 {
                    continue;
                }
                // SAFETY: as above.
                unsafe {
                    block_scores::<1, 16>(kv, tile, live[i], &[row.query], &mut scores[i..=i]);
                }
                soften(row, &mut scores[i], before[i], live[i], scale);
                // SAFETY: as above.
                unsafe {
                    block_values::<1, 16>(
                        kv,
                        tile,
                        live[i],
                        &scores[i..=i],
                        &mut [row.acc.as_mut_slice()],
                    );
                }
            }
        }
    }
    for (row, out) in rows.iter().zip(outs.iter_mut()) {
        let inverse = if row.sum == 0.0 { 0.0 } else { 1.0 / row.sum };
        for (o, a) in out.iter_mut().zip(&row.acc) {
            *o = a * inverse;
        }
    }
}

/// Attention for many queries that all see the first `visible` keys. The keys and values of one
/// tile serve every query before the next tile is read, so they stay in the first-level cache.
pub fn attend_block(
    kv: &TiledKv,
    queries: &[&[f32]],
    visible: usize,
    scale: f32,
    outs: &mut [&mut [f32]],
) {
    assert!(queries.len() == outs.len() && visible <= kv.n_kv && kv.dv.is_multiple_of(4));
    assert!(queries.iter().all(|q| q.len() >= kv.dk));
    assert!(outs.iter().all(|o| o.len() >= kv.dv));
    // SAFETY: `neon` is baseline on aarch64 and the lengths were checked above.
    unsafe { block(kv, queries, visible, scale, outs) }
}

#[target_feature(enable = "neon")]
unsafe fn block(
    kv: &TiledKv,
    queries: &[&[f32]],
    visible: usize,
    scale: f32,
    outs: &mut [&mut [f32]],
) {
    let mut rows: Vec<Row> = queries
        .iter()
        .map(|query| Row {
            query,
            first: 0,
            visible,
            max: f32::NEG_INFINITY,
            sum: 0.0,
            acc: vec![0f32; kv.dv],
        })
        .collect();
    let mut scores = [[0f32; TILE]; GROUP];
    for tile in 0..visible.div_ceil(TILE) {
        let live = (visible - tile * TILE).min(TILE);
        for group in rows.chunks_mut(GROUP) {
            if group.len() == GROUP {
                let queries: [&[f32]; GROUP] = std::array::from_fn(|i| group[i].query);
                // SAFETY: the tile and every query were bounds-checked by `attend_block`.
                unsafe { lane_scores(kv, tile, live, &queries, &mut scores) };
                for (row, s) in group.iter_mut().zip(scores.iter_mut()) {
                    soften(row, s, 0, live, scale);
                }
                let mut accs: [&mut [f32]; GROUP] = {
                    let mut it = group.iter_mut().map(|r| r.acc.as_mut_slice());
                    std::array::from_fn(|_| it.next().expect("four rows"))
                };
                // SAFETY: as above.
                unsafe { lane_values(kv, tile, live, &scores, &mut accs) };
            } else {
                for row in group.iter_mut() {
                    // SAFETY: as above.
                    unsafe {
                        block_scores::<1, 16>(kv, tile, live, &[row.query], &mut scores[..1]);
                    }
                    soften(row, &mut scores[0], 0, live, scale);
                    // SAFETY: as above.
                    unsafe {
                        block_values::<1, 16>(
                            kv,
                            tile,
                            live,
                            &scores[..1],
                            &mut [row.acc.as_mut_slice()],
                        );
                    }
                }
            }
        }
    }
    for (row, out) in rows.iter().zip(outs.iter_mut()) {
        let inverse = if row.sum == 0.0 { 0.0 } else { 1.0 / row.sum };
        for (o, a) in out.iter_mut().zip(&row.acc) {
            *o = a * inverse;
        }
    }
}

/// `acc[qi][i] += x[l][i] * by[qi][l]` for the four lanes `l` in order; a macro so the intrinsics
/// expand inside the callers' `neon` context.
macro_rules! fma_lanes {
    ($acc:expr, $x:expr, $by:expr, $q:expr, $v:expr) => {
        for qi in 0..$q {
            for i in 0..$v {
                $acc[qi][i] = vfmaq_laneq_f32::<0>($acc[qi][i], $x[0][i], $by[qi]);
            }
        }
        for qi in 0..$q {
            for i in 0..$v {
                $acc[qi][i] = vfmaq_laneq_f32::<1>($acc[qi][i], $x[1][i], $by[qi]);
            }
        }
        for qi in 0..$q {
            for i in 0..$v {
                $acc[qi][i] = vfmaq_laneq_f32::<2>($acc[qi][i], $x[2][i], $by[qi]);
            }
        }
        for qi in 0..$q {
            for i in 0..$v {
                $acc[qi][i] = vfmaq_laneq_f32::<3>($acc[qi][i], $x[3][i], $by[qi]);
            }
        }
    };
}

/// [`block_scores`] for four queries, taking four dimensions of each query per load. The sums
/// advance over the dimensions in the same order, so the results are the same bits.
#[target_feature(enable = "neon")]
unsafe fn lane_scores(
    kv: &TiledKv,
    tile: usize,
    live: usize,
    queries: &[&[f32]; GROUP],
    scores: &mut [[f32; TILE]; GROUP],
) {
    const V: usize = 4;
    let dk = kv.dk;
    let body = dk - dk % 4;
    let keys = &kv.keys[tile * dk * TILE..][..dk * TILE];
    for pass in (0..TILE).step_by(4 * V) {
        if pass >= live {
            break;
        }
        let mut s = [[vdupq_n_f32(0.0); V]; GROUP];
        for d in (0..body).step_by(4) {
            // SAFETY: `d + 4 <= dk` for every query and `(d + 3) * TILE + pass + 4 * V <= dk *
            // TILE`.
            let (q, k): ([float32x4_t; GROUP], [[float32x4_t; V]; 4]) = unsafe {
                (
                    std::array::from_fn(|qi| vld1q_f32(queries[qi].as_ptr().add(d))),
                    std::array::from_fn(|l| {
                        std::array::from_fn(|i| {
                            vld1q_f32(keys.as_ptr().add((d + l) * TILE + pass + 4 * i))
                        })
                    }),
                )
            };
            fma_lanes!(s, k, q, GROUP, V);
        }
        for d in body..dk {
            // SAFETY: as above.
            let k: [float32x4_t; V] = std::array::from_fn(|i| unsafe {
                vld1q_f32(keys.as_ptr().add(d * TILE + pass + 4 * i))
            });
            for qi in 0..GROUP {
                let q = vdupq_n_f32(queries[qi][d]);
                for i in 0..V {
                    s[qi][i] = vfmaq_f32(s[qi][i], k[i], q);
                }
            }
        }
        for qi in 0..GROUP {
            for i in 0..V {
                // SAFETY: `pass + 4 * i + 4 <= TILE`.
                unsafe { vst1q_f32(scores[qi].as_mut_ptr().add(pass + 4 * i), s[qi][i]) };
            }
        }
    }
}

/// [`block_values`] for four queries, taking the weights of four keys per load; keys are still
/// added one after another.
#[target_feature(enable = "neon")]
unsafe fn lane_values(
    kv: &TiledKv,
    tile: usize,
    live: usize,
    scores: &[[f32; TILE]; GROUP],
    accs: &mut [&mut [f32]; GROUP],
) {
    let vectors = kv.dv / 4;
    let mut from = 0;
    while from < vectors {
        let left = vectors - from;
        // SAFETY: the passes cover `from..from + V` with `from + V <= dv / 4`.
        unsafe {
            if left >= 4 {
                lane_values_pass::<4>(kv, tile, live, scores, accs, 4 * from);
                from += 4;
            } else if left >= 2 {
                lane_values_pass::<2>(kv, tile, live, scores, accs, 4 * from);
                from += 2;
            } else {
                lane_values_pass::<1>(kv, tile, live, scores, accs, 4 * from);
                from += 1;
            }
        }
    }
}

#[target_feature(enable = "neon")]
unsafe fn lane_values_pass<const V: usize>(
    kv: &TiledKv,
    tile: usize,
    live: usize,
    scores: &[[f32; TILE]; GROUP],
    accs: &mut [&mut [f32]; GROUP],
    from: usize,
) {
    let dv = kv.dv;
    let values = &kv.values[tile * TILE * dv..];
    let body = live - live % 4;
    let mut a = [[vdupq_n_f32(0.0); V]; GROUP];
    for qi in 0..GROUP {
        for i in 0..V {
            // SAFETY: `from + 4 * i + 4 <= dv`.
            a[qi][i] = unsafe { vld1q_f32(accs[qi].as_ptr().add(from + 4 * i)) };
        }
    }
    for key in (0..body).step_by(4) {
        // SAFETY: `key + 4 <= live <= TILE` and rows `key..key + 4` of the tile hold `dv` values.
        let (w, v): ([float32x4_t; GROUP], [[float32x4_t; V]; 4]) = unsafe {
            (
                std::array::from_fn(|qi| vld1q_f32(scores[qi].as_ptr().add(key))),
                std::array::from_fn(|l| {
                    std::array::from_fn(|i| {
                        vld1q_f32(values.as_ptr().add((key + l) * dv + from + 4 * i))
                    })
                }),
            )
        };
        fma_lanes!(a, v, w, GROUP, V);
    }
    for key in body..live {
        let w: [float32x4_t; GROUP] = std::array::from_fn(|qi| vdupq_n_f32(scores[qi][key]));
        for i in 0..V {
            // SAFETY: row `key` of the tile holds `dv` values.
            let v = unsafe { vld1q_f32(values.as_ptr().add(key * dv + from + 4 * i)) };
            for qi in 0..GROUP {
                a[qi][i] = vfmaq_f32(a[qi][i], v, w[qi]);
            }
        }
    }
    for qi in 0..GROUP {
        for i in 0..V {
            // SAFETY: as for the loads above.
            unsafe { vst1q_f32(accs[qi].as_mut_ptr().add(from + 4 * i), a[qi][i]) };
        }
    }
}

/// Scores of `Q` queries against the keys of one tile, each key's sum accumulated over the
/// head dimension in order. `V` is the number of four-lane vectors of keys handled per pass.
#[target_feature(enable = "neon")]
unsafe fn block_scores<const Q: usize, const V: usize>(
    kv: &TiledKv,
    tile: usize,
    live: usize,
    queries: &[&[f32]; Q],
    scores: &mut [[f32; TILE]],
) {
    let dk = kv.dk;
    let keys = &kv.keys[tile * dk * TILE..][..dk * TILE];
    for pass in (0..TILE).step_by(4 * V) {
        if pass >= live {
            break;
        }
        let mut s = [[vdupq_n_f32(0.0); V]; Q];
        for d in 0..dk {
            // SAFETY: `d * TILE + pass + 4 * V <= dk * TILE`.
            let k: [float32x4_t; V] = std::array::from_fn(|i| unsafe {
                vld1q_f32(keys.as_ptr().add(d * TILE + pass + 4 * i))
            });
            for (qi, query) in queries.iter().enumerate() {
                let q = vdupq_n_f32(query[d]);
                for i in 0..V {
                    s[qi][i] = vfmaq_f32(s[qi][i], k[i], q);
                }
            }
        }
        for (qi, row) in scores.iter_mut().enumerate().take(Q) {
            for i in 0..V {
                // SAFETY: `pass + 4 * i + 4 <= TILE`.
                unsafe { vst1q_f32(row.as_mut_ptr().add(pass + 4 * i), s[qi][i]) };
            }
        }
    }
}

/// Turns one tile of raw scores into softmax weights and folds the tile into the running
/// maximum, sum and (rescaled) value accumulator. The `before` keys ahead of a window weigh
/// nothing.
#[target_feature(enable = "neon")]
fn soften(row: &mut Row, scores: &mut [f32; TILE], before: usize, live: usize, scale: f32) {
    for at in (0..TILE).step_by(4) {
        // SAFETY: four lanes inside the 64-lane array.
        let s = unsafe { vld1q_f32(scores.as_ptr().add(at)) };
        // SAFETY: as above.
        unsafe { vst1q_f32(scores.as_mut_ptr().add(at), vmulq_n_f32(s, scale)) };
    }
    scores[..before].fill(f32::NEG_INFINITY);
    let mut max = vdupq_n_f32(f32::NEG_INFINITY);
    for at in (0..live - live % 4).step_by(4) {
        // SAFETY: four lanes inside the 64-lane array.
        max = vmaxnmq_f32(max, unsafe { vld1q_f32(scores.as_ptr().add(at)) });
    }
    let mut tile_max = vmaxnmvq_f32(max);
    for s in &mut scores[live - live % 4..live] {
        tile_max = tile_max.max(*s);
    }
    scores[live..].fill(f32::NEG_INFINITY);
    let new_max = row.max.max(tile_max);
    if new_max > row.max {
        let shrink = (row.max - new_max).exp();
        row.acc.iter_mut().for_each(|a| *a *= shrink);
        row.sum *= shrink;
    }
    row.max = new_max;
    let m = vdupq_n_f32(new_max);
    let mut tile_sum = 0f64;
    for at in (0..live.next_multiple_of(4)).step_by(4) {
        // SAFETY: four lanes inside the 64-lane array.
        let e = unsafe {
            let e = exp4(vsubq_f32(vld1q_f32(scores.as_ptr().add(at)), m));
            vst1q_f32(scores.as_mut_ptr().add(at), e);
            e
        };
        let mut lanes = [0f32; 4];
        // SAFETY: the array holds four lanes.
        unsafe { vst1q_f32(lanes.as_mut_ptr(), e) };
        tile_sum += f64::from((lanes[0] + lanes[1]) + (lanes[2] + lanes[3]));
    }
    row.sum = (f64::from(row.sum) + tile_sum) as f32;
}

/// Adds each query's weighted values for one tile to its accumulator, key by key. `V` is the
/// number of four-lane vectors of the head dimension handled per pass.
#[target_feature(enable = "neon")]
unsafe fn block_values<const Q: usize, const V: usize>(
    kv: &TiledKv,
    tile: usize,
    live: usize,
    scores: &[[f32; TILE]],
    accs: &mut [&mut [f32]; Q],
) {
    let dv = kv.dv;
    let values = &kv.values[tile * TILE * dv..];
    for from in (0..dv).step_by(4 * V) {
        let vectors = V.min((dv - from) / 4);
        let mut a = [[vdupq_n_f32(0.0); V]; Q];
        for (qi, acc) in accs.iter().enumerate() {
            for i in 0..vectors {
                // SAFETY: `from + 4 * i + 4 <= dv`.
                a[qi][i] = unsafe { vld1q_f32(acc.as_ptr().add(from + 4 * i)) };
            }
        }
        for key in 0..live {
            let w: [float32x4_t; Q] = std::array::from_fn(|qi| vdupq_n_f32(scores[qi][key]));
            for i in 0..vectors {
                // SAFETY: row `key` of the tile holds `dv` values.
                let v = unsafe { vld1q_f32(values.as_ptr().add(key * dv + from + 4 * i)) };
                for qi in 0..Q {
                    a[qi][i] = vfmaq_f32(a[qi][i], v, w[qi]);
                }
            }
        }
        for (qi, acc) in accs.iter_mut().enumerate() {
            for i in 0..vectors {
                // SAFETY: as for the loads above.
                unsafe { vst1q_f32(acc.as_mut_ptr().add(from + 4 * i), a[qi][i]) };
            }
        }
    }
}
