//! Portable 4×8 microkernel over fixed arrays, which compilers map to whatever vectors the target
//! has.

pub const MR: usize = 4;
pub const NR: usize = 8;

/// # Safety
/// `a` holds `k·4` readable floats and `b` `k` rows of 8, `ldb` apart; `c` addresses a 4×8 tile
/// with rows `ldc` apart.
pub unsafe fn kernel(k: usize, a: *const f32, b: *const f32, ldb: usize, c: *mut f32, ldc: usize, first: bool) {
    // SAFETY: the caller guarantees `k` steps of `a`.
    let a = unsafe { std::slice::from_raw_parts(a, k * MR) };
    let mut acc = [[0f32; NR]; MR];
    for (p, ap) in a.as_chunks::<MR>().0.iter().enumerate() {
        // SAFETY: row `p < k` of `b` holds `NR` readable floats.
        let bp = unsafe { &*b.add(p * ldb).cast::<[f32; NR]>() };
        for r in 0..MR {
            for q in 0..NR {
                acc[r][q] += ap[r] * bp[q];
            }
        }
    }
    for (r, row) in acc.iter().enumerate() {
        for (q, v) in row.iter().enumerate() {
            // SAFETY: row `r < 4`, column `q < 8` of the caller's tile.
            unsafe {
                let dst = c.add(r * ldc + q);
                *dst = if first { *v } else { *dst + *v };
            }
        }
    }
}
