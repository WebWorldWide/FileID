// SPDX-License-Identifier: Apache-2.0
//! x86-64 integer-dot kernels over [`super::packed::Packed`] groups. A tile multiplies four weight
//! rows by `T` activations; each result array holds one activation's products with the four rows.
//!
//! One 256-bit load covers two runs of four columns for all four rows, so lane `r` of each
//! 128-bit half is row `r`'s partial sum; the halves are added at the end and the sums are
//! exact integers, so results equal [`super::packed`] bit for bit. `maddubs` and `dpbusd` take an
//! unsigned and a signed operand: Q4_K nibbles are unsigned already, and for Q8_0 the weight's
//! magnitude goes in the unsigned operand while its sign moves onto the activation. That is
//! exact because activations lie in -127..=127, so a pair of products never reaches the i16 limit.
//!
//! Every entry point requires the CPU features its module is named for; callers reach them only
//! through the matching [`super::Isa`] variant, which is selected after runtime detection.

use std::arch::x86_64::{
    __m128, __m128i, __m256i, _mm_add_epi32, _mm_add_ps, _mm_cvtepi8_epi32, _mm_cvtepi32_ps,
    _mm_cvtepu8_epi32, _mm_cvtph_ps, _mm_fmadd_ps, _mm_fnmadd_ps, _mm_loadl_epi64, _mm_mul_ps,
    _mm_mullo_epi32, _mm_set1_epi32, _mm_set1_ps, _mm_setzero_ps, _mm_setzero_si128,
    _mm_srli_si128, _mm_storeu_ps, _mm_sub_ps, _mm256_abs_epi8, _mm256_add_epi32, _mm256_and_si256,
    _mm256_castsi256_si128, _mm256_dpbusd_avx_epi32, _mm256_dpbusd_epi32, _mm256_extracti128_si256,
    _mm256_loadu_si256, _mm256_madd_epi16, _mm256_maddubs_epi16, _mm256_permutevar8x32_epi32,
    _mm256_set1_epi8, _mm256_set1_epi16, _mm256_setr_epi32, _mm256_setzero_si256, _mm256_sign_epi8,
    _mm256_srli_epi16,
};

use super::Input;
use super::packed::{
    OFFSET_PACKED_BLOCK, Q4K_PACKED_BLOCK, Q5K_PACKED_BLOCK, Q6K_PACKED_BLOCK, Q8_PACKED_BLOCK,
};
use crate::quant::f16::f16_to_f32;

const TINY_BLOCK: usize = 34;

/// `acc + sum of four u8 * i8 products` per 32-bit lane, with plain AVX2.
#[target_feature(enable = "avx2")]
fn dot_avx2(acc: __m256i, unsigned: __m256i, signed: __m256i) -> __m256i {
    let pairs = _mm256_maddubs_epi16(unsigned, signed);
    _mm256_add_epi32(acc, _mm256_madd_epi16(pairs, _mm256_set1_epi16(1)))
}

#[target_feature(enable = "avx2,avx512vnni,avx512vl")]
fn dot_avx512_vnni(acc: __m256i, unsigned: __m256i, signed: __m256i) -> __m256i {
    _mm256_dpbusd_epi32(acc, unsigned, signed)
}

#[target_feature(enable = "avx2,avxvnni")]
fn dot_avx_vnni(acc: __m256i, unsigned: __m256i, signed: __m256i) -> __m256i {
    _mm256_dpbusd_avx_epi32(acc, unsigned, signed)
}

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

fn check_k(group: &[u8], packed_block: usize, inputs: &[&Input]) -> usize {
    let blocks = group.len() / packed_block;
    assert_eq!(blocks * packed_block, group.len(), "partial block");
    for input in inputs {
        let k = &input.q.k;
        assert!(
            blocks <= k.scales.len() && blocks * 256 <= k.qs.len() && blocks * 8 <= k.sums.len(),
            "activation shorter than the weight rows"
        );
    }
    blocks
}

fn check_q6_k(group: &[u8], inputs: &[&Input]) -> usize {
    let blocks = group.len() / Q6K_PACKED_BLOCK;
    assert_eq!(blocks * Q6K_PACKED_BLOCK, group.len(), "partial block");
    for input in inputs {
        let k = &input.q.k;
        assert!(
            blocks <= k.scales.len() && blocks * 256 <= k.qs.len(),
            "activation shorter than the weight rows"
        );
    }
    blocks
}

fn check_offset(group: &[u8], inputs: &[&Input]) -> usize {
    let blocks = check(group, OFFSET_PACKED_BLOCK, 32, inputs);
    for input in inputs {
        assert!(blocks <= input.q.sums.len(), "activation sums too short");
    }
    blocks
}

/// Lane indices that place the activation dwords of runs `2 * pair` and `2 * pair + 1` over the
/// low and high 128-bit halves.
#[target_feature(enable = "avx2")]
fn run_pair_selector(pair: i32) -> __m256i {
    let (a, b) = (2 * pair, 2 * pair + 1);
    _mm256_setr_epi32(a, a, a, a, b, b, b, b)
}

#[target_feature(enable = "avx2")]
fn fold_halves(v: __m256i) -> __m128i {
    _mm_add_epi32(_mm256_castsi256_si128(v), _mm256_extracti128_si256::<1>(v))
}

#[target_feature(enable = "avx2")]
fn lanes(v: __m128) -> [f32; 4] {
    let mut out = [0f32; 4];
    // SAFETY: `out` holds four f32 values.
    unsafe { _mm_storeu_ps(out.as_mut_ptr(), v) };
    out
}

macro_rules! kernels {
    ($name:ident, $features:literal, $dot:path) => {
        pub mod $name {
            use super::*;

            pub fn tile_q8_0<const T: usize>(group: &[u8], inputs: [&Input; T]) -> [[f32; 4]; T] {
                let blocks = check(group, Q8_PACKED_BLOCK, 32, &inputs);
                // SAFETY: reachable only through the `Isa` variant chosen after these features
                // were detected. `check` guarantees every 136-byte block of the group and every
                // 32-byte activation group read below is in bounds.
                unsafe { tile_q8_0_impl(group, blocks, inputs) }
            }

            #[target_feature(enable = $features)]
            unsafe fn tile_q8_0_impl<const T: usize>(
                group: &[u8],
                blocks: usize,
                inputs: [&Input; T],
            ) -> [[f32; 4]; T] {
                let selectors: [__m256i; 4] = std::array::from_fn(|i| run_pair_selector(i as i32));
                let mut acc = [_mm_setzero_ps(); T];
                for b in 0..blocks {
                    // SAFETY: block `b` is 136 bytes inside `group`; activations were checked.
                    unsafe {
                        let p = group.as_ptr().add(b * Q8_PACKED_BLOCK);
                        let scales = _mm_cvtph_ps(_mm_loadl_epi64(p.cast()));
                        let w: [__m256i; 4] =
                            std::array::from_fn(|i| _mm256_loadu_si256(p.add(8 + 32 * i).cast()));
                        let magnitude = w.map(|v| _mm256_abs_epi8(v));
                        for t in 0..T {
                            let q = _mm256_loadu_si256(inputs[t].q.qs.as_ptr().add(b * 32).cast());
                            let mut sum = _mm256_setzero_si256();
                            for i in 0..4 {
                                let a = _mm256_permutevar8x32_epi32(q, selectors[i]);
                                sum = $dot(sum, magnitude[i], _mm256_sign_epi8(a, w[i]));
                            }
                            let d = _mm_mul_ps(
                                scales,
                                _mm_set1_ps(*inputs[t].q.scales.as_ptr().add(b)),
                            );
                            acc[t] = _mm_fmadd_ps(_mm_cvtepi32_ps(fold_halves(sum)), d, acc[t]);
                        }
                    }
                }
                std::array::from_fn(|t| lanes(acc[t]))
            }

            pub fn tile_offset<const T: usize>(group: &[u8], inputs: [&Input; T]) -> [[f32; 4]; T] {
                let blocks = check_offset(group, &inputs);
                // SAFETY: as for `tile_q8_0`; each 144-byte block holds its 128 weight bytes at
                // offset 16.
                unsafe { tile_offset_impl(group, blocks, inputs) }
            }

            #[target_feature(enable = $features)]
            unsafe fn tile_offset_impl<const T: usize>(
                group: &[u8],
                blocks: usize,
                inputs: [&Input; T],
            ) -> [[f32; 4]; T] {
                let selectors: [__m256i; 4] = std::array::from_fn(|i| run_pair_selector(i as i32));
                let mut acc = [_mm_setzero_ps(); T];
                let mut minimum = [_mm_setzero_ps(); T];
                for b in 0..blocks {
                    // SAFETY: block `b` is 144 bytes inside `group`; activations were checked.
                    unsafe {
                        let p = group.as_ptr().add(b * OFFSET_PACKED_BLOCK);
                        let scales = _mm_cvtph_ps(_mm_loadl_epi64(p.cast()));
                        let minimums = _mm_cvtph_ps(_mm_loadl_epi64(p.add(8).cast()));
                        let w: [__m256i; 4] =
                            std::array::from_fn(|i| _mm256_loadu_si256(p.add(16 + 32 * i).cast()));
                        for t in 0..T {
                            let q = _mm256_loadu_si256(inputs[t].q.qs.as_ptr().add(b * 32).cast());
                            let mut sum = _mm256_setzero_si256();
                            for i in 0..4 {
                                let a = _mm256_permutevar8x32_epi32(q, selectors[i]);
                                sum = $dot(sum, w[i], a);
                            }
                            let d = _mm_mul_ps(
                                scales,
                                _mm_set1_ps(*inputs[t].q.scales.as_ptr().add(b)),
                            );
                            acc[t] = _mm_fmadd_ps(_mm_cvtepi32_ps(fold_halves(sum)), d, acc[t]);
                            minimum[t] = _mm_fmadd_ps(
                                minimums,
                                _mm_set1_ps(*inputs[t].q.sums.as_ptr().add(b)),
                                minimum[t],
                            );
                        }
                    }
                }
                std::array::from_fn(|t| lanes(_mm_add_ps(acc[t], minimum[t])))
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
                let blocks = check_k(
                    group,
                    if FIVE {
                        Q5K_PACKED_BLOCK
                    } else {
                        Q4K_PACKED_BLOCK
                    },
                    &inputs,
                );
                // SAFETY: as for `tile_q8_0`; each super-block holds its 512 nibble bytes (Q4_K)
                // or 1024 weight bytes (Q5_K) at offset 80 and covers 256 activation bytes, all
                // within the checked bounds.
                unsafe { tile_q4_q5_k_impl::<T, FIVE>(group, blocks, inputs) }
            }

            #[target_feature(enable = $features)]
            unsafe fn tile_q4_q5_k_impl<const T: usize, const FIVE: bool>(
                group: &[u8],
                blocks: usize,
                inputs: [&Input; T],
            ) -> [[f32; 4]; T] {
                let selectors: [__m256i; 4] = std::array::from_fn(|i| run_pair_selector(i as i32));
                let low_mask = _mm256_set1_epi8(0x0f);
                let mut acc = [_mm_setzero_ps(); T];
                for b in 0..blocks {
                    // SAFETY: block `b` lies inside `group`; activations were checked.
                    unsafe {
                        let p = group.as_ptr().add(
                            b * if FIVE {
                                Q5K_PACKED_BLOCK
                            } else {
                                Q4K_PACKED_BLOCK
                            },
                        );
                        let d4 = _mm_cvtph_ps(_mm_loadl_epi64(p.cast()));
                        let dmin4 = _mm_cvtph_ps(_mm_loadl_epi64(p.add(8).cast()));
                        let scale: [__m128; T] = std::array::from_fn(|t| {
                            _mm_mul_ps(d4, _mm_set1_ps(*inputs[t].q.k.scales.as_ptr().add(b)))
                        });
                        let mut offsets = [_mm_setzero_si128(); T];
                        for pair in 0..4 {
                            let (low, high): ([__m256i; 4], [__m256i; 4]) = if FIVE {
                                let w = p.add(80 + 256 * pair);
                                (
                                    std::array::from_fn(|i| {
                                        _mm256_loadu_si256(w.add(32 * i).cast())
                                    }),
                                    std::array::from_fn(|i| {
                                        _mm256_loadu_si256(w.add(128 + 32 * i).cast())
                                    }),
                                )
                            } else {
                                let w = p.add(80 + 128 * pair);
                                let raw: [__m256i; 4] = std::array::from_fn(|i| {
                                    _mm256_loadu_si256(w.add(32 * i).cast())
                                });
                                (
                                    raw.map(|v| _mm256_and_si256(v, low_mask)),
                                    raw.map(|v| {
                                        _mm256_and_si256(_mm256_srli_epi16::<4>(v), low_mask)
                                    }),
                                )
                            };
                            let scale_bytes = _mm_loadl_epi64(p.add(16 + pair * 8).cast());
                            let sc_low = _mm_cvtepu8_epi32(scale_bytes);
                            let sc_high = _mm_cvtepu8_epi32(_mm_srli_si128::<4>(scale_bytes));
                            let min_bytes = _mm_loadl_epi64(p.add(48 + pair * 8).cast());
                            let min_low = _mm_cvtepu8_epi32(min_bytes);
                            let min_high = _mm_cvtepu8_epi32(_mm_srli_si128::<4>(min_bytes));
                            for t in 0..T {
                                let k = &inputs[t].q.k;
                                let group = b * 8 + pair * 2;
                                let a = k.qs.as_ptr().add(group * 32);
                                let sums = k.sums.as_ptr().add(group);
                                let q_low = _mm256_loadu_si256(a.cast());
                                let q_high = _mm256_loadu_si256(a.add(32).cast());
                                let mut int_low = _mm256_setzero_si256();
                                let mut int_high = _mm256_setzero_si256();
                                for i in 0..4 {
                                    let a_low = _mm256_permutevar8x32_epi32(q_low, selectors[i]);
                                    let a_high = _mm256_permutevar8x32_epi32(q_high, selectors[i]);
                                    int_low = $dot(int_low, low[i], a_low);
                                    int_high = $dot(int_high, high[i], a_high);
                                }
                                let weighted = _mm_add_epi32(
                                    _mm_mullo_epi32(fold_halves(int_low), sc_low),
                                    _mm_mullo_epi32(fold_halves(int_high), sc_high),
                                );
                                acc[t] = _mm_fmadd_ps(_mm_cvtepi32_ps(weighted), scale[t], acc[t]);
                                offsets[t] = _mm_add_epi32(
                                    offsets[t],
                                    _mm_mullo_epi32(min_low, _mm_set1_epi32(*sums)),
                                );
                                offsets[t] = _mm_add_epi32(
                                    offsets[t],
                                    _mm_mullo_epi32(min_high, _mm_set1_epi32(*sums.add(1))),
                                );
                            }
                        }
                        for t in 0..T {
                            let min_scale = _mm_mul_ps(
                                dmin4,
                                _mm_set1_ps(*inputs[t].q.k.scales.as_ptr().add(b)),
                            );
                            acc[t] = _mm_fnmadd_ps(_mm_cvtepi32_ps(offsets[t]), min_scale, acc[t]);
                        }
                    }
                }
                std::array::from_fn(|t| lanes(acc[t]))
            }

            pub fn tile_q6_k<const T: usize>(
                group: &[u8],
                inputs: [&Input; T],
                single: bool,
            ) -> [[f32; 4]; T] {
                let blocks = check_q6_k(group, &inputs);
                // SAFETY: as for `tile_q8_0`; each 1096-byte super-block holds 1024 weight bytes
                // at offset 72 and covers 256 activation bytes, all within the checked bounds.
                unsafe {
                    if single {
                        tile_q6_k_impl::<T, true>(group, blocks, inputs)
                    } else {
                        tile_q6_k_impl::<T, false>(group, blocks, inputs)
                    }
                }
            }

            #[target_feature(enable = $features)]
            unsafe fn tile_q6_k_impl<const T: usize, const SINGLE: bool>(
                group: &[u8],
                blocks: usize,
                inputs: [&Input; T],
            ) -> [[f32; 4]; T] {
                let selectors: [__m256i; 4] = std::array::from_fn(|i| run_pair_selector(i as i32));
                let mut acc = [_mm_setzero_ps(); T];
                for b in 0..blocks {
                    // SAFETY: block `b` is 1096 bytes inside `group`; activations were checked.
                    unsafe {
                        let p = group.as_ptr().add(b * Q6K_PACKED_BLOCK);
                        let d4 = _mm_cvtph_ps(_mm_loadl_epi64(p.cast()));
                        let mut weighted = [_mm_setzero_si128(); T];
                        for sub in 0..8 {
                            let w: [__m256i; 4] = std::array::from_fn(|i| {
                                _mm256_loadu_si256(p.add(72 + 128 * sub + 32 * i).cast())
                            });
                            let magnitude = w.map(|v| _mm256_abs_epi8(v));
                            let scale_bytes = _mm_loadl_epi64(p.add(8 + 8 * sub).cast());
                            let sc_first = _mm_cvtepi8_epi32(scale_bytes);
                            let sc_second = _mm_cvtepi8_epi32(_mm_srli_si128::<4>(scale_bytes));
                            for t in 0..T {
                                let q = _mm256_loadu_si256(
                                    inputs[t].q.k.qs.as_ptr().add((b * 8 + sub) * 32).cast(),
                                );
                                let mut first = _mm256_setzero_si256();
                                let mut second = _mm256_setzero_si256();
                                for i in 0..2 {
                                    let a = _mm256_permutevar8x32_epi32(q, selectors[i]);
                                    first = $dot(first, magnitude[i], _mm256_sign_epi8(a, w[i]));
                                    let a = _mm256_permutevar8x32_epi32(q, selectors[i + 2]);
                                    second = $dot(
                                        second,
                                        magnitude[i + 2],
                                        _mm256_sign_epi8(a, w[i + 2]),
                                    );
                                }
                                weighted[t] = _mm_add_epi32(
                                    weighted[t],
                                    _mm_mullo_epi32(fold_halves(first), sc_first),
                                );
                                weighted[t] = _mm_add_epi32(
                                    weighted[t],
                                    _mm_mullo_epi32(fold_halves(second), sc_second),
                                );
                            }
                        }
                        for t in 0..T {
                            let scale = _mm_set1_ps(*inputs[t].q.k.scales.as_ptr().add(b));
                            let scaled = _mm_mul_ps(d4, scale);
                            acc[t] = if SINGLE {
                                _mm_add_ps(acc[t], _mm_mul_ps(_mm_cvtepi32_ps(weighted[t]), scaled))
                            } else {
                                _mm_fmadd_ps(_mm_cvtepi32_ps(weighted[t]), scaled, acc[t])
                            };
                        }
                    }
                }
                std::array::from_fn(|t| lanes(acc[t]))
            }

            /// Product of one unpacked Q8_0 row (34-byte blocks) with an activation, accumulated
            /// in four float lanes as [`super::super::tiny_q8`] does.
            pub fn dot_row(row: &[u8], blocks: usize, input: &Input) -> f32 {
                assert!(
                    blocks * TINY_BLOCK <= row.len()
                        && blocks * 32 <= input.q.qs.len()
                        && blocks <= input.q.scales.len(),
                    "operands shorter than the block count"
                );
                // SAFETY: reachable only through the matching `Isa` variant; the lengths were
                // checked above.
                unsafe { dot_row_impl(row, blocks, input) }
            }

            #[target_feature(enable = $features)]
            unsafe fn dot_row_impl(row: &[u8], blocks: usize, input: &Input) -> f32 {
                let mut acc = _mm_setzero_ps();
                for b in 0..blocks {
                    // SAFETY: the caller checked that both operands cover block `b`.
                    unsafe {
                        let p = row.as_ptr().add(b * TINY_BLOCK);
                        let w = _mm256_loadu_si256(p.add(2).cast());
                        let a = _mm256_loadu_si256(input.q.qs.as_ptr().add(b * 32).cast());
                        let sum = $dot(
                            _mm256_setzero_si256(),
                            _mm256_abs_epi8(w),
                            _mm256_sign_epi8(a, w),
                        );
                        let weight_scale = f16_to_f32(u16::from_le_bytes([*p, *p.add(1)]));
                        let scale = _mm_set1_ps(weight_scale * *input.q.scales.as_ptr().add(b));
                        acc = _mm_fmadd_ps(_mm_cvtepi32_ps(fold_halves(sum)), scale, acc);
                    }
                }
                let l = lanes(acc);
                (l[0] + l[1]) + (l[2] + l[3])
            }
        }
    };
}

kernels!(avx2, "avx2,fma,f16c,sse4.1", dot_avx2);
kernels!(
    avx512_vnni,
    "avx2,fma,f16c,sse4.1,avx512vnni,avx512vl",
    dot_avx512_vnni
);
kernels!(avx_vnni, "avx2,fma,f16c,sse4.1,avxvnni", dot_avx_vnni);
