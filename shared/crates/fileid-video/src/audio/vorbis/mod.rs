//! Vorbis I decoder (Xiph specification, BSD-licensed and royalty-free): floors 0 and 1, residues 0 to 2, every block
//! size and channel coupling, for Ogg files and for Vorbis tracks in Matroska and WebM.
//!
//! Every count read from a stream is bounded before it allocates, and damaged packets are errors, never guesses.

mod bitreader;
mod codebook;
mod decoder;
mod floor;
mod mdct;
mod residue;
mod setup;

use super::ogg::{Packet, Packets, Pages};
use super::{MAX_SAMPLES, Pcm};
use crate::{Error, Result};

pub use decoder::Decoder;
pub use setup::Identification;

const IDENTIFICATION_MAGIC: &[u8] = b"\x01vorbis";

impl Decoder {
    /// Builds a decoder from the identification, comment and setup packets.
    pub fn from_headers(identification: &[u8], comment: &[u8], setup: &[u8]) -> Result<Self> {
        let ident = setup::parse_identification(identification)?;
        setup::check_comment(comment)?;
        let setup = setup::parse_setup(setup, &ident)?;
        Ok(Self::new(ident, setup))
    }

    /// Builds a decoder from a Matroska `CodecPrivate`: the three header packets in Xiph lacing.
    pub fn from_matroska_private(private: &[u8]) -> Result<Self> {
        let (&count, mut rest) = private.split_first().ok_or(Error::Truncated)?;
        if count != 2 {
            return Err(Error::Malformed("vorbis codec private"));
        }
        let mut sizes = [0usize; 2];
        for size in &mut sizes {
            loop {
                let (&byte, tail) = rest.split_first().ok_or(Error::Truncated)?;
                rest = tail;
                *size += usize::from(byte);
                if byte != 255 {
                    break;
                }
            }
        }
        let first = rest.get(..sizes[0]).ok_or(Error::Truncated)?;
        let second = rest
            .get(sizes[0]..sizes[0] + sizes[1])
            .ok_or(Error::Truncated)?;
        let third = &rest[sizes[0] + sizes[1]..];
        Self::from_headers(first, second, third)
    }
}

/// Converts planar samples to interleaved 16 bits, appending to `out`.
pub fn interleave_s16(
    planes: &[Vec<f32>],
    from: usize,
    to: usize,
    out: &mut Vec<i16>,
) -> Result<()> {
    if out.len() + (to - from) * planes.len() > MAX_SAMPLES {
        return Err(Error::LimitExceeded("audio length"));
    }
    for i in from..to {
        for plane in planes {
            let value = plane[i] * 32768.0;
            out.push(if value.is_nan() {
                0
            } else {
                value.round().clamp(-32768.0, 32767.0) as i16
            });
        }
    }
    Ok(())
}

fn find_stream(data: &[u8]) -> Option<(u32, usize)> {
    Pages::new(data, 0, true)
        .find(|p| p.first && p.body.starts_with(IDENTIFICATION_MAGIC))
        .map(|p| (p.serial, p.offset))
}

/// Whether `data` is an Ogg file whose first stream is Vorbis.
pub fn is_ogg_vorbis(data: &[u8]) -> bool {
    data.starts_with(b"OggS")
        && Pages::new(data, 0, false)
            .next()
            .is_some_and(|p| p.first && p.body.starts_with(IDENTIFICATION_MAGIC))
}

/// Planar float samples of a whole Ogg Vorbis file.
pub struct Decoded {
    pub sample_rate: u32,
    pub planes: Vec<Vec<f32>>,
}

struct Reader<'a> {
    decoder: Decoder,
    packets: Packets<'a>,
    serial: u32,
    start: usize,
}

fn open(data: &[u8]) -> Result<Reader<'_>> {
    let (serial, start) = find_stream(data).ok_or(Error::UnknownContainer)?;
    let mut packets = Packets::new(data, start, serial);
    let mut headers: Vec<Packet> = Vec::with_capacity(3);
    while headers.len() < 3 {
        headers.push(packets.next().ok_or(Error::Truncated)??);
    }
    let decoder = Decoder::from_headers(&headers[0].data, &headers[1].data, &headers[2].data)?;
    Ok(Reader {
        decoder,
        packets,
        serial,
        start,
    })
}

/// Decodes `frames` sample frames starting at `from_frame`, or to the end of the stream.
pub fn decode(data: &[u8], from_frame: u64, frames: u64) -> Result<Pcm> {
    let mut reader = open(data)?;
    let channels = reader.decoder.channels();
    let end = from_frame.saturating_add(frames);
    let mut position = 0u64;
    let mut priming = None;
    if from_frame > 0 {
        let page = Pages::new(data, reader.start, false)
            .filter(|p| {
                p.serial == reader.serial
                    && p.position()
                        .is_some_and(|g| g > 0 && g as u64 <= from_frame)
            })
            .last();
        if let Some(page) = page {
            reader.packets = Packets::new(data, page.offset, reader.serial);
            position = page.granule as u64;
            priming = Some(page.offset);
        }
    }
    let mut planes = vec![Vec::new(); channels];
    let mut pcm = Vec::new();
    for packet in reader.packets {
        let packet = packet?;
        if position >= end {
            break;
        }
        for plane in &mut planes {
            plane.clear();
        }
        if let Some(offset) = priming {
            if packet.page_offset == offset && packet.granule.is_some() {
                priming = None;
                let _ = reader.decoder.decode_packet(&packet.data, &mut planes);
            }
            continue;
        }
        let Ok(count) = reader.decoder.decode_packet(&packet.data, &mut planes) else {
            continue;
        };
        let mut count = count as u64;
        let finished = packet.last_of_stream && packet.granule.is_some();
        if let (Some(granule), true) = (packet.granule, finished) {
            count = count.min((granule.max(0) as u64).saturating_sub(position));
        }
        let skip = from_frame.saturating_sub(position).min(count);
        let take = count.min(end - position);
        if take > skip {
            interleave_s16(&planes, skip as usize, take as usize, &mut pcm)?;
        }
        position += count;
        if finished {
            break;
        }
    }
    Ok(Pcm {
        sample_rate: reader.decoder.sample_rate(),
        channels: channels as u16,
        samples: pcm,
    })
}

/// Decodes a whole Ogg Vorbis file to planar floats, with the end trimmed to the stream's final granule position.
pub fn decode_planar(data: &[u8]) -> Result<Decoded> {
    let mut reader = open(data)?;
    let channels = reader.decoder.channels();
    let mut planes: Vec<Vec<f32>> = vec![Vec::new(); channels];
    let mut chunk = vec![Vec::new(); channels];
    for packet in reader.packets {
        let packet = packet?;
        for plane in &mut chunk {
            plane.clear();
        }
        let Ok(count) = reader.decoder.decode_packet(&packet.data, &mut chunk) else {
            continue;
        };
        if planes[0].len() + count > MAX_SAMPLES / channels {
            return Err(Error::LimitExceeded("audio length"));
        }
        for (plane, part) in planes.iter_mut().zip(&chunk) {
            plane.extend_from_slice(part);
        }
        if let (Some(granule), true) = (packet.granule, packet.last_of_stream) {
            for plane in &mut planes {
                plane.truncate(granule.max(0) as usize);
            }
            break;
        }
    }
    Ok(Decoded {
        sample_rate: reader.decoder.sample_rate(),
        planes,
    })
}
