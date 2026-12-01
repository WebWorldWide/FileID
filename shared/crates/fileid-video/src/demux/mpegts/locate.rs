//! Key-frame search without a global index: bisect the byte range by PTS.

use std::io::{Read, Seek};

use super::{Stream, identify, pes};
use crate::io::BoundedReader;
use crate::{Container, Error, Index, Result, SampleRef};

const TAIL_PACKETS: u64 = 6_000;
const MAX_STEPS: usize = 48;

struct KeyPacket {
    index: u64,
    pts: i64,
}

fn first_pts<R: Read + Seek>(r: &mut BoundedReader<R>, stream: &Stream) -> Result<i64> {
    for i in 0..stream.framing.packet_count(r.len()) {
        let p = stream.framing.read(r, i)?;
        if p.pid == stream.pid
            && p.unit_start
            && let Some(pts) = pes::parse(p.payload()).and_then(|h| h.pts)
        {
            return Ok(pts as i64);
        }
    }
    Err(Error::Malformed("no video timestamps"))
}

fn tail_span<R: Read + Seek>(r: &mut BoundedReader<R>, stream: &Stream, first: i64) -> Result<i64> {
    let count = stream.framing.packet_count(r.len());
    let mut stamps = Vec::new();
    for i in count.saturating_sub(TAIL_PACKETS)..count {
        let p = stream.framing.read(r, i)?;
        if p.pid == stream.pid
            && p.unit_start
            && let Some(raw) = pes::parse(p.payload()).and_then(|h| h.pts)
        {
            stamps.push(pes::unwrap_pts(raw, first));
        }
    }
    stamps.sort_unstable();
    let last = *stamps
        .last()
        .ok_or(Error::Malformed("no video timestamps near the end"))?;
    let frame = stamps
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| *d > 0)
        .min()
        .unwrap_or(0);
    Ok(last - first + frame)
}

fn next_key<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    stream: &Stream,
    from: u64,
    first: i64,
) -> Result<Option<KeyPacket>> {
    for i in from..stream.framing.packet_count(r.len()) {
        let p = stream.framing.read(r, i)?;
        if p.pid == stream.pid
            && p.unit_start
            && p.random_access
            && let Some(raw) = pes::parse(p.payload()).and_then(|h| h.pts)
        {
            return Ok(Some(KeyPacket {
                index: i,
                pts: pes::unwrap_pts(raw, first),
            }));
        }
    }
    Ok(None)
}

fn measure<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    stream: &Stream,
    key: &KeyPacket,
) -> Result<SampleRef> {
    let mut size = 0u64;
    for i in key.index..stream.framing.packet_count(r.len()) {
        let p = stream.framing.read(r, i)?;
        if p.pid != stream.pid || p.payload().is_empty() {
            continue;
        }
        if i > key.index && p.unit_start {
            break;
        }
        let header_len = if i == key.index {
            pes::parse(p.payload()).map_or(0, |h| h.payload_offset)
        } else {
            0
        };
        size += (p.payload().len() - header_len) as u64;
    }
    Ok(SampleRef {
        offset: stream.framing.position(key.index),
        size: size.min(u64::from(u32::MAX)) as u32,
        pts_ns: pes::to_ns(key.pts),
        is_key: true,
    })
}

pub fn at_fraction<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    stream: &Stream,
    fraction: f64,
) -> Result<Index> {
    let first = first_pts(r, stream)?;
    let span = tail_span(r, stream, first)?;
    let target = first + (span as f64 * fraction.clamp(0.0, 1.0)) as i64;
    let (mut lo, mut hi) = (0u64, stream.framing.packet_count(r.len()));
    let mut best = None;
    for _ in 0..MAX_STEPS {
        if hi <= lo {
            break;
        }
        let mid = lo + (hi - lo) / 2;
        match next_key(r, stream, mid, first)? {
            Some(key) if key.pts <= target => {
                lo = key.index + 1;
                best = Some(key);
            }
            _ => hi = mid,
        }
    }
    let key = match best {
        Some(k) => k,
        None => next_key(r, stream, 0, first)?.ok_or(Error::Malformed("no key frames found"))?,
    };
    let sample = measure(r, stream, &key)?;
    let mut track = identify(r, stream, &sample)?;
    track.duration_ns = u64::try_from(pes::to_ns(span)).ok().filter(|d| *d > 0);
    Ok(Index {
        container: Container::MpegTs,
        track,
        samples: vec![sample],
        start_ns: pes::to_ns(first),
    })
}
