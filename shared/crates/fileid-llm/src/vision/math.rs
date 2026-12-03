// SPDX-License-Identifier: Apache-2.0
//! Element-wise operations for the vision tower.

use std::sync::OnceLock;

use crate::kernel::Pool;
use crate::quant::f16::{f16_to_f32, f32_to_f16};

/// `exp(x)` to about 1e-7 relative error, written without branches so the compiler can vectorise it.
#[inline(always)]
pub fn fast_exp(x: f32) -> f32 {
    const LOG2_E: f32 = std::f32::consts::LOG2_E;
    const LN2_HI: f32 = 0.693_145_75;
    const LN2_LO: f32 = 1.428_606_8e-6;
    let x = x.clamp(-87.0, 88.0);
    let n = (x * LOG2_E + 0.5).floor();
    let r = x - n * LN2_HI - n * LN2_LO;
    let p = 1.0
        + r * (1.0
            + r * (0.5
                + r * (1.0 / 6.0
                    + r * (1.0 / 24.0
                        + r * (1.0 / 120.0 + r * (1.0 / 720.0 + r * (1.0 / 5040.0)))))));
    p * f32::from_bits(((n as i32 + 127) as u32) << 23)
}

/// Layer normalisation of every `width`-wide row: `(x - mean) / sqrt(var + eps) * weight + bias`.
pub fn layer_norm_rows(
    pool: &Pool,
    x: &[f32],
    width: usize,
    weight: &[f32],
    bias: &[f32],
    eps: f32,
) -> Vec<f32> {
    let mut out = vec![0f32; x.len()];
    pool.for_each_chunk_mut(&mut out, width * 16, &|chunk, piece| {
        let base = chunk * width * 16;
        for (row, dst) in piece.chunks_exact_mut(width).enumerate() {
            let src = &x[base + row * width..base + (row + 1) * width];
            let mean = src.iter().map(|v| f64::from(*v)).sum::<f64>() / width as f64;
            let var = src
                .iter()
                .map(|v| {
                    let d = f64::from(*v) - mean;
                    d * d
                })
                .sum::<f64>()
                / width as f64;
            let scale = (1.0 / (var + f64::from(eps)).sqrt()) as f32;
            let mean = mean as f32;
            for (((d, v), w), b) in dst.iter_mut().zip(src).zip(weight).zip(bias) {
                *d = (v - mean) * scale * w + b;
            }
        }
    });
    out
}

/// Layer normalisation evaluated in the order and rounding of llama.cpp's generic CPU kernel: the
/// mean comes from a double-precision sum rounded to single precision, the variance from groups
/// of four squares added in single precision and accumulated in double, and the scale, weight
/// and bias are applied as three separate single-precision steps.
pub fn layer_norm_rows_llama(
    pool: &Pool,
    x: &[f32],
    width: usize,
    weight: &[f32],
    bias: &[f32],
    eps: f32,
) -> Vec<f32> {
    let mut out = vec![0f32; x.len()];
    pool.for_each_chunk_mut(&mut out, width * 16, &|chunk, piece| {
        let base = chunk * width * 16;
        for (row, dst) in piece.chunks_exact_mut(width).enumerate() {
            let src = &x[base + row * width..base + (row + 1) * width];
            let sum = src.iter().map(|v| f64::from(*v)).sum::<f64>() as f32;
            let mean = sum / width as f32;
            let mut squares = 0f64;
            for (d, group) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                let centred = [
                    group[0] - mean,
                    group[1] - mean,
                    group[2] - mean,
                    group[3] - mean,
                ];
                d.copy_from_slice(&centred);
                let sq = centred.map(|v| v * v);
                squares += f64::from((sq[0] + sq[1]) + (sq[2] + sq[3]));
            }
            let variance = (squares / width as f64) as f32;
            let scale = 1.0f32 / (variance + eps).sqrt();
            for ((d, w), b) in dst.iter_mut().zip(weight).zip(bias) {
                *d = (*d * scale) * w + b;
            }
        }
    });
    out
}

/// RMS normalisation of every row followed by the weight, in the order and rounding of llama.cpp's
/// generic CPU kernels: the sum of squares is accumulated in double precision, the scale is
/// computed in single precision, and the weight is a separate multiplication.
pub fn rms_norm_rows(pool: &Pool, x: &[f32], weight: &[f32], eps: f32) -> Vec<f32> {
    let width = weight.len();
    let mut out = vec![0f32; x.len()];
    pool.for_each_chunk_mut(&mut out, width * 16, &|chunk, piece| {
        let base = chunk * width * 16;
        for (row, dst) in piece.chunks_exact_mut(width).enumerate() {
            let src = &x[base + row * width..base + (row + 1) * width];
            let sum: f64 = src.iter().map(|v| f64::from(*v * *v)).sum();
            let mean = (sum / width as f64) as f32;
            let scale = 1.0f32 / (mean + eps).sqrt();
            for ((d, v), w) in dst.iter_mut().zip(src).zip(weight) {
                *d = (v * scale) * w;
            }
        }
    });
    out
}

const GELU_COEF: f32 = 0.044_715;
const SQRT_2_OVER_PI: f32 = 0.797_884_6;

fn gelu_of_half(half: u16) -> f32 {
    let x = f16_to_f32(half);
    let cubic = (GELU_COEF * x).mul_add(x, 1.0);
    let inner = (SQRT_2_OVER_PI * x) * cubic;
    f16_to_f32(f32_to_f16((0.5 * x) * (1.0 + inner.tanh())))
}

/// The result for every half-precision input, so a lookup replaces the `tanh`.
pub(crate) fn gelu_table() -> &'static [f32] {
    static TABLE: OnceLock<Box<[f32]>> = OnceLock::new();
    TABLE.get_or_init(|| (0..=u16::MAX).map(gelu_of_half).collect())
}

/// The tanh form of GELU as llama.cpp's CPU backend evaluates it: the input is rounded to half
/// precision, looked up, and the result rounded to half precision again.
pub(crate) fn gelu_with(table: &[f32], x: f32) -> f32 {
    if x <= -10.0 {
        return 0.0;
    }
    if x >= 10.0 {
        return x;
    }
    table[usize::from(f32_to_f16(x))]
}

pub fn gelu_in_place(pool: &Pool, x: &mut [f32]) {
    let table = gelu_table();
    pool.for_each_chunk_mut(x, 8192, &|_, piece| {
        for v in piece {
            *v = gelu_with(table, *v);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gelu_f16_table(x: f32) -> f32 {
        gelu_with(gelu_table(), x)
    }

    #[test]
    fn fast_exp_tracks_std_exp_across_the_softmax_range() {
        let mut worst = 0f32;
        let mut x = -87.0f32;
        while x < 20.0 {
            let want = x.exp();
            let got = fast_exp(x);
            worst = worst.max(((got - want) / want).abs());
            x += 0.0137;
        }
        assert!(worst < 3e-7, "worst relative error {worst}");
        assert_eq!(fast_exp(0.0), 1.0);
        assert!(fast_exp(-1000.0) < 1e-37);
    }

    #[test]
    fn layer_norm_gives_zero_mean_unit_variance_before_scaling() {
        let pool = Pool::new(2);
        let x: Vec<f32> = (0..64)
            .map(|i| (i as f32 * 0.37).sin() * 5.0 + 3.0)
            .collect();
        let out = layer_norm_rows(&pool, &x, 32, &[1.0; 32], &[0.0; 32], 1e-6);
        for row in out.chunks_exact(32) {
            let mean: f32 = row.iter().sum::<f32>() / 32.0;
            let var: f32 = row.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / 32.0;
            assert!(mean.abs() < 1e-5 && (var - 1.0).abs() < 1e-3);
        }
    }

    #[test]
    fn llama_layer_norm_rounds_each_step_to_single_precision() {
        let pool = Pool::new(2);
        let mut rng = crate::rng::Rng::new(33);
        let x: Vec<f32> = (0..4096).map(|_| rng.next_normal() * 4.0 + 1.5).collect();
        let weight: Vec<f32> = (0..1024).map(|_| 1.0 + rng.next_normal() * 0.1).collect();
        let bias: Vec<f32> = (0..1024).map(|_| rng.next_normal() * 0.1).collect();
        let got = layer_norm_rows_llama(&pool, &x, 1024, &weight, &bias, 1e-6);
        for (row, out) in x.chunks_exact(1024).zip(got.chunks_exact(1024)) {
            let mean = (row.iter().map(|v| f64::from(*v)).sum::<f64>() as f32) / 1024.0;
            let mut squares = 0f64;
            for g in row.chunks_exact(4) {
                let c: Vec<f32> = g.iter().map(|v| v - mean).collect();
                squares += f64::from((c[0] * c[0] + c[1] * c[1]) + (c[2] * c[2] + c[3] * c[3]));
            }
            let scale = 1.0f32 / (((squares / 1024.0) as f32) + 1e-6).sqrt();
            for (i, o) in out.iter().enumerate() {
                assert_eq!(*o, (((row[i] - mean) * scale) * weight[i]) + bias[i]);
            }
        }
        let exact = layer_norm_rows(&pool, &x, 1024, &weight, &bias, 1e-6);
        let worst = got
            .iter()
            .zip(&exact)
            .map(|(a, b)| (a - b).abs())
            .fold(0f32, f32::max);
        assert!(worst < 1e-4, "{worst}");
    }

    #[test]
    fn layer_norm_applies_weight_and_bias() {
        let pool = Pool::new(1);
        let out = layer_norm_rows(&pool, &[1.0, -1.0], 2, &[2.0, 2.0], &[0.5, 0.5], 0.0);
        assert!((out[0] - 2.5).abs() < 1e-5 && (out[1] + 1.5).abs() < 1e-5);
    }

    #[test]
    fn gelu_table_entry_where_fusing_the_cubic_term_changes_the_half_result() {
        let x = f16_to_f32(0xbfff);
        assert_eq!(f32_to_f16(gelu_f16_table(x)), 43475);
    }

    #[test]
    fn the_lookup_equals_evaluating_the_formula_for_every_half_input_and_a_float_sweep() {
        let direct = |x: f32| -> f32 {
            if x <= -10.0 {
                return 0.0;
            }
            if x >= 10.0 {
                return x;
            }
            let x = f16_to_f32(f32_to_f16(x));
            let cubic = (GELU_COEF * x).mul_add(x, 1.0);
            let inner = (SQRT_2_OVER_PI * x) * cubic;
            f16_to_f32(f32_to_f16((0.5 * x) * (1.0 + inner.tanh())))
        };
        for half in 0..=u16::MAX {
            let x = f16_to_f32(half);
            assert_eq!(
                gelu_f16_table(x).to_bits(),
                direct(x).to_bits(),
                "{half:#06x}"
            );
        }
        let mut x = -12.0f32;
        while x < 12.0 {
            assert_eq!(gelu_f16_table(x).to_bits(), direct(x).to_bits(), "{x}");
            x += 0.000_731;
        }
    }

    #[test]
    fn gelu_matches_known_values_to_half_precision() {
        assert_eq!(gelu_f16_table(0.0), 0.0);
        assert!((gelu_f16_table(1.0) - 0.841_192).abs() < 1e-3);
        assert!((gelu_f16_table(-1.0) + 0.158_808).abs() < 1e-3);
        assert_eq!(gelu_f16_table(-20.0), 0.0);
        assert_eq!(gelu_f16_table(20.0), 20.0);
        assert!(gelu_f16_table(f32::NAN).is_nan());
    }
}
