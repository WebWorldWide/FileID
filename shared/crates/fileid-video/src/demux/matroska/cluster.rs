//! Cluster walking: blocks become samples, unknown-size clusters included.

use std::io::{Read, Seek};

use super::ebml::{self, is_segment_level, read_header, uint};
use crate::io::BoundedReader;
use crate::limits::MAX_BOXES;
use crate::{Error, Result, SampleRef};

const TIMECODE: u32 = 0xE7;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const REFERENCE_BLOCK: u32 = 0xFB;
const KEY_FLAG: u8 = 0x80;
const LACING_MASK: u8 = 0x06;
const BLOCK_PREFIX: usize = 12;

pub struct Scan {
    pub track_number: u64,
    pub timecode_scale: u64,
    pub segment_end: u64,
    pub elements_seen: usize,
}

struct Block {
    offset: u64,
    size: u32,
    rel_ticks: i64,
    flags: u8,
}

fn parse_block<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    track: u64,
    start: u64,
    size: u64,
) -> Result<Option<Block>> {
    let want = size.min(BLOCK_PREFIX as u64) as usize;
    let mut buf = [0u8; BLOCK_PREFIX];
    r.read_exact_at(start, &mut buf[..want])?;
    let (number, vlen) = ebml::parse_vint(&buf[..want])?;
    let head = vlen + 3;
    if want < head || size < head as u64 {
        return Err(Error::Malformed("block shorter than its header"));
    }
    if number != Some(track) {
        return Ok(None);
    }
    let rel = i16::from_be_bytes([buf[vlen], buf[vlen + 1]]);
    let flags = buf[vlen + 2];
    if flags & LACING_MASK != 0 {
        return Ok(None);
    }
    let payload = size - head as u64;
    let size = u32::try_from(payload).map_err(|_| Error::LimitExceeded("block size"))?;
    Ok(Some(Block {
        offset: start + head as u64,
        size,
        rel_ticks: i64::from(rel),
        flags,
    }))
}

fn to_sample(block: &Block, scale: u64, key: bool) -> SampleRef {
    SampleRef {
        offset: block.offset,
        size: block.size,
        pts_ns: block.rel_ticks.saturating_mul(scale as i64),
        is_key: key,
    }
}

fn walk_group<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    scan: &mut Scan,
    start: u64,
    end: u64,
) -> Result<Option<SampleRef>> {
    let mut pos = start;
    let mut block = None;
    let mut has_reference = false;
    while pos < end {
        count(scan)?;
        let h = read_header(r, pos)?;
        let size = h.size.ok_or(Error::Malformed(
            "unknown-size element inside a block group",
        ))?;
        let data = pos + h.header_len;
        match h.id {
            BLOCK => block = parse_block(r, scan.track_number, data, size)?,
            REFERENCE_BLOCK => has_reference = true,
            _ => {}
        }
        pos = data.checked_add(size).ok_or(Error::Truncated)?;
    }
    Ok(block.map(|b| to_sample(&b, scan.timecode_scale, !has_reference)))
}

fn count(scan: &mut Scan) -> Result<()> {
    scan.elements_seen += 1;
    if scan.elements_seen > MAX_BOXES * 20 {
        return Err(Error::LimitExceeded("element count"));
    }
    Ok(())
}

pub struct ClusterHead {
    pub timecode_ns: i64,
    pub next: Option<u64>,
}

pub fn skim<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    scan: &mut Scan,
    at: u64,
) -> Result<Option<ClusterHead>> {
    let h = read_header(r, at)?;
    let data = at + h.header_len;
    if h.id != ebml::CLUSTER {
        let size = h.size.ok_or(Error::Malformed("unknown-size element"))?;
        return Ok(Some(ClusterHead {
            timecode_ns: i64::MIN,
            next: Some(data.checked_add(size).ok_or(Error::Truncated)?),
        }));
    }
    let Some(size) = h.size else { return Ok(None) };
    let first = read_header(r, data)?;
    let ts = if first.id == TIMECODE {
        let len = first.size.unwrap_or(0).min(8);
        uint(&r.read_vec_at(data + first.header_len, len)?) as i64
    } else {
        0
    };
    count(scan)?;
    Ok(Some(ClusterHead {
        timecode_ns: ts.saturating_mul(scan.timecode_scale as i64),
        next: Some(data.checked_add(size).ok_or(Error::Truncated)?),
    }))
}

pub fn scan_cluster<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    scan: &mut Scan,
    at: u64,
    out: &mut Vec<SampleRef>,
) -> Result<Option<u64>> {
    let h = read_header(r, at)?;
    let data = at + h.header_len;
    if h.id != ebml::CLUSTER {
        let size = h.size.ok_or(Error::Malformed("unknown-size element"))?;
        return Ok(Some(data.checked_add(size).ok_or(Error::Truncated)?));
    }
    let end = h.size.map(|s| data.saturating_add(s).min(scan.segment_end));
    let limit = end.unwrap_or(scan.segment_end);
    let first_new = out.len();
    let mut timecode = 0i64;
    let mut pos = data;
    let mut next = end;
    while pos < limit {
        count(scan)?;
        let child = match read_header(r, pos) {
            Ok(c) => c,
            Err(Error::Truncated) if end.is_none() => break,
            Err(e) => return Err(e),
        };
        if end.is_none() && is_segment_level(child.id) {
            next = Some(pos);
            break;
        }
        let size = child
            .size
            .ok_or(Error::Malformed("unknown-size element inside a cluster"))?;
        let child_data = pos + child.header_len;
        let child_end = child_data.checked_add(size).ok_or(Error::Truncated)?;
        match child.id {
            TIMECODE => timecode = uint(&r.read_vec_at(child_data, size.min(8))?) as i64,
            SIMPLE_BLOCK => {
                if let Some(b) = parse_block(r, scan.track_number, child_data, size)? {
                    out.push(to_sample(&b, scan.timecode_scale, b.flags & KEY_FLAG != 0));
                }
            }
            BLOCK_GROUP => out.extend(walk_group(r, scan, child_data, child_end)?),
            _ => {}
        }
        pos = child_end;
    }
    if end.is_none() && next.is_none() {
        next = Some(scan.segment_end);
    }
    let base = timecode.saturating_mul(scan.timecode_scale as i64);
    for s in &mut out[first_new..] {
        s.pts_ns = s.pts_ns.saturating_add(base);
    }
    Ok(next)
}
