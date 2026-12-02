//! Canonical Huffman decoding with an 8-bit lookahead table.

use super::tables::HuffmanSpec;
use crate::{Error, Result};

const LOOKAHEAD: u32 = 8;

#[derive(Clone)]
pub struct HuffmanTable {
    fast: [(u8, u8); 1 << LOOKAHEAD],
    max_code: [i32; 18],
    value_offset: [i32; 17],
    symbols: Vec<u8>,
}

impl HuffmanTable {
    pub fn new(counts: &[u8; 16], symbols: &[u8]) -> Result<Self> {
        let total: usize = counts.iter().map(|c| usize::from(*c)).sum();
        if total != symbols.len() || total > 256 {
            return Err(Error::Malformed("inconsistent Huffman table"));
        }
        let mut table = Self {
            fast: [(0, 0); 1 << LOOKAHEAD],
            max_code: [-1; 18],
            value_offset: [0; 17],
            symbols: symbols.to_vec(),
        };
        let (mut code, mut index) = (0i32, 0i32);
        for len in 1..=16usize {
            let n = i32::from(counts[len - 1]);
            if n > 0 {
                table.value_offset[len] = index - code;
                for i in 0..n {
                    let c = code + i;
                    if c >= 1 << len {
                        return Err(Error::Malformed("oversubscribed Huffman table"));
                    }
                    if len as u32 <= LOOKAHEAD {
                        let first = (c as usize) << (LOOKAHEAD as usize - len);
                        let span = 1usize << (LOOKAHEAD as usize - len);
                        let symbol = symbols[(index + i) as usize];
                        table.fast[first..first + span].fill((len as u8, symbol));
                    }
                }
                code += n;
                index += n;
                table.max_code[len] = code - 1;
            }
            code <<= 1;
        }
        Ok(table)
    }

    pub fn from_spec(spec: &HuffmanSpec) -> Result<Self> {
        Self::new(&spec.counts, spec.symbols)
    }

    pub fn decode(&self, bits: &mut BitStream<'_>) -> Result<u8> {
        let peek = bits.peek(LOOKAHEAD);
        let (len, symbol) = self.fast[peek as usize];
        if len != 0 {
            bits.consume(u32::from(len));
            return Ok(symbol);
        }
        let code = bits.peek(16) as i32;
        for len in (LOOKAHEAD + 1)..=16 {
            let candidate = code >> (16 - len);
            if candidate <= self.max_code[len as usize] {
                bits.consume(len);
                let at = candidate + self.value_offset[len as usize];
                return self
                    .symbols
                    .get(at as usize)
                    .copied()
                    .ok_or(Error::Malformed("bad Huffman code"));
            }
        }
        Err(Error::Malformed("bad Huffman code"))
    }
}

pub struct BitStream<'a> {
    data: &'a [u8],
    pos: usize,
    buffer: u64,
    count: u32,
    fake_bits: u32,
    marker: Option<u8>,
}

impl<'a> BitStream<'a> {
    pub fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            buffer: 0,
            count: 0,
            fake_bits: 0,
            marker: None,
        }
    }

    fn fill(&mut self) {
        while self.count <= 48 {
            let byte = if self.marker.is_some() {
                self.fake_bits += 8;
                0
            } else {
                match self.data.get(self.pos) {
                    None => {
                        self.marker = Some(0xD9);
                        self.fake_bits += 8;
                        0
                    }
                    Some(0xFF) => match self.data.get(self.pos + 1) {
                        Some(0) => {
                            self.pos += 2;
                            0xFF
                        }
                        Some(&m) => {
                            self.marker = Some(m);
                            self.fake_bits += 8;
                            0
                        }
                        None => {
                            self.marker = Some(0xD9);
                            self.fake_bits += 8;
                            0
                        }
                    },
                    Some(&b) => {
                        self.pos += 1;
                        b
                    }
                }
            };
            self.buffer |= u64::from(byte) << (56 - self.count);
            self.count += 8;
        }
    }

    pub fn peek(&mut self, n: u32) -> u32 {
        if self.count < n {
            self.fill();
        }
        (self.buffer >> (64 - n)) as u32
    }

    pub fn consume(&mut self, n: u32) {
        self.buffer <<= n;
        self.count = self.count.saturating_sub(n);
    }

    pub fn read(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek(n);
        self.consume(n);
        v
    }

    pub fn restart(&mut self) -> Result<()> {
        self.buffer = 0;
        self.count = 0;
        self.fake_bits = 0;
        loop {
            match (
                self.marker,
                self.data.get(self.pos),
                self.data.get(self.pos + 1),
            ) {
                (Some(0xD0..=0xD7), ..) => {
                    self.pos += 2;
                    self.marker = None;
                    return Ok(());
                }
                (None, Some(0xFF), Some(0xD0..=0xD7)) => {
                    self.pos += 2;
                    return Ok(());
                }
                (None, Some(0xFF), Some(0)) => self.pos += 2,
                (None, Some(_), _) => self.pos += 1,
                _ => return Err(Error::Malformed("missing restart marker")),
            }
        }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn overrun(&self) -> bool {
        self.count < self.fake_bits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::mjpeg::tables::{AC_LUMA, DC_LUMA};

    #[test]
    fn decodes_short_and_long_codes() {
        let dc = HuffmanTable::from_spec(&DC_LUMA).unwrap();
        let mut bits = BitStream::new(&[0b0100_0000, 0xFF, 0xD9], 0);
        assert_eq!(dc.decode(&mut bits).unwrap(), 1);
        let ac = HuffmanTable::from_spec(&AC_LUMA).unwrap();
        let mut bits = BitStream::new(&[0b1010_0000, 0xFF, 0xD9], 0);
        assert_eq!(ac.decode(&mut bits).unwrap(), 0x00);
    }

    #[test]
    fn stuffed_bytes_are_unescaped_and_markers_stop_the_stream() {
        let mut bits = BitStream::new(&[0xFF, 0x00, 0xFF, 0xD9], 0);
        assert_eq!(bits.read(8), 0xFF);
        assert_eq!(bits.read(8), 0);
    }

    #[test]
    fn oversubscribed_tables_are_rejected() {
        let mut counts = [0u8; 16];
        counts[0] = 3;
        assert!(HuffmanTable::new(&counts, &[0, 1, 2]).is_err());
    }
}
