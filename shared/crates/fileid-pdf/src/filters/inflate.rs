//! RFC 1950 / RFC 1951 decompression, written from the specifications.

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

    fn refill(&mut self) {
        while self.count <= 56 {
            let Some(&b) = self.data.get(self.pos) else {
                break;
            };
            self.buf |= u64::from(b) << self.count;
            self.count += 8;
            self.pos += 1;
        }
    }

    fn take(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        self.refill();
        if self.count < n {
            return None;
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
    table: Vec<u32>,
    max_len: u32,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Option<Self> {
        let max_len = u32::from(lengths.iter().copied().max().unwrap_or(0));
        if max_len == 0 {
            return Some(Self {
                table: Vec::new(),
                max_len: 0,
            });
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
        let mut table = vec![0u32; 1 << max_len];
        for (symbol, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let len = u32::from(len);
            let code = next_code[len as usize];
            next_code[len as usize] += 1;
            let reversed = code.reverse_bits() >> (32 - len);
            let entry = ((symbol as u32) << 4) | len;
            let mut slot = reversed as usize;
            while slot < table.len() {
                table[slot] = entry;
                slot += 1 << len;
            }
        }
        Some(Self { table, max_len })
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Option<u32> {
        bits.refill();
        let index = (bits.buf & ((1u64 << self.max_len) - 1)) as usize;
        let entry = *self.table.get(index)?;
        let len = entry & 15;
        if len == 0 || len > bits.count {
            return None;
        }
        bits.buf >>= len;
        bits.count -= len;
        Some(entry >> 4)
    }
}

fn fixed_tables() -> (Huffman, Huffman) {
    let mut lit = [8u8; 288];
    lit[144..256].fill(9);
    lit[256..280].fill(7);
    let lit = Huffman::new(&lit).expect("fixed literal lengths are complete");
    let dist = Huffman::new(&[5u8; 30]).expect("fixed distance lengths are valid");
    (lit, dist)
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
                compressed_block(bits, out, &lit, &dist, max_out)?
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
    if out.len() + len as usize > max_out {
        return Err(PdfError::LimitExceeded("inflate output"));
    }
    for _ in 0..len {
        let Some(byte) = bits.take(8) else {
            return Ok(false);
        };
        out.push(byte as u8);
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
    } else {
        for i in 0..length {
            out.push(out[start + i]);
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
}
