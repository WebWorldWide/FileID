// SPDX-License-Identifier: Apache-2.0
//! The patch embedding evaluated like llama.cpp's single-precision matrix product: products
//! accumulate with fused multiply-adds in four lanes and the lanes are added at the end, once per
//! temporal kernel, and the two kernels' results are added last.

use crate::kernel::Pool;

const LANES: usize = 4;

fn dot(patch: &[f32], kernel: &[f32]) -> f32 {
    let mut lanes = [0f32; LANES];
    for (p, k) in patch.chunks_exact(LANES).zip(kernel.chunks_exact(LANES)) {
        for l in 0..LANES {
            lanes[l] = k[l].mul_add(p[l], lanes[l]);
        }
    }
    (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
}

/// `patches` holds `n` rows of `pixels` floats; each kernel holds `hidden` rows of `pixels`.
/// The result is the sum of the two kernels' products per output, `n * hidden` floats.
pub fn embed(
    pool: &Pool,
    patches: &[f32],
    pixels: usize,
    kernels: &(Vec<f32>, Vec<f32>),
    hidden: usize,
) -> Vec<f32> {
    let mut out = vec![0f32; patches.len() / pixels * hidden];
    pool.for_each_chunk_mut(&mut out, hidden, &|row, dst| {
        let patch = &patches[row * pixels..][..pixels];
        for (o, d) in dst.iter_mut().enumerate() {
            *d = dot(patch, &kernels.0[o * pixels..][..pixels])
                + dot(patch, &kernels.1[o * pixels..][..pixels]);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products_accumulate_in_four_fused_lanes() {
        let patch: Vec<f32> = (0..8).map(|i| 1.0 + i as f32 * 0.1).collect();
        let kernel: Vec<f32> = (0..8).map(|i| 0.3 - i as f32 * 0.07).collect();
        let mut lanes = [0f32; 4];
        for (i, (p, k)) in patch.iter().zip(&kernel).enumerate() {
            lanes[i % 4] = k.mul_add(*p, lanes[i % 4]);
        }
        assert_eq!(
            dot(&patch, &kernel),
            (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
        );
    }

    #[test]
    fn embedding_sums_both_kernels() {
        let pool = Pool::new(1);
        let kernel = vec![0.5f32; 16];
        let out = embed(&pool, &[1.0; 16], 16, &(kernel.clone(), kernel), 1);
        assert_eq!(out, [16.0]);
    }
}
