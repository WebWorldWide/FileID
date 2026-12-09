//! x86-64 AVX2+FMA 6×16 microkernel: 12 accumulator registers, two B vectors and six broadcast A
//! values per step.

use std::arch::x86_64::{
    __m256, _mm256_add_ps, _mm256_broadcast_ss, _mm256_fmadd_ps, _mm256_loadu_ps, _mm256_setzero_ps, _mm256_storeu_ps,
};

pub const MR: usize = 6;
pub const NR: usize = 16;

/// # Safety
/// The CPU supports AVX2 and FMA; `a` holds `k·6` readable floats and `b` `k` rows of 16, `ldb`
/// apart; `c` addresses a 6×16 tile with rows `ldc` apart.
#[target_feature(enable = "avx2,fma")]
pub unsafe fn kernel(k: usize, a: *const f32, b: *const f32, ldb: usize, c: *mut f32, ldc: usize, first: bool) {
    let mut acc: [[__m256; 2]; 6] = [[_mm256_setzero_ps(); 2]; 6];
    for p in 0..k {
        // SAFETY: step `p < k` reads floats `p·ldb..p·ldb+16` of `b` and `p·6..p·6+6` of `a`.
        unsafe {
            let b0 = _mm256_loadu_ps(b.add(p * ldb));
            let b1 = _mm256_loadu_ps(b.add(p * ldb + 8));
            let ap = a.add(p * 6);
            macro_rules! row {
                ($r:literal) => {
                    let x = _mm256_broadcast_ss(&*ap.add($r));
                    acc[$r][0] = _mm256_fmadd_ps(x, b0, acc[$r][0]);
                    acc[$r][1] = _mm256_fmadd_ps(x, b1, acc[$r][1]);
                };
            }
            row!(0);
            row!(1);
            row!(2);
            row!(3);
            row!(4);
            row!(5);
        }
    }
    for (r, row) in acc.iter().enumerate() {
        for (q, v) in row.iter().enumerate() {
            // SAFETY: row `r < 6`, columns `8q..8q+8 < 16` of the caller's tile.
            unsafe {
                let dst = c.add(r * ldc + q * 8);
                let v = if first {
                    *v
                } else {
                    _mm256_add_ps(*v, _mm256_loadu_ps(dst))
                };
                _mm256_storeu_ps(dst, v);
            }
        }
    }
}
