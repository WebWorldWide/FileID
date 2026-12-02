//! Dequantisation and inverse DCT at 8/8, 4/8, 2/8 and 1/8 scale.
//!
//! The arithmetic is the integer kernel stb_image and jpeg-decoder use (13-bit constants, 32-bit wrapping
//! lanes), so every path produces identical bytes; the scalar code is the reference the vector code is tested against.

use core::num::Wrapping as W;

const fn f2f(x: f32) -> i32 {
    (x * 4096.0 + 0.5) as i32
}

const C_0541: i32 = f2f(0.5411961);
const C_M1847: i32 = f2f(-1.847759065);
const C_0765: i32 = f2f(0.765366865);
const C_1175: i32 = f2f(1.175875602);
const C_0298: i32 = f2f(0.298631336);
const C_2053: i32 = f2f(2.053119869);
const C_3072: i32 = f2f(3.072711026);
const C_1501: i32 = f2f(1.501321110);
const C_M0899: i32 = f2f(-0.899976223);
const C_M2562: i32 = f2f(-2.562915447);
const C_M1961: i32 = f2f(-1.961570560);
const C_M0390: i32 = f2f(-0.390180644);

const X_SCALE: i32 = 65536 + (128 << 17);

pub struct Quant {
    pub q: [u16; 64],
    pub q16: [i16; 64],
    pub small: bool,
}

impl Quant {
    pub fn new(q: [u16; 64]) -> Self {
        let small = q.iter().all(|&v| v <= i16::MAX as u16);
        Self { q, q16: q.map(|v| v as i16), small }
    }
}

#[inline(always)]
fn clamp(x: W<i32>) -> u8 {
    x.0.clamp(0, 255) as u8
}

pub fn dc_value(dc: i16, q0: u16) -> u8 {
    let dq = i32::from(dc).wrapping_mul(i32::from(q0));
    clamp(W(((dq.wrapping_add(4)) >> 3).wrapping_add(128)))
}

pub fn dc_value_eighth(dc: i16, q0: u16) -> u8 {
    let dq = i32::from(dc).wrapping_mul(i32::from(q0));
    (dq.wrapping_add(1024) / 8).clamp(0, 255) as u8
}

/// Writes a block whose AC coefficients are all zero.
pub fn idct_dc<const S: usize>(dc: i16, q0: u16, out: &mut [u8], stride: usize) {
    let v = if S == 1 { dc_value_eighth(dc, q0) } else { dc_value(dc, q0) };
    for row in 0..S {
        out[row * stride..row * stride + S].fill(v);
    }
}

#[allow(unsafe_code)]
pub fn idct<const S: usize>(coefs: &[i16; 64], q: &Quant, out: &mut [u8], stride: usize) {
    assert!(out.len() > (S - 1) * stride + S - 1);
    match S {
        8 => {
            #[cfg(target_arch = "aarch64")]
            if q.small {
                // SAFETY: NEON is part of the aarch64 baseline and the assert above bounds every store.
                unsafe { neon::idct8(coefs, &q.q16, out.as_mut_ptr(), stride) };
                return;
            }
            scalar::idct8(coefs, &q.q, out, stride)
        }
        4 => {
            #[cfg(target_arch = "aarch64")]
            if q.small {
                // SAFETY: as above; four-byte stores stay inside the asserted range.
                unsafe { neon::idct4(coefs, &q.q16, out.as_mut_ptr(), stride) };
                return;
            }
            scalar::idct4(coefs, &q.q, out, stride)
        }
        2 => scalar::idct2(coefs, &q.q, out, stride),
        _ => out[0] = dc_value_eighth(coefs[0], q.q[0]),
    }
}

pub mod scalar {
    use super::*;

    fn dq(c: &[i16; 64], q: &[u16; 64], i: usize) -> W<i32> {
        W(i32::from(c[i])) * W(i32::from(q[i]))
    }

    fn kernel(s: [W<i32>; 8], scale: i32) -> ([W<i32>; 4], [W<i32>; 4]) {
        let [s0, s1, s2, s3, s4, s5, s6, s7] = s;
        let p1 = (s2 + s6) * W(C_0541);
        let t2 = p1 + s6 * W(C_M1847);
        let t3 = p1 + s2 * W(C_0765);
        let t0 = (s0 + s4) << 12;
        let t1 = (s0 - s4) << 12;
        let sc = W(scale);
        let x = [t0 + t3 + sc, t1 + t2 + sc, t1 - t2 + sc, t0 - t3 + sc];

        let (mut o0, mut o1, mut o2, mut o3) = (s7, s5, s3, s1);
        let p3 = o0 + o2;
        let p4 = o1 + o3;
        let p1 = o0 + o3;
        let p2 = o1 + o2;
        let p5 = (p3 + p4) * W(C_1175);
        o0 *= W(C_0298);
        o1 *= W(C_2053);
        o2 *= W(C_3072);
        o3 *= W(C_1501);
        let p1 = p5 + p1 * W(C_M0899);
        let p2 = p5 + p2 * W(C_M2562);
        let p3 = p3 * W(C_M1961);
        let p4 = p4 * W(C_M0390);
        o3 += p1 + p4;
        o2 += p2 + p3;
        o1 += p2 + p4;
        o0 += p1 + p3;
        (x, [o0, o1, o2, o3])
    }

    pub fn idct8(c: &[i16; 64], q: &[u16; 64], out: &mut [u8], stride: usize) {
        let mut temp = [W(0i32); 64];
        for i in 0..8 {
            let s = core::array::from_fn(|k| dq(c, q, i + 8 * k));
            let (x, t) = kernel(s, 512);
            temp[i] = (x[0] + t[3]) >> 10;
            temp[i + 56] = (x[0] - t[3]) >> 10;
            temp[i + 8] = (x[1] + t[2]) >> 10;
            temp[i + 48] = (x[1] - t[2]) >> 10;
            temp[i + 16] = (x[2] + t[1]) >> 10;
            temp[i + 40] = (x[2] - t[1]) >> 10;
            temp[i + 24] = (x[3] + t[0]) >> 10;
            temp[i + 32] = (x[3] - t[0]) >> 10;
        }
        for (r, row) in temp.chunks_exact(8).enumerate() {
            let (x, t) = kernel(row.try_into().unwrap(), X_SCALE);
            let o = &mut out[r * stride..r * stride + 8];
            o[0] = clamp((x[0] + t[3]) >> 17);
            o[7] = clamp((x[0] - t[3]) >> 17);
            o[1] = clamp((x[1] + t[2]) >> 17);
            o[6] = clamp((x[1] - t[2]) >> 17);
            o[2] = clamp((x[2] + t[1]) >> 17);
            o[5] = clamp((x[2] - t[1]) >> 17);
            o[3] = clamp((x[3] + t[0]) >> 17);
            o[4] = clamp((x[3] - t[0]) >> 17);
        }
    }

    pub fn idct4(c: &[i16; 64], q: &[u16; 64], out: &mut [u8], stride: usize) {
        let mut temp = [W(0i32); 16];
        for i in 0..4 {
            let s0 = dq(c, q, i);
            let s1 = dq(c, q, i + 8);
            let s2 = dq(c, q, i + 16);
            let s3 = dq(c, q, i + 24);
            let x0 = (s0 + s2) << 2;
            let x2 = (s0 - s2) << 2;
            let p1 = (s1 + s3) * W(C_0541);
            let t0 = (p1 + s3 * W(C_M1847) + W(512)) >> 10;
            let t2 = (p1 + s1 * W(C_0765) + W(512)) >> 10;
            temp[i] = x0 + t2;
            temp[i + 12] = x0 - t2;
            temp[i + 4] = x2 + t0;
            temp[i + 8] = x2 - t0;
        }
        for i in 0..4 {
            let [s0, s1, s2, s3]: [W<i32>; 4] = temp[i * 4..i * 4 + 4].try_into().unwrap();
            let round = W((1 << 16) + (128 << 17));
            let x0 = ((s0 + s2) << 12) + round;
            let x2 = ((s0 - s2) << 12) + round;
            let p1 = (s1 + s3) * W(C_0541);
            let t0 = p1 + s3 * W(C_M1847);
            let t2 = p1 + s1 * W(C_0765);
            let o = &mut out[i * stride..i * stride + 4];
            o[0] = clamp((x0 + t2) >> 17);
            o[3] = clamp((x0 - t2) >> 17);
            o[1] = clamp((x2 + t0) >> 17);
            o[2] = clamp((x2 - t0) >> 17);
        }
    }

    pub fn idct2(c: &[i16; 64], q: &[u16; 64], out: &mut [u8], stride: usize) {
        let s00 = dq(c, q, 0);
        let s10 = dq(c, q, 8);
        let s01 = dq(c, q, 1);
        let s11 = dq(c, q, 9);
        let round = W((1 << 2) + (128 << 3));
        let x0 = s00 + s10 + round;
        let x2 = s00 - s10 + round;
        let (x1, x3) = (s01 + s11, s01 - s11);
        out[0] = clamp((x0 + x1) >> 3);
        out[1] = clamp((x0 - x1) >> 3);
        out[stride] = clamp((x2 + x3) >> 3);
        out[stride + 1] = clamp((x2 - x3) >> 3);
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code)]
pub mod neon {
    use super::*;
    use core::arch::aarch64::*;

    #[inline(always)]
    unsafe fn pass<const SH: i32>(s: [int32x4_t; 8], scale: i32) -> [int32x4_t; 8] {
        unsafe {
            let p1 = vmulq_n_s32(vaddq_s32(s[2], s[6]), C_0541);
            let t2 = vmlaq_n_s32(p1, s[6], C_M1847);
            let t3 = vmlaq_n_s32(p1, s[2], C_0765);
            let t0 = vshlq_n_s32::<12>(vaddq_s32(s[0], s[4]));
            let t1 = vshlq_n_s32::<12>(vsubq_s32(s[0], s[4]));
            let sc = vdupq_n_s32(scale);
            let x0 = vaddq_s32(vaddq_s32(t0, t3), sc);
            let x3 = vaddq_s32(vsubq_s32(t0, t3), sc);
            let x1 = vaddq_s32(vaddq_s32(t1, t2), sc);
            let x2 = vaddq_s32(vsubq_s32(t1, t2), sc);

            let (mut o0, mut o1, mut o2, mut o3) = (s[7], s[5], s[3], s[1]);
            let p3 = vaddq_s32(o0, o2);
            let p4 = vaddq_s32(o1, o3);
            let p1 = vaddq_s32(o0, o3);
            let p2 = vaddq_s32(o1, o2);
            let p5 = vmulq_n_s32(vaddq_s32(p3, p4), C_1175);
            o0 = vmulq_n_s32(o0, C_0298);
            o1 = vmulq_n_s32(o1, C_2053);
            o2 = vmulq_n_s32(o2, C_3072);
            o3 = vmulq_n_s32(o3, C_1501);
            let p1 = vmlaq_n_s32(p5, p1, C_M0899);
            let p2 = vmlaq_n_s32(p5, p2, C_M2562);
            let p3 = vmulq_n_s32(p3, C_M1961);
            let p4 = vmulq_n_s32(p4, C_M0390);
            o3 = vaddq_s32(o3, vaddq_s32(p1, p4));
            o2 = vaddq_s32(o2, vaddq_s32(p2, p3));
            o1 = vaddq_s32(o1, vaddq_s32(p2, p4));
            o0 = vaddq_s32(o0, vaddq_s32(p1, p3));
            [
                vshrq_n_s32::<SH>(vaddq_s32(x0, o3)),
                vshrq_n_s32::<SH>(vaddq_s32(x1, o2)),
                vshrq_n_s32::<SH>(vaddq_s32(x2, o1)),
                vshrq_n_s32::<SH>(vaddq_s32(x3, o0)),
                vshrq_n_s32::<SH>(vsubq_s32(x3, o0)),
                vshrq_n_s32::<SH>(vsubq_s32(x2, o1)),
                vshrq_n_s32::<SH>(vsubq_s32(x1, o2)),
                vshrq_n_s32::<SH>(vsubq_s32(x0, o3)),
            ]
        }
    }

    #[inline(always)]
    unsafe fn transpose4(a: int32x4_t, b: int32x4_t, c: int32x4_t, d: int32x4_t) -> [int32x4_t; 4] {
        unsafe {
            let ab = vtrnq_s32(a, b);
            let cd = vtrnq_s32(c, d);
            [
                vcombine_s32(vget_low_s32(ab.0), vget_low_s32(cd.0)),
                vcombine_s32(vget_low_s32(ab.1), vget_low_s32(cd.1)),
                vcombine_s32(vget_high_s32(ab.0), vget_high_s32(cd.0)),
                vcombine_s32(vget_high_s32(ab.1), vget_high_s32(cd.1)),
            ]
        }
    }

    /// # Safety
    /// `out` must be valid for 8 bytes at each of 8 rows `stride` apart.
    pub unsafe fn idct8(c: &[i16; 64], q: &[i16; 64], out: *mut u8, stride: usize) {
        unsafe {
            let mut lo = [vdupq_n_s32(0); 8];
            let mut hi = [vdupq_n_s32(0); 8];
            for k in 0..8 {
                let cv = vld1q_s16(c.as_ptr().add(8 * k));
                let qv = vld1q_s16(q.as_ptr().add(8 * k));
                lo[k] = vmull_s16(vget_low_s16(cv), vget_low_s16(qv));
                hi[k] = vmull_high_s16(cv, qv);
            }
            let tl = pass::<10>(lo, 512);
            let th = pass::<10>(hi, 512);
            let a0 = transpose4(tl[0], tl[1], tl[2], tl[3]);
            let b0 = transpose4(tl[4], tl[5], tl[6], tl[7]);
            let a1 = transpose4(th[0], th[1], th[2], th[3]);
            let b1 = transpose4(th[4], th[5], th[6], th[7]);
            let va = [a0[0], a0[1], a0[2], a0[3], a1[0], a1[1], a1[2], a1[3]];
            let vb = [b0[0], b0[1], b0[2], b0[3], b1[0], b1[1], b1[2], b1[3]];
            let oa = pass::<17>(va, X_SCALE);
            let ob = pass::<17>(vb, X_SCALE);
            let w: [uint8x8_t; 8] =
                core::array::from_fn(|x| vqmovun_s16(vcombine_s16(vqmovn_s32(oa[x]), vqmovn_s32(ob[x]))));
            let rows = transpose_u8(w);
            for (r, row) in rows.into_iter().enumerate() {
                vst1_u8(out.add(r * stride), row);
            }
        }
    }

    #[inline(always)]
    unsafe fn transpose_u8(w: [uint8x8_t; 8]) -> [uint8x8_t; 8] {
        unsafe {
            let t0 = vtrn_u8(w[0], w[1]);
            let t1 = vtrn_u8(w[2], w[3]);
            let t2 = vtrn_u8(w[4], w[5]);
            let t3 = vtrn_u8(w[6], w[7]);
            let u0 = vtrn_u16(vreinterpret_u16_u8(t0.0), vreinterpret_u16_u8(t1.0));
            let u1 = vtrn_u16(vreinterpret_u16_u8(t0.1), vreinterpret_u16_u8(t1.1));
            let v0 = vtrn_u16(vreinterpret_u16_u8(t2.0), vreinterpret_u16_u8(t3.0));
            let v1 = vtrn_u16(vreinterpret_u16_u8(t2.1), vreinterpret_u16_u8(t3.1));
            let z00 = vtrn_u32(vreinterpret_u32_u16(u0.0), vreinterpret_u32_u16(v0.0));
            let z01 = vtrn_u32(vreinterpret_u32_u16(u0.1), vreinterpret_u32_u16(v0.1));
            let z10 = vtrn_u32(vreinterpret_u32_u16(u1.0), vreinterpret_u32_u16(v1.0));
            let z11 = vtrn_u32(vreinterpret_u32_u16(u1.1), vreinterpret_u32_u16(v1.1));
            [
                vreinterpret_u8_u32(z00.0),
                vreinterpret_u8_u32(z10.0),
                vreinterpret_u8_u32(z01.0),
                vreinterpret_u8_u32(z11.0),
                vreinterpret_u8_u32(z00.1),
                vreinterpret_u8_u32(z10.1),
                vreinterpret_u8_u32(z01.1),
                vreinterpret_u8_u32(z11.1),
            ]
        }
    }

    /// # Safety
    /// `out` must be valid for 4 bytes at each of 4 rows `stride` apart.
    pub unsafe fn idct4(c: &[i16; 64], q: &[i16; 64], out: *mut u8, stride: usize) {
        unsafe {
            let s: [int32x4_t; 4] = core::array::from_fn(|k| {
                vmull_s16(vld1_s16(c.as_ptr().add(8 * k)), vld1_s16(q.as_ptr().add(8 * k)))
            });
            let x0 = vshlq_n_s32::<2>(vaddq_s32(s[0], s[2]));
            let x2 = vshlq_n_s32::<2>(vsubq_s32(s[0], s[2]));
            let p1 = vmulq_n_s32(vaddq_s32(s[1], s[3]), C_0541);
            let r512 = vdupq_n_s32(512);
            let t0 = vshrq_n_s32::<10>(vaddq_s32(vmlaq_n_s32(p1, s[3], C_M1847), r512));
            let t2 = vshrq_n_s32::<10>(vaddq_s32(vmlaq_n_s32(p1, s[1], C_0765), r512));
            let rows = [vaddq_s32(x0, t2), vaddq_s32(x2, t0), vsubq_s32(x2, t0), vsubq_s32(x0, t2)];
            let [u0, u1, u2, u3] = transpose4(rows[0], rows[1], rows[2], rows[3]);
            let round = vdupq_n_s32((1 << 16) + (128 << 17));
            let y0 = vaddq_s32(vshlq_n_s32::<12>(vaddq_s32(u0, u2)), round);
            let y2 = vaddq_s32(vshlq_n_s32::<12>(vsubq_s32(u0, u2)), round);
            let p1 = vmulq_n_s32(vaddq_s32(u1, u3), C_0541);
            let t0 = vmlaq_n_s32(p1, u3, C_M1847);
            let t2 = vmlaq_n_s32(p1, u1, C_0765);
            let cols = [
                vshrq_n_s32::<17>(vaddq_s32(y0, t2)),
                vshrq_n_s32::<17>(vaddq_s32(y2, t0)),
                vshrq_n_s32::<17>(vsubq_s32(y2, t0)),
                vshrq_n_s32::<17>(vsubq_s32(y0, t2)),
            ];
            let [r0, r1, r2, r3] = transpose4(cols[0], cols[1], cols[2], cols[3]);
            for (i, r) in [r0, r1, r2, r3].into_iter().enumerate() {
                let n = vqmovn_s32(r);
                let b = vqmovun_s16(vcombine_s16(n, n));
                out.add(i * stride).cast::<u32>().write_unaligned(vget_lane_u32::<0>(vreinterpret_u32_u8(b)));
            }
        }
    }
}
