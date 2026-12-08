//! Standard base64 (RFC 4648 alphabet, `=` padding) for data URLs and the trash journal.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Two output characters for every 12-bit group.
const PAIRS: [[u8; 2]; 4096] = {
    let mut table = [[0u8; 2]; 4096];
    let mut i = 0;
    while i < 4096 {
        table[i] = [ALPHABET[i >> 6], ALPHABET[i & 63]];
        i += 1;
    }
    table
};

/// Bit 24, set for any byte outside the alphabet; it survives the OR of the four lookups.
const BAD: u32 = 1 << 24;

const fn shifted(shift: u32) -> [u32; 256] {
    let mut table = [BAD; 256];
    let mut i = 0;
    while i < 64 {
        table[ALPHABET[i] as usize] = (i as u32) << shift;
        i += 1;
    }
    table
}

const D0: [u32; 256] = shifted(18);
const D1: [u32; 256] = shifted(12);
const D2: [u32; 256] = shifted(6);
const D3: [u32; 256] = shifted(0);

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DecodeError;

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid base64")
    }
}

impl std::error::Error for DecodeError {}

pub(crate) fn encode(input: impl AsRef<[u8]>) -> String {
    let input = input.as_ref();
    let mut out = vec![0u8; input.len().div_ceil(3) * 4];
    let (triples, rest) = input.as_chunks::<3>();
    let (quads, _) = out.as_chunks_mut::<4>();
    for (src, dst) in triples.iter().zip(quads.iter_mut()) {
        let n = usize::from(src[0]) << 16 | usize::from(src[1]) << 8 | usize::from(src[2]);
        let [a, b] = PAIRS[n >> 12];
        let [c, d] = PAIRS[n & 0xfff];
        *dst = [a, b, c, d];
    }
    if !rest.is_empty() {
        let tail = &mut out[triples.len() * 4..];
        let n = usize::from(rest[0]) << 16 | rest.get(1).map_or(0, |b| usize::from(*b) << 8);
        tail[0] = ALPHABET[n >> 18];
        tail[1] = ALPHABET[(n >> 12) & 63];
        tail[2] = if rest.len() == 2 { ALPHABET[(n >> 6) & 63] } else { b'=' };
        tail[3] = b'=';
    }
    // SAFETY: every byte written is from `ALPHABET` or `=`, all ASCII.
    unsafe { String::from_utf8_unchecked(out) }
}

/// Canonical input only: length a multiple of four, padding only at the end, and zero unused bits.
pub(crate) fn decode(input: impl AsRef<[u8]>) -> Result<Vec<u8>, DecodeError> {
    let input = input.as_ref();
    if !input.len().is_multiple_of(4) {
        return Err(DecodeError);
    }
    let padding = match input {
        [.., b'=', b'='] => 2,
        [.., b'='] => 1,
        _ => 0,
    };
    let full = if padding > 0 { input.len() - 4 } else { input.len() };
    let mut out = vec![0u8; input.len() / 4 * 3 - padding];
    let (quads, _) = input[..full].as_chunks::<4>();
    let (triples, _) = out.as_chunks_mut::<3>();
    let mut bad = 0u32;
    for (src, dst) in quads.iter().zip(triples.iter_mut()) {
        let n = D0[usize::from(src[0])] | D1[usize::from(src[1])] | D2[usize::from(src[2])] | D3[usize::from(src[3])];
        bad |= n;
        *dst = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
    }
    if bad & BAD != 0 {
        return Err(DecodeError);
    }
    if padding > 0 {
        let last = &input[full..];
        let n = D0[usize::from(last[0])] | D1[usize::from(last[1])] | if padding == 1 { D2[usize::from(last[2])] } else { 0 };
        let unused = if padding == 2 { 0xffff } else { 0xff };
        if n & BAD != 0 || n & unused != 0 {
            return Err(DecodeError);
        }
        let at = full / 4 * 3;
        out[at] = (n >> 16) as u8;
        if padding == 1 {
            out[at + 1] = (n >> 8) as u8;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_4648_vectors() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(encode(plain.as_bytes()), coded);
            assert_eq!(decode(coded).unwrap(), plain.as_bytes());
        }
    }

    #[test]
    fn every_length_and_byte_round_trips() {
        let bytes: Vec<u8> = (0..=255u8).cycle().take(1027).collect();
        for len in 0..bytes.len() {
            assert_eq!(decode(encode(&bytes[..len])).unwrap(), &bytes[..len]);
        }
    }

    #[test]
    fn non_canonical_or_damaged_input_is_refused() {
        for bad in ["Zg=", "Zg", "Z===", "Zh==", "Zm9=", "Zm9v=", "Zm=v", "Zm9v\n", "Zm 9", "====", "Zg==Zg==", "*m9v"] {
            assert_eq!(decode(bad), Err(DecodeError), "{bad:?}");
        }
    }

    #[test]
    fn random_mutations_never_panic_and_accepted_input_re_encodes_to_itself() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let alphabet: Vec<u8> = ALPHABET.iter().copied().chain(*b"=-_ \n\0").collect();
        for _ in 0..200_000 {
            let len = (next() % 24) as usize;
            let input: Vec<u8> = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
            if let Ok(decoded) = decode(&input) {
                assert_eq!(encode(&decoded).as_bytes(), &input[..]);
            }
        }
    }
}
