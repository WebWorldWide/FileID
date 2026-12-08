//! Shortest round-trip decimal digits of a float (Ryu), with exact ties rounded to even as serde_json does.

use crate::ryu_tables::{POW5_BITCOUNT, POW5_INV_BITCOUNT, POW5_INV_SPLIT, POW5_SPLIT};

/// `mantissa * 10^exponent`, with the fewest digits that read back as the same float.
pub(crate) struct Decimal {
    pub mantissa: u64,
    pub exponent: i32,
}

fn pow5bits(e: i32) -> i32 {
    (((e as u32) * 1_217_359) >> 19) as i32 + 1
}

fn log10_pow2(e: i32) -> u32 {
    ((e as u32) * 78_913) >> 18
}

fn log10_pow5(e: i32) -> u32 {
    ((e as u32) * 732_923) >> 20
}

fn pow5_factor(mut value: u64) -> u32 {
    let mut count = 0;
    while value.is_multiple_of(5) {
        value /= 5;
        count += 1;
    }
    count
}

fn multiple_of_power_of_5(value: u64, p: u32) -> bool {
    pow5_factor(value) >= p
}

fn multiple_of_power_of_2(value: u64, p: u32) -> bool {
    value & ((1u64 << p) - 1) == 0
}

fn mul_shift_64(m: u64, mul: (u64, u64), j: u32) -> u64 {
    let low = u128::from(m) * u128::from(mul.0);
    let high = u128::from(m) * u128::from(mul.1);
    (((low >> 64) + high) >> (j - 64)) as u64
}

pub(crate) fn f64_digits(bits: u64) -> Decimal {
    const MANTISSA_BITS: u32 = 52;
    const BIAS: i32 = 1023;
    let ieee_mantissa = bits & ((1u64 << MANTISSA_BITS) - 1);
    let ieee_exponent = ((bits >> MANTISSA_BITS) & 0x7ff) as u32;
    let (e2, m2) = if ieee_exponent == 0 {
        (1 - BIAS - MANTISSA_BITS as i32 - 2, ieee_mantissa)
    } else {
        (
            ieee_exponent as i32 - BIAS - MANTISSA_BITS as i32 - 2,
            (1u64 << MANTISSA_BITS) | ieee_mantissa,
        )
    };
    let accept_bounds = m2 & 1 == 0;
    let mv = 4 * m2;
    let mm_shift = u64::from(ieee_mantissa != 0 || ieee_exponent <= 1);
    let (mut vr, mut vp, mut vm);
    let e10;
    let mut vm_is_trailing_zeros = false;
    let mut vr_is_trailing_zeros = false;
    if e2 >= 0 {
        let q = log10_pow2(e2) - u32::from(e2 > 3);
        e10 = q as i32;
        let k = POW5_INV_BITCOUNT + pow5bits(q as i32) - 1;
        let j = (-e2 + q as i32 + k) as u32;
        let mul = POW5_INV_SPLIT[q as usize];
        vr = mul_shift_64(mv, mul, j);
        vp = mul_shift_64(mv + 2, mul, j);
        vm = mul_shift_64(mv - 1 - mm_shift, mul, j);
        if q <= 21 {
            if mv.is_multiple_of(5) {
                vr_is_trailing_zeros = multiple_of_power_of_5(mv, q);
            } else if accept_bounds {
                vm_is_trailing_zeros = multiple_of_power_of_5(mv - 1 - mm_shift, q);
            } else {
                vp -= u64::from(multiple_of_power_of_5(mv + 2, q));
            }
        }
    } else {
        let q = log10_pow5(-e2) - u32::from(-e2 > 1);
        e10 = q as i32 + e2;
        let i = -e2 - q as i32;
        let k = pow5bits(i) - POW5_BITCOUNT;
        let j = (q as i32 - k) as u32;
        let mul = POW5_SPLIT[i as usize];
        vr = mul_shift_64(mv, mul, j);
        vp = mul_shift_64(mv + 2, mul, j);
        vm = mul_shift_64(mv - 1 - mm_shift, mul, j);
        if q <= 1 {
            vr_is_trailing_zeros = true;
            if accept_bounds {
                vm_is_trailing_zeros = mm_shift == 1;
            } else {
                vp -= 1;
            }
        } else if q < 63 {
            vr_is_trailing_zeros = multiple_of_power_of_2(mv, q);
        }
    }
    let mut removed = 0i32;
    let mut last_removed_digit = 0u64;
    let mantissa = if vm_is_trailing_zeros || vr_is_trailing_zeros {
        while vp / 10 > vm / 10 {
            vm_is_trailing_zeros &= vm % 10 == 0;
            vr_is_trailing_zeros &= last_removed_digit == 0;
            last_removed_digit = vr % 10;
            vr /= 10;
            vp /= 10;
            vm /= 10;
            removed += 1;
        }
        if vm_is_trailing_zeros {
            while vm % 10 == 0 {
                vr_is_trailing_zeros &= last_removed_digit == 0;
                last_removed_digit = vr % 10;
                vr /= 10;
                vm /= 10;
                removed += 1;
            }
        }
        if vr_is_trailing_zeros && last_removed_digit == 5 && vr % 2 == 0 {
            last_removed_digit = 4;
        }
        vr + u64::from((vr == vm && (!accept_bounds || !vm_is_trailing_zeros)) || last_removed_digit >= 5)
    } else {
        let mut round_up = false;
        if vp / 100 > vm / 100 {
            round_up = vr % 100 >= 50;
            vr /= 100;
            vp /= 100;
            vm /= 100;
            removed += 2;
        }
        while vp / 10 > vm / 10 {
            round_up = vr % 10 >= 5;
            vr /= 10;
            vp /= 10;
            vm /= 10;
            removed += 1;
        }
        vr + u64::from(vr == vm || round_up)
    };
    Decimal {
        mantissa,
        exponent: e10 + removed,
    }
}

fn mul_shift_32(m: u32, factor: u64, shift: i32) -> u32 {
    let low = u64::from(m) * (factor & 0xffff_ffff);
    let high = u64::from(m) * (factor >> 32);
    (((low >> 32) + high) >> (shift - 32)) as u32
}

const F32_POW5_INV_BITCOUNT: i32 = POW5_INV_BITCOUNT - 64;
const F32_POW5_BITCOUNT: i32 = POW5_BITCOUNT - 64;

fn mul_pow5_inv_div_pow2(m: u32, q: u32, j: i32) -> u32 {
    mul_shift_32(m, POW5_INV_SPLIT[q as usize].1 + 1, j)
}

fn mul_pow5_div_pow2(m: u32, i: u32, j: i32) -> u32 {
    mul_shift_32(m, POW5_SPLIT[i as usize].1, j)
}

pub(crate) fn f32_digits(bits: u32) -> Decimal {
    const MANTISSA_BITS: u32 = 23;
    const BIAS: i32 = 127;
    let ieee_mantissa = bits & ((1u32 << MANTISSA_BITS) - 1);
    let ieee_exponent = (bits >> MANTISSA_BITS) & 0xff;
    let (e2, m2) = if ieee_exponent == 0 {
        (1 - BIAS - MANTISSA_BITS as i32 - 2, ieee_mantissa)
    } else {
        (
            ieee_exponent as i32 - BIAS - MANTISSA_BITS as i32 - 2,
            (1u32 << MANTISSA_BITS) | ieee_mantissa,
        )
    };
    let accept_bounds = m2 & 1 == 0;
    let mv = 4 * m2;
    let mp = 4 * m2 + 2;
    let mm_shift = u32::from(ieee_mantissa != 0 || ieee_exponent <= 1);
    let mm = 4 * m2 - 1 - mm_shift;
    let (mut vr, mut vp, mut vm);
    let e10;
    let mut vm_is_trailing_zeros = false;
    let mut vr_is_trailing_zeros = false;
    let mut last_removed_digit = 0u32;
    if e2 >= 0 {
        let q = log10_pow2(e2);
        e10 = q as i32;
        let k = F32_POW5_INV_BITCOUNT + pow5bits(q as i32) - 1;
        let i = -e2 + q as i32 + k;
        vr = mul_pow5_inv_div_pow2(mv, q, i);
        vp = mul_pow5_inv_div_pow2(mp, q, i);
        vm = mul_pow5_inv_div_pow2(mm, q, i);
        if q != 0 && (vp - 1) / 10 <= vm / 10 {
            let l = F32_POW5_INV_BITCOUNT + pow5bits(q as i32 - 1) - 1;
            last_removed_digit = mul_pow5_inv_div_pow2(mv, q - 1, -e2 + q as i32 - 1 + l) % 10;
        }
        if q <= 9 {
            if mv.is_multiple_of(5) {
                vr_is_trailing_zeros = multiple_of_power_of_5(u64::from(mv), q);
            } else if accept_bounds {
                vm_is_trailing_zeros = multiple_of_power_of_5(u64::from(mm), q);
            } else {
                vp -= u32::from(multiple_of_power_of_5(u64::from(mp), q));
            }
        }
    } else {
        let q = log10_pow5(-e2);
        e10 = q as i32 + e2;
        let i = -e2 - q as i32;
        let k = pow5bits(i) - F32_POW5_BITCOUNT;
        let mut j = q as i32 - k;
        vr = mul_pow5_div_pow2(mv, i as u32, j);
        vp = mul_pow5_div_pow2(mp, i as u32, j);
        vm = mul_pow5_div_pow2(mm, i as u32, j);
        if q != 0 && (vp - 1) / 10 <= vm / 10 {
            j = q as i32 - 1 - (pow5bits(i + 1) - F32_POW5_BITCOUNT);
            last_removed_digit = mul_pow5_div_pow2(mv, (i + 1) as u32, j) % 10;
        }
        if q <= 1 {
            vr_is_trailing_zeros = true;
            if accept_bounds {
                vm_is_trailing_zeros = mm_shift == 1;
            } else {
                vp -= 1;
            }
        } else if q < 31 {
            vr_is_trailing_zeros = multiple_of_power_of_2(u64::from(mv), q - 1);
        }
    }
    let mut removed = 0i32;
    let mantissa = if vm_is_trailing_zeros || vr_is_trailing_zeros {
        while vp / 10 > vm / 10 {
            vm_is_trailing_zeros &= vm % 10 == 0;
            vr_is_trailing_zeros &= last_removed_digit == 0;
            last_removed_digit = vr % 10;
            vr /= 10;
            vp /= 10;
            vm /= 10;
            removed += 1;
        }
        if vm_is_trailing_zeros {
            while vm % 10 == 0 {
                vr_is_trailing_zeros &= last_removed_digit == 0;
                last_removed_digit = vr % 10;
                vr /= 10;
                vm /= 10;
                removed += 1;
            }
        }
        if vr_is_trailing_zeros && last_removed_digit == 5 && vr % 2 == 0 {
            last_removed_digit = 4;
        }
        vr + u32::from((vr == vm && (!accept_bounds || !vm_is_trailing_zeros)) || last_removed_digit >= 5)
    } else {
        while vp / 10 > vm / 10 {
            last_removed_digit = vr % 10;
            vr /= 10;
            vp /= 10;
            vm /= 10;
            removed += 1;
        }
        vr + u32::from(vr == vm || last_removed_digit >= 5)
    };
    Decimal {
        mantissa: u64::from(mantissa),
        exponent: e10 + removed,
    }
}

#[cfg(test)]
mod tests {
    use crate::ryu_tables::{POW5_INV_SPLIT, POW5_SPLIT};

    /// Little-endian base-2^32 big integers, just enough to rebuild the tables.
    fn mul_small(n: &mut Vec<u32>, by: u32) {
        let mut carry = 0u64;
        for limb in n.iter_mut() {
            let product = u64::from(*limb) * u64::from(by) + carry;
            *limb = product as u32;
            carry = product >> 32;
        }
        if carry > 0 {
            n.push(carry as u32);
        }
    }

    fn bits(n: &[u32]) -> u32 {
        let top = n.iter().rposition(|&limb| limb != 0).unwrap();
        top as u32 * 32 + (32 - n[top].leading_zeros())
    }

    fn bit(n: &[u32], i: u32) -> bool {
        n.get((i / 32) as usize).is_some_and(|limb| limb >> (i % 32) & 1 == 1)
    }

    /// `n >> shift` (negative shifts left), truncated to 128 bits.
    fn shifted(n: &[u32], shift: i32) -> u128 {
        (0..128)
            .filter(|&i| i + shift >= 0 && bit(n, (i + shift) as u32))
            .fold(0u128, |acc, i| acc | 1 << i)
    }

    fn ge(a: &[u32], b: &[u32]) -> bool {
        for i in (0..a.len().max(b.len())).rev() {
            let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
            if x != y {
                return x > y;
            }
        }
        true
    }

    fn sub(a: &mut [u32], b: &[u32]) {
        let mut borrow = 0i64;
        for (i, limb) in a.iter_mut().enumerate() {
            let value = i64::from(*limb) - i64::from(b.get(i).copied().unwrap_or(0)) - borrow;
            borrow = i64::from(value < 0);
            *limb = (value + (borrow << 32)) as u32;
        }
    }

    /// `2^j / d` by shift-and-subtract, truncated to 128 bits (the quotients here fit).
    fn pow2_div(j: u32, d: &[u32]) -> u128 {
        let mut rem = vec![0u32; d.len() + 1];
        let mut quotient = 0u128;
        for i in (0..=j).rev() {
            let mut carry = u32::from(i == j);
            for limb in &mut rem {
                let next = *limb >> 31;
                *limb = *limb << 1 | carry;
                carry = next;
            }
            quotient <<= 1;
            if ge(&rem, d) {
                sub(&mut rem, d);
                quotient |= 1;
            }
        }
        quotient
    }

    #[test]
    fn tables_are_exact() {
        let mut pow5 = vec![1u32];
        for (i, &(lo, hi)) in POW5_INV_SPLIT.iter().enumerate() {
            let len = bits(&pow5);
            assert_eq!(
                u128::from(hi) << 64 | u128::from(lo),
                pow2_div(len - 1 + 125, &pow5) + 1,
                "inverse {i}"
            );
            if let Some(&(lo, hi)) = POW5_SPLIT.get(i) {
                assert_eq!(
                    u128::from(hi) << 64 | u128::from(lo),
                    shifted(&pow5, len as i32 - 125),
                    "power {i}"
                );
            }
            mul_small(&mut pow5, 5);
        }
    }
}
