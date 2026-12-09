//! Shortest round-trip float text, byte-identical to serde_json 1.0.157 (which formats with zmij).
//!
//! The decimal conversion follows Żmij, a Schubfach variant: one 128-bit (f32) or 192-bit (f64) multiplication by a
//! power of ten yields the 16-digit (8-digit for f32) candidate, its rounding direction and the optional extra digit.
//! Ported from Victor Zverovich's C++ (https://github.com/vitaut/zmij, MIT, Copyright (c) 2025 Victor Zverovich) via
//! David Tolnay's Rust port (https://github.com/dtolnay/zmij, MIT) without its SIMD and unsafe code; see DECISIONS.md.
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
//! documentation files (the "Software"), to deal in the Software without restriction, including without limitation
//! the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to
//! permit persons to whom the Software is furnished to do so, subject to the following conditions: The above copyright
//! notice and this permission notice shall be included in all copies or substantial portions of the Software.
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
//! WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
//! COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
//! OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

use crate::pow10::{POW10, POW10_MIN};

const EXTRA_SHIFT: u32 = 6;

struct Decimal {
    sig: u64,
    exp: i32,
    last_digit: u8,
    has_last_digit: bool,
}

#[inline]
fn umul128_hi64(x: u64, y: u64) -> u64 {
    ((u128::from(x) * u128::from(y)) >> 64) as u64
}

#[inline]
fn umul128_add_hi64(x: u64, y: u64, c: u64) -> u64 {
    ((u128::from(x) * u128::from(y) + u128::from(c)) >> 64) as u64
}

/// The high 128 bits of the 192-bit product `(hi:lo) * y`.
#[inline]
fn umul192_hi128(hi: u64, lo: u64, y: u64) -> (u64, u64) {
    let p = u128::from(hi) * u128::from(y);
    let low = (p as u64).wrapping_add(umul128_hi64(lo, y));
    ((p >> 64) as u64 + u64::from(low < p as u64), low)
}

/// floor(log10(2^bin_exp)), or floor(log10(3/4 * 2^bin_exp)) for the asymmetric interval below a power of two.
#[inline]
const fn dec_exp_of(bin_exp: i32, regular: bool) -> i32 {
    (bin_exp * 315_653 - (!regular as i32) * 131_072) >> 20
}

/// Aligns the product so its fractional part always starts at the same bit, whatever binary exponent maps to `dec_exp`
/// (`EXTRA_SHIFT` included; the alignment alone can be slightly negative).
#[inline]
const fn exp_shift(bin_exp: i32, dec_exp: i32) -> u32 {
    let pow10_bin_exp = (-dec_exp * 217_707) >> 16;
    (bin_exp + pow10_bin_exp + 1 + EXTRA_SHIFT as i32) as u32
}

/// `exp_shift` for every f64 biased exponent on the regular path, so the shift does not wait on the decimal exponent.
static F64_SHIFTS: [u8; 2048] = {
    let mut table = [0u8; 2048];
    let mut raw = 0;
    while raw < 2048 {
        let bin_exp = if raw == 0 { 1 - 1075 } else { raw as i32 - 1075 };
        table[raw] = exp_shift(bin_exp, dec_exp_of(bin_exp, true) + 1) as u8;
        raw += 1;
    }
    table
};

#[inline]
fn pow10(dec_exp: i32) -> (u64, u64) {
    POW10[(dec_exp - POW10_MIN) as usize]
}

/// `bin_sig * 2^bin_exp` as a shorter candidate `sig` (15-16 digits for f64, 7-8 for f32) scaled by `10^(exp + 1)`,
/// plus the extra digit to append when neither rounding of the candidate stays inside the round-trip interval.
#[inline]
fn to_decimal(bin_sig: u64, bin_exp: i32, regular: bool, f32_width: bool, f64_shift: u32) -> Decimal {
    if !regular {
        let dec_exp = dec_exp_of(bin_exp, false);
        let shift = exp_shift(bin_exp, dec_exp + 1);
        let (p_hi, p_lo) = pow10(-dec_exp - 1);
        let (hi, lo) = umul192_hi128(p_hi, p_lo, bin_sig << shift);
        let mut integral = hi >> EXTRA_SHIFT;
        let fractional = (hi << (64 - EXTRA_SHIFT)) | (lo >> EXTRA_SHIFT);
        let half_ulp = p_hi >> (EXTRA_SHIFT + 1 - shift);
        let round_up = half_ulp > u64::MAX - fractional;
        let round_down = (half_ulp >> 1) > fractional;
        integral += u64::from(round_up);
        let mut digit = umul128_add_hi64(fractional, 10, (1 << 63) - 1) as i32;
        let lowest = umul128_add_hi64(fractional.wrapping_sub(half_ulp >> 1), 10, !0) as i32;
        if digit < lowest {
            digit = lowest;
        }
        return Decimal {
            sig: integral,
            exp: dec_exp,
            last_digit: digit as u8,
            has_last_digit: !(round_up || round_down),
        };
    }
    let dec_exp = dec_exp_of(bin_exp, true);
    let even = 1 - (bin_sig & 1);
    if f32_width {
        let shift = exp_shift(bin_exp, dec_exp + 1);
        const F32_SHIFT: u32 = 34;
        let shift = shift + (F32_SHIFT - EXTRA_SHIFT);
        let p_hi = pow10(-dec_exp - 1).0;
        let p = umul128_hi64(p_hi + 1, bin_sig << shift);
        let mut integral = p >> F32_SHIFT;
        let fractional = p & ((1 << F32_SHIFT) - 1);
        let half_ulp = (p_hi >> (65 - shift)) + even;
        let round_up = ((fractional + half_ulp) >> F32_SHIFT) != 0;
        let round_down = half_ulp > fractional;
        integral += u64::from(round_up);
        let mut digit = ((fractional * 10 + (1 << (F32_SHIFT - 1))) >> F32_SHIFT) as u8;
        if fractional == 1 << (F32_SHIFT - 2) {
            digit = 2;
        }
        return Decimal {
            sig: integral,
            exp: dec_exp,
            last_digit: digit,
            has_last_digit: !(round_up || round_down),
        };
    }
    let shift = f64_shift;
    let (p_hi, p_lo) = pow10(-dec_exp - 1);
    let (hi, lo) = umul192_hi128(p_hi, p_lo, bin_sig << shift);
    let mut integral = hi >> EXTRA_SHIFT;
    let fractional = (hi << (64 - EXTRA_SHIFT)) | (lo >> EXTRA_SHIFT);
    let half_ulp = (p_hi >> (EXTRA_SHIFT + 1 - shift)) + even;
    let round_up = fractional.wrapping_add(half_ulp) < fractional;
    let round_down = half_ulp > fractional;
    integral += u64::from(round_up);
    // The +6 bias settles boundary cases Żmij's verifier found; exact .25 rounds down to 2.
    let mut digit = umul128_add_hi64(fractional, 10, (1 << 63) + 6) as u8;
    if fractional == 1 << 62 {
        digit = 2;
    }
    Decimal {
        sig: integral,
        exp: dec_exp,
        last_digit: digit,
        has_last_digit: !(round_up || round_down),
    }
}

/// Eight decimal digits of `n < 10^8` as one big-endian ASCII word, three SWAR steps (10^4, 10^2, 10).
#[inline]
fn bcd8(n: u64) -> u64 {
    const DIV10K: u64 = (1 << 40) / 10_000 + 1;
    const NEG10K: u64 = (1 << 32) - 10_000;
    const DIV100: u64 = (1 << 19) / 100 + 1;
    const NEG100: u64 = (1 << 16) - 100;
    const DIV10: u64 = (1 << 10) / 10 + 1;
    const NEG10: u64 = (1 << 8) - 10;
    let abcd_efgh = n + NEG10K * ((n * DIV10K) >> 40);
    let ab_cd_ef_gh = abcd_efgh + NEG100 * (((abcd_efgh * DIV100) >> 19) & 0x7f_0000_007f);
    ab_cd_ef_gh + NEG10 * (((ab_cd_ef_gh * DIV10) >> 10) & 0x000f_000f_000f_000f)
}

/// Digits up to the last non-zero one in a `bcd8` word.
#[inline]
fn significant(bcd: u64) -> usize {
    8 - (bcd | 1 << 63).trailing_zeros() as usize / 8
}

const ZEROS: u64 = 0x3030_3030_3030_3030;

/// A float's digits as ASCII: the first sixteen big-endian in `head` (`'0'`-padded), the seventeenth in `tail`
/// (`'0'` when absent), `len` of them significant, and the decimal point `point` digits after the first (zero or
/// negative: that many zeros between the point and the first digit).
pub(crate) struct Digits {
    pub head: u128,
    pub tail: u8,
    pub len: usize,
    pub point: isize,
}

pub(crate) fn f64_digits(bits: u64) -> Digits {
    const THRESHOLD: u64 = 1_000_000_000_000_000;
    let raw_exp = ((bits >> 52) & 0x7ff) as i32;
    let bin_sig = bits & ((1 << 52) - 1);
    let dec = if raw_exp == 0 {
        normalize_subnormal(
            to_decimal(bin_sig, 1 - 1075, true, false, u32::from(F64_SHIFTS[0])),
            THRESHOLD,
        )
    } else {
        to_decimal(
            bin_sig | 1 << 52,
            raw_exp - 1075,
            bin_sig != 0,
            false,
            u32::from(F64_SHIFTS[raw_exp as usize]),
        )
    };
    let has_extra = dec.sig >= THRESHOLD;
    let high = bcd8(dec.sig / 100_000_000);
    let low = bcd8(dec.sig % 100_000_000);
    let field = (u128::from(high + ZEROS) << 64) | u128::from(low + ZEROS);
    let last = dec.last_digit * u8::from(dec.has_last_digit);
    let significant_field = if low == 0 {
        significant(high)
    } else {
        8 + significant(low)
    };
    let len = if dec.has_last_digit { 17 } else { significant_field } - usize::from(!has_extra);
    // Without the extra digit the field starts with a '0': drop it and pull the last digit in. Branch-free, as
    // both conditions are data-dependent coin flips.
    let short = u32::from(!has_extra);
    let head = (field << (8 * short)) | u128::from(u32::from(b'0' + last) * short);
    let tail = b'0' + last * u8::from(has_extra);
    Digits {
        head,
        tail,
        len,
        point: (dec.exp + 16 + i32::from(has_extra)) as isize,
    }
}

pub(crate) fn f32_digits(bits: u32) -> Digits {
    const THRESHOLD: u64 = 10_000_000;
    let raw_exp = ((bits >> 23) & 0xff) as i32;
    let bin_sig = u64::from(bits & ((1 << 23) - 1));
    let mut dec = if raw_exp == 0 {
        normalize_subnormal(to_decimal(bin_sig, 1 - 150, true, true, 0), THRESHOLD)
    } else {
        to_decimal(bin_sig | 1 << 23, raw_exp - 150, bin_sig != 0, true, 0)
    };
    let has_extra = dec.sig >= THRESHOLD;
    let mut point = dec.exp + 8 + i32::from(has_extra);
    if dec.sig < 1_000_000 {
        dec.sig = 10 * dec.sig
            + if dec.has_last_digit {
                u64::from(dec.last_digit)
            } else {
                0
            };
        dec.has_last_digit = false;
        point -= 1;
    }
    let bcd = bcd8(dec.sig);
    let last = u64::from(b'0' + if dec.has_last_digit { dec.last_digit } else { 0 });
    let len = if dec.has_last_digit { 9 } else { significant(bcd) } - usize::from(!has_extra);
    let field = bcd + ZEROS;
    let (high, low) = if has_extra {
        (field, (last << 56) | (ZEROS >> 8))
    } else {
        ((field << 8) | last, ZEROS)
    };
    Digits {
        head: (u128::from(high) << 64) | u128::from(low),
        tail: b'0',
        len,
        point: point as isize,
    }
}

/// A subnormal's candidate can be short; widen it to the normal digit count and split off the last digit again.
fn normalize_subnormal(d: Decimal, threshold: u64) -> Decimal {
    let mut sig = d.sig * 10 + if d.has_last_digit { u64::from(d.last_digit) } else { 0 };
    let mut exp = d.exp;
    while sig < threshold {
        sig *= 10;
        exp -= 1;
    }
    let last = (sig % 10) as u8;
    Decimal {
        sig: sig / 10,
        exp,
        last_digit: last,
        has_last_digit: last != 0,
    }
}
