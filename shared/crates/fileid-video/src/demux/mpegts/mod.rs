//! MPEG transport stream demuxer: one sample per video PES packet.

mod locate;
mod packet;
mod pes;
mod psi;

use std::io::{Read, Seek};

use self::packet::{Framing, detect};
use self::psi::VideoStream;
use crate::demux::Stop;
use crate::io::BoundedReader;
use crate::limits::{MAX_SAMPLE_BYTES, MAX_TABLE_ENTRIES, check_dimensions};
use crate::{Codec, Container, Error, Index, Result, SampleRef, VideoTrack, dims};

const MAX_PACKETS_PER_SAMPLE: u64 = 1 << 20;
const IDENTIFY_BYTES: usize = 256 * 1024;

pub(crate) struct Stream {
    framing: Framing,
    pid: u16,
    declared: VideoStream,
}

pub fn probe_framing<R: Read + Seek>(r: &mut BoundedReader<R>) -> bool {
    detect(r).is_ok()
}

fn open_stream<R: Read + Seek>(r: &mut BoundedReader<R>) -> Result<Stream> {
    let framing = detect(r)?;
    let pmt = psi::pmt_pid(r, framing)?;
    let declared = psi::video_stream(r, framing, pmt)?;
    Ok(Stream {
        framing,
        pid: declared.pid,
        declared,
    })
}

pub fn read_sample<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    pid: u16,
    sample: &SampleRef,
) -> Result<Vec<u8>> {
    let framing = detect(r)?;
    if u64::from(sample.size) > MAX_SAMPLE_BYTES {
        return Err(Error::LimitExceeded("sample size"));
    }
    let want = sample.size as usize;
    let first = sample
        .offset
        .checked_sub(framing.skip)
        .ok_or(Error::Malformed("bad sample offset"))?
        / framing.stride;
    let mut out = Vec::with_capacity(want);
    for i in 0..MAX_PACKETS_PER_SAMPLE {
        if out.len() >= want || first + i >= framing.packet_count(r.len()) {
            break;
        }
        let p = framing.read(r, first + i)?;
        if p.pid != pid || p.payload().is_empty() {
            continue;
        }
        if i > 0 && p.unit_start {
            break;
        }
        let mut payload = p.payload();
        if i == 0 {
            let header = pes::parse(payload)
                .ok_or(Error::Malformed("sample does not start a PES packet"))?;
            payload = &payload[header.payload_offset..];
        }
        out.extend_from_slice(&payload[..payload.len().min(want - out.len())]);
    }
    Ok(out)
}

struct Pending {
    position: u64,
    size: u64,
    pts: i64,
    key: bool,
}

fn scan_all<R: Read + Seek>(r: &mut BoundedReader<R>, stream: &Stream) -> Result<Vec<SampleRef>> {
    let mut done: Vec<SampleRef> = Vec::new();
    let mut open: Option<Pending> = None;
    let mut last_pts = 0i64;
    let close = |p: Pending, out: &mut Vec<SampleRef>| -> Result<()> {
        if out.len() as u64 >= MAX_TABLE_ENTRIES {
            return Err(Error::LimitExceeded("sample count"));
        }
        out.push(SampleRef {
            offset: p.position,
            size: p.size.min(u64::from(u32::MAX)) as u32,
            pts_ns: pes::to_ns(p.pts),
            is_key: p.key,
        });
        Ok(())
    };
    for i in 0..stream.framing.packet_count(r.len()) {
        let p = stream.framing.read(r, i)?;
        if p.pid != stream.pid || p.payload().is_empty() {
            continue;
        }
        let mut payload = p.payload();
        if p.unit_start {
            if let Some(prev) = open.take() {
                close(prev, &mut done)?;
            }
            let Some(header) = pes::parse(payload) else {
                continue;
            };
            let pts = header
                .pts
                .map_or(last_pts, |raw| pes::unwrap_pts(raw, last_pts));
            last_pts = pts;
            payload = &payload[header.payload_offset..];
            open = Some(Pending {
                position: stream.framing.position(i),
                size: 0,
                pts,
                key: p.random_access,
            });
        }
        if let Some(cur) = open.as_mut() {
            cur.size += payload.len() as u64;
        }
    }
    if let Some(prev) = open {
        close(prev, &mut done)?;
    }
    Ok(done)
}

fn identify<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    stream: &Stream,
    first: &SampleRef,
) -> Result<VideoTrack> {
    let mut probe = *first;
    probe.size = probe.size.min(IDENTIFY_BYTES as u32);
    let data = read_sample(r, stream.pid, &probe)?;
    let codec = match stream.declared.codec {
        Some(c) => c,
        None if data.starts_with(&[0xFF, 0xD8]) => Codec::Mjpeg,
        None => Codec::Other(*b"PRIV"),
    };
    let (width, height) = dims::from_bitstream(codec, &data)?;
    if (width, height) != (0, 0) {
        check_dimensions(width, height)?;
    }
    Ok(VideoTrack {
        codec,
        width,
        height,
        duration_ns: None,
        codec_config: Vec::new(),
        track_id: u32::from(stream.pid),
    })
}

pub fn parse<R: Read + Seek>(r: &mut BoundedReader<R>, stop: Stop) -> Result<Index> {
    let stream = open_stream(r)?;
    match stop {
        Stop::Never => {
            let samples = scan_all(r, &stream)?;
            let first = samples
                .iter()
                .find(|s| s.is_key)
                .or(samples.first())
                .ok_or(Error::Malformed("no video samples"))?;
            let track = identify(r, &stream, first)?;
            Ok(Index {
                container: Container::MpegTs,
                track,
                samples,
                start_ns: 0,
            })
        }
        Stop::Headers => locate::at_fraction(r, &stream, 0.0),
        Stop::AtFraction(fraction) => locate::at_fraction(r, &stream, fraction),
    }
}
