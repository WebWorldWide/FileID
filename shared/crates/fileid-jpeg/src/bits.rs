//! MSB-first bit reader over entropy-coded JPEG data with 0xFF00 unstuffing.
//!
//! Running past a marker or the end of the data feeds zero bits and counts them, so the decode loops
//! never branch on end of data and a caller checks `overrun` once per row.
//!
//! Out-of-line paths take and return the reader by value: a call that borrows it would pin the bit buffer to the
//! stack, and every symbol in the hot loop would then round-trip through memory.

#[derive(Clone, Copy)]
pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    n: u32,
    pad: u32,
    ended: bool,
}

#[inline(always)]
fn has_ff(v: u64) -> bool {
    let x = !v;
    (x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080) != 0
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            buf: 0,
            n: 0,
            pad: 0,
            ended: false,
        }
    }

    #[inline(always)]
    pub fn refill(&mut self) {
        if self.n < 32 {
            self.fill();
        }
    }

    #[inline(always)]
    fn fill(&mut self) {
        if let Some(chunk) = self.data.get(self.pos..self.pos + 8) {
            let v = u64::from_be_bytes(chunk.try_into().unwrap());
            if !has_ff(v) {
                let take = (64 - self.n) / 8;
                self.buf |= v >> self.n;
                self.n += take * 8;
                self.pos += take as usize;
                return;
            }
        }
        *self = self.filled_slow();
    }

    #[cold]
    #[inline(never)]
    fn filled_slow(mut self) -> Self {
        while self.n <= 56 {
            let byte = if self.ended {
                None
            } else if let Some(&b) = self.data.get(self.pos) {
                if b == 0xFF {
                    let mut p = self.pos + 1;
                    while self.data.get(p) == Some(&0xFF) {
                        p += 1;
                    }
                    match self.data.get(p) {
                        Some(0) => {
                            self.pos = p + 1;
                            Some(0xFF)
                        }
                        Some(_) => {
                            self.pos = p - 1;
                            None
                        }
                        None => {
                            self.pos = self.data.len();
                            None
                        }
                    }
                } else {
                    self.pos += 1;
                    Some(b)
                }
            } else {
                None
            };
            match byte {
                Some(b) => self.buf |= u64::from(b) << (56 - self.n),
                None => {
                    self.ended = true;
                    self.pad += 8;
                }
            }
            self.n += 8;
        }
        self
    }

    /// The next `k` bits (0 to 32) without consuming them. Needs a prior `refill`.
    #[inline(always)]
    pub fn peek(&self, k: u32) -> u32 {
        ((self.buf >> (63 - k)) >> 1) as u32
    }

    #[inline(always)]
    pub fn consume(&mut self, k: u32) {
        self.buf <<= k;
        self.n -= k;
    }

    /// Takes `k` bits (0 to 32). Needs a prior `refill` with at least `k` bits available.
    #[inline(always)]
    pub fn take(&mut self, k: u32) -> u32 {
        let v = self.peek(k);
        self.consume(k);
        v
    }

    #[inline(always)]
    pub fn bit(&mut self) -> bool {
        self.refill();
        self.take(1) != 0
    }

    /// True once more bits were consumed than the entropy segment held.
    #[inline(always)]
    pub fn overrun(&self) -> bool {
        self.n < self.pad
    }

    /// Drops buffered bits and moves to the byte after the next restart marker.
    #[inline]
    pub fn restart(&mut self) -> bool {
        self.discard();
        match next_marker(self.data, self.pos) {
            Some((at, m)) if (0xD0..=0xD7).contains(&m) => {
                self.pos = at + 2;
                true
            }
            _ => false,
        }
    }

    /// Drops buffered bits and returns the offset of the next marker, or the data length.
    #[inline]
    pub fn finish(&mut self) -> usize {
        self.discard();
        next_marker(self.data, self.pos).map_or(self.data.len(), |(at, _)| at)
    }

    #[inline(always)]
    fn discard(&mut self) {
        self.buf = 0;
        self.n = 0;
        self.pad = 0;
        self.ended = false;
    }
}

fn next_marker(data: &[u8], from: usize) -> Option<(usize, u8)> {
    let mut i = from;
    while i + 1 < data.len() {
        if data[i] == 0xFF && data[i + 1] != 0 && data[i + 1] != 0xFF {
            return Some((i, data[i + 1]));
        }
        i += 1;
    }
    None
}

/// Offset of the next marker that ends entropy-coded data (restart markers and stuffed bytes do not), or the data length.
pub fn skip_entropy(data: &[u8], from: usize) -> usize {
    let mut i = from;
    while i + 1 < data.len() {
        if data[i] == 0xFF && data[i + 1] != 0 && data[i + 1] != 0xFF && !(0xD0..=0xD7).contains(&data[i + 1]) {
            return i;
        }
        i += 1;
    }
    data.len()
}
