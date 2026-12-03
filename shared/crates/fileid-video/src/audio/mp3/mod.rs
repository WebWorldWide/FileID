//! MPEG-1, 2 and 2.5 audio, Layers I to III (MP3 and its relatives), for `.mp3` files and for MP3 tracks in
//! Matroska and MP4. The patents on MP3 expired worldwide in 2017.
//!
//! Free-format streams are refused. Every count read from a stream is bounded, frames that cannot be decoded
//! become silence, and output is limited to [`MAX_SAMPLES`](super::MAX_SAMPLES).

// The loops keep the standard's table indexing so each can be checked against it line by line.
#![allow(clippy::needless_range_loop)]

mod bitstream;
mod file;
mod header;
mod huffman;
mod layer12;
mod layer3;
mod synth;
mod tables;

use super::{MAX_SAMPLES, Pcm};
use crate::{Error, Result};

pub use file::{Layout, id3v2_len, is_mpeg_audio};
use header::Header;

/// Frames decoded before a requested window so the bit reservoir, overlap and filter bank are warm.
const LEAD_FRAMES: usize = 12;

/// Decodes frames one at a time; keeps the state that carries from frame to frame.
#[derive(Default)]
pub struct Decoder {
    layer3: layer3::Layer3,
    layer12: layer12::Layer12,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameFormat {
    pub sample_rate: u32,
    pub channels: usize,
    pub samples: usize,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Decodes one frame (starting at its header), appending interleaved samples to `out`.
    pub fn decode_frame(&mut self, frame: &[u8], out: &mut Vec<f32>) -> Result<FrameFormat> {
        let bytes: [u8; 4] = frame
            .get(..4)
            .ok_or(Error::Truncated)?
            .try_into()
            .map_err(|_| Error::Truncated)?;
        let header = Header::parse(bytes).map_err(|_| Error::Malformed("mpeg audio header"))?;
        if out.len() >= MAX_SAMPLES {
            return Err(Error::LimitExceeded("audio length"));
        }
        let format = FrameFormat {
            sample_rate: header.sample_rate,
            channels: header.channels(),
            samples: header.samples_per_frame(),
        };
        let before = out.len();
        let result = match header.layer {
            3 => self.layer3.decode(&header, frame, out),
            _ => self.layer12.decode(&header, frame, out),
        };
        if result.is_err() {
            out.truncate(before);
            out.resize(before + format.samples * format.channels, 0.0);
            self.reset();
        }
        result.map(|()| format)
    }

    /// Decodes the frames of one container packet (normally exactly one), appending interleaved samples to `out`.
    /// Returns the format of the first frame, or `None` when the packet holds no frame.
    pub fn decode_packet(
        &mut self,
        packet: &[u8],
        out: &mut Vec<f32>,
    ) -> Result<Option<FrameFormat>> {
        let (mut at, mut first) = (0, None);
        while at + 4 <= packet.len() {
            let bytes: [u8; 4] = packet[at..at + 4]
                .try_into()
                .map_err(|_| Error::Truncated)?;
            let Ok(header) = Header::parse(bytes) else {
                break;
            };
            let end = (at + header.frame_len).min(packet.len());
            let format = self.decode_frame(&packet[at..end], out)?;
            first.get_or_insert(format);
            at += header.frame_len;
        }
        Ok(first)
    }

    pub fn reset(&mut self) {
        self.layer3.reset();
        self.layer12.reset();
    }
}

/// Samples scaled to 16 bits with rounding and clipping.
pub fn to_i16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|&v| {
            if v.is_nan() {
                0
            } else {
                (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
            }
        })
        .collect()
}

/// Finds the frames of an MPEG audio file held in memory.
pub fn layout(data: &[u8]) -> Result<Layout> {
    file::layout(data)
}

/// Decoded floats for sample frames `[from, from + count)` of the stream after gapless trimming, interleaved.
pub fn decode_layout(layout: &Layout, data: &[u8], from: u64, count: u64) -> Result<Vec<f32>> {
    let channels = layout.channels;
    let spf = layout.samples_per_frame;
    let decoded_total = layout.frames.len() * spf;
    let (skip, stop) = layout.trim.unwrap_or((0, decoded_total));
    let first = (skip as u64).saturating_add(from).min(stop as u64) as usize;
    let last = (first as u64).saturating_add(count).min(stop as u64) as usize;
    let mut out = Vec::new();
    if first >= last {
        return Ok(out);
    }
    if (last - first).saturating_mul(channels) > MAX_SAMPLES {
        return Err(Error::LimitExceeded("audio length"));
    }
    let start_frame = (first / spf).saturating_sub(LEAD_FRAMES);
    let end_frame = last.div_ceil(spf).min(layout.frames.len());
    let mut decoder = Decoder::new();
    let mut scratch = Vec::with_capacity(spf * channels);
    for frame in &layout.frames[start_frame..end_frame] {
        let bytes = &data[frame.offset..frame.offset + frame.header.frame_len];
        decoder.decode_frame(bytes, &mut scratch).ok();
        out.extend_from_slice(&scratch);
        scratch.clear();
    }
    let begin = (first - start_frame * spf) * channels;
    let end = (last - start_frame * spf) * channels;
    out.truncate(end);
    out.drain(..begin);
    Ok(out)
}

/// Decoded floats like [`decode_layout`], with the layout it used.
pub fn decode_f32(data: &[u8], from: u64, count: u64) -> Result<(Layout, Vec<f32>)> {
    let layout = file::layout(data)?;
    let samples = decode_layout(&layout, data, from, count)?;
    Ok((layout, samples))
}

/// Decodes an `.mp3` file held in memory: at most `frames` sample frames from sample frame `from_frame`.
pub fn decode(data: &[u8], from_frame: u64, frames: u64) -> Result<Pcm> {
    let (layout, samples) = decode_f32(data, from_frame, frames)?;
    Ok(Pcm {
        sample_rate: layout.sample_rate,
        channels: layout.channels as u16,
        samples: to_i16(&samples),
    })
}
