//! The VP9 boolean entropy decoder (the same arithmetic coder as VP8, with a leading marker bit).

use crate::{Error, Result};

pub struct BoolDecoder<'a> {
    data: &'a [u8],
    pos: usize,
    value: u64,
    count: i32,
    range: u32,
    padded: bool,
}

const WINDOW_BITS: i32 = 64;
const PHANTOM_BITS: i32 = 0x4000_0000;

impl<'a> BoolDecoder<'a> {
    pub fn new(data: &'a [u8]) -> Result<Self> {
        if data.is_empty() {
            return Err(Error::Truncated);
        }
        let mut decoder = Self {
            data,
            pos: 0,
            value: 0,
            count: -8,
            range: 255,
            padded: false,
        };
        decoder.fill();
        if decoder.read(128) {
            return Err(Error::Malformed("VP9 bool decoder marker bit is set"));
        }
        Ok(decoder)
    }

    fn fill(&mut self) {
        let mut shift = WINDOW_BITS - 8 - (self.count + 8);
        while shift >= 0 {
            let Some(&byte) = self.data.get(self.pos) else {
                self.count += PHANTOM_BITS;
                self.padded = true;
                return;
            };
            self.pos += 1;
            self.count += 8;
            self.value |= u64::from(byte) << shift;
            shift -= 8;
        }
    }

    pub fn read(&mut self, probability: u8) -> bool {
        let probability = u32::from(probability);
        let split = (self.range * probability + (256 - probability)) >> 8;
        if self.count < 0 {
            self.fill();
        }
        let big_split = u64::from(split) << (WINDOW_BITS - 8);
        let bit = self.value >= big_split;
        if bit {
            self.range -= split;
            self.value -= big_split;
        } else {
            self.range = split;
        }
        let shift = (self.range as u8).leading_zeros();
        self.range <<= shift;
        self.value <<= shift;
        self.count -= shift as i32;
        bit
    }

    pub fn flag(&mut self) -> bool {
        self.read(128)
    }

    pub fn literal(&mut self, bits: u32) -> u32 {
        (0..bits).fold(0, |acc, _| acc << 1 | u32::from(self.flag()))
    }

    /// True once more bits were consumed than the data holds.
    pub fn overran(&self) -> bool {
        self.padded && self.count < PHANTOM_BITS
    }

    pub fn tree(&mut self, tree: &[i8], probabilities: &[u8]) -> usize {
        let mut node = 0usize;
        loop {
            let next = tree[node + usize::from(self.read(probabilities[node >> 1]))];
            if next <= 0 {
                return (-next) as usize;
            }
            node = next as usize;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_buffer_is_truncated() {
        assert!(matches!(BoolDecoder::new(&[]), Err(Error::Truncated)));
    }

    #[test]
    fn a_set_marker_bit_is_refused() {
        assert!(BoolDecoder::new(&[0xff, 0xff]).is_err());
    }

    #[test]
    fn reading_past_the_end_is_reported() {
        let mut decoder = BoolDecoder::new(&[0x00, 0x00]).unwrap();
        for _ in 0..200 {
            decoder.flag();
        }
        assert!(decoder.overran());
    }
}
