//! Matroska / WebM writer: EBML header, seek head, info, tracks, clusters and cues.
//!
//! Packets arrive in decode order, interleaved by the caller. Clusters are buffered and written whole, so every
//! element except the segment size, the duration and the cue position is written once with its final size.

use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::demux::matroska::streams::PacketRef;

use crate::{Error, Result};

const EBML_HEADER: u32 = 0x1A45_DFA3;
const EBML_VERSION: u32 = 0x4286;
const EBML_READ_VERSION: u32 = 0x42F7;
const EBML_MAX_ID_LENGTH: u32 = 0x42F2;
const EBML_MAX_SIZE_LENGTH: u32 = 0x42F3;
const DOC_TYPE: u32 = 0x4282;
const DOC_TYPE_VERSION: u32 = 0x4287;
const DOC_TYPE_READ_VERSION: u32 = 0x4285;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_POSITION: u32 = 0x53AC;
const INFO: u32 = 0x1549_A966;
const TIMECODE_SCALE: u32 = 0x2A_D7B1;
const DURATION: u32 = 0x4489;
const MUXING_APP: u32 = 0x4D80;
const WRITING_APP: u32 = 0x5741;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_NUMBER: u32 = 0xD7;
const TRACK_UID: u32 = 0x73C5;
const TRACK_TYPE: u32 = 0x83;
const FLAG_LACING: u32 = 0x9C;
const LANGUAGE: u32 = 0x22_B59C;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63A2;
const DEFAULT_DURATION: u32 = 0x23_E383;
const CODEC_DELAY: u32 = 0x56AA;
const SEEK_PRE_ROLL: u32 = 0x56BB;
const VIDEO: u32 = 0xE0;
const PIXEL_WIDTH: u32 = 0xB0;
const PIXEL_HEIGHT: u32 = 0xBA;
const PROJECTION: u32 = 0x7670;
const PROJECTION_POSE_ROLL: u32 = 0x7675;
const AUDIO: u32 = 0xE1;
const SAMPLING_FREQUENCY: u32 = 0xB5;
const CHANNELS: u32 = 0x9F;
const BIT_DEPTH: u32 = 0x6264;
const CLUSTER: u32 = 0x1F43_B675;
const TIMECODE: u32 = 0xE7;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const BLOCK_DURATION: u32 = 0x9B;
const REFERENCE_BLOCK: u32 = 0xFB;
const CUES: u32 = 0x1C53_BB6B;
const CUE_POINT: u32 = 0xBB;
const CUE_TIME: u32 = 0xB3;
const CUE_TRACK_POSITIONS: u32 = 0xB7;
const CUE_TRACK: u32 = 0xF7;
const CUE_CLUSTER_POSITION: u32 = 0xF1;

const TICK_NS: i64 = 1_000_000;
const MAX_PACKET_BYTES: usize = 256 << 20;
const MAX_CLUSTER_BYTES: usize = 4 << 20;
const MIN_CLUSTER_SPAN_TICKS: i64 = 1_000;
const MAX_CLUSTER_SPAN_TICKS: i64 = 30_000;
const MAX_TRACKS: usize = 32;
const SEEK_HEAD_ENTRIES: usize = 3;
const WEBM_CODECS: [&str; 5] = ["V_VP8", "V_VP9", "V_AV1", "A_VORBIS", "A_OPUS"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocType {
    Matroska,
    WebM,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
    Subtitle,
}

#[derive(Clone, Debug)]
pub struct TrackSpec {
    pub number: u64,
    pub kind: Kind,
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
    /// Picture roll in degrees, written as a rectangular projection pose; positive turns the displayed picture
    /// counter-clockwise (ffmpeg's convention). Video only.
    pub roll_degrees: f64,
}

impl TrackSpec {
    pub fn video(number: u64, codec_id: &str, private: Vec<u8>, width: u32, height: u32) -> Self {
        Self {
            number,
            kind: Kind::Video,
            codec_id: codec_id.to_owned(),
            codec_private: private,
            width,
            height,
            sample_rate: 0.0,
            channels: 0,
            bit_depth: 0,
            default_duration_ns: 0,
            codec_delay_ns: 0,
            seek_preroll_ns: 0,
            language: "und".to_owned(),
            roll_degrees: 0.0,
        }
    }

    pub fn audio(number: u64, codec_id: &str, private: Vec<u8>, rate: f64, channels: u32) -> Self {
        Self {
            kind: Kind::Audio,
            sample_rate: rate,
            channels,
            ..Self::video(number, codec_id, private, 0, 0)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Packet<'a> {
    pub track: u64,
    pub pts_ns: i64,
    pub duration_ns: Option<u64>,
    pub key: bool,
    pub data: &'a [u8],
}

struct Pending {
    track: u64,
    ticks: i64,
    key: bool,
    duration_ticks: Option<u64>,
    data: Vec<u8>,
}

struct Cue {
    ticks: i64,
    track: u64,
    cluster_at: u64,
}

pub struct MatroskaWriter<W: Write + Seek> {
    out: W,
    pos: u64,
    segment_data: u64,
    segment_size_at: u64,
    cues_seek_at: u64,
    duration_at: u64,
    tracks: Vec<TrackSpec>,
    pending: Vec<Pending>,
    pending_bytes: usize,
    cues: Vec<Cue>,
    cue_track: u64,
    max_end_ticks: i64,
    last_ticks: Vec<(u64, i64)>,
}

fn id_bytes(id: u32) -> Vec<u8> {
    let bytes = id.to_be_bytes();
    let skip = bytes.iter().take_while(|b| **b == 0).count();
    bytes[skip..].to_vec()
}

fn size_bytes(size: u64) -> Vec<u8> {
    let mut len = 1;
    while len < 8 && size >= (1u64 << (7 * len)) - 1 {
        len += 1;
    }
    let marked = size | (1u64 << (7 * len));
    marked.to_be_bytes()[8 - len..].to_vec()
}

fn wide_size_bytes(size: u64) -> [u8; 8] {
    (size | (1u64 << 56)).to_be_bytes()
}

fn element(id: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = id_bytes(id);
    out.extend(size_bytes(payload.len() as u64));
    out.extend_from_slice(payload);
    out
}

fn uint_payload(value: u64) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let skip = bytes.iter().take_while(|b| **b == 0).count().min(7);
    bytes[skip..].to_vec()
}

fn uint_element(id: u32, value: u64) -> Vec<u8> {
    element(id, &uint_payload(value))
}

fn string_element(id: u32, value: &str) -> Vec<u8> {
    element(id, value.as_bytes())
}

fn float_element(id: u32, value: f64) -> Vec<u8> {
    element(id, &value.to_be_bytes())
}

fn ns_to_ticks(ns: i64) -> i64 {
    ns.div_euclid(TICK_NS)
}

fn track_entry(track: &TrackSpec) -> Vec<u8> {
    let mut body = uint_element(TRACK_NUMBER, track.number);
    body.extend(uint_element(TRACK_UID, track.number));
    body.extend(uint_element(
        TRACK_TYPE,
        match track.kind {
            Kind::Video => 1,
            Kind::Audio => 2,
            Kind::Subtitle => 17,
        },
    ));
    body.extend(uint_element(FLAG_LACING, 0));
    body.extend(string_element(LANGUAGE, &track.language));
    body.extend(string_element(CODEC_ID, &track.codec_id));
    if !track.codec_private.is_empty() {
        body.extend(element(CODEC_PRIVATE, &track.codec_private));
    }
    if track.default_duration_ns > 0 {
        body.extend(uint_element(DEFAULT_DURATION, track.default_duration_ns));
    }
    if track.codec_delay_ns > 0 {
        body.extend(uint_element(CODEC_DELAY, track.codec_delay_ns));
    }
    if track.seek_preroll_ns > 0 {
        body.extend(uint_element(SEEK_PRE_ROLL, track.seek_preroll_ns));
    }
    match track.kind {
        Kind::Video => {
            let mut video = uint_element(PIXEL_WIDTH, u64::from(track.width));
            video.extend(uint_element(PIXEL_HEIGHT, u64::from(track.height)));
            if track.roll_degrees != 0.0 {
                video.extend(element(
                    PROJECTION,
                    &float_element(PROJECTION_POSE_ROLL, track.roll_degrees),
                ));
            }
            body.extend(element(VIDEO, &video));
        }
        Kind::Audio => {
            let mut audio = float_element(SAMPLING_FREQUENCY, track.sample_rate);
            audio.extend(uint_element(CHANNELS, u64::from(track.channels.max(1))));
            if track.bit_depth > 0 {
                audio.extend(uint_element(BIT_DEPTH, u64::from(track.bit_depth)));
            }
            body.extend(element(AUDIO, &audio));
        }
        Kind::Subtitle => {}
    }
    element(TRACK_ENTRY, &body)
}

fn validate(doc: DocType, tracks: &[TrackSpec]) -> Result<()> {
    if tracks.is_empty() || tracks.len() > MAX_TRACKS {
        return Err(Error::Refused("track count"));
    }
    for (i, track) in tracks.iter().enumerate() {
        if track.number == 0 || tracks[..i].iter().any(|t| t.number == track.number) {
            return Err(Error::Refused("track numbers must be unique and nonzero"));
        }
        if track.codec_id.is_empty() || track.codec_private.len() > (1 << 20) {
            return Err(Error::Refused("codec id or private data"));
        }
        if track.kind == Kind::Video && (track.width == 0 || track.height == 0) {
            return Err(Error::Refused("video dimensions"));
        }
        if !track.roll_degrees.is_finite() || track.roll_degrees.abs() > 360.0 {
            return Err(Error::Refused("picture roll"));
        }
        if track.kind == Kind::Audio && !(track.sample_rate.is_finite() && track.sample_rate > 0.0)
        {
            return Err(Error::Refused("audio sample rate"));
        }
        if doc == DocType::WebM && !WEBM_CODECS.contains(&track.codec_id.as_str()) {
            return Err(Error::Refused(
                "WebM carries only VP8, VP9, AV1, Vorbis and Opus",
            ));
        }
    }
    Ok(())
}

impl<W: Write + Seek> MatroskaWriter<W> {
    pub fn new(mut out: W, doc: DocType, tracks: Vec<TrackSpec>, app: &str) -> Result<Self> {
        validate(doc, &tracks)?;
        let doc_name = if doc == DocType::WebM {
            "webm"
        } else {
            "matroska"
        };
        let mut header = uint_element(EBML_VERSION, 1);
        header.extend(uint_element(EBML_READ_VERSION, 1));
        header.extend(uint_element(EBML_MAX_ID_LENGTH, 4));
        header.extend(uint_element(EBML_MAX_SIZE_LENGTH, 8));
        header.extend(string_element(DOC_TYPE, doc_name));
        header.extend(uint_element(DOC_TYPE_VERSION, 4));
        header.extend(uint_element(DOC_TYPE_READ_VERSION, 2));
        let mut buf = element(EBML_HEADER, &header);

        buf.extend(id_bytes(SEGMENT));
        let segment_size_at = buf.len() as u64;
        buf.extend([0u8; 8]);
        let segment_data = buf.len() as u64;

        let mut info = uint_element(TIMECODE_SCALE, TICK_NS as u64);
        info.extend(string_element(MUXING_APP, app));
        info.extend(string_element(WRITING_APP, app));
        info.extend(float_element(DURATION, 0.0));
        let info = element(INFO, &info);
        let mut tracks_body = Vec::new();
        for track in &tracks {
            tracks_body.extend(track_entry(track));
        }
        let tracks_element = element(TRACKS, &tracks_body);

        let entry_len = seek_entry(INFO, 0).len();
        let seek_head_len =
            element(SEEK_HEAD, &vec![0u8; entry_len * SEEK_HEAD_ENTRIES]).len() as u64;
        let mut seek_body = seek_entry(INFO, seek_head_len);
        seek_body.extend(seek_entry(TRACKS, seek_head_len + info.len() as u64));
        seek_body.extend(seek_entry(CUES, 0));
        let seek_head = element(SEEK_HEAD, &seek_body);
        let cues_seek_at = segment_data + seek_head.len() as u64 - 8;
        let duration_at = segment_data + seek_head.len() as u64 + info.len() as u64 - 8;
        buf.extend(&seek_head);
        buf.extend(&info);
        buf.extend(&tracks_element);
        out.write_all(&buf)?;
        let cue_track = tracks
            .iter()
            .find(|t| t.kind == Kind::Video)
            .unwrap_or(&tracks[0])
            .number;
        let last_ticks = tracks.iter().map(|t| (t.number, i64::MIN)).collect();
        Ok(Self {
            out,
            pos: buf.len() as u64,
            segment_data,
            segment_size_at,
            cues_seek_at,
            duration_at,
            tracks,
            pending: Vec::new(),
            pending_bytes: 0,
            cues: Vec::new(),
            cue_track,
            max_end_ticks: 0,
            last_ticks,
        })
    }

    pub fn write_packet(&mut self, packet: Packet<'_>) -> Result<()> {
        let kind = self
            .tracks
            .iter()
            .find(|t| t.number == packet.track)
            .map(|t| t.kind)
            .ok_or(Error::Refused("packet for an unknown track"))?;
        if packet.data.len() > MAX_PACKET_BYTES {
            return Err(Error::Refused("packet too large"));
        }
        let ticks = ns_to_ticks(packet.pts_ns);
        if ticks < 0 {
            return Err(Error::Refused("negative timestamp"));
        }
        let duration_ticks = packet.duration_ns.map(|d| d.div_ceil(TICK_NS as u64));
        self.max_end_ticks = self
            .max_end_ticks
            .max(ticks.saturating_add(duration_ticks.unwrap_or(0) as i64));
        let first = self.pending.iter().map(|p| p.ticks).min();
        let last = self.pending.iter().map(|p| p.ticks).max();
        if let (Some(first), Some(last)) = (first, last) {
            let starts_gop =
                kind == Kind::Video && packet.key && ticks - first >= MIN_CLUSTER_SPAN_TICKS;
            let audio_only = self.tracks.iter().all(|t| t.kind != Kind::Video);
            let rolled = audio_only && ticks - first >= 5 * MIN_CLUSTER_SPAN_TICKS;
            let span = (ticks - first).max(last - ticks) >= MAX_CLUSTER_SPAN_TICKS;
            let full = self.pending_bytes + packet.data.len() > MAX_CLUSTER_BYTES;
            if starts_gop || rolled || span || full {
                self.flush_cluster()?;
            }
        }
        self.pending_bytes += packet.data.len();
        self.pending.push(Pending {
            track: packet.track,
            ticks,
            key: packet.key,
            duration_ticks: (kind == Kind::Subtitle).then_some(duration_ticks).flatten(),
            data: packet.data.to_vec(),
        });
        if let Some(slot) = self.last_ticks.iter_mut().find(|(n, _)| *n == packet.track) {
            slot.1 = ticks;
        }
        Ok(())
    }

    fn flush_cluster(&mut self) -> Result<()> {
        let Some(base) = self.pending.iter().map(|p| p.ticks).min() else {
            return Ok(());
        };
        let mut body = uint_element(TIMECODE, base as u64);
        let mut cue: Option<(i64, u64)> = None;
        for block in &self.pending {
            let rel = block.ticks - base;
            let rel = i16::try_from(rel).map_err(|_| Error::Refused("cluster timestamp span"))?;
            let mut payload = size_bytes(block.track);
            payload.extend(rel.to_be_bytes());
            let simple = block.duration_ticks.is_none();
            payload.push(if simple && block.key { 0x80 } else { 0 });
            payload.extend_from_slice(&block.data);
            if simple {
                body.extend(element(SIMPLE_BLOCK, &payload));
            } else {
                let mut group = element(BLOCK, &payload);
                if let Some(d) = block.duration_ticks {
                    group.extend(uint_element(BLOCK_DURATION, d));
                }
                if !block.key {
                    group.extend(element(REFERENCE_BLOCK, &[0]));
                }
                body.extend(element(BLOCK_GROUP, &group));
            }
            if cue.is_none() && block.track == self.cue_track && block.key {
                cue = Some((block.ticks, block.track));
            }
        }
        let cluster_at = self.pos - self.segment_data;
        if let Some((ticks, track)) = cue {
            self.cues.push(Cue {
                ticks,
                track,
                cluster_at,
            });
        }
        let mut out = id_bytes(CLUSTER);
        out.extend(size_bytes(body.len() as u64));
        out.extend(body);
        self.out.write_all(&out)?;
        self.pos += out.len() as u64;
        self.pending.clear();
        self.pending_bytes = 0;
        Ok(())
    }

    /// Flushes the last cluster, writes the cues and patches the segment size, duration and cue position.
    pub fn finish(mut self, duration_ns: Option<u64>) -> Result<W> {
        self.flush_cluster()?;
        let cues_at = self.pos - self.segment_data;
        if !self.cues.is_empty() {
            let mut body = Vec::new();
            for cue in &self.cues {
                let mut positions = uint_element(CUE_TRACK, cue.track);
                positions.extend(uint_element(CUE_CLUSTER_POSITION, cue.cluster_at));
                let mut point = uint_element(CUE_TIME, cue.ticks as u64);
                point.extend(element(CUE_TRACK_POSITIONS, &positions));
                body.extend(element(CUE_POINT, &point));
            }
            let cues = element(CUES, &body);
            self.out.write_all(&cues)?;
            self.pos += cues.len() as u64;
        }
        let duration_ticks = duration_ns
            .map(|d| (d / TICK_NS as u64) as f64)
            .unwrap_or(self.max_end_ticks as f64);
        self.out.seek(SeekFrom::Start(self.segment_size_at))?;
        self.out
            .write_all(&wide_size_bytes(self.pos - self.segment_data))?;
        self.out.seek(SeekFrom::Start(self.duration_at))?;
        self.out.write_all(&duration_ticks.to_be_bytes())?;
        if !self.cues.is_empty() {
            self.out.seek(SeekFrom::Start(self.cues_seek_at))?;
            self.out.write_all(&cues_at.to_be_bytes())?;
        }
        self.out.seek(SeekFrom::Start(self.pos))?;
        self.out.flush()?;
        Ok(self.out)
    }
}

fn seek_entry(id: u32, position: u64) -> Vec<u8> {
    let mut body = element(SEEK_ID, &id_bytes(id));
    let mut pos = id_bytes(SEEK_POSITION);
    pos.extend(size_bytes(8));
    pos.extend(position.to_be_bytes());
    body.extend(pos);
    element(SEEK, &body)
}

/// Copies `packets` (decode order) from `source` into `writer`, moving every timestamp earlier by `shift_ns`.
pub fn copy_packets<R: Read + Seek, W: Write + Seek>(
    mut writer: MatroskaWriter<W>,
    packets: &[PacketRef],
    source: R,
    shift_ns: i64,
    duration_ns: Option<u64>,
    cancel: &AtomicBool,
) -> Result<W> {
    let mut input = BufReader::with_capacity(1 << 20, source);
    let mut at = 0u64;
    let mut buffer = Vec::new();
    for packet in packets {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::DeadlineExceeded);
        }
        let delta = packet.offset as i128 - at as i128;
        input.seek_relative(i64::try_from(delta).map_err(|_| Error::Refused("source offset"))?)?;
        buffer.resize(packet.size as usize, 0);
        input.read_exact(&mut buffer)?;
        at = packet.offset + u64::from(packet.size);
        writer.write_packet(Packet {
            track: packet.track,
            pts_ns: packet.pts_ns.saturating_sub(shift_ns),
            duration_ns: packet.duration_ns,
            key: packet.key,
            data: &buffer,
        })?;
    }
    writer.finish(duration_ns)
}
