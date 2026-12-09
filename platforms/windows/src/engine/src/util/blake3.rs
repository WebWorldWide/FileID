//! BLAKE3 hash mode (32-byte output), byte-for-byte identical to the reference. Only the legacy content-hash
//! recipes and the path and destination fingerprints use it; new content identity is SHA-256.
//! Blocks within a chunk compress one after another with the portable function (SSE4.1 rows on x86-64). Whole
//! chunks and parent nodes go through transposed SIMD kernels: two interleaved four-lane groups on aarch64 NEON,
//! AVX2 or SSE4.1 on x86-64 (compile-time AVX2 on the Windows build, else detected once at runtime).

const OUT_LEN: usize = 32;
const BLOCK_LEN: usize = 64;
const CHUNK_LEN: usize = 1024;
const MAX_DEPTH: usize = 54;

const CHUNK_START: u32 = 1 << 0;
const CHUNK_END: u32 = 1 << 1;
const PARENT: u32 = 1 << 2;
const ROOT: u32 = 1 << 3;

const IV: [u32; 8] = [
    0x6A09_E667,
    0xBB67_AE85,
    0x3C6E_F372,
    0xA54F_F53A,
    0x510E_527F,
    0x9B05_688C,
    0x1F83_D9AB,
    0x5BE0_CD19,
];

const PERMUTATION: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];

const MSG_SCHEDULE: [[usize; 16]; 7] = {
    let mut schedule = [[0; 16]; 7];
    let mut i = 0;
    while i < 16 {
        schedule[0][i] = i;
        i += 1;
    }
    let mut r = 1;
    while r < 7 {
        let mut i = 0;
        while i < 16 {
            schedule[r][i] = schedule[r - 1][PERMUTATION[i]];
            i += 1;
        }
        r += 1;
    }
    schedule
};

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
const MAX_DEGREE: usize = 8;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const MAX_DEGREE: usize = 1;
const MAX_DEGREE_OR_2: usize = if MAX_DEGREE > 2 { MAX_DEGREE } else { 2 };

/// One G step on four (column or diagonal) quadruples at once; `add`, `xor` and the rotations resolve in the
/// expanding module, so the same round serves scalar words and every SIMD width.
macro_rules! mix4 {
    ($v:ident, [$($a:literal $b:literal $c:literal $d:literal),*], [$($x:expr),*], $rd:ident, $rb:ident) => {
        $( $v[$a] = add(add($v[$a], $x), $v[$b]); )*
        $( $v[$d] = $rd(xor($v[$d], $v[$a])); )*
        $( $v[$c] = add($v[$c], $v[$d]); )*
        $( $v[$b] = $rb(xor($v[$b], $v[$c])); )*
    };
}

macro_rules! round {
    ($v:ident, $m:ident, $s:expr) => {{
        let s: &[usize; 16] = $s;
        mix4!($v, [0 4 8 12, 1 5 9 13, 2 6 10 14, 3 7 11 15], [$m[s[0]], $m[s[2]], $m[s[4]], $m[s[6]]], rot16, rot12);
        mix4!($v, [0 4 8 12, 1 5 9 13, 2 6 10 14, 3 7 11 15], [$m[s[1]], $m[s[3]], $m[s[5]], $m[s[7]]], rot8, rot7);
        mix4!($v, [0 5 10 15, 1 6 11 12, 2 7 8 13, 3 4 9 14], [$m[s[8]], $m[s[10]], $m[s[12]], $m[s[14]]], rot16, rot12);
        mix4!($v, [0 5 10 15, 1 6 11 12, 2 7 8 13, 3 4 9 14], [$m[s[9]], $m[s[11]], $m[s[13]], $m[s[15]]], rot8, rot7);
    }};
}

macro_rules! feed_forward {
    ($v:ident) => {
        [
            xor($v[0], $v[8]),
            xor($v[1], $v[9]),
            xor($v[2], $v[10]),
            xor($v[3], $v[11]),
            xor($v[4], $v[12]),
            xor($v[5], $v[13]),
            xor($v[6], $v[14]),
            xor($v[7], $v[15]),
        ]
    };
}

/// The seven rounds over a state `[cv[0..8], IV[0..4], counter_lo, counter_hi, block_len, flags]`, returning the
/// new chaining value `v[i] ^ v[i + 8]`. Unrolled: a loop over the rounds measured 10 to 20% slower.
macro_rules! compress_state {
    ($v:ident, $m:ident) => {{
        round!($v, $m, &MSG_SCHEDULE[0]);
        round!($v, $m, &MSG_SCHEDULE[1]);
        round!($v, $m, &MSG_SCHEDULE[2]);
        round!($v, $m, &MSG_SCHEDULE[3]);
        round!($v, $m, &MSG_SCHEDULE[4]);
        round!($v, $m, &MSG_SCHEDULE[5]);
        round!($v, $m, &MSG_SCHEDULE[6]);
        feed_forward!($v)
    }};
}

/// `compress_state!` with the rounds in a loop, the message permuted in place between rounds so every index stays
/// constant and the words stay in registers. The eight-lane NEON kernel uses it: 3 KB of code instead of 10 KB, and
/// as fast as unrolled there. The four-lane and scalar kernels stay unrolled: rolled, they lose 3% to 10%.
#[cfg(target_arch = "aarch64")]
macro_rules! compress_state_rolled {
    ($v:ident, $m:ident) => {{
        let mut m = $m;
        for round in 0..7 {
            round!($v, m, &MSG_SCHEDULE[0]);
            if round < 6 {
                m = PERMUTATION.map(|i| m[i]);
            }
        }
        feed_forward!($v)
    }};
}

/// Flags for block `index` of `count`: `start` on the first, `end` on the last.
#[inline]
fn block_flags(index: usize, count: usize, flags: u32, start: u32, end: u32) -> u32 {
    let mut out = flags;
    if index == 0 {
        out |= start;
    }
    if index + 1 == count {
        out |= end;
    }
    out
}

mod portable {
    use super::{BLOCK_LEN, IV, MSG_SCHEDULE, block_flags};

    #[inline]
    fn add(a: u32, b: u32) -> u32 {
        a.wrapping_add(b)
    }
    #[inline]
    fn xor(a: u32, b: u32) -> u32 {
        a ^ b
    }
    #[inline]
    fn rot16(a: u32) -> u32 {
        a.rotate_right(16)
    }
    #[inline]
    fn rot12(a: u32) -> u32 {
        a.rotate_right(12)
    }
    #[inline]
    fn rot8(a: u32) -> u32 {
        a.rotate_right(8)
    }
    #[inline]
    fn rot7(a: u32) -> u32 {
        a.rotate_right(7)
    }

    /// Every portable compression goes through this one loop, so the compression function exists once in the binary.
    pub(super) fn compress_blocks(
        mut cv: [u32; 8],
        blocks: &[[u8; BLOCK_LEN]],
        last: &[u8; BLOCK_LEN],
        last_len: u32,
        counter: u64,
        flags: u32,
        start: u32,
        end: u32,
    ) -> [u32; 8] {
        let count = blocks.len() + 1;
        for index in 0..count {
            let (block, len) = blocks.get(index).map_or((last, last_len), |block| (block, BLOCK_LEN as u32));
            let m: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes(block[4 * i..4 * i + 4].try_into().unwrap()));
            let mut v = [
                cv[0],
                cv[1],
                cv[2],
                cv[3],
                cv[4],
                cv[5],
                cv[6],
                cv[7],
                IV[0],
                IV[1],
                IV[2],
                IV[3],
                counter as u32,
                (counter >> 32) as u32,
                len,
                block_flags(index, count, flags, start, end),
            ];
            cv = compress_state!(v, m);
        }
        cv
    }
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use super::{BLOCK_LEN, Backend, IV, MSG_SCHEDULE, OUT_LEN, PERMUTATION, block_flags};
    use std::arch::aarch64::{
        uint32x4_t, vaddq_u32, vdupq_n_u32, veorq_u32, vld1q_u8, vld1q_u32, vqtbl1q_u8, vreinterpretq_u8_u32,
        vreinterpretq_u16_u32, vreinterpretq_u32_u8, vreinterpretq_u32_u16, vreinterpretq_u32_u64, vreinterpretq_u64_u32,
        vrev32q_u16, vshrq_n_u32, vsliq_n_u32, vst1q_u8, vtrn1q_u32, vtrn1q_u64, vtrn2q_u32, vtrn2q_u64,
    };

    pub(super) const DEGREE: usize = 8;

    // Shift-right-and-insert and a byte table for the rotations: LLVM turns the plain shift-or form (and SRI) into
    // SHL + USRA, which is slower on Apple cores.
    #[inline]
    #[target_feature(enable = "neon")]
    fn add(a: uint32x4_t, b: uint32x4_t) -> uint32x4_t {
        vaddq_u32(a, b)
    }
    #[inline]
    #[target_feature(enable = "neon")]
    fn xor(a: uint32x4_t, b: uint32x4_t) -> uint32x4_t {
        veorq_u32(a, b)
    }
    #[inline]
    #[target_feature(enable = "neon")]
    fn rot16(a: uint32x4_t) -> uint32x4_t {
        vreinterpretq_u32_u16(vrev32q_u16(vreinterpretq_u16_u32(a)))
    }
    #[inline]
    #[target_feature(enable = "neon")]
    fn rot12(a: uint32x4_t) -> uint32x4_t {
        vsliq_n_u32::<20>(vshrq_n_u32::<12>(a), a)
    }
    #[inline]
    #[target_feature(enable = "neon")]
    fn rot8(a: uint32x4_t) -> uint32x4_t {
        const ROT8: [u8; 16] = [1, 2, 3, 0, 5, 6, 7, 4, 9, 10, 11, 8, 13, 14, 15, 12];
        // SAFETY: reads the 16 bytes of a constant table.
        let table = unsafe { vld1q_u8(ROT8.as_ptr()) };
        vreinterpretq_u32_u8(vqtbl1q_u8(vreinterpretq_u8_u32(a), table))
    }
    #[inline]
    #[target_feature(enable = "neon")]
    fn rot7(a: uint32x4_t) -> uint32x4_t {
        vsliq_n_u32::<25>(vshrq_n_u32::<7>(a), a)
    }

    #[inline]
    #[target_feature(enable = "neon")]
    fn store(v: uint32x4_t, out: &mut [u8]) {
        let out: &mut [u8; 16] = out.try_into().unwrap();
        // SAFETY: writes exactly the 16 bytes of `out`; vst1q has no alignment requirement.
        unsafe { vst1q_u8(out.as_mut_ptr(), vreinterpretq_u8_u32(v)) }
    }

    #[inline]
    #[target_feature(enable = "neon")]
    fn lanes(words: [u32; 4]) -> uint32x4_t {
        // SAFETY: reads the four words of a local array.
        unsafe { vld1q_u32(words.as_ptr()) }
    }

    #[inline]
    #[target_feature(enable = "neon")]
    fn transpose(a: uint32x4_t, b: uint32x4_t, c: uint32x4_t, d: uint32x4_t) -> [uint32x4_t; 4] {
        let ab0 = vtrn1q_u32(a, b);
        let ab1 = vtrn2q_u32(a, b);
        let cd0 = vtrn1q_u32(c, d);
        let cd1 = vtrn2q_u32(c, d);
        [
            vreinterpretq_u32_u64(vtrn1q_u64(vreinterpretq_u64_u32(ab0), vreinterpretq_u64_u32(cd0))),
            vreinterpretq_u32_u64(vtrn1q_u64(vreinterpretq_u64_u32(ab1), vreinterpretq_u64_u32(cd1))),
            vreinterpretq_u32_u64(vtrn2q_u64(vreinterpretq_u64_u32(ab0), vreinterpretq_u64_u32(cd0))),
            vreinterpretq_u32_u64(vtrn2q_u64(vreinterpretq_u64_u32(ab1), vreinterpretq_u64_u32(cd1))),
        ]
    }

    /// Word `k` of block `block` of each of the four inputs, one input per lane.
    #[inline]
    #[target_feature(enable = "neon")]
    fn message(inputs: &[&[u8]], block: usize) -> [uint32x4_t; 16] {
        let end = (block + 1) * BLOCK_LEN;
        let rows: [&[u8; BLOCK_LEN]; 4] =
            std::array::from_fn(|i| inputs[i][end - BLOCK_LEN..end].try_into().unwrap());
        let mut m = [vdupq_n_u32(0); 16];
        for quarter in 0..4 {
            let at = 16 * quarter;
            // SAFETY: `at + 16 <= BLOCK_LEN`, so each read stays inside its row; vld1q has no alignment requirement.
            let row = |i: usize| vreinterpretq_u32_u8(unsafe { vld1q_u8(rows[i].as_ptr().add(at)) });
            let t = transpose(row(0), row(1), row(2), row(3));
            m[4 * quarter..4 * quarter + 4].copy_from_slice(&t);
        }
        m
    }

    #[inline]
    #[target_feature(enable = "neon")]
    fn store_cvs(h: &[uint32x4_t; 8], out: &mut [u8]) {
        let low = transpose(h[0], h[1], h[2], h[3]);
        let high = transpose(h[4], h[5], h[6], h[7]);
        for lane in 0..4 {
            store(low[lane], &mut out[lane * OUT_LEN..lane * OUT_LEN + 16]);
            store(high[lane], &mut out[lane * OUT_LEN + 16..(lane + 1) * OUT_LEN]);
        }
    }

    #[target_feature(enable = "neon")]
    fn hash4(inputs: &[&[u8]; 4], counter: u64, step: u64, flags: u32, start: u32, end: u32, out: &mut [u8]) {
        let counters: [u64; 4] = std::array::from_fn(|i| counter + step * i as u64);
        let lo = lanes(counters.map(|c| c as u32));
        let hi = lanes(counters.map(|c| (c >> 32) as u32));
        let mut h = IV.map(|w| vdupq_n_u32(w));
        let blocks = inputs[0].len() / BLOCK_LEN;
        for block in 0..blocks {
            let m = message(inputs, block);
            let mut v = [
                h[0],
                h[1],
                h[2],
                h[3],
                h[4],
                h[5],
                h[6],
                h[7],
                vdupq_n_u32(IV[0]),
                vdupq_n_u32(IV[1]),
                vdupq_n_u32(IV[2]),
                vdupq_n_u32(IV[3]),
                lo,
                hi,
                vdupq_n_u32(BLOCK_LEN as u32),
                vdupq_n_u32(block_flags(block, blocks, flags, start, end)),
            ];
            h = compress_state!(v, m);
        }
        store_cvs(&h, out);
    }

    /// Two independent four-lane groups interleaved: one group alone leaves the vector pipes idle while each
    /// dependent add, xor and rotate waits out its latency.
    mod pair {
        use super::{BLOCK_LEN, IV, MSG_SCHEDULE, OUT_LEN, PERMUTATION, block_flags, lanes, message, store_cvs};
        use std::arch::aarch64::{uint32x4_t, vdupq_n_u32};

        type P = (uint32x4_t, uint32x4_t);

        #[inline]
        #[target_feature(enable = "neon")]
        fn add(a: P, b: P) -> P {
            (super::add(a.0, b.0), super::add(a.1, b.1))
        }
        #[inline]
        #[target_feature(enable = "neon")]
        fn xor(a: P, b: P) -> P {
            (super::xor(a.0, b.0), super::xor(a.1, b.1))
        }
        #[inline]
        #[target_feature(enable = "neon")]
        fn rot16(a: P) -> P {
            (super::rot16(a.0), super::rot16(a.1))
        }
        #[inline]
        #[target_feature(enable = "neon")]
        fn rot12(a: P) -> P {
            (super::rot12(a.0), super::rot12(a.1))
        }
        #[inline]
        #[target_feature(enable = "neon")]
        fn rot8(a: P) -> P {
            (super::rot8(a.0), super::rot8(a.1))
        }
        #[inline]
        #[target_feature(enable = "neon")]
        fn rot7(a: P) -> P {
            (super::rot7(a.0), super::rot7(a.1))
        }
        #[inline]
        #[target_feature(enable = "neon")]
        fn splat(w: u32) -> P {
            (vdupq_n_u32(w), vdupq_n_u32(w))
        }

        #[target_feature(enable = "neon")]
        pub(in super::super) fn hash8(
            inputs: &[&[u8]; 8],
            counter: u64,
            step: u64,
            flags: u32,
            start: u32,
            end: u32,
            out: &mut [u8],
        ) {
            let counters: [u64; 8] = std::array::from_fn(|i| counter + step * i as u64);
            let lo = (
                lanes(std::array::from_fn(|i| counters[i] as u32)),
                lanes(std::array::from_fn(|i| counters[4 + i] as u32)),
            );
            let hi = (
                lanes(std::array::from_fn(|i| (counters[i] >> 32) as u32)),
                lanes(std::array::from_fn(|i| (counters[4 + i] >> 32) as u32)),
            );
            let mut h = IV.map(|w| splat(w));
            let blocks = inputs[0].len() / BLOCK_LEN;
            for block in 0..blocks {
                let first = message(&inputs[..4], block);
                let second = message(&inputs[4..], block);
                let m: [P; 16] = std::array::from_fn(|k| (first[k], second[k]));
                let mut v = [
                    h[0],
                    h[1],
                    h[2],
                    h[3],
                    h[4],
                    h[5],
                    h[6],
                    h[7],
                    splat(IV[0]),
                    splat(IV[1]),
                    splat(IV[2]),
                    splat(IV[3]),
                    lo,
                    hi,
                    splat(BLOCK_LEN as u32),
                    splat(block_flags(block, blocks, flags, start, end)),
                ];
                h = compress_state_rolled!(v, m);
            }
            store_cvs(&h.map(|p| p.0), &mut out[..4 * OUT_LEN]);
            store_cvs(&h.map(|p| p.1), &mut out[4 * OUT_LEN..8 * OUT_LEN]);
        }
    }

    #[target_feature(enable = "neon")]
    pub(super) fn hash_many(
        mut inputs: &[&[u8]],
        mut counter: u64,
        step: u64,
        flags: u32,
        start: u32,
        end: u32,
        mut out: &mut [u8],
    ) {
        while let Some((group, rest)) = inputs.split_first_chunk::<8>() {
            pair::hash8(group, counter, step, flags, start, end, out);
            counter += 8 * step;
            inputs = rest;
            out = &mut out[8 * OUT_LEN..];
        }
        // A tail of two or more still goes through a vector kernel, its spare lanes repeating the last input: one
        // pass of four or eight lanes costs less than that many single-lane chunks in a row.
        if let [.., last] = inputs
            && inputs.len() >= 2
        {
            let mut padded = [*last; 8];
            padded[..inputs.len()].copy_from_slice(inputs);
            let mut lanes_out = [0u8; 8 * OUT_LEN];
            if inputs.len() > 4 {
                pair::hash8(&padded, counter, step, flags, start, end, &mut lanes_out);
            } else {
                hash4(padded.first_chunk().unwrap(), counter, step, flags, start, end, &mut lanes_out);
            }
            out[..inputs.len() * OUT_LEN].copy_from_slice(&lanes_out[..inputs.len() * OUT_LEN]);
            return;
        }
        super::hash_many_one_by_one(Backend::Neon, inputs, counter, step, flags, start, end, out);
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use std::arch::x86_64::{__m128i, _mm_loadu_si128, _mm_storeu_si128};

    #[inline]
    fn load128(bytes: &[u8]) -> __m128i {
        let bytes: &[u8; 16] = bytes.try_into().unwrap();
        // SAFETY: reads exactly the 16 bytes of `bytes`; loadu has no alignment requirement and SSE2 is baseline on x86-64.
        unsafe { _mm_loadu_si128(bytes.as_ptr().cast()) }
    }

    #[inline]
    fn store128(v: __m128i, out: &mut [u8]) {
        let out: &mut [u8; 16] = out.try_into().unwrap();
        // SAFETY: writes exactly the 16 bytes of `out`; storeu has no alignment requirement.
        unsafe { _mm_storeu_si128(out.as_mut_ptr().cast(), v) }
    }

    pub(super) mod sse41 {
        use super::super::{BLOCK_LEN, Backend, IV, MSG_SCHEDULE, OUT_LEN, block_flags};
        use super::{load128, store128};
        use std::arch::x86_64::{
            __m128i, _mm_add_epi32, _mm_blend_epi16, _mm_castps_si128, _mm_castsi128_ps, _mm_or_si128, _mm_set1_epi32,
            _mm_setr_epi8, _mm_setr_epi32, _mm_setzero_si128, _mm_shuffle_epi8, _mm_shuffle_epi32, _mm_shuffle_ps,
            _mm_slli_epi32, _mm_srli_epi32, _mm_unpackhi_epi32, _mm_unpackhi_epi64, _mm_unpacklo_epi32,
            _mm_unpacklo_epi64, _mm_xor_si128,
        };

        pub(in super::super) const DEGREE: usize = 4;

        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn add(a: __m128i, b: __m128i) -> __m128i {
            _mm_add_epi32(a, b)
        }
        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn xor(a: __m128i, b: __m128i) -> __m128i {
            _mm_xor_si128(a, b)
        }
        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn rot16(a: __m128i) -> __m128i {
            _mm_shuffle_epi8(a, _mm_setr_epi8(2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9, 14, 15, 12, 13))
        }
        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn rot12(a: __m128i) -> __m128i {
            _mm_or_si128(_mm_srli_epi32::<12>(a), _mm_slli_epi32::<20>(a))
        }
        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn rot8(a: __m128i) -> __m128i {
            _mm_shuffle_epi8(a, _mm_setr_epi8(1, 2, 3, 0, 5, 6, 7, 4, 9, 10, 11, 8, 13, 14, 15, 12))
        }
        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn rot7(a: __m128i) -> __m128i {
            _mm_or_si128(_mm_srli_epi32::<7>(a), _mm_slli_epi32::<25>(a))
        }

        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn transpose(a: __m128i, b: __m128i, c: __m128i, d: __m128i) -> [__m128i; 4] {
            let ab01 = _mm_unpacklo_epi32(a, b);
            let ab23 = _mm_unpackhi_epi32(a, b);
            let cd01 = _mm_unpacklo_epi32(c, d);
            let cd23 = _mm_unpackhi_epi32(c, d);
            [
                _mm_unpacklo_epi64(ab01, cd01),
                _mm_unpackhi_epi64(ab01, cd01),
                _mm_unpacklo_epi64(ab23, cd23),
                _mm_unpackhi_epi64(ab23, cd23),
            ]
        }

        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn g1(r: &mut [__m128i; 4], m: __m128i) {
            r[0] = add(add(r[0], m), r[1]);
            r[3] = rot16(xor(r[3], r[0]));
            r[2] = add(r[2], r[3]);
            r[1] = rot12(xor(r[1], r[2]));
        }

        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn g2(r: &mut [__m128i; 4], m: __m128i) {
            r[0] = add(add(r[0], m), r[1]);
            r[3] = rot8(xor(r[3], r[0]));
            r[2] = add(r[2], r[3]);
            r[1] = rot7(xor(r[1], r[2]));
        }

        // Row 1 stays put while rows 0, 2 and 3 rotate; the message shuffles below account for it.
        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn diagonalize(r: &mut [__m128i; 4]) {
            r[0] = _mm_shuffle_epi32::<0b10_01_00_11>(r[0]);
            r[3] = _mm_shuffle_epi32::<0b01_00_11_10>(r[3]);
            r[2] = _mm_shuffle_epi32::<0b00_11_10_01>(r[2]);
        }

        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn undiagonalize(r: &mut [__m128i; 4]) {
            r[0] = _mm_shuffle_epi32::<0b00_11_10_01>(r[0]);
            r[3] = _mm_shuffle_epi32::<0b01_00_11_10>(r[3]);
            r[2] = _mm_shuffle_epi32::<0b10_01_00_11>(r[2]);
        }

        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn shuffle2<const MASK: i32>(a: __m128i, b: __m128i) -> __m128i {
            _mm_castps_si128(_mm_shuffle_ps::<MASK>(_mm_castsi128_ps(a), _mm_castsi128_ps(b)))
        }

        /// The row-wise compression: one block per call, the four columns (then diagonals) in the four lanes.
        #[inline]
        #[target_feature(enable = "sse4.1")]
        fn compress(cv: [u32; 8], block: &[u8; BLOCK_LEN], block_len: u32, counter: u64, flags: u32) -> [u32; 8] {
            let mut r = [
                _mm_setr_epi32(cv[0] as i32, cv[1] as i32, cv[2] as i32, cv[3] as i32),
                _mm_setr_epi32(cv[4] as i32, cv[5] as i32, cv[6] as i32, cv[7] as i32),
                _mm_setr_epi32(IV[0] as i32, IV[1] as i32, IV[2] as i32, IV[3] as i32),
                _mm_setr_epi32(counter as i32, (counter >> 32) as i32, block_len as i32, flags as i32),
            ];
            let mut m0 = load128(&block[0..16]);
            let mut m1 = load128(&block[16..32]);
            let mut m2 = load128(&block[32..48]);
            let mut m3 = load128(&block[48..64]);

            let mut t0 = shuffle2::<0b10_00_10_00>(m0, m1);
            g1(&mut r, t0);
            let mut t1 = shuffle2::<0b11_01_11_01>(m0, m1);
            g2(&mut r, t1);
            diagonalize(&mut r);
            let mut t2 = _mm_shuffle_epi32::<0b10_01_00_11>(shuffle2::<0b10_00_10_00>(m2, m3));
            g1(&mut r, t2);
            let mut t3 = _mm_shuffle_epi32::<0b10_01_00_11>(shuffle2::<0b11_01_11_01>(m2, m3));
            g2(&mut r, t3);
            undiagonalize(&mut r);

            for _ in 1..7 {
                (m0, m1, m2, m3) = (t0, t1, t2, t3);
                t0 = _mm_shuffle_epi32::<0b00_11_10_01>(shuffle2::<0b11_01_01_10>(m0, m1));
                g1(&mut r, t0);
                t1 = _mm_blend_epi16::<0xCC>(
                    _mm_shuffle_epi32::<0b00_00_11_11>(m0),
                    shuffle2::<0b11_11_10_10>(m2, m3),
                );
                g2(&mut r, t1);
                diagonalize(&mut r);
                t2 = _mm_shuffle_epi32::<0b01_11_10_00>(_mm_blend_epi16::<0xC0>(_mm_unpacklo_epi64(m3, m1), m2));
                g1(&mut r, t2);
                t3 = _mm_shuffle_epi32::<0b00_01_11_10>(_mm_unpacklo_epi32(m2, _mm_unpackhi_epi32(m1, m3)));
                g2(&mut r, t3);
                undiagonalize(&mut r);
            }

            let mut out = [0u8; 32];
            store128(xor(r[0], r[2]), &mut out[..16]);
            store128(xor(r[1], r[3]), &mut out[16..]);
            std::array::from_fn(|i| u32::from_le_bytes(out[4 * i..4 * i + 4].try_into().unwrap()))
        }

        /// As `portable::compress_blocks`.
        #[target_feature(enable = "sse4.1")]
        pub(in super::super) fn compress_blocks(
            mut cv: [u32; 8],
            blocks: &[[u8; BLOCK_LEN]],
            last: &[u8; BLOCK_LEN],
            last_len: u32,
            counter: u64,
            flags: u32,
            start: u32,
            end: u32,
        ) -> [u32; 8] {
            let count = blocks.len() + 1;
            for index in 0..count {
                let (block, len) = blocks.get(index).map_or((last, last_len), |block| (block, BLOCK_LEN as u32));
                cv = compress(cv, block, len, counter, block_flags(index, count, flags, start, end));
            }
            cv
        }

        #[target_feature(enable = "sse4.1")]
        fn hash4(inputs: &[&[u8]; DEGREE], counter: u64, step: u64, flags: u32, start: u32, end: u32, out: &mut [u8]) {
            let c: [u64; DEGREE] = std::array::from_fn(|i| counter + step * i as u64);
            let lo = _mm_setr_epi32(c[0] as i32, c[1] as i32, c[2] as i32, c[3] as i32);
            let hi = _mm_setr_epi32((c[0] >> 32) as i32, (c[1] >> 32) as i32, (c[2] >> 32) as i32, (c[3] >> 32) as i32);
            let mut h = IV.map(|w| _mm_set1_epi32(w as i32));
            let blocks = inputs[0].len() / BLOCK_LEN;
            for block in 0..blocks {
                let mut m = [_mm_setzero_si128(); 16];
                for quarter in 0..4 {
                    let at = block * BLOCK_LEN + 16 * quarter;
                    let t = transpose(
                        load128(&inputs[0][at..at + 16]),
                        load128(&inputs[1][at..at + 16]),
                        load128(&inputs[2][at..at + 16]),
                        load128(&inputs[3][at..at + 16]),
                    );
                    m[4 * quarter..4 * quarter + 4].copy_from_slice(&t);
                }
                let mut v = [
                    h[0],
                    h[1],
                    h[2],
                    h[3],
                    h[4],
                    h[5],
                    h[6],
                    h[7],
                    _mm_set1_epi32(IV[0] as i32),
                    _mm_set1_epi32(IV[1] as i32),
                    _mm_set1_epi32(IV[2] as i32),
                    _mm_set1_epi32(IV[3] as i32),
                    lo,
                    hi,
                    _mm_set1_epi32(BLOCK_LEN as i32),
                    _mm_set1_epi32(block_flags(block, blocks, flags, start, end) as i32),
                ];
                h = compress_state!(v, m);
            }
            let low = transpose(h[0], h[1], h[2], h[3]);
            let high = transpose(h[4], h[5], h[6], h[7]);
            for lane in 0..DEGREE {
                store128(low[lane], &mut out[lane * OUT_LEN..lane * OUT_LEN + 16]);
                store128(high[lane], &mut out[lane * OUT_LEN + 16..(lane + 1) * OUT_LEN]);
            }
        }

        #[target_feature(enable = "sse4.1")]
        pub(in super::super) fn hash_many(
            mut inputs: &[&[u8]],
            mut counter: u64,
            step: u64,
            flags: u32,
            start: u32,
            end: u32,
            mut out: &mut [u8],
        ) {
            while let Some((group, rest)) = inputs.split_first_chunk::<DEGREE>() {
                hash4(group, counter, step, flags, start, end, out);
                counter += DEGREE as u64 * step;
                inputs = rest;
                out = &mut out[DEGREE * OUT_LEN..];
            }
            super::super::hash_many_one_by_one(Backend::Sse41, inputs, counter, step, flags, start, end, out);
        }
    }

    pub(super) mod avx2 {
        use super::super::{BLOCK_LEN, IV, MSG_SCHEDULE, OUT_LEN, block_flags};
        use super::sse41;
        use std::arch::x86_64::{
            __m256i, _mm256_add_epi32, _mm256_loadu_si256, _mm256_or_si256, _mm256_permute2x128_si256,
            _mm256_set1_epi32, _mm256_setr_epi8, _mm256_setr_epi32, _mm256_shuffle_epi8, _mm256_slli_epi32,
            _mm256_srli_epi32, _mm256_storeu_si256, _mm256_unpackhi_epi32, _mm256_unpackhi_epi64,
            _mm256_unpacklo_epi32, _mm256_unpacklo_epi64, _mm256_xor_si256,
        };

        pub(in super::super) const DEGREE: usize = 8;

        #[inline]
        #[target_feature(enable = "avx2")]
        fn add(a: __m256i, b: __m256i) -> __m256i {
            _mm256_add_epi32(a, b)
        }
        #[inline]
        #[target_feature(enable = "avx2")]
        fn xor(a: __m256i, b: __m256i) -> __m256i {
            _mm256_xor_si256(a, b)
        }
        #[inline]
        #[target_feature(enable = "avx2")]
        fn rot16(a: __m256i) -> __m256i {
            _mm256_shuffle_epi8(
                a,
                _mm256_setr_epi8(
                    2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9, 14, 15, 12, 13, 2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9, 14, 15,
                    12, 13,
                ),
            )
        }
        #[inline]
        #[target_feature(enable = "avx2")]
        fn rot12(a: __m256i) -> __m256i {
            _mm256_or_si256(_mm256_srli_epi32::<12>(a), _mm256_slli_epi32::<20>(a))
        }
        #[inline]
        #[target_feature(enable = "avx2")]
        fn rot8(a: __m256i) -> __m256i {
            _mm256_shuffle_epi8(
                a,
                _mm256_setr_epi8(
                    1, 2, 3, 0, 5, 6, 7, 4, 9, 10, 11, 8, 13, 14, 15, 12, 1, 2, 3, 0, 5, 6, 7, 4, 9, 10, 11, 8, 13, 14,
                    15, 12,
                ),
            )
        }
        #[inline]
        #[target_feature(enable = "avx2")]
        fn rot7(a: __m256i) -> __m256i {
            _mm256_or_si256(_mm256_srli_epi32::<7>(a), _mm256_slli_epi32::<25>(a))
        }

        #[inline]
        #[target_feature(enable = "avx2")]
        fn load256(bytes: &[u8]) -> __m256i {
            let bytes: &[u8; 32] = bytes.try_into().unwrap();
            // SAFETY: reads exactly the 32 bytes of `bytes`; loadu has no alignment requirement.
            unsafe { _mm256_loadu_si256(bytes.as_ptr().cast()) }
        }

        #[inline]
        #[target_feature(enable = "avx2")]
        fn store256(v: __m256i, out: &mut [u8]) {
            let out: &mut [u8; 32] = out.try_into().unwrap();
            // SAFETY: writes exactly the 32 bytes of `out`; storeu has no alignment requirement.
            unsafe { _mm256_storeu_si256(out.as_mut_ptr().cast(), v) }
        }

        /// `rows[i]` holds word `k` of input `i` in lane `k`; the result holds it in vector `k`, lane `i`.
        #[inline]
        #[target_feature(enable = "avx2")]
        fn transpose(rows: [__m256i; 8]) -> [__m256i; 8] {
            let ab0145 = _mm256_unpacklo_epi32(rows[0], rows[1]);
            let ab2367 = _mm256_unpackhi_epi32(rows[0], rows[1]);
            let cd0145 = _mm256_unpacklo_epi32(rows[2], rows[3]);
            let cd2367 = _mm256_unpackhi_epi32(rows[2], rows[3]);
            let ef0145 = _mm256_unpacklo_epi32(rows[4], rows[5]);
            let ef2367 = _mm256_unpackhi_epi32(rows[4], rows[5]);
            let gh0145 = _mm256_unpacklo_epi32(rows[6], rows[7]);
            let gh2367 = _mm256_unpackhi_epi32(rows[6], rows[7]);
            let abcd04 = _mm256_unpacklo_epi64(ab0145, cd0145);
            let abcd15 = _mm256_unpackhi_epi64(ab0145, cd0145);
            let abcd26 = _mm256_unpacklo_epi64(ab2367, cd2367);
            let abcd37 = _mm256_unpackhi_epi64(ab2367, cd2367);
            let efgh04 = _mm256_unpacklo_epi64(ef0145, gh0145);
            let efgh15 = _mm256_unpackhi_epi64(ef0145, gh0145);
            let efgh26 = _mm256_unpacklo_epi64(ef2367, gh2367);
            let efgh37 = _mm256_unpackhi_epi64(ef2367, gh2367);
            [
                _mm256_permute2x128_si256::<0x20>(abcd04, efgh04),
                _mm256_permute2x128_si256::<0x20>(abcd15, efgh15),
                _mm256_permute2x128_si256::<0x20>(abcd26, efgh26),
                _mm256_permute2x128_si256::<0x20>(abcd37, efgh37),
                _mm256_permute2x128_si256::<0x31>(abcd04, efgh04),
                _mm256_permute2x128_si256::<0x31>(abcd15, efgh15),
                _mm256_permute2x128_si256::<0x31>(abcd26, efgh26),
                _mm256_permute2x128_si256::<0x31>(abcd37, efgh37),
            ]
        }

        #[target_feature(enable = "avx2")]
        fn hash8(inputs: &[&[u8]; DEGREE], counter: u64, step: u64, flags: u32, start: u32, end: u32, out: &mut [u8]) {
            let c: [u64; DEGREE] = std::array::from_fn(|i| counter + step * i as u64);
            let lo = _mm256_setr_epi32(
                c[0] as i32,
                c[1] as i32,
                c[2] as i32,
                c[3] as i32,
                c[4] as i32,
                c[5] as i32,
                c[6] as i32,
                c[7] as i32,
            );
            let hi = _mm256_setr_epi32(
                (c[0] >> 32) as i32,
                (c[1] >> 32) as i32,
                (c[2] >> 32) as i32,
                (c[3] >> 32) as i32,
                (c[4] >> 32) as i32,
                (c[5] >> 32) as i32,
                (c[6] >> 32) as i32,
                (c[7] >> 32) as i32,
            );
            let mut h = IV.map(|w| _mm256_set1_epi32(w as i32));
            let blocks = inputs[0].len() / BLOCK_LEN;
            for block in 0..blocks {
                let at = block * BLOCK_LEN;
                let first = transpose(inputs.map(|input| load256(&input[at..at + 32])));
                let second = transpose(inputs.map(|input| load256(&input[at + 32..at + 64])));
                let m: [__m256i; 16] = std::array::from_fn(|i| if i < 8 { first[i] } else { second[i - 8] });
                let mut v = [
                    h[0],
                    h[1],
                    h[2],
                    h[3],
                    h[4],
                    h[5],
                    h[6],
                    h[7],
                    _mm256_set1_epi32(IV[0] as i32),
                    _mm256_set1_epi32(IV[1] as i32),
                    _mm256_set1_epi32(IV[2] as i32),
                    _mm256_set1_epi32(IV[3] as i32),
                    lo,
                    hi,
                    _mm256_set1_epi32(BLOCK_LEN as i32),
                    _mm256_set1_epi32(block_flags(block, blocks, flags, start, end) as i32),
                ];
                h = compress_state!(v, m);
            }
            for (lane, cv) in transpose(h).into_iter().enumerate() {
                store256(cv, &mut out[lane * OUT_LEN..(lane + 1) * OUT_LEN]);
            }
        }

        #[target_feature(enable = "avx2")]
        pub(in super::super) fn hash_many(
            mut inputs: &[&[u8]],
            mut counter: u64,
            step: u64,
            flags: u32,
            start: u32,
            end: u32,
            mut out: &mut [u8],
        ) {
            while let Some((group, rest)) = inputs.split_first_chunk::<DEGREE>() {
                hash8(group, counter, step, flags, start, end, out);
                counter += DEGREE as u64 * step;
                inputs = rest;
                out = &mut out[DEGREE * OUT_LEN..];
            }
            sse41::hash_many(inputs, counter, step, flags, start, end, out);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    #[cfg_attr(any(target_arch = "aarch64", target_feature = "avx2"), allow(dead_code))]
    Portable,
    #[cfg(target_arch = "aarch64")]
    Neon,
    #[cfg(target_arch = "x86_64")]
    Sse41,
    #[cfg(target_arch = "x86_64")]
    Avx2,
}

#[cfg(all(target_arch = "x86_64", not(target_feature = "avx2")))]
static X86_BACKEND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

impl Backend {
    #[inline]
    fn detect() -> Self {
        #[cfg(target_arch = "aarch64")]
        {
            Backend::Neon
        }
        #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
        {
            Backend::Avx2
        }
        #[cfg(all(target_arch = "x86_64", not(target_feature = "avx2")))]
        {
            use std::sync::atomic::Ordering::Relaxed;
            match X86_BACKEND.load(Relaxed) {
                1 => Backend::Portable,
                2 => Backend::Sse41,
                3 => Backend::Avx2,
                _ => {
                    let found = if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("sse4.1") {
                        Backend::Avx2
                    } else if is_x86_feature_detected!("sse4.1") {
                        Backend::Sse41
                    } else {
                        Backend::Portable
                    };
                    let code = match found {
                        Backend::Portable => 1,
                        Backend::Sse41 => 2,
                        Backend::Avx2 => 3,
                    };
                    X86_BACKEND.store(code, Relaxed);
                    found
                }
            }
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            Backend::Portable
        }
    }

    fn degree(self) -> usize {
        match self {
            Backend::Portable => 1,
            #[cfg(target_arch = "aarch64")]
            Backend::Neon => neon::DEGREE,
            #[cfg(target_arch = "x86_64")]
            Backend::Sse41 => x86::sse41::DEGREE,
            #[cfg(target_arch = "x86_64")]
            Backend::Avx2 => x86::avx2::DEGREE,
        }
    }

    /// Compresses `blocks` and then `last` (`last_len` bytes of it), in order: `start` flags on the first, `end`
    /// flags on `last`.
    #[inline]
    fn compress_blocks(
        self,
        cv: [u32; 8],
        blocks: &[[u8; BLOCK_LEN]],
        last: &[u8; BLOCK_LEN],
        last_len: u32,
        counter: u64,
        flags: u32,
        start: u32,
        end: u32,
    ) -> [u32; 8] {
        match self {
            // SAFETY: Sse41 and Avx2 are only chosen when SSE4.1 is available (see `detect`).
            #[cfg(target_arch = "x86_64")]
            Backend::Sse41 | Backend::Avx2 => unsafe {
                x86::sse41::compress_blocks(cv, blocks, last, last_len, counter, flags, start, end)
            },
            _ => portable::compress_blocks(cv, blocks, last, last_len, counter, flags, start, end),
        }
    }

    #[inline]
    fn compress(self, cv: [u32; 8], block: &[u8; BLOCK_LEN], block_len: u32, counter: u64, flags: u32) -> [u32; 8] {
        self.compress_blocks(cv, &[], block, block_len, counter, flags, 0, 0)
    }

    /// Hashes equal-length runs of whole blocks (chunks or parent nodes) into `out`, 32 bytes each. Input `i` uses
    /// counter `counter + i * step`.
    fn hash_many(self, inputs: &[&[u8]], counter: u64, step: u64, flags: u32, start: u32, end: u32, out: &mut [u8]) {
        match self {
            Backend::Portable => hash_many_one_by_one(self, inputs, counter, step, flags, start, end, out),
            // SAFETY: NEON is part of every aarch64 target's baseline.
            #[cfg(target_arch = "aarch64")]
            Backend::Neon => unsafe { neon::hash_many(inputs, counter, step, flags, start, end, out) },
            // SAFETY: chosen only after `is_x86_feature_detected!("sse4.1")` succeeded.
            #[cfg(target_arch = "x86_64")]
            Backend::Sse41 => unsafe { x86::sse41::hash_many(inputs, counter, step, flags, start, end, out) },
            // SAFETY: chosen only when AVX2 (which implies SSE4.1) is enabled at compile time or was detected.
            #[cfg(target_arch = "x86_64")]
            Backend::Avx2 => unsafe { x86::avx2::hash_many(inputs, counter, step, flags, start, end, out) },
        }
    }
}

fn hash_many_one_by_one(
    backend: Backend,
    inputs: &[&[u8]],
    mut counter: u64,
    step: u64,
    flags: u32,
    start: u32,
    end: u32,
    out: &mut [u8],
) {
    for (input, out) in inputs.iter().zip(out.as_chunks_mut::<OUT_LEN>().0) {
        let (last, blocks) = input.as_chunks::<BLOCK_LEN>().0.split_last().unwrap();
        *out = cv_bytes(&backend.compress_blocks(IV, blocks, last, BLOCK_LEN as u32, counter, flags, start, end));
        counter += step;
    }
}

#[inline]
fn cv_bytes(cv: &[u32; 8]) -> [u8; OUT_LEN] {
    let mut out = [0u8; OUT_LEN];
    for (bytes, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(cv) {
        *bytes = word.to_le_bytes();
    }
    out
}

/// The last compression of a node, kept back until it is known whether that node is the root.
struct Output {
    cv: [u32; 8],
    block: [u8; BLOCK_LEN],
    block_len: u32,
    counter: u64,
    flags: u32,
}

impl Output {
    fn chaining_value(&self, backend: Backend) -> [u8; OUT_LEN] {
        cv_bytes(&backend.compress(self.cv, &self.block, self.block_len, self.counter, self.flags))
    }

    fn root_hash(&self, backend: Backend) -> [u8; OUT_LEN] {
        cv_bytes(&backend.compress(self.cv, &self.block, self.block_len, 0, self.flags | ROOT))
    }
}

fn parent_output(left: &[u8; OUT_LEN], right: &[u8; OUT_LEN]) -> Output {
    let mut block = [0u8; BLOCK_LEN];
    block[..OUT_LEN].copy_from_slice(left);
    block[OUT_LEN..].copy_from_slice(right);
    Output { cv: IV, block, block_len: BLOCK_LEN as u32, counter: 0, flags: PARENT }
}

/// Splits a chunk of at most `CHUNK_LEN` bytes into its whole blocks before the last and the last block, padded.
fn split_chunk(input: &[u8]) -> (&[[u8; BLOCK_LEN]], [u8; BLOCK_LEN], u32) {
    let full = input.len().saturating_sub(1) / BLOCK_LEN;
    let (blocks, tail) = input.split_at(full * BLOCK_LEN);
    let mut last = [0u8; BLOCK_LEN];
    last[..tail.len()].copy_from_slice(tail);
    (blocks.as_chunks().0, last, tail.len() as u32)
}

/// The chaining value of a non-root chunk of at most `CHUNK_LEN` bytes.
fn chunk_cv(backend: Backend, input: &[u8], counter: u64) -> [u8; OUT_LEN] {
    let (blocks, last, last_len) = split_chunk(input);
    cv_bytes(&backend.compress_blocks(IV, blocks, &last, last_len, counter, 0, CHUNK_START, CHUNK_END))
}

fn left_subtree_len(input_len: usize) -> usize {
    let full_chunks = (input_len - 1) / CHUNK_LEN;
    (1usize << full_chunks.ilog2()) * CHUNK_LEN
}

fn compress_chunks_parallel(backend: Backend, input: &[u8], chunk_counter: u64, out: &mut [u8]) -> usize {
    let (chunks, remainder) = input.as_chunks::<CHUNK_LEN>();
    let mut refs: [&[u8]; MAX_DEGREE] = [&[]; MAX_DEGREE];
    for (slot, chunk) in refs.iter_mut().zip(chunks) {
        *slot = chunk;
    }
    let count = chunks.len();
    backend.hash_many(&refs[..count], chunk_counter, 1, 0, CHUNK_START, CHUNK_END, out);
    if remainder.is_empty() {
        return count;
    }
    let cv = chunk_cv(backend, remainder, chunk_counter + count as u64);
    out[count * OUT_LEN..(count + 1) * OUT_LEN].copy_from_slice(&cv);
    count + 1
}

fn compress_parents_parallel(backend: Backend, child_cvs: &[u8], out: &mut [u8]) -> usize {
    let (parents, remainder) = child_cvs.as_chunks::<BLOCK_LEN>();
    let mut refs: [&[u8]; MAX_DEGREE_OR_2] = [&[]; MAX_DEGREE_OR_2];
    for (slot, parent) in refs.iter_mut().zip(parents) {
        *slot = parent;
    }
    let count = parents.len();
    backend.hash_many(&refs[..count], 0, 0, PARENT, 0, 0, out);
    if remainder.is_empty() {
        return count;
    }
    out[count * OUT_LEN..(count + 1) * OUT_LEN].copy_from_slice(remainder);
    count + 1
}

/// Hashes a whole subtree (`input` starts on a power-of-two chunk boundary) down to at most `degree` chaining
/// values, so the parents above them can still be compressed `degree` at a time.
fn compress_subtree_wide(backend: Backend, input: &[u8], chunk_counter: u64, out: &mut [u8]) -> usize {
    let degree = backend.degree();
    if input.len() <= degree * CHUNK_LEN {
        return compress_chunks_parallel(backend, input, chunk_counter, out);
    }
    let (left, right) = input.split_at(left_subtree_len(input.len()));
    let right_counter = chunk_counter + (left.len() / CHUNK_LEN) as u64;
    let mut cvs = [0u8; 2 * MAX_DEGREE_OR_2 * OUT_LEN];
    let left_width = if left.len() == CHUNK_LEN { 1 } else { degree.max(2) };
    let (left_out, right_out) = cvs.split_at_mut(left_width * OUT_LEN);
    let left_n = compress_subtree_wide(backend, left, chunk_counter, left_out);
    let right_n = compress_subtree_wide(backend, right, right_counter, right_out);
    if left_n == 1 {
        out[..2 * OUT_LEN].copy_from_slice(&cvs[..2 * OUT_LEN]);
        return 2;
    }
    compress_parents_parallel(backend, &cvs[..(left_n + right_n) * OUT_LEN], out)
}

fn compress_subtree_to_parent_node(backend: Backend, input: &[u8], chunk_counter: u64) -> [u8; BLOCK_LEN] {
    let mut cvs = [0u8; MAX_DEGREE_OR_2 * OUT_LEN];
    let mut count = compress_subtree_wide(backend, input, chunk_counter, &mut cvs);
    let mut next = [0u8; MAX_DEGREE_OR_2 * OUT_LEN / 2];
    while count > 2 {
        count = compress_parents_parallel(backend, &cvs[..count * OUT_LEN], &mut next);
        cvs[..count * OUT_LEN].copy_from_slice(&next[..count * OUT_LEN]);
    }
    *cvs.first_chunk().unwrap()
}

fn hash_with(backend: Backend, input: &[u8]) -> [u8; OUT_LEN] {
    if input.len() <= CHUNK_LEN {
        let (blocks, last, last_len) = split_chunk(input);
        return cv_bytes(&backend.compress_blocks(IV, blocks, &last, last_len, 0, 0, CHUNK_START, CHUNK_END | ROOT));
    }
    let block = compress_subtree_to_parent_node(backend, input, 0);
    Output { cv: IV, block, block_len: BLOCK_LEN as u32, counter: 0, flags: PARENT }.root_hash(backend)
}

/// The BLAKE3 hash of `input`.
pub fn hash(input: &[u8]) -> [u8; OUT_LEN] {
    hash_with(Backend::detect(), input)
}

#[derive(Clone)]
struct ChunkState {
    cv: [u32; 8],
    counter: u64,
    buf: [u8; BLOCK_LEN],
    buf_len: u8,
    blocks_compressed: u8,
}

impl ChunkState {
    fn new(counter: u64) -> Self {
        Self { cv: IV, counter, buf: [0; BLOCK_LEN], buf_len: 0, blocks_compressed: 0 }
    }

    fn len(&self) -> usize {
        BLOCK_LEN * self.blocks_compressed as usize + self.buf_len as usize
    }

    fn start_flag(&self) -> u32 {
        if self.blocks_compressed == 0 { CHUNK_START } else { 0 }
    }

    /// Never compresses the newest block: it may be the chunk's last, which needs `CHUNK_END`.
    fn update(&mut self, backend: Backend, mut input: &[u8]) {
        if self.buf_len > 0 {
            let take = (BLOCK_LEN - self.buf_len as usize).min(input.len());
            self.buf[self.buf_len as usize..self.buf_len as usize + take].copy_from_slice(&input[..take]);
            self.buf_len += take as u8;
            input = &input[take..];
            if input.is_empty() {
                return;
            }
            self.cv = backend.compress(self.cv, &self.buf, BLOCK_LEN as u32, self.counter, self.start_flag());
            self.blocks_compressed += 1;
            self.buf_len = 0;
        }
        let full = input.len().saturating_sub(1) / BLOCK_LEN;
        if full > 0 {
            let (blocks, rest) = input.split_at(full * BLOCK_LEN);
            let start = self.start_flag();
            let (last, blocks) = blocks.as_chunks().0.split_last().unwrap();
            self.cv = backend.compress_blocks(self.cv, blocks, last, BLOCK_LEN as u32, self.counter, 0, start, 0);
            self.blocks_compressed += full as u8;
            input = rest;
        }
        self.buf[..input.len()].copy_from_slice(input);
        self.buf_len = input.len() as u8;
    }

    fn output(&self) -> Output {
        let mut block = [0u8; BLOCK_LEN];
        block[..self.buf_len as usize].copy_from_slice(&self.buf[..self.buf_len as usize]);
        Output {
            cv: self.cv,
            block,
            block_len: u32::from(self.buf_len),
            counter: self.counter,
            flags: self.start_flag() | CHUNK_END,
        }
    }
}

/// Incremental BLAKE3; any split of the input into `update` calls gives the same digest as `hash`.
#[derive(Clone)]
pub struct Hasher {
    backend: Backend,
    chunk: ChunkState,
    stack: [[u8; OUT_LEN]; MAX_DEPTH + 1],
    stack_len: usize,
}

impl Default for Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Hasher {
    pub fn new() -> Self {
        Self::with_backend(Backend::detect())
    }

    fn with_backend(backend: Backend) -> Self {
        Self { backend, chunk: ChunkState::new(0), stack: [[0; OUT_LEN]; MAX_DEPTH + 1], stack_len: 0 }
    }

    /// Merges completed subtrees, but leaves the newest one unmerged: until more input arrives it may be the root's child.
    fn merge_stack(&mut self, total_chunks: u64) {
        let keep = total_chunks.count_ones() as usize;
        while self.stack_len > keep {
            let right = self.stack[self.stack_len - 1];
            let left = self.stack[self.stack_len - 2];
            self.stack_len -= 1;
            self.stack[self.stack_len - 1] = parent_output(&left, &right).chaining_value(self.backend);
        }
    }

    fn push(&mut self, cv: [u8; OUT_LEN], chunk_counter: u64) {
        self.merge_stack(chunk_counter);
        self.stack[self.stack_len] = cv;
        self.stack_len += 1;
    }

    pub fn update(&mut self, mut input: &[u8]) -> &mut Self {
        let backend = self.backend;
        if self.chunk.len() > 0 {
            let take = (CHUNK_LEN - self.chunk.len()).min(input.len());
            self.chunk.update(backend, &input[..take]);
            input = &input[take..];
            if input.is_empty() {
                return self;
            }
            let cv = self.chunk.output().chaining_value(backend);
            let counter = self.chunk.counter;
            self.push(cv, counter);
            self.chunk = ChunkState::new(counter + 1);
        }
        while input.len() > CHUNK_LEN {
            let counter = self.chunk.counter;
            let mut subtree_len = 1usize << input.len().ilog2();
            while ((subtree_len - 1) as u64) & (counter * CHUNK_LEN as u64) != 0 {
                subtree_len /= 2;
            }
            let subtree_chunks = (subtree_len / CHUNK_LEN) as u64;
            if subtree_len <= CHUNK_LEN {
                let cv = chunk_cv(backend, &input[..subtree_len], counter);
                self.push(cv, counter);
            } else {
                let pair = compress_subtree_to_parent_node(backend, &input[..subtree_len], counter);
                let (left, right) = pair.split_at(OUT_LEN);
                self.push(left.try_into().unwrap(), counter);
                self.push(right.try_into().unwrap(), counter + subtree_chunks / 2);
            }
            self.chunk.counter += subtree_chunks;
            input = &input[subtree_len..];
        }
        if !input.is_empty() {
            self.chunk.update(backend, input);
            self.merge_stack(self.chunk.counter);
        }
        self
    }

    pub fn finalize(&self) -> [u8; OUT_LEN] {
        let backend = self.backend;
        if self.stack_len == 0 {
            return self.chunk.output().root_hash(backend);
        }
        let mut remaining = self.stack_len;
        let mut output = if self.chunk.len() > 0 {
            self.chunk.output()
        } else {
            remaining -= 2;
            parent_output(&self.stack[remaining], &self.stack[remaining + 1])
        };
        while remaining > 0 {
            remaining -= 1;
            output = parent_output(&self.stack[remaining], &output.chaining_value(backend));
        }
        output.root_hash(backend)
    }
}

#[cfg(test)]
mod tests {
    use super::{Backend, Hasher, hash, hash_with};
    use crate::util::hex;
    use crate::util::prop::check;

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    /// From test_vectors.json in the BLAKE3 reference repository (hash mode, first 32 bytes of the extended output).
    const OFFICIAL: &[(usize, &str)] = &[
        (0, "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"),
        (1, "2d3adedff11b61f14c886e35afa036736dcd87a74d27b5c1510225d0f592e213"),
        (63, "e9bc37a594daad83be9470df7f7b3798297c3d834ce80ba85d6e207627b7db7b"),
        (64, "4eed7141ea4a5cd4b788606bd23f46e212af9cacebacdc7d1f4c6dc7f2511b98"),
        (65, "de1e5fa0be70df6d2be8fffd0e99ceaa8eb6e8c93a63f2d8d1c30ecb6b263dee"),
        (1023, "10108970eeda3eb932baac1428c7a2163b0e924c9a9e25b35bba72b28f70bd11"),
        (1024, "42214739f095a406f3fc83deb889744ac00df831c10daa55189b5d121c855af7"),
        (1025, "d00278ae47eb27b34faecf67b4fe263f82d5412916c1ffd97c8cb7fb814b8444"),
        (2048, "e776b6028c7cd22a4d0ba182a8bf62205d2ef576467e838ed6f2529b85fba24a"),
        (2049, "5f4d72f40d7a5f82b15ca2b2e44b1de3c2ef86c426c95c1af0b6879522563030"),
        (3072, "b98cb0ff3623be03326b373de6b9095218513e64f1ee2edd2525c7ad1e5cffd2"),
        (3073, "7124b49501012f81cc7f11ca069ec9226cecb8a2c850cfe644e327d22d3e1cd3"),
        (4096, "015094013f57a5277b59d8475c0501042c0b642e531b0a1c8f58d2163229e969"),
        (4097, "9b4052b38f1c5fc8b1f9ff7ac7b27cd242487b3d890d15c96a1c25b8aa0fb995"),
        (5120, "9cadc15fed8b5d854562b26a9536d9707cadeda9b143978f319ab34230535833"),
        (5121, "628bd2cb2004694adaab7bbd778a25df25c47b9d4155a55f8fbd79f2fe154cff"),
        (6144, "3e2e5b74e048f3add6d21faab3f83aa44d3b2278afb83b80b3c35164ebeca205"),
        (6145, "f1323a8631446cc50536a9f705ee5cb619424d46887f3c376c695b70e0f0507f"),
        (7168, "61da957ec2499a95d6b8023e2b0e604ec7f6b50e80a9678b89d2628e99ada77a"),
        (7169, "a003fc7a51754a9b3c7fae0367ab3d782dccf28855a03d435f8cfe74605e7817"),
        (8192, "aae792484c8efe4f19e2ca7d371d8c467ffb10748d8a5a1ae579948f718a2a63"),
        (8193, "bab6c09cb8ce8cf459261398d2e7aef35700bf488116ceb94a36d0f5f1b7bc3b"),
        (16384, "f875d6646de28985646f34ee13be9a576fd515f76b5b0a26bb324735041ddde4"),
        (31744, "62b6960e1a44bcc1eb1a611a8d6235b6b4b78f32e7abc4fb4c6cdcce94895c47"),
        (102400, "bc3e3d41a1146b069abffad3c0d44860cf664390afce4d9661f7902e7943e085"),
    ];

    fn backends() -> Vec<Backend> {
        let mut all = vec![Backend::Portable, Backend::detect()];
        #[cfg(target_arch = "x86_64")]
        if is_x86_feature_detected!("sse4.1") {
            all.push(Backend::Sse41);
        }
        all.dedup();
        all
    }

    #[test]
    fn matches_the_official_test_vectors_on_every_backend() {
        for &(len, expected) in OFFICIAL {
            let input = pattern(len);
            assert_eq!(hex::encode(hash(&input)), expected, "hash, len {len}");
            for backend in backends() {
                assert_eq!(hex::encode(hash_with(backend, &input)), expected, "{backend:?} one-shot, len {len}");
                let mut hasher = Hasher::with_backend(backend);
                for piece in input.chunks(1000) {
                    hasher.update(piece);
                }
                assert_eq!(hex::encode(hasher.finalize()), expected, "{backend:?} incremental, len {len}");
            }
        }
    }

    #[test]
    fn simd_matches_portable_for_random_lengths_and_splits() {
        check(
            "blake3_simd_vs_portable",
            300,
            |g| {
                let len = g.usize(0..=70_000);
                let seed = g.u64();
                let splits = g.vec(0..=6, |g| g.usize(0..=len));
                (len, seed, splits)
            },
            |(len, seed, splits)| {
                let mut state = *seed;
                let input: Vec<u8> = (0..*len)
                    .map(|_| {
                        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                        (state >> 56) as u8
                    })
                    .collect();
                let reference = hash_with(Backend::Portable, &input);
                let mut cuts = splits.clone();
                cuts.sort_unstable();
                for backend in backends() {
                    assert_eq!(hash_with(backend, &input), reference, "{backend:?} one-shot");
                    let mut hasher = Hasher::with_backend(backend);
                    let mut at = 0;
                    for &cut in &cuts {
                        hasher.update(&input[at..cut]);
                        at = cut;
                    }
                    hasher.update(&input[at..]);
                    assert_eq!(hasher.finalize(), reference, "{backend:?} split at {cuts:?}");
                }
            },
        );
    }

    #[test]
    fn legacy_sampled_recipe_matches_one_shot_concatenation() {
        const MB: usize = 1024 * 1024;
        let body = pattern(3 * MB);
        let mut hasher = Hasher::new();
        let mut joined = Vec::new();
        for piece in [&body[..MB], &body[MB..MB + 65_536], &body[2 * MB..2 * MB + 65_536], &body[2 * MB..]] {
            hasher.update(piece);
            joined.extend_from_slice(piece);
        }
        hasher.update(&(body.len() as u64).to_le_bytes());
        joined.extend_from_slice(&(body.len() as u64).to_le_bytes());
        assert_eq!(hasher.finalize(), hash(&joined));
        assert_eq!(hasher.finalize(), hash_with(Backend::Portable, &joined));
    }
}
