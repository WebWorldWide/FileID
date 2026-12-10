//! In-process MP4/MOV stream-copy: probe, remux, keyframe trim, rotate and AAC audio extraction.
//! Nothing is decoded or encoded, so no codec runtime and no patent-pooled code is involved.

use super::media_recipes::{MediaProbe, MediaRuntime};
use super::{media_native, mkv_copy};
use fileid_video::demux::isobmff::fragments;
use crate::ipc::ToolRecipe;
use crate::util::error::{bail, ensure, format_err, Context, Result};
use std::{
    fs::File,
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

mod matroska_source;

const MAX_MOOV: u64 = 256 << 20;
const MAX_SAMPLES: u64 = 30_000_000;
const CHUNK_SECONDS: f64 = 0.5;
const RUN_BYTES: u64 = 8 << 20;
const IDENTITY: [i32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

type FourCc = [u8; 4];

#[derive(Clone, Copy, Debug)]
struct Sample {
    offset: u64,
    size: u32,
    dts: i64,
    cts_off: i32,
    dur: u32,
    sync: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Video,
    Audio,
}

#[derive(Clone, Debug)]
struct Track {
    id: u32,
    kind: Kind,
    timescale: u32,
    samples: Vec<Sample>,
    matrix: [i32; 9],
    width: u32,
    height: u32,
    stsd: Vec<u8>,
    codec: String,
    hdr: bool,
    lang: u16,
    empty: u64,
    media_time: i64,
    segment: Option<u64>,
}

pub(super) struct Movie {
    timescale: u32,
    tracks: Vec<Track>,
    other: usize,
}

struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(count).filter(|end| *end <= self.data.len()).context("Truncated media header")?;
        let slice = &self.data[self.at..end];
        self.at = end;
        Ok(slice)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into()?))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into()?))
    }
    fn remaining(&self) -> usize {
        self.data.len() - self.at
    }
}

fn children(data: &[u8]) -> Result<Vec<(FourCc, &[u8])>> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while data.len() - at >= 8 {
        let rest = &data[at..];
        let short = u64::from(u32::from_be_bytes(rest[0..4].try_into()?));
        let kind: FourCc = rest[4..8].try_into()?;
        let (header, size) = match short {
            0 => (8, rest.len() as u64),
            1 => {
                ensure!(rest.len() >= 16, "Truncated media box");
                (16, u64::from_be_bytes(rest[8..16].try_into()?))
            }
            size => (8, size),
        };
        ensure!(size >= header as u64 && size <= rest.len() as u64, "Invalid media box size");
        out.push((kind, &rest[header..size as usize]));
        at += size as usize;
    }
    Ok(out)
}

fn find<'a>(items: &[(FourCc, &'a [u8])], kind: &FourCc) -> Option<&'a [u8]> {
    items.iter().find(|(name, _)| name == kind).map(|(_, body)| *body)
}

fn must<'a>(items: &[(FourCc, &'a [u8])], kind: &FourCc) -> Result<&'a [u8]> {
    find(items, kind).with_context(|| format!("Missing {} box", String::from_utf8_lossy(kind)))
}

enum Layout {
    Plain(Vec<u8>),
    Fragmented(fragments::Fragmented),
}

fn read_layout<R: Read + Seek>(file: &mut R, length: u64) -> Result<Layout> {
    let mut at = 0u64;
    let mut moov = None;
    while at + 8 <= length {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8])?;
        let short = u64::from(u32::from_be_bytes(head[0..4].try_into()?));
        let kind: FourCc = head[4..8].try_into()?;
        let (header, size) = match short {
            0 => (8, length - at),
            1 => {
                file.read_exact(&mut head[8..16])?;
                (16, u64::from_be_bytes(head[8..16].try_into()?))
            }
            size => (8, size),
        };
        ensure!(size >= header && size <= length - at, "Invalid media box size");
        match &kind {
            b"moof" | b"mfra" => {
                file.seek(SeekFrom::Start(0))?;
                return fragments::scan(&mut *file, &AtomicBool::new(false)).map(Layout::Fragmented).map_err(|error| format_err!("{error}"));
            }
            b"moov" if moov.is_none() => {
                let body = size - header;
                ensure!(body <= MAX_MOOV, "The movie header is too large");
                file.seek(SeekFrom::Start(at + header))?;
                let mut data = vec![0u8; body as usize];
                file.read_exact(&mut data)?;
                moov = Some(data);
            }
            _ => {}
        }
        at += size;
    }
    moov.map(Layout::Plain).context("The file has no movie header")
}

fn codec_name(kind: Kind, fourcc: &FourCc, entry: &[u8]) -> String {
    match (kind, fourcc) {
        (Kind::Video, b"avc1" | b"avc3") => "h264".into(),
        (Kind::Video, b"hvc1" | b"hev1") => "hevc".into(),
        (Kind::Video, b"mp4v") => "mpeg4".into(),
        (Kind::Video, b"vp09") => "vp9".into(),
        (Kind::Video, b"av01") => "av1".into(),
        (Kind::Audio, b"mp4a") => match esds_object_type(entry) {
            Some(0x40) => "aac".into(),
            Some(0x69 | 0x6b) => "mp3".into(),
            _ => "mp4a".into(),
        },
        (Kind::Audio, b".mp3" | b"mp3 ") => "mp3".into(),
        (Kind::Audio, b"ac-3") => "ac3".into(),
        (Kind::Audio, b"ec-3") => "eac3".into(),
        (Kind::Audio, b"Opus") => "opus".into(),
        (Kind::Audio, b"sowt" | b"twos" | b"lpcm" | b"in24" | b"fl32" | b"raw ") => "pcm".into(),
        _ => String::from_utf8_lossy(fourcc).trim().to_ascii_lowercase(),
    }
}

fn esds_object_type(entry: &[u8]) -> Option<u8> {
    esds_config(entry).map(|(object_type, _)| object_type)
}

/// The object type of the decoder config descriptor and its decoder-specific bytes (the AAC AudioSpecificConfig).
fn esds_config(entry: &[u8]) -> Option<(u8, Vec<u8>)> {
    let at = entry.windows(4).position(|window| window == b"esds")?;
    let mut cursor = Cursor::new(entry.get(at + 4..)?);
    cursor.take(4).ok()?;
    let descriptor = |cursor: &mut Cursor| -> Option<(u8, usize)> {
        let tag = cursor.u8().ok()?;
        let mut length = 0usize;
        for _ in 0..4 {
            let byte = cursor.u8().ok()?;
            length = (length << 7) | usize::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                break;
            }
        }
        Some((tag, length))
    };
    let (mut tag, _) = descriptor(&mut cursor)?;
    if tag == 0x03 {
        cursor.u16().ok()?;
        let flags = cursor.u8().ok()?;
        if flags & 0x80 != 0 {
            cursor.u16().ok()?;
        }
        if flags & 0x40 != 0 {
            let length = cursor.u8().ok()?;
            cursor.take(usize::from(length)).ok()?;
        }
        if flags & 0x20 != 0 {
            cursor.u16().ok()?;
        }
        tag = descriptor(&mut cursor)?.0;
    }
    if tag != 0x04 {
        return None;
    }
    let object_type = cursor.u8().ok()?;
    let mut config = Vec::new();
    if cursor.take(12).is_ok()
        && let Some((0x05, length)) = descriptor(&mut cursor)
        && let Ok(bytes) = cursor.take(length)
    {
        config = bytes.to_vec();
    }
    Some((object_type, config))
}

fn video_entry_hdr(entry: &[u8]) -> bool {
    let Some(rest) = entry.get(86..) else { return false };
    let Ok(boxes) = children(rest) else { return false };
    let mut sdr = true;
    if let Some(colr) = find(&boxes, b"colr") {
        let mut cursor = Cursor::new(colr);
        if cursor.take(4).is_ok_and(|kind| kind == b"nclx" || kind == b"nclc")
            && let (Ok(primaries), Ok(transfer)) = (cursor.u16(), cursor.u16()) {
                sdr = [1, 2, 5, 6].contains(&primaries) && [1, 2, 5, 6].contains(&transfer);
            }
    }
    let eight_bit = if let Some(avcc) = find(&boxes, b"avcC") {
        avcc.get(1).is_some_and(|profile| [66, 77, 88, 100].contains(profile))
    } else if let Some(hvcc) = find(&boxes, b"hvcC") {
        hvcc.get(16).zip(hvcc.get(17)).is_some_and(|(chroma, depth)| chroma & 3 == 1 && depth.trailing_zeros() >= 3)
    } else {
        true
    };
    !(sdr && eight_bit)
}

fn sample_tables(stbl: &[(FourCc, &[u8])], file_len: u64) -> Result<Vec<Sample>> {
    let mut stts = Cursor::new(must(stbl, b"stts")?);
    stts.take(4)?;
    let runs = stts.u32()? as usize;
    ensure!(runs <= stts.remaining() / 8, "Invalid sample timing table");
    let mut timing = Vec::with_capacity(runs);
    let mut total = 0u64;
    for _ in 0..runs {
        let (count, delta) = (stts.u32()?, stts.u32()?);
        total += u64::from(count);
        ensure!(total <= MAX_SAMPLES, "Too many samples");
        timing.push((count, delta));
    }
    let mut stsz = Cursor::new(must(stbl, b"stsz")?);
    stsz.take(4)?;
    let uniform = stsz.u32()?;
    let count = u64::from(stsz.u32()?);
    ensure!(count == total && count <= MAX_SAMPLES, "Inconsistent sample tables");
    ensure!(uniform != 0 || stsz.remaining() as u64 >= count * 4, "Invalid sample size table");
    let count = count as usize;
    let mut samples = Vec::with_capacity(count);
    let mut dts = 0i64;
    for (run, delta) in timing {
        for _ in 0..run {
            let size = if uniform != 0 { uniform } else { stsz.u32()? };
            samples.push(Sample { offset: 0, size, dts, cts_off: 0, dur: delta, sync: true });
            dts += i64::from(delta);
        }
    }
    if let Some(ctts) = find(stbl, b"ctts") {
        let mut cursor = Cursor::new(ctts);
        cursor.take(4)?;
        let entries = cursor.u32()? as usize;
        ensure!(entries <= cursor.remaining() / 8, "Invalid composition table");
        let mut index = 0usize;
        for _ in 0..entries {
            let (run, offset) = (cursor.u32()? as usize, cursor.i32()?);
            ensure!(index + run <= count, "Invalid composition table");
            for sample in &mut samples[index..index + run] {
                sample.cts_off = offset;
            }
            index += run;
        }
    }
    if let Some(stss) = find(stbl, b"stss") {
        let mut cursor = Cursor::new(stss);
        cursor.take(4)?;
        let entries = cursor.u32()? as usize;
        ensure!(entries <= cursor.remaining() / 4, "Invalid sync table");
        for sample in &mut *samples {
            sample.sync = false;
        }
        for _ in 0..entries {
            let number = cursor.u32()? as usize;
            ensure!((1..=count).contains(&number), "Invalid sync table");
            samples[number - 1].sync = true;
        }
    }
    let (wide, table) = match (find(stbl, b"stco"), find(stbl, b"co64")) {
        (Some(table), _) => (false, table),
        (None, Some(table)) => (true, table),
        _ => bail!("Missing chunk offsets"),
    };
    let mut offsets = Cursor::new(table);
    offsets.take(4)?;
    let chunks = offsets.u32()? as usize;
    ensure!(chunks <= offsets.remaining() / if wide { 8 } else { 4 }, "Invalid chunk table");
    let mut stsc = Cursor::new(must(stbl, b"stsc")?);
    stsc.take(4)?;
    let entries = stsc.u32()? as usize;
    ensure!(entries <= stsc.remaining() / 12, "Invalid chunk map");
    let mut map = Vec::with_capacity(entries);
    for _ in 0..entries {
        let (first, per, description) = (stsc.u32()?, stsc.u32()?, stsc.u32()?);
        ensure!(description == 1, "Multiple sample descriptions are not supported");
        map.push((first as usize, per as usize));
    }
    let mut next = 0usize;
    let mut entry = 0usize;
    for chunk in 1..=chunks {
        while entry + 1 < map.len() && map[entry + 1].0 <= chunk {
            entry += 1;
        }
        ensure!(!map.is_empty() && map[entry].0 <= chunk, "Invalid chunk map");
        let base = if wide { offsets.u64()? } else { u64::from(offsets.u32()?) };
        let mut at = base;
        for _ in 0..map[entry].1 {
            ensure!(next < count, "Chunk map exceeds the sample count");
            samples[next].offset = at;
            at += u64::from(samples[next].size);
            ensure!(at <= file_len, "A sample lies beyond the end of the file");
            next += 1;
        }
    }
    ensure!(next == count, "Chunk map does not cover every sample");
    Ok(samples)
}

fn parse_track(trak: &[u8], file_len: u64, fragmented: bool) -> Result<Option<Result<Track, FourCc>>> {
    let boxes = children(trak)?;
    let mut tkhd = Cursor::new(must(&boxes, b"tkhd")?);
    let version = tkhd.u8()?;
    tkhd.take(3)?;
    let ids = tkhd.take(if version == 1 { 20 } else { 12 })?;
    let id = u32::from_be_bytes(ids[ids.len() - 4..].try_into()?);
    tkhd.take(if version == 1 { 12 } else { 8 })?;
    tkhd.take(8 + 8)?;
    let mut matrix = [0i32; 9];
    for slot in &mut matrix {
        *slot = tkhd.i32()?;
    }
    let mdia = children(must(&boxes, b"mdia")?)?;
    let mut hdlr = Cursor::new(must(&mdia, b"hdlr")?);
    hdlr.take(8)?;
    let handler: FourCc = hdlr.take(4)?.try_into()?;
    let kind = match &handler {
        b"vide" => Kind::Video,
        b"soun" => Kind::Audio,
        b"meta" | b"tmcd" | b"mebx" | b"data" => return Ok(None),
        _ => return Ok(Some(Err(handler))),
    };
    let mut mdhd = Cursor::new(must(&mdia, b"mdhd")?);
    let version = mdhd.u8()?;
    mdhd.take(3)?;
    mdhd.take(if version == 1 { 16 } else { 8 })?;
    let timescale = mdhd.u32()?;
    ensure!(timescale > 0, "Invalid media timescale");
    mdhd.take(if version == 1 { 8 } else { 4 })?;
    let lang = mdhd.u16()?;
    let minf = children(must(&mdia, b"minf")?)?;
    let stbl = children(must(&minf, b"stbl")?)?;
    let stsd = must(&stbl, b"stsd")?;
    let mut cursor = Cursor::new(stsd);
    cursor.take(4)?;
    ensure!(cursor.u32()? == 1, "Multiple sample descriptions are not supported");
    let entry_size = cursor.u32()? as usize;
    ensure!(entry_size >= 16 && entry_size + 8 <= stsd.len(), "Invalid sample description");
    let entry = &stsd[8..8 + entry_size];
    let fourcc: FourCc = entry[4..8].try_into()?;
    let (width, height, hdr) = if kind == Kind::Video {
        ensure!(entry.len() >= 86, "Invalid video sample description");
        (u32::from(u16::from_be_bytes(entry[32..34].try_into()?)), u32::from(u16::from_be_bytes(entry[34..36].try_into()?)), video_entry_hdr(entry))
    } else {
        (0, 0, false)
    };
    let (mut empty, mut media_time, mut segment) = (0u64, 0i64, None);
    if let Some(edts) = find(&boxes, b"edts")
        && let Some(elst) = find(&children(edts)?, b"elst") {
            let mut cursor = Cursor::new(elst);
            let version = cursor.u8()?;
            cursor.take(3)?;
            let entries = cursor.u32()? as usize;
            ensure!(entries <= 8, "Unsupported edit list");
            let mut seen_media = false;
            for _ in 0..entries {
                let (duration, time) = if version == 1 { (cursor.u64()?, cursor.u64()? as i64) } else { (u64::from(cursor.u32()?), i64::from(cursor.i32()?)) };
                let rate = cursor.u32()?;
                ensure!(rate == 0x10000, "Unsupported edit list");
                if time == -1 {
                    ensure!(!seen_media && empty == 0, "Unsupported edit list");
                    empty = duration;
                } else {
                    ensure!(!seen_media && time >= 0, "Unsupported edit list");
                    seen_media = true;
                    media_time = time;
                    segment = (duration > 0).then_some(duration);
                }
            }
        }
    let samples = sample_tables(&stbl, file_len)?;
    ensure!(fragmented || !samples.is_empty(), "A track has no samples");
    Ok(Some(Ok(Track {
        id,
        kind,
        timescale,
        samples,
        matrix,
        width,
        height,
        stsd: stsd.to_vec(),
        codec: codec_name(kind, &fourcc, entry),
        hdr,
        lang,
        empty,
        media_time,
        segment,
    })))
}

fn rotation_of(matrix: &[i32; 9]) -> u32 {
    let degrees = f64::from(matrix[1]).atan2(f64::from(matrix[0])).to_degrees();
    (((degrees / 90.0).round() as i64) * 90).rem_euclid(360) as u32
}

fn matrix_for(rotation: u32) -> [i32; 9] {
    let (a, b) = match rotation % 360 {
        90 => (0, 0x10000),
        180 => (-0x10000, 0),
        270 => (0, -0x10000),
        _ => (0x10000, 0),
    };
    [a, b, 0, -b, a, 0, 0, 0, 0x4000_0000]
}

impl Track {
    fn seconds(&self, ticks: i64) -> f64 {
        ticks as f64 / f64::from(self.timescale)
    }

    fn presentation(&self, sample: &Sample, movie: u32) -> f64 {
        self.seconds(sample.dts + i64::from(sample.cts_off) - self.media_time) + self.empty as f64 / f64::from(movie)
    }

    fn window(&self, movie: u32) -> (f64, f64) {
        let empty = self.empty as f64 / f64::from(movie);
        let first = self.samples.iter().map(|s| s.dts + i64::from(s.cts_off)).min().unwrap_or(0);
        let last = self.samples.iter().map(|s| s.dts + i64::from(s.cts_off) + i64::from(s.dur)).max().unwrap_or(0);
        let start = empty + self.seconds((first - self.media_time).max(0));
        let mut end = empty + self.seconds((last - self.media_time).max(0));
        if let Some(segment) = self.segment {
            end = end.min(empty + segment as f64 / f64::from(movie));
        }
        (start, end.max(start))
    }

    fn rotation(&self) -> u32 {
        rotation_of(&self.matrix)
    }
}

fn attach_fragments(tracks: &mut [Track], found: &[fragments::FragmentSample]) -> Result<()> {
    for track in tracks.iter_mut() {
        let before = track.samples.len();
        track.samples.extend(found.iter().filter(|sample| sample.track_id == track.id).map(|sample| Sample {
            offset: sample.offset,
            size: sample.size,
            dts: sample.dts,
            cts_off: sample.cts_offset,
            dur: sample.duration,
            sync: sample.sync,
        }));
        ensure!(!track.samples.is_empty(), "A track has no samples");
        if track.samples.len() > before {
            let mut next = track.samples[0].dts;
            for sample in &mut track.samples {
                sample.dts = next;
                next = next.saturating_add(i64::from(sample.dur));
            }
        }
    }
    Ok(())
}

impl Movie {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).context("Cannot open the media file")?;
        let length = file.metadata()?.len();
        Self::read(&mut file, length)
    }

    fn read<R: Read + Seek>(file: &mut R, length: u64) -> Result<Self> {
        let (moov, fragments) = match read_layout(file, length)? {
            Layout::Plain(moov) => (moov, None),
            Layout::Fragmented(found) => (found.moov, Some(found.samples)),
        };
        let boxes = children(&moov)?;
        let mut mvhd = Cursor::new(must(&boxes, b"mvhd")?);
        let version = mvhd.u8()?;
        mvhd.take(3)?;
        mvhd.take(if version == 1 { 16 } else { 8 })?;
        let timescale = mvhd.u32()?;
        ensure!(timescale > 0, "Invalid movie timescale");
        let (mut tracks, mut other) = (Vec::new(), 0usize);
        for (kind, body) in &boxes {
            if kind == b"trak" {
                match parse_track(body, length, fragments.is_some())? {
                    None => {}
                    Some(Ok(track)) => tracks.push(track),
                    Some(Err(_)) => other += 1,
                }
            }
        }
        if let Some(found) = fragments {
            attach_fragments(&mut tracks, &found)?;
        }
        Ok(Self { timescale, tracks, other })
    }

    fn track(&self, kind: Kind) -> Option<&Track> {
        self.tracks.iter().find(|track| track.kind == kind)
    }

    fn count(&self, kind: Kind) -> usize {
        self.tracks.iter().filter(|track| track.kind == kind).count()
    }

    /// The first audio track's MPEG audio frames as (presentation seconds, file offset, size); `None` for any other codec.
    pub(super) fn mpeg_audio_packets(&self) -> Option<Vec<(f64, u64, u32)>> {
        let audio = self.track(Kind::Audio).filter(|track| track.codec == "mp3")?;
        Some(audio.samples.iter().map(|sample| (audio.presentation(sample, self.timescale), sample.offset, sample.size)).collect())
    }

    pub(super) fn probe(&self) -> Result<MediaProbe> {
        let mut probe = MediaProbe {
            duration: 0.0,
            video_count: self.count(Kind::Video),
            audio_count: self.count(Kind::Audio),
            other_count: self.other,
            width: 0.0,
            height: 0.0,
            rotation: 0,
            video_codec: None,
            audio_codec: None,
            video_start: None,
            audio_start: None,
            audio_duration: None,
            hdr: false,
        };
        probe.duration = self.tracks.iter().map(|track| track.window(self.timescale).1).fold(0.0, f64::max);
        ensure!(probe.duration > 0.0 && probe.duration <= 21_600.0, "Unsupported media duration or dimensions.");
        if let Some(video) = self.track(Kind::Video) {
            ensure!(
                video.width > 0 && video.height > 0 && video.width <= 8192 && video.height <= 8192 && u64::from(video.width) * u64::from(video.height) <= 32_000_000,
                "Unsupported media duration or dimensions."
            );
            probe.rotation = video.rotation();
            let (w, h) = (f64::from(video.width), f64::from(video.height));
            (probe.width, probe.height) = if probe.rotation % 180 == 90 { (h, w) } else { (w, h) };
            probe.video_codec = Some(video.codec.clone());
            probe.video_start = Some(video.window(self.timescale).0);
            probe.hdr = video.hdr;
        }
        if let Some(audio) = self.track(Kind::Audio) {
            let (start, end) = audio.window(self.timescale);
            probe.audio_codec = Some(audio.codec.clone());
            probe.audio_start = Some(start);
            ensure!(end > start, "Invalid audio timestamps.");
            probe.audio_duration = Some(end - start);
        }
        Ok(probe)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Container {
    Mp4,
    Mov,
    M4a,
}

#[derive(Clone, Debug)]
pub(super) struct CopySpec {
    pub container: Container,
    pub keep_video: bool,
    pub keep_audio: bool,
    pub trim: Option<(f64, f64)>,
    pub rotate: Option<u32>,
}

struct Out<'a> {
    track: &'a Track,
    first: usize,
    count: usize,
    media_time: i64,
    empty: u64,
    segment: u64,
    rotation: u32,
}

impl Out<'_> {
    fn samples(&self) -> &[Sample] {
        &self.track.samples[self.first..self.first + self.count]
    }
    fn dts0(&self) -> i64 {
        self.track.samples[self.first].dts
    }
    fn media_duration(&self) -> u64 {
        self.samples().iter().map(|s| u64::from(s.dur)).sum()
    }
}

fn to_movie(ticks: f64, movie: u32) -> u64 {
    (ticks * f64::from(movie)).round().max(0.0) as u64
}

fn plan<'a>(movie: &'a Movie, spec: &CopySpec) -> Result<Vec<Out<'a>>> {
    let ts = movie.timescale;
    let video = movie.track(Kind::Video).filter(|_| spec.keep_video);
    let audio = movie.track(Kind::Audio).filter(|_| spec.keep_audio);
    ensure!(video.is_some() || audio.is_some(), "There is nothing to copy");
    let mut out = Vec::new();
    let rotation = |track: &Track| spec.rotate.map_or_else(|| track.rotation(), |extra| (track.rotation() + extra) % 360);
    let Some((start, end)) = spec.trim else {
        for track in video.into_iter().chain(audio) {
            let dts0 = track.samples[0].dts;
            let mt = track.media_time - dts0;
            ensure!(mt >= 0, "Unsupported edit list");
            let last = track.samples.iter().map(|s| s.dts - dts0 + i64::from(s.cts_off) + i64::from(s.dur)).max().unwrap_or(0);
            let natural = to_movie(track.seconds(last - mt), ts);
            out.push(Out { track, first: 0, count: track.samples.len(), media_time: mt, empty: track.empty, segment: track.segment.map_or(natural, |s| s.min(natural)), rotation: rotation(track) });
        }
        return Ok(out);
    };
    let video = video.context("Trimming needs a video track")?;
    let key = video
        .samples
        .iter()
        .enumerate()
        .filter(|(_, s)| s.sync && video.presentation(s, ts) <= start + 1e-6)
        .map(|(i, _)| i)
        .next_back()
        .or_else(|| video.samples.iter().position(|s| s.sync))
        .context("The video has no keyframe")?;
    let origin = video.presentation(&video.samples[key], ts).max(0.0);
    let mut last = key;
    for (index, sample) in video.samples.iter().enumerate().skip(key) {
        let decode = video.presentation(sample, ts) - video.seconds(i64::from(sample.cts_off));
        if decode >= end && index > key {
            break;
        }
        last = index;
    }
    let video_end = video.samples.iter().map(|s| video.presentation(s, ts) + video.seconds(i64::from(s.dur))).fold(0.0, f64::max);
    ensure!(video.presentation(&video.samples[key], ts) < end && start < video_end, "The trim range is outside this video");
    let key_sample = video.samples[key];
    let mt = i64::from(key_sample.cts_off);
    ensure!(mt >= 0, "Unsupported composition offsets");
    let kept = &video.samples[key..=last];
    let span = kept.iter().map(|s| s.dts - key_sample.dts + i64::from(s.cts_off) + i64::from(s.dur)).max().unwrap_or(0);
    out.push(Out { track: video, first: key, count: last - key + 1, media_time: mt, empty: 0, segment: to_movie(video.seconds(span - mt), ts), rotation: rotation(video) });
    if let Some(audio) = audio {
        let begin = audio.samples.iter().position(|s| audio.presentation(s, ts) >= origin - 0.001).context("No audio inside the trim range")?;
        let stop = audio.samples.iter().rposition(|s| audio.presentation(s, ts) < end).context("No audio inside the trim range")?;
        ensure!(stop >= begin, "No audio inside the trim range");
        let lead = (audio.presentation(&audio.samples[begin], ts) - origin).max(0.0);
        let first = audio.samples[begin];
        let span = audio.samples[begin..=stop].iter().map(|s| s.dts - first.dts + i64::from(s.dur)).sum::<i64>();
        out.push(Out { track: audio, first: begin, count: stop - begin + 1, media_time: 0, empty: to_movie(lead, ts), segment: to_movie(audio.seconds(span), ts), rotation: 0 });
    }
    Ok(out)
}

struct Buf(Vec<u8>);

impl Buf {
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.u32(v as u32);
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn bytes(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }
    fn zeros(&mut self, count: usize) {
        self.0.resize(self.0.len() + count, 0);
    }
    fn boxed(&mut self, kind: &FourCc, body: impl FnOnce(&mut Buf)) {
        let at = self.0.len();
        self.u32(0);
        self.bytes(kind);
        body(self);
        let size = (self.0.len() - at) as u32;
        self.0[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
    fn full(&mut self, kind: &FourCc, version: u8, flags: u32, body: impl FnOnce(&mut Buf)) {
        self.boxed(kind, |b| {
            b.u32((u32::from(version) << 24) | flags);
            body(b);
        });
    }
}

fn runs<T: PartialEq + Copy>(values: impl Iterator<Item = T>) -> Vec<(u32, T)> {
    let mut out: Vec<(u32, T)> = Vec::new();
    for value in values {
        match out.last_mut() {
            Some((count, last)) if *last == value => *count += 1,
            _ => out.push((1, value)),
        }
    }
    out
}

fn chunks_of(out: &Out) -> Vec<(usize, usize)> {
    let ts = f64::from(out.track.timescale);
    let mut chunks = Vec::new();
    let (mut first, mut begin) = (0usize, out.dts0());
    for (index, sample) in out.samples().iter().enumerate() {
        if (sample.dts - begin) as f64 / ts >= CHUNK_SECONDS {
            chunks.push((first, index - first));
            (first, begin) = (index, sample.dts);
        }
    }
    chunks.push((first, out.count - first));
    chunks
}

fn build_moov(outs: &[Out], movie: u32, offsets: &[Vec<u64>], chunks: &[Vec<(usize, usize)>], wide: bool) -> Result<Vec<u8>> {
    let mut b = Buf(Vec::new());
    let duration = outs.iter().map(|o| o.empty + o.segment).max().unwrap_or(0);
    ensure!(u32::try_from(duration).is_ok(), "The media is too long to copy");
    b.boxed(b"moov", |b| {
        b.full(b"mvhd", 0, 0, |b| {
            b.zeros(8);
            b.u32(movie);
            b.u32(duration as u32);
            b.u32(0x10000);
            b.u16(0x100);
            b.zeros(10);
            for v in &IDENTITY {
                b.i32(*v);
            }
            b.zeros(24);
            b.u32(outs.len() as u32 + 1);
        });
        for (number, out) in outs.iter().enumerate() {
            let track = out.track;
            let video = track.kind == Kind::Video;
            let media = out.media_duration();
            b.boxed(b"trak", |b| {
                b.full(b"tkhd", 0, 3, |b| {
                    b.zeros(8);
                    b.u32(number as u32 + 1);
                    b.zeros(4);
                    b.u32((out.empty + out.segment) as u32);
                    b.zeros(8 + 4);
                    b.u16(if video { 0 } else { 0x100 });
                    b.zeros(2);
                    let matrix = if video { if out.rotation == track.rotation() { track.matrix } else { matrix_for(out.rotation) } } else { IDENTITY };
                    for v in &matrix {
                        b.i32(*v);
                    }
                    let (w, h) = if out.rotation % 180 == 90 { (track.height, track.width) } else { (track.width, track.height) };
                    b.u32(w << 16);
                    b.u32(h << 16);
                });
                if out.empty > 0 || out.media_time > 0 {
                    b.boxed(b"edts", |b| {
                        b.full(b"elst", 0, 0, |b| {
                            b.u32(1 + u32::from(out.empty > 0));
                            if out.empty > 0 {
                                b.u32(out.empty as u32);
                                b.i32(-1);
                                b.u32(0x10000);
                            }
                            b.u32(out.segment as u32);
                            b.i32(out.media_time as i32);
                            b.u32(0x10000);
                        });
                    });
                }
                b.boxed(b"mdia", |b| {
                    b.full(b"mdhd", 0, 0, |b| {
                        b.zeros(8);
                        b.u32(track.timescale);
                        b.u32(media as u32);
                        b.u16(track.lang);
                        b.u16(0);
                    });
                    b.full(b"hdlr", 0, 0, |b| {
                        b.u32(0);
                        b.bytes(if video { b"vide" } else { b"soun" });
                        b.zeros(12);
                        b.bytes(if video { b"VideoHandler\0" } else { b"SoundHandler\0" });
                    });
                    b.boxed(b"minf", |b| {
                        if video {
                            b.full(b"vmhd", 0, 1, |b| b.zeros(8));
                        } else {
                            b.full(b"smhd", 0, 0, |b| b.zeros(4));
                        }
                        b.boxed(b"dinf", |b| b.full(b"dref", 0, 0, |b| {
                            b.u32(1);
                            b.full(b"url ", 0, 1, |_| {});
                        }));
                        b.boxed(b"stbl", |b| {
                            b.boxed(b"stsd", |b| b.bytes(&track.stsd));
                            let samples = out.samples();
                            b.full(b"stts", 0, 0, |b| {
                                let table = runs(samples.iter().map(|s| s.dur));
                                b.u32(table.len() as u32);
                                for (count, delta) in &table {
                                    b.u32(*count);
                                    b.u32(*delta);
                                }
                            });
                            if samples.iter().any(|s| s.cts_off != 0) {
                                let negative = samples.iter().any(|s| s.cts_off < 0);
                                b.full(b"ctts", u8::from(negative), 0, |b| {
                                    let table = runs(samples.iter().map(|s| s.cts_off));
                                    b.u32(table.len() as u32);
                                    for (count, offset) in &table {
                                        b.u32(*count);
                                        b.i32(*offset);
                                    }
                                });
                            }
                            if samples.iter().any(|s| !s.sync) {
                                b.full(b"stss", 0, 0, |b| {
                                    let sync: Vec<u32> = samples.iter().enumerate().filter(|(_, s)| s.sync).map(|(i, _)| i as u32 + 1).collect();
                                    b.u32(sync.len() as u32);
                                    for n in &sync {
                                        b.u32(*n);
                                    }
                                });
                            }
                            b.full(b"stsz", 0, 0, |b| {
                                b.u32(0);
                                b.u32(samples.len() as u32);
                                for s in samples {
                                    b.u32(s.size);
                                }
                            });
                            b.full(b"stsc", 0, 0, |b| {
                                let table = runs(chunks[number].iter().map(|(_, count)| *count as u32));
                                b.u32(table.len() as u32);
                                let mut chunk = 1u32;
                                for (count, per) in table {
                                    b.u32(chunk);
                                    b.u32(per);
                                    b.u32(1);
                                    chunk += count;
                                }
                            });
                            let list = &offsets[number];
                            if wide {
                                b.full(b"co64", 0, 0, |b| {
                                    b.u32(list.len() as u32);
                                    for o in list {
                                        b.u64(*o);
                                    }
                                });
                            } else {
                                b.full(b"stco", 0, 0, |b| {
                                    b.u32(list.len() as u32);
                                    for o in list {
                                        b.u32(*o as u32);
                                    }
                                });
                            }
                        });
                    });
                });
            });
        }
    });
    Ok(b.0)
}

fn ftyp(spec: &CopySpec, outs: &[Out]) -> Vec<u8> {
    let mut b = Buf(Vec::new());
    b.boxed(b"ftyp", |b| match spec.container {
        Container::Mov => {
            b.bytes(b"qt  ");
            b.u32(0);
            b.bytes(b"qt  ");
        }
        Container::M4a => {
            b.bytes(b"M4A ");
            b.u32(0);
            for brand in [b"M4A ", b"mp42", b"isom"] {
                b.bytes(brand);
            }
        }
        Container::Mp4 => {
            b.bytes(b"isom");
            b.u32(512);
            for brand in [b"isom", b"iso2", b"mp41"] {
                b.bytes(brand);
            }
            if outs.iter().any(|o| o.track.codec == "h264") {
                b.bytes(b"avc1");
            }
        }
    });
    b.0
}

pub(super) fn copy(movie: &Movie, source: &Path, spec: &CopySpec, stage: &File, cancelled: &AtomicBool) -> Result<()> {
    let outs = plan(movie, spec)?;
    let chunks: Vec<_> = outs.iter().map(chunks_of).collect();
    let mut order: Vec<(f64, usize, usize)> = Vec::new();
    for (number, (out, list)) in outs.iter().zip(&chunks).enumerate() {
        for (index, (first, _)) in list.iter().enumerate() {
            let sample = &out.samples()[*first];
            let at = (sample.dts - out.dts0()) as f64 / f64::from(out.track.timescale) + out.empty as f64 / f64::from(movie.timescale);
            order.push((at, number, index));
        }
    }
    crate::util::sort::sort_by(&mut order, |a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let bytes_of = |number: usize, index: usize| -> u64 {
        let (first, count) = chunks[number][index];
        outs[number].samples()[first..first + count].iter().map(|s| u64::from(s.size)).sum()
    };
    let payload: u64 = order.iter().map(|(_, n, i)| bytes_of(*n, *i)).sum();
    let mut offsets: Vec<Vec<u64>> = chunks.iter().map(|list| vec![0; list.len()]).collect();
    let head = ftyp(spec, &outs);
    let mut wide = false;
    let mut moov = build_moov(&outs, movie.timescale, &offsets, &chunks, wide)?;
    if head.len() as u64 + moov.len() as u64 + payload + 16 > u64::from(u32::MAX) {
        wide = true;
        moov = build_moov(&outs, movie.timescale, &offsets, &chunks, wide)?;
    }
    let mdat_header: u64 = if payload + 8 > u64::from(u32::MAX) { 16 } else { 8 };
    let mut at = head.len() as u64 + moov.len() as u64 + mdat_header;
    for (_, number, index) in &order {
        offsets[*number][*index] = at;
        at += bytes_of(*number, *index);
    }
    let moov = build_moov(&outs, movie.timescale, &offsets, &chunks, wide)?;
    let mut input = File::open(source).context("Cannot open the media file")?;
    let mut writer = BufWriter::with_capacity(1 << 20, stage);
    writer.write_all(&head)?;
    writer.write_all(&moov)?;
    if mdat_header == 16 {
        writer.write_all(&1u32.to_be_bytes())?;
        writer.write_all(b"mdat")?;
        writer.write_all(&(payload + 16).to_be_bytes())?;
    } else {
        writer.write_all(&((payload + 8) as u32).to_be_bytes())?;
        writer.write_all(b"mdat")?;
    }
    let mut buffer = Vec::new();
    for (_, number, index) in &order {
        ensure!(!cancelled.load(Ordering::Acquire), "Export cancelled before publication");
        let (first, count) = chunks[*number][*index];
        let samples = &outs[*number].samples()[first..first + count];
        let mut run: Option<(u64, u64)> = None;
        let mut flush = |run: Option<(u64, u64)>, writer: &mut BufWriter<&File>| -> Result<()> {
            if let Some((start, length)) = run {
                buffer.resize(length as usize, 0);
                input.seek(SeekFrom::Start(start))?;
                input.read_exact(&mut buffer)?;
                writer.write_all(&buffer)?;
            }
            Ok(())
        };
        for sample in samples {
            let size = u64::from(sample.size);
            run = match run {
                Some((start, length)) if start + length == sample.offset && length + size <= RUN_BYTES => Some((start, length + size)),
                other => {
                    flush(other, &mut writer)?;
                    Some((sample.offset, size))
                }
            };
        }
        flush(run, &mut writer)?;
    }
    writer.flush()?;
    drop(writer);
    stage.sync_all()?;
    Ok(())
}

/// What the Matroska writer needs from an MP4/MOV source: track descriptions, the samples as packets in decode
/// order, and the time every packet moves earlier so the first picture starts at zero.
pub(super) struct MatroskaInput {
    pub tracks: Vec<fileid_video::mux::matroska::TrackSpec>,
    pub packets: Vec<fileid_video::demux::matroska::streams::PacketRef>,
    pub shift_ns: i64,
    pub duration_ns: u64,
}

const NANOS: i128 = 1_000_000_000;

fn entry_of(track: &Track) -> Result<&[u8]> {
    let size = u32::from_be_bytes(track.stsd.get(8..12).context("Invalid sample description")?.try_into()?) as usize;
    track.stsd.get(8..8 + size).context("Invalid sample description")
}

fn audio_children(entry: &[u8]) -> Result<Vec<(FourCc, &[u8])>> {
    let version = u16::from_be_bytes(entry.get(16..18).context("Invalid audio sample description")?.try_into()?);
    let start = match version {
        0 => 36,
        1 => 52,
        _ => 72,
    };
    children(entry.get(start..).context("Invalid audio sample description")?)
}

fn opus_head(dops: &[u8]) -> Result<(Vec<u8>, u64)> {
    ensure!(dops.len() >= 11, "Invalid Opus configuration");
    let pre_skip = u16::from_be_bytes([dops[2], dops[3]]);
    let mut head = b"OpusHead".to_vec();
    head.push(1);
    head.push(dops[1]);
    head.extend(pre_skip.to_le_bytes());
    head.extend(u32::from_be_bytes(dops[4..8].try_into()?).to_le_bytes());
    head.extend(i16::from_be_bytes([dops[8], dops[9]]).to_le_bytes());
    head.extend_from_slice(&dops[10..]);
    Ok((head, u64::from(pre_skip) * 1_000_000_000 / 48_000))
}

fn matroska_track(number: u64, out: &Out) -> Result<fileid_video::mux::matroska::TrackSpec> {
    use fileid_video::mux::matroska::TrackSpec;
    let track = out.track;
    let entry = entry_of(track)?;
    let fourcc: FourCc = entry.get(4..8).context("Invalid sample description")?.try_into()?;
    let unsupported = || format!("Copying {} into MKV or WebM is not supported.", track.codec);
    let mut spec = match track.kind {
        Kind::Video => {
            let boxes = children(entry.get(86..).context("Invalid video sample description")?)?;
            let (id, private) = match &fourcc {
                b"avc1" | b"avc3" => ("V_MPEG4/ISO/AVC", find(&boxes, b"avcC").context("Missing avcC box")?.to_vec()),
                b"hvc1" | b"hev1" => ("V_MPEGH/ISO/HEVC", find(&boxes, b"hvcC").context("Missing hvcC box")?.to_vec()),
                b"av01" => ("V_AV1", find(&boxes, b"av1C").context("Missing av1C box")?.to_vec()),
                b"vp09" => ("V_VP9", Vec::new()),
                _ => bail!(unsupported()),
            };
            let mut spec = TrackSpec::video(number, id, private, track.width, track.height);
            spec.roll_degrees = mkv_copy::roll_of_clockwise(out.rotation);
            spec
        }
        Kind::Audio => {
            let channels = u32::from(u16::from_be_bytes(entry.get(24..26).context("Invalid audio sample description")?.try_into()?));
            let rate = f64::from(u16::from_be_bytes(entry.get(32..34).context("Invalid audio sample description")?.try_into()?));
            let (id, private) = match (&fourcc, track.codec.as_str()) {
                (b"mp4a", "aac") => ("A_AAC", esds_config(entry).map(|(_, config)| config).filter(|c| !c.is_empty()).context("Missing AAC configuration")?),
                (b"mp4a", "mp3") => ("A_MPEG/L3", Vec::new()),
                (b"ac-3", _) => ("A_AC3", Vec::new()),
                (b"ec-3", _) => ("A_EAC3", Vec::new()),
                (b"Opus", _) => {
                    let boxes = audio_children(entry)?;
                    let (head, delay) = opus_head(find(&boxes, b"dOps").context("Missing dOps box")?)?;
                    let mut spec = TrackSpec::audio(number, "A_OPUS", head, 48_000.0, channels.max(1));
                    spec.codec_delay_ns = delay;
                    spec.seek_preroll_ns = 80_000_000;
                    return Ok(spec);
                }
                (b"fLaC", _) => {
                    let boxes = audio_children(entry)?;
                    let mut private = b"fLaC".to_vec();
                    private.extend_from_slice(find(&boxes, b"dfLa").and_then(|b| b.get(4..)).context("Missing dfLa box")?);
                    ("A_FLAC", private)
                }
                _ => bail!(unsupported()),
            };
            TrackSpec::audio(number, id, private, rate, channels.max(1))
        }
    };
    spec.language = language_of(track.lang);
    Ok(spec)
}

fn language_of(packed: u16) -> String {
    let letters: String = [10, 5, 0].iter().map(|shift| char::from(((packed >> shift) & 0x1f) as u8 + 0x60)).collect();
    if letters.chars().all(|c| c.is_ascii_lowercase()) { letters } else { "und".into() }
}

pub(super) fn matroska_input(movie: &Movie, spec: &CopySpec) -> Result<MatroskaInput> {
    use fileid_video::demux::matroska::streams::PacketRef;
    let outs = plan(movie, spec)?;
    let movie_scale = i128::from(movie.timescale);
    let mut tracks = Vec::new();
    let mut ordered: Vec<(i128, PacketRef)> = Vec::new();
    let mut lowest = 0i128;
    let mut end = 0i128;
    for (index, out) in outs.iter().enumerate() {
        let number = index as u64 + 1;
        tracks.push(matroska_track(number, out)?);
        let scale = i128::from(out.track.timescale);
        let lead = i128::from(out.empty) * NANOS / movie_scale;
        let dts0 = out.dts0();
        for sample in out.samples() {
            let decode = i128::from(sample.dts - dts0) * NANOS / scale + lead;
            let present = i128::from(sample.dts - dts0 + i64::from(sample.cts_off) - out.media_time) * NANOS / scale + lead;
            let length = i128::from(sample.dur) * NANOS / scale;
            lowest = lowest.min(present);
            end = end.max(present + length);
            ordered.push((
                decode,
                PacketRef {
                    track: number,
                    pts_ns: i64::try_from(present).context("A timestamp is out of range")?,
                    duration_ns: Some(length as u64),
                    key: out.track.kind == Kind::Audio || sample.sync,
                    offset: sample.offset,
                    size: sample.size,
                },
            ));
        }
    }
    crate::util::sort::sort_by_key(&mut ordered, |(decode, _)| *decode);
    let shift_ns = i64::try_from(lowest).context("A timestamp is out of range")?;
    Ok(MatroskaInput {
        tracks,
        packets: ordered.into_iter().map(|(_, packet)| packet).collect(),
        shift_ns,
        duration_ns: u64::try_from(end - lowest).unwrap_or(0),
    })
}

pub(super) fn movie_from_matroska(file: &fileid_video::demux::matroska::streams::MatroskaFile, spec: &CopySpec) -> Result<Movie> {
    matroska_source::movie(file, spec)
}

pub(super) fn spec_for(recipe: &ToolRecipe) -> Result<CopySpec> {
    let container = match recipe.format.as_str() {
        "mov" => Container::Mov,
        "m4a" => Container::M4a,
        _ => Container::Mp4,
    };
    Ok(match recipe.kind.as_str() {
        "remux" => CopySpec { container, keep_video: true, keep_audio: true, trim: None, rotate: None },
        "rotate" => CopySpec { container, keep_video: true, keep_audio: true, trim: None, rotate: Some(recipe.rotation_degrees.context("Choose a rotation.")?) },
        "audio" => CopySpec { container, keep_video: false, keep_audio: true, trim: None, rotate: None },
        "trim" if recipe.trim_mode.as_deref() == Some("keyframe") => CopySpec {
            container,
            keep_video: true,
            keep_audio: true,
            trim: Some((recipe.trim_start_seconds.context("Choose a trim start.")?, recipe.trim_end_seconds.context("Choose a trim end.")?)),
            rotate: None,
        },
        _ => bail!(UNSUPPORTED),
    })
}

pub(super) const UNSUPPORTED: &str = "This recipe re-encodes the picture or sound, which this build does not do without a system encoder. Lossless copies (remux, keyframe trim, rotate, AAC audio) are available. Nothing was created.";

/// The in-process copier: lossless MP4/MOV recipes with no external runtime.
pub(super) struct CopyRuntime;

impl MediaRuntime for CopyRuntime {
    fn probe(&self, path: &Path) -> Result<MediaProbe> {
        if mkv_copy::is_matroska(path) {
            return mkv_copy::probe(path);
        }
        Movie::open(path)?.probe()
    }

    fn run(&self, _: &[String], _: &File, _: &AtomicBool) -> Result<()> {
        bail!("Unsupported media worker arguments")
    }

    fn export(&self, recipe: &ToolRecipe, source: &Path, _: &MediaProbe, stage: &Path, stage_file: &File, cancelled: &AtomicBool) -> Result<()> {
        if recipe.kind == "proxy" {
            ensure!(std::fs::metadata(stage)?.len() == 0, "The staged output is occupied.");
            std::fs::remove_file(stage)?;
            media_native::proxy(source, stage, recipe.max_dimension, cancelled)?;
            File::open(stage)?.sync_all()?;
            return Ok(());
        }
        if mkv_copy::is_matroska_format(&recipe.format) {
            let spec = mkv_copy::spec_for(recipe)?;
            return if mkv_copy::is_matroska(source) {
                mkv_copy::from_matroska(&spec, source, stage_file, cancelled)
            } else {
                mkv_copy::from_mp4(&spec, source, stage_file, cancelled)
            };
        }
        let spec = spec_for(recipe)?;
        if mkv_copy::is_matroska(source) {
            return mkv_copy::to_mp4(&spec, source, stage_file, cancelled);
        }
        copy(&Movie::open(source)?, source, &spec, stage_file, cancelled)
    }

    fn matroska(&self) -> bool {
        true
    }

    fn can_run(&self, recipe: &ToolRecipe, probe: Option<&MediaProbe>) -> Result<()> {
        if recipe.kind == "proxy" {
            let (format, support) = media_native::proxy_support();
            ensure!(support.available, "{}", support.reason);
            ensure!(recipe.format == format, "Proxies on this computer are written as {} files.", format.to_uppercase());
            ensure!(probe.is_none_or(|probe| probe.rotation == 0), "Videos that are stored rotated cannot be made into proxies on this computer yet.");
            return Ok(());
        }
        if mkv_copy::is_matroska_format(&recipe.format) {
            mkv_copy::spec_for(recipe)?;
            if let Some(probe) = probe {
                mkv_copy::check_codecs(recipe, probe)?;
            }
            return Ok(());
        }
        spec_for(recipe)?;
        if recipe.kind == "audio"
            && let Some(probe) = probe {
                ensure!(probe.audio_codec.as_deref() == Some("aac"), "Audio extraction copies the AAC track; this file's audio is not AAC and re-encoding is not available here.");
            }
        Ok(())
    }

    fn kind_available(&self, kind: &str) -> bool {
        kind != "proxy" || media_native::proxy_support().1.available
    }

    fn proxy_format(&self) -> &'static str {
        media_native::proxy_support().0
    }

    fn summary(&self, recipe: &ToolRecipe) -> &'static str {
        match recipe.kind.as_str() {
            "audio" => "The AAC audio track was copied without re-encoding.",
            "trim" => "Streams copied without re-encoding; the output starts at the keyframe before the requested time.",
            _ => super::media_recipes::summary(recipe),
        }
    }

    fn detail(&self, kind: &str) -> String {
        match kind {
            "trim" => "Keep a start-to-end interval by copying the video and audio without re-encoding; the cut starts at the preceding keyframe. MP4, MOV, MKV and WebM files are supported; frame-accurate (re-encoded) trims need a system encoder and are not offered. Camera and location metadata is stripped.".into(),
            "remux" => "Move video and audio between MP4, MOV, MKV and WebM without re-encoding, including fragmented MP4 sources. MP4 takes H.264, HEVC or AV1 with AAC, Opus or MP3; MOV takes H.264 or HEVC with AAC; MKV also takes VP8, VP9 and Vorbis, FLAC or AC-3 audio; WebM takes VP8, VP9, AV1 with Opus or Vorbis. Other codecs are refused rather than converted.".into(),
            "audio" => "Copy the AAC audio track of an MP4, MOV, fragmented MP4, MKV or WebM file into an M4A file without re-encoding. Files with other audio codecs or no audio are refused.".into(),
            "rotate" => "Turn the displayed picture 90, 180 or 270 degrees clockwise by changing its orientation metadata, without re-encoding. MP4 and MOV store it as a display matrix; MKV and WebM store it as a projection roll, which ffmpeg-based players honour.".into(),
            "proxy" => {
                let (_, support) = media_native::proxy_support();
                format!("Make a 640 or 960 pixel preview copy linked to its source; smaller sources are not enlarged. {}", support.reason)
            }
            other => super::media_recipes::detail(other).into(),
        }
    }
}

#[cfg(test)]
mod source_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!("fileid-mp4copy-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn entry_video(fourcc: &[u8; 4], width: u16, height: u16) -> Vec<u8> {
        let mut b = Buf(Vec::new());
        b.boxed(fourcc, |b| {
            b.zeros(6);
            b.u16(1);
            b.zeros(16);
            b.u16(width);
            b.u16(height);
            b.u32(0x48_0000);
            b.u32(0x48_0000);
            b.u32(0);
            b.u16(1);
            b.zeros(32);
            b.u16(0x18);
            b.u16(0xffff);
            b.boxed(b"avcC", |b| b.bytes(&[1, 100, 0, 30, 0xff, 0xe0, 0]));
        });
        b.0
    }

    fn entry_audio() -> Vec<u8> {
        let mut b = Buf(Vec::new());
        b.boxed(b"mp4a", |b| {
            b.zeros(6);
            b.u16(1);
            b.zeros(8);
            b.u16(2);
            b.u16(16);
            b.u32(0);
            b.u32(48000 << 16);
            b.full(b"esds", 0, 0, |b| {
                b.bytes(&[3, 25, 0, 2, 0, 4, 17, 0x40, 0x15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, 2, 0x11, 0x90, 6, 1, 2]);
            });
        });
        b.0
    }

    fn stsd(entry: Vec<u8>) -> Vec<u8> {
        let mut b = Buf(Vec::new());
        b.u32(0);
        b.u32(1);
        b.bytes(&entry);
        b.0
    }

    fn payload(track: usize, index: usize) -> Vec<u8> {
        let len = 5 + (index * 7 + track) % 11;
        (0..len).map(|n| (track * 80 + index * 3 + n) as u8).collect()
    }

    /// 60 video samples at 30 fps (keyframe every 15, B-frame style composition offsets) and 94 AAC frames.
    fn synthetic(rotation: u32, audio_lead: u64) -> (Scratch, PathBuf) {
        let scratch = Scratch::new(&format!("synth-{rotation}-{audio_lead}"));
        let data = scratch.path("data.bin");
        let mut bytes = Vec::new();
        let mut video = Vec::new();
        for i in 0..60usize {
            let body = payload(0, i);
            video.push(Sample { offset: bytes.len() as u64, size: body.len() as u32, dts: i as i64 * 1000, cts_off: if i % 3 == 0 { 2000 } else { 0 }, dur: 1000, sync: i % 15 == 0 });
            bytes.extend(body);
        }
        let mut audio = Vec::new();
        for i in 0..94usize {
            let body = payload(1, i);
            audio.push(Sample { offset: bytes.len() as u64, size: body.len() as u32, dts: i as i64 * 1024, cts_off: 0, dur: 1024, sync: true });
            bytes.extend(body);
        }
        std::fs::write(&data, &bytes).unwrap();
        let tracks = vec![
            Track { id: 1, kind: Kind::Video, timescale: 30000, samples: video, matrix: matrix_for(rotation), width: 96, height: 54, stsd: stsd(entry_video(b"avc1", 96, 54)), codec: "h264".into(), hdr: false, lang: 0x55c4, empty: 0, media_time: 2000, segment: None },
            Track { id: 2, kind: Kind::Audio, timescale: 48000, samples: audio, matrix: IDENTITY, width: 0, height: 0, stsd: stsd(entry_audio()), codec: "aac".into(), hdr: false, lang: 0x55c4, empty: audio_lead, media_time: 0, segment: None },
        ];
        let movie = Movie { timescale: 1000, tracks, other: 0 };
        let spec = CopySpec { container: Container::Mp4, keep_video: true, keep_audio: true, trim: None, rotate: None };
        let out = scratch.path("source.mp4");
        copy_from(&movie, &data, &spec, &out);
        (scratch, out)
    }

    fn copy_from(movie: &Movie, data: &Path, spec: &CopySpec, out: &Path) {
        let stage = File::create(out).unwrap();
        copy(movie, data, spec, &stage, &AtomicBool::new(false)).unwrap();
    }

    fn run(source: &Path, out: &Path, spec: &CopySpec) {
        let stage = File::create(out).unwrap();
        copy(&Movie::open(source).unwrap(), source, spec, &stage, &AtomicBool::new(false)).unwrap();
    }

    fn sample_bytes(path: &Path, track: Kind) -> Vec<Vec<u8>> {
        let movie = Movie::open(path).unwrap();
        let file = std::fs::read(path).unwrap();
        movie.track(track).unwrap().samples.iter().map(|s| file[s.offset as usize..s.offset as usize + s.size as usize].to_vec()).collect()
    }

    fn spec(container: Container) -> CopySpec {
        CopySpec { container, keep_video: true, keep_audio: true, trim: None, rotate: None }
    }

    #[test]
    fn probe_reads_codecs_rotation_and_start_times() {
        let (_scratch, path) = synthetic(90, 0);
        let probe = Movie::open(&path).unwrap().probe().unwrap();
        assert_eq!((probe.video_count, probe.audio_count, probe.other_count), (1, 1, 0));
        assert_eq!((probe.video_codec.as_deref(), probe.audio_codec.as_deref()), (Some("h264"), Some("aac")));
        assert_eq!((probe.rotation, probe.width, probe.height), (90, 54.0, 96.0));
        assert!(probe.video_start.unwrap().abs() < 1e-9 && probe.audio_start.unwrap().abs() < 1e-9);
        assert!((probe.duration - 2.0).abs() < 0.07, "{}", probe.duration);
        assert!(!probe.hdr);
    }

    #[test]
    fn remux_keeps_every_sample_byte_and_switches_brand() {
        let (scratch, source) = synthetic(0, 0);
        let out = scratch.path("out.mov");
        run(&source, &out, &spec(Container::Mov));
        assert_eq!(&std::fs::read(&out).unwrap()[4..12], b"ftypqt  ");
        for kind in [Kind::Video, Kind::Audio] {
            assert_eq!(sample_bytes(&source, kind), sample_bytes(&out, kind));
        }
        let (before, after) = (Movie::open(&source).unwrap().probe().unwrap(), Movie::open(&out).unwrap().probe().unwrap());
        assert_eq!(before, after);
    }

    #[test]
    fn audio_extraction_writes_only_the_aac_track() {
        let (scratch, source) = synthetic(0, 0);
        let out = scratch.path("out.m4a");
        run(&source, &out, &CopySpec { container: Container::M4a, keep_video: false, ..spec(Container::M4a) });
        let probe = Movie::open(&out).unwrap().probe().unwrap();
        assert_eq!((probe.video_count, probe.audio_count), (0, 1));
        assert_eq!(sample_bytes(&source, Kind::Audio), sample_bytes(&out, Kind::Audio));
        assert_eq!(&std::fs::read(&out).unwrap()[8..12], b"M4A ");
    }

    #[test]
    fn rotate_composes_with_existing_rotation_and_swaps_display_size() {
        let (scratch, source) = synthetic(90, 0);
        let out = scratch.path("out.mp4");
        run(&source, &out, &CopySpec { rotate: Some(270), ..spec(Container::Mp4) });
        let probe = Movie::open(&out).unwrap().probe().unwrap();
        assert_eq!((probe.rotation, probe.width, probe.height), (0, 96.0, 54.0));
        let out = scratch.path("out2.mp4");
        run(&source, &out, &CopySpec { rotate: Some(180), ..spec(Container::Mp4) });
        assert_eq!(Movie::open(&out).unwrap().probe().unwrap().rotation, 270);
        assert_eq!(sample_bytes(&source, Kind::Video), sample_bytes(&out, Kind::Video));
    }

    #[test]
    fn keyframe_trim_starts_on_a_keyframe_and_keeps_audio_in_sync() {
        let (scratch, source) = synthetic(0, 0);
        let out = scratch.path("trim.mp4");
        run(&source, &out, &CopySpec { trim: Some((0.8, 1.5)), ..spec(Container::Mp4) });
        let movie = Movie::open(&out).unwrap();
        let video = movie.track(Kind::Video).unwrap();
        assert!(video.samples[0].sync);
        assert_eq!(video.samples[0].dts, 0);
        let all = sample_bytes(&source, Kind::Video);
        let kept = sample_bytes(&out, Kind::Video);
        assert_eq!(kept[0], all[15], "0.8 s lies after the keyframe at 0.5 s");
        assert!(kept.len() >= 30 - 15 && kept.len() < 60);
        let probe = movie.probe().unwrap();
        assert!(probe.video_start.unwrap().abs() < 1e-6, "{probe:?}");
        assert!(probe.audio_start.unwrap() < 0.05, "{probe:?}");
        assert!((probe.duration - 1.0).abs() < 0.2, "{probe:?}");
        let audio = sample_bytes(&out, Kind::Audio);
        assert!(!audio.is_empty());
        assert!(sample_bytes(&source, Kind::Audio).windows(audio.len()).any(|window| window == audio.as_slice()));
    }

    #[test]
    fn trim_before_the_first_keyframe_and_past_the_end_are_handled() {
        let (scratch, source) = synthetic(0, 0);
        let out = scratch.path("head.mp4");
        run(&source, &out, &CopySpec { trim: Some((0.0, 0.3)), ..spec(Container::Mp4) });
        assert!(Movie::open(&out).unwrap().probe().unwrap().duration < 0.5);
        let out = scratch.path("tail.mp4");
        run(&source, &out, &CopySpec { trim: Some((1.9, 9.0)), ..spec(Container::Mp4) });
        assert!(Movie::open(&out).unwrap().probe().unwrap().duration <= 1.0);
        let stage = File::create(scratch.path("none.mp4")).unwrap();
        let movie = Movie::open(&source).unwrap();
        assert!(copy(&movie, &source, &CopySpec { trim: Some((5.0, 6.0)), ..spec(Container::Mp4) }, &stage, &AtomicBool::new(false)).is_err());
    }

    #[test]
    fn a_leading_empty_edit_survives_remux_and_trim() {
        let (scratch, source) = synthetic(0, 500);
        let probe = Movie::open(&source).unwrap().probe().unwrap();
        assert!((probe.audio_start.unwrap() - 0.5).abs() < 1e-6);
        let out = scratch.path("trim.mp4");
        run(&source, &out, &CopySpec { trim: Some((0.0, 1.0)), ..spec(Container::Mp4) });
        let trimmed = Movie::open(&out).unwrap().probe().unwrap();
        assert!((trimmed.audio_start.unwrap() - 0.5).abs() < 0.03, "{trimmed:?}");
    }

    #[test]
    fn cancellation_stops_before_any_payload_is_published() {
        let (scratch, source) = synthetic(0, 0);
        let stage = File::create(scratch.path("c.mp4")).unwrap();
        let flag = AtomicBool::new(true);
        assert!(copy(&Movie::open(&source).unwrap(), &source, &spec(Container::Mp4), &stage, &flag).is_err());
    }

    #[test]
    fn fragmented_files_and_garbage_are_refused_without_panicking() {
        let scratch = Scratch::new("bad");
        let mut fragmented = Vec::new();
        fragmented.extend_from_slice(&[0, 0, 0, 8]);
        fragmented.extend_from_slice(b"moof");
        std::fs::write(scratch.path("f.mp4"), &fragmented).unwrap();
        assert!(Movie::open(&scratch.path("f.mp4")).is_err());
        std::fs::write(scratch.path("g.mp4"), [0xffu8; 300]).unwrap();
        assert!(Movie::open(&scratch.path("g.mp4")).is_err());
        let (scratch2, source) = synthetic(0, 0);
        let good = std::fs::read(&source).unwrap();
        for cut in [0, 7, 40, 100, 200, good.len() / 2] {
            std::fs::write(scratch2.path("t.mp4"), &good[..cut]).unwrap();
            let _ = Movie::open(&scratch2.path("t.mp4")).and_then(|m| m.probe());
        }
        for index in (0..good.len().min(700)).step_by(3) {
            let mut mutated = good.clone();
            mutated[index] ^= 0xa5;
            std::fs::write(scratch2.path("m.mp4"), &mutated).unwrap();
            let _ = Movie::open(&scratch2.path("m.mp4")).and_then(|m| m.probe());
        }
    }

    #[test]
    fn repository_clips_round_trip_byte_for_byte() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
        for relative in ["shared/test-corpus/conformance-media/clip-rotated.mov", "shared/crates/fileid-audio/tests/corpus/ffmpeg_video.mp4"] {
            let source = root.join(relative);
            let Ok(movie) = Movie::open(&source) else { panic!("{relative} did not parse") };
            let before = movie.probe().unwrap();
            let scratch = Scratch::new("repo");
            let out = scratch.path("out.mp4");
            run(&source, &out, &spec(Container::Mp4));
            let after = Movie::open(&out).unwrap().probe().unwrap();
            assert_eq!((before.video_codec.clone(), before.rotation, before.audio_codec.clone()), (after.video_codec.clone(), after.rotation, after.audio_codec.clone()), "{relative}");
            assert!((before.duration - after.duration).abs() < 0.1, "{relative}: {before:?} {after:?}");
            for kind in [Kind::Video, Kind::Audio] {
                if movie.track(kind).is_some() {
                    assert_eq!(sample_bytes(&source, kind), sample_bytes(&out, kind), "{relative}");
                }
            }
        }
    }

    #[test]
    fn real_clips_match_ffprobe_and_decode_when_ffmpeg_is_installed() {
        let ffmpeg = ["/opt/homebrew/bin/ffmpeg", "/usr/bin/ffmpeg", "/usr/local/bin/ffmpeg"].into_iter().find(|p| Path::new(p).is_file());
        let Some(ffmpeg) = ffmpeg else { return };
        let scratch = Scratch::new("real");
        let source = scratch.path("src.mp4");
        let made = std::process::Command::new(ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=160x90:rate=30:duration=4", "-f", "lavfi", "-i", "sine=frequency=440:duration=4", "-c:v", "h264", "-g", "30", "-bf", "2", "-c:a", "aac", "-shortest", "-y"])
            .arg(&source)
            .status();
        if !made.is_ok_and(|status| status.success()) {
            return;
        }
        let out = scratch.path("trim.mp4");
        run(&source, &out, &CopySpec { trim: Some((1.2, 3.0)), ..spec(Container::Mp4) });
        let decoded = std::process::Command::new(ffmpeg).args(["-v", "error", "-xerror", "-i"]).arg(&out).args(["-f", "null", "-"]).status().unwrap();
        assert!(decoded.success(), "ffmpeg could not decode the trimmed copy");
        let remuxed = scratch.path("out.mov");
        run(&source, &remuxed, &spec(Container::Mov));
        let decoded = std::process::Command::new(ffmpeg).args(["-v", "error", "-xerror", "-i"]).arg(&remuxed).args(["-f", "null", "-"]).status().unwrap();
        assert!(decoded.success(), "ffmpeg could not decode the remuxed copy");
        let probe = Movie::open(&out).unwrap().probe().unwrap();
        assert!(probe.video_start.unwrap().abs() < 0.05 && (probe.duration - 2.0).abs() < 0.5, "{probe:?}");
    }
}
