//! LZWDecode: MSB-first variable-width codes with the optional early change.

use crate::error::{PdfError, Result};

const CLEAR: usize = 256;
const END: usize = 257;
const FIRST_FREE: usize = 258;
const MAX_CODES: usize = 4096;

struct Entry {
    prefix: u16,
    byte: u8,
    len: u16,
}

pub fn decode(input: &[u8], early_change: bool, max_out: usize) -> Result<Vec<u8>> {
    let mut table: Vec<Entry> = Vec::with_capacity(MAX_CODES);
    reset(&mut table);
    let mut out: Vec<u8> = Vec::new();
    let mut width = 9u32;
    let mut previous: Option<usize> = None;
    let mut bit_buf = 0u32;
    let mut bit_count = 0u32;
    let early = usize::from(early_change);
    for &byte in input {
        bit_buf = bit_buf << 8 | u32::from(byte);
        bit_count += 8;
        while bit_count >= width {
            let code = ((bit_buf >> (bit_count - width)) & ((1 << width) - 1)) as usize;
            bit_count -= width;
            if code == END {
                return Ok(out);
            }
            if code == CLEAR {
                reset(&mut table);
                width = 9;
                previous = None;
                continue;
            }
            let start = out.len();
            match (previous, code < table.len()) {
                (_, true) => append(&table, code, &mut out),
                (Some(prev), false) if code == table.len() => {
                    append(&table, prev, &mut out);
                    let first = out[start];
                    out.push(first);
                }
                _ => return Ok(out),
            }
            if let Some(prev) = previous
                && table.len() < MAX_CODES
            {
                table.push(Entry {
                    prefix: prev as u16,
                    byte: out[start],
                    len: table[prev].len + 1,
                });
            }
            previous = Some(code);
            if out.len() > max_out {
                return Err(PdfError::LimitExceeded("lzw output"));
            }
            width = match table.len() + early {
                0..=511 => 9,
                512..=1023 => 10,
                1024..=2047 => 11,
                _ => 12,
            };
        }
    }
    Ok(out)
}

fn reset(table: &mut Vec<Entry>) {
    table.clear();
    for b in 0..=255u16 {
        table.push(Entry {
            prefix: 0,
            byte: b as u8,
            len: 1,
        });
    }
    table.push(Entry {
        prefix: 0,
        byte: 0,
        len: 0,
    });
    table.push(Entry {
        prefix: 0,
        byte: 0,
        len: 0,
    });
    debug_assert_eq!(table.len(), FIRST_FREE);
}

fn append(table: &[Entry], code: usize, out: &mut Vec<u8>) {
    let len = usize::from(table[code].len);
    let base = out.len();
    out.resize(base + len, 0);
    let mut current = code;
    for slot in (0..len).rev() {
        out[base + slot] = table[current].byte;
        current = usize::from(table[current].prefix);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn encode(data: &[u8], early_change: bool) -> Vec<u8> {
        use std::collections::HashMap;
        let mut writer = BitWriter::default();
        let mut dict: HashMap<Vec<u8>, usize> = (0..=255u16)
            .map(|b| (vec![b as u8], usize::from(b)))
            .collect();
        let mut next = FIRST_FREE;
        let mut width = 9u32;
        let early = usize::from(early_change);
        writer.put(CLEAR as u32, width);
        let mut current: Vec<u8> = Vec::new();
        for &b in data {
            let mut candidate = current.clone();
            candidate.push(b);
            if dict.contains_key(&candidate) {
                current = candidate;
                continue;
            }
            writer.put(dict[&current] as u32, width);
            dict.insert(candidate, next);
            next += 1;
            width = match next - 1 + early {
                0..=511 => 9,
                512..=1023 => 10,
                1024..=2047 => 11,
                _ => 12,
            };
            if next >= MAX_CODES - 2 {
                writer.put(CLEAR as u32, width);
                dict = (0..=255u16)
                    .map(|b| (vec![b as u8], usize::from(b)))
                    .collect();
                next = FIRST_FREE;
                width = 9;
            }
            current = vec![b];
        }
        if !current.is_empty() {
            writer.put(dict[&current] as u32, width);
        }
        writer.put(END as u32, width);
        writer.finish()
    }

    #[derive(Default)]
    struct BitWriter {
        out: Vec<u8>,
        buf: u32,
        count: u32,
    }

    impl BitWriter {
        fn put(&mut self, value: u32, width: u32) {
            self.buf = self.buf << width | value;
            self.count += width;
            while self.count >= 8 {
                self.out.push((self.buf >> (self.count - 8)) as u8);
                self.count -= 8;
            }
        }
        fn finish(mut self) -> Vec<u8> {
            if self.count > 0 {
                self.out.push((self.buf << (8 - self.count)) as u8);
            }
            self.out
        }
    }

    #[test]
    fn spec_example_decodes() {
        let packed = [0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01];
        let got = decode(&packed, true, 1000).unwrap();
        assert_eq!(got, [45, 45, 45, 45, 45, 65, 45, 45, 45, 66]);
    }

    #[test]
    fn round_trips_through_a_reference_encoder() {
        let mut data = Vec::new();
        for i in 0..40_000u32 {
            data.push((i % 7 * 3 + (i / 301) % 5) as u8);
        }
        for early in [true, false] {
            let packed = encode(&data, early);
            assert_eq!(
                decode(&packed, early, 1 << 24).unwrap(),
                data,
                "early_change={early}"
            );
        }
    }

    #[test]
    fn garbage_and_caps_are_handled() {
        assert!(decode(&[0xFF; 64], true, 1000).is_ok());
        let packed = encode(&vec![7u8; 100_000], true);
        assert!(decode(&packed, true, 1000).is_err());
    }
}
