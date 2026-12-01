//! Sample discovery: `idx1`, OpenDML standard indexes, or a raw `movi` scan.

use std::io::{Read, Seek};

use super::header::AviVideo;
use super::riff::le32;
use crate::io::BoundedReader;
use crate::limits::{MAX_BOXES, MAX_METADATA_BYTES, MAX_TABLE_ENTRIES, check_table};
use crate::{Codec, Error, Result};

const IDX1_KEYFRAME: u32 = 0x10;
const ODML_NON_KEY: u32 = 0x8000_0000;

pub struct RawSample {
    pub offset: u64,
    pub size: u32,
    pub is_key: bool,
}

pub struct Movi {
    pub fourcc_pos: u64,
    pub end: u64,
}

fn chunk_matches(id: &[u8], stream: usize) -> bool {
    let digits = std::str::from_utf8(&id[..2])
        .ok()
        .and_then(|s| s.parse().ok());
    digits == Some(stream) && matches!(&id[2..4], b"dc" | b"db")
}

fn push(out: &mut Vec<RawSample>, sample: RawSample) -> Result<()> {
    if out.len() as u64 >= MAX_TABLE_ENTRIES {
        return Err(Error::LimitExceeded("sample count"));
    }
    out.push(sample);
    Ok(())
}

pub fn from_idx1<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    video: &AviVideo,
    idx1: (u64, u64),
    movi: &Movi,
) -> Result<Vec<RawSample>> {
    if idx1.1 > MAX_METADATA_BYTES {
        return Err(Error::LimitExceeded("idx1 size"));
    }
    let data = r.read_vec_at(idx1.0, idx1.1)?;
    let count = check_table((data.len() / 16) as u64)?;
    let first_video =
        (0..count).find(|i| chunk_matches(&data[i * 16..i * 16 + 4], video.stream_number));
    let relative = match first_video {
        Some(i) => {
            let off = u64::from(le32(&data, i * 16 + 8)?);
            let probe = movi
                .fourcc_pos
                .checked_add(off)
                .filter(|p| p + 4 <= r.len());
            probe.is_some_and(|p| {
                r.read_array_at::<4>(p)
                    .is_ok_and(|id| chunk_matches(&id, video.stream_number))
            })
        }
        None => true,
    };
    let mut out = Vec::new();
    for i in 0..count {
        let e = &data[i * 16..i * 16 + 16];
        if !chunk_matches(&e[..4], video.stream_number) {
            continue;
        }
        let off = u64::from(le32(e, 8)?);
        let base = if relative { movi.fourcc_pos } else { 0 };
        let offset = base
            .checked_add(off)
            .and_then(|o| o.checked_add(8))
            .ok_or(Error::Malformed("index offset overflow"))?;
        push(
            &mut out,
            RawSample {
                offset,
                size: le32(e, 12)?,
                is_key: le32(e, 4)? & IDX1_KEYFRAME != 0,
            },
        )?;
    }
    Ok(out)
}

pub fn from_odml<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    super_index: &[u8],
) -> Result<Vec<RawSample>> {
    let entries = le32(super_index, 4)? as usize;
    let entries = check_table(entries as u64)?;
    let mut out = Vec::new();
    for i in 0..entries {
        let at = 24 + i * 16;
        let Some(raw) = super_index.get(at..at + 8) else {
            return Err(Error::Truncated);
        };
        let ix_pos = u64::from_le_bytes(raw.try_into().unwrap());
        let ix = read_chunk_payload(r, ix_pos)?;
        let base = u64::from_le_bytes(ix.get(12..20).ok_or(Error::Truncated)?.try_into().unwrap());
        let count = check_table(u64::from(le32(&ix, 4)?))?;
        for j in 0..count {
            let at = 24 + j * 8;
            let offset = u64::from(le32(&ix, at)?);
            let size = le32(&ix, at + 4)?;
            push(
                &mut out,
                RawSample {
                    offset: base
                        .checked_add(offset)
                        .ok_or(Error::Malformed("index offset overflow"))?,
                    size: size & !ODML_NON_KEY,
                    is_key: size & ODML_NON_KEY == 0,
                },
            )?;
        }
    }
    Ok(out)
}

fn read_chunk_payload<R: Read + Seek>(r: &mut BoundedReader<R>, at: u64) -> Result<Vec<u8>> {
    let head = r.read_array_at::<8>(at)?;
    let size = u64::from(u32::from_le_bytes(head[4..8].try_into().unwrap()));
    if size > MAX_METADATA_BYTES {
        return Err(Error::LimitExceeded("index chunk size"));
    }
    r.read_vec_at(at + 8, size)
}

pub fn scan_movi<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    video: &AviVideo,
    movi: &Movi,
) -> Result<Vec<RawSample>> {
    let mut out = Vec::new();
    let mut pos = movi.fourcc_pos + 4;
    let all_key = video.track.codec == Codec::Mjpeg;
    let mut visited = 0usize;
    while pos + 8 <= movi.end.min(r.len()) {
        visited += 1;
        if visited > MAX_BOXES * 20 {
            return Err(Error::LimitExceeded("chunk count"));
        }
        let head = r.read_array_at::<8>(pos)?;
        let size = u32::from_le_bytes(head[4..8].try_into().unwrap());
        if &head[..4] == b"LIST" {
            pos += 12;
            continue;
        }
        if chunk_matches(&head[..4], video.stream_number) {
            let is_key = all_key || out.is_empty();
            push(
                &mut out,
                RawSample {
                    offset: pos + 8,
                    size,
                    is_key,
                },
            )?;
        }
        pos = pos.saturating_add(8 + u64::from(size) + u64::from(size & 1));
    }
    Ok(out)
}
