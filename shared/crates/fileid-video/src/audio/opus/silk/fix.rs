//! Fixed-point helpers with the exact semantics of the SILK reference macros (64-bit variants).

#[inline]
pub fn smulwb(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b as i16)) >> 16) as i32
}

#[inline]
pub fn smlawb(a: i32, b: i32, c: i32) -> i32 {
    a.wrapping_add(smulwb(b, c))
}

#[inline]
pub fn smulww(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 16) as i32
}

#[inline]
pub fn smlaww(a: i32, b: i32, c: i32) -> i32 {
    a.wrapping_add(smulww(b, c))
}

#[inline]
pub fn smulbb(a: i32, b: i32) -> i32 {
    i32::from(a as i16) * i32::from(b as i16)
}

#[inline]
pub fn smlabb(a: i32, b: i32, c: i32) -> i32 {
    a.wrapping_add(i32::from(b as i16) * i32::from(c as i16))
}

#[inline]
pub fn smmul(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 32) as i32
}

#[inline]
pub fn rshift_round(a: i32, shift: u32) -> i32 {
    if shift == 1 { (a >> 1) + (a & 1) } else { (a >> (shift - 1)).wrapping_add(1) >> 1 }
}

#[inline]
pub fn rshift_round64(a: i64, shift: u32) -> i64 {
    if shift == 1 { (a >> 1) + (a & 1) } else { (a >> (shift - 1)).wrapping_add(1) >> 1 }
}

#[inline]
pub fn sat16(a: i32) -> i32 {
    a.clamp(i32::from(i16::MIN), i32::from(i16::MAX))
}

#[inline]
pub fn add_sat32(a: i32, b: i32) -> i32 {
    a.saturating_add(b)
}

#[inline]
pub fn sub_sat32(a: i32, b: i32) -> i32 {
    a.saturating_sub(b)
}

#[inline]
pub fn lshift_sat32(a: i32, shift: u32) -> i32 {
    a.clamp(i32::MIN >> shift, i32::MAX >> shift) << shift
}

#[inline]
pub fn clz32(a: i32) -> i32 {
    a.leading_zeros() as i32
}

#[inline]
pub fn abs32(a: i32) -> i32 {
    a.wrapping_abs()
}

pub fn lin2log(in_lin: i32) -> i32 {
    let lz = clz32(in_lin);
    let frac_q7 = (in_lin as u32).rotate_right((24 - lz) as u32) as i32 & 0x7f;
    smlawb(frac_q7, frac_q7.wrapping_mul(128 - frac_q7), 179).wrapping_add((31 - lz) << 7)
}

pub fn log2lin(in_log_q7: i32) -> i32 {
    if in_log_q7 < 0 {
        return 0;
    } else if in_log_q7 >= 3967 {
        return i32::MAX;
    }
    let out = 1i32 << (in_log_q7 >> 7);
    let frac_q7 = in_log_q7 & 0x7f;
    let adj = smlawb(frac_q7, smulbb(frac_q7, 128 - frac_q7), -174);
    if in_log_q7 < 2048 {
        out.wrapping_add(out.wrapping_mul(adj) >> 7)
    } else {
        out.wrapping_add((out >> 7).wrapping_mul(adj))
    }
}

pub fn div32_var_q(a32: i32, b32: i32, qres: i32) -> i32 {
    let a_headrm = clz32(abs32(a32)) - 1;
    let a32_nrm = a32 << a_headrm;
    let b_headrm = clz32(abs32(b32)) - 1;
    let b32_nrm = b32 << b_headrm;
    let b32_inv = (i32::MAX >> 2) / (b32_nrm >> 16);
    let mut result = smulwb(a32_nrm, b32_inv);
    let a32_nrm = a32_nrm.wrapping_sub(smmul(b32_nrm, result).wrapping_shl(3));
    result = smlawb(result, a32_nrm, b32_inv);
    let lshift = 29 + a_headrm - b_headrm - qres;
    if lshift < 0 {
        lshift_sat32(result, (-lshift) as u32)
    } else if lshift < 32 {
        result >> lshift
    } else {
        0
    }
}

pub fn inverse32_var_q(b32: i32, qres: i32) -> i32 {
    let b_headrm = clz32(abs32(b32)) - 1;
    let b32_nrm = b32 << b_headrm;
    let b32_inv = (i32::MAX >> 2) / (b32_nrm >> 16);
    let mut result = b32_inv << 16;
    let err_q32 = ((1i32 << 29).wrapping_sub(smulwb(b32_nrm, b32_inv))) << 3;
    result = smlaww(result, err_q32, b32_inv);
    let lshift = 61 - b_headrm - qres;
    if lshift <= 0 {
        lshift_sat32(result, (-lshift) as u32)
    } else if lshift < 32 {
        result >> lshift
    } else {
        0
    }
}
