//! AArch64 8×12 microkernel: 24 accumulator registers, two A vectors and three B vectors per step.

use std::arch::aarch64::{float32x4_t, vaddq_f32, vdupq_n_f32, vfmaq_laneq_f32, vld1q_f32, vst1q_f32};

pub const MR: usize = 8;
pub const NR: usize = 12;

/// # Safety
/// `a` holds `k·8` readable floats and `b` `k` rows of 12, `ldb` apart; `c` addresses an 8×12 tile
/// with rows `ldc` apart.
#[target_feature(enable = "neon")]
pub unsafe fn kernel(k: usize, a: *const f32, b: *const f32, ldb: usize, c: *mut f32, ldc: usize, first: bool) {
    let mut acc = [[vdupq_n_f32(0.0); 3]; 8];
    macro_rules! row {
        ($acc:ident, $b0:ident, $b1:ident, $b2:ident, $a:ident, $lane:literal) => {
            $acc[0] = vfmaq_laneq_f32::<$lane>($acc[0], $b0, $a);
            $acc[1] = vfmaq_laneq_f32::<$lane>($acc[1], $b1, $a);
            $acc[2] = vfmaq_laneq_f32::<$lane>($acc[2], $b2, $a);
        };
    }
    let [mut c0, mut c1, mut c2, mut c3, mut c4, mut c5, mut c6, mut c7] = acc;
    for p in 0..k {
        // SAFETY: step `p < k` reads floats `p·8..p·8+8` of `a` and `p·ldb..p·ldb+12` of `b`.
        let (a0, a1, b0, b1, b2): (float32x4_t, float32x4_t, float32x4_t, float32x4_t, float32x4_t) = unsafe {
            (
                vld1q_f32(a.add(p * 8)),
                vld1q_f32(a.add(p * 8 + 4)),
                vld1q_f32(b.add(p * ldb)),
                vld1q_f32(b.add(p * ldb + 4)),
                vld1q_f32(b.add(p * ldb + 8)),
            )
        };
        row!(c0, b0, b1, b2, a0, 0);
        row!(c1, b0, b1, b2, a0, 1);
        row!(c2, b0, b1, b2, a0, 2);
        row!(c3, b0, b1, b2, a0, 3);
        row!(c4, b0, b1, b2, a1, 0);
        row!(c5, b0, b1, b2, a1, 1);
        row!(c6, b0, b1, b2, a1, 2);
        row!(c7, b0, b1, b2, a1, 3);
    }
    acc = [c0, c1, c2, c3, c4, c5, c6, c7];
    for (r, row) in acc.iter().enumerate() {
        for (q, v) in row.iter().enumerate() {
            // SAFETY: row `r < 8`, columns `4q..4q+4 < 12` of the caller's tile.
            unsafe {
                let dst = c.add(r * ldc + q * 4);
                let v = if first { *v } else { vaddq_f32(*v, vld1q_f32(dst)) };
                vst1q_f32(dst, v);
            }
        }
    }
}
