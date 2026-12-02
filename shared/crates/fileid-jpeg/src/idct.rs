//! Dequantisation and inverse DCT at 8/8, 4/8, 2/8 and 1/8 scale.
//!
//! The arithmetic is the integer kernel stb_image and jpeg-decoder use (13-bit constants, 32-bit wrapping
//! lanes), so every path produces identical bytes; the scalar code is the reference the vector code is tested against.

use core::num::Wrapping as W;

const fn f2f(x: f32) -> i32 {
    (x * 4096.0 + 0.5) as i32
}

// Reference constants: each literal must round to the same f32 as in the decoders whose output this one matches.
#[allow(clippy::excessive_precision)]
const C_0541: i32 = f2f(0.5411961);
#[allow(clippy::excessive_precision)]
const C_M1847: i32 = f2f(-1.847759065);
#[allow(clippy::excessive_precision)]
const C_0765: i32 = f2f(0.765366865);
#[allow(clippy::excessive_precision)]
const C_1175: i32 = f2f(1.175875602);
#[allow(clippy::excessive_precision)]
const C_0298: i32 = f2f(0.298631336);
#[allow(clippy::excessive_precision)]
const C_2053: i32 = f2f(2.053119869);
#[allow(clippy::excessive_precision)]
const C_3072: i32 = f2f(3.072711026);
#[allow(clippy::excessive_precision)]
const C_1501: i32 = f2f(1.501321110);
#[allow(clippy::excessive_precision)]
const C_M0899: i32 = f2f(-0.899976223);
#[allow(clippy::excessive_precision)]
const C_M2562: i32 = f2f(-2.562915447);
#[allow(clippy::excessive_precision)]
const C_M1961: i32 = f2f(-1.961570560);
#[allow(clippy::excessive_precision)]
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
        Self {
            q,
            q16: q.map(|v| v as i16),
            small,
        }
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
    let v = if S == 1 {
        dc_value_eighth(dc, q0)
    } else {
        dc_value(dc, q0)
    };
    for row in 0..S {
        out[row * stride..row * stride + S].fill(v);
    }
}

#[derive(Clone, Copy)]
enum Kernel {
    Scalar,
    #[cfg(target_arch = "aarch64")]
    Neon,
    #[cfg(target_arch = "x86_64")]
    Sse41,
}

#[inline]
fn kernel(q: &Quant) -> Kernel {
    if !q.small {
        return Kernel::Scalar;
    }
    #[cfg(target_arch = "aarch64")]
    return Kernel::Neon;
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("sse4.1") {
        return Kernel::Sse41;
    }
    #[allow(unreachable_code)]
    Kernel::Scalar
}

#[allow(unsafe_code)]
pub fn idct<const S: usize>(coefs: &[i16; 64], q: &Quant, out: &mut [u8], stride: usize) {
    assert!(out.len() > (S - 1) * stride + S - 1);
    match (S, kernel(q)) {
        // SAFETY: the vector kernels are chosen only when the CPU has them, and the assert above bounds every store.
        #[cfg(target_arch = "aarch64")]
        (8, Kernel::Neon) => unsafe { neon::idct8(coefs, &q.q16, out.as_mut_ptr(), stride) },
        #[cfg(target_arch = "aarch64")]
        (4, Kernel::Neon) => unsafe { neon::idct4(coefs, &q.q16, out.as_mut_ptr(), stride) },
        #[cfg(target_arch = "x86_64")]
        (8, Kernel::Sse41) => unsafe { sse::idct8(coefs, &q.q16, out.as_mut_ptr(), stride) },
        #[cfg(target_arch = "x86_64")]
        (4, Kernel::Sse41) => unsafe { sse::idct4(coefs, &q.q16, out.as_mut_ptr(), stride) },
        (8, _) => scalar::idct8(coefs, &q.q, out, stride),
        (4, _) => scalar::idct4(coefs, &q.q, out, stride),
        (2, _) => scalar::idct2(coefs, &q.q, out, stride),
        _ => out[0] = dc_value_eighth(coefs[0], q.q[0]),
    }
}

/// As `idct::<8>` for a block whose only non-zero coefficients lie in its top-left 4x4 corner.
#[allow(unsafe_code)]
pub fn idct8_corner(coefs: &[i16; 64], q: &Quant, out: &mut [u8], stride: usize) {
    assert!(out.len() > 7 * stride + 7);
    match kernel(q) {
        // SAFETY: as in `idct`.
        #[cfg(target_arch = "aarch64")]
        Kernel::Neon => unsafe { neon::idct8_corner(coefs, &q.q16, out.as_mut_ptr(), stride) },
        #[cfg(target_arch = "x86_64")]
        Kernel::Sse41 => unsafe { sse::idct8_corner(coefs, &q.q16, out.as_mut_ptr(), stride) },
        Kernel::Scalar => scalar::idct8(coefs, &q.q, out, stride),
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
        for (r, row) in temp.as_chunks::<8>().0.iter().enumerate() {
            let (x, t) = kernel(*row, X_SCALE);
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

/// Four 32-bit lanes with wrapping arithmetic, the unit the vector kernels are written in.
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
#[allow(unsafe_code)]
trait V4: Copy + core::ops::Add<Output = Self> + core::ops::Sub<Output = Self> {
    fn splat(x: i32) -> Self;
    fn mul(self, c: i32) -> Self;
    fn shl<const N: i32>(self) -> Self;
    fn shr<const N: i32>(self) -> Self;
    /// Four coefficients times four quantiser entries.
    ///
    /// # Safety
    /// Both pointers must be valid for four `i16` reads.
    unsafe fn load_dq(c: *const i16, q: *const i16) -> Self;
    /// Rows to columns of a 4x4 block.
    fn transpose(a: Self, b: Self, c: Self, d: Self) -> [Self; 4];
}

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
#[allow(unsafe_code)]
mod kernels {
    use super::*;

    #[inline(always)]
    pub fn pass<V: V4, const SH: i32>(s: [V; 8], scale: i32) -> [V; 8] {
        let p1 = (s[2] + s[6]).mul(C_0541);
        let t2 = p1 + s[6].mul(C_M1847);
        let t3 = p1 + s[2].mul(C_0765);
        let t0 = (s[0] + s[4]).shl::<12>();
        let t1 = (s[0] - s[4]).shl::<12>();
        let sc = V::splat(scale);
        let x0 = t0 + t3 + sc;
        let x3 = t0 - t3 + sc;
        let x1 = t1 + t2 + sc;
        let x2 = t1 - t2 + sc;

        let (o0, o1, o2, o3) = (s[7], s[5], s[3], s[1]);
        let p3 = o0 + o2;
        let p4 = o1 + o3;
        let p1 = o0 + o3;
        let p2 = o1 + o2;
        let p5 = (p3 + p4).mul(C_1175);
        let (o0, o1, o2, o3) = (o0.mul(C_0298), o1.mul(C_2053), o2.mul(C_3072), o3.mul(C_1501));
        let p1 = p5 + p1.mul(C_M0899);
        let p2 = p5 + p2.mul(C_M2562);
        let p3 = p3.mul(C_M1961);
        let p4 = p4.mul(C_M0390);
        let o3 = o3 + p1 + p4;
        let o2 = o2 + p2 + p3;
        let o1 = o1 + p2 + p4;
        let o0 = o0 + p1 + p3;
        [
            (x0 + o3).shr::<SH>(),
            (x1 + o2).shr::<SH>(),
            (x2 + o1).shr::<SH>(),
            (x3 + o0).shr::<SH>(),
            (x3 - o0).shr::<SH>(),
            (x2 - o1).shr::<SH>(),
            (x1 - o2).shr::<SH>(),
            (x0 - o3).shr::<SH>(),
        ]
    }

    /// The transform when only the first four inputs can be non-zero.
    #[inline(always)]
    pub fn pass_half<V: V4, const SH: i32>(s: [V; 4], scale: i32) -> [V; 8] {
        let p1 = s[2].mul(C_0541);
        let t3 = p1 + s[2].mul(C_0765);
        let t0 = s[0].shl::<12>();
        let sc = V::splat(scale);
        let x0 = t0 + t3 + sc;
        let x3 = t0 - t3 + sc;
        let x1 = t0 + p1 + sc;
        let x2 = t0 - p1 + sc;

        let p5 = (s[3] + s[1]).mul(C_1175);
        let q1 = p5 + s[1].mul(C_M0899);
        let q2 = p5 + s[3].mul(C_M2562);
        let q3 = s[3].mul(C_M1961);
        let q4 = s[1].mul(C_M0390);
        let o3 = s[1].mul(C_1501) + q1 + q4;
        let o2 = s[3].mul(C_3072) + q2 + q3;
        let o1 = q2 + q4;
        let o0 = q1 + q3;
        [
            (x0 + o3).shr::<SH>(),
            (x1 + o2).shr::<SH>(),
            (x2 + o1).shr::<SH>(),
            (x3 + o0).shr::<SH>(),
            (x3 - o0).shr::<SH>(),
            (x2 - o1).shr::<SH>(),
            (x1 - o2).shr::<SH>(),
            (x0 - o3).shr::<SH>(),
        ]
    }

    /// Both passes of the full 8x8 transform; returns columns of 8 output rows split into rows 0-3 and 4-7.
    #[inline(always)]
    pub unsafe fn full<V: V4>(c: *const i16, q: *const i16) -> ([V; 8], [V; 8]) {
        unsafe {
            let lo: [V; 8] = core::array::from_fn(|k| V::load_dq(c.add(8 * k), q.add(8 * k)));
            let hi: [V; 8] = core::array::from_fn(|k| V::load_dq(c.add(8 * k + 4), q.add(8 * k + 4)));
            let tl = pass::<V, 10>(lo, 512);
            let th = pass::<V, 10>(hi, 512);
            let a0 = V::transpose(tl[0], tl[1], tl[2], tl[3]);
            let b0 = V::transpose(tl[4], tl[5], tl[6], tl[7]);
            let a1 = V::transpose(th[0], th[1], th[2], th[3]);
            let b1 = V::transpose(th[4], th[5], th[6], th[7]);
            let va = [a0[0], a0[1], a0[2], a0[3], a1[0], a1[1], a1[2], a1[3]];
            let vb = [b0[0], b0[1], b0[2], b0[3], b1[0], b1[1], b1[2], b1[3]];
            (pass::<V, 17>(va, X_SCALE), pass::<V, 17>(vb, X_SCALE))
        }
    }

    #[inline(always)]
    pub unsafe fn corner<V: V4>(c: *const i16, q: *const i16) -> ([V; 8], [V; 8]) {
        unsafe {
            let s: [V; 4] = core::array::from_fn(|k| V::load_dq(c.add(8 * k), q.add(8 * k)));
            let t = pass_half::<V, 10>(s, 512);
            let a = V::transpose(t[0], t[1], t[2], t[3]);
            let b = V::transpose(t[4], t[5], t[6], t[7]);
            (pass_half::<V, 17>(a, X_SCALE), pass_half::<V, 17>(b, X_SCALE))
        }
    }

    /// The 4x4 transform; returns the four output rows.
    #[inline(always)]
    pub unsafe fn four<V: V4>(c: *const i16, q: *const i16) -> [V; 4] {
        unsafe {
            let s: [V; 4] = core::array::from_fn(|k| V::load_dq(c.add(8 * k), q.add(8 * k)));
            let x0 = (s[0] + s[2]).shl::<2>();
            let x2 = (s[0] - s[2]).shl::<2>();
            let p1 = (s[1] + s[3]).mul(C_0541);
            let r512 = V::splat(512);
            let t0 = (p1 + s[3].mul(C_M1847) + r512).shr::<10>();
            let t2 = (p1 + s[1].mul(C_0765) + r512).shr::<10>();
            let [u0, u1, u2, u3] = V::transpose(x0 + t2, x2 + t0, x2 - t0, x0 - t2);
            let round = V::splat((1 << 16) + (128 << 17));
            let y0 = (u0 + u2).shl::<12>() + round;
            let y2 = (u0 - u2).shl::<12>() + round;
            let p1 = (u1 + u3).mul(C_0541);
            let t0 = p1 + u3.mul(C_M1847);
            let t2 = p1 + u1.mul(C_0765);
            V::transpose(
                (y0 + t2).shr::<17>(),
                (y2 + t0).shr::<17>(),
                (y2 - t0).shr::<17>(),
                (y0 - t2).shr::<17>(),
            )
        }
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code, unused_unsafe)]
mod neon {
    use super::kernels;
    use super::*;
    use core::arch::aarch64::*;

    #[derive(Clone, Copy)]
    struct N(int32x4_t);

    impl core::ops::Add for N {
        type Output = N;
        #[inline(always)]
        fn add(self, o: N) -> N {
            N(unsafe { vaddq_s32(self.0, o.0) })
        }
    }

    impl core::ops::Sub for N {
        type Output = N;
        #[inline(always)]
        fn sub(self, o: N) -> N {
            N(unsafe { vsubq_s32(self.0, o.0) })
        }
    }

    impl V4 for N {
        #[inline(always)]
        fn splat(x: i32) -> N {
            N(unsafe { vdupq_n_s32(x) })
        }
        #[inline(always)]
        fn mul(self, c: i32) -> N {
            N(unsafe { vmulq_n_s32(self.0, c) })
        }
        #[inline(always)]
        fn shl<const K: i32>(self) -> N {
            N(unsafe { vshlq_n_s32::<K>(self.0) })
        }
        #[inline(always)]
        fn shr<const K: i32>(self) -> N {
            N(unsafe { vshrq_n_s32::<K>(self.0) })
        }
        #[inline(always)]
        unsafe fn load_dq(c: *const i16, q: *const i16) -> N {
            N(unsafe { vmull_s16(vld1_s16(c), vld1_s16(q)) })
        }
        #[inline(always)]
        fn transpose(a: N, b: N, c: N, d: N) -> [N; 4] {
            unsafe {
                let ab = vtrnq_s32(a.0, b.0);
                let cd = vtrnq_s32(c.0, d.0);
                [
                    N(vcombine_s32(vget_low_s32(ab.0), vget_low_s32(cd.0))),
                    N(vcombine_s32(vget_low_s32(ab.1), vget_low_s32(cd.1))),
                    N(vcombine_s32(vget_high_s32(ab.0), vget_high_s32(cd.0))),
                    N(vcombine_s32(vget_high_s32(ab.1), vget_high_s32(cd.1))),
                ]
            }
        }
    }

    #[inline(always)]
    unsafe fn store8(oa: [N; 8], ob: [N; 8], out: *mut u8, stride: usize) {
        unsafe {
            let w: [uint8x8_t; 8] =
                core::array::from_fn(|x| vqmovun_s16(vcombine_s16(vqmovn_s32(oa[x].0), vqmovn_s32(ob[x].0))));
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
            let rows = [z00.0, z10.0, z01.0, z11.0, z00.1, z10.1, z01.1, z11.1];
            for (r, row) in rows.into_iter().enumerate() {
                vst1_u8(out.add(r * stride), vreinterpret_u8_u32(row));
            }
        }
    }

    /// # Safety
    /// `out` must be valid for 8 bytes at each of 8 rows `stride` apart.
    pub unsafe fn idct8(c: &[i16; 64], q: &[i16; 64], out: *mut u8, stride: usize) {
        unsafe {
            let (oa, ob) = kernels::full::<N>(c.as_ptr(), q.as_ptr());
            store8(oa, ob, out, stride);
        }
    }

    /// # Safety
    /// As `idct8`.
    pub unsafe fn idct8_corner(c: &[i16; 64], q: &[i16; 64], out: *mut u8, stride: usize) {
        unsafe {
            let (oa, ob) = kernels::corner::<N>(c.as_ptr(), q.as_ptr());
            store8(oa, ob, out, stride);
        }
    }

    /// # Safety
    /// `out` must be valid for 4 bytes at each of 4 rows `stride` apart.
    pub unsafe fn idct4(c: &[i16; 64], q: &[i16; 64], out: *mut u8, stride: usize) {
        unsafe {
            let rows = kernels::four::<N>(c.as_ptr(), q.as_ptr());
            for (i, r) in rows.into_iter().enumerate() {
                let n = vqmovn_s32(r.0);
                let b = vqmovun_s16(vcombine_s16(n, n));
                out.add(i * stride)
                    .cast::<u32>()
                    .write_unaligned(vget_lane_u32::<0>(vreinterpret_u32_u8(b)));
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[allow(unsafe_code, unused_unsafe)]
mod sse {
    use super::kernels;
    use super::*;
    use core::arch::x86_64::*;

    #[derive(Clone, Copy)]
    struct S(__m128i);

    impl core::ops::Add for S {
        type Output = S;
        #[inline(always)]
        fn add(self, o: S) -> S {
            S(unsafe { _mm_add_epi32(self.0, o.0) })
        }
    }

    impl core::ops::Sub for S {
        type Output = S;
        #[inline(always)]
        fn sub(self, o: S) -> S {
            S(unsafe { _mm_sub_epi32(self.0, o.0) })
        }
    }

    impl V4 for S {
        #[inline(always)]
        fn splat(x: i32) -> S {
            S(unsafe { _mm_set1_epi32(x) })
        }
        #[inline(always)]
        fn mul(self, c: i32) -> S {
            S(unsafe { _mm_mullo_epi32(self.0, _mm_set1_epi32(c)) })
        }
        #[inline(always)]
        fn shl<const K: i32>(self) -> S {
            S(unsafe { _mm_slli_epi32::<K>(self.0) })
        }
        #[inline(always)]
        fn shr<const K: i32>(self) -> S {
            S(unsafe { _mm_srai_epi32::<K>(self.0) })
        }
        #[inline(always)]
        unsafe fn load_dq(c: *const i16, q: *const i16) -> S {
            unsafe {
                let cv = _mm_cvtepi16_epi32(_mm_loadl_epi64(c.cast()));
                let qv = _mm_cvtepi16_epi32(_mm_loadl_epi64(q.cast()));
                S(_mm_mullo_epi32(cv, qv))
            }
        }
        #[inline(always)]
        fn transpose(a: S, b: S, c: S, d: S) -> [S; 4] {
            unsafe {
                let ab_lo = _mm_unpacklo_epi32(a.0, b.0);
                let cd_lo = _mm_unpacklo_epi32(c.0, d.0);
                let ab_hi = _mm_unpackhi_epi32(a.0, b.0);
                let cd_hi = _mm_unpackhi_epi32(c.0, d.0);
                [
                    S(_mm_unpacklo_epi64(ab_lo, cd_lo)),
                    S(_mm_unpackhi_epi64(ab_lo, cd_lo)),
                    S(_mm_unpacklo_epi64(ab_hi, cd_hi)),
                    S(_mm_unpackhi_epi64(ab_hi, cd_hi)),
                ]
            }
        }
    }

    #[inline(always)]
    unsafe fn store8(oa: [S; 8], ob: [S; 8], out: *mut u8, stride: usize) {
        unsafe {
            let w: [__m128i; 8] = core::array::from_fn(|x| {
                let words = _mm_packs_epi32(oa[x].0, ob[x].0);
                _mm_packus_epi16(words, words)
            });
            let a01 = _mm_unpacklo_epi8(w[0], w[1]);
            let a23 = _mm_unpacklo_epi8(w[2], w[3]);
            let a45 = _mm_unpacklo_epi8(w[4], w[5]);
            let a67 = _mm_unpacklo_epi8(w[6], w[7]);
            let lo0123 = _mm_unpacklo_epi16(a01, a23);
            let hi0123 = _mm_unpackhi_epi16(a01, a23);
            let lo4567 = _mm_unpacklo_epi16(a45, a67);
            let hi4567 = _mm_unpackhi_epi16(a45, a67);
            let r01 = _mm_unpacklo_epi32(lo0123, lo4567);
            let r23 = _mm_unpackhi_epi32(lo0123, lo4567);
            let r45 = _mm_unpacklo_epi32(hi0123, hi4567);
            let r67 = _mm_unpackhi_epi32(hi0123, hi4567);
            for (i, pair) in [r01, r23, r45, r67].into_iter().enumerate() {
                _mm_storel_epi64(out.add(2 * i * stride).cast(), pair);
                _mm_storel_epi64(out.add((2 * i + 1) * stride).cast(), _mm_srli_si128::<8>(pair));
            }
        }
    }

    /// # Safety
    /// The CPU must support SSE4.1 and `out` must be valid for 8 bytes at each of 8 rows `stride` apart.
    #[target_feature(enable = "sse4.1")]
    pub unsafe fn idct8(c: &[i16; 64], q: &[i16; 64], out: *mut u8, stride: usize) {
        unsafe {
            let (oa, ob) = kernels::full::<S>(c.as_ptr(), q.as_ptr());
            store8(oa, ob, out, stride);
        }
    }

    /// # Safety
    /// As `idct8`.
    #[target_feature(enable = "sse4.1")]
    pub unsafe fn idct8_corner(c: &[i16; 64], q: &[i16; 64], out: *mut u8, stride: usize) {
        unsafe {
            let (oa, ob) = kernels::corner::<S>(c.as_ptr(), q.as_ptr());
            store8(oa, ob, out, stride);
        }
    }

    /// # Safety
    /// The CPU must support SSE4.1 and `out` must be valid for 4 bytes at each of 4 rows `stride` apart.
    #[target_feature(enable = "sse4.1")]
    pub unsafe fn idct4(c: &[i16; 64], q: &[i16; 64], out: *mut u8, stride: usize) {
        unsafe {
            let rows = kernels::four::<S>(c.as_ptr(), q.as_ptr());
            for (i, r) in rows.into_iter().enumerate() {
                let words = _mm_packs_epi32(r.0, r.0);
                let bytes = _mm_packus_epi16(words, words);
                out.add(i * stride)
                    .cast::<i32>()
                    .write_unaligned(_mm_cvtsi128_si32(bytes));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    fn random_block(rng: &mut Rng, extent: usize, magnitude: i64) -> [i16; 64] {
        let mut c = [0i16; 64];
        for row in 0..extent {
            for col in 0..extent {
                if !rng.next().is_multiple_of(3) {
                    c[row * 8 + col] = ((rng.next() % (2 * magnitude as u64 + 1)) as i64 - magnitude) as i16;
                }
            }
        }
        c
    }

    fn random_quant(rng: &mut Rng) -> Quant {
        let mut q = [1u16; 64];
        for v in &mut q {
            *v = (rng.next() % 120 + 1) as u16;
        }
        Quant::new(q)
    }

    #[test]
    fn vector_idct_equals_the_scalar_reference_for_every_size() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for round in 0..20_000 {
            let extent = [1, 2, 3, 4, 8][round % 5];
            let magnitude = [3, 40, 300, 1000][round % 4];
            let c = random_block(&mut rng, extent, magnitude);
            let q = random_quant(&mut rng);
            let mut want = [0u8; 8 * 8];
            let mut got = [0u8; 8 * 8];
            scalar::idct8(&c, &q.q, &mut want, 8);
            idct::<8>(&c, &q, &mut got, 8);
            assert_eq!(want, got, "8x8 round {round}");
            if extent <= 4 {
                let mut corner = [0u8; 8 * 8];
                idct8_corner(&c, &q, &mut corner, 8);
                assert_eq!(want, corner, "corner round {round}");
            }
            let mut want4 = [0u8; 4 * 4];
            let mut got4 = [0u8; 4 * 4];
            scalar::idct4(&c, &q.q, &mut want4, 4);
            idct::<4>(&c, &q, &mut got4, 4);
            assert_eq!(want4, got4, "4x4 round {round}");
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    #[allow(unsafe_code)]
    fn sse_kernels_equal_the_scalar_reference() {
        if !std::arch::is_x86_feature_detected!("sse4.1") {
            return;
        }
        let mut rng = Rng(0xD1B5_4A32_D192_ED03);
        for round in 0..5_000 {
            let extent = [1, 3, 4, 8][round % 4];
            let c = random_block(&mut rng, extent, [5, 90, 700][round % 3]);
            let q = random_quant(&mut rng);
            let mut want = [0u8; 64];
            scalar::idct8(&c, &q.q, &mut want, 8);
            let (mut full, mut corner) = ([0u8; 64], [0u8; 64]);
            // SAFETY: SSE4.1 was detected above and both buffers hold 8 rows of 8 bytes.
            unsafe {
                sse::idct8(&c, &q.q16, full.as_mut_ptr(), 8);
                if extent <= 4 {
                    sse::idct8_corner(&c, &q.q16, corner.as_mut_ptr(), 8);
                    assert_eq!(want, corner, "corner round {round}");
                }
            }
            assert_eq!(want, full, "full round {round}");
            let (mut want4, mut got4) = ([0u8; 16], [0u8; 16]);
            scalar::idct4(&c, &q.q, &mut want4, 4);
            // SAFETY: as above, four rows of four bytes.
            unsafe { sse::idct4(&c, &q.q16, got4.as_mut_ptr(), 4) };
            assert_eq!(want4, got4, "4x4 round {round}");
        }
    }

    #[test]
    fn dc_only_shortcut_equals_the_full_transform() {
        for dc in (-2100..2100).step_by(7) {
            for q0 in [1u16, 3, 16, 255] {
                if (i32::from(dc) * i32::from(q0)).abs() > 100_000 {
                    continue;
                }
                let mut c = [0i16; 64];
                c[0] = dc;
                let q = Quant::new([q0; 64]);
                for s in [8usize, 4, 2, 1] {
                    let mut want = [0u8; 64];
                    let mut got = [0u8; 64];
                    match s {
                        8 => {
                            idct::<8>(&c, &q, &mut want, s);
                            idct_dc::<8>(dc, q0, &mut got, s)
                        }
                        4 => {
                            idct::<4>(&c, &q, &mut want, s);
                            idct_dc::<4>(dc, q0, &mut got, s)
                        }
                        2 => {
                            idct::<2>(&c, &q, &mut want, s);
                            idct_dc::<2>(dc, q0, &mut got, s)
                        }
                        _ => {
                            idct::<1>(&c, &q, &mut want, s);
                            idct_dc::<1>(dc, q0, &mut got, s)
                        }
                    }
                    assert_eq!(want[..s * s], got[..s * s], "dc {dc} q {q0} size {s}");
                }
            }
        }
    }
}
