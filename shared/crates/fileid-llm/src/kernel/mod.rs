// SPDX-License-Identifier: Apache-2.0
//! Quantised matrix-vector and matrix-matrix kernels.

pub mod dot_scalar;
mod packed;
mod pool;
mod qmatrix;
mod tiny_q8;

#[cfg(target_arch = "aarch64")]
pub mod fp16_neon;
#[cfg(target_arch = "aarch64")]
mod gemm_neon;
#[cfg(target_arch = "aarch64")]
mod half_neon;

pub use pool::Pool;
pub use qmatrix::QMatrix;

use crate::quant::activation::QuantizedActivation;

/// One input vector in both forms: raw f32 for float weights, int8 groups for quantised ones.
#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub x: &'a [f32],
    pub q: &'a QuantizedActivation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isa {
    Scalar,
    #[cfg(target_arch = "aarch64")]
    Neon,
}

impl Isa {
    pub fn detect() -> Self {
        #[cfg(target_arch = "aarch64")]
        if std::arch::is_aarch64_feature_detected!("dotprod") {
            return Self::Neon;
        }
        Self::Scalar
    }
}

/// Dot product of an f32 vector with a vector of f16 bit patterns (the KV cache format).
pub fn dot_f32_f16(isa: Isa, a: &[f32], b: &[u16]) -> f32 {
    match isa {
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => half_neon::dot_f32_f16(a, b),
        _ => dot_scalar::dot_f32_f16(a, b),
    }
}

/// `dst[i] += weight * f16(values[i])`.
pub fn axpy_f16(isa: Isa, weight: f32, values: &[u16], dst: &mut [f32]) {
    match isa {
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => half_neon::axpy_f16(weight, values, dst),
        _ => dot_scalar::axpy_f16(weight, values, dst),
    }
}

#[cfg(test)]
mod tests;
