//! Lowercase hexadecimal encoding and strict decoding of digests and identifiers.

use std::fmt;

const DIGITS: &[u8; 16] = b"0123456789abcdef";

pub fn encode(bytes: impl AsRef<[u8]>) -> String {
    let bytes = bytes.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

/// Decodes an even-length string of hex digits in either case.
pub fn decode(text: impl AsRef<[u8]>) -> Result<Vec<u8>, DecodeError> {
    let text = text.as_ref();
    if text.len() % 2 != 0 {
        return Err(DecodeError::OddLength);
    }
    text.as_chunks::<2>().0.iter().map(|&[high, low]| Ok(nibble(high)? << 4 | nibble(low)?)).collect()
}

fn nibble(digit: u8) -> Result<u8, DecodeError> {
    match digit {
        b'0'..=b'9' => Ok(digit - b'0'),
        b'a'..=b'f' => Ok(digit - b'a' + 10),
        b'A'..=b'F' => Ok(digit - b'A' + 10),
        _ => Err(DecodeError::InvalidDigit(digit)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    OddLength,
    InvalidDigit(u8),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OddLength => f.write_str("hex string has an odd number of digits"),
            Self::InvalidDigit(digit) => write!(f, "invalid hex digit {:?}", char::from(*digit)),
        }
    }
}

impl std::error::Error for DecodeError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_known_vectors_in_lowercase() {
        assert_eq!(encode([]), "");
        assert_eq!(encode([0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
        assert_eq!(encode(b"FileID"), "46696c654944");
        assert_eq!(encode(vec![0xde, 0xad, 0xbe, 0xef]), "deadbeef");
    }

    #[test]
    fn decodes_either_case() {
        assert_eq!(decode("000fa5ff").unwrap(), [0x00, 0x0f, 0xa5, 0xff]);
        assert_eq!(decode("DEADbeef").unwrap(), [0xde, 0xad, 0xbe, 0xef]);
        assert_eq!(decode("").unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn rejects_odd_length_and_non_hex_digits() {
        assert_eq!(decode("abc"), Err(DecodeError::OddLength));
        assert_eq!(decode("zz"), Err(DecodeError::InvalidDigit(b'z')));
        assert_eq!(decode("0g"), Err(DecodeError::InvalidDigit(b'g')));
        assert_eq!(decode("+1"), Err(DecodeError::InvalidDigit(b'+')));
        assert_eq!(decode(" 1"), Err(DecodeError::InvalidDigit(b' ')));
        assert_eq!(decode([0xc3, 0xa9]), Err(DecodeError::InvalidDigit(0xc3)));
    }

    #[test]
    fn every_byte_round_trips() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode(encode(&all)).unwrap(), all);
    }
}
