//! MP4 / QuickTime demuxer: sample index for the first video track.

mod boxes;
mod fragment;
pub mod fragments;
mod moov;
mod tables;

use std::io::{Read, Seek};

use self::boxes::{Walker, parse_header};
use self::fragment::FragmentClock;
use self::moov::VideoTrackInfo;
use crate::demux::{Reach, Stop};
use crate::io::BoundedReader;
use crate::limits::MAX_METADATA_BYTES;
use crate::{Container, Error, Index, Result, SampleRef};

const NS: i128 = 1_000_000_000;

fn to_ns(ticks: i64, timescale: u32) -> i64 {
    (i128::from(ticks) * NS / i128::from(timescale.max(1)))
        .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

struct Timeline {
    media_start: i64,
    empty_ns: i64,
    duration_ns: Option<u64>,
}

fn timeline(info: &VideoTrackInfo) -> Timeline {
    let mut media_start = 0;
    let mut empty_ns = 0i64;
    let mut edited_ns = 0i64;
    let mut seen_media = false;
    for edit in &info.edits {
        let ns = to_ns(
            edit.segment_duration.min(i64::MAX as u64) as i64,
            info.movie_timescale,
        );
        if edit.media_time < 0 {
            if !seen_media {
                empty_ns = empty_ns.saturating_add(ns);
            }
            continue;
        }
        if !seen_media {
            media_start = edit.media_time;
            seen_media = true;
        }
        edited_ns = edited_ns.saturating_add(ns);
    }
    let media_ns = match (info.media_duration, info.fragment_duration) {
        (0, 0) => 0,
        (0, movie_ticks) => to_ns(
            movie_ticks.min(i64::MAX as u64) as i64,
            info.movie_timescale,
        ),
        (ticks, _) => to_ns(ticks.min(i64::MAX as u64) as i64, info.timescale),
    };
    let duration_ns = if info.edits.is_empty() || edited_ns == 0 {
        media_ns
    } else {
        edited_ns
    };
    Timeline {
        media_start,
        empty_ns,
        duration_ns: u64::try_from(duration_ns).ok().filter(|d| *d > 0),
    }
}

fn sample(
    info: &VideoTrackInfo,
    tl: &Timeline,
    offset: u64,
    size: u32,
    ticks: i64,
    is_key: bool,
) -> SampleRef {
    let pts_ns =
        to_ns(ticks.saturating_sub(tl.media_start), info.timescale).saturating_add(tl.empty_ns);
    SampleRef {
        offset,
        size,
        pts_ns,
        is_key,
    }
}

fn table_samples(info: &VideoTrackInfo, tl: &Timeline) -> Vec<SampleRef> {
    let t = &info.table;
    (0..t.sizes.len())
        .map(|i| {
            sample(
                info,
                tl,
                t.offsets[i],
                t.sizes[i],
                t.dts[i] + t.cts_offsets[i],
                t.is_sync[i],
            )
        })
        .collect()
}

fn read_box_payload<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    at: u64,
    header_len: u64,
    size: Option<u64>,
) -> Result<Vec<u8>> {
    let end = size.map_or(r.len(), |s| at.saturating_add(s));
    let payload = end.checked_sub(at + header_len).ok_or(Error::Truncated)?;
    if payload > MAX_METADATA_BYTES {
        return Err(Error::LimitExceeded("metadata box size"));
    }
    r.read_vec_at(at + header_len, payload)
}

pub fn parse<R: Read + Seek>(r: &mut BoundedReader<R>, stop: Stop) -> Result<Index> {
    let mut reach = Reach::new(None);
    let mut walker = Walker::default();
    let mut info: Option<VideoTrackInfo> = None;
    let mut samples = Vec::new();
    let mut tl = None;
    let mut clock = FragmentClock { next_dts: 0 };
    let mut at = 0u64;
    while at.checked_add(8).is_some_and(|e| e <= r.len()) {
        walker.count_one()?;
        let head_len = (r.len() - at).min(16) as usize;
        let mut head = [0u8; 16];
        r.read_exact_at(at, &mut head[..head_len])?;
        let header = parse_header(&head[..head_len])?;
        match &header.kind {
            b"moov" if info.is_none() => {
                let payload = read_box_payload(r, at, header.header_len, header.size)?;
                let parsed = moov::parse(&payload, &mut walker)?;
                let t = timeline(&parsed);
                samples = table_samples(&parsed, &t);
                clock.next_dts = parsed.table.dts.last().copied().unwrap_or(0);
                reach = Reach::new(stop.resolve(t.duration_ns));
                tl = Some(t);
                info = Some(parsed);
            }
            b"moof" => {
                if let (Some(i), Some(t)) = (&info, &tl) {
                    let payload = read_box_payload(r, at, header.header_len, header.size)?;
                    let found = fragment::parse_moof(
                        &payload,
                        at,
                        i.track_id,
                        &i.defaults,
                        &mut clock,
                        &mut walker,
                    )?;
                    for f in found {
                        if samples.len() as u64 >= crate::limits::MAX_TABLE_ENTRIES {
                            return Err(Error::LimitExceeded("sample count"));
                        }
                        samples.push(sample(
                            i,
                            t,
                            f.offset,
                            f.size,
                            f.dts + f.cts_offset,
                            f.is_sync,
                        ));
                    }
                    if reach.reached(&samples) {
                        break;
                    }
                }
            }
            _ => {}
        }
        match header.size {
            Some(size) => at = at.checked_add(size).ok_or(Error::Truncated)?,
            None => break,
        }
    }
    let mut info = info.ok_or(Error::Malformed("no movie box"))?;
    let t = tl.ok_or(Error::Malformed("no movie box"))?;
    info.video.duration_ns = t.duration_ns;
    info.video.track_id = info.track_id;
    Ok(Index {
        container: Container::IsoBmff,
        track: info.video,
        samples,
        start_ns: 0,
    })
}
