use crate::bits::BitReader;
use crate::error::{Error, Result};

pub const LOOK: u32 = 10;
pub const LOOK_SIZE: usize = 1 << LOOK;

pub struct Table {
    look: [u16; LOOK_SIZE],
    maxcode: [i32; 18],
    valoff: [i32; 17],
    values: [u8; 256],
    /// Packed `value << 16 | run << 8 | total_bits` for codes whose coefficient bits fit the lookahead;
    /// `total_bits == 0` means take the general path. Value 0 with run 0 is end of block, run 15 is a 16-zero skip.
    ac: Option<Box<[u32; LOOK_SIZE]>>,
}

impl Table {
    pub fn new(counts: &[u8; 16], symbols: &[u8], ac: bool) -> Result<Self> {
        let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
        if total == 0 || total > 256 || symbols.len() < total {
            return Err(Error::Malformed("bad Huffman table size"));
        }
        let mut t = Table {
            look: [0; LOOK_SIZE],
            maxcode: [-1; 18],
            valoff: [0; 17],
            values: [0; 256],
            ac: None,
        };
        t.values[..total].copy_from_slice(&symbols[..total]);
        let mut code: u32 = 0;
        let mut index = 0usize;
        for len in 1..=16usize {
            let count = usize::from(counts[len - 1]);
            if count > 0 {
                t.valoff[len] = index as i32 - code as i32;
                for i in 0..count {
                    if len as u32 <= LOOK {
                        let shift = LOOK - len as u32;
                        let first = ((code + i as u32) << shift) as usize;
                        let entry = ((len as u16) << 8) | u16::from(t.values[index + i]);
                        t.look
                            .get_mut(first..first + (1 << shift))
                            .ok_or(Error::Malformed("oversubscribed Huffman table"))?
                            .fill(entry);
                    }
                }
                index += count;
                code += count as u32;
                if code > (1 << len) {
                    return Err(Error::Malformed("oversubscribed Huffman table"));
                }
                t.maxcode[len] = code as i32 - 1;
            }
            code <<= 1;
        }
        if ac {
            let mut fast = Box::new([0u32; LOOK_SIZE]);
            for (pattern, slot) in fast.iter_mut().enumerate() {
                let e = t.look[pattern];
                if e == 0 {
                    continue;
                }
                let len = u32::from(e >> 8);
                let rs = u32::from(e & 0xFF);
                let (run, size) = (rs >> 4, rs & 15);
                if size == 0 {
                    if rs == 0x00 {
                        *slot = len;
                    } else if rs == 0xF0 {
                        *slot = 15 << 8 | len;
                    }
                } else if len + size <= LOOK {
                    let bits = (pattern as u32 >> (LOOK - len - size)) & ((1 << size) - 1);
                    let value = extend(bits, size);
                    *slot = ((value as i16 as u16 as u32) << 16) | run << 8 | (len + size);
                }
            }
            t.ac = Some(fast);
        }
        Ok(t)
    }

    /// Decodes one symbol. The reader must have at least 16 bits buffered.
    #[inline(always)]
    pub fn symbol(&self, br: &mut BitReader) -> Result<u8> {
        let e = self.look[br.peek(LOOK) as usize & (LOOK_SIZE - 1)];
        if e != 0 {
            br.consume(u32::from(e >> 8));
            return Ok(e as u8);
        }
        let (len, symbol) = self.symbol_long(br.peek(16))?;
        br.consume(len);
        Ok(symbol)
    }

    /// Code length and symbol for a code longer than the lookahead; takes the bits, not the reader, so the reader stays in registers.
    #[cold]
    #[inline(never)]
    fn symbol_long(&self, bits: u32) -> Result<(u32, u8)> {
        for len in LOOK + 1..=16 {
            let code = (bits >> (16 - len)) as i32;
            if code <= self.maxcode[len as usize] {
                return Ok((len, self.values[(code + self.valoff[len as usize]) as usize & 255]));
            }
        }
        Err(Error::Malformed("invalid Huffman code"))
    }

    /// The lookahead table of packed AC entries; all zero for a DC table.
    #[inline(always)]
    pub fn fast_ac_table(&self) -> &[u32; LOOK_SIZE] {
        match &self.ac {
            Some(t) => t,
            None => &[0; LOOK_SIZE],
        }
    }
}

#[inline(always)]
pub fn extend(bits: u32, size: u32) -> i32 {
    let v = bits as i32;
    let negative = ((bits >> (size - 1)) ^ 1) as i32;
    v - negative * ((1 << size) - 1)
}
