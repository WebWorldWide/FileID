//! Output is byte-identical to serde_json 1.x: the same escapes, integers in full, floats in ryu's layout and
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
        return;
    }
    if value.is_sign_negative() {
        out.push(b'-');
    }
    if value == 0.0 {
        out.extend_from_slice(b"0.0");
        return;
    }
    let decimal = crate::ryu::f64_digits(value.to_bits());
    layout(out, decimal.mantissa, decimal.exponent, 16, -5);
}

pub fn write_f32(out: &mut Vec<u8>, value: f32) {
    if !value.is_finite() {
        out.extend_from_slice(b"null");
        return;
    }
    if value.is_sign_negative() {
        out.push(b'-');
    }
    if value == 0.0 {
        out.extend_from_slice(b"0.0");
        return;
    }
    let decimal = crate::ryu::f32_digits(value.to_bits());
    layout(out, decimal.mantissa, decimal.exponent, 13, -6);
}

/// Lays out `mantissa * 10^exponent` as serde_json does: plain decimals while the decimal point falls within
/// `(min_exp, max_digits]` digits of the start, scientific (`1.2345e-7`, `1e+30`) outside.
///
/// All twenty digits are written in three independent blocks and the text is assembled with fixed-size copies from
/// buffers padded with `'0'`: a digit-by-digit loop and small variable-length copies cost more than Ryu itself.
fn layout(out: &mut Vec<u8>, mantissa: u64, exponent: i32, max_digits: isize, min_exp: isize) {
    let mut digits = [b'0'; 48];
    let low = (mantissa % 100_000_000) as u32;
    let rest = mantissa / 100_000_000;
    if rest != 0 {
        write4(&mut digits, 0, (rest / 100_000_000) as u32);
        write8(&mut digits, 4, (rest % 100_000_000) as u32);
    }
    write8(&mut digits, 12, low);
    let length = decimal_length(mantissa) as isize;
    let first = 20 - length as usize;
    let kk = length + exponent as isize;
    let mut text = [b'0'; 64];
    let used = if 0 <= exponent && kk <= max_digits {
        text[..24].copy_from_slice(&digits[first..first + 24]);
        text[kk as usize] = b'.';
        kk as usize + 2
    } else if 0 < kk && kk <= max_digits {
        let point = kk as usize;
        text[..24].copy_from_slice(&digits[first..first + 24]);
        text[point] = b'.';
        text[point + 1..point + 25].copy_from_slice(&digits[first + point..first + point + 24]);
        length as usize + 1
    } else if min_exp < kk && kk <= 0 {
        let start = 2 + (-kk) as usize;
        text[1] = b'.';
        text[start..start + 24].copy_from_slice(&digits[first..first + 24]);
        start + length as usize
    } else {
        text[0] = digits[first];
        let mut end = 1;
        if length > 1 {
            text[1] = b'.';
            text[2..26].copy_from_slice(&digits[first + 1..first + 25]);
            end = length as usize + 1;
        }
        text[end] = b'e';
        end += 1;
        let power = kk - 1;
        if power > 0 {
            text[end] = b'+';
            end += 1;
        } else if power < 0 {
            text[end] = b'-';
            end += 1;
        }
        let power = power.unsigned_abs();
        if power >= 100 {
            text[end] = b'0' + (power / 100) as u8;
            end += 1;
        }
        if power >= 10 {
            let pair = (power % 100) * 2;
            text[end..end + 2].copy_from_slice(&PAIRS[pair..pair + 2]);
            end += 2;
        } else {
            text[end] = b'0' + power as u8;
            end += 1;
        }
        end
    };
    let at = out.len();
    out.extend_from_slice(&text);
    out.truncate(at + used);
}

#[inline]
fn decimal_length(n: u64) -> u32 {
    if n == 0 { 1 } else { n.ilog10() + 1 }
}

#[inline]
fn write4(buf: &mut [u8; 48], at: usize, n: u32) {
    let (high, low) = ((n / 100) as usize * 2, (n % 100) as usize * 2);
    buf[at..at + 2].copy_from_slice(&PAIRS[high..high + 2]);
    buf[at + 2..at + 4].copy_from_slice(&PAIRS[low..low + 2]);
}

#[inline]
fn write8(buf: &mut [u8; 48], at: usize, n: u32) {
    write4(buf, at, n / 10_000);
    write4(buf, at + 4, n % 10_000);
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

    fn strip(mut d: crate::ryu::Decimal) -> (u64, i32) {
        while d.mantissa.is_multiple_of(10) && d.mantissa != 0 {
            d.mantissa /= 10;
            d.exponent += 1;
        }
        (d.mantissa, d.exponent)
    }

    #[test]
    fn ryu_matches_std_shortest_digits() {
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
                assert_eq!(strip(crate::ryu::f64_digits(bits)), reference(&sci, m, e), "{sci}");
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
                assert_eq!(strip(crate::ryu::f32_digits(small)), reference(&sci, m, e), "{sci}");
            }
        }
    }
}
