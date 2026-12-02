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
        fill_random(&mut bytes);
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

const HYPHEN_POSITIONS: [usize; 4] = [8, 13, 18, 23];

fn parse_digits(text: &[u8], hyphenated: bool) -> Result<Uuid, ParseError> {
    let mut out = [0u8; 16];
    let mut nibbles = 0usize;
    for (i, &c) in text.iter().enumerate() {
        if hyphenated && HYPHEN_POSITIONS.contains(&i) {
            if c != b'-' {
                return Err(ParseError);
            }
            continue;
        }
        let value = hex_value(c).ok_or(ParseError)?;
        let slot = out.get_mut(nibbles / 2).ok_or(ParseError)?;
        *slot |= if nibbles % 2 == 0 { value << 4 } else { value };
        nibbles += 1;
    }
    if nibbles == 32 { Ok(Uuid(out)) } else { Err(ParseError) }
}

fn hex_value(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn write_hex(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    bytes.iter().try_for_each(|b| write!(f, "{b:02x}"))
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0[..4])?;
        f.write_str("-")?;
        write_hex(f, &self.0[4..6])?;
        f.write_str("-")?;
        write_hex(f, &self.0[6..8])?;
        f.write_str("-")?;
        write_hex(f, &self.0[8..10])?;
        f.write_str("-")?;
        write_hex(f, &self.0[10..])
    }
}

impl fmt::Debug for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for Simple<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(f, &self.0.0)
    }
}

#[cfg(unix)]
fn fill_random(buf: &mut [u8; 16]) {
    // SAFETY: the buffer is valid for 16 writable bytes, within getentropy's 256-byte limit.
    let status = unsafe { libc::getentropy(buf.as_mut_ptr().cast(), buf.len()) };
    assert!(status == 0, "the operating system could not supply random bytes");
}

#[cfg(windows)]
fn fill_random(buf: &mut [u8; 16]) {
    use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    // SAFETY: the slice is valid for writes; a null algorithm handle selects the system RNG with this flag.
    let status = unsafe { BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert!(status.is_ok(), "the operating system could not supply random bytes");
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
    fn matches_the_uuid_crate_on_random_and_mutated_text() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let alphabet = b"0123456789abcdefABCDEFgG-{}:urnUID _\xff";
        let mut accepted = 0u32;
        for round in 0..400_000u32 {
            let seed = Uuid::new_v4();
            let hyphenated = seed.to_string();
            let mut text: Vec<u8> = match round % 5 {
                0 => hyphenated.clone().into_bytes(),
                1 => seed.simple().to_string().into_bytes(),
                2 => format!("{{{hyphenated}}}").into_bytes(),
                3 => format!("urn:uuid:{hyphenated}").into_bytes(),
                _ => (0..(next() % 50)).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect(),
            };
            for _ in 0..(next() % 3) {
                if text.is_empty() {
                    break;
                }
                let at = (next() % text.len() as u64) as usize;
                match next() % 4 {
                    0 => text[at] = alphabet[(next() % alphabet.len() as u64) as usize],
                    1 => text[at] = text[at].to_ascii_uppercase(),
                    2 => {
                        text.remove(at);
                    }
                    _ => text.insert(at, alphabet[(next() % alphabet.len() as u64) as usize]),
                }
            }
            let Ok(text) = String::from_utf8(text) else { continue };
            let ours = Uuid::parse_str(&text);
            let theirs = uuid::Uuid::parse_str(&text);
            assert_eq!(ours.is_ok(), theirs.is_ok(), "{text:?}");
            if let (Ok(a), Ok(b)) = (ours, theirs) {
                accepted += 1;
                assert_eq!(a.as_bytes(), b.as_bytes(), "{text:?}");
                assert_eq!(a.to_string(), b.to_string());
                assert_eq!(a.simple().to_string(), b.simple().to_string());
            }
        }
        assert!(accepted > 100_000, "only {accepted} accepted inputs exercised");
    }
}
