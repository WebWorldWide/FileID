//! Whole-file Matroska / WebM scan for stream copy: every track and every packet, with no payload read.

use std::io::{BufReader, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};

use super::ebml::{self, elements, find, float, is_segment_level, parse_vint, uint};
use crate::limits::{MAX_METADATA_BYTES, check_dimensions};
use crate::{Container, Error, Result};

const DOC_TYPE: u32 = 0x4282;
const TIMECODE_SCALE: u32 = 0x2A_D7B1;
const DURATION: u32 = 0x4489;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_NUMBER: u32 = 0xD7;
const TRACK_TYPE: u32 = 0x83;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63A2;
const DEFAULT_DURATION: u32 = 0x23_E383;
const LANGUAGE: u32 = 0x22_B59C;
const CODEC_DELAY: u32 = 0x56AA;
const SEEK_PRE_ROLL: u32 = 0x56BB;
const CONTENT_ENCODINGS: u32 = 0x6D80;
const VIDEO: u32 = 0xE0;
const PIXEL_WIDTH: u32 = 0xB0;
const PIXEL_HEIGHT: u32 = 0xBA;
const PROJECTION: u32 = 0x7670;
const PROJECTION_POSE_ROLL: u32 = 0x7675;
const COLOUR: u32 = 0x55B0;
const TRANSFER: u32 = 0x55BA;
const PRIMARIES: u32 = 0x55BB;
const AUDIO: u32 = 0xE1;
const SAMPLING_FREQUENCY: u32 = 0xB5;
const CHANNELS: u32 = 0x9F;
const BIT_DEPTH: u32 = 0x6264;
const TIMECODE: u32 = 0xE7;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const BLOCK_DURATION: u32 = 0x9B;
const REFERENCE_BLOCK: u32 = 0xFB;

const DEFAULT_TIMECODE_SCALE: u64 = 1_000_000;
const KEY_FLAG: u8 = 0x80;
const LACING_MASK: u8 = 0x06;
const MAX_TRACKS: usize = 64;
const MAX_PACKETS: usize = 30_000_000;
const MAX_ELEMENTS: u64 = 400_000_000;
const MAX_CODEC_PRIVATE: usize = 1 << 20;
const TRANSFER_PQ: u64 = 16;
const TRANSFER_HLG: u64 = 18;
const PRIMARIES_BT2020: u64 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
    Video,
    Audio,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackInfo {
    pub number: u64,
    pub kind: TrackKind,
    pub codec_id: String,
    pub codec_private: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub sample_rate: f64,
    pub channels: u32,
    pub bit_depth: u32,
    pub default_duration_ns: u64,
    pub codec_delay_ns: u64,
    pub seek_preroll_ns: u64,
    pub language: String,
    pub hdr: bool,
    /// Roll of a rectangular picture in degrees, as ffmpeg and the Matroska projection element define it: positive
    /// turns the displayed picture counter-clockwise.
    pub roll_degrees: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacketRef {
    pub track: u64,
    pub pts_ns: i64,
    pub duration_ns: Option<u64>,
    pub key: bool,
    pub offset: u64,
    pub size: u32,
}

#[derive(Clone, Debug)]
pub struct MatroskaFile {
    pub container: Container,
    pub duration_ns: Option<u64>,
    pub tracks: Vec<TrackInfo>,
    pub packets: Vec<PacketRef>,
}

impl MatroskaFile {
    pub fn track(&self, number: u64) -> Option<&TrackInfo> {
        self.tracks.iter().find(|t| t.number == number)
    }
}

struct Source<R> {
    inner: BufReader<R>,
    pos: u64,
    len: u64,
    elements_seen: u64,
}

impl<R: Read + Seek> Source<R> {
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<()> {
        self.inner.read_exact(buf)?;
        self.pos += buf.len() as u64;
        Ok(())
    }

    fn skip_to(&mut self, target: u64) -> Result<()> {
        if target > self.len {
            return Err(Error::Truncated);
        }
        let delta = i64::try_from(target as i128 - self.pos as i128)
            .map_err(|_| Error::Malformed("seek distance"))?;
        self.inner.seek_relative(delta)?;
        self.pos = target;
        Ok(())
    }

    fn header(&mut self) -> Result<ebml::Header> {
        self.elements_seen += 1;
        if self.elements_seen > MAX_ELEMENTS {
            return Err(Error::LimitExceeded("element count"));
        }
        let mut buf = [0u8; 12];
        let want = (self.len.saturating_sub(self.pos)).min(12) as usize;
        if want == 0 {
            return Err(Error::Truncated);
        }
        self.read_exact(&mut buf[..want])?;
        let header = ebml::parse_header(&buf[..want])?;
        let used = header.header_len as usize;
        let back = i64::try_from(want - used).unwrap_or(0);
        self.inner.seek_relative(-back)?;
        self.pos -= back as u64;
        Ok(header)
    }

    fn payload(&mut self, size: u64) -> Result<Vec<u8>> {
        if size > MAX_METADATA_BYTES {
            return Err(Error::LimitExceeded("metadata element size"));
        }
        let end = self.pos.checked_add(size).ok_or(Error::Truncated)?;
        if end > self.len {
            return Err(Error::Truncated);
        }
        let mut buf = vec![0u8; size as usize];
        self.read_exact(&mut buf)?;
        Ok(buf)
    }
}

fn parse_track(payload: &[u8]) -> Result<Option<TrackInfo>> {
    let fields = elements(payload)?;
    if find(&fields, CONTENT_ENCODINGS).is_some() {
        return Err(Error::Malformed(
            "track uses content encoding (compression or encryption)",
        ));
    }
    let kind = match find(&fields, TRACK_TYPE).map(uint) {
        Some(1) => TrackKind::Video,
        Some(2) => TrackKind::Audio,
        _ => TrackKind::Other,
    };
    let private = find(&fields, CODEC_PRIVATE).unwrap_or_default();
    if private.len() > MAX_CODEC_PRIVATE {
        return Err(Error::LimitExceeded("codec private size"));
    }
    let mut track = TrackInfo {
        number: find(&fields, TRACK_NUMBER).map_or(0, uint),
        kind,
        codec_id: String::from_utf8_lossy(find(&fields, CODEC_ID).unwrap_or_default()).into_owned(),
        codec_private: private.to_vec(),
        width: 0,
        height: 0,
        sample_rate: 0.0,
        channels: 0,
        bit_depth: 0,
        default_duration_ns: find(&fields, DEFAULT_DURATION).map_or(0, uint),
        codec_delay_ns: find(&fields, CODEC_DELAY).map_or(0, uint),
        seek_preroll_ns: find(&fields, SEEK_PRE_ROLL).map_or(0, uint),
        language: String::from_utf8_lossy(find(&fields, LANGUAGE).unwrap_or(b"eng")).into_owned(),
        hdr: false,
        roll_degrees: 0.0,
    };
    if track.number == 0 {
        return Err(Error::Malformed("track number zero"));
    }
    match kind {
        TrackKind::Video => {
            let video = elements(
                find(&fields, VIDEO)
                    .ok_or(Error::Malformed("video track without Video element"))?,
            )?;
            let dim = |id| find(&video, id).map_or(0, uint).min(u64::from(u32::MAX)) as u32;
            track.width = dim(PIXEL_WIDTH);
            track.height = dim(PIXEL_HEIGHT);
            check_dimensions(track.width, track.height)?;
            if let Some(projection) = find(&video, PROJECTION) {
                track.roll_degrees = find(&elements(projection)?, PROJECTION_POSE_ROLL)
                    .and_then(float)
                    .filter(|roll| roll.is_finite() && roll.abs() <= 360.0)
                    .unwrap_or(0.0);
            }
            if let Some(colour) = find(&video, COLOUR) {
                let colour = elements(colour)?;
                let transfer = find(&colour, TRANSFER).map_or(0, uint);
                let primaries = find(&colour, PRIMARIES).map_or(0, uint);
                track.hdr =
                    matches!(transfer, TRANSFER_PQ | TRANSFER_HLG) || primaries == PRIMARIES_BT2020;
            }
        }
        TrackKind::Audio => {
            if let Some(audio) = find(&fields, AUDIO) {
                let audio = elements(audio)?;
                track.sample_rate = find(&audio, SAMPLING_FREQUENCY)
                    .and_then(float)
                    .filter(|v| v.is_finite() && *v > 0.0 && *v < 1_000_000.0)
                    .unwrap_or(8000.0);
                track.channels = find(&audio, CHANNELS).map_or(1, uint).min(255) as u32;
                track.bit_depth = find(&audio, BIT_DEPTH).map_or(0, uint).min(64) as u32;
            }
        }
        TrackKind::Other => {}
    }
    Ok(Some(track))
}

fn parse_tracks(payload: &[u8]) -> Result<Vec<TrackInfo>> {
    let mut out = Vec::new();
    for entry in elements(payload)?.iter().filter(|e| e.id == TRACK_ENTRY) {
        if out.len() >= MAX_TRACKS {
            return Err(Error::LimitExceeded("track count"));
        }
        out.extend(parse_track(entry.payload)?);
    }
    Ok(out)
}

struct BlockHead {
    track: u64,
    rel_ticks: i64,
    flags: u8,
    header_len: u64,
}

fn read_block_head<R: Read + Seek>(src: &mut Source<R>, size: u64) -> Result<BlockHead> {
    let mut first = [0u8; 1];
    src.read_exact(&mut first)?;
    let vlen = first[0].leading_zeros() as usize + 1;
    if vlen > 8 {
        return Err(Error::Malformed("block track number"));
    }
    let mut buf = [0u8; 11];
    buf[0] = first[0];
    src.read_exact(&mut buf[1..vlen + 3])?;
    let head = vlen as u64 + 3;
    if size < head {
        return Err(Error::Malformed("block shorter than its header"));
    }
    let (number, _) = parse_vint(&buf[..vlen])?;
    Ok(BlockHead {
        track: number.ok_or(Error::Malformed("block track number"))?,
        rel_ticks: i64::from(i16::from_be_bytes([buf[vlen], buf[vlen + 1]])),
        flags: buf[vlen + 2],
        header_len: head,
    })
}

struct Scanner<'a, R> {
    src: Source<R>,
    file: MatroskaFile,
    scale: u64,
    cancel: &'a AtomicBool,
    cluster_base: i64,
}

impl<R: Read + Seek> Scanner<'_, R> {
    fn check_cancel(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::DeadlineExceeded);
        }
        Ok(())
    }

    fn push(&mut self, packet: PacketRef) -> Result<()> {
        if self.file.packets.len() >= MAX_PACKETS {
            return Err(Error::LimitExceeded("packet count"));
        }
        self.file.packets.push(packet);
        Ok(())
    }

    fn ticks_to_ns(&self, ticks: i64) -> i64 {
        ticks.saturating_mul(self.scale as i64)
    }

    fn block(
        &mut self,
        size: u64,
        reference: Option<bool>,
        duration: Option<u64>,
    ) -> Result<PacketRef> {
        let start = self.src.pos;
        let head = read_block_head(&mut self.src, size)?;
        if head.flags & LACING_MASK != 0 {
            return Err(Error::Malformed("laced blocks are not supported"));
        }
        let payload = size - head.header_len;
        let offset = start + head.header_len;
        let key = match reference {
            Some(has_reference) => !has_reference,
            None => head.flags & KEY_FLAG != 0,
        };
        Ok(PacketRef {
            track: head.track,
            pts_ns: self.ticks_to_ns(self.cluster_base.saturating_add(head.rel_ticks)),
            duration_ns: duration.map(|d| d.saturating_mul(self.scale)),
            key,
            offset,
            size: u32::try_from(payload).map_err(|_| Error::LimitExceeded("block size"))?,
        })
    }

    fn group(&mut self, end: u64) -> Result<()> {
        let mut pending: Option<(u64, u64)> = None;
        let mut has_reference = false;
        let mut duration = None;
        while self.src.pos < end {
            let at = self.src.pos;
            let h = self.src.header()?;
            let size = h.size.ok_or(Error::Malformed(
                "unknown-size element inside a block group",
            ))?;
            let data = at + h.header_len;
            let child_end = data.checked_add(size).ok_or(Error::Truncated)?;
            self.src.skip_to(data)?;
            match h.id {
                BLOCK => {
                    pending = Some((data, size));
                    self.src.skip_to(child_end)?;
                }
                REFERENCE_BLOCK => {
                    has_reference = true;
                    self.src.skip_to(child_end)?;
                }
                BLOCK_DURATION => {
                    duration = Some(uint(&self.src.payload(size.min(8))?));
                    self.src.skip_to(child_end)?;
                }
                _ => self.src.skip_to(child_end)?,
            }
        }
        if let Some((data, size)) = pending {
            self.src.skip_to(data)?;
            let packet = self.block(size, Some(has_reference), duration)?;
            self.src.skip_to(end)?;
            self.push(packet)?;
        }
        Ok(())
    }

    fn cluster(&mut self, end: Option<u64>) -> Result<Option<u64>> {
        let limit = end.unwrap_or(self.src.len);
        self.cluster_base = 0;
        while self.src.pos < limit {
            self.check_cancel()?;
            let at = self.src.pos;
            let h = match self.src.header() {
                Ok(h) => h,
                Err(Error::Truncated) if end.is_none() => return Ok(None),
                Err(e) => return Err(e),
            };
            if end.is_none() && is_segment_level(h.id) {
                self.src.skip_to(at)?;
                return Ok(Some(at));
            }
            let size = h
                .size
                .ok_or(Error::Malformed("unknown-size element inside a cluster"))?;
            let data = at + h.header_len;
            let child_end = data.checked_add(size).ok_or(Error::Truncated)?;
            self.src.skip_to(data)?;
            match h.id {
                TIMECODE => {
                    self.cluster_base = uint(&self.src.payload(size.min(8))?) as i64;
                    self.src.skip_to(child_end)?;
                }
                SIMPLE_BLOCK => {
                    let packet = self.block(size, None, None)?;
                    self.src.skip_to(child_end)?;
                    self.push(packet)?;
                }
                BLOCK_GROUP => {
                    self.group(child_end)?;
                    self.src.skip_to(child_end)?;
                }
                _ => self.src.skip_to(child_end)?,
            }
        }
        Ok(end)
    }

    fn segment(&mut self, end: u64) -> Result<()> {
        while self.src.pos < end {
            self.check_cancel()?;
            let at = self.src.pos;
            let h = match self.src.header() {
                Ok(h) => h,
                Err(Error::Truncated) => break,
                Err(e) => return Err(e),
            };
            let data = at + h.header_len;
            if h.id == ebml::CLUSTER {
                let cluster_end = h.size.map(|s| data.saturating_add(s).min(end));
                self.src.skip_to(data)?;
                match self.cluster(cluster_end)? {
                    Some(next) => self.src.skip_to(next.min(end))?,
                    None => break,
                }
                continue;
            }
            let size = h
                .size
                .ok_or(Error::Malformed("unknown-size element outside a cluster"))?;
            let child_end = data.checked_add(size).ok_or(Error::Truncated)?;
            if child_end > self.src.len {
                break;
            }
            match h.id {
                ebml::INFO => {
                    self.src.skip_to(data)?;
                    let info = elements(&self.src.payload(size)?)?
                        .iter()
                        .map(|e| (e.id, e.payload.to_vec()))
                        .collect::<Vec<_>>();
                    for (id, payload) in info {
                        match id {
                            TIMECODE_SCALE => self.scale = uint(&payload).max(1),
                            DURATION => {
                                if let Some(d) =
                                    float(&payload).filter(|d| d.is_finite() && *d > 0.0)
                                {
                                    self.file.duration_ns = Some((d * self.scale as f64) as u64);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                ebml::TRACKS if self.file.tracks.is_empty() => {
                    self.src.skip_to(data)?;
                    self.file.tracks = parse_tracks(&self.src.payload(size)?)?;
                }
                _ => {}
            }
            self.src.skip_to(child_end)?;
        }
        Ok(())
    }
}

/// Reads the track table and the position, time and key flag of every packet. Laced blocks, content-encoded
/// tracks and files over the packet limit are refused so a copy never silently drops data.
pub fn scan<R: Read + Seek>(mut source: R, cancel: &AtomicBool) -> Result<MatroskaFile> {
    let len = source.seek(SeekFrom::End(0))?;
    source.seek(SeekFrom::Start(0))?;
    let mut src = Source {
        inner: BufReader::with_capacity(256 * 1024, source),
        pos: 0,
        len,
        elements_seen: 0,
    };
    let head = src.header()?;
    if head.id != ebml::EBML_HEADER {
        return Err(Error::UnknownContainer);
    }
    let head_size = head
        .size
        .ok_or(Error::Malformed("unknown-size EBML header"))?;
    let doc = src.payload(head_size)?;
    let container = if find(&elements(&doc)?, DOC_TYPE) == Some(b"webm") {
        Container::WebM
    } else {
        Container::Matroska
    };
    let seg = src.header()?;
    if seg.id != ebml::SEGMENT {
        return Err(Error::Malformed("no segment after EBML header"));
    }
    let seg_data = src.pos;
    let end = seg
        .size
        .map_or(len, |s| seg_data.saturating_add(s))
        .min(len);
    let mut scanner = Scanner {
        src,
        file: MatroskaFile {
            container,
            duration_ns: None,
            tracks: Vec::new(),
            packets: Vec::new(),
        },
        scale: DEFAULT_TIMECODE_SCALE,
        cancel,
        cluster_base: 0,
    };
    scanner.segment(end)?;
    if scanner.file.tracks.is_empty() {
        return Err(Error::Malformed("no track table"));
    }
    Ok(scanner.file)
}
