//! EBML element framing, both from a file and from memory.

use std::io::{Read, Seek};

use crate::io::BoundedReader;
use crate::limits::MAX_BOXES;
use crate::{Error, Result};

pub const SEGMENT: u32 = 0x1853_8067;
pub const SEEK_HEAD: u32 = 0x114D_9B74;
pub const INFO: u32 = 0x1549_A966;
pub const TRACKS: u32 = 0x1654_AE6B;
pub const CLUSTER: u32 = 0x1F43_B675;
pub const CUES: u32 = 0x1C53_BB6B;
pub const TAGS: u32 = 0x1254_C367;
pub const ATTACHMENTS: u32 = 0x1941_A469;
pub const CHAPTERS: u32 = 0x1043_A770;
pub const EBML_HEADER: u32 = 0x1A45_DFA3;

const MAX_ID_LEN: usize = 4;
const MAX_SIZE_LEN: usize = 8;

pub fn is_segment_level(id: u32) -> bool {
    matches!(
        id,
        SEEK_HEAD | INFO | TRACKS | CLUSTER | CUES | TAGS | ATTACHMENTS | CHAPTERS
    )
}

#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub id: u32,
    pub header_len: u64,
    pub size: Option<u64>,
}

pub fn parse_header(bytes: &[u8]) -> Result<Header> {
    let first = *bytes.first().ok_or(Error::Truncated)?;
    let id_len = first.leading_zeros() as usize + 1;
    if id_len > MAX_ID_LEN {
        return Err(Error::Malformed("invalid element id"));
    }
    let id_bytes = bytes.get(..id_len).ok_or(Error::Truncated)?;
    let id = id_bytes
        .iter()
        .fold(0u32, |acc, b| acc << 8 | u32::from(*b));
    let (size, size_len) = parse_vint(&bytes[id_len..])?;
    Ok(Header {
        id,
        header_len: (id_len + size_len) as u64,
        size,
    })
}

pub fn parse_vint(bytes: &[u8]) -> Result<(Option<u64>, usize)> {
    let first = *bytes.first().ok_or(Error::Truncated)?;
    let len = first.leading_zeros() as usize + 1;
    if len > MAX_SIZE_LEN {
        return Err(Error::Malformed("invalid variable-length integer"));
    }
    let raw = bytes.get(..len).ok_or(Error::Truncated)?;
    let mut value = u64::from(first) & (0xFF >> len);
    let mut all_ones = value == (0xFF >> len);
    for b in &raw[1..] {
        value = value << 8 | u64::from(*b);
        all_ones &= *b == 0xFF;
    }
    Ok(((!all_ones).then_some(value), len))
}

pub fn read_header<R: Read + Seek>(r: &mut BoundedReader<R>, at: u64) -> Result<Header> {
    let n = r
        .len()
        .checked_sub(at)
        .ok_or(Error::Truncated)?
        .min((MAX_ID_LEN + MAX_SIZE_LEN) as u64) as usize;
    let mut buf = [0u8; MAX_ID_LEN + MAX_SIZE_LEN];
    r.read_exact_at(at, &mut buf[..n])?;
    parse_header(&buf[..n])
}

pub struct Element<'a> {
    pub id: u32,
    pub payload: &'a [u8],
}

pub fn elements(data: &[u8]) -> Result<Vec<Element<'_>>> {
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        if out.len() >= MAX_BOXES {
            return Err(Error::LimitExceeded("element count"));
        }
        let header = parse_header(rest)?;
        let start = header.header_len as usize;
        let end = match header.size {
            Some(size) => start
                .checked_add(usize::try_from(size).map_err(|_| Error::Truncated)?)
                .ok_or(Error::Truncated)?,
            None => rest.len(),
        };
        let payload = rest.get(start..end).ok_or(Error::Truncated)?;
        out.push(Element {
            id: header.id,
            payload,
        });
        rest = &rest[end..];
    }
    Ok(out)
}

pub fn find<'a>(elements: &[Element<'a>], id: u32) -> Option<&'a [u8]> {
    elements.iter().find(|e| e.id == id).map(|e| e.payload)
}

pub fn uint(payload: &[u8]) -> u64 {
    payload
        .iter()
        .take(8)
        .fold(0, |acc, b| acc << 8 | u64::from(*b))
}

pub fn float(payload: &[u8]) -> Option<f64> {
    match payload.len() {
        4 => Some(f64::from(f32::from_be_bytes(payload.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(payload.try_into().ok()?)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ids_sizes_and_unknown_size() {
        let h = parse_header(&[0x1A, 0x45, 0xDF, 0xA3, 0x9F]).unwrap();
        assert_eq!((h.id, h.size, h.header_len), (EBML_HEADER, Some(31), 5));
        let unknown = parse_header(&[
            0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ])
        .unwrap();
        assert_eq!((unknown.id, unknown.size), (CLUSTER, None));
    }

    #[test]
    fn invalid_leading_bytes_are_malformed_not_panics() {
        assert!(matches!(
            parse_header(&[0x00, 0x00]),
            Err(Error::Malformed(_))
        ));
        assert!(matches!(parse_vint(&[0x00]), Err(Error::Malformed(_))));
        assert!(matches!(parse_header(&[0x1A, 0x45]), Err(Error::Truncated)));
    }

    #[test]
    fn elements_reject_payloads_past_the_buffer() {
        assert!(matches!(
            elements(&[0xA3, 0x85, 1, 2]),
            Err(Error::Truncated)
        ));
        let ok = elements(&[0xA3, 0x82, 1, 2, 0xEC, 0x80]).unwrap();
        assert_eq!(ok.len(), 2);
        assert_eq!(uint(ok[0].payload), 0x0102);
    }
}
