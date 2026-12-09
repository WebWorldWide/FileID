use std::io::{Read, Seek};

use crate::input::{Cur, Input};
use crate::{Bad, Field, Res, Tag};

#[derive(Clone, Copy)]
enum Order {
    Little,
    Big,
}

struct Chunks {
    len: u32,
    order: Order,
    consumed: u32,
}

impl Chunks {
    fn new(len: u32, order: Order) -> Self {
        Self {
            len,
            order,
            consumed: 0,
        }
    }

    /// Returns the next chunk's tag and length, ready for the caller to parse; unknown chunks are
    /// skipped.
    fn next<R: Read + Seek>(
        &mut self,
        c: &mut Cur<'_, R>,
        known: impl Fn(&[u8; 4]) -> bool,
    ) -> Res<Option<([u8; 4], u32)>> {
        loop {
            if self.consumed & 1 == 1 {
                c.u8()?;
                self.consumed = self.consumed.wrapping_add(1);
            }
            if self.consumed.wrapping_add(8) > self.len {
                return Ok(None);
            }
            let tag = c.arr::<4>()?;
            let len = match self.order {
                Order::Little => c.le32()?,
                Order::Big => c.be32()?,
            };
            self.consumed = self.consumed.wrapping_add(8);
            if self.len.wrapping_sub(self.consumed) < len && !(self.len == len && len == u32::MAX) {
                return Err(Bad);
            }
            self.consumed = self.consumed.saturating_add(len);
            if known(&tag) {
                return Ok(Some((tag, len)));
            }
            c.skip(u64::from(len))?;
        }
    }

    fn finish<R: Read + Seek>(&mut self, c: &mut Cur<'_, R>) -> Res<()> {
        if self.consumed < self.len {
            let remaining = self.len - self.consumed;
            c.skip(u64::from(remaining))?;
            self.consumed += remaining;
        }
        if self.len & 1 == 1 {
            c.u8()?;
        }
        Ok(())
    }
}

fn channel_count_ok(n: u16) -> Res<()> {
    if (1..=26).contains(&n) { Ok(()) } else { Err(Bad) }
}

fn fix_channel_mask(mut mask: u32, n_channels: u16) -> u32 {
    let diff = i32::from(n_channels) - mask.count_ones() as i32;
    if diff > 0 {
        let shift = 32 - (!mask).leading_ones();
        mask |= (1u32.wrapping_shl(diff as u32).wrapping_sub(1)).wrapping_shl(shift);
    } else {
        while mask.count_ones() != u32::from(n_channels) {
            let highest = 31 - (!mask).leading_ones();
            mask &= !(1u32 << highest);
        }
    }
    mask
}

const GUID_BASE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];
const GUID_AMBISONIC: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x21, 0x07, 0xd3, 0x11, 0x86, 0x44, 0xc8, 0xc1, 0xca, 0x00, 0x00, 0x00,
];

fn guid(first: u8, base: &[u8; 16]) -> [u8; 16] {
    let mut g = *base;
    g[0] = first;
    g
}

enum Fmt {
    Plain,
    AdpcmMs,
    AdpcmIma,
}

fn wave_fmt<R: Read + Seek>(c: &mut Cur<'_, R>, len: u32) -> Res<()> {
    if len < 16 {
        return Err(Bad);
    }
    let format = c.le16()?;
    let n_channels = c.le16()?;
    let sample_rate = c.le32()?;
    let _avg = c.le32()?;
    let block_align = c.le16()?;
    let bits = c.le16()?;
    let kind = match format {
        0x0001 => {
            match len {
                16 => {}
                18 => {
                    c.be16()?;
                }
                40 => {
                    c.le16()?;
                    c.skip(22)?;
                }
                _ => return Err(Bad),
            }
            if !matches!(bits, 8 | 16 | 24 | 32) {
                return Err(Bad);
            }
            channel_count_ok(n_channels)?;
            Fmt::Plain
        }
        0x0002 | 0x0011 => {
            if bits != 4 || len < 20 {
                return Err(Bad);
            }
            let extra = u64::from(c.le16()?);
            if format == 0x0002 && extra < 32 {
                return Err(Bad);
            }
            if format == 0x0011 && extra != 2 {
                return Err(Bad);
            }
            c.skip(extra)?;
            channel_count_ok(n_channels)?;
            if format == 0x0002 { Fmt::AdpcmMs } else { Fmt::AdpcmIma }
        }
        0x0003 => {
            match len {
                16 => {}
                18 => {
                    if c.le16()? != 0 {
                        return Err(Bad);
                    }
                }
                40 => {
                    let _ = c.skip(40 - 16);
                }
                _ => return Err(Bad),
            }
            if !matches!(bits, 32 | 64) {
                return Err(Bad);
            }
            channel_count_ok(n_channels)?;
            Fmt::Plain
        }
        0xfffe => {
            if len < 40 {
                return Err(Bad);
            }
            if c.le16()? != 22 {
                return Err(Bad);
            }
            let valid_bits = c.le16()?;
            if bits & 7 != 0 || valid_bits > bits {
                return Err(Bad);
            }
            let mask = fix_channel_mask(c.le32()?, n_channels);
            if mask & !0x03ff_ffff != 0 {
                return Err(Bad);
            }
            let sub = c.arr::<16>()?;
            let pcm = sub == guid(1, &GUID_BASE) || sub == guid(1, &GUID_AMBISONIC);
            let float = sub == guid(3, &GUID_BASE) || sub == guid(3, &GUID_AMBISONIC);
            if pcm {
                if bits > 32 || !matches!(bits, 8 | 16 | 24 | 32) {
                    return Err(Bad);
                }
            } else if float {
                if valid_bits != bits || !matches!(bits, 32 | 64) {
                    return Err(Bad);
                }
            } else if sub != guid(6, &GUID_BASE) && sub != guid(4, &GUID_BASE) {
                return Err(Bad);
            }
            Fmt::Plain
        }
        0x0006 | 0x0007 => {
            if len != 18 {
                return Err(Bad);
            }
            let extra = c.le16()?;
            if extra > 0 {
                c.skip(u64::from(extra))?;
            }
            channel_count_ok(n_channels)?;
            Fmt::Plain
        }
        _ => return Err(Bad),
    };
    if sample_rate == 0 {
        return Err(Bad);
    }
    match kind {
        Fmt::Plain => {}
        Fmt::AdpcmMs => {
            let per =
                block_align.wrapping_sub(n_channels.wrapping_mul(7)).wrapping_mul(8) / bits.wrapping_mul(n_channels);
            if u64::from(per.wrapping_add(2)) == 0 {
                return Err(Bad);
            }
        }
        Fmt::AdpcmIma => {
            let per =
                block_align.wrapping_sub(n_channels.wrapping_mul(4)).wrapping_mul(8) / bits.wrapping_mul(n_channels);
            if u64::from(per.wrapping_add(1)) == 0 {
                return Err(Bad);
            }
        }
    }
    Ok(())
}

fn info_tag(key: [u8; 4], value: &[u8]) -> Option<Tag> {
    let field = match String::from_utf8_lossy(&key).to_lowercase().as_str() {
        "iart" => Field::Artist,
        "inam" | "titl" => Field::Title,
        "iprd" => Field::Album,
        _ => return None,
    };
    Some(Tag::text(field, String::from_utf8_lossy(value).into_owned()))
}

fn info_list<R: Read + Seek>(c: &mut Cur<'_, R>, len: u32) -> Res<Vec<Tag>> {
    let mut chunks = Chunks::new(len, Order::Little);
    let mut tags = Vec::new();
    while let Some((tag, n)) = chunks.next(c, |_| true)? {
        let value = c.bytes(u64::from(n))?;
        if let Some(t) = info_tag(tag, &value) {
            crate::keep(&mut tags, t);
        }
    }
    chunks.finish(c)?;
    Ok(tags)
}

/// `at` is the offset of `RIFF`.
pub(crate) fn read_wave<R: Read + Seek>(inp: &mut Input<R>, at: u64) -> Res<Vec<Tag>> {
    let mut c = Cur::new(inp, at);
    if &c.arr::<4>()? != b"RIFF" {
        return Err(Bad);
    }
    let riff_len = c.le32()?;
    if &c.arr::<4>()? != b"WAVE" {
        return Err(Bad);
    }
    let mut chunks = Chunks::new(riff_len, Order::Little);
    let mut first: Option<Vec<Tag>> = None;
    loop {
        let Some((tag, len)) = chunks.next(&mut c, |t| matches!(t, b"fmt " | b"LIST" | b"fact" | b"data"))? else {
            return Err(Bad);
        };
        match &tag {
            b"fmt " => wave_fmt(&mut c, len)?,
            b"fact" => {
                if len != 4 {
                    return Err(Bad);
                }
                c.le32()?;
            }
            b"LIST" => {
                if len < 4 {
                    return Err(Bad);
                }
                let form = c.arr::<4>()?;
                let list_len = len - 4;
                if &form == b"INFO" {
                    let tags = info_list(&mut c, list_len)?;
                    if first.is_none() {
                        first = Some(tags);
                    }
                } else {
                    Chunks::new(list_len, Order::Little).finish(&mut c)?;
                }
            }
            _ => return Ok(first.unwrap_or_default()),
        }
    }
}

/// Whether an 80-bit extended float truncates to a nonzero u32; a zero rate cannot build a time base.
fn extended_rate_nonzero(bytes: [u8; 10]) -> bool {
    let sign_exp = u16::from_be_bytes([bytes[0], bytes[1]]);
    let fraction = u64::from_be_bytes([
        bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9],
    ]);
    let exponent = i32::from(sign_exp & 0x7fff);
    if sign_exp & 0x8000 != 0 {
        return false;
    }
    if exponent == 0x7fff {
        return fraction == 0;
    }
    fraction != 0 && exponent - 16383 - fraction.leading_zeros() as i32 >= 0
}

fn aiff_pcm(bits: u16, n_channels: u16) -> Res<()> {
    if !matches!(bits, 8 | 16 | 24 | 32) {
        return Err(Bad);
    }
    channel_count_ok(n_channels)
}

/// AIFF text chunks are meant to be ASCII; UTF-8 is kept, anything else is read as Latin-1.
fn aiff_text(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(s) => s.to_owned(),
        Err(_) => raw.iter().map(|b| char::from(*b)).collect(),
    }
}

/// A larger `NAME` or `AUTH` chunk is skipped rather than read.
const MAX_AIFF_TEXT: u32 = 64 * 1024;
/// Chunks walked after `SSND` looking for tags.
const MAX_AIFF_TRAILING: usize = 64;

fn is_aiff_tag(kind: &[u8; 4]) -> bool {
    matches!(kind, b"NAME" | b"AUTH" | b"ID3 " | b"id3 ")
}

/// Reads the tag chunk of `len` bytes at the cursor and leaves the cursor where it was. A malformed
/// chunk, or an ID3v2 tag that runs past its chunk, adds nothing.
fn aiff_tag_chunk<R: Read + Seek>(c: &mut Cur<'_, R>, kind: &[u8; 4], len: u32, tags: &mut Vec<Tag>) {
    let start = c.pos;
    match kind {
        b"NAME" | b"AUTH" => {
            if len <= MAX_AIFF_TEXT
                && let Ok(raw) = c.bytes(u64::from(len))
            {
                let field = if kind == b"NAME" { Field::Title } else { Field::Artist };
                crate::keep(tags, Tag::text(field, aiff_text(&raw)));
            }
        }
        _ => {
            if let Ok((found, end)) = crate::id3v2::read(c.inp, start)
                && end <= start + u64::from(len)
            {
                for t in found {
                    crate::keep(tags, t);
                }
            }
        }
    }
    c.pos = start;
}

/// Tag chunks after `SSND` (where ffmpeg puts its `ID3 ` chunk). They never decide whether the file
/// is read: any malformed chunk just ends the walk.
fn aiff_trailing_tags<R: Read + Seek>(c: &mut Cur<'_, R>, chunks: &mut Chunks, ssnd_len: u32, tags: &mut Vec<Tag>) {
    if ssnd_len < 8 || c.skip(u64::from(ssnd_len - 8)).is_err() {
        return;
    }
    for _ in 0..MAX_AIFF_TRAILING {
        let Ok(Some((kind, len))) = chunks.next(c, |_| true) else {
            return;
        };
        if is_aiff_tag(&kind) {
            aiff_tag_chunk(c, &kind, len, tags);
        }
        if c.skip(u64::from(len)).is_err() {
            return;
        }
    }
}

/// `at` is the offset of `FORM`. Tags come from `NAME` (title), `AUTH` (artist) and ID3v2 tags in
/// `ID3 `/`id3 ` chunks, in chunk order; `ANNO` and `(c) ` have no key.
pub(crate) fn read_aiff<R: Read + Seek>(inp: &mut Input<R>, at: u64) -> Res<Vec<Tag>> {
    let mut c = Cur::new(inp, at);
    if &c.arr::<4>()? != b"FORM" {
        return Err(Bad);
    }
    let riff_len = c.be32()?;
    let form = c.arr::<4>()?;
    let mut chunks = Chunks::new(riff_len, Order::Big);
    let mut tags = Vec::new();
    loop {
        let Some((tag, len)) = chunks.next(&mut c, |t| matches!(t, b"COMM" | b"SSND") || is_aiff_tag(t))? else {
            return Err(Bad);
        };
        match &tag {
            b"COMM" => {
                let n_channels = c.be16()?;
                c.be32()?;
                let sample_size = c.be16()?;
                let rate = c.arr::<10>()?;
                match &form {
                    b"AIFF" => aiff_pcm(sample_size, n_channels)?,
                    b"AIFC" => {
                        let compression = c.arr::<4>()?;
                        let str_len = c.u8()?;
                        c.skip(u64::from(str_len))?;
                        if str_len.wrapping_add(1) % 2 != 0 {
                            c.skip(1)?;
                        }
                        match &compression {
                            b"none" | b"NONE" => aiff_pcm(sample_size, n_channels)?,
                            b"alaw" | b"ALAW" | b"ulaw" | b"ULAW" => channel_count_ok(n_channels)?,
                            b"fl32" | b"fl64" => {
                                if !matches!(sample_size, 32 | 64) {
                                    return Err(Bad);
                                }
                                channel_count_ok(n_channels)?;
                            }
                            b"sowt" | b"SOWT" | b"twos" | b"TWOS" => {
                                if sample_size != 16 {
                                    return Err(Bad);
                                }
                                channel_count_ok(n_channels)?;
                            }
                            _ => return Err(Bad),
                        }
                    }
                    _ => return Err(Bad),
                }
                if !extended_rate_nonzero(rate) {
                    return Err(Bad);
                }
            }
            b"SSND" => {
                let offset = c.be32()?;
                let block = c.be32()?;
                if offset != 0 || block != 0 {
                    return Err(Bad);
                }
                aiff_trailing_tags(&mut c, &mut chunks, len, &mut tags);
                return Ok(tags);
            }
            _ => {
                aiff_tag_chunk(&mut c, &tag, len, &mut tags);
                c.skip(u64::from(len))?;
            }
        }
    }
}
