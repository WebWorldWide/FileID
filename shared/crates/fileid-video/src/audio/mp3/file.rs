//! MP3 files: ID3v2 skipping, frame synchronisation, the Xing, Info and VBRI header frames, and gapless trimming.

use super::header::{Header, HeaderError};
use crate::{Error, Result};

const MAX_FRAMES: usize = 4_000_000;

#[derive(Clone, Copy, Debug)]
pub struct FrameRef {
    pub offset: usize,
    pub header: Header,
}

#[derive(Debug)]
pub struct Layout {
    pub frames: Vec<FrameRef>,
    pub sample_rate: u32,
    pub channels: usize,
    pub samples_per_frame: usize,
    /// Decoded samples per channel to drop from the start and the index at which to stop, from a LAME tag.
    pub trim: Option<(usize, usize)>,
}

/// Bytes taken by ID3v2 tags at the start (several may be stacked).
pub fn id3v2_len(data: &[u8]) -> usize {
    let mut at = 0;
    while data.len() >= at + 10
        && &data[at..at + 3] == b"ID3"
        && data[at + 3] != 0xFF
        && data[at + 4] != 0xFF
    {
        let size = &data[at + 6..at + 10];
        if size.iter().any(|b| b & 0x80 != 0) {
            break;
        }
        let body = size
            .iter()
            .fold(0usize, |acc, &b| acc << 7 | usize::from(b));
        let footer = if data[at + 5] & 0x10 != 0 { 10 } else { 0 };
        at += 10 + body + footer;
    }
    at.min(data.len())
}

fn header_at(data: &[u8], at: usize) -> Option<Header> {
    let bytes: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
    Header::parse(bytes).ok()
}

fn same_stream(a: &Header, b: &Header) -> bool {
    a.version == b.version && a.layer == b.layer && a.sample_rate == b.sample_rate
}

fn confirmed(data: &[u8], at: usize, header: &Header, in_run: bool) -> bool {
    let end = at + header.frame_len;
    if end > data.len() {
        return false;
    }
    match header_at(data, end) {
        Some(next) => same_stream(header, &next),
        None => in_run || data.len() - end < 4,
    }
}

/// The first byte offset that starts a plausible run of frames, or an error for free-format streams.
fn first_frame(data: &[u8], from: usize) -> Result<Option<usize>> {
    let mut at = from;
    while at + 4 <= data.len() {
        if data[at] == 0xFF {
            match Header::parse([data[at], data[at + 1], data[at + 2], data[at + 3]]) {
                Ok(h) if confirmed(data, at, &h, false) => return Ok(Some(at)),
                Err(HeaderError::FreeFormat) if at == from => {
                    return Err(Error::Refused("free-format MPEG audio"));
                }
                _ => {}
            }
        }
        at += 1;
    }
    Ok(None)
}

pub fn is_mpeg_audio(data: &[u8]) -> bool {
    matches!(first_frame(data, id3v2_len(data)), Ok(Some(_)))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

struct InfoTag {
    frames: Option<u32>,
    delay_padding: Option<(usize, usize)>,
}

fn info_tag(frame: &[u8], header: &Header) -> Option<InfoTag> {
    if header.layer != 3 {
        return None;
    }
    let at = 4 + header.side_info_len();
    if frame.get(at..at + 4).is_some_and(|t| t == b"VBRI") {
        return Some(InfoTag {
            frames: be32(frame, at + 14),
            delay_padding: None,
        });
    }
    if !frame
        .get(at..at + 4)
        .is_some_and(|t| t == b"Xing" || t == b"Info")
    {
        return None;
    }
    let flags = be32(frame, at + 4)?;
    let mut cursor = at + 8;
    let mut frames = None;
    if flags & 1 != 0 {
        frames = be32(frame, cursor);
        cursor += 4;
    }
    if flags & 2 != 0 {
        cursor += 4;
    }
    if flags & 4 != 0 {
        cursor += 100;
    }
    if flags & 8 != 0 {
        cursor += 4;
    }
    let delay_padding = frame
        .get(cursor..cursor + 4)
        .filter(|t| matches!(*t, b"LAME" | b"Lavf" | b"Lavc"))
        .and_then(|_| {
            let b = frame.get(cursor + 21..cursor + 24)?;
            Some((
                usize::from(b[0]) << 4 | usize::from(b[1] >> 4),
                usize::from(b[1] & 15) << 8 | usize::from(b[2]),
            ))
        });
    Some(InfoTag {
        frames,
        delay_padding,
    })
}

pub fn layout(data: &[u8]) -> Result<Layout> {
    let start = id3v2_len(data);
    let Some(mut at) = first_frame(data, start)? else {
        return Err(Error::Malformed("no MPEG audio frames"));
    };
    let first = header_at(data, at).ok_or(Error::Truncated)?;
    let mut frames = Vec::new();
    let mut tag = None;
    while at + 4 <= data.len() {
        let Some(header) = header_at(data, at) else {
            match first_frame(data, at + 1)? {
                Some(next) => {
                    at = next;
                    continue;
                }
                None => break,
            }
        };
        if !same_stream(&header, &first)
            || header.channels() != first.channels()
            || at + header.frame_len > data.len()
        {
            match first_frame(data, at + 1)? {
                Some(next) => {
                    at = next;
                    continue;
                }
                None => break,
            }
        }
        if frames.is_empty() && tag.is_none() {
            tag = info_tag(&data[at..at + header.frame_len], &header);
            if tag.is_some() {
                at += header.frame_len;
                continue;
            }
        }
        if frames.len() >= MAX_FRAMES {
            return Err(Error::LimitExceeded("MPEG audio frames"));
        }
        frames.push(FrameRef { offset: at, header });
        at += header.frame_len;
    }
    if frames.is_empty() {
        return Err(Error::Malformed("no MPEG audio frames"));
    }
    let samples_per_frame = first.samples_per_frame();
    let trim = tag.and_then(|t| {
        let (delay, padding) = t.delay_padding?;
        let decoded = frames.len() * samples_per_frame;
        let counted = t.frames.map_or(decoded, |n| {
            (n as usize).saturating_mul(samples_per_frame).min(decoded)
        });
        let skip = delay + 529;
        Some((
            skip,
            (counted + 529)
                .saturating_sub(padding)
                .min(decoded)
                .max(skip),
        ))
    });
    Ok(Layout {
        sample_rate: first.sample_rate,
        channels: first.channels(),
        samples_per_frame,
        frames,
        trim,
    })
}
