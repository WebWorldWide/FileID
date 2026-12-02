use std::io::{Read, Seek};

use crate::input::Input;
use crate::{Bad, Res, Tag};

const BIT_RATES_MPEG1_L1: [u32; 15] = [
    0, 32_000, 64_000, 96_000, 128_000, 160_000, 192_000, 224_000, 256_000, 288_000, 320_000, 352_000, 384_000,
    416_000, 448_000,
];
const BIT_RATES_MPEG1_L2: [u32; 15] = [
    0, 32_000, 48_000, 56_000, 64_000, 80_000, 96_000, 112_000, 128_000, 160_000, 192_000, 224_000, 256_000, 320_000,
    384_000,
];
const BIT_RATES_MPEG1_L3: [u32; 15] = [
    0, 32_000, 40_000, 48_000, 56_000, 64_000, 80_000, 96_000, 112_000, 128_000, 160_000, 192_000, 224_000, 256_000,
    320_000,
];
const BIT_RATES_MPEG2_L1: [u32; 15] = [
    0, 32_000, 48_000, 56_000, 64_000, 80_000, 96_000, 112_000, 128_000, 144_000, 160_000, 176_000, 192_000, 224_000,
    256_000,
];
const BIT_RATES_MPEG2_L23: [u32; 15] = [
    0, 8_000, 16_000, 24_000, 32_000, 40_000, 48_000, 56_000, 64_000, 80_000, 96_000, 112_000, 128_000, 144_000,
    160_000,
];

#[derive(Clone, Copy, PartialEq)]
enum Version {
    V1,
    V2,
    V25,
}

#[derive(Clone, Copy, PartialEq)]
enum Layer {
    L1,
    L2,
    L3,
}

struct Header {
    version: Version,
    layer: Layer,
    sample_rate: u32,
    channels: u8,
    frame_size: usize,
}

fn check_header(h: u32) -> bool {
    (h >> 19) & 0x3 != 0x1 && (h >> 17) & 0x3 != 0x0 && (h >> 12) & 0xf != 0xf && (h >> 10) & 0x3 != 0x3
}

fn synced(h: u32) -> bool {
    h & 0xffe0_0000 == 0xffe0_0000
}

fn parse(h: u32) -> Option<Header> {
    let version = match (h & 0x18_0000) >> 19 {
        0b00 => Version::V25,
        0b10 => Version::V2,
        0b11 => Version::V1,
        _ => return None,
    };
    let layer = match (h & 0x6_0000) >> 17 {
        0b01 => Layer::L3,
        0b10 => Layer::L2,
        0b11 => Layer::L1,
        _ => return None,
    };
    let idx = ((h & 0xf000) >> 12) as usize;
    let bitrate = match (idx, version, layer) {
        (0, _, _) | (0xf, _, _) => return None,
        (i, Version::V1, Layer::L1) => BIT_RATES_MPEG1_L1[i],
        (i, Version::V1, Layer::L2) => BIT_RATES_MPEG1_L2[i],
        (i, Version::V1, Layer::L3) => BIT_RATES_MPEG1_L3[i],
        (i, _, Layer::L1) => BIT_RATES_MPEG2_L1[i],
        (i, _, _) => BIT_RATES_MPEG2_L23[i],
    };
    let sample_rate = match ((h & 0xc00) >> 10, version) {
        (0, Version::V1) => 44_100,
        (1, Version::V1) => 48_000,
        (2, Version::V1) => 32_000,
        (0, Version::V2) => 22_050,
        (1, Version::V2) => 24_000,
        (2, Version::V2) => 16_000,
        (0, Version::V25) => 11_025,
        (1, Version::V25) => 12_000,
        (2, Version::V25) => 8_000,
        _ => return None,
    };
    let mono = (h & 0xc0) >> 6 == 0b11;
    if layer == Layer::L2 {
        if mono {
            if matches!(bitrate, 224_000 | 256_000 | 320_000 | 384_000) {
                return None;
            }
        } else if matches!(bitrate, 32_000 | 48_000 | 56_000 | 80_000) {
            return None;
        }
    }
    let padding = usize::from(h & 0x200 != 0);
    let factor = match layer {
        Layer::L1 => 12,
        Layer::L2 => 144,
        Layer::L3 if version == Version::V1 => 144,
        Layer::L3 => 72,
    };
    let slot = if layer == Layer::L1 { 4 } else { 1 };
    let slots = (factor * bitrate / sample_rate) as usize + padding;
    let frame_size = (slots * slot).checked_sub(4)?;
    Some(Header {
        version,
        layer,
        sample_rate,
        channels: if mono { 1 } else { 2 },
        frame_size,
    })
}

/// Finds the first MPEG frame whose successor, if any, looks like it. `at` is the first marker byte.
pub(crate) fn read<R: Read + Seek>(inp: &mut Input<R>, at: u64) -> Res<Vec<Tag>> {
    let mut pos = at;
    loop {
        let (header, after_sync) = read_frame(inp, pos)?;
        let end = after_sync + header.frame_size as u64;
        if end > inp.len() {
            return Err(Bad);
        }
        match inp.be32(end) {
            Some(next) => {
                let similar = synced(next)
                    && parse(next).is_some_and(|c| {
                        header.version == c.version
                            && header.layer == c.layer
                            && header.sample_rate == c.sample_rate
                            && header.channels == c.channels
                    });
                if similar {
                    return Ok(Vec::new());
                }
                pos = after_sync - 4 + 1;
            }
            None => return Ok(Vec::new()),
        }
    }
}

fn read_frame<R: Read + Seek>(inp: &mut Input<R>, mut pos: u64) -> Res<(Header, u64)> {
    loop {
        let mut sync = 0u32;
        loop {
            while !synced(sync) {
                sync = (sync << 8) | u32::from(inp.byte(pos).ok_or(Bad)?);
                pos += 1;
            }
            if check_header(sync) {
                break;
            }
            sync = (sync << 8) | u32::from(inp.byte(pos).ok_or(Bad)?);
            pos += 1;
        }
        if let Some(h) = parse(sync) {
            return Ok((h, pos));
        }
    }
}
