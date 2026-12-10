//! Colour conversion of one upsampled row into interleaved output.
//!
//! Rows are written into memory that may not be initialised yet; every function writes every byte of `out`.

use core::mem::MaybeUninit;

const FIXED: u32 = 20;
const HALF: i32 = 1 << (FIXED - 1);

const fn f2f(x: f32) -> i32 {
    (x * (1 << FIXED) as f32 + 0.5) as i32
}

const CR_R: i32 = f2f(1.40200);
const CB_G: i32 = f2f(0.34414);
const CR_G: i32 = f2f(0.71414);
const CB_B: i32 = f2f(1.77200);

#[inline(always)]
fn clamp(v: i32) -> u8 {
    (v >> FIXED).clamp(0, 255) as u8
}

#[inline(always)]
pub fn ycbcr_pixel(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    let y = i32::from(y) * (1 << FIXED) + HALF;
    let cb = i32::from(cb) - 128;
    let cr = i32::from(cr) - 128;
    [
        clamp(y + CR_R * cr),
        clamp(y - CB_G * cb - CR_G * cr),
        clamp(y + CB_B * cb),
    ]
}

pub fn ycbcr_row(y: &[u8], cb: &[u8], cr: &[u8], out: &mut [MaybeUninit<u8>]) {
    let n = out.len() / 3;
    let (y, cb, cr) = (&y[..n], &cb[..n], &cr[..n]);
    #[cfg(target_arch = "aarch64")]
    let done = {
        // SAFETY: NEON is baseline on aarch64 and all four slices hold `n` pixels.
        #[allow(unsafe_code)]
        unsafe {
            neon::ycbcr(y, cb, cr, out)
        }
    };
    #[cfg(target_arch = "x86_64")]
    let done = if std::arch::is_x86_feature_detected!("sse4.1") {
        // SAFETY: SSE4.1 was detected and all four slices hold `n` pixels.
        #[allow(unsafe_code)]
        unsafe {
            sse::ycbcr(y, cb, cr, out)
        }
    } else {
        0
    };
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    let done = 0;
    for i in done..n {
        out[i * 3..i * 3 + 3].write_copy_of_slice(&ycbcr_pixel(y[i], cb[i], cr[i]));
    }
}

pub fn rgb_row(r: &[u8], g: &[u8], b: &[u8], out: &mut [MaybeUninit<u8>]) {
    let n = out.len() / 3;
    #[cfg(target_arch = "aarch64")]
    let done = {
        // SAFETY: as in `ycbcr_row`.
        #[allow(unsafe_code)]
        unsafe {
            neon::interleave3(&r[..n], &g[..n], &b[..n], out)
        }
    };
    #[cfg(not(target_arch = "aarch64"))]
    let done = 0;
    for i in done..n {
        out[i * 3..i * 3 + 3].write_copy_of_slice(&[r[i], g[i], b[i]]);
    }
}

pub fn ycck_row(c: &[u8], m: &[u8], y: &[u8], k: &[u8], out: &mut [MaybeUninit<u8>]) {
    for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let [r, g, b] = ycbcr_pixel(c[i], m[i], y[i]);
        px.write_copy_of_slice(&[r, g, b, 255 - k[i]]);
    }
}

pub fn cmyk_row(c: &[u8], m: &[u8], y: &[u8], k: &[u8], out: &mut [MaybeUninit<u8>]) {
    for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        px.write_copy_of_slice(&[255 - c[i], 255 - m[i], 255 - y[i], 255 - k[i]]);
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code)]
mod neon {
    use super::*;
    use core::arch::aarch64::*;

    // `(HALF + C * c) >> FIXED` for the red and blue terms equals `c + vqrdmulh(c, Q)` for every c in -128..=127
    // (checked exhaustively by the tests), so those two run on 8 lanes of 16 bits. Green's two products do not
    // round that way together and stay in 32 bits.
    const CR_R_Q: i16 = 13175;
    const CB_B_Q: i16 = 25297;

    /// Red, green and blue of 8 pixels as signed 16-bit sums, before saturation to bytes.
    #[inline(always)]
    unsafe fn eight(y: uint8x8_t, cb: int16x8_t, cr: int16x8_t) -> [int16x8_t; 3] {
        unsafe {
            let tr = vaddq_s16(cr, vqrdmulhq_n_s16(cr, CR_R_Q));
            let tb = vaddq_s16(cb, vqrdmulhq_n_s16(cb, CB_B_Q));
            let half = vdupq_n_s32(HALF);
            let g_lo = vmlsq_n_s32(
                vmlsq_n_s32(half, vmovl_s16(vget_low_s16(cb)), CB_G),
                vmovl_s16(vget_low_s16(cr)),
                CR_G,
            );
            let g_hi = vmlsq_n_s32(vmlsq_n_s32(half, vmovl_high_s16(cb), CB_G), vmovl_high_s16(cr), CR_G);
            // The green term stays within ±2^12 after the first shift, so narrowing there is exact.
            let tg = vshrq_n_s16::<4>(vshrn_high_n_s32::<16>(vshrn_n_s32::<16>(g_lo), g_hi));
            let add = |t: int16x8_t| vreinterpretq_s16_u16(vaddw_u8(vreinterpretq_u16_s16(t), y));
            [add(tr), add(tg), add(tb)]
        }
    }

    /// Converts whole 16-pixel groups and returns how many pixels it did.
    ///
    /// # Safety
    /// Every input slice holds `out.len() / 3` bytes.
    pub unsafe fn ycbcr(y: &[u8], cb: &[u8], cr: &[u8], out: &mut [MaybeUninit<u8>]) -> usize {
        let n = out.len() / 3 / 16 * 16;
        let out = out.as_mut_ptr().cast::<u8>();
        unsafe {
            let bias = vdupq_n_u8(128);
            let mut i = 0;
            while i < n {
                let yv = vld1q_u8(y.as_ptr().add(i));
                let cbv = vld1q_u8(cb.as_ptr().add(i));
                let crv = vld1q_u8(cr.as_ptr().add(i));
                let signed = |v: uint16x8_t| vreinterpretq_s16_u16(v);
                let lo = eight(
                    vget_low_u8(yv),
                    signed(vsubl_u8(vget_low_u8(cbv), vget_low_u8(bias))),
                    signed(vsubl_u8(vget_low_u8(crv), vget_low_u8(bias))),
                );
                let hi = eight(
                    vget_high_u8(yv),
                    signed(vsubl_high_u8(cbv, bias)),
                    signed(vsubl_high_u8(crv, bias)),
                );
                let pack = |c: usize| vqmovun_high_s16(vqmovun_s16(lo[c]), hi[c]);
                vst3q_u8(out.add(i * 3), uint8x16x3_t(pack(0), pack(1), pack(2)));
                i += 16;
            }
        }
        n
    }

    /// # Safety
    /// Every input slice holds `out.len() / 3` bytes.
    pub unsafe fn interleave3(r: &[u8], g: &[u8], b: &[u8], out: &mut [MaybeUninit<u8>]) -> usize {
        let n = out.len() / 3 / 16 * 16;
        let out = out.as_mut_ptr().cast::<u8>();
        unsafe {
            let mut i = 0;
            while i < n {
                let px = uint8x16x3_t(
                    vld1q_u8(r.as_ptr().add(i)),
                    vld1q_u8(g.as_ptr().add(i)),
                    vld1q_u8(b.as_ptr().add(i)),
                );
                vst3q_u8(out.add(i * 3), px);
                i += 16;
            }
        }
        n
    }
}

#[cfg(target_arch = "x86_64")]
#[allow(unsafe_code)]
mod sse {
    use super::*;
    use core::arch::x86_64::*;

    /// Shuffle control that gathers output bytes `16 * part ..` of an interleaved row from `channel`'s 16 samples.
    const fn gather(part: usize, channel: usize) -> [i8; 16] {
        let mut mask = [-128i8; 16];
        let mut j = 0;
        while j < 16 {
            let i = 16 * part + j;
            if i % 3 == channel {
                mask[j] = (i / 3) as i8;
            }
            j += 1;
        }
        mask
    }

    #[inline(always)]
    unsafe fn group(y: *const u8, cb: *const u8, cr: *const u8) -> [__m128i; 3] {
        unsafe {
            let load = |p: *const u8| _mm_cvtepu8_epi32(_mm_cvtsi32_si128(p.cast::<i32>().read_unaligned()));
            let bias = _mm_set1_epi32(128);
            let yy = load(y);
            let cbb = _mm_sub_epi32(load(cb), bias);
            let crr = _mm_sub_epi32(load(cr), bias);
            let base = _mm_add_epi32(_mm_slli_epi32::<20>(yy), _mm_set1_epi32(HALF));
            let r = _mm_add_epi32(base, _mm_mullo_epi32(crr, _mm_set1_epi32(CR_R)));
            let g = _mm_sub_epi32(
                _mm_sub_epi32(base, _mm_mullo_epi32(cbb, _mm_set1_epi32(CB_G))),
                _mm_mullo_epi32(crr, _mm_set1_epi32(CR_G)),
            );
            let b = _mm_add_epi32(base, _mm_mullo_epi32(cbb, _mm_set1_epi32(CB_B)));
            [
                _mm_srai_epi32::<20>(r),
                _mm_srai_epi32::<20>(g),
                _mm_srai_epi32::<20>(b),
            ]
        }
    }

    /// Converts whole 16-pixel groups and returns how many pixels it did.
    ///
    /// # Safety
    /// The CPU must support SSE4.1 and every input slice holds `out.len() / 3` bytes.
    #[target_feature(enable = "sse4.1")]
    pub unsafe fn ycbcr(y: &[u8], cb: &[u8], cr: &[u8], out: &mut [MaybeUninit<u8>]) -> usize {
        let n = out.len() / 3 / 16 * 16;
        let out = out.as_mut_ptr().cast::<u8>();
        const MASKS: [[[i8; 16]; 3]; 3] = {
            let mut m = [[[0i8; 16]; 3]; 3];
            let mut part = 0;
            while part < 3 {
                let mut ch = 0;
                while ch < 3 {
                    m[part][ch] = gather(part, ch);
                    ch += 1;
                }
                part += 1;
            }
            m
        };
        unsafe {
            let mut i = 0;
            while i < n {
                let g: [[__m128i; 3]; 4] = core::array::from_fn(|k| {
                    group(
                        y.as_ptr().add(i + 4 * k),
                        cb.as_ptr().add(i + 4 * k),
                        cr.as_ptr().add(i + 4 * k),
                    )
                });
                let planes: [__m128i; 3] = core::array::from_fn(|c| {
                    _mm_packus_epi16(_mm_packs_epi32(g[0][c], g[1][c]), _mm_packs_epi32(g[2][c], g[3][c]))
                });
                for (part, masks) in MASKS.iter().enumerate() {
                    let mix = |c: usize| _mm_shuffle_epi8(planes[c], _mm_loadu_si128(masks[c].as_ptr().cast()));
                    let v = _mm_or_si128(_mm_or_si128(mix(0), mix(1)), mix(2));
                    _mm_storeu_si128(out.add(i * 3 + 16 * part).cast(), v);
                }
                i += 16;
            }
            n
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(y: &[u8], cb: &[u8], cr: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; y.len() * 3];
        let mut row = vec![MaybeUninit::uninit(); y.len() * 3];
        ycbcr_row(y, cb, cr, &mut row);
        for (o, v) in out.iter_mut().zip(&row) {
            // SAFETY: `ycbcr_row` writes every byte of its output.
            #[allow(unsafe_code)]
            {
                *o = unsafe { v.assume_init() };
            }
        }
        out
    }

    #[test]
    fn vector_rows_equal_the_scalar_pixel_for_every_input() {
        let ramp: Vec<u8> = (0..=255).collect();
        for cb in 0..=255u8 {
            for cr in 0..=255u8 {
                let out = convert(&ramp, &[cb; 256], &[cr; 256]);
                for (y, px) in out.as_chunks::<3>().0.iter().enumerate() {
                    assert_eq!(*px, ycbcr_pixel(y as u8, cb, cr), "y {y} cb {cb} cr {cr}");
                }
            }
        }
    }

    #[test]
    fn short_rows_convert_their_tail() {
        for n in [0, 1, 15, 16, 17, 33] {
            let (y, cb, cr): (Vec<u8>, Vec<u8>, Vec<u8>) = (0..n)
                .map(|i| ((i * 37) as u8, (i * 91 + 5) as u8, (i * 13 + 200) as u8))
                .collect();
            let out = convert(&y, &cb, &cr);
            for i in 0..n {
                assert_eq!(out[i * 3..i * 3 + 3], ycbcr_pixel(y[i], cb[i], cr[i]));
            }
        }
    }
}
