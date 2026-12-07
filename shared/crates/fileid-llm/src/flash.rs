// SPDX-License-Identifier: Apache-2.0
//! Attention for one query row, evaluated in the order and with the single-precision rounding of
//! the tiled flash-attention kernel in llama.cpp's CPU backend: keys are taken 64 at a time,
//! scores are fused multiply-add chains, the softmax is online per tile and uses the same
//! exponential approximation, and values accumulate in 64-key blocks. It exists so that long
//! batches can be compared with llama.cpp number for number.

use crate::quant::f16::{f16_to_f32, round_to_f16_slice};

pub const TILE: usize = 64;

/// Keys transposed per tile and values widened to single precision, built once per head.
pub struct TiledKv {
    pub(crate) dk: usize,
    pub(crate) dv: usize,
    pub(crate) n_kv: usize,
    pub(crate) keys: Vec<f32>,
    pub(crate) values: Vec<f32>,
}

impl TiledKv {
    pub fn new<'a>(
        dk: usize,
        dv: usize,
        n_kv: usize,
        key: impl Fn(usize) -> &'a [u16],
        value: impl Fn(usize) -> &'a [u16],
    ) -> Self {
        let tiles = n_kv.div_ceil(TILE);
        let mut keys = vec![0f32; tiles * dk * TILE];
        let mut values = vec![0f32; n_kv * dv];
        for pos in 0..n_kv {
            let (tile, lane) = (pos / TILE, pos % TILE);
            for (d, k) in key(pos).iter().enumerate() {
                keys[(tile * dk + d) * TILE + lane] = f16_to_f32(*k);
            }
            for (slot, v) in values[pos * dv..(pos + 1) * dv].iter_mut().zip(value(pos)) {
                *slot = f16_to_f32(*v);
            }
        }
        Self {
            dk,
            dv,
            n_kv,
            keys,
            values,
        }
    }

    /// As `new` from single-precision rows, each value rounded to half precision.
    pub fn from_f32<'a>(
        dk: usize,
        dv: usize,
        n_kv: usize,
        key: impl Fn(usize) -> &'a [f32],
        value: impl Fn(usize) -> &'a [f32],
    ) -> Self {
        let tiles = n_kv.div_ceil(TILE);
        let mut keys = vec![0f32; tiles * dk * TILE];
        let mut values = vec![0f32; n_kv * dv];
        let mut rounded = vec![0f32; dk];
        for pos in 0..n_kv {
            let (tile, lane) = (pos / TILE, pos % TILE);
            round_to_f16_slice(&key(pos)[..dk], &mut rounded);
            for (d, k) in rounded.iter().enumerate() {
                keys[(tile * dk + d) * TILE + lane] = *k;
            }
            round_to_f16_slice(&value(pos)[..dv], &mut values[pos * dv..(pos + 1) * dv]);
        }
        Self {
            dk,
            dv,
            n_kv,
            keys,
            values,
        }
    }

    pub fn len(&self) -> usize {
        self.n_kv
    }

    pub fn is_empty(&self) -> bool {
        self.n_kv == 0
    }
}

/// The exponential approximation of llama.cpp's NEON kernels (maximum error about 1.95 ulp),
/// including its flush to zero below -103.97 and to infinity above 88.38.
pub fn approx_exp(x: f32) -> f32 {
    const R: f32 = f32::from_bits(0x4b40_0000);
    const LOG2_E: f32 = f32::from_bits(0x3fb8_aa3b);
    const LN2_HI: f32 = f32::from_bits(0x3f31_7200);
    const LN2_LO: f32 = f32::from_bits(0x35bf_be8e);
    const C0: f32 = f32::from_bits(0x3f7f_fff6);
    const C1: f32 = f32::from_bits(0x3eff_fedb);
    const C2: f32 = f32::from_bits(0x3e2a_af33);
    const C3: f32 = f32::from_bits(0x3d2b_9f17);
    const C4: f32 = f32::from_bits(0x3c07_2010);
    let z = x.mul_add(LOG2_E, R);
    let n = z - R;
    let b = (-n).mul_add(LN2_LO, (-n).mul_add(LN2_HI, x));
    let e = z.to_bits() << 23;
    let k = f32::from_bits(e.wrapping_add(1.0f32.to_bits()));
    let u = b * b;
    let p_low = C2.mul_add(b, C1);
    let p_high = C4.mul_add(b, C3);
    let inner = p_high.mul_add(u, p_low);
    let j = inner.mul_add(u, C0 * b);
    if n.abs() <= 126.0 {
        return j.mul_add(k, k);
    }
    let d = if n <= 0.0 { 0x8200_0000u32 } else { 0 };
    let s1 = f32::from_bits(d.wrapping_add(0x7f00_0000));
    let s2 = f32::from_bits(e.wrapping_sub(d));
    if n.abs() > 192.0 {
        s1 * s1
    } else {
        j.mul_add(s2, s2) * s1
    }
}

/// Attention output (`dv` floats) for `query` over the first `visible` keys.
pub fn attend_row(kv: &TiledKv, query: &[f32], visible: usize, scale: f32, out: &mut [f32]) {
    attend_rows(kv, &[query], &[visible], scale, &mut [out]);
}

/// Attention over keys `first..visible` only, with the tiles still counted from key 0 the way
/// llama.cpp evaluates a window as a mask over the whole sequence: tiles before the window are
/// skipped and the keys of a straddling tile that fall before it weigh nothing.
pub fn attend_row_window(
    kv: &TiledKv,
    query: &[f32],
    first: usize,
    visible: usize,
    scale: f32,
    out: &mut [f32],
) {
    assert!(first < visible, "an empty window");
    #[cfg(target_arch = "aarch64")]
    if kv.dv.is_multiple_of(4) {
        crate::flash_neon::attend_window(kv, query, first, visible, scale, out);
        return;
    }
    attend_window_portable(kv, query, first, visible, scale, out);
}

/// Attention for several queries against the same keys; each result equals `attend_row` for that
/// query alone. Queries that see the same number of keys share the key and value loads.
pub fn attend_rows(
    kv: &TiledKv,
    queries: &[&[f32]],
    visibles: &[usize],
    scale: f32,
    outs: &mut [&mut [f32]],
) {
    assert!(queries.len() == visibles.len() && queries.len() == outs.len());
    #[cfg(target_arch = "aarch64")]
    if kv.dv.is_multiple_of(4) {
        for ((qs, vs), os) in queries
            .chunks(crate::flash_neon::GROUP)
            .zip(visibles.chunks(crate::flash_neon::GROUP))
            .zip(outs.chunks_mut(crate::flash_neon::GROUP))
        {
            crate::flash_neon::attend_group(kv, qs, vs, scale, os);
        }
        return;
    }
    for ((q, v), o) in queries.iter().zip(visibles).zip(outs.iter_mut()) {
        attend_row_portable(kv, q, *v, scale, o);
    }
}

/// Attention for many queries that all see the first `visible` keys; each result equals
/// `attend_row` for that query alone.
pub fn attend_block(
    kv: &TiledKv,
    queries: &[&[f32]],
    visible: usize,
    scale: f32,
    outs: &mut [&mut [f32]],
) {
    assert!(queries.len() == outs.len());
    #[cfg(target_arch = "aarch64")]
    if kv.dv.is_multiple_of(4) {
        crate::flash_neon::attend_block(kv, queries, visible, scale, outs);
        return;
    }
    for (q, o) in queries.iter().zip(outs.iter_mut()) {
        attend_row_portable(kv, q, visible, scale, o);
    }
}

/// The reference evaluation; the vector versions must equal it bit for bit.
pub fn attend_row_portable(
    kv: &TiledKv,
    query: &[f32],
    visible: usize,
    scale: f32,
    out: &mut [f32],
) {
    attend_window_portable(kv, query, 0, visible, scale, out);
}

/// [`attend_row_window`] in portable code; with `first == 0` it is [`attend_row_portable`].
pub fn attend_window_portable(
    kv: &TiledKv,
    query: &[f32],
    first: usize,
    visible: usize,
    scale: f32,
    out: &mut [f32],
) {
    let (dk, dv) = (kv.dk, kv.dv);
    let mut sum = 0f32;
    let mut max = f32::NEG_INFINITY;
    let mut acc = vec![0f32; dv];
    let mut scores = [0f32; TILE];
    for tile in first / TILE..visible.div_ceil(TILE) {
        let live = (visible - tile * TILE).min(TILE);
        let before = first.saturating_sub(tile * TILE);
        scores.fill(0.0);
        for (d, q) in query.iter().enumerate().take(dk) {
            let keys = &kv.keys[(tile * dk + d) * TILE..][..TILE];
            for (s, k) in scores.iter_mut().zip(keys) {
                *s = k.mul_add(*q, *s);
            }
        }
        scores[live..].fill(f32::NEG_INFINITY);
        for s in &mut scores[..live] {
            *s *= scale;
        }
        scores[..before].fill(f32::NEG_INFINITY);
        let tile_max = scores[..live]
            .iter()
            .fold(f32::NEG_INFINITY, |m, s| m.max(*s));
        let new_max = max.max(tile_max);
        if new_max > max {
            let shrink = (max - new_max).exp();
            acc.iter_mut().for_each(|a| *a *= shrink);
            sum *= shrink;
        }
        max = new_max;
        let mut tile_sum = 0f64;
        for group in scores.chunks_exact_mut(4) {
            for s in group.iter_mut() {
                *s = approx_exp(*s - new_max);
            }
            tile_sum += f64::from((group[0] + group[1]) + (group[2] + group[3]));
        }
        sum = (f64::from(sum) + tile_sum) as f32;
        for (offset, weight) in scores[..live].iter().enumerate() {
            let row = &kv.values[(tile * TILE + offset) * dv..][..dv];
            for (a, v) in acc.iter_mut().zip(row) {
                *a = v.mul_add(*weight, *a);
            }
        }
    }
    let inverse = if sum == 0.0 { 0.0 } else { 1.0 / sum };
    for (o, a) in out.iter_mut().zip(&acc) {
        *o = a * inverse;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::f16::f32_to_f16;
    use crate::rng::Rng;

    #[test]
    fn the_exponential_stays_within_two_ulp_and_flushes_at_the_extremes() {
        let mut x = -80.0f32;
        while x < 88.0 {
            let want = f64::from(x).exp();
            let got = f64::from(approx_exp(x));
            assert!(
                ((got - want) / want).abs() < 3e-7,
                "x = {x}: {got} vs {want}"
            );
            x += 0.0173;
        }
        assert_eq!(approx_exp(0.0), 1.0);
        assert_eq!(approx_exp(f32::NEG_INFINITY), 0.0);
        assert_eq!(approx_exp(-200.0), 0.0);
        assert_eq!(approx_exp(100.0), f32::INFINITY);
    }

    fn naive(
        q: &[f32],
        keys: &[Vec<f32>],
        values: &[Vec<f32>],
        visible: usize,
        scale: f32,
    ) -> Vec<f64> {
        let scores: Vec<f64> = keys[..visible]
            .iter()
            .map(|k| {
                k.iter()
                    .zip(q)
                    .map(|(a, b)| f64::from(*a) * f64::from(*b))
                    .sum::<f64>()
                    * f64::from(scale)
            })
            .collect();
        let max = scores.iter().fold(f64::MIN, |m, s| m.max(*s));
        let exps: Vec<f64> = scores.iter().map(|s| (s - max).exp()).collect();
        let total: f64 = exps.iter().sum();
        (0..q.len())
            .map(|d| {
                exps.iter()
                    .zip(values)
                    .map(|(e, v)| e / total * f64::from(v[d]))
                    .sum()
            })
            .collect()
    }

    #[test]
    fn rows_match_a_double_precision_softmax_across_tile_boundaries() {
        let (dk, n_kv) = (32, 200);
        let mut rng = Rng::new(9);
        let mut random = |len: usize| -> Vec<f32> { (0..len).map(|_| rng.next_normal()).collect() };
        let half = |v: Vec<f32>| -> Vec<u16> { v.iter().map(|x| f32_to_f16(*x)).collect() };
        let keys: Vec<Vec<u16>> = (0..n_kv).map(|_| half(random(dk))).collect();
        let values: Vec<Vec<u16>> = (0..n_kv).map(|_| half(random(dk))).collect();
        let q = random(dk);
        let kv = TiledKv::new(dk, dk, n_kv, |p| &keys[p], |p| &values[p]);
        let wide = |rows: &[Vec<u16>]| -> Vec<Vec<f32>> {
            rows.iter()
                .map(|r| r.iter().map(|h| f16_to_f32(*h)).collect())
                .collect()
        };
        let (keys, values) = (wide(&keys), wide(&values));
        for visible in [1, 63, 64, 65, 130, 200] {
            let mut got = vec![0f32; dk];
            attend_row(&kv, &q, visible, 0.25, &mut got);
            let want = naive(&q, &keys, &values, visible, 0.25);
            for (g, w) in got.iter().zip(&want) {
                assert!(
                    (f64::from(*g) - w).abs() < 2e-5,
                    "visible {visible}: {g} vs {w}"
                );
            }
        }
    }

    #[test]
    fn grouped_queries_equal_the_portable_row_to_the_last_bit() {
        let mut rng = Rng::new(77);
        for (dk, dv, n_kv, spread) in [
            (64, 64, 900, 1.0f32),
            (128, 128, 300, 1.0),
            (128, 128, 130, 25.0),
            (32, 8, 70, 400.0),
            (64, 64, 5, 1.0),
            (5, 12, 64, 1.0),
            (33, 20, 65, 1.0),
            (7, 4, 63, 3.0),
            (9, 6, 129, 1.0),
            (96, 68, 128, 1.0),
            (3, 76, 127, 1.0),
        ] {
            let half = |rng: &mut Rng, len: usize| -> Vec<u16> {
                (0..len)
                    .map(|_| f32_to_f16(rng.next_normal() * spread))
                    .collect()
            };
            let keys: Vec<Vec<u16>> = (0..n_kv).map(|_| half(&mut rng, dk)).collect();
            let values: Vec<Vec<u16>> = (0..n_kv).map(|_| half(&mut rng, dv)).collect();
            let kv = TiledKv::new(dk, dv, n_kv, |p| &keys[p], |p| &values[p]);
            let queries: Vec<Vec<f32>> = (0..6)
                .map(|_| (0..dk).map(|_| rng.next_normal() * spread).collect())
                .collect();
            let refs: Vec<&[f32]> = queries.iter().map(|q| q.as_slice()).collect();
            let scale = 1.0 / (dk as f32).sqrt();
            let counts: [[usize; 6]; 3] = [
                [n_kv; 6],
                [1, 2, 3, 4, 5, 6],
                [n_kv, n_kv / 2 + 1, n_kv, n_kv.min(64), n_kv.min(65), 1],
            ];
            for visibles in counts {
                let visibles = visibles.map(|v| v.min(n_kv));
                let mut fast = vec![vec![0f32; dv]; 6];
                let mut outs: Vec<&mut [f32]> = fast.iter_mut().map(|o| o.as_mut_slice()).collect();
                attend_rows(&kv, &refs, &visibles, scale, &mut outs);
                for (i, got) in fast.iter().enumerate() {
                    let mut want = vec![0f32; dv];
                    attend_row_portable(&kv, &queries[i], visibles[i], scale, &mut want);
                    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
                    assert_eq!(
                        bits(got),
                        bits(&want),
                        "dk {dk} dv {dv} query {i} sees {}",
                        visibles[i]
                    );
                }
            }
        }
    }

    #[test]
    fn blocks_of_queries_equal_the_portable_row_to_the_last_bit() {
        let mut rng = Rng::new(31);
        for (dk, dv, n_kv, queries, spread) in [
            (72, 72, 300, 13usize, 1.0f32),
            (64, 64, 129, 4, 3.0),
            (80, 80, 64, 9, 1.0),
            (7, 12, 70, 6, 1.0),
            (33, 20, 5, 5, 25.0),
            (5, 4, 131, 1, 400.0),
        ] {
            let half = |rng: &mut Rng, len: usize| -> Vec<u16> {
                (0..len)
                    .map(|_| f32_to_f16(rng.next_normal() * spread))
                    .collect()
            };
            let keys: Vec<Vec<u16>> = (0..n_kv).map(|_| half(&mut rng, dk)).collect();
            let values: Vec<Vec<u16>> = (0..n_kv).map(|_| half(&mut rng, dv)).collect();
            let kv = TiledKv::new(dk, dv, n_kv, |p| &keys[p], |p| &values[p]);
            let rows: Vec<Vec<f32>> = (0..queries)
                .map(|_| (0..dk).map(|_| rng.next_normal() * spread).collect())
                .collect();
            let refs: Vec<&[f32]> = rows.iter().map(|q| q.as_slice()).collect();
            let scale = 1.0 / (dk as f32).sqrt();
            for visible in [n_kv, n_kv.min(64), n_kv / 2 + 1, 1] {
                let mut fast = vec![vec![0f32; dv]; queries];
                let mut outs: Vec<&mut [f32]> = fast.iter_mut().map(|o| o.as_mut_slice()).collect();
                attend_block(&kv, &refs, visible, scale, &mut outs);
                for (i, got) in fast.iter().enumerate() {
                    let mut want = vec![0f32; dv];
                    attend_row_portable(&kv, &rows[i], visible, scale, &mut want);
                    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
                    assert_eq!(
                        bits(got),
                        bits(&want),
                        "dk {dk} dv {dv} query {i} sees {visible}"
                    );
                }
            }
        }
    }

    #[test]
    #[ignore]
    fn bench_rows() {
        let (dk, n_kv) = (64, 912);
        let mut rng = Rng::new(5);
        let half = |rng: &mut Rng, len: usize| -> Vec<u16> {
            (0..len).map(|_| f32_to_f16(rng.next_normal())).collect()
        };
        let keys: Vec<Vec<u16>> = (0..n_kv).map(|_| half(&mut rng, dk)).collect();
        let values: Vec<Vec<u16>> = (0..n_kv).map(|_| half(&mut rng, dk)).collect();
        let kv = TiledKv::new(dk, dk, n_kv, |p| &keys[p], |p| &values[p]);
        let q: Vec<f32> = (0..dk).map(|_| rng.next_normal()).collect();
        let mut out = vec![0f32; dk];
        for (name, f) in [
            (
                "fast",
                attend_row as fn(&TiledKv, &[f32], usize, f32, &mut [f32]),
            ),
            ("portable", attend_row_portable),
        ] {
            let mut times: Vec<std::time::Duration> = (0..300)
                .map(|_| {
                    let t = std::time::Instant::now();
                    f(&kv, &q, n_kv, 0.125, &mut out);
                    t.elapsed()
                })
                .collect();
            times.sort();
            println!("{name}: min {:?} median {:?} per row", times[0], times[150]);
        }
    }

    #[test]
    fn keys_past_the_visible_count_never_contribute() {
        let dk = 8;
        let keys: Vec<Vec<u16>> = (0..70)
            .map(|p| vec![f32_to_f16(p as f32 * 0.01); dk])
            .collect();
        let values: Vec<Vec<u16>> = (0..70).map(|p| vec![f32_to_f16(p as f32); dk]).collect();
        let kv = TiledKv::new(dk, dk, 70, |p| &keys[p], |p| &values[p]);
        let mut out = vec![0f32; dk];
        attend_row(&kv, &[1.0; 8], 1, 1.0, &mut out);
        assert_eq!(out, vec![0.0; dk]);
        attend_row(&kv, &[0.0; 8], 2, 1.0, &mut out);
        assert!((out[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_window_sees_only_its_keys_and_keeps_tiles_counted_from_the_start() {
        let mut rng = Rng::new(91);
        let (dk, dv, n_kv) = (16, 16, 300);
        let half = |rng: &mut Rng, len: usize| -> Vec<u16> {
            (0..len).map(|_| f32_to_f16(rng.next_normal())).collect()
        };
        let keys: Vec<Vec<u16>> = (0..n_kv).map(|_| half(&mut rng, dk)).collect();
        let values: Vec<Vec<u16>> = (0..n_kv).map(|_| half(&mut rng, dv)).collect();
        let kv = TiledKv::new(dk, dv, n_kv, |p| &keys[p], |p| &values[p]);
        let q: Vec<f32> = (0..dk).map(|_| rng.next_normal()).collect();
        let wide = |rows: &[Vec<u16>]| -> Vec<Vec<f32>> {
            rows.iter()
                .map(|r| r.iter().map(|h| f16_to_f32(*h)).collect())
                .collect()
        };
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        for (first, visible) in [
            (0, 64),
            (0, 200),
            (37, 101),
            (64, 128),
            (100, 300),
            (250, 251),
        ] {
            let mut got = vec![0f32; dv];
            attend_row_window(&kv, &q, first, visible, 0.3, &mut got);
            let mut portable = vec![0f32; dv];
            attend_window_portable(&kv, &q, first, visible, 0.3, &mut portable);
            assert_eq!(bits(&got), bits(&portable), "{first}..{visible}");
            let want = naive(
                &q,
                &wide(&keys[first..visible]),
                &wide(&values[first..visible]),
                visible - first,
                0.3,
            );
            for (g, w) in got.iter().zip(&want) {
                assert!((f64::from(*g) - w).abs() < 2e-5, "{first}..{visible}");
            }
        }
        let mut from_zero = vec![0f32; dv];
        attend_row_window(&kv, &q, 0, 200, 0.3, &mut from_zero);
        let mut whole = vec![0f32; dv];
        attend_row(&kv, &q, 200, 0.3, &mut whole);
        assert_eq!(bits(&from_zero), bits(&whole));
        let shifted = TiledKv::new(dk, dv, n_kv - 37, |p| &keys[p + 37], |p| &values[p + 37]);
        let mut realigned = vec![0f32; dv];
        attend_row(&shifted, &q, 101 - 37, 0.3, &mut realigned);
        let mut window = vec![0f32; dv];
        attend_row_window(&kv, &q, 37, 101, 0.3, &mut window);
        assert_ne!(bits(&window), bits(&realigned));
    }
}
