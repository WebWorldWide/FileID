//! MSB-first bit reader over a slice; reads past the end return zero bits.

pub struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn seek(&mut self, pos: usize) {
        self.pos = pos;
    }

    pub fn len_bits(&self) -> usize {
        self.data.len() * 8
    }

    pub fn peek(&self, n: u32) -> u32 {
        debug_assert!(n <= 32);
        if n == 0 {
            return 0;
        }
        let byte = self.pos >> 3;
        let mut window = 0u64;
        for i in 0..5 {
            window = window << 8 | u64::from(self.data.get(byte + i).copied().unwrap_or(0));
        }
        let shift = 40 - (self.pos & 7) as u32 - n;
        ((window >> shift) & ((1u64 << n) - 1)) as u32
    }

    pub fn skip(&mut self, n: usize) {
        self.pos = self.pos.saturating_add(n);
    }

    pub fn get(&mut self, n: u32) -> u32 {
        let value = self.peek(n);
        self.pos = self.pos.saturating_add(n as usize);
        value
    }

    pub fn bit(&mut self) -> bool {
        self.get(1) == 1
    }
}
