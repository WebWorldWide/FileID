// SPDX-License-Identifier: Apache-2.0
//! Native half-precision vector arithmetic (`fmla`, `fadd` on eight lanes) for the
//! half-precision matrix kernel. Each operation rounds once, to half precision, exactly like the
//! portable versions in [`crate::quant::f16`]. Callers check [`available`] first.

use std::arch::aarch64::{uint16x8_t, vdupq_n_u16, vld1q_u16};

pub fn available() -> bool {
    std::arch::is_aarch64_feature_detected!("fp16")
}

#[target_feature(enable = "neon")]
pub(super) fn fma(acc: uint16x8_t, a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    let mut acc = acc;
    // SAFETY: a register-only instruction; callers reach it only after `available()`.
    unsafe {
        std::arch::asm!(
            ".arch_extension fp16",
            "fmla {acc:v}.8h, {a:v}.8h, {b:v}.8h",
            acc = inout(vreg) acc,
            a = in(vreg) a,
            b = in(vreg) b,
            options(pure, nomem, nostack)
        );
    }
    acc
}

#[target_feature(enable = "neon")]
pub(super) fn add(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    let out: uint16x8_t;
    // SAFETY: as for `fma`.
    unsafe {
        std::arch::asm!(
            ".arch_extension fp16",
            "fadd {o:v}.8h, {a:v}.8h, {b:v}.8h",
            o = lateout(vreg) out,
            a = in(vreg) a,
            b = in(vreg) b,
            options(pure, nomem, nostack)
        );
    }
    out
}

/// Widens eight half-precision lanes to two single-precision vectors, exactly.
#[target_feature(enable = "neon")]
pub(super) fn widen(h: uint16x8_t) -> [[f32; 4]; 2] {
    let (lo, hi): (
        std::arch::aarch64::float32x4_t,
        std::arch::aarch64::float32x4_t,
    );
    // SAFETY: as for `fma`.
    unsafe {
        std::arch::asm!(
            "fcvtl {lo:v}.4s, {h:v}.4h",
            "fcvtl2 {hi:v}.4s, {h:v}.8h",
            h = in(vreg) h,
            lo = out(vreg) lo,
            hi = lateout(vreg) hi,
            options(pure, nomem, nostack)
        );
    }
    // SAFETY: both vectors are four f32 lanes.
    unsafe {
        [
            std::mem::transmute::<std::arch::aarch64::float32x4_t, [f32; 4]>(lo),
            std::mem::transmute::<std::arch::aarch64::float32x4_t, [f32; 4]>(hi),
        ]
    }
}

/// Dot product of two half-precision vectors whose length is a multiple of 32: four accumulators
/// of eight half-precision lanes, folded in half precision, then widened and summed in single.
pub fn dot(key: &[u16], query: &[u16]) -> f32 {
    assert!(key.len() == query.len() && key.len().is_multiple_of(32));
    // SAFETY: the loads stay inside both slices; `available()` was checked by the caller.
    unsafe { dot_impl(key.as_ptr(), query.as_ptr(), key.len()) }
}

#[target_feature(enable = "neon")]
unsafe fn dot_impl(key: *const u16, query: *const u16, len: usize) -> f32 {
    let zero = vdupq_n_u16(0);
    let (mut s0, mut s1, mut s2, mut s3) = (zero, zero, zero, zero);
    let mut at = 0;
    while at < len {
        // SAFETY: `at + 32 <= len`.
        unsafe {
            s0 = fma(s0, vld1q_u16(key.add(at)), vld1q_u16(query.add(at)));
            s1 = fma(s1, vld1q_u16(key.add(at + 8)), vld1q_u16(query.add(at + 8)));
            s2 = fma(
                s2,
                vld1q_u16(key.add(at + 16)),
                vld1q_u16(query.add(at + 16)),
            );
            s3 = fma(
                s3,
                vld1q_u16(key.add(at + 24)),
                vld1q_u16(query.add(at + 24)),
            );
        }
        at += 32;
    }
    let folded = add(add(s0, s2), add(s1, s3));
    let [lo, hi] = widen(folded);
    let f = [lo[0] + hi[0], lo[1] + hi[1], lo[2] + hi[2], lo[3] + hi[3]];
    (f[0] + f[1]) + (f[2] + f[3])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::f16::{f16_add, f16_fma, f16_to_f32, f32_to_f16};
    use crate::rng::Rng;

    fn halves(rng: &mut Rng, len: usize, spread: f32) -> Vec<u16> {
        (0..len)
            .map(|_| f32_to_f16(rng.next_normal() * spread))
            .collect()
    }

    fn soft_dot(key: &[u16], query: &[u16]) -> f32 {
        let mut sums = [[0u16; 8]; 4];
        for start in (0..key.len()).step_by(32) {
            for (j, sum) in sums.iter_mut().enumerate() {
                for (lane, acc) in sum.iter_mut().enumerate() {
                    let at = start + j * 8 + lane;
                    *acc = f16_fma(key[at], query[at], *acc);
                }
            }
        }
        let [first, second, third, fourth] = &mut sums;
        for lane in 0..8 {
            first[lane] = f16_add(first[lane], third[lane]);
            second[lane] = f16_add(second[lane], fourth[lane]);
            first[lane] = f16_add(first[lane], second[lane]);
        }
        let wide: Vec<f32> = sums[0].iter().map(|h| f16_to_f32(*h)).collect();
        let folded: Vec<f32> = (0..4).map(|i| wide[i] + wide[i + 4]).collect();
        (folded[0] + folded[1]) + (folded[2] + folded[3])
    }

    #[test]
    fn native_half_arithmetic_equals_the_portable_emulation_bit_for_bit() {
        if !available() {
            return;
        }
        let mut rng = Rng::new(21);
        for round in 0..400 {
            let spread = [0.01, 1.0, 30.0, 400.0][round % 4];
            let (key, query) = (halves(&mut rng, 128, spread), halves(&mut rng, 128, spread));
            assert_eq!(
                dot(&key, &query).to_bits(),
                soft_dot(&key, &query).to_bits()
            );
        }
    }

    #[test]
    fn every_supported_length_equals_the_portable_emulation() {
        if !available() {
            return;
        }
        let mut rng = Rng::new(22);
        for len in [32usize, 64, 96, 160] {
            let (key, query) = (halves(&mut rng, len, 2.0), halves(&mut rng, len, 2.0));
            assert_eq!(
                dot(&key, &query).to_bits(),
                soft_dot(&key, &query).to_bits()
            );
        }
    }
}
