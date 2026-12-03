// SPDX-License-Identifier: Apache-2.0
//! AArch64 `sdot` kernels over [`super::packed::Packed`] groups. A tile multiplies four weight
//! rows by `T` activations, so every loaded weight block is used `T` times, and a result vector
//! holds one activation's products with the four rows. Every entry point
//! requires the `dotprod` CPU feature; callers reach them only through [`super::Isa::Neon`],
//! which is selected after runtime detection. The accumulation order matches
//! [`super::packed`] exactly.

use std::arch::aarch64::{
    float32x4_t, int8x16_t, int32x4_t, uint16x4_t, vaddq_f32, vandq_u8, vcvtq_f32_s32,
    vdotq_laneq_s32, vdupq_n_f32, vdupq_n_s32, vdupq_n_u8, vfmaq_f32, vfmsq_f32, vget_low_s16,
    vget_low_u16, vld1_s8, vld1_u8, vld1_u16, vld1q_s8, vld1q_u8, vmlaq_n_s32, vmlaq_s32,
    vmovl_high_s16, vmovl_high_u16, vmovl_s8, vmovl_s16, vmovl_u8, vmovl_u16, vmulq_f32,
    vmulq_n_f32, vmulq_s32, vreinterpretq_s8_u8, vreinterpretq_s32_u32, vshrq_n_u8,
};

use super::Input;
use super::packed::{
    OFFSET_PACKED_BLOCK, Q4K_PACKED_BLOCK, Q5K_PACKED_BLOCK, Q6K_PACKED_BLOCK, Q8_PACKED_BLOCK,
};

fn check(group: &[u8], packed_block: usize, block_elems: usize, inputs: &[&Input]) -> usize {
    let blocks = group.len() / packed_block;
    assert_eq!(blocks * packed_block, group.len(), "partial block");
    for input in inputs {
        assert!(
            blocks * block_elems <= input.q.qs.len()
                && blocks * block_elems / 32 <= input.q.scales.len(),
            "activation shorter than the weight rows"
        );
    }
    blocks
}

/// Widens four little-endian f16 values to f32 exactly.
#[target_feature(enable = "neon")]
fn half4_to_f32(h: uint16x4_t) -> float32x4_t {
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

/// Dot products of the weights `w` (eight runs of four columns for each of four rows) with 32
/// activation bytes: lane `r` of the result is row `r`'s exact integer sum.
#[target_feature(enable = "neon,dotprod")]
unsafe fn run_dots(w: [int8x16_t; 8], a0: int8x16_t, a1: int8x16_t) -> int32x4_t {
    let mut x = vdotq_laneq_s32::<0>(vdupq_n_s32(0), w[0], a0);
    x = vdotq_laneq_s32::<1>(x, w[1], a0);
    x = vdotq_laneq_s32::<2>(x, w[2], a0);
    x = vdotq_laneq_s32::<3>(x, w[3], a0);
    x = vdotq_laneq_s32::<0>(x, w[4], a1);
    x = vdotq_laneq_s32::<1>(x, w[5], a1);
    x = vdotq_laneq_s32::<2>(x, w[6], a1);
    vdotq_laneq_s32::<3>(x, w[7], a1)
}

/// Like [`run_dots`] but keeps the first four runs (columns 0..16) and the last four apart.
#[target_feature(enable = "neon,dotprod")]
unsafe fn run_dots_halves(w: [int8x16_t; 8], a0: int8x16_t, a1: int8x16_t) -> [int32x4_t; 2] {
    let mut x = vdotq_laneq_s32::<0>(vdupq_n_s32(0), w[0], a0);
    x = vdotq_laneq_s32::<1>(x, w[1], a0);
    x = vdotq_laneq_s32::<2>(x, w[2], a0);
    x = vdotq_laneq_s32::<3>(x, w[3], a0);
    let mut y = vdotq_laneq_s32::<0>(vdupq_n_s32(0), w[4], a1);
    y = vdotq_laneq_s32::<1>(y, w[5], a1);
    y = vdotq_laneq_s32::<2>(y, w[6], a1);
    y = vdotq_laneq_s32::<3>(y, w[7], a1);
    [x, y]
}

pub fn tile_q8_0<const T: usize>(group: &[u8], inputs: [&Input; T]) -> [[f32; 4]; T] {
    let blocks = check(group, Q8_PACKED_BLOCK, 32, &inputs);
    // SAFETY: reachable only through `Isa::Neon`, chosen after `dotprod` was detected. `check`
    // guarantees every 136-byte block of the group and every 32-byte activation group read below
    // is in bounds.
    unsafe { tile_q8_0_impl(group, blocks, inputs) }
}

#[target_feature(enable = "neon,dotprod")]
unsafe fn tile_q8_0_impl<const T: usize>(
    group: &[u8],
    blocks: usize,
    inputs: [&Input; T],
) -> [[f32; 4]; T] {
    let mut acc = [vdupq_n_f32(0.0); T];
    for b in 0..blocks {
        // SAFETY: block `b` is 136 bytes inside `group`; activations were bounds-checked.
        unsafe {
            let p = group.as_ptr().add(b * Q8_PACKED_BLOCK);
            let scales = half4_to_f32(vld1_u16(p.cast()));
            let w: [int8x16_t; 8] = std::array::from_fn(|g| vld1q_s8(p.add(8 + 16 * g).cast()));
            for t in 0..T {
                let q = inputs[t].q.qs.as_ptr().add(b * 32);
                let int = run_dots(w, vld1q_s8(q), vld1q_s8(q.add(16)));
                let d = vmulq_n_f32(scales, *inputs[t].q.scales.as_ptr().add(b));
                acc[t] = vfmaq_f32(acc[t], vcvtq_f32_s32(int), d);
            }
        }
    }
    std::array::from_fn(|t| lanes_to_array(acc[t]))
}

pub fn tile_offset<const T: usize>(group: &[u8], inputs: [&Input; T]) -> [[f32; 4]; T] {
    let blocks = check(group, OFFSET_PACKED_BLOCK, 32, &inputs);
    for input in inputs {
        assert!(blocks <= input.q.sums.len(), "activation sums too short");
    }
    // SAFETY: as for `tile_q8_0`; each 144-byte block holds its 128 weight bytes at offset 16.
    unsafe { tile_offset_impl(group, blocks, inputs) }
}

#[target_feature(enable = "neon,dotprod")]
unsafe fn tile_offset_impl<const T: usize>(
    group: &[u8],
    blocks: usize,
    inputs: [&Input; T],
) -> [[f32; 4]; T] {
    let mut acc = [vdupq_n_f32(0.0); T];
    let mut minimum = [vdupq_n_f32(0.0); T];
    for b in 0..blocks {
        // SAFETY: block `b` is 144 bytes inside `group`; activations were bounds-checked.
        unsafe {
            let p = group.as_ptr().add(b * OFFSET_PACKED_BLOCK);
            let scales = half4_to_f32(vld1_u16(p.cast()));
            let minimums = half4_to_f32(vld1_u16(p.add(8).cast()));
            let w: [int8x16_t; 8] = std::array::from_fn(|g| vld1q_s8(p.add(16 + 16 * g).cast()));
            for t in 0..T {
                let q = inputs[t].q.qs.as_ptr().add(b * 32);
                let int = run_dots(w, vld1q_s8(q), vld1q_s8(q.add(16)));
                let d = vmulq_n_f32(scales, *inputs[t].q.scales.as_ptr().add(b));
                acc[t] = vfmaq_f32(acc[t], vcvtq_f32_s32(int), d);
                minimum[t] = vfmaq_f32(
                    minimum[t],
                    minimums,
                    vdupq_n_f32(*inputs[t].q.sums.as_ptr().add(b)),
                );
            }
        }
    }
    std::array::from_fn(|t| lanes_to_array(vaddq_f32(acc[t], minimum[t])))
}

#[target_feature(enable = "neon")]
fn lanes_to_array(v: float32x4_t) -> [f32; 4] {
    // SAFETY: `float32x4_t` is four packed f32 values.
    unsafe { std::mem::transmute::<float32x4_t, [f32; 4]>(v) }
}

pub fn tile_q4_k<const T: usize>(group: &[u8], inputs: [&Input; T]) -> [[f32; 4]; T] {
    tile_q4_q5_k::<T, false>(group, inputs)
}

pub fn tile_q5_k<const T: usize>(group: &[u8], inputs: [&Input; T]) -> [[f32; 4]; T] {
    tile_q4_q5_k::<T, true>(group, inputs)
}

fn tile_q4_q5_k<const T: usize, const FIVE: bool>(
    group: &[u8],
    inputs: [&Input; T],
) -> [[f32; 4]; T] {
    let packed_block = if FIVE {
        Q5K_PACKED_BLOCK
    } else {
        Q4K_PACKED_BLOCK
    };
    let blocks = group.len() / packed_block;
    assert_eq!(blocks * packed_block, group.len(), "partial block");
    for input in inputs {
        let k = &input.q.k;
        assert!(
            blocks <= k.scales.len() && blocks * 256 <= k.qs.len() && blocks * 8 <= k.sums.len(),
            "activation shorter than the weight rows"
        );
    }
    // SAFETY: as for `tile_q8_0`; each super-block holds its 512 nibble bytes (Q4_K) or 1024
    // weight bytes (Q5_K) at offset 80 and covers 256 activation bytes, all within the checked
    // bounds.
    unsafe { tile_q4_q5_k_impl::<T, FIVE>(group, blocks, inputs) }
}

/// Eight bytes at `p` widened to two int32 vectors of four lanes each.
#[target_feature(enable = "neon")]
unsafe fn bytes8_to_i32(p: *const u8) -> [int32x4_t; 2] {
    // SAFETY: the caller guarantees eight readable bytes.
    let wide = unsafe { vmovl_u8(vld1_u8(p)) };
    [
        vreinterpretq_s32_u32(vmovl_u16(vget_low_u16(wide))),
        vreinterpretq_s32_u32(vmovl_high_u16(wide)),
    ]
}

#[target_feature(enable = "neon,dotprod")]
unsafe fn tile_q4_q5_k_impl<const T: usize, const FIVE: bool>(
    group: &[u8],
    blocks: usize,
    inputs: [&Input; T],
) -> [[f32; 4]; T] {
    let mut acc = [vdupq_n_f32(0.0); T];
    let low_mask = vdupq_n_u8(0x0f);
    for b in 0..blocks {
        // SAFETY: block `b` lies inside `group`; activations were bounds-checked.
        unsafe {
            let p = group.as_ptr().add(
                b * if FIVE {
                    Q5K_PACKED_BLOCK
                } else {
                    Q4K_PACKED_BLOCK
                },
            );
            let d4 = half4_to_f32(vld1_u16(p.cast()));
            let dmin4 = half4_to_f32(vld1_u16(p.add(8).cast()));
            let scale: [float32x4_t; T] =
                std::array::from_fn(|t| vmulq_n_f32(d4, *inputs[t].q.k.scales.as_ptr().add(b)));
            let mut offsets = [vdupq_n_s32(0); T];
            for pair in 0..4 {
                let (low, high): ([int8x16_t; 8], [int8x16_t; 8]) = if FIVE {
                    let w = p.add(80 + 256 * pair);
                    (
                        std::array::from_fn(|g| vld1q_s8(w.add(16 * g).cast())),
                        std::array::from_fn(|g| vld1q_s8(w.add(128 + 16 * g).cast())),
                    )
                } else {
                    let w = p.add(80 + 128 * pair);
                    let raw: [_; 8] = std::array::from_fn(|g| vld1q_u8(w.add(16 * g)));
                    (
                        raw.map(|v| vreinterpretq_s8_u8(vandq_u8(v, low_mask))),
                        raw.map(|v| vreinterpretq_s8_u8(vshrq_n_u8::<4>(v))),
                    )
                };
                let [sc_low, sc_high] = bytes8_to_i32(p.add(16 + pair * 8));
                let [min_low, min_high] = bytes8_to_i32(p.add(48 + pair * 8));
                for t in 0..T {
                    let k = &inputs[t].q.k;
                    let group = b * 8 + pair * 2;
                    let a = k.qs.as_ptr().add(group * 32);
                    let sums = k.sums.as_ptr().add(group);
                    let int_low = run_dots(low, vld1q_s8(a), vld1q_s8(a.add(16)));
                    let int_high = run_dots(high, vld1q_s8(a.add(32)), vld1q_s8(a.add(48)));
                    let weighted = vmlaq_s32(vmulq_s32(int_low, sc_low), int_high, sc_high);
                    acc[t] = vfmaq_f32(acc[t], vcvtq_f32_s32(weighted), scale[t]);
                    offsets[t] = vmlaq_n_s32(offsets[t], min_low, *sums);
                    offsets[t] = vmlaq_n_s32(offsets[t], min_high, *sums.add(1));
                }
            }
            for t in 0..T {
                let min_scale = vmulq_n_f32(dmin4, *inputs[t].q.k.scales.as_ptr().add(b));
                acc[t] = vfmsq_f32(acc[t], vcvtq_f32_s32(offsets[t]), min_scale);
            }
        }
    }
    std::array::from_fn(|t| lanes_to_array(acc[t]))
}

pub fn tile_q6_k<const T: usize>(group: &[u8], inputs: [&Input; T], single: bool) -> [[f32; 4]; T] {
    let blocks = group.len() / Q6K_PACKED_BLOCK;
    assert_eq!(blocks * Q6K_PACKED_BLOCK, group.len(), "partial block");
    for input in inputs {
        let k = &input.q.k;
        assert!(
            blocks <= k.scales.len() && blocks * 256 <= k.qs.len(),
            "activation shorter than the weight rows"
        );
    }
    // SAFETY: as for `tile_q8_0`; each 1096-byte super-block holds 1024 weight bytes at offset 72
    // and covers 256 activation bytes, all within the checked bounds.
    unsafe {
        if single {
            tile_q6_k_impl::<T, true>(group, blocks, inputs)
        } else {
            tile_q6_k_impl::<T, false>(group, blocks, inputs)
        }
    }
}

/// Eight signed bytes at `p` widened to two int32 vectors of four lanes each.
#[target_feature(enable = "neon")]
unsafe fn signed_bytes8_to_i32(p: *const u8) -> [int32x4_t; 2] {
    // SAFETY: the caller guarantees eight readable bytes.
    let wide = unsafe { vmovl_s8(vld1_s8(p.cast())) };
    [vmovl_s16(vget_low_s16(wide)), vmovl_high_s16(wide)]
}

#[target_feature(enable = "neon,dotprod")]
unsafe fn tile_q6_k_impl<const T: usize, const SINGLE: bool>(
    group: &[u8],
    blocks: usize,
    inputs: [&Input; T],
) -> [[f32; 4]; T] {
    let mut acc = [vdupq_n_f32(0.0); T];
    for b in 0..blocks {
        // SAFETY: block `b` is 1096 bytes inside `group`; activations were bounds-checked.
        unsafe {
            let p = group.as_ptr().add(b * Q6K_PACKED_BLOCK);
            let d4 = half4_to_f32(vld1_u16(p.cast()));
            let mut weighted = [vdupq_n_s32(0); T];
            for sub in 0..8 {
                let w: [int8x16_t; 8] =
                    std::array::from_fn(|g| vld1q_s8(p.add(72 + 128 * sub + 16 * g).cast()));
                let [sc_first, sc_second] = signed_bytes8_to_i32(p.add(8 + 8 * sub));
                for t in 0..T {
                    let a = inputs[t].q.k.qs.as_ptr().add((b * 8 + sub) * 32);
                    let [first, second] = run_dots_halves(w, vld1q_s8(a), vld1q_s8(a.add(16)));
                    weighted[t] = vmlaq_s32(weighted[t], first, sc_first);
                    weighted[t] = vmlaq_s32(weighted[t], second, sc_second);
                }
            }
            for t in 0..T {
                let scale = *inputs[t].q.k.scales.as_ptr().add(b);
                let scaled = vmulq_n_f32(d4, scale);
                acc[t] = if SINGLE {
                    vaddq_f32(acc[t], vmulq_f32(vcvtq_f32_s32(weighted[t]), scaled))
                } else {
                    vfmaq_f32(acc[t], vcvtq_f32_s32(weighted[t]), scaled)
                };
            }
        }
    }
    std::array::from_fn(|t| lanes_to_array(acc[t]))
}
