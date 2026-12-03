//! Minimal zip writer for tests: stored and fixed-Huffman deflate entries, optional ZIP64 records.

use crate::crc32::Crc32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    Stored,
    Deflate,
}

#[derive(Default)]
pub struct Builder {
    out: Vec<u8>,
    central: Vec<u8>,
    count: usize,
    zip64: bool,
}

impl Builder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Writes ZIP64 extra fields on every entry and ZIP64 end records, whatever the sizes.
    pub fn zip64(mut self) -> Self {
        self.zip64 = true;
        self
    }

    pub fn file(&mut self, name: &str, data: &[u8], method: Method) -> &mut Self {
        self.entry(name, data, method, 0o100_644, 0)
    }

    pub fn directory(&mut self, name: &str) -> &mut Self {
        self.entry(name, &[], Method::Stored, 0o040_755, 0)
    }

    pub fn with_mode(&mut self, name: &str, data: &[u8], mode: u32) -> &mut Self {
        self.entry(name, data, Method::Stored, mode, 0)
    }

    /// Writes an entry whose flags carry the encryption bit.
    pub fn encrypted(&mut self, name: &str, data: &[u8]) -> &mut Self {
        self.entry(name, data, Method::Stored, 0o100_644, 1)
    }

    /// Writes a deflate entry from caller-supplied compressed bytes and a declared size and checksum.
    pub fn raw_deflate(&mut self, name: &str, compressed: &[u8], size: u64, crc: u32) -> &mut Self {
        self.record(name, compressed, size, crc, 8, 0o100_644, 0)
    }

    fn entry(&mut self, name: &str, data: &[u8], method: Method, mode: u32, flags: u16) -> &mut Self {
        let mut crc = Crc32::new();
        crc.update(data);
        let (code, body) = match method {
            Method::Stored => (0, data.to_vec()),
            Method::Deflate => (8, deflate(data)),
        };
        self.record(name, &body, data.len() as u64, crc.finish(), code, mode, flags)
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        name: &str,
        body: &[u8],
        size: u64,
        crc: u32,
        method: u16,
        mode: u32,
        flags: u16,
    ) -> &mut Self {
        let offset = self.out.len() as u64;
        let large = self.zip64;
        let sizes32 = if large { u32::MAX } else { size as u32 };
        let compressed32 = if large { u32::MAX } else { body.len() as u32 };
        let mut local_extra = Vec::new();
        if large {
            local_extra.extend_from_slice(&1u16.to_le_bytes());
            local_extra.extend_from_slice(&16u16.to_le_bytes());
            local_extra.extend_from_slice(&size.to_le_bytes());
            local_extra.extend_from_slice(&(body.len() as u64).to_le_bytes());
        }
        let version: u16 = if large { 45 } else { 20 };
        let out = &mut self.out;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&(flags | 0x800).to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0x21, 0]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&compressed32.to_le_bytes());
        out.extend_from_slice(&sizes32.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&(local_extra.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&local_extra);
        out.extend_from_slice(body);

        let mut central_extra = Vec::new();
        if large {
            central_extra.extend_from_slice(&1u16.to_le_bytes());
            central_extra.extend_from_slice(&24u16.to_le_bytes());
            central_extra.extend_from_slice(&size.to_le_bytes());
            central_extra.extend_from_slice(&(body.len() as u64).to_le_bytes());
            central_extra.extend_from_slice(&offset.to_le_bytes());
        }
        let offset32 = if large { u32::MAX } else { offset as u32 };
        let central = &mut self.central;
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&((3u16 << 8) | version).to_le_bytes());
        central.extend_from_slice(&version.to_le_bytes());
        central.extend_from_slice(&(flags | 0x800).to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0, 0, 0x21, 0]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&compressed32.to_le_bytes());
        central.extend_from_slice(&sizes32.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&(central_extra.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&(mode << 16).to_le_bytes());
        central.extend_from_slice(&offset32.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
        central.extend_from_slice(&central_extra);
        self.count += 1;
        self
    }

    pub fn finish(self) -> Vec<u8> {
        self.finish_with_comment(b"")
    }

    pub fn finish_with_comment(self, comment: &[u8]) -> Vec<u8> {
        let mut out = self.out;
        let central_offset = out.len() as u64;
        let central_size = self.central.len() as u64;
        out.extend_from_slice(&self.central);
        let large = self.zip64 || self.count >= usize::from(u16::MAX);
        if large {
            let record_at = out.len() as u64;
            out.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
            out.extend_from_slice(&44u64.to_le_bytes());
            out.extend_from_slice(&45u16.to_le_bytes());
            out.extend_from_slice(&45u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(self.count as u64).to_le_bytes());
            out.extend_from_slice(&(self.count as u64).to_le_bytes());
            out.extend_from_slice(&central_size.to_le_bytes());
            out.extend_from_slice(&central_offset.to_le_bytes());
            out.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&record_at.to_le_bytes());
            out.extend_from_slice(&1u32.to_le_bytes());
        }
        let (count16, size32, offset32) = if large {
            (u16::MAX, u32::MAX, u32::MAX)
        } else {
            (self.count as u16, central_size as u32, central_offset as u32)
        };
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&count16.to_le_bytes());
        out.extend_from_slice(&count16.to_le_bytes());
        out.extend_from_slice(&size32.to_le_bytes());
        out.extend_from_slice(&offset32.to_le_bytes());
        out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
        out.extend_from_slice(comment);
        out
    }
}

struct BitWriter {
    out: Vec<u8>,
    buffer: u64,
    count: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, bits: u32) {
        self.buffer |= u64::from(value) << self.count;
        self.count += bits;
        while self.count >= 8 {
            self.out.push(self.buffer as u8);
            self.buffer >>= 8;
            self.count -= 8;
        }
    }

    fn put_code(&mut self, code: u32, bits: u32) {
        self.put(code.reverse_bits() >> (32 - bits), bits);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.out.push(self.buffer as u8);
        }
        self.out
    }
}

fn put_literal(writer: &mut BitWriter, symbol: u32) {
    match symbol {
        0..=143 => writer.put_code(0x30 + symbol, 8),
        144..=255 => writer.put_code(0x190 + symbol - 144, 9),
        256..=279 => writer.put_code(symbol - 256, 7),
        _ => writer.put_code(0xC0 + symbol - 280, 8),
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
];

/// Greedy LZ77 over a hash of three bytes, written as one fixed-Huffman block.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    let mut writer = BitWriter {
        out: Vec::new(),
        buffer: 0,
        count: 0,
    };
    writer.put(1, 1);
    writer.put(1, 2);
    let mut table = vec![usize::MAX; 1 << 15];
    let mut at = 0;
    while at < data.len() {
        let mut best = (0usize, 0usize);
        if at + 3 <= data.len() {
            let hash =
                (usize::from(data[at]) << 10 ^ usize::from(data[at + 1]) << 5 ^ usize::from(data[at + 2])) & 0x7FFF;
            let candidate = table[hash];
            table[hash] = at;
            if candidate != usize::MAX && at - candidate <= 32768 {
                let limit = (data.len() - at).min(258);
                let mut length = 0;
                while length < limit && data[candidate + length] == data[at + length] {
                    length += 1;
                }
                if length >= 3 {
                    best = (length, at - candidate);
                }
            }
        }
        if best.0 >= 3 {
            let (length, distance) = best;
            let symbol = LENGTH_BASE
                .iter()
                .rposition(|&base| usize::from(base) <= length)
                .unwrap();
            put_literal(&mut writer, 257 + symbol as u32);
            writer.put((length - usize::from(LENGTH_BASE[symbol])) as u32, LENGTH_EXTRA[symbol]);
            let code = DIST_BASE
                .iter()
                .rposition(|&base| usize::from(base) <= distance)
                .unwrap();
            writer.put_code(code as u32, 5);
            writer.put((distance - usize::from(DIST_BASE[code])) as u32, DIST_EXTRA[code]);
            at += length;
        } else {
            put_literal(&mut writer, u32::from(data[at]));
            at += 1;
        }
    }
    put_literal(&mut writer, 256);
    writer.finish()
}
