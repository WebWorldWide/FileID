// SPDX-License-Identifier: Apache-2.0
//! Products of half-precision weights with activations rounded to half precision, accumulated the
//! way llama.cpp's CPU matrix kernel does on AArch64 with half-precision arithmetic: each product
//! row keeps one accumulator of eight half-precision lanes, advanced by one fused multiply-add per
//! eight inputs, and the lanes are widened and summed in single precision at the end. Widths
//! that are not a multiple of eight use the dot-product routine of the same library (four
//! accumulators for each run of 32, then the leftovers in single precision).
//!
//! Without native half-precision arithmetic the same layout is accumulated in single precision.

use super::Pool;
use crate::quant::f16::{f16_to_f32, f32_to_f16, f32_to_f16_slice};

/// Output rows handled together; the accumulation order of one output does not depend on it.
const ROWS: usize = 4;
/// Tokens handled together by one register tile.
const TILE: usize = 4;
/// Tokens whose activations stay cache-resident while a weight row group streams by.
const TOKEN_BLOCK: usize = 128;
/// Output rows of one job: a multiple of `ROWS` whose weights fit the first-level cache.
const JOB_ROWS: usize = 16;

#[derive(Debug, Clone)]
pub struct F16Matrix {
    pub rows: usize,
    pub cols: usize,
    bits: Vec<u16>,
}

struct Sink(*mut f32);

// SAFETY: jobs write disjoint `(token, row)` cells; the pool hands out each job once.
unsafe impl Sync for Sink {}

fn native() -> bool {
    #[cfg(target_arch = "aarch64")]
    {
        super::fp16_neon::available()
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        false
    }
}

impl F16Matrix {
    /// `bytes` holds `rows * cols` little-endian half-precision values.
    pub fn from_bytes(rows: usize, cols: usize, bytes: &[u8]) -> Option<Self> {
        if rows == 0 || cols == 0 || bytes.len() != rows.checked_mul(cols)?.checked_mul(2)? {
            return None;
        }
        let bits = bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        Some(Self { rows, cols, bits })
    }

    pub fn from_f32(rows: usize, cols: usize, values: &[f32]) -> Option<Self> {
        if rows == 0 || cols == 0 || values.len() != rows.checked_mul(cols)? {
            return None;
        }
        Some(Self {
            rows,
            cols,
            bits: values.iter().map(|v| f32_to_f16(*v)).collect(),
        })
    }

    /// `out[t * rows + r]` for every `cols`-wide activation row `t` of `acts`.
    pub fn matmul(&self, pool: &Pool, acts: &[f32]) -> Vec<f32> {
        self.matmul_half(pool, &Self::half_activations(pool, self.cols, acts))
    }

    /// Activations rounded to half precision, the form [`Self::matmul_half`] takes; one rounding
    /// can serve several matrices with the same width.
    pub fn half_activations(pool: &Pool, cols: usize, acts: &[f32]) -> Vec<u16> {
        assert!(
            acts.len().is_multiple_of(cols),
            "activations are not whole rows"
        );
        let mut half = vec![0u16; acts.len()];
        pool.for_each_chunk_mut(&mut half, cols * 16, &|chunk, piece| {
            let base = chunk * cols * 16;
            f32_to_f16_slice(&acts[base..base + piece.len()], piece);
        });
        half
    }

    /// [`Self::matmul`] for activations already rounded by [`Self::half_activations`].
    pub fn matmul_half(&self, pool: &Pool, half: &[u16]) -> Vec<f32> {
        let k = self.cols;
        assert!(
            half.len().is_multiple_of(k),
            "activations are not whole rows"
        );
        let n = half.len() / k;
        let mut out = vec![0f32; n * self.rows];
        let sink = Sink(out.as_mut_ptr());
        let (groups, blocks) = (self.rows.div_ceil(JOB_ROWS), n.div_ceil(TOKEN_BLOCK));
        let tiled = k.is_multiple_of(8) && self.rows.is_multiple_of(ROWS);
        let native = native();
        pool.run(groups * blocks, &|job| {
            let (block, group) = (job / groups, job % groups);
            let rows = group * JOB_ROWS..((group + 1) * JOB_ROWS).min(self.rows);
            let tokens = block * TOKEN_BLOCK..((block + 1) * TOKEN_BLOCK).min(n);
            let sink = &sink;
            let mut put = |t: usize, r: usize, value: f32| {
                debug_assert!(t < n && r < self.rows);
                // SAFETY: `(t, r)` lies in this job's disjoint tile of the output.
                unsafe { *sink.0.add(t * self.rows + r) = value };
            };
            if tiled {
                self.tiled(half, rows, tokens, native, &mut put);
            } else {
                for r in rows {
                    let w = &self.bits[r * k..(r + 1) * k];
                    for t in tokens.clone() {
                        put(t, r, dot(native, w, &half[t * k..(t + 1) * k]));
                    }
                }
            }
        });
        out
    }

    /// Token tiles outermost, so one tile of activations serves every row group of the job
    /// while those weight rows stay in the first-level cache.
    fn tiled(
        &self,
        half: &[u16],
        rows: std::ops::Range<usize>,
        tokens: std::ops::Range<usize>,
        native: bool,
        put: &mut dyn FnMut(usize, usize, f32),
    ) {
        let k = self.cols;
        let mut t = tokens.start;
        while t < tokens.end {
            let live = (tokens.end - t).min(TILE);
            let b: [&[u16]; TILE] = std::array::from_fn(|j| {
                let at = (t + j.min(live - 1)) * k;
                &half[at..at + k]
            });
            for first in rows.clone().step_by(ROWS) {
                let a: [&[u16]; ROWS] =
                    std::array::from_fn(|i| &self.bits[(first + i) * k..(first + i + 1) * k]);
                let sums = tile(native, a, b);
                for (j, column) in sums.iter().enumerate().take(live) {
                    for (i, value) in column.iter().enumerate() {
                        put(t + j, first + i, *value);
                    }
                }
            }
            t += live;
        }
    }
}

/// `[token][row]` sums of four weight rows against four activation rows.
fn tile(native: bool, a: [&[u16]; ROWS], b: [&[u16]; TILE]) -> [[f32; ROWS]; TILE] {
    #[cfg(target_arch = "aarch64")]
    if native {
        // SAFETY: half-precision arithmetic was detected; every slice holds `k` values and `k` is a
        // multiple of eight.
        return unsafe { neon::tile(a, b) };
    }
    let _ = native;
    portable_tile(a, b)
}

fn portable_tile(a: [&[u16]; ROWS], b: [&[u16]; TILE]) -> [[f32; ROWS]; TILE] {
    let k = a[0].len();
    let mut out = [[0f32; ROWS]; TILE];
    for (j, column) in out.iter_mut().enumerate() {
        for (i, slot) in column.iter_mut().enumerate() {
            let mut lanes = [0f32; 8];
            for l in (0..k).step_by(8) {
                for (lane, acc) in lanes.iter_mut().enumerate() {
                    *acc = f16_to_f32(a[i][l + lane]).mul_add(f16_to_f32(b[j][l + lane]), *acc);
                }
            }
            let s: [f32; 4] = std::array::from_fn(|x| lanes[x] + lanes[x + 4]);
            *slot = (s[0] + s[1]) + (s[2] + s[3]);
        }
    }
    out
}

/// One product of a weight row and an activation row of any length.
fn dot(native: bool, w: &[u16], x: &[u16]) -> f32 {
    #[cfg(target_arch = "aarch64")]
    if native {
        let body = w.len() & !31;
        let mut sum = if body == 0 {
            0.0
        } else {
            super::fp16_neon::dot(&w[..body], &x[..body])
        };
        for (a, b) in w[body..].iter().zip(&x[body..]) {
            sum = f16_to_f32(*a).mul_add(f16_to_f32(*b), sum);
        }
        return sum;
    }
    let _ = native;
    let mut lanes = [0f32; 8];
    for (i, (a, b)) in w.iter().zip(x).enumerate() {
        lanes[i % 8] = f16_to_f32(*a).mul_add(f16_to_f32(*b), lanes[i % 8]);
    }
    let s: [f32; 4] = std::array::from_fn(|x| lanes[x] + lanes[x + 4]);
    (s[0] + s[1]) + (s[2] + s[3])
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use std::arch::aarch64::{vdupq_n_u16, vld1q_u16};

    use super::{ROWS, TILE};
    use crate::kernel::fp16_neon::{fma, widen};

    /// # Safety
    /// The CPU must support half-precision arithmetic, and all eight slices must be as long as
    /// `a[0]`, which must be a multiple of eight.
    #[target_feature(enable = "neon")]
    pub unsafe fn tile(a: [&[u16]; ROWS], b: [&[u16]; TILE]) -> [[f32; ROWS]; TILE] {
        let k = a[0].len();
        let zero = vdupq_n_u16(0);
        let mut acc = [[zero; ROWS]; TILE];
        let mut l = 0;
        while l < k {
            // SAFETY: `l + 8 <= k` and every slice holds `k` values.
            unsafe {
                let av: [_; ROWS] = std::array::from_fn(|i| vld1q_u16(a[i].as_ptr().add(l)));
                for (j, column) in acc.iter_mut().enumerate() {
                    let bv = vld1q_u16(b[j].as_ptr().add(l));
                    for (i, cell) in column.iter_mut().enumerate() {
                        *cell = fma(*cell, av[i], bv);
                    }
                }
            }
            l += 8;
        }
        let mut out = [[0f32; ROWS]; TILE];
        for (j, column) in acc.iter().enumerate() {
            for (i, cell) in column.iter().enumerate() {
                let [lo, hi] = widen(*cell);
                let s = [lo[0] + hi[0], lo[1] + hi[1], lo[2] + hi[2], lo[3] + hi[3]];
                out[j][i] = (s[0] + s[1]) + (s[2] + s[3]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::f16::f16_fma;
    use crate::rng::Rng;

    fn reference(w: &[u16], x: &[u16]) -> f32 {
        let mut lanes = [0u16; 8];
        for l in (0..w.len()).step_by(8) {
            for (lane, acc) in lanes.iter_mut().enumerate() {
                *acc = f16_fma(w[l + lane], x[l + lane], *acc);
            }
        }
        let wide: Vec<f32> = lanes.iter().map(|h| f16_to_f32(*h)).collect();
        let s: Vec<f32> = (0..4).map(|i| wide[i] + wide[i + 4]).collect();
        (s[0] + s[1]) + (s[2] + s[3])
    }

    fn data(rows: usize, k: usize, tokens: usize) -> (F16Matrix, Vec<f32>) {
        let mut rng = Rng::new(17);
        let w: Vec<f32> = (0..rows * k).map(|_| rng.next_normal() * 0.05).collect();
        let x: Vec<f32> = (0..tokens * k).map(|_| rng.next_normal()).collect();
        (F16Matrix::from_f32(rows, k, &w).unwrap(), x)
    }

    #[test]
    fn products_equal_the_half_precision_reference_bit_for_bit_when_native() {
        if !native() {
            return;
        }
        let (m, x) = data(8, 96, 7);
        let out = m.matmul(&Pool::new(3), &x);
        for t in 0..7 {
            let xh: Vec<u16> = x[t * 96..(t + 1) * 96]
                .iter()
                .map(|v| f32_to_f16(*v))
                .collect();
            for r in 0..8 {
                let want = reference(&m.bits[r * 96..(r + 1) * 96], &xh);
                assert_eq!(
                    out[t * 8 + r].to_bits(),
                    want.to_bits(),
                    "token {t} row {r}"
                );
            }
        }
    }

    #[test]
    fn every_shape_stays_close_to_the_exact_product() {
        for (rows, k, tokens) in [(8, 64, 9), (6, 64, 3), (8, 100, 5), (4, 588, 130)] {
            let (m, x) = data(rows, k, tokens);
            let out = m.matmul(&Pool::new(2), &x);
            for t in 0..tokens {
                for r in 0..rows {
                    let exact: f64 = (0..k)
                        .map(|i| {
                            f64::from(f16_to_f32(m.bits[r * k + i]))
                                * f64::from(f16_to_f32(f32_to_f16(x[t * k + i])))
                        })
                        .sum();
                    let scale = (k as f64).sqrt() * 0.05;
                    assert!(
                        (f64::from(out[t * rows + r]) - exact).abs() < 0.02 * scale + 0.02,
                        "{rows}x{k} token {t} row {r}: {} vs {exact}",
                        out[t * rows + r]
                    );
                }
            }
        }
    }

    #[test]
    fn the_portable_tile_matches_the_native_one_to_single_precision_noise() {
        let (m, x) = data(4, 64, 4);
        let half: Vec<u16> = x.iter().map(|v| f32_to_f16(*v)).collect();
        let a: [&[u16]; ROWS] = std::array::from_fn(|i| &m.bits[i * 64..(i + 1) * 64]);
        let b: [&[u16]; TILE] = std::array::from_fn(|j| &half[j * 64..(j + 1) * 64]);
        let native = tile(native(), a, b);
        let portable = portable_tile(a, b);
        for (n, p) in native.iter().flatten().zip(portable.iter().flatten()) {
            assert!((n - p).abs() < 0.05, "{n} vs {p}");
        }
    }
}
