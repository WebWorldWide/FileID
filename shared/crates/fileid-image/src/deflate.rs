//! Deflate (RFC 1951) compressor for PNG: hash-chain LZ77 with one step of lazy matching and a dynamic Huffman block
//! per 64 Ki symbols (stored when that is smaller), plus the zlib wrapper, Adler-32 and CRC-32.

const WINDOW: usize = 32 * 1024;
const HASH_BITS: u32 = 15;
const MAX_CHAIN: usize = 24;
const NICE_LENGTH: usize = 128;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const BLOCK_SYMBOLS: usize = 1 << 16;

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

const fn length_codes() -> [u8; 259] {
    let mut table = [0u8; 259];
    let mut code = 0;
    while code < 29 {
        let start = LENGTH_BASE[code] as usize;
        let end = if code == 28 {
            259
        } else {
            LENGTH_BASE[code + 1] as usize
        };
        let mut len = start;
        while len < end {
            table[len] = code as u8;
            len += 1;
        }
        code += 1;
    }
    table[258] = 28;
    table
}

static LENGTH_CODE: [u8; 259] = length_codes();

fn dist_code(distance: usize) -> usize {
    if distance <= 4 {
        distance - 1
    } else {
        let bits = usize::BITS - 1 - (distance - 1).leading_zeros();
        2 * bits as usize + ((distance - 1) >> (bits - 1) & 1)
    }
}

struct BitWriter {
    out: Vec<u8>,
    buffer: u64,
    count: u32,
}

impl BitWriter {
    #[inline]
    fn put(&mut self, value: u32, bits: u32) {
        self.buffer |= u64::from(value) << self.count;
        self.count += bits;
        if self.count >= 32 {
            self.out.extend_from_slice(&(self.buffer as u32).to_le_bytes());
            self.buffer >>= 32;
            self.count -= 32;
        }
    }

    fn align(&mut self) {
        while self.count > 0 {
            self.out.push(self.buffer as u8);
            self.buffer >>= 8;
            self.count = self.count.saturating_sub(8);
        }
        self.buffer = 0;
    }
}

/// Code lengths for `freqs`, no longer than `limit`; unused symbols get 0.
fn code_lengths(freqs: &[u32], limit: u8) -> Vec<u8> {
    let mut lengths = vec![0u8; freqs.len()];
    let mut scaled: Vec<u32> = freqs.to_vec();
    loop {
        let mut nodes: Vec<(u32, usize)> = scaled
            .iter()
            .enumerate()
            .filter(|&(_, &f)| f > 0)
            .map(|(symbol, &f)| (f, symbol))
            .collect();
        if nodes.is_empty() {
            return lengths;
        }
        if nodes.len() == 1 {
            lengths[nodes[0].1] = 1;
            return lengths;
        }
        nodes.sort_unstable();
        let leaves = nodes.len();
        // Two-queue Huffman construction over sorted leaves; parents record their children for depth assignment.
        let mut parent = vec![0usize; 2 * leaves - 1];
        let mut weight: Vec<u64> = nodes.iter().map(|&(f, _)| u64::from(f)).collect();
        weight.resize(2 * leaves - 1, 0);
        let (mut leaf, mut internal, mut next) = (0, leaves, leaves);
        let take = |leaf: &mut usize, internal: &mut usize, next: usize, weight: &[u64]| {
            if *leaf < leaves && (*internal >= next || weight[*leaf] <= weight[*internal]) {
                *leaf += 1;
                *leaf - 1
            } else {
                *internal += 1;
                *internal - 1
            }
        };
        while next < 2 * leaves - 1 {
            let a = take(&mut leaf, &mut internal, next, &weight);
            let b = take(&mut leaf, &mut internal, next, &weight);
            weight[next] = weight[a] + weight[b];
            parent[a] = next;
            parent[b] = next;
            next += 1;
        }
        let mut depth = vec![0u8; 2 * leaves - 1];
        for node in (0..2 * leaves - 2).rev() {
            depth[node] = depth[parent[node]] + 1;
        }
        if depth[..leaves].iter().all(|&d| d <= limit) {
            for (i, &(_, symbol)) in nodes.iter().enumerate() {
                lengths[symbol] = depth[i];
            }
            return lengths;
        }
        for f in scaled.iter_mut().filter(|f| **f > 0) {
            *f = (*f >> 1).max(1);
        }
    }
}

/// Canonical codes, bit-reversed for LSB-first output.
fn codes(lengths: &[u8]) -> Vec<u16> {
    let mut count = [0u16; 16];
    for &l in lengths {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u16; 16];
    let mut code = 0u16;
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[l as usize];
            next[l as usize] += 1;
            c.reverse_bits() >> (16 - l)
        })
        .collect()
}

/// A literal byte (`length == 0`) or a match of `length` bytes at distance `value`.
#[derive(Clone, Copy)]
struct Symbol {
    length: u16,
    value: u16,
}

struct Matcher<'a> {
    data: &'a [u8],
    head: Vec<u32>,
    prev: Vec<u32>,
}

const NONE: u32 = u32::MAX;

impl<'a> Matcher<'a> {
    fn new(data: &'a [u8]) -> Self {
        Matcher {
            data,
            head: vec![NONE; 1 << HASH_BITS],
            prev: vec![NONE; WINDOW],
        }
    }

    #[inline]
    fn hash(&self, at: usize) -> usize {
        let d = self.data;
        let v = u32::from(d[at]) | u32::from(d[at + 1]) << 8 | u32::from(d[at + 2]) << 16;
        (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
    }

    #[inline]
    fn insert(&mut self, at: usize) {
        if at + MIN_MATCH <= self.data.len() {
            let h = self.hash(at);
            self.prev[at % WINDOW] = self.head[h];
            self.head[h] = at as u32;
        }
    }

    /// Longest match at `at` among earlier positions with the same hash, or (0, 0).
    fn longest(&self, at: usize, better_than: usize) -> (usize, usize) {
        let data = self.data;
        let limit = (data.len() - at).min(MAX_MATCH);
        if limit < MIN_MATCH {
            return (0, 0);
        }
        let mut best = (better_than.max(MIN_MATCH - 1), 0);
        let mut candidate = self.head[self.hash(at)];
        let mut chain = MAX_CHAIN;
        while candidate != NONE && chain > 0 {
            let from = candidate as usize;
            if from >= at || at - from > WINDOW {
                break;
            }
            if data[from + best.0.min(limit - 1)] == data[at + best.0.min(limit - 1)] {
                let len = common_prefix(&data[from..], &data[at..], limit);
                if len > best.0 {
                    best = (len, at - from);
                    if len >= NICE_LENGTH || len == limit {
                        break;
                    }
                }
            }
            let next = self.prev[from % WINDOW];
            if next == NONE || next as usize >= from {
                break;
            }
            candidate = next;
            chain -= 1;
        }
        if best.1 == 0 { (0, 0) } else { best }
    }
}

#[inline]
fn common_prefix(a: &[u8], b: &[u8], limit: usize) -> usize {
    let mut n = 0;
    while n + 8 <= limit {
        let x = u64::from_le_bytes(a[n..n + 8].try_into().unwrap());
        let y = u64::from_le_bytes(b[n..n + 8].try_into().unwrap());
        let diff = x ^ y;
        if diff != 0 {
            return n + (diff.trailing_zeros() / 8) as usize;
        }
        n += 8;
    }
    while n < limit && a[n] == b[n] {
        n += 1;
    }
    n
}

fn write_block(writer: &mut BitWriter, symbols: &[Symbol], raw: &[u8], last: bool) {
    let mut lit_freq = [0u32; 286];
    let mut dist_freq = [0u32; 30];
    for s in symbols {
        if s.length == 0 {
            lit_freq[s.value as usize] += 1;
        } else {
            lit_freq[257 + LENGTH_CODE[s.length as usize] as usize] += 1;
            dist_freq[dist_code(s.value as usize)] += 1;
        }
    }
    lit_freq[256] = 1;
    let used_dist = dist_freq;
    if dist_freq.iter().all(|&f| f == 0) {
        dist_freq[0] = 1;
    }
    let lit_len = code_lengths(&lit_freq, 15);
    let dist_len = code_lengths(&dist_freq, 15);
    let lit_count = 257.max(lit_len.iter().rposition(|&l| l > 0).map_or(0, |p| p + 1));
    let dist_count = 1.max(dist_len.iter().rposition(|&l| l > 0).map_or(0, |p| p + 1));

    // Run-length code the concatenated code lengths.
    let mut all = lit_len[..lit_count].to_vec();
    all.extend_from_slice(&dist_len[..dist_count]);
    let mut runs: Vec<(u8, u8)> = Vec::new();
    let mut i = 0;
    while i < all.len() {
        let value = all[i];
        let mut run = 1;
        while i + run < all.len() && all[i + run] == value {
            run += 1;
        }
        let mut left = run;
        if value == 0 {
            while left >= 11 {
                let n = left.min(138);
                runs.push((18, (n - 11) as u8));
                left -= n;
            }
            if left >= 3 {
                runs.push((17, (left - 3) as u8));
                left = 0;
            }
        } else {
            runs.push((value, 0));
            left -= 1;
            while left >= 3 {
                let n = left.min(6);
                runs.push((16, (n - 3) as u8));
                left -= n;
            }
        }
        for _ in 0..left {
            runs.push((value, 0));
        }
        i += run;
    }
    let mut cl_freq = [0u32; 19];
    for &(code, _) in &runs {
        cl_freq[code as usize] += 1;
    }
    let cl_len = code_lengths(&cl_freq, 7);
    let cl_count = 4.max(
        CODE_LENGTH_ORDER
            .iter()
            .rposition(|&s| cl_len[s] > 0)
            .map_or(0, |p| p + 1),
    );

    let mut dynamic_bits: u64 = 3 + 14 + 3 * cl_count as u64;
    for &(code, _) in &runs {
        let extra = match code {
            16 => 2,
            17 => 3,
            18 => 7,
            _ => 0,
        };
        dynamic_bits += u64::from(cl_len[code as usize]) + extra;
    }
    for (symbol, &f) in lit_freq.iter().enumerate() {
        let extra = if symbol > 256 {
            u64::from(LENGTH_EXTRA[symbol - 257])
        } else {
            0
        };
        dynamic_bits += u64::from(f) * (u64::from(lit_len[symbol]) + extra);
    }
    for (symbol, &f) in used_dist.iter().enumerate() {
        dynamic_bits += u64::from(f) * (u64::from(dist_len[symbol]) + u64::from(DIST_EXTRA[symbol]));
    }
    let stored_bits = (raw.len() as u64 + 5 * raw.len().div_ceil(65535).max(1) as u64) * 8 + 3;
    if stored_bits < dynamic_bits {
        write_stored(writer, raw, last);
        return;
    }

    writer.put(u32::from(last), 1);
    writer.put(2, 2);
    writer.put((lit_count - 257) as u32, 5);
    writer.put((dist_count - 1) as u32, 5);
    writer.put((cl_count - 4) as u32, 4);
    for &slot in &CODE_LENGTH_ORDER[..cl_count] {
        writer.put(u32::from(cl_len[slot]), 3);
    }
    let cl_codes = codes(&cl_len);
    for &(code, extra) in &runs {
        writer.put(u32::from(cl_codes[code as usize]), u32::from(cl_len[code as usize]));
        match code {
            16 => writer.put(u32::from(extra), 2),
            17 => writer.put(u32::from(extra), 3),
            18 => writer.put(u32::from(extra), 7),
            _ => {}
        }
    }
    let lit_codes = codes(&lit_len);
    let dist_codes = codes(&dist_len);
    for s in symbols {
        if s.length == 0 {
            let v = s.value as usize;
            writer.put(u32::from(lit_codes[v]), u32::from(lit_len[v]));
        } else {
            let lc = LENGTH_CODE[s.length as usize] as usize;
            writer.put(u32::from(lit_codes[257 + lc]), u32::from(lit_len[257 + lc]));
            writer.put(u32::from(s.length - LENGTH_BASE[lc]), u32::from(LENGTH_EXTRA[lc]));
            let distance = s.value as usize;
            let dc = dist_code(distance);
            writer.put(u32::from(dist_codes[dc]), u32::from(dist_len[dc]));
            writer.put((distance - DIST_BASE[dc] as usize) as u32, u32::from(DIST_EXTRA[dc]));
        }
    }
    writer.put(u32::from(lit_codes[256]), u32::from(lit_len[256]));
}

fn write_stored(writer: &mut BitWriter, raw: &[u8], last: bool) {
    let mut chunks = raw.chunks(65535).peekable();
    if chunks.peek().is_none() {
        writer.put(u32::from(last), 1);
        writer.put(0, 2);
        writer.align();
        writer.out.extend_from_slice(&[0, 0, 0xFF, 0xFF]);
        return;
    }
    while let Some(chunk) = chunks.next() {
        let final_chunk = last && chunks.peek().is_none();
        writer.put(u32::from(final_chunk), 1);
        writer.put(0, 2);
        writer.align();
        let len = chunk.len() as u16;
        writer.out.extend_from_slice(&len.to_le_bytes());
        writer.out.extend_from_slice(&(!len).to_le_bytes());
        writer.out.extend_from_slice(chunk);
    }
}

/// Compressed bytes held before [`deflate_to`] hands them on.
const FLUSH_BYTES: usize = 1 << 20;

/// The raw deflate stream of `data`, handed to `sink` in pieces of about a mebibyte so that a large image's compressed
/// copy is never held whole.
pub(crate) fn deflate_to(data: &[u8], sink: &mut dyn FnMut(&[u8])) {
    let mut writer = BitWriter {
        out: Vec::with_capacity((data.len() / 2).min(FLUSH_BYTES) + 64 * 1024),
        buffer: 0,
        count: 0,
    };
    let mut matcher = Matcher::new(data);
    let mut symbols: Vec<Symbol> = Vec::with_capacity(BLOCK_SYMBOLS);
    let mut block_start = 0;
    let mut at = 0;
    let mut pending: Option<(usize, usize)> = None;
    while at < data.len() {
        let current = pending.take().unwrap_or_else(|| matcher.longest(at, 0));
        matcher.insert(at);
        if current.0 >= MIN_MATCH && current.0 < NICE_LENGTH && at + 1 < data.len() {
            let next = matcher.longest(at + 1, current.0);
            if next.0 > current.0 {
                symbols.push(Symbol {
                    length: 0,
                    value: u16::from(data[at]),
                });
                at += 1;
                pending = Some(next);
                if symbols.len() >= BLOCK_SYMBOLS {
                    end_block(&mut writer, &mut symbols, &data[block_start..at], sink);
                    block_start = at;
                }
                continue;
            }
        }
        if current.0 >= MIN_MATCH {
            symbols.push(Symbol {
                length: current.0 as u16,
                value: current.1 as u16,
            });
            for p in at + 1..at + current.0 {
                matcher.insert(p);
            }
            at += current.0;
        } else {
            symbols.push(Symbol {
                length: 0,
                value: u16::from(data[at]),
            });
            at += 1;
        }
        if symbols.len() >= BLOCK_SYMBOLS {
            end_block(&mut writer, &mut symbols, &data[block_start..at], sink);
            block_start = at;
        }
    }
    write_block(&mut writer, &symbols, &data[block_start..], true);
    writer.align();
    sink(&writer.out);
}

/// A full non-final block, handing the compressed bytes on once a mebibyte has gathered.
fn end_block(writer: &mut BitWriter, symbols: &mut Vec<Symbol>, raw: &[u8], sink: &mut dyn FnMut(&[u8])) {
    write_block(writer, symbols, raw, false);
    symbols.clear();
    if writer.out.len() >= FLUSH_BYTES {
        sink(&writer.out);
        writer.out.clear();
    }
}

/// The zlib stream of `data` (header, deflate, Adler-32), handed to `sink` in pieces.
pub(crate) fn zlib_to(data: &[u8], sink: &mut dyn FnMut(&[u8])) {
    sink(&[0x78, 0x5E]);
    deflate_to(data, sink);
    sink(&adler32(data).to_be_bytes());
}

pub(crate) fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

const fn crc_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0u32; 256]; 8];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        tables[0][n] = c;
        n += 1;
    }
    let mut t = 1;
    while t < 8 {
        let mut n = 0;
        while n < 256 {
            let prev = tables[t - 1][n];
            tables[t][n] = (prev >> 8) ^ tables[0][(prev & 0xFF) as usize];
            n += 1;
        }
        t += 1;
    }
    tables
}

static CRC: [[u32; 256]; 8] = crc_tables();

pub(crate) fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for part in parts {
        let (chunks, rest) = part.as_chunks::<8>();
        for c in chunks {
            let lo = u32::from_le_bytes([c[0], c[1], c[2], c[3]]) ^ crc;
            let hi = u32::from_le_bytes([c[4], c[5], c[6], c[7]]);
            crc = CRC[7][(lo & 0xFF) as usize]
                ^ CRC[6][(lo >> 8 & 0xFF) as usize]
                ^ CRC[5][(lo >> 16 & 0xFF) as usize]
                ^ CRC[4][(lo >> 24) as usize]
                ^ CRC[3][(hi & 0xFF) as usize]
                ^ CRC[2][(hi >> 8 & 0xFF) as usize]
                ^ CRC[1][(hi >> 16 & 0xFF) as usize]
                ^ CRC[0][(hi >> 24) as usize];
        }
        for &byte in rest {
            crc = CRC[0][((crc ^ u32::from(byte)) & 0xFF) as usize] ^ (crc >> 8);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inflate(stream: &[u8], size: usize) -> Vec<u8> {
        let (out, finished) = fileid_zip::inflate(stream, size).unwrap();
        assert!(finished);
        out
    }

    fn deflate(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        deflate_to(data, &mut |bytes| out.extend_from_slice(bytes));
        out
    }

    #[test]
    fn a_stream_over_a_mebibyte_is_handed_on_in_pieces_that_join_into_one_stream() {
        let mut state = 0x9E37_79B9u32;
        let data: Vec<u8> = (0..3 << 20)
            .map(|i| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                if i % 4096 < 2048 { state as u8 } else { (i / 4096) as u8 }
            })
            .collect();
        let mut pieces = Vec::new();
        deflate_to(&data, &mut |bytes| pieces.push(bytes.to_vec()));
        assert!(pieces.len() > 1, "{} pieces", pieces.len());
        assert!(pieces.iter().all(|piece| piece.len() < 2 * FLUSH_BYTES));
        assert_eq!(inflate(&pieces.concat(), data.len()), data);
    }

    #[test]
    fn round_trips_text_noise_runs_and_empty_input() {
        let mut state = 0x1234_5678u32;
        let mut noise = vec![0u8; 200_000];
        for b in &mut noise {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *b = state as u8;
        }
        let text: Vec<u8> = b"the quick brown fox jumps over the lazy dog. ".repeat(5000);
        let runs = vec![7u8; 300_000];
        let mut mixed = text.clone();
        mixed.extend_from_slice(&noise[..50_000]);
        mixed.extend_from_slice(&runs[..70_000]);
        for data in [&[][..], &b"a"[..], &text, &noise, &runs, &mixed] {
            let packed = deflate(data);
            assert_eq!(inflate(&packed, data.len()), data);
        }
        assert!(deflate(&text).len() < text.len() / 50);
        assert!(deflate(&noise).len() < noise.len() + noise.len() / 100);
    }

    #[test]
    fn checksums_match_known_values() {
        assert_eq!(crc32(&[b"123456789"]), 0xCBF4_3926);
        assert_eq!(crc32(&[b"1234", b"56789"]), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn distance_codes_match_the_table() {
        for distance in 1..=32768 {
            let code = dist_code(distance);
            assert!(usize::from(DIST_BASE[code]) <= distance);
            assert!(code == 29 || usize::from(DIST_BASE[code + 1]) > distance);
        }
    }
}
