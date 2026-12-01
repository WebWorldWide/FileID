//! ASCIIHexDecode, ASCII85Decode and RunLengthDecode.

use crate::error::{PdfError, Result};

fn is_pdf_space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

pub fn ascii_hex(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() / 2);
    let mut high: Option<u8> = None;
    for &b in input {
        let v = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            b'>' => break,
            _ => continue,
        };
        match high.take() {
            Some(h) => out.push(h << 4 | v),
            None => high = Some(v),
        }
    }
    if let Some(h) = high {
        out.push(h << 4);
    }
    out
}

pub fn ascii85(input: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() / 5 * 4 + 4);
    let mut group = [0u32; 5];
    let mut n = 0;
    let mut data = input;
    if let Some(rest) = data.strip_prefix(b"<~") {
        data = rest;
    }
    for &b in data {
        match b {
            b'~' => break,
            b'z' if n == 0 => out.extend_from_slice(&[0; 4]),
            b'!'..=b'u' => {
                group[n] = u32::from(b - b'!');
                n += 1;
                if n == 5 {
                    out.extend_from_slice(&combine(&group)?.to_be_bytes());
                    n = 0;
                }
            }
            _ if is_pdf_space(b) => {}
            _ => break,
        }
    }
    if n > 1 {
        group[n..].fill(84);
        out.extend_from_slice(&combine(&group)?.to_be_bytes()[..n - 1]);
    }
    Ok(out)
}

fn combine(group: &[u32; 5]) -> Result<u32> {
    let total = group.iter().fold(0u64, |acc, &d| acc * 85 + u64::from(d));
    u32::try_from(total).map_err(|_| PdfError::Malformed("ASCII85 group out of range"))
}

pub fn run_length(input: &[u8], max_out: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&len) = input.get(i) {
        i += 1;
        match len {
            128 => break,
            0..=127 => {
                let count = usize::from(len) + 1;
                let end = (i + count).min(input.len());
                out.extend_from_slice(&input[i..end]);
                i = end;
            }
            _ => {
                let Some(&byte) = input.get(i) else { break };
                i += 1;
                out.resize(out.len() + 257 - usize::from(len), byte);
            }
        }
        if out.len() > max_out {
            return Err(PdfError::LimitExceeded("run length output"));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_handles_whitespace_odd_digits_and_eod() {
        assert_eq!(ascii_hex(b"48 65 6c6C 6f7>junk"), b"Hellop");
        assert_eq!(ascii_hex(b"4>"), vec![0x40]);
    }

    #[test]
    fn ascii85_known_vectors() {
        assert_eq!(ascii85(b"87cURD]i,\"Ebo8@~>").unwrap(), b"Hello World1");
        assert_eq!(ascii85(b"<~87cURDZ~>").unwrap(), b"Hello");
        assert_eq!(ascii85(b"z~>").unwrap(), vec![0, 0, 0, 0]);
        assert_eq!(ascii85(b"87 cU\nRD]i,\"Ebo8@").unwrap(), b"Hello World1");
    }

    #[test]
    fn run_length_copies_and_repeats() {
        let data = [2, b'a', b'b', b'c', 254, b'x', 128, 9, 9];
        assert_eq!(run_length(&data, 100).unwrap(), b"abcxxx");
    }

    #[test]
    fn run_length_output_is_capped() {
        let data = [129, b'x', 129, b'x', 129, b'x'];
        assert!(run_length(&data, 400).is_ok());
        assert!(run_length(&[129, b'x'], 200).is_ok());
        assert!(run_length(&[129, b'x', 129, b'x'], 200).is_err());
    }
}
