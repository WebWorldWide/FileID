//! Apple silicon's matrix coprocessor (AMX). Its instructions are undocumented; the encodings and
//! operand layouts follow the public reverse-engineering notes and tract-linalg's MIT/Apache-2.0
//! `apple_amx_mmm_f32_32x32` kernel. Every macOS aarch64 machine has the unit.
//!
//! One instruction word is `0x201000 | op << 5 | gpr`, with its operand in general register `gpr`,
//! so the operands below are pinned to fixed registers. The kernel keeps a 32×32 tile of C in the
//! Z registers as four interleaved 16×16 quarters: row `i`, column `j` of the tile lives in Z row
//! `(i % 16)·4 + (i / 16)·2 + j / 16`.

pub const MR: usize = 32;
pub const NR: usize = 32;

const PAIR: u64 = 1 << 62;
const Z_ROW: u64 = 1 << 20;
const X_HALF: u64 = 64 << 10;
const Y_HALF: u64 = 64;
const SKIP_ALL: u64 = (1 << 27) | (1 << 28) | (1 << 29);

#[repr(C, align(128))]
struct Tile([f32; MR * NR]);

/// `C[32×32] (=|+=) A_panel · B_panel` over depth `k`.
///
/// # Safety
/// `a` and `b` are 128-byte aligned and hold `32·k` readable floats each; `c` addresses a 32×32
/// tile with rows `ldc` apart.
pub unsafe fn kernel(k: usize, a: *const f32, b: *const f32, c: *mut f32, ldc: usize, first: bool) {
    let mut tile = Tile([0.0; MR * NR]);
    let top = tile.0.as_mut_ptr() as u64 | PAIR;
    let bottom = (tile.0.as_mut_ptr() as u64 + (16 * NR * 4) as u64) | PAIR | (2 << 56);
    // SAFETY: the loads read `k` 128-byte steps of the aligned panels the caller vouches for; the
    // stores write the 32 rows of `tile`; the unit is enabled and disabled within the block.
    unsafe {
        core::arch::asm!(
            "nop", "nop", "nop", ".word 0x201220",
            ".word 0x201187",
            "add x7, x7, x12",
            ".word 0x201187",
            "add x7, x7, x12",
            ".word 0x201187",
            "add x7, x7, x12",
            ".word 0x201187",
            "cbz x2, 3f",
            "2:",
            ".word 0x201000",
            ".word 0x201021",
            "add x0, x0, #128",
            "add x1, x1, #128",
            ".word 0x201183",
            ".word 0x201184",
            ".word 0x201185",
            ".word 0x201186",
            "subs x2, x2, #1",
            "b.ne 2b",
            "3:",
            "mov x13, #16",
            "4:",
            ".word 0x2010a9",
            ".word 0x2010aa",
            "add x9, x9, x11",
            "add x10, x10, x11",
            "subs x13, x13, #1",
            "b.ne 4b",
            "nop", "nop", "nop", ".word 0x201221",
            inout("x0") b as u64 | PAIR => _,
            inout("x1") a as u64 | PAIR => _,
            inout("x2") k => _,
            in("x3") 0u64,
            in("x4") Z_ROW | X_HALF,
            in("x5") (2 * Z_ROW) | Y_HALF,
            in("x6") (3 * Z_ROW) | X_HALF | Y_HALF,
            inout("x7") SKIP_ALL => _,
            inout("x9") top => _,
            inout("x10") bottom => _,
            in("x11") (4u64 << 56) + (NR * 4) as u64,
            in("x12") Z_ROW,
            out("x13") _,
            options(nostack),
        );
    }
    for (r, row) in tile.0.as_chunks::<NR>().0.iter().enumerate() {
        // SAFETY: row `r < 32` of the caller's tile.
        let dst = unsafe { std::slice::from_raw_parts_mut(c.add(r * ldc), NR) };
        if first {
            dst.copy_from_slice(row);
        } else {
            dst.iter_mut().zip(row).for_each(|(d, s)| *d += s);
        }
    }
}
