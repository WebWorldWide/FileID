// SPDX-License-Identifier: Apache-2.0
//! The patch embedding evaluated like llama.cpp's convolution. Its im2col step writes the pixels
//! in half precision unless the kernel is BF16. Half-precision kernels then go through its
//! half-precision matrix kernel when a patch is a whole number of eight-lane steps; otherwise,
//! and for single-precision kernels, the kernel is read in single precision and meets the
//! rounded pixels in [`crate::kernel::dot_f16_f32`]. BF16 kernels see unrounded pixels: fused
//! multiply-adds in four lanes, the lanes added at the end. Either way each temporal kernel is
//! evaluated separately and the two results are added last.

use crate::error::{LlmError, Result};
use crate::kernel::{F16Matrix, Pool, dot_f16_f32};
use crate::quant::f16::{f16_to_f32, f32_to_f16};

const LANES: usize = 4;
/// The half-precision matrix kernel steps through a patch eight values at a time and declines
/// patches of other widths.
const HALF_STEP: usize = 8;

pub enum Kernels {
    Single(Vec<f32>, Vec<f32>),
    HalfPixels(Vec<f32>, Option<Vec<f32>>),
    Half(F16Matrix, Option<F16Matrix>),
}

/// How llama.cpp's convolution reads a patch kernel of a given file type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelForm {
    Single,
    HalfPixels,
    Half,
}

impl Kernels {
    /// `first` and `second` hold `hidden` rows of pixels; a missing second kernel adds nothing.
    pub fn new(
        first: Vec<f32>,
        second: Option<Vec<f32>>,
        hidden: usize,
        form: KernelForm,
    ) -> Result<Self> {
        let pixels = first.len() / hidden.max(1);
        let form = match form {
            KernelForm::Half if !pixels.is_multiple_of(HALF_STEP) => KernelForm::HalfPixels,
            other => other,
        };
        match form {
            KernelForm::Single => {
                let second = second.unwrap_or_else(|| vec![0f32; first.len()]);
                return Ok(Self::Single(first, second));
            }
            KernelForm::HalfPixels => return Ok(Self::HalfPixels(first, second)),
            KernelForm::Half => {}
        }
        let matrix = |values: &[f32]| {
            F16Matrix::from_f32(hidden, pixels, values)
                .ok_or_else(|| LlmError::Shape("patch kernel shape".into()))
        };
        Ok(Self::Half(
            matrix(&first)?,
            second.as_deref().map(matrix).transpose()?,
        ))
    }
}

fn dot(patch: &[f32], kernel: &[f32]) -> f32 {
    let mut lanes = [0f32; LANES];
    for (p, k) in patch.chunks_exact(LANES).zip(kernel.chunks_exact(LANES)) {
        for l in 0..LANES {
            lanes[l] = k[l].mul_add(p[l], lanes[l]);
        }
    }
    (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
}

/// `patches` holds `n` rows of `pixels` floats. The result is the sum of the two kernels'
/// products per output, `n * hidden` floats.
pub fn embed(
    pool: &Pool,
    patches: &[f32],
    pixels: usize,
    kernels: &Kernels,
    hidden: usize,
) -> Vec<f32> {
    match kernels {
        Kernels::Half(first, second) => {
            let mut out = first.matmul(pool, patches);
            if let Some(second) = second {
                let other = second.matmul(pool, patches);
                out.iter_mut().zip(&other).for_each(|(a, b)| *a += b);
            }
            out
        }
        Kernels::HalfPixels(first, second) => {
            let rounded: Vec<f32> = patches.iter().map(|v| f16_to_f32(f32_to_f16(*v))).collect();
            let mut out = vec![0f32; patches.len() / pixels * hidden];
            pool.for_each_chunk_mut(&mut out, hidden, &|row, dst| {
                let patch = &rounded[row * pixels..][..pixels];
                for (o, d) in dst.iter_mut().enumerate() {
                    let kernel = |k: &[f32]| dot_f16_f32(patch, &k[o * pixels..][..pixels]);
                    *d = kernel(first) + second.as_deref().map_or(0.0, kernel);
                }
            });
            out
        }
        Kernels::Single(first, second) => {
            let mut out = vec![0f32; patches.len() / pixels * hidden];
            pool.for_each_chunk_mut(&mut out, hidden, &|row, dst| {
                let patch = &patches[row * pixels..][..pixels];
                for (o, d) in dst.iter_mut().enumerate() {
                    *d = dot(patch, &first[o * pixels..][..pixels])
                        + dot(patch, &second[o * pixels..][..pixels]);
                }
            });
            out
        }
    }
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
        for form in [KernelForm::Single, KernelForm::HalfPixels, KernelForm::Half] {
            let kernels = Kernels::new(kernel.clone(), Some(kernel.clone()), 1, form).unwrap();
            assert_eq!(embed(&pool, &[1.0; 16], 16, &kernels, 1), [16.0]);
        }
    }

    #[test]
    fn a_half_kernel_of_a_width_the_matrix_kernel_declines_is_read_in_single_precision() {
        let pool = Pool::new(1);
        let pixels = 588;
        let patch: Vec<f32> = (0..pixels).map(|i| 0.1 + i as f32 * 1.0e-4).collect();
        let kernel: Vec<f32> = (0..pixels)
            .map(|i| f16_to_f32(f32_to_f16(0.3 - i as f32 * 3.0e-5)))
            .collect();
        let half = Kernels::new(kernel.clone(), None, 1, KernelForm::Half).unwrap();
        assert!(matches!(half, Kernels::HalfPixels(..)));
        let rounded: Vec<f32> = patch.iter().map(|x| f16_to_f32(f32_to_f16(*x))).collect();
        assert_eq!(
            embed(&pool, &patch, pixels, &half, 1)[0],
            dot_f16_f32(&rounded, &kernel)
        );
        let whole = Kernels::new(vec![0.5; 768], None, 1, KernelForm::Half).unwrap();
        assert!(matches!(whole, Kernels::Half(..)));
    }

    #[test]
    fn half_precision_embedding_reads_pixels_and_weights_rounded_to_half() {
        let pool = Pool::new(1);
        let pixels = 16;
        let patch: Vec<f32> = (0..pixels).map(|i| 0.1 + i as f32 * 1.0e-4).collect();
        let kernel: Vec<f32> = (0..pixels).map(|i| 0.3 - i as f32 * 3.0e-5).collect();
        let rounded =
            |v: &[f32]| -> Vec<f32> { v.iter().map(|x| f16_to_f32(f32_to_f16(*x))).collect() };
        let single = Kernels::new(kernel.clone(), None, 1, KernelForm::Single).unwrap();
        let unrounded = embed(&pool, &patch, pixels, &single, 1)[0];
        let exact: f64 = patch
            .iter()
            .zip(&kernel)
            .map(|(p, k)| f64::from(*p) * f64::from(*k))
            .sum();
        for form in [KernelForm::HalfPixels, KernelForm::Half] {
            let half = Kernels::new(kernel.clone(), None, 1, form).unwrap();
            let from_half = embed(&pool, &patch, pixels, &half, 1)[0];
            let rounded_input = embed(&pool, &rounded(&patch), pixels, &half, 1)[0];
            assert_eq!(from_half, rounded_input, "{form:?}");
            assert_ne!(from_half, unrounded, "{form:?}");
            assert!((f64::from(from_half) - exact).abs() < 1e-2, "{form:?}");
        }
        let half_pixels = Kernels::new(kernel.clone(), None, 1, KernelForm::HalfPixels).unwrap();
        assert_eq!(
            embed(&pool, &patch, pixels, &half_pixels, 1)[0],
            dot_f16_f32(&rounded(&patch), &kernel)
        );
    }
}
