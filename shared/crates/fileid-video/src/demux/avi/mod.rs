//! AVI demuxer: sample index for the first video stream.

mod header;
mod riff;
mod samples;

use std::io::{Read, Seek};

use self::header::AviVideo;
use self::riff::{chunks, list_children};
use self::samples::{Movi, RawSample, from_idx1, from_odml, scan_movi};
use crate::demux::Stop;
use crate::io::BoundedReader;
use crate::limits::MAX_METADATA_BYTES;
use crate::{Container, Error, Index, Result, SampleRef};

struct Layout {
    video: AviVideo,
    movi: Option<Movi>,
    idx1: Option<(u64, u64)>,
}

fn read_layout<R: Read + Seek>(r: &mut BoundedReader<R>) -> Result<Layout> {
    let head = r.read_array_at::<12>(0)?;
    if &head[..4] != b"RIFF" || &head[8..12] != b"AVI " {
        return Err(Error::UnknownContainer);
    }
    let riff_end = (u64::from(u32::from_le_bytes(head[4..8].try_into().unwrap())) + 8).min(r.len());
    let (mut video, mut movi, mut idx1) = (None, None, None);
    let mut pos = 12u64;
    while pos + 8 <= riff_end {
        let h = r.read_array_at::<8>(pos)?;
        let size = u64::from(u32::from_le_bytes(h[4..8].try_into().unwrap()));
        let data = pos + 8;
        match &h[..4] {
            b"LIST" => {
                let kind = r.read_array_at::<4>(data)?;
                if &kind == b"hdrl" && video.is_none() {
                    if size > MAX_METADATA_BYTES {
                        return Err(Error::LimitExceeded("header list size"));
                    }
                    let payload = r.read_vec_at(pos, size + 8)?;
                    let top = chunks(&payload)?;
                    let hdrl = list_children(&top[0], b"hdrl")?
                        .ok_or(Error::Malformed("bad header list"))?;
                    video = Some(header::parse(&hdrl)?);
                } else if &kind == b"movi" && movi.is_none() {
                    movi = Some(Movi {
                        fourcc_pos: data,
                        end: data + size,
                    });
                }
            }
            b"idx1" => idx1 = Some((data, size)),
            _ => {}
        }
        pos = data.saturating_add(size + (size & 1));
    }
    Ok(Layout {
        video: video.ok_or(Error::NoVideoTrack)?,
        movi,
        idx1,
    })
}

fn raw_samples<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    layout: &Layout,
) -> Result<Vec<RawSample>> {
    if let (Some(idx1), Some(movi)) = (layout.idx1, &layout.movi) {
        let found = from_idx1(r, &layout.video, idx1, movi)?;
        if !found.is_empty() {
            return Ok(found);
        }
    }
    if let Some(index) = &layout.video.super_index {
        let found = from_odml(r, index)?;
        if !found.is_empty() {
            return Ok(found);
        }
    }
    match &layout.movi {
        Some(movi) => scan_movi(r, &layout.video, movi),
        None => Err(Error::Malformed("no media data list")),
    }
}

pub fn parse<R: Read + Seek>(r: &mut BoundedReader<R>, _stop: Stop) -> Result<Index> {
    let layout = read_layout(r)?;
    let raw = raw_samples(r, &layout)?;
    let (scale, rate) = (
        u128::from(layout.video.scale),
        u128::from(layout.video.rate),
    );
    let samples = raw
        .iter()
        .enumerate()
        .map(|(i, s)| SampleRef {
            offset: s.offset,
            size: s.size,
            pts_ns: (i as u128 * scale * 1_000_000_000 / rate) as i64,
            is_key: s.is_key,
        })
        .collect();
    Ok(Index {
        container: Container::Avi,
        track: layout.video.track,
        samples,
        start_ns: 0,
    })
}
