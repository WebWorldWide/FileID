//! Writes valid Layer I and Layer II streams of random content: every allocation, scale factor selection, quantiser
//! class (grouped and ungrouped) and joint-stereo bound.

#![allow(dead_code, clippy::needless_range_loop)]

use super::mp3_gen::tables;

use super::vorbis_gen::Rng;
use tables::{L2_ALLOC, L2_BANDS, L2_CLASSES};

#[derive(Clone, Debug)]
pub struct Options {
    pub layer: u8,
    /// 0 MPEG-1, 1 MPEG-2, 2 MPEG-2.5.
    pub version: usize,
    pub rate_slot: usize,
    pub bitrate_index: usize,
    /// 0 stereo, 1 joint stereo, 2 dual channel, 3 mono.
    pub mode: usize,
    pub mode_ext: u8,
    pub frames: usize,
    pub seed: u64,
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    bits: usize,
}

impl Writer {
    fn put(&mut self, value: u32, n: u32) {
        for i in (0..n).rev() {
            if self.bits.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if value >> i & 1 != 0 {
                *self.bytes.last_mut().unwrap() |= 0x80 >> (self.bits % 8);
            }
            self.bits += 1;
        }
    }
}

const RATES: [[u32; 3]; 3] = [
    [44_100, 48_000, 32_000],
    [22_050, 24_000, 16_000],
    [11_025, 12_000, 8_000],
];
const L1_V1: [u32; 15] = [
    0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
];
const L2_V1: [u32; 15] = [
    0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
];
const L1_V2: [u32; 15] = [
    0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
];
const L2_V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

fn bitrate(o: &Options) -> u32 {
    let table = match (o.layer, o.version) {
        (1, 0) => &L1_V1,
        (2, 0) => &L2_V1,
        (1, _) => &L1_V2,
        _ => &L2_V2,
    };
    table[o.bitrate_index] * 1000
}

fn layer2_table(o: &Options, channels: usize) -> usize {
    if o.version != 0 {
        return 4;
    }
    let per_channel = bitrate(o) / channels as u32;
    let rate = RATES[0][o.rate_slot];
    if per_channel <= 48_000 {
        if rate == 32_000 { 3 } else { 2 }
    } else if per_channel <= 80_000 || rate == 48_000 {
        0
    } else {
        1
    }
}

fn layer1_payload(
    rng: &mut Rng,
    o: &Options,
    channels: usize,
    budget_bits: usize,
    density: usize,
) -> Writer {
    let bound = if o.mode == 1 {
        4 + 4 * usize::from(o.mode_ext)
    } else {
        32
    };
    let mut alloc = [[0u32; 32]; 2];
    for sb in 0..32 {
        for ch in 0..channels {
            if sb < bound || ch == 0 {
                alloc[ch][sb] = if rng.below(10) < density {
                    rng.range(1, 14) as u32
                } else {
                    0
                };
                if sb >= bound {
                    alloc[1][sb] = alloc[0][sb];
                }
            }
        }
    }
    let mut w = Writer::default();
    for sb in 0..32 {
        for ch in 0..channels {
            if sb < bound || ch == 0 {
                w.put(alloc[ch][sb], 4);
            }
        }
    }
    for sb in 0..32 {
        for ch in 0..channels {
            if alloc[ch][sb] != 0 {
                w.put(rng.range(24, 62) as u32, 6);
            }
        }
    }
    for _ in 0..12 {
        for sb in 0..32 {
            for ch in 0..channels {
                if alloc[ch][sb] != 0 && (sb < bound || ch == 0) {
                    let bits = alloc[ch][sb] + 1;
                    w.put(rng.next() as u32 & ((1 << bits) - 1), bits);
                }
            }
        }
    }
    if w.bits > budget_bits {
        Writer {
            bytes: Vec::new(),
            bits: usize::MAX,
        }
    } else {
        w
    }
}

fn layer2_payload(
    rng: &mut Rng,
    o: &Options,
    channels: usize,
    budget_bits: usize,
    density: usize,
) -> Writer {
    let (limit, bands) = L2_BANDS[layer2_table(o, channels)];
    let limit = usize::from(limit);
    let bound = (if o.mode == 1 {
        4 + 4 * usize::from(o.mode_ext)
    } else {
        32
    })
    .min(limit);
    let mut alloc = [[0usize; 32]; 2];
    let mut w = Writer::default();
    for sb in 0..limit {
        let (nbal, classes) = L2_ALLOC[usize::from(bands[sb])];
        let codes = 1usize << nbal;
        for ch in 0..channels {
            if sb < bound || ch == 0 {
                alloc[ch][sb] = if rng.below(10) < density {
                    rng.below(codes)
                } else {
                    0
                };
                w.put(alloc[ch][sb] as u32, u32::from(nbal));
                if sb >= bound {
                    alloc[1][sb] = alloc[0][sb];
                }
            }
        }
        let _ = classes;
    }
    let mut select = [[0u32; 32]; 2];
    for sb in 0..limit {
        for ch in 0..channels {
            if alloc[ch][sb] != 0 {
                select[ch][sb] = rng.below(4) as u32;
                w.put(select[ch][sb], 2);
            }
        }
    }
    for sb in 0..limit {
        for ch in 0..channels {
            if alloc[ch][sb] != 0 {
                let count = match select[ch][sb] {
                    0 => 3,
                    1 | 3 => 2,
                    _ => 1,
                };
                for _ in 0..count {
                    w.put(rng.range(24, 62) as u32, 6);
                }
            }
        }
    }
    for _ in 0..12 {
        for sb in 0..limit {
            let (_, classes) = L2_ALLOC[usize::from(bands[sb])];
            for ch in 0..channels {
                if alloc[ch][sb] == 0 || (sb >= bound && ch == 1) {
                    continue;
                }
                let (grouped, width, levels) = L2_CLASSES[usize::from(classes[alloc[ch][sb]])];
                if grouped {
                    w.put(
                        rng.below((levels * levels * levels) as usize) as u32,
                        u32::from(width),
                    );
                } else {
                    for _ in 0..3 {
                        w.put(rng.below(levels as usize) as u32, u32::from(width));
                    }
                }
            }
        }
    }
    if w.bits > budget_bits {
        Writer {
            bytes: Vec::new(),
            bits: usize::MAX,
        }
    } else {
        w
    }
}

pub fn generate(o: &Options) -> Vec<u8> {
    let mut rng = Rng(o.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let channels = if o.mode == 3 { 1 } else { 2 };
    let rate = RATES[o.version][o.rate_slot];
    let version_bits = [3u8, 2, 0][o.version];
    let layer_bits = if o.layer == 1 { 3u8 } else { 2 };
    let mut out = Vec::new();
    for _ in 0..o.frames {
        let padding = rng.below(2);
        let frame_len = if o.layer == 1 {
            (12 * bitrate(o) / rate) as usize * 4 + padding * 4
        } else {
            (144 * bitrate(o) / rate) as usize + padding
        };
        out.extend_from_slice(&[
            0xFF,
            0xE0 | version_bits << 3 | layer_bits << 1 | 1,
            (o.bitrate_index as u8) << 4 | (o.rate_slot as u8) << 2 | (padding as u8) << 1,
            (o.mode as u8) << 6 | (if o.mode == 1 { o.mode_ext } else { 0 }) << 4,
        ]);
        let budget = (frame_len - 4) * 8;
        let mut density = 10;
        let payload = loop {
            let w = if o.layer == 1 {
                layer1_payload(&mut rng, o, channels, budget, density)
            } else {
                layer2_payload(&mut rng, o, channels, budget, density)
            };
            if w.bits != usize::MAX {
                break w;
            }
            density = density.saturating_sub(1);
        };
        out.extend_from_slice(&payload.bytes);
        out.resize(out.len() + (frame_len - 4 - payload.bytes.len()), 0);
    }
    out
}
