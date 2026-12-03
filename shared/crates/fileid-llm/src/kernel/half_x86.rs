// SPDX-License-Identifier: Apache-2.0
//! x86-64 versions of the f16 cache reads used by attention. Results equal the scalar versions
//! in [`super::dot_scalar`] bit for bit: separate multiply and add, the same eight accumulator
//! lanes. Callers reach them only through an [`super::Isa`] that implies `avx` and `f16c`.

use std::arch::x86_64::{
    _mm_loadu_si128, _mm256_add_ps, _mm256_cvtph_ps, _mm256_loadu_ps, _mm256_mul_ps,
    _mm256_set1_ps, _mm256_setzero_ps, _mm256_storeu_ps,
};

use crate::quant::f16::f16_to_f32;

pub fn dot_f32_f16(a: &[f32], b: &[u16]) -> f32 {
    let len = a.len().min(b.len());
    // SAFETY: only reachable with `avx` and `f16c` detected; the loop reads indices below `len`.
    unsafe { dot_impl(a.as_ptr(), b.as_ptr(), len) }
}

#[target_feature(enable = "avx,f16c")]
unsafe fn dot_impl(a: *const f32, b: *const u16, len: usize) -> f32 {
    let mut acc = _mm256_setzero_ps();
    let whole = len / 8 * 8;
    let mut i = 0;
    while i < whole {
        // SAFETY: `i + 8 <= whole <= len`.
        unsafe {
            let y = _mm256_cvtph_ps(_mm_loadu_si128(b.add(i).cast()));
            acc = _mm256_add_ps(acc, _mm256_mul_ps(_mm256_loadu_ps(a.add(i)), y));
        }
        i += 8;
    }
    let mut lanes = [0f32; 8];
    // SAFETY: the store writes eight lanes.
    unsafe { _mm256_storeu_ps(lanes.as_mut_ptr(), acc) };
    let mut tail = -0.0f32;
    for j in whole..len {
        // SAFETY: `j < len`.
        tail += unsafe { *a.add(j) * f16_to_f32(*b.add(j)) };
    }
    lanes.iter().sum::<f32>() + tail
}

/// `dst[i] += weight * f16(values[i])`.
pub fn axpy_f16(weight: f32, values: &[u16], dst: &mut [f32]) {
    let len = values.len().min(dst.len());
    // SAFETY: only reachable with `avx` and `f16c` detected; the loop touches indices below `len`.
    unsafe { axpy_impl(weight, values.as_ptr(), dst.as_mut_ptr(), len) }
}

#[target_feature(enable = "avx,f16c")]
unsafe fn axpy_impl(weight: f32, values: *const u16, dst: *mut f32, len: usize) {
    let w = _mm256_set1_ps(weight);
    let whole = len / 8 * 8;
    let mut i = 0;
    while i < whole {
        // SAFETY: `i + 8 <= whole <= len`.
        unsafe {
            let v = _mm256_cvtph_ps(_mm_loadu_si128(values.add(i).cast()));
            let d = _mm256_add_ps(_mm256_loadu_ps(dst.add(i)), _mm256_mul_ps(v, w));
            _mm256_storeu_ps(dst.add(i), d);
        }
        i += 8;
    }
    for j in whole..len {
        // SAFETY: `j < len`.
        unsafe { *dst.add(j) += weight * f16_to_f32(*values.add(j)) };
    }
}
