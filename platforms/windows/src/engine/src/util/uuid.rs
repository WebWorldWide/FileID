use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Uuid([u8; 16]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseError;

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid UUID")
    }
}

impl std::error::Error for ParseError {}

/// Lower-case, 32 digits, no hyphens.
pub struct Simple<'a>(&'a Uuid);

impl Uuid {
    /// A random (version 4) UUID from the operating system's random source. Panics when the OS cannot supply random bytes.
    pub fn new_v4() -> Self {
        let mut bytes = [0u8; 16];
        crate::platform::fill_random(&mut bytes);
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    pub fn simple(&self) -> Simple<'_> {
        Simple(self)
    }

    /// Accepts the 32-digit, hyphenated, braced and `urn:uuid:` forms, in either case.
    pub fn parse_str(input: &str) -> Result<Self, ParseError> {
        let bytes = input.as_bytes();
        match bytes.len() {
            32 => parse_digits(bytes, false),
            36 => parse_digits(bytes, true),
            38 => match bytes {
                [b'{', inner @ .., b'}'] => parse_digits(inner, true),
                _ => Err(ParseError),
            },
            45 => {
                let (prefix, rest) = bytes.split_at(9);
                if prefix.eq_ignore_ascii_case(b"urn:uuid:") {
                    parse_digits(rest, true)
                } else {
                    Err(ParseError)
                }
            }
            _ => Err(ParseError),
        }
    }
}

fn parse_digits(text: &[u8], hyphenated: bool) -> Result<Uuid, ParseError> {
    let mut digits = [0u8; 32];
    if hyphenated {
        let text: &[u8; 36] = text.try_into().map_err(|_| ParseError)?;
        if [text[8], text[13], text[18], text[23]] != [b'-'; 4] {
            return Err(ParseError);
        }
        digits[..8].copy_from_slice(&text[..8]);
        digits[8..12].copy_from_slice(&text[9..13]);
        digits[12..16].copy_from_slice(&text[14..18]);
        digits[16..20].copy_from_slice(&text[19..23]);
        digits[20..].copy_from_slice(&text[24..]);
    } else {
        digits = text.try_into().map_err(|_| ParseError)?;
    }
    decode(&digits).map(Uuid).ok_or(ParseError)
}

/// Branch-free per digit so the compiler can decode all 32 at once with vector instructions.
fn decode(digits: &[u8; 32]) -> Option<[u8; 16]> {
    let mut values = [0u8; 32];
    let mut invalid = 0u8;
    for (value, &c) in values.iter_mut().zip(digits) {
        let decimal = c.wrapping_sub(b'0');
        let letter = (c | 0x20).wrapping_sub(b'a');
        *value = if decimal < 10 { decimal } else { letter.wrapping_add(10) };
        invalid |= u8::from(decimal >= 10 && letter >= 6);
    }
    if invalid != 0 {
        return None;
    }
    let mut out = [0u8; 16];
    for (byte, pair) in out.iter_mut().zip(values.as_chunks::<2>().0) {
        *byte = (pair[0] << 4) | pair[1];
    }
    Some(out)
}

impl Uuid {
    fn simple_digits(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (pair, byte) in out.as_chunks_mut::<2>().0.iter_mut().zip(self.0) {
            *pair = [hex_digit(byte >> 4), hex_digit(byte & 0x0f)];
        }
        out
    }

    /// The 36-byte lower-case hyphenated form.
    fn hyphenated(&self) -> [u8; 36] {
        let digits = self.simple_digits();
        let mut out = [b'-'; 36];
        out[..8].copy_from_slice(&digits[..8]);
        out[9..13].copy_from_slice(&digits[8..12]);
        out[14..18].copy_from_slice(&digits[12..16]);
        out[19..23].copy_from_slice(&digits[16..20]);
        out[24..].copy_from_slice(&digits[20..]);
        out
    }
}

/// Lower-case hex digit for a nibble; a select, not a table, so all 32 digits encode with vector instructions.
fn hex_digit(nibble: u8) -> u8 {
    nibble + if nibble > 9 { b'a' - 10 } else { b'0' }
}

fn write_ascii(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    debug_assert!(bytes.is_ascii());
    // SAFETY: callers pass only `hex_digit` output and b'-', all ASCII.
    let text = unsafe { std::str::from_utf8_unchecked(bytes) };
    f.write_str(text)
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_ascii(f, &self.hyphenated())
    }
}

impl fmt::Debug for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for Simple<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_ascii(f, &self.0.simple_digits())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_v4_sets_version_and_variant() {
        for _ in 0..1000 {
            let id = Uuid::new_v4();
            assert_eq!(id.as_bytes()[6] >> 4, 4);
            assert_eq!(id.as_bytes()[8] >> 6, 0b10);
        }
    }

    #[test]
    fn display_is_canonical_lower_case() {
        let id = Uuid::parse_str("F81D4FAE-7DEC-41D0-A765-00A0C91E6BF6").unwrap();
        assert_eq!(id.to_string(), "f81d4fae-7dec-41d0-a765-00a0c91e6bf6");
        assert_eq!(id.simple().to_string(), "f81d4fae7dec41d0a76500a0c91e6bf6");
        assert_eq!(format!("{id:?}"), id.to_string());
    }

    #[test]
    fn parse_round_trips_every_accepted_form() {
        let id = Uuid::new_v4();
        let hyphenated = id.to_string();
        for form in [
            hyphenated.clone(),
            id.simple().to_string(),
            format!("{{{hyphenated}}}"),
            format!("urn:uuid:{hyphenated}"),
            format!("URN:UUID:{}", hyphenated.to_uppercase()),
        ] {
            assert_eq!(Uuid::parse_str(&form), Ok(id), "{form}");
        }
    }

    #[test]
    fn parse_rejects_malformed_text() {
        for bad in [
            "",
            "not-a-uuid",
            "f81d4fae-7dec-41d0-a765-00a0c91e6bf",
            "f81d4fae-7dec-41d0-a765-00a0c91e6bf66",
            "f81d4fae_7dec-41d0-a765-00a0c91e6bf6",
            "f81d4fae7dec-41d0-a765-00a0c91e6bf6",
            "{f81d4fae-7dec-41d0-a765-00a0c91e6bf6",
            "f81d4fae-7dec-41d0-a765-00a0c91e6bfg",
            "urn:uuid:f81d4fae-7dec-41d0-a765-00a0c91e6bf",
            "urn:xxxx:f81d4fae-7dec-41d0-a765-00a0c91e6bf6",
            "f81d4fae-7dec-41d0-a765-00a0c91e6bf\u{e9}",
        ] {
            assert!(Uuid::parse_str(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn fresh_ids_differ() {
        let ids: std::collections::HashSet<_> = (0..10_000).map(|_| Uuid::new_v4()).collect();
        assert_eq!(ids.len(), 10_000);
    }

    #[test]
    fn parse_agrees_with_reference_vectors() {
        // Reference outcomes taken from the uuid crate before it was removed.
        let accepted = [
            "00000000-0000-0000-0000-000000000000",
            "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF",
            "67e5504410b1426f9247bb680e5fe0c8",
            "{67e55044-10b1-426f-9247-bb680e5fe0c8}",
            "urn:uuid:67e55044-10b1-426f-9247-bb680e5fe0c8",
            "UrN:uUiD:67E55044-10B1-426F-9247-BB680E5FE0C8",
        ];
        for text in accepted {
            assert!(Uuid::parse_str(text).is_ok(), "{text}");
        }
        let rejected = [
            " 67e55044-10b1-426f-9247-bb680e5fe0c8",
            "67e55044-10b1-426f-9247-bb680e5fe0c8\n",
            "{67e55044-10b1-426f-9247-bb680e5fe0c8)",
            "(67e55044-10b1-426f-9247-bb680e5fe0c8}",
            "67e55044-10b1-426f-9247-bb680e5fe0c8}",
            "67e5504410b1-426f-9247-bb680e5fe0c8",
            "67e55044-10b1-426f-9247bb680e5fe0c8-",
            "{67e5504410b1426f9247bb680e5fe0c8}",
            "urn:uuid:67e5504410b1426f9247bb680e5fe0c8",
            "+7e55044-10b1-426f-9247-bb680e5fe0c8",
        ];
        for text in rejected {
            assert!(Uuid::parse_str(text).is_err(), "{text:?}");
        }
        let id = Uuid::parse_str("67e55044-10b1-426f-9247-bb680e5fe0c8").unwrap();
        assert_eq!(id.as_bytes(), &[0x67, 0xe5, 0x50, 0x44, 0x10, 0xb1, 0x42, 0x6f, 0x92, 0x47, 0xbb, 0x68, 0x0e, 0x5f, 0xe0, 0xc8]);
    }

    #[test]
    fn parse_is_bounded_and_panic_free_on_hostile_text() {
        // Byte lengths that match an accepted form but hold multi-byte characters or misplaced separators.
        let multibyte = "\u{e9}".repeat(18);
        assert_eq!(multibyte.len(), 36);
        let hostile = [
            multibyte,
            "\u{1f600}".repeat(9),
            "-".repeat(36),
            "{".repeat(38),
            "urn:uuid:".to_owned() + &"-".repeat(36),
            "a".repeat(1 << 20),
            "{}".repeat(1 << 18),
        ];
        for text in &hostile {
            assert!(Uuid::parse_str(text).is_err());
        }
        let valid = "67e55044-10b1-426f-9247-bb680e5fe0c8";
        for cut in 0..valid.len() {
            assert!(Uuid::parse_str(&valid[..cut]).is_err(), "prefix of {cut} bytes");
        }
    }

    #[test]
    fn table_parse_and_format_agree_with_the_digit_by_digit_definition() {
        fn reference(text: &[u8], hyphenated: bool) -> Option<[u8; 16]> {
            let mut out = [0u8; 16];
            let mut nibbles = 0usize;
            for (i, &c) in text.iter().enumerate() {
                if hyphenated && [8, 13, 18, 23].contains(&i) {
                    if c != b'-' {
                        return None;
                    }
                    continue;
                }
                let value = (c as char).to_digit(16)? as u8;
                *out.get_mut(nibbles / 2)? |= if nibbles % 2 == 0 { value << 4 } else { value };
                nibbles += 1;
            }
            (nibbles == 32).then_some(out)
        }
        let valid = *b"67e55044-10b1-426f-9247-bb680e5fe0c8";
        for position in 0..valid.len() {
            for byte in 0u8..=127 {
                let mut mutant = valid;
                mutant[position] = byte;
                let text = std::str::from_utf8(&mutant).unwrap();
                assert_eq!(Uuid::parse_str(text).ok().map(|id| id.0), reference(&mutant, true), "{text:?}");
                let simple: Vec<u8> = mutant.iter().copied().filter(|&b| b != b'-').collect();
                if simple.len() == 32 {
                    let text = std::str::from_utf8(&simple).unwrap();
                    assert_eq!(Uuid::parse_str(text).ok().map(|id| id.0), reference(&simple, false), "{text:?}");
                }
            }
        }
        for _ in 0..1000 {
            let id = Uuid::new_v4();
            let hex = id.0.iter().fold(String::new(), |mut hex, b| {
                use std::fmt::Write;
                write!(hex, "{b:02x}").unwrap();
                hex
            });
            let hyphenated = format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]);
            assert_eq!(id.simple().to_string(), hex);
            assert_eq!(id.to_string(), hyphenated);
        }
    }

    #[test]
    fn parse_survives_every_single_byte_substitution() {
        let valid = "urn:uuid:67e55044-10b1-426f-9247-bb680e5fe0c8";
        for position in 0..valid.len() {
            for byte in 0u8..=127 {
                let mut mutant = valid.as_bytes().to_vec();
                mutant[position] = byte;
                let _ = Uuid::parse_str(std::str::from_utf8(&mutant).unwrap());
            }
        }
    }
}
