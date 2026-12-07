// SPDX-License-Identifier: Apache-2.0
//! The product of a half-precision row with a single-precision row as llama.cpp's AArch64 CPU
//! kernel forms it when half-precision weights meet single-precision activations: the half row is
//! widened, every run of 64 is summed in single precision (four accumulators of four lanes with
//! fused multiply-adds, the accumulators added pairwise, then the lanes, then the values past the
//! last whole sixteen one product and one sum at a time), and the runs are added in double
//! precision.

const RUN: usize = 64;
const STEP: usize = 16;

/// `half` holds values already rounded to half precision.
pub fn dot_f16_f32(half: &[f32], single: &[f32]) -> f32 {
    let mut sum = 0f64;
    for (x, y) in half.chunks(RUN).zip(single.chunks(RUN)) {
        sum += f64::from(run(x, y));
    }
    sum as f32
}

fn run(x: &[f32], y: &[f32]) -> f32 {
    let whole = x.len() / STEP * STEP;
    let mut acc = [[0f32; 4]; 4];
    for (xs, ys) in x[..whole]
        .chunks_exact(STEP)
        .zip(y[..whole].chunks_exact(STEP))
    {
        for (j, lanes) in acc.iter_mut().enumerate() {
            for (l, a) in lanes.iter_mut().enumerate() {
                *a = xs[4 * j + l].mul_add(ys[4 * j + l], *a);
            }
        }
    }
    let lane = |l: usize| (acc[0][l] + acc[2][l]) + (acc[1][l] + acc[3][l]);
    let mut sum = (lane(0) + lane(1)) + (lane(2) + lane(3));
    for (a, b) in x[whole..].iter().zip(&y[whole..]) {
        sum += a * b;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_of_sixty_four_are_added_in_double_precision() {
        let x: Vec<f32> = (0..128).map(|i| if i < 64 { 1.0e8 } else { 1.0 }).collect();
        let y = vec![1.0f32; 128];
        let in_single = (64.0e8f32) + 64.0;
        assert_eq!(dot_f16_f32(&x, &y), (64.0e8f64 + 64.0) as f32);
        assert_eq!(in_single, 64.0e8f32 + 64.0);
    }

    #[test]
    fn plain_half_matrices_use_this_order_and_leave_activations_unrounded() {
        use crate::kernel::{Input, Isa, Pool, QMatrix};
        use crate::quant::activation::QuantizedActivation;
        use crate::quant::f16::{f16_to_f32, f32_to_f16};
        let (rows, cols) = (3, 200);
        let weights: Vec<u16> = (0..rows * cols)
            .map(|i| f32_to_f16(((i * 37) % 101) as f32 / 50.0 - 1.0))
            .collect();
        let bytes: Vec<u8> = weights.iter().flat_map(|h| h.to_le_bytes()).collect();
        let matrix = QMatrix::new_plain_f16(rows, cols, bytes).unwrap();
        let x: Vec<f32> = (0..cols).map(|i| 0.1 + i as f32 * 1.0e-4).collect();
        let rounded: Vec<f32> = x.iter().map(|v| f16_to_f32(f32_to_f16(*v))).collect();
        let q = QuantizedActivation::default();
        let mut out = vec![0f32; rows];
        matrix.matmul(
            &[Input { x: &x, q: &q }],
            &mut out,
            &Pool::new(2),
            Isa::detect(),
        );
        for (r, got) in out.iter().enumerate() {
            let row: Vec<f32> = weights[r * cols..(r + 1) * cols]
                .iter()
                .map(|h| f16_to_f32(*h))
                .collect();
            assert_eq!(*got, dot_f16_f32(&row, &x));
            assert_ne!(*got, dot_f16_f32(&row, &rounded));
        }
    }

    #[test]
    fn values_past_the_last_sixteen_are_multiplied_and_added_separately() {
        let x: Vec<f32> = (0..20).map(|i| 1.0 + i as f32 / 2.0).collect();
        let y: Vec<f32> = (0..20).map(|i| 0.7 - i as f32 / 4.0).collect();
        let mut want = dot_f16_f32(&x[..16], &y[..16]);
        let mut fused = want;
        for i in 16..20 {
            want += x[i] * y[i];
            fused = x[i].mul_add(y[i], fused);
        }
        assert_eq!(dot_f16_f32(&x, &y), want);
        assert_ne!(want, fused);
    }

    #[test]
    fn one_run_uses_sixteen_lanes_reduced_pairwise() {
        let x: Vec<f32> = (0..16).map(|i| 1.0 + i as f32 / 3.0).collect();
        let y: Vec<f32> = (0..16).map(|i| 0.7 - i as f32 / 7.0).collect();
        let p: Vec<f32> = x.iter().zip(&y).map(|(a, b)| a * b).collect();
        let lane = |l: usize| (p[l] + p[8 + l]) + (p[4 + l] + p[12 + l]);
        let want = (lane(0) + lane(1)) + (lane(2) + lane(3));
        assert_eq!(dot_f16_f32(&x, &y), want);
    }
}
