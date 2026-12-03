// SPDX-License-Identifier: Apache-2.0
//! Element-wise transformer operations.

use crate::flash::approx_exp;

pub fn rms_norm(x: &[f32], weight: &[f32], eps: f32, out: &mut [f32]) {
    let sum: f64 = x.iter().map(|v| f64::from(v * v)).sum();
    let mean = (sum / x.len() as f64) as f32;
    let scale = 1.0f32 / (mean + eps).sqrt();
    for ((o, v), w) in out.iter_mut().zip(x).zip(weight) {
        *o = v * scale * w;
    }
}

/// Normalises each consecutive `weight.len()` slice of `x` with the same weight (per-head q/k norm).
pub fn rms_norm_heads(x: &mut [f32], weight: &[f32], eps: f32) {
    let mut scratch = vec![0f32; weight.len()];
    for head in x.chunks_exact_mut(weight.len()) {
        rms_norm(head, weight, eps, &mut scratch);
        head.copy_from_slice(&scratch);
    }
}

/// `x / (1 + exp(-x))` with the exponential approximation of `flash::approx_exp`, as llama.cpp's
/// NEON kernels evaluate it.
pub fn silu(x: f32) -> f32 {
    x / (1.0 + approx_exp(0.0 - x))
}

pub fn softmax_in_place(x: &mut [f32]) {
    let max = x.iter().fold(f32::NEG_INFINITY, |m, v| m.max(*v));
    let mut sum = 0f32;
    for v in x.iter_mut() {
        *v = (*v - max).exp();
        sum += *v;
    }
    let inv = 1.0 / sum;
    for v in x.iter_mut() {
        *v *= inv;
    }
}

/// Rotary position embedding with the half-split ("NEOX") pairing: element `i` rotates with `i + head_dim / 2`.
///
/// Angles follow llama.cpp's recurrence: each pair's angle is the previous pair's angle times
/// `theta^(-2 / head_dim)`, all in single precision.
pub struct Rope {
    pairs: usize,
    ratio: f32,
}

impl Rope {
    pub fn new(head_dim: usize, theta: f32) -> Self {
        Self {
            pairs: head_dim / 2,
            ratio: theta.powf(-2.0 / head_dim as f32),
        }
    }

    pub fn angles(&self, pos: usize) -> (Vec<f32>, Vec<f32>) {
        let mut angle = pos as f32;
        (0..self.pairs)
            .map(|_| {
                let pair = (angle.cos(), angle.sin());
                angle *= self.ratio;
                pair
            })
            .unzip()
    }

    /// Angles of position `pos` with every angle multiplied by `scale` after the recurrence, as
    /// llama.cpp's linear rope scaling does.
    pub fn angles_scaled(&self, pos: usize, scale: f32) -> (Vec<f32>, Vec<f32>) {
        let mut angle = pos as f32;
        (0..self.pairs)
            .map(|_| {
                let scaled = scale * angle;
                let pair = (scaled.cos(), scaled.sin());
                angle *= self.ratio;
                pair
            })
            .unzip()
    }

    /// Angles for a token whose four position axes (time, height, width, extra) differ.
    /// Pair `j` takes its axis from the interleaved pattern t, h, w, t, h, w, ... limited by each
    /// axis' section length, and the leftover pairs use the extra axis.
    pub fn angles_interleaved(&self, pos: [u32; 4], sections: [usize; 4]) -> (Vec<f32>, Vec<f32>) {
        let mut angles = pos.map(|p| p as f32);
        (0..self.pairs)
            .map(|j| {
                let axis = match j % 3 {
                    0 if j < 3 * sections[0] => 0,
                    1 if j < 3 * sections[1] => 1,
                    2 if j < 3 * sections[2] => 2,
                    _ => 3,
                };
                let pair = (angles[axis].cos(), angles[axis].sin());
                angles.iter_mut().for_each(|a| *a *= self.ratio);
                pair
            })
            .unzip()
    }

    /// Angles for a token with separate time, height and width positions where pair `j` takes the
    /// axis whose contiguous section contains it (Qwen2-VL); pairs past the sections use the
    /// extra axis.
    pub fn angles_sectioned(&self, pos: [u32; 4], sections: [usize; 4]) -> (Vec<f32>, Vec<f32>) {
        let total: usize = sections.iter().sum();
        let mut angles = pos.map(|p| p as f32);
        (0..self.pairs)
            .map(|j| {
                let sector = j % total.max(1);
                let axis = if sector < sections[0] {
                    0
                } else if sector < sections[0] + sections[1] {
                    1
                } else if sector < sections[0] + sections[1] + sections[2] {
                    2
                } else {
                    3
                };
                let pair = (angles[axis].cos(), angles[axis].sin());
                angles.iter_mut().for_each(|a| *a *= self.ratio);
                pair
            })
            .unzip()
    }

    /// Rotates adjacent elements: `2i` pairs with `2i + 1`.
    pub fn apply_adjacent(&self, x: &mut [f32], cos: &[f32], sin: &[f32]) {
        for head in x.chunks_exact_mut(self.pairs * 2) {
            for (i, pair) in head.chunks_exact_mut(2).enumerate() {
                let (x0, x1) = (pair[0], pair[1]);
                pair[0] = x0.mul_add(cos[i], -(x1 * sin[i]));
                pair[1] = x0.mul_add(sin[i], x1 * cos[i]);
            }
        }
    }

    pub fn apply(&self, x: &mut [f32], cos: &[f32], sin: &[f32]) {
        let half = self.pairs;
        for head in x.chunks_exact_mut(half * 2) {
            let (a, b) = head.split_at_mut(half);
            for i in 0..half {
                let (x0, x1) = (a[i], b[i]);
                a[i] = x0.mul_add(cos[i], -(x1 * sin[i]));
                b[i] = x0.mul_add(sin[i], x1 * cos[i]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_norm_matches_the_closed_form() {
        let x = [3.0f32, 4.0];
        let mut out = [0f32; 2];
        rms_norm(&x, &[1.0, 2.0], 0.0, &mut out);
        let rms = (12.5f32).sqrt();
        assert!((out[0] - 3.0 / rms).abs() < 1e-6);
        assert!((out[1] - 8.0 / rms).abs() < 1e-6);
    }

    #[test]
    fn rope_angles_multiply_the_previous_angle_by_the_ratio_in_single_precision() {
        let rope = Rope::new(128, 5.0e6);
        let ratio = 5.0e6f32.powf(-2.0 / 128.0);
        let (cos, sin) = rope.angles(37);
        let mut angle = 37.0f32;
        for j in 0..64 {
            assert_eq!(cos[j], angle.cos(), "pair {j}");
            assert_eq!(sin[j], angle.sin(), "pair {j}");
            angle *= ratio;
        }
    }

    #[test]
    fn rotation_fuses_the_first_product_into_the_sum_as_llama_cpp_compiles_it() {
        let rope = Rope::new(8, 1000.0);
        let (cos, sin) = rope.angles(5);
        let mut rng = crate::rng::Rng::new(4);
        let original: Vec<f32> = (0..64).map(|_| rng.next_normal()).collect();
        let mut x = original.clone();
        rope.apply(&mut x, &cos, &sin);
        for (head, rotated) in original.chunks_exact(8).zip(x.chunks_exact(8)) {
            for i in 0..4 {
                let (x0, x1) = (head[i], head[i + 4]);
                assert_eq!(rotated[i], x0.mul_add(cos[i], -(x1 * sin[i])));
                assert_eq!(rotated[i + 4], x0.mul_add(sin[i], x1 * cos[i]));
            }
        }
    }

    #[test]
    fn rms_norm_rounds_the_squares_and_the_mean_to_single_precision_as_llama_cpp_does() {
        let mut rng = crate::rng::Rng::new(21);
        let x: Vec<f32> = (0..2048).map(|_| rng.next_normal() * 3.0).collect();
        let weight: Vec<f32> = (0..2048).map(|_| 1.0 + rng.next_normal() * 0.1).collect();
        let eps = 1e-6f32;
        let sum: f64 = x.iter().map(|v| f64::from(v * v)).sum();
        let mean = (sum / 2048.0) as f32;
        let scale = 1.0f32 / (mean + eps).sqrt();
        let want: Vec<f32> = x
            .iter()
            .zip(&weight)
            .map(|(v, w)| (v * scale) * w)
            .collect();
        let mut got = vec![0f32; 2048];
        rms_norm(&x, &weight, eps, &mut got);
        assert_eq!(got, want);
    }

    #[test]
    fn per_head_norm_treats_each_head_independently() {
        let mut x = [1.0f32, 1.0, 10.0, 10.0];
        rms_norm_heads(&mut x, &[1.0, 1.0], 0.0);
        for v in x {
            assert!((v - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn silu_known_values() {
        assert_eq!(silu(0.0), 0.0);
        assert!((silu(1.0) - 0.731_058_6).abs() < 1e-6);
        assert!((silu(-20.0)).abs() < 1e-6);
        for i in -300..300 {
            let x = i as f32 * 0.07;
            let want = f64::from(x) / (1.0 + (-f64::from(x)).exp());
            assert!(
                (f64::from(silu(x)) - want).abs() <= want.abs() * 5e-7 + 1e-30,
                "x = {x}"
            );
        }
    }

    #[test]
    fn softmax_sums_to_one_and_survives_large_inputs() {
        let mut x = [1000.0f32, 1001.0, 999.0];
        softmax_in_place(&mut x);
        assert!((x.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!(x[1] > x[0] && x[0] > x[2]);
    }

    #[test]
    fn rope_angles_follow_theta_to_the_minus_two_i_over_d() {
        let rope = Rope::new(4, 10_000.0);
        let (cos, sin) = rope.angles(3);
        assert!((cos[0] - 3f32.cos()).abs() < 1e-6 && (sin[0] - 3f32.sin()).abs() < 1e-6);
        assert!((cos[1] - 0.03f32.cos()).abs() < 1e-6 && (sin[1] - 0.03f32.sin()).abs() < 1e-6);
    }

    #[test]
    fn rope_rotates_half_split_pairs_and_preserves_norm() {
        let rope = Rope::new(4, 10_000.0);
        let (cos, sin) = rope.angles(2);
        let mut x = [1.0f32, 0.5, 0.0, -0.25];
        let before: f32 = x.iter().map(|v| v * v).sum();
        rope.apply(&mut x, &cos, &sin);
        assert!((x[0] - 2f32.cos()).abs() < 1e-6);
        assert!((x[2] - 2f32.sin()).abs() < 1e-6);
        let after: f32 = x.iter().map(|v| v * v).sum();
        assert!((before - after).abs() < 1e-5);
    }

    #[test]
    fn interleaved_angles_with_equal_axes_match_plain_angles() {
        let rope = Rope::new(128, 5.0e6);
        let plain = rope.angles(37);
        let multi = rope.angles_interleaved([37; 4], [24, 20, 20, 0]);
        assert_eq!(plain, multi);
    }

    #[test]
    fn interleaved_angles_pick_each_axis_in_turn_and_the_extra_axis_last() {
        let rope = Rope::new(128, 5.0e6);
        let sections = [24, 20, 20, 0];
        let (cos, _) = rope.angles_interleaved([0, 1, 2, 3], sections);
        let (cos_t, _) = rope.angles(0);
        let (cos_h, _) = rope.angles(1);
        let (cos_w, _) = rope.angles(2);
        let (cos_e, _) = rope.angles(3);
        assert_eq!(cos[0], cos_t[0]);
        assert_eq!(cos[1], cos_h[1]);
        assert_eq!(cos[2], cos_w[2]);
        assert_eq!(cos[57], cos_t[57]);
        assert_eq!(cos[58], cos_h[58]);
        assert_eq!(cos[59], cos_w[59]);
        assert_eq!(cos[60], cos_t[60]);
        assert_eq!(cos[61], cos_e[61]);
        assert_eq!(cos[62], cos_e[62]);
        assert_eq!(cos[63], cos_t[63]);
    }

    #[test]
    fn rope_at_position_zero_is_identity() {
        let rope = Rope::new(8, 5.0e6);
        let (cos, sin) = rope.angles(0);
        let mut x: Vec<f32> = (0..16).map(|i| i as f32).collect();
        let want = x.clone();
        rope.apply(&mut x, &cos, &sin);
        assert_eq!(x, want);
    }
}
