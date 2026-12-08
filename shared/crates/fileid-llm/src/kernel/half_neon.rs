// SPDX-License-Identifier: Apache-2.0
//! AArch64 versions of the f16 cache reads used by attention. Results equal the scalar versions
//! in [`super::dot_scalar`] and [`super::axpy_f16_scalar`] bit for bit: separate multiply and add,
//! the same eight accumulator lanes.

use std::arch::aarch64::{
    float32x4_t, uint16x4_t, vaddq_f32, vdupq_n_f32, vget_high_u16, vget_low_u16, vld1_u16,
    vld1q_f32, vld1q_u16, vmulq_f32, vmulq_n_f32, vst1q_f32,
};

#[target_feature(enable = "neon")]
fn widen(h: uint16x4_t) -> float32x4_t {
    let out: float32x4_t;
    // SAFETY: `fcvtl` reads one 64-bit vector register and writes one; no memory is touched.
    unsafe {
        std::arch::asm!(
            "fcvtl {o:v}.4s, {i:v}.4h",
            i = in(vreg) h,
            o = lateout(vreg) out,
            options(pure, nomem, nostack)
        );
    }
    out
}

pub fn dot_f32_f16(a: &[f32], b: &[u16]) -> f32 {
    let len = a.len().min(b.len());
    // SAFETY: `neon` is baseline on aarch64; the loop reads only indices below `len`.
    unsafe { dot_impl(a.as_ptr(), b.as_ptr(), len) }
}

#[target_feature(enable = "neon")]
unsafe fn dot_impl(a: *const f32, b: *const u16, len: usize) -> f32 {
    let mut lo = vdupq_n_f32(0.0);
    let mut hi = vdupq_n_f32(0.0);
    let whole = len / 8 * 8;
    let mut i = 0;
    while i < whole {
        // SAFETY: `i + 8 <= whole <= len`.
        unsafe {
            let y = vld1q_u16(b.add(i));
            lo = vaddq_f32(lo, vmulq_f32(vld1q_f32(a.add(i)), widen(vget_low_u16(y))));
            hi = vaddq_f32(
                hi,
                vmulq_f32(vld1q_f32(a.add(i + 4)), widen(vget_high_u16(y))),
            );
        }
        i += 8;
    }
    let mut lanes = [0f32; 8];
    // SAFETY: each store writes four of the eight lanes.
    unsafe {
        vst1q_f32(lanes.as_mut_ptr(), lo);
        vst1q_f32(lanes.as_mut_ptr().add(4), hi);
    }
    let mut tail = -0.0f32;
    for j in whole..len {
        // SAFETY: `j < len`.
        tail += unsafe { *a.add(j) * crate::quant::f16::f16_to_f32(*b.add(j)) };
    }
    lanes.iter().sum::<f32>() + tail
}

/// `dst[i] += weight * f16(values[i])`.
pub fn axpy_f16(weight: f32, values: &[u16], dst: &mut [f32]) {
    let len = values.len().min(dst.len());
    // SAFETY: `neon` is baseline on aarch64; the loop reads and writes only indices below `len`.
    unsafe { axpy_impl(weight, values.as_ptr(), dst.as_mut_ptr(), len) }
}

#[target_feature(enable = "neon")]
unsafe fn axpy_impl(weight: f32, values: *const u16, dst: *mut f32, len: usize) {
    let whole = len / 4 * 4;
    let mut i = 0;
    while i < whole {
        // SAFETY: `i + 4 <= whole <= len`.
        unsafe {
            let v = widen(vld1_u16(values.add(i)));
            let d = vaddq_f32(vld1q_f32(dst.add(i)), vmulq_n_f32(v, weight));
            vst1q_f32(dst.add(i), d);
        }
        i += 4;
    }
    for j in whole..len {
        // SAFETY: `j < len`.
        unsafe { *dst.add(j) += weight * crate::quant::f16::f16_to_f32(*values.add(j)) };
    }
}
