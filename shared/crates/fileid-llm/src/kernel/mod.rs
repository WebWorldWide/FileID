// SPDX-License-Identifier: Apache-2.0
//! Quantised matrix-vector and matrix-matrix kernels.

pub mod bf16;
mod dot_f16_f32;
pub mod dot_scalar;
mod f16_gemm;
mod gemm_f32;
mod packed;
mod pool;
mod qmatrix;
mod tiny_q8;

#[cfg(target_arch = "aarch64")]
pub mod fp16_neon;
#[cfg(target_arch = "aarch64")]
mod gemm_neon;
#[cfg(target_arch = "x86_64")]
mod gemm_x86;
#[cfg(target_arch = "aarch64")]
mod half_neon;
#[cfg(target_arch = "x86_64")]
mod half_x86;

pub use dot_f16_f32::dot_f16_f32;
pub use f16_gemm::F16Matrix;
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
    /// AVX2 with FMA and F16C: `maddubs` integer dots.
    #[cfg(target_arch = "x86_64")]
    Avx2,
    /// AVX2 plus the 256-bit AVX-512 VNNI `dpbusd`.
    #[cfg(target_arch = "x86_64")]
    Avx512Vnni,
    /// AVX2 plus the VEX-encoded AVX-VNNI `dpbusd` (CPUs without AVX-512).
    #[cfg(target_arch = "x86_64")]
    AvxVnni,
}

impl Isa {
    pub fn detect() -> Self {
        #[cfg(target_arch = "aarch64")]
        if std::arch::is_aarch64_feature_detected!("dotprod") {
            return Self::Neon;
        }
        #[cfg(target_arch = "x86_64")]
        if let Some(isa) = Self::detect_x86() {
            return isa;
        }
        Self::Scalar
    }

    #[cfg(target_arch = "x86_64")]
    fn detect_x86() -> Option<Self> {
        use std::arch::is_x86_feature_detected as has;
        if !(has!("avx2") && has!("fma") && has!("f16c") && has!("sse4.1")) {
            return None;
        }
        Some(if has!("avx512vnni") && has!("avx512vl") {
            Self::Avx512Vnni
        } else if has!("avxvnni") {
            Self::AvxVnni
        } else {
            Self::Avx2
        })
    }

    /// Every instruction set this CPU can run, scalar first.
    #[cfg(test)]
    pub fn available() -> Vec<Self> {
        let mut all = vec![Self::Scalar];
        #[cfg(target_arch = "aarch64")]
        if Self::detect() == Self::Neon {
            all.push(Self::Neon);
        }
        #[cfg(target_arch = "x86_64")]
        {
            use std::arch::is_x86_feature_detected as has;
            if Self::detect_x86().is_some() {
                all.push(Self::Avx2);
                if has!("avxvnni") {
                    all.push(Self::AvxVnni);
                }
                if has!("avx512vnni") && has!("avx512vl") {
                    all.push(Self::Avx512Vnni);
                }
            }
        }
        all
    }
}

/// Dot product of an f32 vector with a vector of f16 bit patterns (the KV cache format).
pub fn dot_f32_f16(isa: Isa, a: &[f32], b: &[u16]) -> f32 {
    match isa {
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => half_neon::dot_f32_f16(a, b),
        #[cfg(target_arch = "x86_64")]
        Isa::Avx2 | Isa::Avx512Vnni | Isa::AvxVnni => half_x86::dot_f32_f16(a, b),
        _ => dot_scalar::dot_f32_f16(a, b),
    }
}

/// `dst[i] += weight * f16(values[i])`.
pub fn axpy_f16(isa: Isa, weight: f32, values: &[u16], dst: &mut [f32]) {
    match isa {
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => half_neon::axpy_f16(weight, values, dst),
        #[cfg(target_arch = "x86_64")]
        Isa::Avx2 | Isa::Avx512Vnni | Isa::AvxVnni => half_x86::axpy_f16(weight, values, dst),
        _ => dot_scalar::axpy_f16(weight, values, dst),
    }
}

#[cfg(test)]
mod tests;
