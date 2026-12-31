//! VP8 inverse transforms (RFC 6386 section 14).

const SINPI8_SQRT2: i64 = 35_468;
const COSPI8_SQRT2_MINUS1: i64 = 20_091;

pub fn inverse_wht(input: &[i16; 16]) -> [i16; 16] {
    let at = |i: usize| i64::from(input[i]);
    let mut mid = [0i64; 16];
    for i in 0..4 {
        let (a1, b1, c1, d1) = (
            at(i) + at(12 + i),
            at(4 + i) + at(8 + i),
            at(4 + i) - at(8 + i),
            at(i) - at(12 + i),
        );
        mid[i] = a1 + b1;
        mid[4 + i] = c1 + d1;
        mid[8 + i] = a1 - b1;
        mid[12 + i] = d1 - c1;
    }
    let mut out = [0i16; 16];
    for row in 0..4 {
        let r = &mid[row * 4..row * 4 + 4];
        let (a1, b1, c1, d1) = (r[0] + r[3], r[1] + r[2], r[1] - r[2], r[0] - r[3]);
        let sums = [a1 + b1, c1 + d1, a1 - b1, d1 - c1];
        for (i, sum) in sums.into_iter().enumerate() {
            out[row * 4 + i] = ((sum + 3) >> 3) as i16;
        }
    }
    out
}

fn butterfly(i0: i64, i1: i64, i2: i64, i3: i64) -> [i64; 4] {
    let (a1, b1) = (i0 + i2, i0 - i2);
    let c1 = ((i1 * SINPI8_SQRT2) >> 16) - (i3 + ((i3 * COSPI8_SQRT2_MINUS1) >> 16));
    let d1 = (i1 + ((i1 * COSPI8_SQRT2_MINUS1) >> 16)) + ((i3 * SINPI8_SQRT2) >> 16);
    [a1 + d1, b1 + c1, b1 - c1, a1 - d1]
}

pub fn inverse_dct(input: &[i16; 16]) -> [i16; 16] {
    let at = |i: usize| i64::from(input[i]);
    // Keep the products wide, but match libvpx's signed 16-bit lanes between
    // passes and before the final arithmetic shift on high-energy blocks.
    let mut mid = [0i16; 16];
    for i in 0..4 {
        for (row, value) in butterfly(at(i), at(4 + i), at(8 + i), at(12 + i))
            .into_iter()
            .enumerate()
        {
            mid[row * 4 + i] = value as i16;
        }
    }
    let mut out = [0i16; 16];
    for row in 0..4 {
        let r = |i: usize| i64::from(mid[row * 4 + i]);
        for (i, value) in butterfly(r(0), r(1), r(2), r(3)).into_iter().enumerate() {
            out[row * 4 + i] = ((value + 4) as i16) >> 3;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dc_only_dct_is_flat() {
        let mut c = [0i16; 16];
        c[0] = 100;
        assert!(inverse_dct(&c).iter().all(|v| *v == 13));
    }

    #[test]
    fn dct_preserves_signed_lane_width_in_both_directions() {
        for (index, stride) in [(8, 4), (2, 1)] {
            let mut input = [0; 16];
            input[0] = 24_000;
            input[index] = 12_000;
            let pixels = inverse_dct(&input);
            for (i, expected) in [-3692, 1500, 1500, -3692].into_iter().enumerate() {
                assert_eq!(pixels[i * stride], expected);
            }
        }
    }

    #[test]
    fn dct_is_linear_within_rounding() {
        let a: [i16; 16] = std::array::from_fn(|i| (i as i16 * 37) % 90 - 40);
        let b: [i16; 16] = std::array::from_fn(|i| (i as i16 * 53) % 70 - 30);
        let sum: [i16; 16] = std::array::from_fn(|i| a[i] + b[i]);
        let (ia, ib, is) = (inverse_dct(&a), inverse_dct(&b), inverse_dct(&sum));
        for i in 0..16 {
            assert!((i32::from(ia[i]) + i32::from(ib[i]) - i32::from(is[i])).abs() <= 2);
        }
    }

    #[test]
    fn dc_only_wht_spreads_evenly() {
        let mut c = [0i16; 16];
        c[0] = 80;
        assert!(inverse_wht(&c).iter().all(|v| *v == 10));
    }

    #[test]
    fn transforms_do_not_overflow_on_extreme_input() {
        let extreme = [i16::MAX; 16];
        let _ = inverse_dct(&extreme);
        let _ = inverse_wht(&[i16::MIN; 16]);
    }
}
