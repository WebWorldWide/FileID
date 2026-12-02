// SPDX-License-Identifier: Apache-2.0
//! IEEE 754 binary16 conversion with round-to-nearest-even.

pub fn f16_to_f32(h: u16) -> f32 {
    let sign = u32::from(h & 0x8000) << 16;
    let exp = u32::from((h >> 10) & 0x1f);
    let frac = u32::from(h & 0x3ff);
    let bits = match (exp, frac) {
        (0, 0) => sign,
        (0, _) => {
            let shift = frac.leading_zeros() - 21;
            let frac = (frac << shift) & 0x3ff;
            sign | ((127 - 15 + 1 - shift) << 23) | (frac << 13)
        }
        (0x1f, _) => sign | 0x7f80_0000 | (frac << 13),
        _ => sign | ((exp + 127 - 15) << 23) | (frac << 13),
    };
    f32::from_bits(bits)
}

pub fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let frac = bits & 0x007f_ffff;
    if exp == 0xff {
        let payload = if frac == 0 {
            0
        } else {
            0x0200 | (frac >> 13) as u16
        };
        return sign | 0x7c00 | payload;
    }
    let unbiased = exp - 127;
    if unbiased > 15 {
        return sign | 0x7c00;
    }
    if unbiased >= -14 {
        let half_exp = (unbiased + 15) as u32;
        let rounded = round_shift(frac, 13);
        return sign | ((half_exp << 10) + rounded) as u16;
    }
    if unbiased < -25 {
        return sign;
    }
    let mantissa = frac | 0x0080_0000;
    let shift = (13 + (-14 - unbiased)) as u32;
    sign | round_shift(mantissa, shift) as u16
}

/// Rounds a double to half precision, nearest-even; used to emulate half-precision arithmetic
/// whose exact result fits in a double.
pub fn f64_to_f16(value: f64) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 48) & 0x8000) as u16;
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & 0x000f_ffff_ffff_ffff;
    if exp == 0x7ff {
        let payload = if frac == 0 { 0 } else { 0x0200 };
        return sign | 0x7c00 | payload;
    }
    if exp == 0 {
        return sign;
    }
    let unbiased = exp - 1023;
    let mantissa = frac | (1 << 52);
    if unbiased > 15 {
        return sign | 0x7c00;
    }
    if unbiased >= -14 {
        let rounded = round_shift64(mantissa, 42) as u32;
        let half_exp = (unbiased + 15) as u32;
        let packed = (half_exp << 10) + (rounded - (1 << 10));
        if packed >= 0x7c00 {
            return sign | 0x7c00;
        }
        return sign | packed as u16;
    }
    if unbiased < -26 {
        return sign;
    }
    let shift = (42 + (-14 - unbiased)) as u32;
    sign | round_shift64(mantissa, shift) as u16
}

fn round_shift64(value: u64, shift: u32) -> u64 {
    let kept = value >> shift;
    let remainder = value & ((1u64 << shift) - 1);
    let half = 1u64 << (shift - 1);
    if remainder > half || (remainder == half && kept & 1 == 1) {
        kept + 1
    } else {
        kept
    }
}

/// `a * b + c` with a single rounding to half precision.
pub fn f16_fma(a: u16, b: u16, c: u16) -> u16 {
    f64_to_f16(f64::from(f16_to_f32(a)) * f64::from(f16_to_f32(b)) + f64::from(f16_to_f32(c)))
}

pub fn f16_mul(a: u16, b: u16) -> u16 {
    f64_to_f16(f64::from(f16_to_f32(a)) * f64::from(f16_to_f32(b)))
}

pub fn f16_add(a: u16, b: u16) -> u16 {
    f64_to_f16(f64::from(f16_to_f32(a)) + f64::from(f16_to_f32(b)))
}

fn round_shift(value: u32, shift: u32) -> u32 {
    let kept = value >> shift;
    let remainder = value & ((1 << shift) - 1);
    let half = 1 << (shift - 1);
    if remainder > half || (remainder == half && kept & 1 == 1) {
        kept + 1
    } else {
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_to_f32(h: u16) -> f64 {
        let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
        let exp = i32::from((h >> 10) & 0x1f);
        let frac = f64::from(h & 0x3ff);
        match exp {
            0 => sign * frac * 2f64.powi(-24),
            31 if frac == 0.0 => sign * f64::INFINITY,
            31 => f64::NAN,
            _ => sign * (1.0 + frac / 1024.0) * 2f64.powi(exp - 15),
        }
    }

    #[test]
    fn every_half_decodes_to_the_closed_form_value() {
        for h in 0..=u16::MAX {
            let got = f64::from(f16_to_f32(h));
            let want = reference_to_f32(h);
            assert!(
                (got.is_nan() && want.is_nan()) || got == want,
                "pattern {h:#06x}: {got} != {want}"
            );
        }
    }

    #[test]
    fn every_non_nan_half_round_trips() {
        for h in 0..=u16::MAX {
            if (h & 0x7c00) == 0x7c00 && (h & 0x3ff) != 0 {
                assert!(f16_to_f32(h).is_nan());
                continue;
            }
            assert_eq!(f32_to_f16(f16_to_f32(h)), h, "pattern {h:#06x}");
        }
    }

    #[test]
    fn double_rounding_agrees_with_single_precision_rounding_everywhere() {
        let mut x = 1.0e-9f32;
        while x < 70000.0 {
            for signed in [x, -x] {
                assert_eq!(
                    f64_to_f16(f64::from(signed)),
                    f32_to_f16(signed),
                    "{signed}"
                );
            }
            x *= 1.0003;
        }
        for h in 0..=u16::MAX {
            if (h & 0x7c00) != 0x7c00 {
                assert_eq!(f64_to_f16(f64::from(f16_to_f32(h))), h, "pattern {h:#06x}");
            }
        }
        assert_eq!(f64_to_f16(65520.0), 0x7c00);
        assert_eq!(f64_to_f16(1.0 + 2f64.powi(-11)), 0x3c00);
        assert_eq!(f64_to_f16(1.0 + 3.0 * 2f64.powi(-11)), 0x3c02);
    }

    #[test]
    fn half_precision_fused_multiply_add_rounds_once() {
        let one = f32_to_f16(1.0);
        let tiny = f32_to_f16(2f32.powi(-11));
        let big = f32_to_f16(1024.0);
        assert_eq!(f16_fma(tiny, tiny, one), one);
        assert_eq!(
            f16_fma(big, f32_to_f16(32.0), f32_to_f16(-1000.0)),
            f32_to_f16(31776.0)
        );
        assert_eq!(f16_mul(f32_to_f16(3.0), f32_to_f16(0.5)), f32_to_f16(1.5));
        assert_eq!(f16_add(one, tiny), one);
    }

    #[test]
    fn midpoints_round_to_even() {
        let one = f16_to_f32(0x3c00);
        let step = 2f32.powi(-10);
        assert_eq!(f32_to_f16(one + step / 2.0), 0x3c00);
        assert_eq!(f32_to_f16(one + step * 1.5), 0x3c02);
        assert_eq!(f32_to_f16(one + step / 2.0 + 2f32.powi(-20)), 0x3c01);
    }

    #[test]
    fn overflow_underflow_and_specials() {
        assert_eq!(f32_to_f16(65504.0), 0x7bff);
        assert_eq!(f32_to_f16(65520.0), 0x7c00);
        assert_eq!(f32_to_f16(1e9), 0x7c00);
        assert_eq!(f32_to_f16(-1e9), 0xfc00);
        assert_eq!(f32_to_f16(1e-9), 0);
        assert_eq!(f32_to_f16(-0.0), 0x8000);
        assert_eq!(f32_to_f16(2f32.powi(-25)), 0);
        assert_eq!(f32_to_f16(2f32.powi(-25) * 1.01), 1);
        assert_eq!(f32_to_f16(f32::INFINITY), 0x7c00);
        assert!(f16_to_f32(f32_to_f16(f32::NAN)).is_nan());
    }

    #[test]
    fn dense_f32_sweep_stays_within_half_ulp() {
        let mut x = 1.0e-6f32;
        while x < 60000.0 {
            let back = f16_to_f32(f32_to_f16(x));
            let tolerance = x * 2f32.powi(-11) + 2f32.powi(-25);
            assert!((back - x).abs() <= tolerance, "{x} -> {back}");
            x *= 1.0007;
        }
    }
}
