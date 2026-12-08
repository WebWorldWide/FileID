//! Layers I and II: allocation, scale factors, requantisation and the shared polyphase filter bank.

use super::bitstream::Bits;
use super::header::{Header, Mode, Version};
use super::synth::Synth;
use super::tables::{L2_ALLOC, L2_BANDS, L2_CLASSES};
use crate::{Error, Result};

/// Scale factor multiplier for index `i`: 2 * 2^(-i/3).
fn scale_factor(index: u32) -> f32 {
    (1.0 - f64::from(index) / 3.0).exp2() as f32
}

/// Sub-bands that carry a separate sample per channel; above it the channels share one.
fn bound(h: &Header) -> usize {
    if h.mode == Mode::Joint {
        4 + 4 * usize::from(h.mode_ext)
    } else {
        32
    }
}

/// Which of the five Layer II allocation tables a frame uses.
fn table_for(h: &Header) -> usize {
    if h.version != Version::V1 {
        return 4;
    }
    let per_channel = h.bitrate / h.channels() as u32;
    if per_channel <= 48_000 {
        if h.sample_rate == 32_000 { 3 } else { 2 }
    } else if per_channel <= 80_000 || h.sample_rate == 48_000 {
        0
    } else {
        1
    }
}

#[derive(Default)]
pub struct Layer12 {
    synth: [Synth; 2],
}

impl Layer12 {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn decode(&mut self, h: &Header, frame: &[u8], out: &mut Vec<f32>) -> Result<()> {
        let start = 4 + if h.has_crc { 2 } else { 0 };
        let end = frame.len().min(h.frame_len);
        if end < start {
            return Err(Error::Truncated);
        }
        let mut bits = Bits::new(&frame[start..end]);
        let channels = h.channels();
        let (slots, samples) = if h.layer == 1 {
            layer1(h, &mut bits)?
        } else {
            layer2(h, &mut bits)?
        };
        let base = out.len();
        out.resize(base + slots * 32 * channels, 0.0);
        for ch in 0..channels {
            for slot in 0..slots {
                let mut pcm = [0f32; 32];
                self.synth[ch].push(&samples[ch][slot], &mut pcm);
                for (j, &v) in pcm.iter().enumerate() {
                    out[base + (slot * 32 + j) * channels + ch] = v;
                }
            }
        }
        Ok(())
    }
}

type Slots = Vec<[f32; 32]>;

fn layer1(h: &Header, bits: &mut Bits) -> Result<(usize, [Slots; 2])> {
    let channels = h.channels();
    let bound = bound(h);
    let mut alloc = [[0u32; 32]; 2];
    for sb in 0..32 {
        for ch in 0..channels {
            if sb < bound || ch == 0 {
                let a = bits.get(4);
                if a == 15 {
                    return Err(Error::Malformed("mp1 bit allocation"));
                }
                alloc[ch][sb] = if a == 0 { 0 } else { a + 1 };
                if sb >= bound {
                    alloc[1][sb] = alloc[0][sb];
                }
            }
        }
    }
    let mut factors = [[0f32; 32]; 2];
    for sb in 0..32 {
        for ch in 0..channels {
            if alloc[ch][sb] != 0 {
                factors[ch][sb] = scale_factor(bits.get(6));
            }
        }
    }
    let mut slots: [Slots; 2] = [vec![[0.0; 32]; 12], vec![[0.0; 32]; 12]];
    let dequantize = |nb: u32, raw: u32| {
        let (a, b) = (f64::from(1u32 << nb), f64::from(1u32 << (nb - 1)));
        (a / (a - 1.0) / b * (f64::from(msb_inverted(raw, nb)) + 1.0)) as f32
    };
    for slot in 0..12 {
        for sb in 0..32 {
            let mut shared = None;
            for ch in 0..channels {
                let nb = alloc[ch][sb];
                if nb == 0 {
                    continue;
                }
                let value = if sb < bound {
                    dequantize(nb, bits.get(nb))
                } else {
                    *shared.get_or_insert_with(|| dequantize(nb, bits.get(nb)))
                };
                slots[ch][slot][sb] = factors[ch][sb] * value;
            }
        }
    }
    Ok((12, slots))
}

fn layer2(h: &Header, bits: &mut Bits) -> Result<(usize, [Slots; 2])> {
    let channels = h.channels();
    let (limit, bands) = &L2_BANDS[table_for(h)];
    let limit = usize::from(*limit);
    let bound = bound(h).min(limit);
    let mut alloc = [[0usize; 32]; 2];
    for sb in 0..limit {
        let (nbal, _) = L2_ALLOC[usize::from(bands[sb])];
        for ch in 0..channels {
            if sb < bound || ch == 0 {
                alloc[ch][sb] = bits.get(u32::from(nbal)) as usize;
                if sb >= bound {
                    alloc[1][sb] = alloc[0][sb];
                }
            }
        }
    }
    let mut select = [[0u32; 32]; 2];
    for sb in 0..limit {
        for ch in 0..channels {
            if alloc[ch][sb] != 0 {
                select[ch][sb] = bits.get(2);
            }
        }
    }
    let mut factors = [[[0f32; 32]; 3]; 2];
    for sb in 0..limit {
        for ch in 0..channels {
            if alloc[ch][sb] == 0 {
                continue;
            }
            let first = bits.get(6);
            let mut index = [first; 3];
            match select[ch][sb] {
                0 => {
                    index[1] = bits.get(6);
                    index[2] = bits.get(6);
                }
                1 => index[2] = bits.get(6),
                2 => {}
                _ => {
                    index[1] = bits.get(6);
                    index[2] = index[1];
                }
            }
            for part in 0..3 {
                factors[ch][part][sb] = scale_factor(index[part]);
            }
        }
    }
    let mut slots: [Slots; 2] = [vec![[0.0; 32]; 36], vec![[0.0; 32]; 36]];
    for group in 0..12 {
        for sb in 0..limit {
            let (_, classes) = &L2_ALLOC[usize::from(bands[sb])];
            let mut shared: Option<[f32; 3]> = None;
            for ch in 0..channels {
                let code = alloc[ch][sb];
                if code == 0 {
                    continue;
                }
                let class = usize::from(classes[code]);
                let triplet = if sb < bound {
                    read_triplet(bits, class)
                } else {
                    *shared.get_or_insert_with(|| read_triplet(bits, class))
                };
                let factor = factors[ch][group / 4][sb];
                for (i, v) in triplet.iter().enumerate() {
                    slots[ch][3 * group + i][sb] = factor * v;
                }
            }
        }
    }
    Ok((36, slots))
}

fn read_triplet(bits: &mut Bits, class: usize) -> [f32; 3] {
    let (grouped, width, levels) = L2_CLASSES[class];
    let width = u32::from(width);
    let mut raw = [0u32; 3];
    let sample_bits = if grouped {
        let mut packed = bits.get(width);
        for r in &mut raw {
            *r = packed % levels;
            packed /= levels;
        }
        levels.next_power_of_two().trailing_zeros()
    } else {
        for r in &mut raw {
            *r = bits.get(width);
        }
        width
    };
    let divisor = f64::from(1u32 << (sample_bits - 1));
    let c = f64::from(1u32 << sample_bits) / f64::from(levels);
    let d = if grouped { 0.5 } else { 1.0 / divisor };
    raw.map(|r| (c * (f64::from(msb_inverted(r, sample_bits)) / divisor + d)) as f32)
}

/// The two's complement value of an `bits`-bit code once its most significant bit is flipped.
fn msb_inverted(raw: u32, bits: u32) -> i32 {
    let flipped = raw ^ 1 << (bits - 1);
    if flipped >= 1 << (bits - 1) {
        flipped as i32 - (1i32 << bits)
    } else {
        flipped as i32
    }
}
