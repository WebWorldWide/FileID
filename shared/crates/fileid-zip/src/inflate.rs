//! Deflate decoder (RFC 1951) that suspends between symbols, so it can run over a whole buffer or over a stream.
//!
//! Output goes into a caller buffer that doubles as the match window. The decoder stops when fewer than `MIN_ROOM`
//! bytes of output space remain, which lets the hot loop copy matches in eight-byte steps without per-byte bounds
//! logic, and when the input is too short to finish a symbol unless the caller says it is the last input.

use crate::Error;

pub(crate) const MIN_ROOM: usize = 258 + 32;
pub(crate) const WINDOW: usize = 32 * 1024;

const LIT_FAST_SIZE: usize = 1 << 11;
const DIST_FAST_SIZE: usize = 1 << 9;
const CODE_LENGTH_FAST_SIZE: usize = 1 << 7;
const HEADER_BITS: usize = 4096;

const KIND_SHIFT: u32 = 5;
const KIND_LITERAL: u32 = 0;
const KIND_LENGTH: u32 = 1;
const KIND_END: u32 = 2;
const KIND_BAD: u32 = 3;
/// Marks fast literal entries in `lit.fast` (and `LIT_ENTRIES[0..256]`) so `(entry as i32) < 0`
/// tests both "code fits in `FAST_BITS`" (non-zero length) and `KIND_LITERAL` in one check.
const FAST_LIT_BIT: u32 = 1 << 31;

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
];
const CODE_LENGTH_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

const LIT_ENTRIES: [u32; 288] = lit_entries();
const DIST_ENTRIES: [u32; 32] = dist_entries();
const CODE_LENGTH_ENTRIES: [u32; 19] = code_length_entries();

const fn lit_entries() -> [u32; 288] {
    let mut entries = [KIND_BAD << KIND_SHIFT; 288];
    let mut symbol = 0;
    while symbol < 256 {
        entries[symbol] = FAST_LIT_BIT | (KIND_LITERAL << KIND_SHIFT) | ((symbol as u32) << 16);
        symbol += 1;
    }
    entries[256] = KIND_END << KIND_SHIFT;
    let mut index = 0;
    while index < 29 {
        entries[257 + index] =
            (KIND_LENGTH << KIND_SHIFT) | ((LENGTH_EXTRA[index] as u32) << 8) | ((LENGTH_BASE[index] as u32) << 16);
        index += 1;
    }
    entries
}

const fn dist_entries() -> [u32; 32] {
    let mut entries = [KIND_BAD << KIND_SHIFT; 32];
    let mut index = 0;
    while index < 30 {
        entries[index] = ((DIST_EXTRA[index] as u32) << 8) | ((DIST_BASE[index] as u32) << 16);
        index += 1;
    }
    entries
}

const fn code_length_entries() -> [u32; 19] {
    let mut entries = [0; 19];
    let mut symbol = 0;
    while symbol < 19 {
        entries[symbol] = (symbol as u32) << 16;
        symbol += 1;
    }
    entries
}

fn bad(message: &'static str) -> Error {
    Error::Invalid(message)
}

struct Huffman<const SIZE: usize> {
    fast: Box<[u32; SIZE]>,
    count: [u16; 16],
    sorted: [u16; 288],
}

impl<const SIZE: usize> Huffman<SIZE> {
    const FAST_BITS: u32 = SIZE.trailing_zeros();

    fn new() -> Self {
        Self {
            fast: Box::new([0; SIZE]),
            count: [0; 16],
            sorted: [0; 288],
        }
    }

    fn build(&mut self, lengths: &[u8], entries: &[u32], single_code_may_be_incomplete: bool) -> Result<(), Error> {
        self.count = [0; 16];
        for &length in lengths {
            self.count[usize::from(length)] += 1;
        }
        self.count[0] = 0;
        let total: u32 = self.count.iter().map(|&n| u32::from(n)).sum();
        let mut left = 1i32;
        for &count in &self.count[1..] {
            left = (left << 1) - i32::from(count);
            if left < 0 {
                return Err(bad("oversubscribed Huffman code"));
            }
        }
        if left > 0 && !(single_code_may_be_incomplete && (total == 0 || (total == 1 && self.count[1] == 1))) {
            return Err(bad("incomplete Huffman code"));
        }

        let mut offsets = [0u16; 17];
        for length in 1..16 {
            offsets[length + 1] = offsets[length] + self.count[length];
        }
        for (symbol, &length) in lengths.iter().enumerate() {
            if length != 0 {
                let slot = &mut offsets[usize::from(length)];
                self.sorted[usize::from(*slot)] = symbol as u16;
                *slot += 1;
            }
        }

        self.fast.fill(0);
        let mut next_code = [0u32; 16];
        let mut code = 0u32;
        for (length, slot) in next_code.iter_mut().enumerate().skip(1) {
            code = (code + u32::from(self.count[length - 1])) << 1;
            *slot = code;
        }
        let mut next_code_by_length = next_code;
        let fast_size = SIZE;
        for (symbol, &length) in lengths.iter().enumerate() {
            let length = u32::from(length);
            if length == 0 {
                continue;
            }
            let code = next_code_by_length[length as usize];
            next_code_by_length[length as usize] += 1;
            if length <= Self::FAST_BITS {
                let reversed = (code.reverse_bits() >> (32 - length)) as usize;
                let entry = entries[symbol] | length;
                let step = 1usize << length;
                let mut index = reversed;
                while index < fast_size {
                    self.fast[index] = entry;
                    index += step;
                }
            }
        }
        Ok(())
    }

    #[inline(always)]
    fn lookup(&self, bits: u64) -> u32 {
        self.fast[(bits as usize) & (SIZE - 1)]
    }

    #[cold]
    fn decode_long(&self, mut bits: u64, entries: &[u32]) -> Option<u32> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for length in 1..16usize {
            code |= (bits & 1) as i32;
            bits >>= 1;
            let count = i32::from(self.count[length]);
            if code - count < first {
                let symbol = usize::from(self.sorted[(index + (code - first)) as usize]);
                return Some(entries[symbol] | length as u32);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    BlockHeader,
    Stored,
    Codes,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Status {
    NeedInput,
    NeedOutput,
    Done,
}

pub(crate) struct Inflater {
    phase: Phase,
    last_block: bool,
    hold: u64,
    hold_bits: u32,
    stored_left: usize,
    lit: Huffman<LIT_FAST_SIZE>,
    dist: Huffman<DIST_FAST_SIZE>,
    code_lengths: Huffman<CODE_LENGTH_FAST_SIZE>,
}

struct Bits<'a> {
    buf: u64,
    count: i32,
    input: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    #[inline(always)]
    fn refill(&mut self) {
        if let Some(word) = self.input.get(self.pos..self.pos + 8) {
            let word = u64::from_le_bytes([word[0], word[1], word[2], word[3], word[4], word[5], word[6], word[7]]);
            self.buf |= word << self.count;
            let take = (63 - self.count) >> 3;
            self.pos += take as usize;
            self.count += take * 8;
        } else {
            while self.count <= 56 && self.pos < self.input.len() {
                self.buf |= u64::from(self.input[self.pos]) << self.count;
                self.pos += 1;
                self.count += 8;
            }
        }
    }

    /// Precondition: `self.pos + 8 <= self.input.len()` and `0 <= self.count <= 63`.
    #[inline(always)]
    fn refill_fast(&mut self) {
        let word = u64::from_le_bytes(self.input[self.pos..self.pos + 8].try_into().unwrap());
        self.buf |= word << self.count;
        let take = (63 - self.count) >> 3;
        self.pos += take as usize;
        self.count += take * 8;
    }

    #[inline(always)]
    fn take(&mut self, bits: u32) -> u32 {
        let value = (self.buf & ((1u64 << bits) - 1)) as u32;
        self.buf >>= bits;
        self.count -= bits as i32;
        value
    }

    #[inline(always)]
    fn skip(&mut self, bits: u32) {
        self.buf >>= bits;
        self.count -= bits as i32;
    }

    fn need(&mut self, bits: i32) -> Result<(), Error> {
        self.refill();
        if self.count < bits {
            return Err(bad("deflate stream ends inside a block header"));
        }
        Ok(())
    }

    fn available_bits(&self) -> usize {
        self.count.max(0) as usize + 8 * (self.input.len() - self.pos)
    }
}

impl Inflater {
    pub(crate) fn new() -> Self {
        Self {
            phase: Phase::BlockHeader,
            last_block: false,
            hold: 0,
            hold_bits: 0,
            stored_left: 0,
            lit: Huffman::new(),
            dist: Huffman::new(),
            code_lengths: Huffman::new(),
        }
    }

    /// Decodes from `input` into `out[*out_pos..]`, returning how many input bytes were used and why it stopped.
    /// `last_input` says no more input follows `input`.
    // Inlined into `inflate_with` and its sink, the decode loop ran 14% more instructions on PNGs.
    #[inline(never)]
    pub(crate) fn run(
        &mut self,
        input: &[u8],
        last_input: bool,
        out: &mut [u8],
        out_pos: &mut usize,
    ) -> Result<(usize, Status), Error> {
        let mut bits = Bits {
            buf: self.hold,
            count: self.hold_bits as i32,
            input,
            pos: 0,
        };
        let status = self.step(&mut bits, last_input, out, out_pos)?;
        let whole_bytes = (bits.count / 8) as usize;
        let leftover = (bits.count % 8) as u32;
        self.hold = bits.buf & ((1u64 << leftover) - 1);
        self.hold_bits = leftover;
        Ok((bits.pos - whole_bytes, status))
    }

    fn step(
        &mut self,
        bits: &mut Bits,
        last_input: bool,
        out: &mut [u8],
        out_pos: &mut usize,
    ) -> Result<Status, Error> {
        loop {
            match self.phase {
                Phase::Done => return Ok(Status::Done),
                Phase::BlockHeader => {
                    if self.last_block {
                        self.phase = Phase::Done;
                        continue;
                    }
                    if !last_input && bits.available_bits() < HEADER_BITS {
                        return Ok(Status::NeedInput);
                    }
                    bits.need(3)?;
                    self.last_block = bits.take(1) == 1;
                    match bits.take(2) {
                        0 => self.start_stored(bits)?,
                        1 => self.start_fixed()?,
                        2 => self.start_dynamic(bits)?,
                        _ => return Err(bad("reserved deflate block type")),
                    }
                }
                Phase::Stored => {
                    let input = bits.input;
                    let available = input.len() - bits.pos;
                    let room = out.len() - *out_pos;
                    let count = self.stored_left.min(available).min(room);
                    out[*out_pos..*out_pos + count].copy_from_slice(&input[bits.pos..bits.pos + count]);
                    bits.pos += count;
                    *out_pos += count;
                    self.stored_left -= count;
                    if self.stored_left == 0 {
                        self.phase = Phase::BlockHeader;
                    } else if count == room {
                        return Ok(Status::NeedOutput);
                    } else if last_input {
                        return Err(bad("deflate stream ends inside a stored block"));
                    } else {
                        return Ok(Status::NeedInput);
                    }
                }
                Phase::Codes => match self.codes(bits, last_input, out, out_pos)? {
                    Some(status) => return Ok(status),
                    None => {
                        self.phase = Phase::BlockHeader;
                    }
                },
            }
        }
    }

    fn start_stored(&mut self, bits: &mut Bits) -> Result<(), Error> {
        let misaligned = (bits.count % 8) as u32;
        bits.skip(misaligned);
        bits.need(32)?;
        let length = bits.take(16);
        let complement = bits.take(16);
        if length != !complement & 0xFFFF {
            return Err(bad("stored block length does not match its complement"));
        }
        bits.pos -= (bits.count / 8) as usize;
        bits.count = 0;
        bits.buf = 0;
        self.stored_left = length as usize;
        self.phase = Phase::Stored;
        Ok(())
    }

    fn start_fixed(&mut self) -> Result<(), Error> {
        let mut lengths = [0u8; 288];
        lengths[..144].fill(8);
        lengths[144..256].fill(9);
        lengths[256..280].fill(7);
        lengths[280..].fill(8);
        self.lit.build(&lengths, &LIT_ENTRIES, false)?;
        self.dist.build(&[5u8; 32], &DIST_ENTRIES, false)?;
        self.phase = Phase::Codes;
        Ok(())
    }

    fn start_dynamic(&mut self, bits: &mut Bits) -> Result<(), Error> {
        bits.need(14)?;
        let literals = bits.take(5) as usize + 257;
        let distances = bits.take(5) as usize + 1;
        let code_length_count = bits.take(4) as usize + 4;
        if literals > 286 || distances > 30 {
            return Err(bad("too many deflate length or distance codes"));
        }
        let mut code_length_lengths = [0u8; 19];
        for &slot in &CODE_LENGTH_ORDER[..code_length_count] {
            bits.need(3)?;
            code_length_lengths[slot] = bits.take(3) as u8;
        }
        self.code_lengths
            .build(&code_length_lengths, &CODE_LENGTH_ENTRIES, false)?;

        let total = literals + distances;
        let mut lengths = [0u8; 286 + 30];
        let mut index = 0;
        while index < total {
            bits.refill();
            let entry = self.code_lengths.lookup(bits.buf);
            let used = entry & 31;
            if used == 0 {
                return Err(bad("invalid code length code"));
            }
            bits.skip(used);
            let symbol = entry >> 16;
            let (value, repeat) = match symbol {
                0..=15 => (symbol as u8, 1),
                16 => {
                    if index == 0 {
                        return Err(bad("deflate repeats a code length before any exists"));
                    }
                    (lengths[index - 1], 3 + bits.take(2) as usize)
                }
                17 => (0, 3 + bits.take(3) as usize),
                _ => (0, 11 + bits.take(7) as usize),
            };
            if bits.count < 0 {
                return Err(bad("deflate stream ends inside a block header"));
            }
            if index + repeat > total {
                return Err(bad("deflate code lengths overrun the block header"));
            }
            lengths[index..index + repeat].fill(value);
            index += repeat;
        }
        if lengths[256] == 0 {
            return Err(bad("deflate block has no end-of-block code"));
        }
        self.lit.build(&lengths[..literals], &LIT_ENTRIES, true)?;
        self.dist.build(&lengths[literals..total], &DIST_ENTRIES, true)?;
        self.phase = Phase::Codes;
        Ok(())
    }

    fn codes(
        &mut self,
        bits: &mut Bits,
        last_input: bool,
        out: &mut [u8],
        out_pos: &mut usize,
    ) -> Result<Option<Status>, Error> {
        const {
            assert!(Huffman::<LIT_FAST_SIZE>::FAST_BITS <= 12);
        }
        let mut pos = *out_pos;
        let result = 'blocks: loop {
            while pos + MIN_ROOM <= out.len() && bits.pos + 8 <= bits.input.len() {
                bits.refill_fast();
                let mut entry = self.lit.lookup(bits.buf);
                if (entry as i32) < 0 {
                    out[pos] = (entry >> 16) as u8;
                    pos += 1;
                    bits.skip(entry & 31);
                    entry = self.lit.lookup(bits.buf);
                    if (entry as i32) < 0 {
                        out[pos] = (entry >> 16) as u8;
                        pos += 1;
                        bits.skip(entry & 31);
                        entry = self.lit.lookup(bits.buf);
                        if (entry as i32) < 0 {
                            out[pos] = (entry >> 16) as u8;
                            pos += 1;
                            bits.skip(entry & 31);
                            entry = self.lit.lookup(bits.buf);
                            if (entry as i32) < 0 {
                                out[pos] = (entry >> 16) as u8;
                                pos += 1;
                                bits.skip(entry & 31);
                                continue;
                            }
                        }
                    }
                    // The loop exited after 1-3 fast literals with `entry` already peeked in `bits.buf`
                    // (at least 20 bits remained, covering `LIT_FAST_BITS <= 12`). Refill before long/match.
                    if bits.pos + 8 > bits.input.len() {
                        break;
                    }
                    bits.refill_fast();
                }
                pos = match self.dispatch_entry::<false>(bits, out, pos, entry)? {
                    Some(next) => next,
                    None => break 'blocks None,
                };
            }
            if pos + MIN_ROOM > out.len() {
                break Some(Status::NeedOutput);
            }
            bits.refill();
            if bits.count < 48 && !last_input {
                break Some(Status::NeedInput);
            }
            match self.symbol::<true>(bits, out, pos)? {
                Some(next) => pos = next,
                None => break None,
            }
        };
        *out_pos = pos;
        Ok(result)
    }

    /// Decodes one literal run or one match. With `CHECKED` the input may end inside the symbol, which is an error;
    /// without it the caller has guaranteed 56 bits. Returns the new output position, or `None` at the end of the block.
    #[inline(always)]
    fn symbol<const CHECKED: bool>(&self, bits: &mut Bits, out: &mut [u8], pos: usize) -> Result<Option<usize>, Error> {
        let entry = self.lit.lookup(bits.buf);
        self.dispatch_entry::<CHECKED>(bits, out, pos, entry)
    }

    #[inline(always)]
    fn dispatch_entry<const CHECKED: bool>(
        &self,
        bits: &mut Bits,
        out: &mut [u8],
        mut pos: usize,
        mut entry: u32,
    ) -> Result<Option<usize>, Error> {
        if entry & 31 == 0 {
            entry = self
                .lit
                .decode_long(bits.buf, &LIT_ENTRIES)
                .ok_or(bad("invalid literal or length code"))?;
        }
        bits.skip(entry & 31);
        match (entry >> KIND_SHIFT) & 3 {
            KIND_LITERAL => {
                out[pos] = (entry >> 16) as u8;
                pos += 1;
            }
            KIND_LENGTH => {
                let extra = (entry >> 8) & 15;
                let length = (entry >> 16) as usize + bits.take(extra) as usize;
                let mut dist_entry = self.dist.lookup(bits.buf);
                if dist_entry & 31 == 0 {
                    dist_entry = self
                        .dist
                        .decode_long(bits.buf, &DIST_ENTRIES)
                        .ok_or(bad("invalid distance code"))?;
                }
                bits.skip(dist_entry & 31);
                if (dist_entry >> KIND_SHIFT) & 3 == KIND_BAD {
                    return Err(bad("invalid distance symbol"));
                }
                let distance = (dist_entry >> 16) as usize + bits.take((dist_entry >> 8) & 15) as usize;
                if CHECKED && bits.count < 0 {
                    return Err(bad("deflate stream is truncated"));
                }
                if distance > pos {
                    return Err(bad("deflate distance reaches before the start of the output"));
                }
                copy_match(out, pos, distance, length);
                pos += length;
            }
            KIND_END => {
                if CHECKED && bits.count < 0 {
                    return Err(bad("deflate stream is truncated"));
                }
                return Ok(None);
            }
            _ => return Err(bad("invalid literal or length symbol")),
        }
        if CHECKED && bits.count < 0 {
            return Err(bad("deflate stream is truncated"));
        }
        Ok(Some(pos))
    }
}

#[inline(always)]
fn copy_match(out: &mut [u8], pos: usize, distance: usize, length: usize) {
    let source = pos - distance;
    if distance >= 16 {
        let chunk: [u8; 16] = out[source..source + 16].try_into().unwrap();
        out[pos..pos + 16].copy_from_slice(&chunk);
        let mut from = source + 16;
        let mut to = pos + 16;
        let end = pos + length;
        while to < end {
            let chunk: [u8; 16] = out[from..from + 16].try_into().unwrap();
            out[to..to + 16].copy_from_slice(&chunk);
            from += 16;
            to += 16;
        }
    } else if distance >= 8 {
        let chunk: [u8; 8] = out[source..source + 8].try_into().unwrap();
        out[pos..pos + 8].copy_from_slice(&chunk);
        let mut from = source + 8;
        let mut to = pos + 8;
        let end = pos + length;
        while to < end {
            let chunk: [u8; 8] = out[from..from + 8].try_into().unwrap();
            out[to..to + 8].copy_from_slice(&chunk);
            from += 8;
            to += 8;
        }
    } else if distance == 1 {
        let byte = out[source];
        out[pos..pos + length].fill(byte);
    } else {
        let mut pattern = [0u8; 16];
        for (index, slot) in pattern.iter_mut().enumerate() {
            *slot = out[source + index % distance];
        }
        let period = 16 - 16 % distance;
        let mut to = pos;
        let end = pos + length;
        while to < end {
            out[to..to + 16].copy_from_slice(&pattern);
            to += period;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn payload(kind: usize, len: usize, rng: &mut Rng) -> Vec<u8> {
        match kind % 4 {
            0 => (0..len).map(|_| rng.next() as u8).collect(),
            1 => vec![b'x'; len],
            2 => {
                let words: [&[u8]; 6] = [b"<w:t>", b"hello ", b"world ", b"</w:t>", b"zip ", b"\n"];
                let mut out = Vec::new();
                while out.len() < len {
                    out.extend_from_slice(words[rng.below(words.len())]);
                }
                out.truncate(len);
                out
            }
            _ => (0..len).map(|i| (i * i % 253) as u8).collect(),
        }
    }

    fn reference(stream: &[u8]) -> Option<Vec<u8>> {
        let mut decompress = flate2::Decompress::new(false);
        let mut out = Vec::with_capacity(stream.len() * 4 + 1024);
        loop {
            let consumed = decompress.total_in() as usize;
            let produced_before = out.len();
            match decompress
                .decompress_vec(&stream[consumed..], &mut out, flate2::FlushDecompress::Finish)
                .ok()?
            {
                flate2::Status::StreamEnd => return Some(out),
                _ => {
                    let progressed = decompress.total_in() as usize != consumed || out.len() != produced_before;
                    if !progressed && out.len() < out.capacity() {
                        return None;
                    }
                    if out.len() > 1 << 26 {
                        return None;
                    }
                    out.reserve(out.len() + 4096);
                }
            }
        }
    }

    /// Feeds `chunk` input bytes at a time and sizes the output window to `window`, the way a stream reader does.
    fn drive(stream: &[u8], chunk: usize, window: usize, limit: usize) -> Result<Vec<u8>, Error> {
        let mut inflater = Inflater::new();
        let mut produced_all = Vec::new();
        let mut buffer = vec![0u8; window.max(MIN_ROOM + WINDOW)];
        let mut out_pos = 0;
        let mut handed = 0;
        let mut input = Vec::new();
        let mut fed = 0;
        loop {
            if out_pos + MIN_ROOM > buffer.len() {
                let keep = out_pos.min(WINDOW);
                buffer.copy_within(out_pos - keep..out_pos, 0);
                out_pos = keep;
                handed = keep;
            }
            let last = fed >= stream.len();
            let (used, status) = inflater.run(&input, last, &mut buffer, &mut out_pos)?;
            input.drain(..used);
            produced_all.extend_from_slice(&buffer[handed..out_pos]);
            handed = out_pos;
            if produced_all.len() > limit {
                return Err(Error::TooLarge("limit"));
            }
            match status {
                Status::Done => return Ok(produced_all),
                Status::NeedOutput => {}
                Status::NeedInput => {
                    if last {
                        return Err(bad("unexpected end"));
                    }
                    let end = (fed + chunk).min(stream.len());
                    input.extend_from_slice(&stream[fed..end]);
                    fed = end;
                }
            }
        }
    }

    fn encode(data: &[u8], level: u32) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::new(level));
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn decodes_what_zlib_produces_at_every_level_and_size() {
        let mut rng = Rng(7);
        for level in 0..=9 {
            for &size in &[0usize, 1, 5, 300, 5_000, 70_000, 300_000] {
                for kind in 0..4 {
                    let data = payload(kind, size, &mut rng);
                    let stream = encode(&data, level);
                    let whole = drive(&stream, stream.len().max(1), 1 << 21, usize::MAX).unwrap();
                    assert!(whole == data, "level {level} size {size} kind {kind}");
                }
            }
        }
    }

    #[test]
    fn decoding_survives_arbitrary_input_and_output_chunking() {
        let mut rng = Rng(99);
        for kind in 0..4 {
            let data = payload(kind, 150_000, &mut rng);
            for level in [1, 6, 9] {
                let stream = encode(&data, level);
                for (chunk, window) in [(1, 1), (3, 1000), (17, 40_000), (4096, 70_000), (100_000, 1 << 20)] {
                    let got = drive(&stream, chunk, window, usize::MAX).unwrap();
                    assert!(got == data, "kind {kind} level {level} chunk {chunk} window {window}");
                }
            }
        }
    }

    #[test]
    fn corrupted_streams_agree_with_zlib() {
        let mut rng = Rng(2024);
        let mut agree_ok = 0;
        let mut agree_err = 0;
        let rounds: usize = std::env::var("FILEID_ZIP_FUZZ_ROUNDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(6000);
        for round in 0..rounds {
            let size = 20 + rng.below(30_000);
            let data = payload(rng.below(4), size, &mut rng);
            let mut stream = encode(&data, rng.below(10) as u32);
            for _ in 0..(1 + rng.below(4)) {
                match rng.below(5) {
                    0 => {
                        let at = rng.below(stream.len());
                        stream[at] ^= 1 << rng.below(8);
                    }
                    1 => {
                        let at = rng.below(stream.len());
                        stream[at] = rng.next() as u8;
                    }
                    2 => {
                        let cut = rng.below(stream.len());
                        stream.truncate(cut.max(1));
                    }
                    3 => {
                        let at = rng.below(stream.len());
                        stream.insert(at, rng.next() as u8);
                    }
                    _ => {
                        let at = rng.below(stream.len().min(40));
                        stream[at] = rng.next() as u8;
                    }
                }
            }
            let ours = drive(&stream, 1 + rng.below(50), 1 << 20, 1 << 26);
            match (reference(&stream), ours) {
                (Some(want), Ok(got)) => {
                    assert!(want == got, "round {round}: both decode but bytes differ");
                    agree_ok += 1;
                }
                (None, Err(_)) => agree_err += 1,
                (Some(want), Err(error)) => {
                    panic!("round {round}: zlib decodes {} bytes, we fail: {error}", want.len())
                }
                (None, Ok(got)) => panic!("round {round}: zlib rejects, we decode {} bytes", got.len()),
            }
        }
        assert!(agree_ok > 100 && agree_err > 100, "ok {agree_ok} err {agree_err}");
    }

    #[test]
    fn streamed_output_matches_whole_output_at_every_limit() {
        let mut rng = Rng(31);
        for round in 0..400 {
            let size = [0, 1, 300, 70_000, 300_000, 900_000][round % 6] + rng.below(5000);
            let data = payload(rng.below(4), size, &mut rng);
            let mut stream = encode(&data, rng.below(10) as u32);
            if round % 3 == 2 && !stream.is_empty() {
                let at = rng.below(stream.len());
                stream[at] ^= 1 << rng.below(8);
            }
            let limits = [size, size.saturating_sub(1), size / 2, size + 1, 0, 290_000, 1 << 30];
            for limit in limits {
                let whole = crate::inflate(&stream, limit);
                let mut streamed = Vec::new();
                let hold = [0, 1, 40_000, usize::MAX][round % 4];
                let finished = crate::inflate_with(&stream, limit, hold, &mut |buffer, base, ready| {
                    let seen = streamed.len() - base;
                    streamed.extend_from_slice(&buffer[seen..ready]);
                    buffer[..ready].fill(0xA5);
                    base + ready - hold.min(ready) / 2
                });
                match (whole, finished) {
                    (Ok((want, want_finished)), Ok((_, got_finished))) => {
                        assert!(
                            want == streamed && want_finished == got_finished,
                            "round {round} limit {limit}"
                        );
                    }
                    (Err(want), Err(got)) => {
                        assert_eq!(want.to_string(), got.to_string(), "round {round} limit {limit}")
                    }
                    (want, got) => panic!(
                        "round {round} limit {limit}: {:?} against {got:?}",
                        want.map(|(_, f)| f)
                    ),
                }
            }
        }
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut rng = Rng(5);
        for _ in 0..20_000 {
            let len = 1 + rng.below(400);
            let stream: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
            let ours = drive(&stream, 1 + rng.below(30), 1 << 17, 1 << 24);
            match (reference(&stream), ours) {
                (Some(want), Ok(got)) => assert!(want == got),
                (None, Err(_)) => {}
                (Some(_), Err(error)) => panic!("zlib accepts random stream, we refuse: {error}"),
                (None, Ok(_)) => panic!("zlib refuses random stream, we accept"),
            }
        }
    }
}
