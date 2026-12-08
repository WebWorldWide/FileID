//! VP9 key-frame and intra-only-frame decoding (profile 0 and profile 2 at 10 bits, 4:2:0). Inter frames are
//! not decoded.

mod blocks;
pub mod bool_decoder;
mod decode;
pub mod header;
mod loop_filter;
mod predict;
#[rustfmt::skip]
#[allow(clippy::type_complexity)]
pub mod tables;
mod transform;
#[rustfmt::skip]
mod transform_gen;

pub use decode::Picture;

use crate::frame::{Plane, Planes};
use crate::{Codec, Error, Result};

/// The frames packed into one container packet. A packet is either a single frame or a superframe: frames
/// followed by an index whose first and last bytes are the same marker.
pub fn split_superframe(packet: &[u8]) -> Result<Vec<&[u8]>> {
    let Some(&marker) = packet.last() else {
        return Err(Error::Truncated);
    };
    if marker & 0xe0 != 0xc0 {
        return Ok(vec![packet]);
    }
    let count = usize::from(marker & 7) + 1;
    let width = usize::from((marker >> 3) & 3) + 1;
    let index_size = 2 + width * count;
    if packet.len() < index_size || packet[packet.len() - index_size] != marker {
        return Ok(vec![packet]);
    }
    let index = &packet[packet.len() - index_size + 1..packet.len() - 1];
    let mut frames = Vec::with_capacity(count);
    let mut offset = 0usize;
    let payload = packet.len() - index_size;
    for entry in index.chunks_exact(width) {
        let size = entry
            .iter()
            .rev()
            .fold(0usize, |acc, b| acc << 8 | usize::from(*b));
        let end = offset.checked_add(size).filter(|end| *end <= payload);
        let end = end.ok_or(Error::Malformed("VP9 superframe index"))?;
        if size > 0 {
            frames.push(&packet[offset..end]);
        }
        offset = end;
    }
    Ok(frames)
}

/// Decodes one key frame or intra-only frame at the stream's bit depth.
pub fn decode_frame(frame: &[u8]) -> Result<Picture> {
    decode::decode(frame)
}

/// The first key frame of a packet, or failing that its first intra-only frame, decoded at the stream's bit depth.
pub fn decode_picture(packet: &[u8]) -> Result<Picture> {
    let frames = split_superframe(packet)?;
    let frame = frames
        .iter()
        .find(|frame| header::is_key_frame(frame) == Some(true))
        .or_else(|| frames.iter().find(|frame| header::is_intra_only(frame)))
        .ok_or(Error::Unsupported { codec: Codec::Vp9 })?;
    decode::decode(frame)
}

/// Decodes the first key or intra-only frame of a packet to 8-bit planes; deeper samples keep their top eight bits.
pub fn decode_planes(packet: &[u8]) -> Result<Planes> {
    let picture = decode_picture(packet)?;
    let shift = picture.bit_depth - 8;
    let (width, height) = (picture.width as usize, picture.height as usize);
    let (chroma_w, chroma_h) = (width.div_ceil(2), height.div_ceil(2));
    let planes = picture
        .planes
        .iter()
        .enumerate()
        .map(|(index, samples)| {
            let (w, h) = if index == 0 {
                (width, height)
            } else {
                (chroma_w, chroma_h)
            };
            Plane {
                width: w,
                height: h,
                stride: w,
                data: samples.iter().map(|s| (*s >> shift) as u8).collect(),
            }
        })
        .collect();
    Ok(Planes {
        width: picture.width,
        height: picture.height,
        planes,
    })
}
