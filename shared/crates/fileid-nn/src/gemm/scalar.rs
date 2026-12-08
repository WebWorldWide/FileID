//! Portable 4×8 microkernel over fixed arrays, which compilers map to whatever vectors the target
//! has.

pub const MR: usize = 4;
pub const NR: usize = 8;

/// # Safety
/// `a` holds `k·4` and `b` `k·8` readable floats; `c` addresses a 4×8 tile with rows `ldc` apart.
pub unsafe fn kernel(k: usize, a: *const f32, b: *const f32, c: *mut f32, ldc: usize, first: bool) {
    // SAFETY: the caller guarantees both panels hold `k` steps.
    let (a, b) = unsafe {
        (
            std::slice::from_raw_parts(a, k * MR),
            std::slice::from_raw_parts(b, k * NR),
        )
    };
    let mut acc = [[0f32; NR]; MR];
    for (ap, bp) in a.as_chunks::<MR>().0.iter().zip(b.as_chunks::<NR>().0) {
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
