//! `hdrl` parsing: stream header and bitmap format of the first video stream.

use super::riff::{Chunk, find, le32, list_children};
use crate::limits::check_dimensions;
use crate::{Codec, Error, Result, VideoTrack};

pub struct AviVideo {
    pub stream_number: usize,
    pub scale: u32,
    pub rate: u32,
    pub super_index: Option<Vec<u8>>,
    pub track: VideoTrack,
}

fn codec_for(fourcc: [u8; 4]) -> Codec {
    let upper = fourcc.map(|b| b.to_ascii_uppercase());
    match &upper {
        b"MJPG" | b"AVI1" | b"JPEG" => Codec::Mjpeg,
        b"H264" | b"X264" | b"AVC1" | b"DAVC" => Codec::H264,
        b"HEVC" | b"HEV1" | b"HVC1" | b"X265" => Codec::Hevc,
        b"VP80" => Codec::Vp8,
        b"VP90" => Codec::Vp9,
        b"AV01" => Codec::Av1,
        b"DIV3" | b"MP4V" | b"XVID" | b"DIVX" | b"FMP4" | b"DX50" | b"MP42" => Codec::Mpeg4,
        _ => Codec::Other(fourcc),
    }
}

pub fn parse(hdrl: &[Chunk<'_>]) -> Result<AviVideo> {
    let mut stream_number = 0usize;
    for item in hdrl {
        let Some(strl) = list_children(item, b"strl")? else {
            continue;
        };
        let number = stream_number;
        stream_number += 1;
        let strh = find(&strl, b"strh").ok_or(Error::Malformed("stream without strh"))?;
        if strh.get(..4) != Some(b"vids") {
            continue;
        }
        let strf = find(&strl, b"strf").ok_or(Error::Malformed("video stream without strf"))?;
        let width = le32(strf, 4)?;
        let height = (le32(strf, 8)? as i32).unsigned_abs();
        check_dimensions(width, height)?;
        let compression: [u8; 4] = strf
            .get(16..20)
            .ok_or(Error::Truncated)?
            .try_into()
            .unwrap();
        let handler: [u8; 4] = strh
            .get(4..8)
            .and_then(|h| h.try_into().ok())
            .ok_or(Error::Truncated)?;
        let fourcc = if compression == [0; 4] {
            handler
        } else {
            compression
        };
        let (scale, rate) = (le32(strh, 20)?.max(1), le32(strh, 24)?.max(1));
        let length = le32(strh, 32)?;
        let duration_ns = (length != 0).then(|| {
            let ns = u128::from(length) * u128::from(scale) * 1_000_000_000 / u128::from(rate);
            u64::try_from(ns).unwrap_or(u64::MAX)
        });
        return Ok(AviVideo {
            stream_number: number,
            scale,
            rate,
            super_index: find(&strl, b"indx").map(<[u8]>::to_vec),
            track: VideoTrack {
                codec: codec_for(fourcc),
                width,
                height,
                duration_ns,
                codec_config: strf.get(40..).unwrap_or_default().to_vec(),
                track_id: number as u32,
            },
        });
    }
    Err(Error::NoVideoTrack)
}
