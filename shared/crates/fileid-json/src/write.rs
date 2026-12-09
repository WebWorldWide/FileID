//! Output is byte-identical to serde_json 1.x: the same escapes, integers in full, floats in serde_json's shortest round-trip layout and
//! `null` for NaN and the infinities.

use crate::read::find_special;

const HEX: &[u8; 16] = b"0123456789abcdef";

/// Writes `text` as a quoted JSON string. Only `"`, `\` and control characters are escaped, as serde_json does.
#[inline]
pub fn write_str(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    out.reserve(bytes.len() + 2);
    out.push(b'"');
    let mut start = 0;
    loop {
        let at = find_special(bytes, start);
        out.extend_from_slice(&bytes[start..at]);
        let Some(&b) = bytes.get(at) else { break };
        match b {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0c => out.extend_from_slice(b"\\f"),
            _ => out.extend_from_slice(&[
                b'\\',
                b'u',
                b'0',
                b'0',
                HEX[usize::from(b >> 4)],
                HEX[usize::from(b & 15)],
            ]),
        }
        start = at + 1;
    }
    out.push(b'"');
}

const PAIRS: &[u8; 200] = b"0001020304050607080910111213141516171819\
2021222324252627282930313233343536373839\
4041424344454647484950515253545556575859\
6061626364656667686970717273747576777879\
8081828384858687888990919293949596979899";

#[inline]
pub fn write_u64(out: &mut Vec<u8>, n: u64) {
    let mut buf = [0u8; 20];
    out.extend_from_slice(u64_digits(&mut buf, n));
}

#[inline]
fn u64_digits(buf: &mut [u8; 20], mut n: u64) -> &[u8] {
    let mut at = buf.len();
    while n >= 100 {
        let pair = (n % 100) as usize * 2;
        n /= 100;
        at -= 2;
        buf[at..at + 2].copy_from_slice(&PAIRS[pair..pair + 2]);
    }
    if n >= 10 {
        let pair = n as usize * 2;
        at -= 2;
        buf[at..at + 2].copy_from_slice(&PAIRS[pair..pair + 2]);
    } else {
        at -= 1;
        buf[at] = b'0' + n as u8;
    }
    &buf[at..]
}

#[inline]
pub fn write_i64(out: &mut Vec<u8>, n: i64) {
    if n < 0 {
        out.push(b'-');
    }
    write_u64(out, n.unsigned_abs());
}

pub fn write_f64(out: &mut Vec<u8>, value: f64) {
    if !value.is_finite() {
        out.extend_from_slice(b"null");
    } else if value == 0.0 {
        out.extend_from_slice(if value.is_sign_negative() { b"-0.0" } else { b"0.0" });
    } else {
        layout(
            out,
            value.is_sign_negative(),
            &crate::float::f64_digits(value.to_bits()),
            16,
            -5,
        );
    }
}

pub fn write_f32(out: &mut Vec<u8>, value: f32) {
    if !value.is_finite() {
        out.extend_from_slice(b"null");
    } else if value == 0.0 {
        out.extend_from_slice(if value.is_sign_negative() { b"-0.0" } else { b"0.0" });
    } else {
        layout(
            out,
            value.is_sign_negative(),
            &crate::float::f32_digits(value.to_bits()),
            13,
            -6,
        );
    }
}

/// Lays out a float's digits as serde_json does: plain decimals while the decimal point falls within
/// `(min_point, max_point]` digits of the first one, scientific (`1.2345e-7`, `1e+30`) outside. The text is built in
/// a `'0'`-filled stack buffer with whole-word stores (the point is spliced into the 16-digit word with masks rather
/// than by moving bytes) and appended in one fixed-size copy.
#[inline]
fn layout(out: &mut Vec<u8>, negative: bool, d: &crate::float::Digits, max_point: isize, min_point: isize) {
    let (head, tail, length, kk) = (d.head, d.tail, d.len, d.point);
    let mut buffer = [b'0'; 33];
    buffer[0] = b'-';
    let sign = usize::from(negative);
    let text: &mut [u8; 32] = (&mut buffer[sign..sign + 32]).try_into().unwrap();
    let used = if 0 < kk && kk <= max_point {
        let point = kk as usize;
        if length <= point {
            text[..16].copy_from_slice(&head.to_be_bytes());
            text[point] = b'.';
            point + 2
        } else if point < 16 {
            let bits = 8 * point as u32;
            let keep = !(u128::MAX >> bits);
            let dot = 0xff_u128 << (120 - bits);
            let spliced = (head & keep) | ((head >> 8) & !keep & !dot) | (u128::from(b'.') << (120 - bits));
            text[..16].copy_from_slice(&spliced.to_be_bytes());
            text[16] = head as u8;
            text[17] = tail;
            length + 1
        } else {
            text[..16].copy_from_slice(&head.to_be_bytes());
            text[16] = b'.';
            text[17] = tail;
            length + 1
        }
    } else if min_point < kk && kk <= 0 {
        let start = 2 + (-kk) as usize;
        text[0] = b'0';
        text[1] = b'.';
        text[start..start + 16].copy_from_slice(&head.to_be_bytes());
        text[start + 16] = tail;
        start + length
    } else {
        text[..16].copy_from_slice(&head.to_be_bytes());
        let mut end = 1;
        if length > 1 {
            text[1] = b'.';
            text[2..18].copy_from_slice(&((head << 8) | u128::from(tail)).to_be_bytes());
            end = length + 1;
        }
        text[end] = b'e';
        end += 1;
        let power = kk - 1;
        text[end] = if power < 0 { b'-' } else { b'+' };
        end += usize::from(power != 0);
        // All three exponent digits in one word, then skip the leading zeros: no branch on the exponent's width.
        let power = power.unsigned_abs() as u32;
        let (hundreds, rest) = (power / 100, power % 100);
        let word = (u32::from_le_bytes([b'0', b'0', b'0', 0]) + hundreds + ((rest / 10) << 8) + ((rest % 10) << 16))
            >> (8 * (u32::from(power < 100) + u32::from(power < 10)));
        text[end..end + 4].copy_from_slice(&word.to_le_bytes());
        end += 1 + usize::from(power >= 10) + usize::from(power >= 100);
        end
    };
    let at = out.len();
    out.extend_from_slice(&buffer);
    out.truncate(at + sign + used);
}

/// Re-indents compact JSON the way serde_json's pretty printer lays it out: two spaces, `"key": value`, and `[]` / `{}`
/// for empty containers. Key order and number text are kept as they are.
pub fn prettify(compact: &[u8], out: &mut Vec<u8>) {
    out.reserve(compact.len() + compact.len() / 2);
    let mut indent = 0usize;
    let mut i = 0;
    let newline = |out: &mut Vec<u8>, indent: usize| {
        out.push(b'\n');
        out.extend(std::iter::repeat_n(b' ', indent * 2));
    };
    while let Some(&b) = compact.get(i) {
        match b {
            b'"' => {
                let mut end = i + 1;
                loop {
                    end = find_special(compact, end);
                    match compact.get(end) {
                        Some(b'\\') => end += 2,
                        Some(b'"') => break,
                        Some(_) => end += 1,
                        None => break,
                    }
                }
                let end = (end + 1).min(compact.len());
                out.extend_from_slice(&compact[i..end]);
                i = end;
                continue;
            }
            b'{' | b'[' => {
                let close = if b == b'{' { b'}' } else { b']' };
                if compact.get(i + 1) == Some(&close) {
                    out.extend_from_slice(&[b, close]);
                    i += 2;
                    continue;
                }
                out.push(b);
                indent += 1;
                newline(out, indent);
            }
            b'}' | b']' => {
                indent = indent.saturating_sub(1);
                newline(out, indent);
                out.push(b);
            }
            b',' => {
                out.push(b',');
                newline(out, indent);
            }
            b':' => out.extend_from_slice(b": "),
            _ => out.push(b),
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    /// The digits std's shortest `{:e}` gives, with an exact tie rounded to even (std rounds it up).
    fn reference(sci: &str, mantissa: u64, exponent: i32) -> (u64, i32) {
        let (digits, exp) = sci.trim_start_matches('-').split_once('e').unwrap();
        let digits: String = digits.chars().filter(|c| *c != '.').collect();
        let mut value: u64 = digits.parse().unwrap();
        let len = digits.len() as i32;
        let exp: i32 = exp.parse().unwrap();
        let (m, e) = {
            let shift = mantissa.trailing_zeros();
            (mantissa >> shift, exponent + shift as i32)
        };
        if e < 0
            && -e <= 26
            && let Some(exact) = u128::from(m).checked_mul(5u128.pow(e.unsigned_abs()))
            && exact.ilog10() as i32 + 1 == len + 1
        {
            let lower = (exact / 10) as u64;
            value = if lower % 2 == 1 { lower + 1 } else { lower };
        }
        while value.is_multiple_of(10) && value != 0 {
            value /= 10;
        }
        let digits_len = value.checked_ilog10().map_or(1, |l| l as i32 + 1);
        (value, exp + 1 - digits_len)
    }

    fn strip(d: crate::float::Digits) -> (u64, i32) {
        let mut all = d.head.to_be_bytes().to_vec();
        all.push(d.tail);
        let text = std::str::from_utf8(&all[..d.len]).unwrap();
        assert!(!text.ends_with('0') || d.len == 1, "{text}");
        (text.parse().unwrap(), (d.point - d.len as isize) as i32)
    }

    #[test]
    fn negative_floats_in_every_layout_match_serde_json() {
        let cases64 = [
            (-0.022399202, "-0.022399202"),
            (-5.856209458300594e-6, "-5.856209458300594e-6"),
            (-841.4709848078965, "-841.4709848078965"),
            (-1e21, "-1e+21"),
            (-1.5e-7, "-1.5e-7"),
            (-1.2345678901234568e17, "-1.2345678901234568e+17"),
            (-5e-324, "-5e-324"),
            (-1.7976931348623157e308, "-1.7976931348623157e+308"),
            (-1e16, "-1e+16"),
            (-9007199254740992.0, "-9007199254740992.0"),
            (-0.1, "-0.1"),
        ];
        for (value, text) in cases64 {
            let mut out = Vec::new();
            super::write_f64(&mut out, value);
            assert_eq!(std::str::from_utf8(&out).unwrap(), text);
        }
        let cases32 = [
            (-0.022399202f32, "-0.022399202"),
            (-5.0667536e-6, "-0.0000050667536"),
            (-0.80194813, "-0.80194813"),
            (-1e13, "-1e+13"),
            (-3.4028235e38, "-3.4028235e+38"),
            (-1e-45, "-1e-45"),
            (-16777216.0, "-16777216.0"),
        ];
        for (value, text) in cases32 {
            let mut out = Vec::new();
            super::write_f32(&mut out, value);
            assert_eq!(std::str::from_utf8(&out).unwrap(), text);
        }
    }

    #[test]
    fn float_digits_match_std_shortest_digits() {
        let mut state = 0x1234_5678_9abc_def0u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for round in 0..300_000 {
            let bits = match round % 4 {
                0 => next(),
                1 => next() & 0x000f_ffff_ffff_ffff,
                2 => (next() & 0x7ff0_0000_0000_0000) | 0x8_0000_0000_0000,
                _ => (next() as f64 / 1024.0).to_bits(),
            };
            let value = f64::from_bits(bits);
            if value.is_finite() && value != 0.0 {
                let mut sci = String::new();
                write!(sci, "{value:e}").unwrap();
                let biased = ((bits >> 52) & 0x7ff) as i32;
                let fraction = bits & ((1 << 52) - 1);
                let (m, e) = if biased == 0 {
                    (fraction, -1074)
                } else {
                    (fraction | 1 << 52, biased - 1075)
                };
                assert_eq!(strip(crate::float::f64_digits(bits)), reference(&sci, m, e), "{sci}");
            }
            let small = next() as u32;
            let value = f32::from_bits(small);
            if value.is_finite() && value != 0.0 {
                let mut sci = String::new();
                write!(sci, "{value:e}").unwrap();
                let biased = ((small >> 23) & 0xff) as i32;
                let fraction = u64::from(small & ((1 << 23) - 1));
                let (m, e) = if biased == 0 {
                    (fraction, -149)
                } else {
                    (fraction | 1 << 23, biased - 150)
                };
                assert_eq!(strip(crate::float::f32_digits(small)), reference(&sci, m, e), "{sci}");
            }
        }
    }
}
