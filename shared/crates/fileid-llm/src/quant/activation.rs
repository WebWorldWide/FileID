// SPDX-License-Identifier: Apache-2.0
//! Activations quantised to int8 in groups of 32 so weights can use integer dot products.

use super::f16::{f16_to_f32, f32_to_f16};

pub const GROUP: usize = 32;

#[derive(Debug, Default, Clone)]
pub struct QuantizedActivation {
    pub scales: Vec<f32>,
    pub qs: Vec<i8>,
    /// Per group, the sum of its integers times the exact scale rounded to half precision: the
    /// `s` field of llama.cpp's Q8_1, which the `_1` weight formats multiply by their minimum.
    pub sums: Vec<f32>,
    /// The same values with one scale per 256; empty unless the length is a multiple of 256.
    pub k: SuperActivation,
}

/// The same activation quantised with one scale per 256 values, the form Q4_K weights use so
/// the weights' small integer scales can multiply integer partial sums.
#[derive(Debug, Default, Clone)]
pub struct SuperActivation {
    pub scales: Vec<f32>,
    pub qs: Vec<i8>,
    /// Sum of the int8 values of each run of 32.
    pub sums: Vec<i32>,
}

pub const SUPER_GROUP: usize = 256;

impl SuperActivation {
    /// The same arithmetic as llama.cpp's Q8_K: the value of largest magnitude maps to -127, so the
    /// scale is negative when that value is positive, and halves round to even.
    pub fn quantize(&mut self, x: &[f32]) {
        debug_assert!(x.len().is_multiple_of(SUPER_GROUP));
        self.scales.clear();
        self.qs.clear();
        self.sums.clear();
        for block in x.chunks_exact(SUPER_GROUP) {
            let mut largest = 0f32;
            for v in block {
                if v.abs() > largest.abs() {
                    largest = *v;
                }
            }
            let start = self.qs.len();
            if largest == 0.0 {
                self.qs.resize(start + SUPER_GROUP, 0);
                self.scales.push(0.0);
            } else {
                let inv = -127.0 / largest;
                self.qs.extend(
                    block
                        .iter()
                        .map(|v| (inv * v).round_ties_even().min(127.0) as i8),
                );
                self.scales.push(1.0 / inv);
            }
            self.sums.extend(
                self.qs[start..]
                    .chunks_exact(GROUP)
                    .map(|g| g.iter().map(|q| i32::from(*q)).sum::<i32>()),
            );
        }
    }
}

impl QuantizedActivation {
    /// The integers use the exact scale; the stored scale is rounded to half precision, as the
    /// Q8_0 activation format of llama.cpp stores it, so products match that runtime's.
    pub fn quantize(&mut self, x: &[f32]) {
        self.quantize_for(x, true);
    }

    /// Like [`Self::quantize`]; the per-256 form is built only when `super_form` is set, which
    /// only Q4_K weights read.
    pub fn quantize_for(&mut self, x: &[f32], super_form: bool) {
        debug_assert!(x.len().is_multiple_of(GROUP));
        self.scales.clear();
        self.qs.clear();
        self.sums.clear();
        if super_form && x.len().is_multiple_of(SUPER_GROUP) {
            self.k.quantize(x);
        } else {
            self.k = SuperActivation::default();
        }
        for group in x.chunks_exact(GROUP) {
            let amax = group.iter().fold(0f32, |m, v| m.max(v.abs()));
            let scale = amax / 127.0;
            let inv = if scale == 0.0 { 0.0 } else { 1.0 / scale };
            let start = self.qs.len();
            self.qs
                .extend(group.iter().map(|v| (v * inv).round_ties_even() as i8));
            let total: i32 = self.qs[start..].iter().map(|q| i32::from(*q)).sum();
            self.scales.push(f16_to_f32(f32_to_f16(scale)));
            self.sums.push(f16_to_f32(f32_to_f16(scale * total as f32)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::f16::{f16_to_f32, f32_to_f16};
    use crate::rng::Rng;

    #[test]
    fn groups_reconstruct_within_half_a_step() {
        let mut rng = Rng::new(11);
        let x: Vec<f32> = (0..GROUP * 8).map(|_| rng.next_normal()).collect();
        let mut act = QuantizedActivation::default();
        act.quantize(&x);
        assert_eq!(act.scales.len(), 8);
        for g in 0..8 {
            let q = &act.qs[g * GROUP..(g + 1) * GROUP];
            for (a, b) in x[g * GROUP..(g + 1) * GROUP].iter().zip(q) {
                assert!((a - act.scales[g] * f32::from(*b)).abs() <= act.scales[g] * 0.57);
            }
        }
    }

    #[test]
    fn group_scales_are_half_precision_but_the_integers_use_the_exact_scale() {
        let mut rng = Rng::new(13);
        let x: Vec<f32> = (0..GROUP * 64).map(|_| rng.next_normal() * 3.7).collect();
        let mut act = QuantizedActivation::default();
        act.quantize(&x);
        for (g, group) in x.chunks_exact(GROUP).enumerate() {
            let scale = act.scales[g];
            assert_eq!(scale, f16_to_f32(f32_to_f16(scale)), "group {g}");
            let amax = group.iter().fold(0f32, |m, v| m.max(v.abs()));
            let exact = amax / 127.0;
            assert!((scale - exact).abs() <= exact * 4.9e-4, "group {g}");
            for (v, q) in group.iter().zip(&act.qs[g * GROUP..]) {
                assert_eq!(*q, (v * (1.0 / exact)).round_ties_even() as i8, "group {g}");
            }
        }
    }

    #[test]
    fn halves_round_to_the_even_integer_as_llama_cpp_rounds_them() {
        let mut x = [0f32; GROUP];
        x[0] = 127.0;
        x[1] = 0.5;
        x[2] = 1.5;
        x[3] = 2.5;
        x[4] = -0.5;
        x[5] = -1.5;
        x[6] = -2.5;
        let mut act = QuantizedActivation::default();
        act.quantize(&x);
        assert_eq!(act.qs[..7], [127, 0, 2, 2, 0, -2, -2]);
    }

    #[test]
    fn the_largest_magnitude_maps_to_plus_or_minus_127_and_never_wraps() {
        let mut x = [0.25f32; GROUP];
        x[3] = -8.0;
        x[7] = 7.99;
        let mut act = QuantizedActivation::default();
        act.quantize(&x);
        assert_eq!(act.qs[3], -127);
        assert_eq!(act.qs[7], 127);
        assert!(act.qs.iter().all(|q| *q != i8::MIN));
    }

    #[test]
    fn group_sums_are_the_integer_total_times_the_exact_scale_in_half_precision() {
        let mut rng = Rng::new(14);
        let x: Vec<f32> = (0..GROUP * 16).map(|_| rng.next_normal() + 0.3).collect();
        let mut act = QuantizedActivation::default();
        act.quantize(&x);
        for (g, group) in x.chunks_exact(GROUP).enumerate() {
            let exact = group.iter().fold(0f32, |m, v| m.max(v.abs())) / 127.0;
            let total: i32 = act.qs[g * GROUP..(g + 1) * GROUP]
                .iter()
                .map(|q| i32::from(*q))
                .sum();
            assert_eq!(
                act.sums[g],
                f16_to_f32(f32_to_f16(exact * total as f32)),
                "group {g}"
            );
        }
    }

    #[test]
    fn reuse_overwrites_previous_contents() {
        let mut act = QuantizedActivation::default();
        act.quantize(&[1.0; 64]);
        act.quantize(&[0.0; 32]);
        assert_eq!((act.scales.len(), act.qs.len(), act.sums.len()), (1, 32, 1));
    }
}

#[cfg(test)]
mod super_tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn one_scale_per_256_with_exact_sums_per_32() {
        let mut rng = Rng::new(12);
        let x: Vec<f32> = (0..SUPER_GROUP * 3).map(|_| rng.next_normal()).collect();
        let mut act = QuantizedActivation::default();
        act.quantize(&x);
        assert_eq!(act.k.scales.len(), 3);
        assert_eq!(act.k.sums.len(), 24);
        for (g, sum) in act.k.sums.iter().enumerate() {
            let q = &act.k.qs[g * GROUP..(g + 1) * GROUP];
            assert_eq!(*sum, q.iter().map(|v| i32::from(*v)).sum::<i32>());
        }
        for (i, (v, q)) in x.iter().zip(&act.k.qs).enumerate() {
            let scale = act.k.scales[i / SUPER_GROUP];
            assert!((v - scale * f32::from(*q)).abs() <= scale.abs() * 0.5001);
        }
    }

    #[test]
    fn super_scale_is_negative_when_the_largest_value_is_positive_and_halves_round_to_even() {
        let mut act = SuperActivation::default();
        let mut x = [0f32; SUPER_GROUP];
        x[0] = 127.0;
        x[1] = 0.5;
        x[2] = 1.5;
        x[3] = 2.5;
        act.quantize(&x);
        assert_eq!(act.scales[0], -1.0);
        assert_eq!(act.qs[..4], [-127, 0, -2, -2]);
        x[0] = -127.0;
        act.quantize(&x);
        assert_eq!(act.scales[0], 1.0);
        assert_eq!(act.qs[..4], [-127, 0, 2, 2]);
    }

    #[test]
    fn widths_that_are_not_a_multiple_of_256_leave_the_super_form_empty() {
        let mut act = QuantizedActivation::default();
        act.quantize(&[1.0; 256]);
        assert_eq!(act.k.qs.len(), 256);
        act.quantize(&[1.0; 96]);
        assert!(act.k.qs.is_empty() && act.k.scales.is_empty() && act.k.sums.is_empty());
    }
}
