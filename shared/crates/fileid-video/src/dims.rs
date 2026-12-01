//! Frame size from codec parameter sets, for containers that do not store it.

use crate::bits::{BitReader, strip_emulation_prevention};
use crate::{Codec, Error, Result};

const HIGH_PROFILES: [u32; 13] = [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];

fn nal_payloads(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let starts: Vec<usize> = data
        .windows(3)
        .enumerate()
        .filter(|(_, w)| *w == [0, 0, 1])
        .map(|(i, _)| i + 3)
        .collect();
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|s| s - 3)
        .chain(std::iter::once(data.len()))
        .collect();
    starts.into_iter().zip(ends).map(move |(s, e)| &data[s..e])
}

pub fn from_bitstream(codec: Codec, data: &[u8]) -> Result<(u32, u32)> {
    match codec {
        Codec::H264 => nal_payloads(data)
            .find(|n| n.first().is_some_and(|b| b & 0x1F == 7))
            .map_or(
                Err(Error::Malformed("no H.264 sequence parameter set")),
                |n| h264_sps(&strip_emulation_prevention(&n[1..])),
            ),
        Codec::Hevc => nal_payloads(data)
            .find(|n| n.first().is_some_and(|b| (b >> 1) & 0x3F == 33))
            .map_or(
                Err(Error::Malformed("no HEVC sequence parameter set")),
                |n| hevc_sps(&strip_emulation_prevention(&n[2.min(n.len())..])),
            ),
        Codec::Mjpeg => jpeg_size(data),
        Codec::Other(tag) if &tag == b"MPEG" => mpeg2_size(data),
        _ => Ok((0, 0)),
    }
}

fn skip_scaling_list(r: &mut BitReader<'_>, size: usize) -> Result<()> {
    let (mut last, mut next) = (8i32, 8i32);
    for _ in 0..size {
        if next != 0 {
            next = (last + r.se()? + 256) % 256;
        }
        last = if next == 0 { last } else { next };
    }
    Ok(())
}

pub fn h264_sps(rbsp: &[u8]) -> Result<(u32, u32)> {
    let mut r = BitReader::new(rbsp);
    let profile = r.bits(8)?;
    r.skip(16)?;
    r.ue()?;
    let mut chroma = 1;
    if HIGH_PROFILES.contains(&profile) {
        chroma = r.ue()?;
        if chroma == 3 {
            r.skip(1)?;
        }
        r.ue()?;
        r.ue()?;
        r.skip(1)?;
        if r.bit()? == 1 {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if r.bit()? == 1 {
                    skip_scaling_list(&mut r, if i < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    r.ue()?;
    match r.ue()? {
        0 => {
            r.ue()?;
        }
        1 => {
            r.skip(1)?;
            r.se()?;
            r.se()?;
            for _ in 0..r.ue()?.min(255) {
                r.se()?;
            }
        }
        _ => {}
    }
    r.ue()?;
    r.skip(1)?;
    let width_mbs = r.ue()?.saturating_add(1);
    let height_units = r.ue()?.saturating_add(1);
    let frame_only = r.bit()?;
    if frame_only == 0 {
        r.skip(1)?;
    }
    r.skip(1)?;
    let (mut left, mut right, mut top, mut bottom) = (0, 0, 0, 0);
    if r.bit()? == 1 {
        (left, right, top, bottom) = (r.ue()?, r.ue()?, r.ue()?, r.ue()?);
    }
    let (sub_w, sub_h) = match chroma {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    };
    let crop_y = sub_h * (2 - frame_only);
    let width = (width_mbs * 16).saturating_sub(sub_w * (left + right));
    let height = ((2 - frame_only) * height_units * 16).saturating_sub(crop_y * (top + bottom));
    Ok((width, height))
}

pub fn hevc_sps(rbsp: &[u8]) -> Result<(u32, u32)> {
    let mut r = BitReader::new(rbsp);
    r.skip(4)?;
    let sub_layers = r.bits(3)? as usize;
    r.skip(1)?;
    r.skip(96)?;
    let flags: Vec<(u32, u32)> = (0..sub_layers)
        .map(|_| Ok((r.bit()?, r.bit()?)))
        .collect::<Result<_>>()?;
    if sub_layers > 0 {
        r.skip(2 * (8 - sub_layers))?;
    }
    for (profile, level) in flags {
        r.skip(if profile == 1 { 88 } else { 0 } + if level == 1 { 8 } else { 0 })?;
    }
    r.ue()?;
    let chroma = r.ue()?;
    if chroma == 3 {
        r.skip(1)?;
    }
    let (mut width, mut height) = (r.ue()?, r.ue()?);
    if r.bit()? == 1 {
        let (sub_w, sub_h) = match chroma {
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        let (l, rt, t, b) = (r.ue()?, r.ue()?, r.ue()?, r.ue()?);
        width = width.saturating_sub(sub_w * (l + rt));
        height = height.saturating_sub(sub_h * (t + b));
    }
    Ok((width, height))
}

pub fn mpeg2_size(data: &[u8]) -> Result<(u32, u32)> {
    let at = data
        .windows(4)
        .position(|w| w == [0, 0, 1, 0xB3])
        .ok_or(Error::Malformed("no MPEG sequence header"))?;
    let b = data.get(at + 4..at + 7).ok_or(Error::Truncated)?;
    Ok((
        (u32::from(b[0]) << 4) | u32::from(b[1] >> 4),
        (u32::from(b[1] & 0xF) << 8) | u32::from(b[2]),
    ))
}

pub fn jpeg_size(data: &[u8]) -> Result<(u32, u32)> {
    if data.get(..2) != Some(&[0xFF, 0xD8]) {
        return Err(Error::Malformed("not a JPEG frame"));
    }
    let mut pos = 2;
    while pos + 4 <= data.len() {
        if data[pos] != 0xFF {
            return Err(Error::Malformed("bad JPEG marker"));
        }
        let marker = data[pos + 1];
        if marker == 0xFF {
            pos += 1;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([data[pos + 2], data[pos + 3]]));
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let sof = data.get(pos + 5..pos + 9).ok_or(Error::Truncated)?;
            return Ok((
                u32::from(u16::from_be_bytes([sof[2], sof[3]])),
                u32::from(u16::from_be_bytes([sof[0], sof[1]])),
            ));
        }
        pos += 2 + len;
    }
    Err(Error::Truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_size_reads_the_frame_header() {
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 11, 8, 0, 180, 1, 64, 3,
        ];
        assert_eq!(jpeg_size(&jpeg).unwrap(), (320, 180));
        assert!(jpeg_size(&[0, 1, 2]).is_err());
    }

    #[test]
    fn mpeg2_size_reads_the_sequence_header() {
        assert_eq!(
            mpeg2_size(&[0, 0, 0, 1, 0xB3, 0x14, 0x00, 0xB4, 0x13]).unwrap(),
            (320, 180)
        );
    }

    fn bits_of(values: &[(u32, u32)]) -> Vec<u8> {
        let mut bits: Vec<bool> = Vec::new();
        for &(value, width) in values {
            bits.extend((0..width).rev().map(|i| value >> i & 1 == 1));
        }
        bits.chunks(8)
            .map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0u8, |acc, (i, b)| acc | u8::from(*b) << (7 - i))
            })
            .collect()
    }

    fn ue(v: u32) -> (u32, u32) {
        let n = 32 - (v + 1).leading_zeros();
        (v + 1, 2 * n - 1)
    }

    #[test]
    fn h264_sps_baseline_640x480() {
        let sps = bits_of(&[
            (66, 8),
            (0, 8),
            (30, 8),
            ue(0),
            ue(0),
            ue(0),
            ue(0),
            ue(1),
            (0, 1),
            ue(39),
            ue(29),
            (1, 1),
            (1, 1),
            (0, 1),
        ]);
        assert_eq!(h264_sps(&sps).unwrap(), (640, 480));
    }

    #[test]
    fn h264_sps_applies_cropping() {
        let sps = bits_of(&[
            (66, 8),
            (0, 8),
            (30, 8),
            ue(0),
            ue(0),
            ue(0),
            ue(0),
            ue(1),
            (0, 1),
            ue(19),
            ue(11),
            (1, 1),
            (1, 1),
            (1, 1),
            ue(0),
            ue(0),
            ue(0),
            ue(6),
        ]);
        assert_eq!(h264_sps(&sps).unwrap(), (320, 180));
    }
}
