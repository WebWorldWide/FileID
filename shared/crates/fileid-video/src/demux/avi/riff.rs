//! RIFF chunk framing.

use crate::limits::MAX_BOXES;
use crate::{Error, Result};

pub struct Chunk<'a> {
    pub id: [u8; 4],
    pub payload: &'a [u8],
}

pub fn chunks(data: &[u8]) -> Result<Vec<Chunk<'_>>> {
    let mut out = Vec::new();
    let mut rest = data;
    while rest.len() >= 8 {
        if out.len() >= MAX_BOXES {
            return Err(Error::LimitExceeded("chunk count"));
        }
        let size = u32::from_le_bytes(rest[4..8].try_into().unwrap()) as usize;
        let payload = rest.get(8..8 + size).ok_or(Error::Truncated)?;
        out.push(Chunk {
            id: rest[..4].try_into().unwrap(),
            payload,
        });
        rest = rest.get(8 + size + (size & 1)..).unwrap_or_default();
    }
    Ok(out)
}

pub fn list_children<'a>(chunk: &Chunk<'a>, list_type: &[u8; 4]) -> Result<Option<Vec<Chunk<'a>>>> {
    if &chunk.id != b"LIST" || chunk.payload.get(..4) != Some(list_type) {
        return Ok(None);
    }
    chunks(&chunk.payload[4..]).map(Some)
}

pub fn find<'a>(chunks: &[Chunk<'a>], id: &[u8; 4]) -> Option<&'a [u8]> {
    chunks.iter().find(|c| &c.id == id).map(|c| c.payload)
}

pub fn le32(bytes: &[u8], at: usize) -> Result<u32> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .ok_or(Error::Truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_padded_chunks_and_rejects_overlong_ones() {
        let data = [
            b'a', b'b', b'c', b'd', 3, 0, 0, 0, 1, 2, 3, 0, b'e', b'f', b'g', b'h', 0, 0, 0, 0,
        ];
        let got = chunks(&data).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].payload, &[1, 2, 3]);
        let bad = [b'a', b'b', b'c', b'd', 9, 0, 0, 0, 1];
        assert!(matches!(chunks(&bad), Err(Error::Truncated)));
    }
}
