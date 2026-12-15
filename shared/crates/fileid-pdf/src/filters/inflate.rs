//! RFC 1950 / RFC 1951 decompression, written from the specifications.

use std::sync::OnceLock;

use crate::error::{PdfError, Result};

#[derive(Debug, PartialEq, Eq)]
pub struct Inflated {
    pub data: Vec<u8>,
    /// False when the stream was truncated or corrupt; `data` then holds what decoded cleanly.
    pub complete: bool,
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

const ROOT_BITS: u32 = 9;
const SUBTABLE_FLAG: u32 = 1 << 31;

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            count: 0,
        }
    }

    #[inline(always)]
    fn refill(&mut self) {
        if self.count <= 56 {
            if let Some(chunk) = self.data.get(self.pos..self.pos + 8) {
                let word = u64::from_le_bytes(chunk.try_into().unwrap());
                self.buf |= word << self.count;
                let bytes = (64 - self.count) >> 3;
                self.pos += bytes as usize;
                self.count += bytes * 8;
                if self.count < 64 {
                    self.buf &= (1u64 << self.count) - 1;
                }
            } else {
                while self.count <= 56 {
                    let Some(&b) = self.data.get(self.pos) else {
                        break;
                    };
                    self.buf |= u64::from(b) << self.count;
                    self.count += 8;
                    self.pos += 1;
                }
            }
        }
    }

    #[inline(always)]
    fn take(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        if self.count < n {
            self.refill();
            if self.count < n {
                return None;
            }
        }
        let value = (self.buf & ((1u64 << n) - 1)) as u32;
        self.buf >>= n;
        self.count -= n;
        Some(value)
    }

    fn align_to_byte(&mut self) {
        let drop = self.count % 8;
        self.buf >>= drop;
        self.count -= drop;
    }
}

struct Huffman {
    root: Vec<u32>,
    sub: Vec<u32>,
    root_bits: u32,
    max_len: u32,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Option<Self> {
        let max_len = u32::from(lengths.iter().copied().max().unwrap_or(0));
        if max_len == 0 {
            return Some(Self {
                root: Vec::new(),
                sub: Vec::new(),
                root_bits: 0,
                max_len: 0,
            });
        }
        if max_len > 15 {
            return None;
        }
        let mut counts = [0u32; 16];
        for &l in lengths {
            counts[usize::from(l)] += 1;
        }
        counts[0] = 0;
        let mut left = 1i32;
        for &count in &counts[1..] {
            left = left * 2 - count as i32;
            if left < 0 {
                return None;
            }
        }
        let mut next_code = [0u32; 16];
        let mut code = 0u32;
        for bits in 1..16 {
            code = (code + counts[bits - 1]) << 1;
            next_code[bits] = code;
        }

        let root_bits = max_len.min(ROOT_BITS);
        let mut root = vec![0u32; 1 << root_bits];
        let mut sub = Vec::new();
        if max_len > root_bits {
            let mut sub_max_len = [0u8; 1 << ROOT_BITS];
            let mut code_cursor = next_code;
            for &len in lengths {
                if u32::from(len) > root_bits {
                    let len_usize = usize::from(len);
                    let code = code_cursor[len_usize];
                    code_cursor[len_usize] += 1;
                    let reversed = code.reverse_bits() >> (32 - u32::from(len));
                    let root_idx = (reversed & ((1u32 << root_bits) - 1)) as usize;
                    sub_max_len[root_idx] = sub_max_len[root_idx].max(len);
                }
            }
            for (root_idx, &sub_max) in sub_max_len[..root.len()].iter().enumerate() {
                if sub_max > 0 {
                    let sub_bits = u32::from(sub_max) - root_bits;
                    let offset = sub.len();
                    sub.resize(offset + (1usize << sub_bits), 0);
                    root[root_idx] = SUBTABLE_FLAG | ((offset as u32) << 4) | sub_bits;
                }
            }
        }

        for (symbol, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let len = u32::from(len);
            let code = next_code[len as usize];
            next_code[len as usize] += 1;
            let reversed = code.reverse_bits() >> (32 - len);
            if len <= root_bits {
                let entry = ((symbol as u32) << 4) | len;
                let step = 1usize << len;
                let mut slot = reversed as usize;
                while slot < root.len() {
                    root[slot] = entry;
                    slot += step;
                }
            } else {
                let root_idx = (reversed & ((1u32 << root_bits) - 1)) as usize;
                let root_entry = root[root_idx];
                let offset = ((root_entry & !SUBTABLE_FLAG) >> 4) as usize;
                let sub_bits = root_entry & 15;
                let sub_len = len - root_bits;
                let sub_code = (reversed >> root_bits) as usize;
                let entry = ((symbol as u32) << 4) | sub_len;
                let step = 1usize << sub_len;
                let end = offset + (1usize << sub_bits);
                let mut slot = offset + sub_code;
                while slot < end {
                    sub[slot] = entry;
                    slot += step;
                }
            }
        }
        Some(Self {
            root,
            sub,
            root_bits,
            max_len,
        })
    }

    #[inline(always)]
    fn decode(&self, bits: &mut Bits<'_>) -> Option<u32> {
        if self.max_len == 0 {
            return None;
        }
        if bits.count < self.max_len {
            bits.refill();
        }
        let index = (bits.buf & ((1u64 << self.root_bits) - 1)) as usize;
        let entry = *self.root.get(index)?;
        if entry & SUBTABLE_FLAG == 0 {
            let len = entry & 15;
            if len == 0 || len > bits.count {
                return None;
            }
            bits.buf >>= len;
            bits.count -= len;
            Some(entry >> 4)
        } else {
            if bits.count <= self.root_bits {
                return None;
            }
            let sub_bits = entry & 15;
            let offset = ((entry & !SUBTABLE_FLAG) >> 4) as usize;
            let sub_idx = ((bits.buf >> self.root_bits) & ((1u64 << sub_bits) - 1)) as usize;
            let sub_entry = *self.sub.get(offset + sub_idx)?;
            let sub_len = sub_entry & 15;
            let total_len = self.root_bits + sub_len;
            if sub_len == 0 || total_len > bits.count {
                return None;
            }
            bits.buf >>= total_len;
            bits.count -= total_len;
            Some(sub_entry >> 4)
        }
    }
}

fn fixed_tables() -> &'static (Huffman, Huffman) {
    static FIXED: OnceLock<(Huffman, Huffman)> = OnceLock::new();
    FIXED.get_or_init(|| {
        let mut lit = [8u8; 288];
        lit[144..256].fill(9);
        lit[256..280].fill(7);
        let lit = Huffman::new(&lit).expect("fixed literal lengths are complete");
        let dist = Huffman::new(&[5u8; 30]).expect("fixed distance lengths are valid");
        (lit, dist)
    })
}

fn dynamic_tables(bits: &mut Bits<'_>) -> Option<(Huffman, Huffman)> {
    let hlit = bits.take(5)? as usize + 257;
    let hdist = bits.take(5)? as usize + 1;
    let hclen = bits.take(4)? as usize + 4;
    let mut code_lengths = [0u8; 19];
    for &slot in CODE_LENGTH_ORDER.iter().take(hclen) {
        code_lengths[slot] = bits.take(3)? as u8;
    }
    let code_table = Huffman::new(&code_lengths)?;
    let mut lengths = vec![0u8; hlit + hdist];
    let mut i = 0;
    while i < lengths.len() {
        let symbol = code_table.decode(bits)?;
        let (value, repeat) = match symbol {
            0..=15 => (symbol as u8, 1),
            16 => (*lengths.get(i.checked_sub(1)?)?, 3 + bits.take(2)? as usize),
            17 => (0, 3 + bits.take(3)? as usize),
            _ => (0, 11 + bits.take(7)? as usize),
        };
        let end = i + repeat;
        if end > lengths.len() {
            return None;
        }
        lengths[i..end].fill(value);
        i = end;
    }
    if lengths[256] == 0 {
        return None;
    }
    Some((
        Huffman::new(&lengths[..hlit])?,
        Huffman::new(&lengths[hlit..])?,
    ))
}

fn has_zlib_header(data: &[u8]) -> bool {
    match data {
        [cmf, flg, ..] => cmf & 0x0F == 8 && (u32::from(*cmf) * 256 + u32::from(*flg)) % 31 == 0,
        _ => false,
    }
}

/// Inflates a zlib or raw deflate stream. Only exceeding `max_out` is an error; damage ends decoding early.
pub fn inflate(input: &[u8], max_out: usize) -> Result<Inflated> {
    let body = if has_zlib_header(input) {
        let preset_dictionary = input[1] & 0x20 != 0;
        if preset_dictionary {
            return Err(PdfError::Unsupported("zlib preset dictionary"));
        }
        &input[2..]
    } else {
        input
    };
    let mut bits = Bits::new(body);
    let mut out: Vec<u8> =
        Vec::with_capacity(body.len().saturating_mul(3).min(max_out).min(1 << 24));
    let complete = run_blocks(&mut bits, &mut out, max_out)?;
    Ok(Inflated {
        data: out,
        complete,
    })
}

fn run_blocks(bits: &mut Bits<'_>, out: &mut Vec<u8>, max_out: usize) -> Result<bool> {
    loop {
        let Some(header) = bits.take(3) else {
            return Ok(false);
        };
        let finished = header & 1 == 1;
        let ok = match header >> 1 {
            0 => stored_block(bits, out, max_out)?,
            1 => {
                let (lit, dist) = fixed_tables();
                compressed_block(bits, out, lit, dist, max_out)?
            }
            2 => match dynamic_tables(bits) {
                Some((lit, dist)) => compressed_block(bits, out, &lit, &dist, max_out)?,
                None => false,
            },
            _ => false,
        };
        if !ok {
            return Ok(false);
        }
        if finished {
            return Ok(true);
        }
    }
}

fn stored_block(bits: &mut Bits<'_>, out: &mut Vec<u8>, max_out: usize) -> Result<bool> {
    bits.align_to_byte();
    let (Some(len), Some(nlen)) = (bits.take(16), bits.take(16)) else {
        return Ok(false);
    };
    if len != !nlen & 0xFFFF {
        return Ok(false);
    }
    let len = len as usize;
    if len > max_out.saturating_sub(out.len()) {
        return Err(PdfError::LimitExceeded("inflate output"));
    }
    out.reserve(len);
    let mut remaining = len;
    while remaining > 0 && bits.count >= 8 {
        out.push(bits.buf as u8);
        bits.buf >>= 8;
        bits.count -= 8;
        remaining -= 1;
    }
    if remaining > 0 {
        let avail = bits.data.len().saturating_sub(bits.pos);
        let take = remaining.min(avail);
        out.extend_from_slice(&bits.data[bits.pos..bits.pos + take]);
        bits.pos += take;
        if take < remaining {
            return Ok(false);
        }
    }
    Ok(true)
}

fn compressed_block(
    bits: &mut Bits<'_>,
    out: &mut Vec<u8>,
    lit: &Huffman,
    dist: &Huffman,
    max_out: usize,
) -> Result<bool> {
    loop {
        let Some(symbol) = lit.decode(bits) else {
            return Ok(false);
        };
        match symbol {
            0..=255 => {
                if out.len() >= max_out {
                    return Err(PdfError::LimitExceeded("inflate output"));
                }
                out.push(symbol as u8);
            }
            256 => return Ok(true),
            257..=285 => {
                let slot = (symbol - 257) as usize;
                let Some(extra) = bits.take(u32::from(LENGTH_EXTRA[slot])) else {
                    return Ok(false);
                };
                let length = usize::from(LENGTH_BASE[slot]) + extra as usize;
                let Some(dist_symbol) = dist.decode(bits).filter(|&s| s < 30) else {
                    return Ok(false);
                };
                let Some(extra) = bits.take(u32::from(DIST_EXTRA[dist_symbol as usize])) else {
                    return Ok(false);
                };
                let distance = usize::from(DIST_BASE[dist_symbol as usize]) + extra as usize;
                if distance > out.len() {
                    return Ok(false);
                }
                if out.len() + length > max_out {
                    return Err(PdfError::LimitExceeded("inflate output"));
                }
                copy_match(out, distance, length);
            }
            _ => return Ok(false),
        }
    }
}

fn copy_match(out: &mut Vec<u8>, distance: usize, length: usize) {
    let start = out.len() - distance;
    if distance >= length {
        out.extend_from_within(start..start + length);
    } else if distance == 1 {
        let byte = out[start];
        out.resize(out.len() + length, byte);
    } else {
        out.reserve(length);
        let mut remaining = length;
        let mut avail = distance;
        while remaining > 0 {
            let take = remaining.min(avail);
            out.extend_from_within(start..start + take);
            remaining -= take;
            avail += take;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniz_oxide::deflate::{compress_to_vec, compress_to_vec_zlib};

    const CAP: usize = 64 << 20;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    fn structured(rng: &mut Rng, len: usize) -> Vec<u8> {
        let words: [&[u8]; 6] = [
            b"the ",
            b"quick ",
            b"BT /F1 12 Tf ",
            b"(Hello) Tj ",
            b"0 0 1 rg ",
            b"\n",
        ];
        let mut out = Vec::new();
        while out.len() < len {
            out.extend_from_slice(words[(rng.next() % 6) as usize]);
        }
        out.truncate(len);
        out
    }

    #[test]
    fn matches_miniz_on_random_data_at_every_level() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for level in [0u8, 1, 6, 9] {
            for len in [0usize, 1, 7, 300, 5_000, 70_000] {
                let data: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
                let packed = compress_to_vec_zlib(&data, level);
                let got = inflate(&packed, CAP).unwrap();
                assert!(got.complete, "level {level} len {len}");
                assert_eq!(got.data, data, "level {level} len {len}");
            }
        }
    }

    #[test]
    fn matches_miniz_on_structured_data_with_raw_deflate() {
        let mut rng = Rng(42);
        for level in [1u8, 6, 9] {
            for len in [100usize, 4_000, 200_000] {
                let data = structured(&mut rng, len);
                let got = inflate(&compress_to_vec(&data, level), CAP).unwrap();
                assert!(got.complete);
                assert_eq!(got.data, data);
            }
        }
    }

    #[test]
    fn long_runs_use_overlapping_matches() {
        let data = vec![b'a'; 100_000];
        let got = inflate(&compress_to_vec_zlib(&data, 9), CAP).unwrap();
        assert_eq!(got.data, data);
    }

    #[test]
    fn truncated_stream_returns_the_decoded_prefix() {
        let mut rng = Rng(7);
        let data = structured(&mut rng, 50_000);
        let packed = compress_to_vec_zlib(&data, 6);
        let got = inflate(&packed[..packed.len() / 2], CAP).unwrap();
        assert!(!got.complete);
        assert!(!got.data.is_empty());
        assert!(data.starts_with(&got.data));
    }

    #[test]
    fn corrupt_data_never_panics() {
        let mut rng = Rng(99);
        let data = structured(&mut rng, 10_000);
        let packed = compress_to_vec_zlib(&data, 6);
        for _ in 0..2_000 {
            let mut bad = packed.clone();
            for _ in 0..3 {
                let i = (rng.next() as usize) % bad.len();
                bad[i] = rng.next() as u8;
            }
            let _ = inflate(&bad, CAP);
        }
    }

    #[test]
    fn output_cap_stops_a_bomb() {
        let bomb = compress_to_vec_zlib(&vec![0u8; 10_000_000], 9);
        assert!(bomb.len() < 20_000);
        assert_eq!(
            inflate(&bomb, 1 << 20),
            Err(PdfError::LimitExceeded("inflate output"))
        );
    }

    #[test]
    fn stored_block_and_empty_input() {
        let packed = [
            0x78, 0x01, 0x01, 0x03, 0x00, 0xFC, 0xFF, b'a', b'b', b'c', 0, 0, 0, 0,
        ];
        assert_eq!(inflate(&packed, CAP).unwrap().data, b"abc");
        assert!(!inflate(&[], CAP).unwrap().complete);
    }

    #[test]
    fn two_level_huffman_handles_long_codes_and_truncation() {
        // Skewed frequencies force a 15-bit code (> ROOT_BITS=9), exercising subtable allocation & lookup.
        let mut lengths = [0u8; 16];
        for (i, slot) in lengths.iter_mut().enumerate().take(15) {
            *slot = (i + 1) as u8;
        }
        lengths[15] = 15;
        let tree = Huffman::new(&lengths).expect("valid 15-bit complete tree");
        // Symbol 15 has code 111111111111111 (15 ones, reversed still 15 ones).
        let mut bits = Bits::new(&[0xFF, 0x7F]);
        assert_eq!(tree.decode(&mut bits), Some(15));
        assert_eq!(bits.count, 1);

        // Truncated to 10 bits: decoding an 11-bit symbol must fail cleanly, while a 2-bit symbol succeeds.
        let mut truncated = Bits {
            data: &[],
            pos: 0,
            buf: 0x03FF,
            count: 10,
        };
        assert_eq!(tree.decode(&mut truncated), None);
        let mut truncated_byte = Bits::new(&[0xFF]);
        assert_eq!(tree.decode(&mut truncated_byte), None);
        let mut short_sym = Bits::new(&[0b01]); // symbol 1 has 2-bit code 0b10 -> reversed 0b01
        assert_eq!(tree.decode(&mut short_sym), Some(1));
    }

    #[test]
    fn mixed_stored_fixed_and_dynamic_blocks_round_trip() {
        // Block 1 (not final, stored): "hi"
        // Block 2 (not final, fixed):  literal '!' + EOB (0b0000000)
        // Block 3 (final, dynamic):    compress_to_vec payload
        let mut stream = Vec::new();
        // Stored block: BFINAL=0, BTYPE=00 -> 0x00, LEN=2, NLEN=!2
        stream.extend_from_slice(&[0x00, 0x02, 0x00, 0xFD, 0xFF, b'h', b'i']);
        // Fixed block: BFINAL=0, BTYPE=01 (LSB first: 010) + '!' (33 -> 00110000 + 33 = 01010001 rev=10001010) + EOB (0000000)
        // Let's write bits carefully LSB-first:
        // header: 0, 1, 0
        // literal 33 (8-bit code = 0x30 + 33 = 0x51 = 0b0101_0001 -> MSB-first 01010001 -> LSB-first 1,0,0,0,1,0,1,0)
        // EOB 256 (7-bit code = 0b000_0000)
        // Total = 18 bits:
        // byte0: 0,1,0, 1,0,0,0,1 -> 0b1000_1010 = 0x8A
        // byte1: 0,1,0, 0,0,0,0,0 -> 0b0000_0010 = 0x02
        // byte2: 0,0 + 6 zero pad bits -> 0x00 (note: next dynamic block starts after EOB; we'll append dynamic block bit-aligned or start byte0 with fixed final? Instead test dynamic block separately and stored+fixed combined!)
        // Wait: pack dynamic block's raw deflate right after fixed EOB at bit offset 18 (bit 2 of byte2), OR make fixed block non-final and let dynamic block sit in a 2nd deflate stream? No, we can shift dynamic block by 2 bits!
        let dyn_data = b"aaaaabbbbbcccccdddddeeeeefffff0123456789repeated repeated repeated ";
        let dyn_raw = compress_to_vec(dyn_data, 6);
        // Byte-align the fixed block's tail by using stored block after fixed? No, stored block byte-aligns!
        // Fixed block (non-final) + Stored block (non-final, len=0) + Dynamic block (final)!
        // After fixed EOB at bit 18 (bit 2 of byte2), stored header (BFINAL=0, BTYPE=00 = 3 zero bits) lands at bits 2..5 of byte2, and `align_to_byte()` skips bits 5..8!
        stream.extend_from_slice(&[0x52, 0x04, 0x00, 0x00, 0x00, 0xFF, 0xFF]);
        stream.extend_from_slice(&dyn_raw);

        let got = inflate(&stream, CAP).unwrap();
        assert!(got.complete);
        let mut expected = b"hi!".to_vec();
        expected.extend_from_slice(dyn_data);
        assert_eq!(got.data, expected);
    }

    #[test]
    fn malformed_headers_lengths_and_incomplete_trees_fail_cleanly() {
        // Oversubscribed Huffman tree
        assert!(Huffman::new(&[1, 1, 1]).is_none());
        // Invalid code length > 15
        assert!(Huffman::new(&[16]).is_none());
        // Incomplete tree hitting unassigned code returns None without panicking
        let incomplete = Huffman::new(&[2, 0, 2]).unwrap(); // codes 00, 01 assigned; 10, 11 unassigned
        let mut bits = Bits::new(&[0b11]);
        assert_eq!(incomplete.decode(&mut bits), None);
        // Reserved block type 3
        assert!(!inflate(&[0b0000_0111], CAP).unwrap().complete);
        // Stored block NLEN mismatch
        assert!(
            !inflate(&[0x01, 0x03, 0x00, 0x00, 0x00, b'a', b'b', b'c'], CAP)
                .unwrap()
                .complete
        );
        // Truncated stored block returns partial prefix and complete=false
        let trunc_stored = inflate(&[0x01, 0x05, 0x00, 0xFA, 0xFF, b'a', b'b'], CAP).unwrap();
        assert!(!trunc_stored.complete);
        assert_eq!(trunc_stored.data, b"ab");
        // Short sizes across zlib/raw boundary (0..=17 bytes)
        for len in 0..=17 {
            let src: Vec<u8> = (0..len).map(|i| (i * 17 + 3) as u8).collect();
            let got = inflate(&compress_to_vec_zlib(&src, 6), CAP).unwrap();
            assert!(got.complete);
            assert_eq!(got.data, src);
        }
    }
}
