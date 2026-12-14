//! FLAC decoder: frames, all four subframe types, Rice-coded residuals and stereo decorrelation, with both CRCs checked.
//!
//! Every length read from the stream is bounded before it allocates, and a frame that fails a check is an error, never
//! a guess.

use super::{MAX_SAMPLES, Pcm};
use crate::{Error, Result};

const MAX_BLOCK: usize = 65_535;
const MAX_ORDER: usize = 32;
const MAX_CHANNELS: usize = 8;
const STREAMINFO_LEN: usize = 34;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub sample_rate: u32,
    pub channels: u8,
    pub bits_per_sample: u8,
    pub total_samples: u64,
    pub max_block: u16,
}

pub fn parse_streaminfo(data: &[u8]) -> Result<StreamInfo> {
    let data = data.get(..STREAMINFO_LEN).ok_or(Error::Truncated)?;
    let packed = u64::from_be_bytes(data[10..18].try_into().unwrap());
    let info = StreamInfo {
        sample_rate: (packed >> 44) as u32,
        channels: ((packed >> 41) & 7) as u8 + 1,
        bits_per_sample: ((packed >> 36) & 31) as u8 + 1,
        total_samples: packed & 0xF_FFFF_FFFF,
        max_block: u16::from_be_bytes([data[2], data[3]]),
    };
    if info.sample_rate == 0 || info.bits_per_sample < 4 {
        return Err(Error::Malformed("flac stream info"));
    }
    Ok(info)
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.pos)
    }

    fn read(&mut self, count: u32) -> Result<u64> {
        if count == 0 {
            return Ok(0);
        }
        if count > 64 || self.left() < count as usize {
            return Err(Error::Truncated);
        }
        let byte_at = self.pos / 8;
        let used = (self.pos % 8) as u32;
        if count <= 56
            && let Some(chunk) = self.data.get(byte_at..byte_at + 8)
        {
            let word = u64::from_be_bytes(chunk.try_into().unwrap());
            self.pos += count as usize;
            return Ok((word << used) >> (64 - count));
        }
        let mut value = 0u64;
        let mut need = count;
        while need > 0 {
            let byte = self.data[self.pos / 8];
            let used = (self.pos % 8) as u32;
            let take = (8 - used).min(need);
            let bits = (byte >> (8 - used - take)) & (0xFFu8 >> (8 - take));
            value = (value << take) | u64::from(bits);
            self.pos += take as usize;
            need -= take;
        }
        Ok(value)
    }

    fn signed(&mut self, count: u32) -> Result<i64> {
        if count == 0 {
            return Ok(0);
        }
        let v = self.read(count)?;
        Ok(((v << (64 - count)) as i64) >> (64 - count))
    }

    fn unary(&mut self) -> Result<u32> {
        let mut zeros = 0u32;
        loop {
            let byte_at = self.pos / 8;
            let Some(&byte) = self.data.get(byte_at) else {
                return Err(Error::Truncated);
            };
            let masked = byte << (self.pos % 8);
            if masked != 0 {
                let run = masked.leading_zeros();
                self.pos += run as usize + 1;
                return Ok(zeros + run);
            }
            let skipped = 8 - (self.pos % 8) as u32;
            zeros += skipped;
            self.pos += skipped as usize;
            if zeros > (1 << 24) {
                return Err(Error::Malformed("flac unary run"));
            }
        }
    }

    fn align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }
}

fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for byte in data {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

const fn crc16_table() -> [u16; 256] {
    let mut table = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

static CRC16: [u16; 256] = crc16_table();

fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0u16, |crc, byte| {
        (crc << 8) ^ CRC16[usize::from((crc >> 8) as u8 ^ byte)]
    })
}

fn utf8_number(bits: &mut Bits) -> Result<u64> {
    let first = bits.read(8)? as u8;
    let extra = match first {
        0x00..=0x7F => return Ok(u64::from(first)),
        0xC0..=0xDF => 1,
        0xE0..=0xEF => 2,
        0xF0..=0xF7 => 3,
        0xF8..=0xFB => 4,
        0xFC..=0xFD => 5,
        0xFE => 6,
        _ => return Err(Error::Malformed("flac frame number")),
    };
    let mut value = u64::from(first) & (0x3F >> extra);
    for _ in 0..extra {
        let next = bits.read(8)?;
        if next & 0xC0 != 0x80 {
            return Err(Error::Malformed("flac frame number"));
        }
        value = (value << 6) | (next & 0x3F);
    }
    Ok(value)
}

/// One decoded frame: `channels` planes of `block` samples at the stream's bit depth.
pub struct Frame {
    pub block: usize,
    pub channels: usize,
    pub sample_rate: u32,
    pub bits: u8,
    pub planes: Vec<Vec<i32>>,
    pub consumed: usize,
}

pub struct Decoder {
    pub info: StreamInfo,
}

impl Decoder {
    pub fn new(info: StreamInfo) -> Self {
        Self { info }
    }

    pub fn from_streaminfo(data: &[u8]) -> Result<Self> {
        Ok(Self::new(parse_streaminfo(data)?))
    }

    /// For Matroska, whose codec private data is `fLaC` followed by the metadata blocks.
    pub fn from_matroska_private(private: &[u8]) -> Result<Self> {
        if private.get(..4) != Some(b"fLaC") {
            return Err(Error::Malformed("flac codec private"));
        }
        let mut at = 4;
        loop {
            let head = *private.get(at).ok_or(Error::Truncated)?;
            let length = private
                .get(at + 1..at + 4)
                .ok_or(Error::Truncated)?
                .iter()
                .fold(0usize, |a, b| (a << 8) | usize::from(*b));
            let body = private
                .get(at + 4..at + 4 + length)
                .ok_or(Error::Truncated)?;
            if head & 0x7F == 0 {
                return Self::from_streaminfo(body);
            }
            if head & 0x80 != 0 {
                return Err(Error::Malformed("flac without stream info"));
            }
            at += 4 + length;
        }
    }

    pub fn decode_frame(&self, data: &[u8]) -> Result<Frame> {
        let mut bits = Bits::new(data);
        if bits.read(14)? != 0x3FFE || bits.read(1)? != 0 {
            return Err(Error::Malformed("flac frame sync"));
        }
        bits.read(1)?;
        let block_code = bits.read(4)? as u32;
        let rate_code = bits.read(4)? as u32;
        let assignment = bits.read(4)? as u32;
        let size_code = bits.read(3)? as u32;
        if bits.read(1)? != 0 {
            return Err(Error::Malformed("flac reserved bit"));
        }
        utf8_number(&mut bits)?;
        let block = match block_code {
            0 => return Err(Error::Malformed("flac block size")),
            1 => 192,
            2..=5 => 576 << (block_code - 2),
            6 => bits.read(8)? as usize + 1,
            7 => bits.read(16)? as usize + 1,
            _ => 256 << (block_code - 8),
        };
        let sample_rate = match rate_code {
            0 => self.info.sample_rate,
            1 => 88_200,
            2 => 176_400,
            3 => 192_000,
            4 => 8_000,
            5 => 16_000,
            6 => 22_050,
            7 => 24_000,
            8 => 32_000,
            9 => 44_100,
            10 => 48_000,
            11 => 96_000,
            12 => bits.read(8)? as u32 * 1000,
            13 => bits.read(16)? as u32,
            14 => bits.read(16)? as u32 * 10,
            _ => return Err(Error::Malformed("flac sample rate")),
        };
        let depth = match size_code {
            0 => u32::from(self.info.bits_per_sample),
            1 => 8,
            2 => 12,
            4 => 16,
            5 => 20,
            6 => 24,
            7 => 32,
            _ => return Err(Error::Malformed("flac sample size")),
        };
        let header_len = bits.pos / 8;
        let crc = bits.read(8)? as u8;
        if crc8(&data[..header_len]) != crc || block > MAX_BLOCK || sample_rate == 0 {
            return Err(Error::Malformed("flac frame header"));
        }
        let channels = match assignment {
            0..=7 => assignment as usize + 1,
            8..=10 => 2,
            _ => return Err(Error::Malformed("flac channel assignment")),
        };
        if channels > MAX_CHANNELS {
            return Err(Error::Malformed("flac channel count"));
        }
        let mut planes = Vec::with_capacity(channels);
        for channel in 0..channels {
            let extra = match (assignment, channel) {
                (8, 1) | (9, 0) | (10, 1) => 1,
                _ => 0,
            };
            planes.push(subframe(&mut bits, block, depth + extra)?);
        }
        bits.align();
        let end = bits.pos / 8;
        let tail = bits.read(16)? as u16;
        if crc16(&data[..end]) != tail {
            return Err(Error::Malformed("flac frame checksum"));
        }
        if let [left, right] = planes.as_mut_slice() {
            match assignment {
                8 => {
                    for (l, r) in left[..block].iter().zip(&mut right[..block]) {
                        *r = l.wrapping_sub(*r);
                    }
                }
                9 => {
                    for (l, r) in left[..block].iter_mut().zip(&right[..block]) {
                        *l = l.wrapping_add(*r);
                    }
                }
                10 => {
                    for (l, r) in left[..block].iter_mut().zip(&mut right[..block]) {
                        let side = *r;
                        let mid = (*l << 1) | (side & 1);
                        *l = mid.wrapping_add(side) >> 1;
                        *r = mid.wrapping_sub(side) >> 1;
                    }
                }
                _ => {}
            }
        }
        Ok(Frame {
            block,
            channels,
            sample_rate,
            bits: depth as u8,
            planes,
            consumed: bits.pos / 8,
        })
    }
}

fn subframe(bits: &mut Bits, block: usize, depth: u32) -> Result<Vec<i32>> {
    if bits.read(1)? != 0 {
        return Err(Error::Malformed("flac subframe padding"));
    }
    let kind = bits.read(6)? as u32;
    let wasted = if bits.read(1)? == 1 {
        bits.unary()? + 1
    } else {
        0
    };
    if wasted >= depth {
        return Err(Error::Malformed("flac wasted bits"));
    }
    let depth = depth - wasted;
    let mut out = vec![0i32; block];
    match kind {
        0 => out.fill(bits.signed(depth)? as i32),
        1 => {
            for sample in &mut out {
                *sample = bits.signed(depth)? as i32;
            }
        }
        8..=15 if kind - 8 <= 4 => {
            let order = (kind - 8) as usize;
            warmup(bits, &mut out, order, depth)?;
            residual(bits, &mut out, order)?;
            for i in order..block {
                let x = |n: usize| i64::from(out[i - n]);
                let predicted = match order {
                    0 => 0,
                    1 => x(1),
                    2 => 2 * x(1) - x(2),
                    3 => 3 * x(1) - 3 * x(2) + x(3),
                    _ => 4 * x(1) - 6 * x(2) + 4 * x(3) - x(4),
                };
                out[i] = (i64::from(out[i]) + predicted) as i32;
            }
        }
        32..=63 => {
            let order = (kind - 31) as usize;
            if order > MAX_ORDER {
                return Err(Error::Malformed("flac lpc order"));
            }
            warmup(bits, &mut out, order, depth)?;
            let precision = bits.read(4)? as u32 + 1;
            if precision == 16 {
                return Err(Error::Malformed("flac lpc precision"));
            }
            let shift = bits.signed(5)?;
            if shift < 0 {
                return Err(Error::Malformed("flac lpc shift"));
            }
            let mut coefs = [0i32; MAX_ORDER];
            for c in coefs.iter_mut().take(order) {
                *c = bits.signed(precision)? as i32;
            }
            coefs[..order].reverse();
            residual(bits, &mut out, order)?;
            for i in order..block {
                let sum: i64 = out[i - order..i]
                    .iter()
                    .zip(&coefs[..order])
                    .map(|(x, c)| i64::from(*x) * i64::from(*c))
                    .sum();
                out[i] = (i64::from(out[i]) + (sum >> shift)) as i32;
            }
        }
        _ => return Err(Error::Malformed("flac subframe type")),
    }
    if wasted > 0 {
        for sample in &mut out {
            *sample = sample.wrapping_shl(wasted);
        }
    }
    Ok(out)
}

fn warmup(bits: &mut Bits, out: &mut [i32], order: usize, depth: u32) -> Result<()> {
    if order > out.len() {
        return Err(Error::Malformed("flac predictor order"));
    }
    for sample in out.iter_mut().take(order) {
        *sample = bits.signed(depth)? as i32;
    }
    Ok(())
}

fn residual(bits: &mut Bits, out: &mut [i32], order: usize) -> Result<()> {
    let method = bits.read(2)?;
    if method > 1 {
        return Err(Error::Malformed("flac residual method"));
    }
    let param_bits = if method == 0 { 4 } else { 5 };
    let escape = (1u64 << param_bits) - 1;
    let partition_order = bits.read(4)? as u32;
    let partitions = 1usize << partition_order;
    let block = out.len();
    if block >> partition_order << partition_order != block && partition_order > 0 {
        return Err(Error::Malformed("flac partition order"));
    }
    let per = block >> partition_order;
    if per < order {
        return Err(Error::Malformed("flac partition size"));
    }
    let mut at = order;
    for partition in 0..partitions {
        let count = if partition == 0 { per - order } else { per };
        let param = bits.read(param_bits)?;
        if param == escape {
            let width = bits.read(5)? as u32;
            for sample in &mut out[at..at + count] {
                *sample = bits.signed(width)? as i32;
            }
        } else {
            for sample in &mut out[at..at + count] {
                let quotient = u64::from(bits.unary()?);
                let low = bits.read(param as u32)?;
                let folded = (quotient << param) | low;
                *sample = ((folded >> 1) as i64 ^ -((folded & 1) as i64)) as i32;
            }
        }
        at += count;
    }
    Ok(())
}

fn scale(sample: i32, bits: u8) -> i16 {
    match bits.cmp(&16) {
        std::cmp::Ordering::Equal => sample as i16,
        std::cmp::Ordering::Less => (sample << (16 - bits)) as i16,
        std::cmp::Ordering::Greater => (sample >> (bits - 16)) as i16,
    }
}

/// Appends a frame's samples, interleaved and scaled to 16 bits.
pub fn interleave(frame: &Frame, out: &mut Vec<i16>) -> Result<()> {
    if out.len() + frame.block * frame.channels > MAX_SAMPLES {
        return Err(Error::LimitExceeded("audio length"));
    }
    for i in 0..frame.block {
        for plane in &frame.planes {
            out.push(scale(plane[i], frame.bits));
        }
    }
    Ok(())
}

/// Decodes a `.flac` file held in memory, from `from_frame` for at most `frames` sample frames.
pub fn decode(data: &[u8], from_frame: u64, frames: u64) -> Result<Pcm> {
    let mut at = skip_id3(data);
    if data.get(at..at + 4) != Some(b"fLaC") {
        return Err(Error::UnknownContainer);
    }
    at += 4;
    let mut decoder = None;
    loop {
        let head = *data.get(at).ok_or(Error::Truncated)?;
        let length = u32::from_be_bytes([
            0,
            *data.get(at + 1).ok_or(Error::Truncated)?,
            *data.get(at + 2).ok_or(Error::Truncated)?,
            *data.get(at + 3).ok_or(Error::Truncated)?,
        ]) as usize;
        let body = data.get(at + 4..at + 4 + length).ok_or(Error::Truncated)?;
        if head & 0x7F == 0 {
            decoder = Some(Decoder::from_streaminfo(body)?);
        }
        at += 4 + length;
        if head & 0x80 != 0 {
            break;
        }
    }
    let decoder = decoder.ok_or(Error::Malformed("flac without stream info"))?;
    let channels = u16::from(decoder.info.channels);
    let mut wanted = Vec::new();
    let mut position = 0u64;
    let end = from_frame.saturating_add(frames);
    let mut rate = decoder.info.sample_rate;
    while at < data.len() && position < end {
        let frame = decoder.decode_frame(&data[at..])?;
        at += frame.consumed;
        rate = frame.sample_rate;
        let block = frame.block as u64;
        if position + block > from_frame {
            let skip = from_frame.saturating_sub(position) as usize;
            let take = (end - position).min(block) as usize;
            let mut chunk = Vec::new();
            interleave(&frame, &mut chunk)?;
            let channels = frame.channels;
            wanted.extend_from_slice(&chunk[skip * channels..take * channels]);
            if wanted.len() > MAX_SAMPLES {
                return Err(Error::LimitExceeded("audio length"));
            }
        }
        position += block;
    }
    Ok(Pcm {
        sample_rate: rate,
        channels,
        samples: wanted,
    })
}

fn skip_id3(data: &[u8]) -> usize {
    if data.len() >= 10 && &data[..3] == b"ID3" {
        let size = data[6..10]
            .iter()
            .fold(0usize, |acc, b| (acc << 7) | usize::from(b & 0x7F));
        return 10 + size;
    }
    0
}
