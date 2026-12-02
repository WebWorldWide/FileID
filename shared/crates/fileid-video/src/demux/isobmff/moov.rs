//! Movie header parsing: picks the first video track and its sample table.

use super::boxes::{BoxRef, FourCc, Walker, find};
use super::tables::{self, SampleTable, StblBoxes};
use crate::bytes::Cursor;
use crate::limits::check_dimensions;
use crate::{Codec, Error, Result, VideoTrack};

pub struct Edit {
    pub segment_duration: u64,
    pub media_time: i64,
}

pub struct TrackDefaults {
    pub duration: u32,
    pub size: u32,
    pub flags: u32,
}

pub struct VideoTrackInfo {
    pub track_id: u32,
    pub timescale: u32,
    pub movie_timescale: u32,
    pub media_duration: u64,
    pub fragment_duration: u64,
    pub edits: Vec<Edit>,
    pub table: SampleTable,
    pub defaults: TrackDefaults,
    pub video: VideoTrack,
}

pub fn codec_for(fourcc: FourCc) -> Codec {
    match &fourcc {
        b"avc1" | b"avc3" => Codec::H264,
        b"hvc1" | b"hev1" => Codec::Hevc,
        b"vp08" => Codec::Vp8,
        b"vp09" => Codec::Vp9,
        b"av01" => Codec::Av1,
        b"jpeg" | b"mjpa" | b"mjpb" => Codec::Mjpeg,
        b"mp4v" => Codec::Mpeg4,
        _ => Codec::Other(fourcc),
    }
}

fn movie_timescale(moov: &[BoxRef<'_>]) -> Result<u32> {
    let Some(mvhd) = find(moov, b"mvhd") else {
        return Ok(1000);
    };
    let mut c = Cursor::new(mvhd);
    let version = c.u8()?;
    c.skip(if version == 1 { 19 } else { 11 })?;
    Ok(c.u32()?.max(1))
}

fn media_header(mdia: &[BoxRef<'_>]) -> Result<(u32, u64)> {
    let mdhd = find(mdia, b"mdhd").ok_or(Error::Malformed("track without mdhd"))?;
    let mut c = Cursor::new(mdhd);
    let version = c.u8()?;
    c.skip(3)?;
    if version == 1 {
        c.skip(16)?;
        let timescale = c.u32()?;
        Ok((timescale, c.u64()?))
    } else {
        c.skip(8)?;
        let timescale = c.u32()?;
        Ok((timescale, u64::from(c.u32()?)))
    }
}

fn is_video_handler(mdia: &[BoxRef<'_>]) -> bool {
    find(mdia, b"hdlr").is_some_and(|h| h.get(8..12) == Some(b"vide"))
}

fn tkhd_id(trak: &[BoxRef<'_>]) -> Result<u32> {
    let tkhd = find(trak, b"tkhd").ok_or(Error::Malformed("track without tkhd"))?;
    let mut c = Cursor::new(tkhd);
    let version = c.u8()?;
    c.skip(if version == 1 { 19 } else { 11 })?;
    c.u32()
}

fn edits(trak: &[BoxRef<'_>], walker: &mut Walker) -> Result<Vec<Edit>> {
    let Some(edts) = find(trak, b"edts") else {
        return Ok(Vec::new());
    };
    let Some(elst) = find(&walker.children(edts, 3)?, b"elst") else {
        return Ok(Vec::new());
    };
    let mut c = Cursor::new(elst);
    let version = c.u8()?;
    c.skip(3)?;
    let count = tables_count(c.u32()?)?;
    let mut out = Vec::new();
    for _ in 0..count {
        let (segment_duration, media_time) = if version == 1 {
            (c.u64()?, c.u64()? as i64)
        } else {
            (u64::from(c.u32()?), i64::from(c.i32()?))
        };
        c.skip(4)?;
        out.push(Edit {
            segment_duration,
            media_time,
        });
    }
    Ok(out)
}

fn tables_count(n: u32) -> Result<usize> {
    crate::limits::check_table(u64::from(n))
}

fn sample_entry(stsd: &[u8], walker: &mut Walker) -> Result<VideoTrack> {
    let mut c = Cursor::new(stsd);
    c.skip(8)?;
    let size = c.u32()? as usize;
    let fourcc = c.fourcc()?;
    let body = c.take(
        size.checked_sub(8)
            .ok_or(Error::Malformed("short sample entry"))?,
    )?;
    let mut e = Cursor::new(body);
    e.skip(24)?;
    let width = u32::from(e.u16()?);
    let height = u32::from(e.u16()?);
    check_dimensions(width, height)?;
    let children = body
        .get(78..)
        .map(|rest| walker.children(rest, 5))
        .transpose()?
        .unwrap_or_default();
    let config = [b"avcC", b"hvcC", b"vpcC", b"av1C", b"esds"]
        .iter()
        .find_map(|k| find(&children, k))
        .map(<[u8]>::to_vec)
        .unwrap_or_default();
    Ok(VideoTrack {
        codec: codec_for(fourcc),
        width,
        height,
        duration_ns: None,
        codec_config: config,
        track_id: 0,
    })
}

fn trex_defaults(moov: &[BoxRef<'_>], track_id: u32, walker: &mut Walker) -> Result<TrackDefaults> {
    let none = TrackDefaults {
        duration: 0,
        size: 0,
        flags: 0,
    };
    let Some(mvex) = find(moov, b"mvex") else {
        return Ok(none);
    };
    for b in walker
        .children(mvex, 2)?
        .iter()
        .filter(|b| &b.kind == b"trex")
    {
        let mut c = Cursor::new(b.payload);
        c.skip(4)?;
        if c.u32()? == track_id {
            c.skip(4)?;
            return Ok(TrackDefaults {
                duration: c.u32()?,
                size: c.u32()?,
                flags: c.u32()?,
            });
        }
    }
    Ok(none)
}

fn fragment_duration(moov: &[BoxRef<'_>], walker: &mut Walker) -> Result<u64> {
    let Some(mvex) = find(moov, b"mvex") else {
        return Ok(0);
    };
    let Some(mehd) = find(&walker.children(mvex, 2)?, b"mehd") else {
        return Ok(0);
    };
    let mut c = Cursor::new(mehd);
    let version = c.u8()?;
    c.skip(3)?;
    if version == 1 {
        c.u64()
    } else {
        c.u32().map(u64::from)
    }
}

fn parse_trak(
    trak: &[BoxRef<'_>],
    moov: &[BoxRef<'_>],
    walker: &mut Walker,
) -> Result<Option<VideoTrackInfo>> {
    let mdia = walker.children(
        find(trak, b"mdia").ok_or(Error::Malformed("track without mdia"))?,
        3,
    )?;
    if !is_video_handler(&mdia) {
        return Ok(None);
    }
    let (timescale, media_duration) = media_header(&mdia)?;
    let minf = walker.children(
        find(&mdia, b"minf").ok_or(Error::Malformed("track without minf"))?,
        4,
    )?;
    let stbl = walker.children(
        find(&minf, b"stbl").ok_or(Error::Malformed("track without stbl"))?,
        5,
    )?;
    let stsd = find(&stbl, b"stsd").ok_or(Error::Malformed("track without stsd"))?;
    let video = sample_entry(stsd, walker)?;
    let (chunk_offsets, chunk_offsets_64) = match (find(&stbl, b"stco"), find(&stbl, b"co64")) {
        (Some(p), _) => (p, false),
        (None, Some(p)) => (p, true),
        (None, None) => (&[0u8; 8][..], false),
    };
    let required =
        |kind: &FourCc| find(&stbl, kind).ok_or(Error::Malformed("incomplete sample table"));
    let table = tables::build(&StblBoxes {
        stsz: required(b"stsz")?,
        stsc: required(b"stsc")?,
        chunk_offsets,
        chunk_offsets_64,
        stts: required(b"stts")?,
        ctts: find(&stbl, b"ctts"),
        stss: find(&stbl, b"stss"),
    })?;
    let track_id = tkhd_id(trak)?;
    Ok(Some(VideoTrackInfo {
        track_id,
        timescale: timescale.max(1),
        movie_timescale: movie_timescale(moov)?,
        media_duration,
        fragment_duration: fragment_duration(moov, walker)?,
        edits: edits(trak, walker)?,
        table,
        defaults: trex_defaults(moov, track_id, walker)?,
        video,
    }))
}

pub fn parse(moov_payload: &[u8], walker: &mut Walker) -> Result<VideoTrackInfo> {
    let moov = walker.children(moov_payload, 1)?;
    for trak in moov.iter().filter(|b| &b.kind == b"trak") {
        let children = walker.children(trak.payload, 2)?;
        if let Some(info) = parse_trak(&children, &moov, walker)? {
            return Ok(info);
        }
    }
    Err(Error::NoVideoTrack)
}
