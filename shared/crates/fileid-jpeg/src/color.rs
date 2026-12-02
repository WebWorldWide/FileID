//! Colour conversion of one upsampled row into interleaved output.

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
    [clamp(y + CR_R * cr), clamp(y - CB_G * cb - CR_G * cr), clamp(y + CB_B * cb)]
}

pub fn ycbcr_row(y: &[u8], cb: &[u8], cr: &[u8], out: &mut [u8]) {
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
    #[cfg(not(target_arch = "aarch64"))]
    let done = 0;
    for i in done..n {
        out[i * 3..i * 3 + 3].copy_from_slice(&ycbcr_pixel(y[i], cb[i], cr[i]));
    }
}

pub fn rgb_row(r: &[u8], g: &[u8], b: &[u8], out: &mut [u8]) {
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
        out[i * 3] = r[i];
        out[i * 3 + 1] = g[i];
        out[i * 3 + 2] = b[i];
    }
}

pub fn ycck_row(c: &[u8], m: &[u8], y: &[u8], k: &[u8], out: &mut [u8]) {
    for (i, px) in out.chunks_exact_mut(4).enumerate() {
        let [r, g, b] = ycbcr_pixel(c[i], m[i], y[i]);
        px.copy_from_slice(&[r, g, b, 255 - k[i]]);
    }
}

pub fn cmyk_row(c: &[u8], m: &[u8], y: &[u8], k: &[u8], out: &mut [u8]) {
    for (i, px) in out.chunks_exact_mut(4).enumerate() {
        px.copy_from_slice(&[255 - c[i], 255 - m[i], 255 - y[i], 255 - k[i]]);
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code)]
mod neon {
    use super::*;
    use core::arch::aarch64::*;

    #[inline(always)]
    unsafe fn group(y: int32x4_t, cb: int32x4_t, cr: int32x4_t) -> [int16x4_t; 3] {
        unsafe {
            let base = vaddq_s32(vshlq_n_s32::<20>(y), vdupq_n_s32(HALF));
            let r = vmlaq_n_s32(base, cr, CR_R);
            let g = vmlsq_n_s32(vmlsq_n_s32(base, cb, CB_G), cr, CR_G);
            let b = vmlaq_n_s32(base, cb, CB_B);
            [vqmovn_s32(vshrq_n_s32::<20>(r)), vqmovn_s32(vshrq_n_s32::<20>(g)), vqmovn_s32(vshrq_n_s32::<20>(b))]
        }
    }

    /// Converts whole 16-pixel groups and returns how many pixels it did.
    ///
    /// # Safety
    /// Every input slice holds `out.len() / 3` bytes.
    pub unsafe fn ycbcr(y: &[u8], cb: &[u8], cr: &[u8], out: &mut [u8]) -> usize {
        let n = out.len() / 3 / 16 * 16;
        unsafe {
            let bias = vdupq_n_s16(128);
            let mut i = 0;
            while i < n {
                let yv = vld1q_u8(y.as_ptr().add(i));
                let cbv = vld1q_u8(cb.as_ptr().add(i));
                let crv = vld1q_u8(cr.as_ptr().add(i));
                let mut rgb = [[vdup_n_s16(0); 3]; 4];
                for half in 0..2 {
                    let (yh, cbh, crh) = if half == 0 {
                        (vget_low_u8(yv), vget_low_u8(cbv), vget_low_u8(crv))
                    } else {
                        (vget_high_u8(yv), vget_high_u8(cbv), vget_high_u8(crv))
                    };
                    let y16 = vreinterpretq_s16_u16(vmovl_u8(yh));
                    let cb16 = vsubq_s16(vreinterpretq_s16_u16(vmovl_u8(cbh)), bias);
                    let cr16 = vsubq_s16(vreinterpretq_s16_u16(vmovl_u8(crh)), bias);
                    rgb[half * 2] = group(vmovl_s16(vget_low_s16(y16)), vmovl_s16(vget_low_s16(cb16)), vmovl_s16(vget_low_s16(cr16)));
                    rgb[half * 2 + 1] = group(vmovl_high_s16(y16), vmovl_high_s16(cb16), vmovl_high_s16(cr16));
                }
                let r = vcombine_u8(
                    vqmovun_s16(vcombine_s16(rgb[0][0], rgb[1][0])),
                    vqmovun_s16(vcombine_s16(rgb[2][0], rgb[3][0])),
                );
                let g = vcombine_u8(
                    vqmovun_s16(vcombine_s16(rgb[0][1], rgb[1][1])),
                    vqmovun_s16(vcombine_s16(rgb[2][1], rgb[3][1])),
                );
                let b = vcombine_u8(
                    vqmovun_s16(vcombine_s16(rgb[0][2], rgb[1][2])),
                    vqmovun_s16(vcombine_s16(rgb[2][2], rgb[3][2])),
                );
                vst3q_u8(out.as_mut_ptr().add(i * 3), uint8x16x3_t(r, g, b));
                i += 16;
            }
        }
        n
    }

    /// # Safety
    /// Every input slice holds `out.len() / 3` bytes.
    pub unsafe fn interleave3(r: &[u8], g: &[u8], b: &[u8], out: &mut [u8]) -> usize {
        let n = out.len() / 3 / 16 * 16;
        unsafe {
            let mut i = 0;
            while i < n {
                let px = uint8x16x3_t(vld1q_u8(r.as_ptr().add(i)), vld1q_u8(g.as_ptr().add(i)), vld1q_u8(b.as_ptr().add(i)));
                vst3q_u8(out.as_mut_ptr().add(i * 3), px);
                i += 16;
            }
        }
        n
    }
}
