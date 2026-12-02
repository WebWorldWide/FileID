//! Chroma upsampling with jpeg-decoder's filters: triangle (3:1) for 2:1 ratios, replication otherwise.

/// Horizontal 2:1. `out` holds at least `2 * input.len() + 16` samples.
pub fn h2v1(input: &[u8], scratch: &mut [u16], out: &mut [u8]) {
    let w = input.len();
    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    if w >= 8 && scratch.len() >= w + 18 && out.len() >= w * 2 + 16 {
        // SAFETY: NEON and SSE2 are baseline on their targets; the guards above bound every access `h2v1` makes.
        #[allow(unsafe_code)]
        unsafe {
            simd::h2v1(input, scratch, out)
        };
        return;
    }
    if w == 1 {
        out[0] = input[0];
        out[1] = input[0];
        return;
    }
    out[0] = input[0];
    out[1] = ((u32::from(input[0]) * 3 + u32::from(input[1]) + 2) >> 2) as u8;
    for i in 1..w - 1 {
        let s = 3 * u32::from(input[i]) + 2;
        out[i * 2] = ((s + u32::from(input[i - 1])) >> 2) as u8;
        out[i * 2 + 1] = ((s + u32::from(input[i + 1])) >> 2) as u8;
    }
    out[(w - 1) * 2] = ((u32::from(input[w - 1]) * 3 + u32::from(input[w - 2]) + 2) >> 2) as u8;
    out[(w - 1) * 2 + 1] = input[w - 1];
}

/// Vertical 2:1 between the near and far rows.
pub fn v2(near: &[u8], far: &[u8], out: &mut [u8]) {
    for ((o, &n), &f) in out.iter_mut().zip(near).zip(far) {
        *o = ((3 * u16::from(n) + u16::from(f) + 2) >> 2) as u8;
    }
}

/// Both directions 2:1; `out` holds at least `2 * near.len() + 16` samples. `scratch` holds the row of 16-bit sums with one padding entry on each side.
pub fn h2v2(near: &[u8], far: &[u8], scratch: &mut [u16], out: &mut [u8]) {
    let w = near.len();
    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    if w >= 8 && scratch.len() >= w + 18 && out.len() >= w * 2 + 16 {
        // SAFETY: NEON and SSE2 are baseline on their targets; the guards above bound every access `h2v2` makes.
        #[allow(unsafe_code)]
        unsafe {
            simd::h2v2(near, far, scratch, out)
        };
        return;
    }
    let t = &mut scratch[..w];
    for ((t, &n), &f) in t.iter_mut().zip(near).zip(far) {
        *t = 3 * u16::from(n) + u16::from(f);
    }
    if w == 1 {
        let v = ((t[0] + 2) >> 2) as u8;
        out[0] = v;
        out[1] = v;
        return;
    }
    out[0] = ((t[0] + 2) >> 2) as u8;
    for i in 1..w {
        let (t0, t1) = (t[i - 1], t[i]);
        out[i * 2 - 1] = ((3 * t0 + t1 + 8) >> 4) as u8;
        out[i * 2] = ((3 * t1 + t0 + 8) >> 4) as u8;
    }
    out[w * 2 - 1] = ((t[w - 1] + 2) >> 2) as u8;
}

/// Replication by integer factors.
pub fn replicate(input: &[u8], hf: usize, out: &mut [u8]) {
    for (chunk, &v) in out.chunks_exact_mut(hf).zip(input) {
        chunk.fill(v);
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code)]
use neon as simd;
#[cfg(target_arch = "x86_64")]
#[allow(unsafe_code)]
use sse as simd;

#[cfg(target_arch = "x86_64")]
#[allow(unsafe_code)]
mod sse {
    use core::arch::x86_64::*;

    #[inline(always)]
    unsafe fn sums(near: &[u8], far: Option<&[u8]>, t: *mut u16) {
        let w = near.len();
        unsafe {
            let zero = _mm_setzero_si128();
            let mut i = 0;
            while i < w {
                let at = i.min(w - 8);
                let n = _mm_unpacklo_epi8(_mm_loadl_epi64(near.as_ptr().add(at).cast()), zero);
                let v = match far {
                    Some(far) => {
                        let f = _mm_unpacklo_epi8(_mm_loadl_epi64(far.as_ptr().add(at).cast()), zero);
                        _mm_add_epi16(_mm_mullo_epi16(n, _mm_set1_epi16(3)), f)
                    }
                    None => n,
                };
                _mm_storeu_si128(t.add(1 + at).cast(), v);
                i += 8;
            }
            *t = *t.add(1);
            *t.add(w + 1) = *t.add(w);
        }
    }

    #[inline(always)]
    unsafe fn filter<const SH: i32>(t: *const u16, w: usize, round: i16, out: *mut u8) {
        unsafe {
            let r = _mm_set1_epi16(round);
            let mut j = 0;
            while j < w {
                let left = _mm_loadu_si128(t.add(j).cast());
                let cur = _mm_loadu_si128(t.add(j + 1).cast());
                let right = _mm_loadu_si128(t.add(j + 2).cast());
                let base = _mm_add_epi16(_mm_mullo_epi16(cur, _mm_set1_epi16(3)), r);
                let even = _mm_srli_epi16::<SH>(_mm_add_epi16(base, left));
                let odd = _mm_srli_epi16::<SH>(_mm_add_epi16(base, right));
                let bytes = _mm_unpacklo_epi8(_mm_packus_epi16(even, even), _mm_packus_epi16(odd, odd));
                _mm_storeu_si128(out.add(2 * j).cast(), bytes);
                j += 8;
            }
        }
    }

    /// # Safety
    /// `input.len() >= 8`, `scratch.len() >= input.len() + 18`, `out.len() >= 2 * input.len() + 16`.
    pub unsafe fn h2v1(input: &[u8], scratch: &mut [u16], out: &mut [u8]) {
        unsafe {
            sums(input, None, scratch.as_mut_ptr());
            filter::<2>(scratch.as_ptr(), input.len(), 2, out.as_mut_ptr());
        }
    }

    /// # Safety
    /// `near.len() >= 8`, `far.len() >= near.len()`, `scratch.len() >= near.len() + 18`, `out.len() >= 2 * near.len() + 16`.
    pub unsafe fn h2v2(near: &[u8], far: &[u8], scratch: &mut [u16], out: &mut [u8]) {
        unsafe {
            sums(near, Some(far), scratch.as_mut_ptr());
            filter::<4>(scratch.as_ptr(), near.len(), 8, out.as_mut_ptr());
        }
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code)]
mod neon {
    use core::arch::aarch64::*;

    /// # Safety
    /// `input.len() >= 8`, `scratch.len() >= input.len() + 18`, `out.len() >= 2 * input.len() + 16`.
    pub unsafe fn h2v1(input: &[u8], scratch: &mut [u16], out: &mut [u8]) {
        let w = input.len();
        let t = scratch.as_mut_ptr();
        unsafe {
            let mut i = 0;
            while i < w {
                let at = i.min(w - 8);
                vst1q_u16(t.add(1 + at), vmovl_u8(vld1_u8(input.as_ptr().add(at))));
                i += 8;
            }
            *t = *t.add(1);
            *t.add(w + 1) = *t.add(w);
            let two = vdupq_n_u16(2);
            let mut j = 0;
            while j < w {
                let left = vld1q_u16(t.add(j));
                let cur = vld1q_u16(t.add(j + 1));
                let right = vld1q_u16(t.add(j + 2));
                let base = vmlaq_n_u16(two, cur, 3);
                let even = vshrn_n_u16::<2>(vaddq_u16(base, left));
                let odd = vshrn_n_u16::<2>(vaddq_u16(base, right));
                vst2_u8(out.as_mut_ptr().add(2 * j), uint8x8x2_t(even, odd));
                j += 8;
            }
        }
    }

    /// # Safety
    /// `near.len() >= 8`, `scratch.len() >= near.len() + 18`, `out.len() >= 2 * near.len() + 16`, `far.len() >= near.len()`.
    pub unsafe fn h2v2(near: &[u8], far: &[u8], scratch: &mut [u16], out: &mut [u8]) {
        let w = near.len();
        let t = scratch.as_mut_ptr();
        unsafe {
            let three = vdup_n_u8(3);
            let mut i = 0;
            while i < w {
                let n = vld1_u8(near.as_ptr().add(i.min(w - 8)));
                let f = vld1_u8(far.as_ptr().add(i.min(w - 8)));
                vst1q_u16(t.add(1 + i.min(w - 8)), vmlal_u8(vmovl_u8(f), n, three));
                i += 8;
            }
            *t = *t.add(1);
            *t.add(w + 1) = *t.add(w);
            let mut j = 0;
            let eight = vdupq_n_u16(8);
            while j < w {
                let left = vld1q_u16(t.add(j));
                let cur = vld1q_u16(t.add(j + 1));
                let right = vld1q_u16(t.add(j + 2));
                let base = vmlaq_n_u16(eight, cur, 3);
                let even = vshrn_n_u16::<4>(vaddq_u16(base, left));
                let odd = vshrn_n_u16::<4>(vaddq_u16(base, right));
                vst2_u8(out.as_mut_ptr().add(2 * j), uint8x8x2_t(even, odd));
                j += 8;
            }
        }
    }
}
