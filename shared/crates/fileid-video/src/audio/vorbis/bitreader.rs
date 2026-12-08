//! Least-significant-bit-first reader. Reads past the end return zero bits and set `overrun`.

use crate::{Error, Result};

pub(super) struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

pub(super) fn ilog(value: u32) -> u32 {
    32 - value.leading_zeros()
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn word(&self) -> u64 {
        let at = self.pos >> 3;
        if let Some(chunk) = self.data.get(at..at + 8) {
            return u64::from_le_bytes(chunk.try_into().unwrap());
        }
        let mut word = 0u64;
        for (i, byte) in self.data.iter().skip(at).take(8).enumerate() {
            word |= u64::from(*byte) << (8 * i);
        }
        word
    }

    /// The next `count` (at most 32) bits without consuming them.
    pub fn peek(&self, count: u32) -> u32 {
        debug_assert!(count <= 32);
        ((self.word() >> (self.pos & 7)) & ((1u64 << count) - 1)) as u32
    }

    pub fn skip(&mut self, count: u32) {
        self.pos += count as usize;
    }

    pub fn read(&mut self, count: u32) -> u32 {
        let value = self.peek(count);
        self.pos += count as usize;
        value
    }

    pub fn flag(&mut self) -> bool {
        self.read(1) != 0
    }

    pub fn overrun(&self) -> bool {
        self.pos > self.data.len() * 8
    }

    pub fn bits_left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.pos)
    }

    /// Like `read`, but an error when the data ends first. Used for headers.
    pub fn take(&mut self, count: u32) -> Result<u32> {
        if self.bits_left() < count as usize {
            return Err(Error::Truncated);
        }
        Ok(self.read(count))
    }

    pub fn take_flag(&mut self) -> Result<bool> {
        Ok(self.take(1)? != 0)
    }
}
