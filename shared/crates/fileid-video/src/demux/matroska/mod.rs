//! Matroska / WebM demuxer: sample index for the first video track.

mod cluster;
mod cues;
mod ebml;
mod headers;
pub mod streams;

use std::io::{Read, Seek};

use self::cluster::{Scan, scan_cluster, skim};
use self::ebml::{elements, find, read_header, uint};
use self::headers::{MatroskaTrack, SegmentInfo, parse_info, parse_tracks};
use crate::demux::{Reach, Stop};
use crate::io::BoundedReader;
use crate::limits::MAX_METADATA_BYTES;
use crate::{Container, Error, Index, Result, SampleRef, VideoTrack};

const DOC_TYPE: u32 = 0x4282;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_POSITION: u32 = 0x53AC;
const BACKOFF_CLUSTERS: usize = 1;

struct Layout {
    container: Container,
    segment_data: u64,
    segment_end: u64,
    info: Option<SegmentInfo>,
    track: Option<MatroskaTrack>,
    cues: Option<u64>,
    first_cluster: Option<u64>,
}

fn read_payload<R: Read + Seek>(r: &mut BoundedReader<R>, at: u64) -> Result<Vec<u8>> {
    let h = read_header(r, at)?;
    let size = h
        .size
        .ok_or(Error::Malformed("unknown-size metadata element"))?;
    if size > MAX_METADATA_BYTES {
        return Err(Error::LimitExceeded("metadata element size"));
    }
    r.read_vec_at(at + h.header_len, size)
}

fn seek_positions(payload: &[u8]) -> Result<Vec<(u32, u64)>> {
    let mut out = Vec::new();
    for seek in elements(payload)?.iter().filter(|e| e.id == SEEK) {
        let fields = elements(seek.payload)?;
        if let (Some(id), Some(pos)) = (find(&fields, SEEK_ID), find(&fields, SEEK_POSITION)) {
            out.push((uint(id) as u32, uint(pos)));
        }
    }
    Ok(out)
}

fn read_layout<R: Read + Seek>(r: &mut BoundedReader<R>) -> Result<Layout> {
    let head = read_header(r, 0)?;
    if head.id != ebml::EBML_HEADER {
        return Err(Error::UnknownContainer);
    }
    let head_size = head
        .size
        .ok_or(Error::Malformed("unknown-size EBML header"))?;
    let doc_payload = read_payload(r, 0)?;
    let doc = elements(&doc_payload)?;
    let container = if find(&doc, DOC_TYPE) == Some(b"webm") {
        Container::WebM
    } else {
        Container::Matroska
    };
    let seg_at = head.header_len + head_size;
    let seg = read_header(r, seg_at)?;
    if seg.id != ebml::SEGMENT {
        return Err(Error::Malformed("no segment after EBML header"));
    }
    let segment_data = seg_at + seg.header_len;
    let segment_end = seg
        .size
        .map_or(r.len(), |s| segment_data.saturating_add(s))
        .min(r.len());
    let mut layout = Layout {
        container,
        segment_data,
        segment_end,
        info: None,
        track: None,
        cues: None,
        first_cluster: None,
    };
    let mut seeks = Vec::new();
    let mut pos = segment_data;
    while pos < segment_end && layout.first_cluster.is_none() {
        let h = read_header(r, pos)?;
        if h.id == ebml::CLUSTER {
            layout.first_cluster = Some(pos);
            break;
        }
        let size = h.size.ok_or(Error::Malformed(
            "unknown-size element before the first cluster",
        ))?;
        match h.id {
            ebml::SEEK_HEAD => seeks.extend(seek_positions(&read_payload(r, pos)?)?),
            ebml::INFO => layout.info = Some(parse_info(&read_payload(r, pos)?)?),
            ebml::TRACKS => layout.track = Some(parse_tracks(&read_payload(r, pos)?)?),
            ebml::CUES => layout.cues = Some(pos),
            _ => {}
        }
        pos = h
            .header_len
            .checked_add(size)
            .and_then(|step| pos.checked_add(step))
            .ok_or(Error::Truncated)?;
    }
    for (id, rel) in seeks {
        let at = segment_data.saturating_add(rel);
        match id {
            ebml::INFO if layout.info.is_none() => {
                layout.info = Some(parse_info(&read_payload(r, at)?)?)
            }
            ebml::TRACKS if layout.track.is_none() => {
                layout.track = Some(parse_tracks(&read_payload(r, at)?)?)
            }
            ebml::CUES if layout.cues.is_none() => layout.cues = Some(at),
            _ => {}
        }
    }
    Ok(layout)
}

fn start_by_cues<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    cues_at: Option<u64>,
    segment_data: u64,
    track: u64,
    target_ticks: u64,
) -> Option<u64> {
    let cues = cues::parse(&read_payload(r, cues_at?).ok()?).ok()?;
    cues::cluster_before(&cues, track, target_ticks).map(|p| segment_data + p)
}

fn start_by_skim<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    scan: &mut Scan,
    first: u64,
    target_ns: i64,
) -> Result<u64> {
    let mut recent: Vec<u64> = Vec::new();
    let mut at = first;
    while at < scan.segment_end {
        let Some(head) = skim(r, scan, at)? else {
            break;
        };
        if head.timecode_ns != i64::MIN {
            if head.timecode_ns > target_ns {
                break;
            }
            recent.push(at);
        }
        match head.next {
            Some(next) => at = next,
            None => break,
        }
    }
    let keep = recent.len().saturating_sub(BACKOFF_CLUSTERS + 1);
    Ok(recent.get(keep).copied().unwrap_or(first))
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeaderProbe {
    pub container: Container,
    pub track: VideoTrack,
    pub roll_degrees: f64,
    pub has_audio: bool,
}

/// Reads container type, duration, first video track metadata (including roll) and whether any
/// audio track is present from segment headers (`Info`, `Tracks`, `SeekHead`) without scanning
/// any `Cluster` or `Cues`.
pub fn probe_headers<R: Read + Seek>(source: R) -> Result<HeaderProbe> {
    let mut reader = BoundedReader::new(source)?;
    let layout = read_layout(&mut reader)?;
    let info = layout
        .info
        .ok_or(Error::Malformed("segment without Info"))?;
    let mut track = layout.track.ok_or(Error::NoVideoTrack)?;
    track.video.duration_ns = info.duration_ns;
    Ok(HeaderProbe {
        container: layout.container,
        track: track.video,
        roll_degrees: track.roll_degrees,
        has_audio: track.has_audio,
    })
}

pub fn parse<R: Read + Seek>(r: &mut BoundedReader<R>, stop: Stop) -> Result<Index> {
    let layout = read_layout(r)?;
    let info = layout
        .info
        .ok_or(Error::Malformed("segment without Info"))?;
    let mut track = layout.track.ok_or(Error::NoVideoTrack)?;
    track.video.duration_ns = info.duration_ns;
    if matches!(stop, Stop::Headers) && info.duration_ns.is_some() {
        return Ok(Index {
            container: layout.container,
            track: track.video,
            samples: Vec::new(),
            start_ns: 0,
        });
    }
    let stop_ns = stop.resolve(info.duration_ns);
    let mut scan = Scan {
        track_number: track.number,
        timecode_scale: info.timecode_scale,
        segment_end: layout.segment_end,
        elements_seen: 0,
    };
    let first = layout.first_cluster;
    let mut at = match (stop_ns, first) {
        (_, None) => layout.segment_end,
        (None, Some(first)) => first,
        (Some(target), Some(first)) => {
            let ticks = (target / info.timecode_scale as i64).max(0) as u64;
            match start_by_cues(r, layout.cues, layout.segment_data, track.number, ticks) {
                Some(pos) => pos,
                None => start_by_skim(r, &mut scan, first, target)?,
            }
        }
    };
    let mut samples: Vec<SampleRef> = Vec::new();
    let mut reach = Reach::new(stop_ns);
    while at < layout.segment_end {
        match scan_cluster(r, &mut scan, at, &mut samples)? {
            Some(next) if next > at => at = next,
            _ => break,
        }
        if samples.len() as u64 > crate::limits::MAX_TABLE_ENTRIES {
            return Err(Error::LimitExceeded("sample count"));
        }
        if reach.reached(&samples) {
            break;
        }
    }
    Ok(Index {
        container: layout.container,
        track: track.video,
        samples,
        start_ns: 0,
    })
}
