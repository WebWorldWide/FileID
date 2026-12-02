use std::io::{Read, Seek};

use crate::input::{Cur, Input};
use crate::{Bad, Res, Tag};

struct Info {
    block_len_min: u16,
    block_len_max: u16,
    sample_rate: u32,
    channels: u32,
    bits_per_sample: u32,
}

/// `at` is the offset of the `fLaC` marker.
pub(crate) fn read<R: Read + Seek>(inp: &mut Input<R>, at: u64) -> Res<Vec<Tag>> {
    let mut c = Cur::new(inp, at);
    if &c.arr::<4>()? != b"fLaC" {
        return Err(Bad);
    }
    let mut info: Option<Info> = None;
    let mut tags = Vec::new();
    let mut seek_table = false;
    loop {
        let flags = c.u8()?;
        let is_last = flags & 0x80 != 0;
        let block_type = flags & 0x7f;
        let len = c.be24()?;
        c.scoped(u64::from(len), |c| match block_type {
            0 => stream_info(c, len, &mut info),
            1 => c.skip(u64::from(len)),
            2 => application(c, len),
            3 => {
                if seek_table {
                    return Err(Bad);
                }
                seek_table = true;
                c.skip(u64::from(len / 18) * 18)
            }
            4 => comments(c, &mut tags),
            5 => cuesheet(c),
            6 => picture(c),
            _ => c.skip(u64::from(len)),
        })?;
        if is_last {
            break;
        }
    }
    let info = info.ok_or(Bad)?;
    resync(&mut c, &info)?;
    Ok(tags)
}

fn stream_info<R: Read + Seek>(c: &mut Cur<'_, R>, len: u32, info: &mut Option<Info>) -> Res<()> {
    if info.is_some() || len != 34 {
        return Err(Bad);
    }
    *info = Some(parse_stream_info(c)?);
    Ok(())
}

pub(crate) fn stream_info_check<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<()> {
    parse_stream_info(c).map(|_| ())
}

fn parse_stream_info<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<Info> {
    let block_len_min = c.be16()?;
    let block_len_max = c.be16()?;
    if block_len_min < 16 || block_len_max < 16 || block_len_max < block_len_min {
        return Err(Bad);
    }
    let frame_min = c.be24()?;
    let frame_max = c.be24()?;
    if frame_min > 0 && frame_max > 0 && frame_max < frame_min {
        return Err(Bad);
    }
    let packed = c.be64()?;
    let sample_rate = (packed >> 44) as u32;
    let channels = ((packed >> 41) & 0x7) as u32 + 1;
    let bits_per_sample = ((packed >> 36) & 0x1f) as u32 + 1;
    if !(1..=655_350).contains(&sample_rate) || !(4..=32).contains(&bits_per_sample) {
        return Err(Bad);
    }
    c.skip(16)?;
    Ok(Info {
        block_len_min,
        block_len_max,
        sample_rate,
        channels,
        bits_per_sample,
    })
}

fn application<R: Read + Seek>(c: &mut Cur<'_, R>, len: u32) -> Res<()> {
    if len < 4 {
        return Err(Bad);
    }
    c.skip(u64::from(len))
}

pub(crate) fn comments<R: Read + Seek>(c: &mut Cur<'_, R>, tags: &mut Vec<Tag>) -> Res<()> {
    let vendor = c.le32()?;
    c.skip(u64::from(vendor))?;
    let n = c.le32()?;
    for _ in 0..n {
        let len = c.le32()?;
        let bytes = c.bytes(u64::from(len))?;
        if let Some(tag) = crate::ogg::vorbis_comment(&String::from_utf8_lossy(&bytes)) {
            crate::keep(tags, tag);
        }
    }
    Ok(())
}

fn printable_ascii<R: Read + Seek>(c: &mut Cur<'_, R>, n: u64) -> Res<()> {
    let v = c.bytes(n)?;
    for b in v {
        match b {
            0 => break,
            0x20..=0x7e => {}
            _ => return Err(Bad),
        }
    }
    Ok(())
}

pub(crate) fn picture<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<()> {
    c.be32()?;
    let mime = c.be32()?;
    printable_ascii(c, u64::from(mime))?;
    let desc = c.be32()?;
    c.skip(u64::from(desc))?;
    for _ in 0..4 {
        c.be32()?;
    }
    let data = c.be32()?;
    c.skip(u64::from(data))
}

fn cuesheet<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<()> {
    printable_ascii(c, 128)?;
    let lead_in = c.be64()?;
    let is_cdda = c.u8()? & 0x80 != 0;
    if !is_cdda && lead_in > 0 {
        return Err(Bad);
    }
    for _ in 0..129 {
        if c.be16()? != 0 {
            return Err(Bad);
        }
    }
    let n_tracks = c.u8()?;
    if n_tracks == 0 || (is_cdda && n_tracks > 100) {
        return Err(Bad);
    }
    for _ in 0..n_tracks {
        let offset = c.be64()?;
        if is_cdda && offset % 588 != 0 {
            return Err(Bad);
        }
        let number = c.u8()?;
        if number == 0 || (is_cdda && number > 99 && number != 170) {
            return Err(Bad);
        }
        printable_ascii(c, 12)?;
        if c.be16()? & 0x3fff != 0 {
            return Err(Bad);
        }
        for _ in 0..3 {
            if c.be32()? != 0 {
                return Err(Bad);
            }
        }
        let n_indices = c.u8()?;
        if is_cdda && n_indices > 100 {
            return Err(Bad);
        }
        for _ in 0..n_indices {
            let offset = c.be64()?;
            let enc = c.be32()?;
            if (is_cdda && offset % 588 != 0) || enc & 0x00ff_ffff != 0 {
                return Err(Bad);
            }
        }
    }
    Ok(())
}

fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for b in bytes {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

fn utf8_number<R: Read + Seek>(c: &mut Cur<'_, R>, raw: &mut Vec<u8>) -> Res<Option<u64>> {
    let first = c.u8()?;
    raw.push(first);
    let mut state = u64::from(first);
    let mask: u8 = match first {
        0x00..=0x7f => return Ok(Some(state)),
        0xc0..=0xdf => 0x1f,
        0xe0..=0xef => 0x0f,
        0xf0..=0xf7 => 0x07,
        0xf8..=0xfb => 0x03,
        0xfc..=0xfd => 0x01,
        0xfe => 0x00,
        _ => return Ok(None),
    };
    state &= u64::from(mask);
    for _ in 2..mask.leading_zeros() {
        let b = c.u8()?;
        raw.push(b);
        state = (state << 6) | u64::from(b & 0x3f);
    }
    Ok(Some(state))
}

enum Sequence {
    Sample,
    Frame,
}

struct Frame {
    sequence: Sequence,
    block_samples: u32,
    channels: u32,
    bits: Option<u32>,
    rate: Option<u32>,
}

fn frame_header<R: Read + Seek>(c: &mut Cur<'_, R>, sync: u16) -> Res<Frame> {
    let mut raw = sync.to_be_bytes().to_vec();
    let desc = c.be16()?;
    raw.extend_from_slice(&desc.to_be_bytes());
    let block_enc = u32::from((desc & 0xf000) >> 12);
    let rate_enc = u32::from((desc & 0x0f00) >> 8);
    let channels_enc = u32::from((desc & 0x00f0) >> 4);
    let bits_enc = u32::from((desc & 0x000e) >> 1);
    if desc & 1 == 1 {
        return Err(Bad);
    }
    let number = utf8_number(c, &mut raw)?.ok_or(Bad)?;
    let sequence = if sync & 1 == 0 {
        if number > 0x7fff_ffff {
            return Err(Bad);
        }
        Sequence::Frame
    } else {
        if number > 0x000f_ffff_ffff {
            return Err(Bad);
        }
        Sequence::Sample
    };
    let block_samples = match block_enc {
        0x1 => 192,
        0x2..=0x5 => 576 * (1 << (block_enc - 2)),
        0x6 => {
            let b = c.u8()?;
            raw.push(b);
            u32::from(b) + 1
        }
        0x7 => {
            let v = c.be16()?;
            raw.extend_from_slice(&v.to_be_bytes());
            if v == 0xffff {
                return Err(Bad);
            }
            u32::from(v) + 1
        }
        0x8..=0xf => 256 * (1 << (block_enc - 8)),
        _ => return Err(Bad),
    };
    let rate = match rate_enc {
        0x0 => None,
        0x1 => Some(88_200),
        0x2 => Some(176_400),
        0x3 => Some(192_000),
        0x4 => Some(8_000),
        0x5 => Some(16_000),
        0x6 => Some(22_050),
        0x7 => Some(24_000),
        0x8 => Some(32_000),
        0x9 => Some(44_100),
        0xa => Some(48_000),
        0xb => Some(96_000),
        0xc => {
            let b = c.u8()?;
            raw.push(b);
            Some(u32::from(b) * 1000)
        }
        0xd | 0xe => {
            let v = c.be16()?;
            raw.extend_from_slice(&v.to_be_bytes());
            Some(if rate_enc == 0xd {
                u32::from(v)
            } else {
                u32::from(v) * 10
            })
        }
        _ => return Err(Bad),
    };
    if let Some(r) = rate
        && !(1..=655_350).contains(&r)
    {
        return Err(Bad);
    }
    let bits = match bits_enc {
        0x0 => None,
        0x1 => Some(8),
        0x2 => Some(12),
        0x4 => Some(16),
        0x5 => Some(20),
        0x6 => Some(24),
        _ => return Err(Bad),
    };
    let channels = match channels_enc {
        0x0..=0x7 => channels_enc + 1,
        0x8..=0xa => 2,
        _ => return Err(Bad),
    };
    let expected = c.u8()?;
    if expected != crc8(&raw) {
        return Err(Bad);
    }
    Ok(Frame {
        sequence,
        block_samples,
        channels,
        bits,
        rate,
    })
}

fn strict(info: &Info, f: &Frame) -> bool {
    if f.rate.is_some_and(|r| r != info.sample_rate) || f.bits.is_some_and(|b| b != info.bits_per_sample) {
        return false;
    }
    let is_fixed = info.block_len_min == info.block_len_max;
    if f.block_samples > u32::from(info.block_len_max) {
        return false;
    }
    let monotonic = match f.sequence {
        Sequence::Sample => !is_fixed,
        Sequence::Frame => is_fixed,
    };
    monotonic && f.channels == info.channels
}

fn resync<R: Read + Seek>(c: &mut Cur<'_, R>, info: &Info) -> Res<()> {
    let mut p = c.pos;
    loop {
        let (mut sync, mut q) = (0u16, p);
        while sync & 0xfffc != 0xfff8 {
            sync = (sync << 8) | u16::from(c.inp.byte(q).ok_or(Bad)?);
            q += 1;
        }
        let frame_pos = q - 2;
        let mut probe = Cur {
            inp: &mut *c.inp,
            pos: q,
            end: c.end,
        };
        if let Ok(f) = frame_header(&mut probe, sync)
            && strict(info, &f)
        {
            return Ok(());
        }
        p = frame_pos + 1;
    }
}
