//! Codebooks: canonical Huffman codes and vector quantisation lookup tables (Vorbis I section 3).

use super::bitreader::{BitReader, ilog};
use crate::{Error, Result};

const SYNC: u32 = 0x56_4342;
const FAST_BITS: u32 = 10;
const MAX_ENTRIES: usize = 1 << 22;
const MAX_LOOKUP_VALUES: usize = 1 << 22;

/// Memory spent on tables by one setup header, so a hostile header cannot ask for gigabytes.
pub(super) struct Budget {
    entries: usize,
    floats: usize,
}

impl Budget {
    pub fn new() -> Self {
        Self {
            entries: MAX_ENTRIES,
            floats: 1 << 24,
        }
    }

    fn spend(pool: &mut usize, amount: usize) -> Result<()> {
        *pool = pool
            .checked_sub(amount)
            .ok_or(Error::LimitExceeded("vorbis codebook size"))?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Code {
    left_justified: u32,
    len: u8,
    entry: u32,
}

pub(super) struct Codebook {
    pub dims: usize,
    vectors: Vec<f32>,
    fast_bits: u32,
    fast: Vec<u32>,
    sorted: Vec<Code>,
}

fn unpack_float(packed: u32) -> f32 {
    let mantissa = f64::from(packed & 0x1F_FFFF);
    let exponent = ((packed >> 21) & 0x3FF) as i32 - 788;
    let value = mantissa * 2f64.powi(exponent);
    (if packed & 0x8000_0000 != 0 {
        -value
    } else {
        value
    }) as f32
}

fn lookup1_values(entries: usize, dims: usize) -> usize {
    let power = |base: usize| {
        let mut product = 1usize;
        for _ in 0..dims {
            product = product.saturating_mul(base);
            if product > entries {
                break;
            }
        }
        product
    };
    let mut root = (entries as f64).powf(1.0 / dims as f64) as usize;
    while power(root + 1) <= entries {
        root += 1;
    }
    while root > 0 && power(root) > entries {
        root -= 1;
    }
    root
}

fn read_lengths(r: &mut BitReader, entries: usize) -> Result<Vec<u8>> {
    let mut lengths = vec![0u8; entries];
    if r.take_flag()? {
        let mut length = r.take(5)? + 1;
        let mut at = 0;
        while at < entries {
            let run = r.take(ilog((entries - at) as u32))? as usize;
            if run > entries - at || length > 32 {
                return Err(Error::Malformed("vorbis codebook lengths"));
            }
            lengths[at..at + run].fill(length as u8);
            at += run;
            length += 1;
        }
    } else {
        let sparse = r.take_flag()?;
        for slot in &mut lengths {
            if sparse && !r.take_flag()? {
                continue;
            }
            *slot = r.take(5)? as u8 + 1;
        }
    }
    Ok(lengths)
}

/// Assigns each used entry the lowest codeword of its length that no earlier codeword is a prefix of.
fn assign_codes(lengths: &[u8]) -> Result<Vec<Code>> {
    let mut available = [0u32; 33];
    let mut codes = Vec::new();
    for (entry, &len) in lengths.iter().enumerate() {
        if len == 0 {
            continue;
        }
        let len = usize::from(len);
        let value = if codes.is_empty() {
            for (y, slot) in available.iter_mut().enumerate().take(len + 1).skip(1) {
                *slot = 1u32 << (32 - y);
            }
            0
        } else {
            let mut z = len;
            while z > 0 && available[z] == 0 {
                z -= 1;
            }
            if z == 0 {
                return Err(Error::Malformed("vorbis codebook over-specified"));
            }
            let value = available[z];
            available[z] = 0;
            for y in (z + 1..=len).rev() {
                available[y] = value + (1u32 << (32 - y));
            }
            value
        };
        codes.push(Code {
            left_justified: value,
            len: len as u8,
            entry: entry as u32,
        });
    }
    Ok(codes)
}

impl Codebook {
    pub fn parse(r: &mut BitReader, budget: &mut Budget) -> Result<Self> {
        if r.take(24)? != SYNC {
            return Err(Error::Malformed("vorbis codebook sync"));
        }
        let dims = r.take(16)? as usize;
        let entries = r.take(24)? as usize;
        if dims == 0 {
            return Err(Error::Malformed("vorbis codebook dimensions"));
        }
        Budget::spend(&mut budget.entries, entries)?;
        let lengths = read_lengths(r, entries)?;
        let mut codes = assign_codes(&lengths)?;
        let vectors = Self::read_lookup(r, budget, &lengths, dims, entries)?;
        codes.sort_unstable_by_key(|c| c.left_justified);
        let max_len = codes.iter().map(|c| u32::from(c.len)).max().unwrap_or(0);
        let fast_bits = max_len.min(FAST_BITS);
        let mut fast = vec![0u32; 1 << fast_bits];
        for code in codes.iter().filter(|c| u32::from(c.len) <= fast_bits) {
            let first = (code.left_justified >> (32 - fast_bits)) as usize;
            let span = 1usize << (fast_bits - u32::from(code.len));
            fast[first..first + span].fill(code.entry << 8 | u32::from(code.len));
        }
        Ok(Self {
            dims,
            vectors,
            fast_bits,
            fast,
            sorted: codes,
        })
    }

    fn read_lookup(
        r: &mut BitReader,
        budget: &mut Budget,
        lengths: &[u8],
        dims: usize,
        entries: usize,
    ) -> Result<Vec<f32>> {
        let kind = r.take(4)?;
        if kind == 0 {
            return Ok(Vec::new());
        }
        if kind > 2 {
            return Err(Error::Malformed("vorbis codebook lookup type"));
        }
        let minimum = unpack_float(r.take(32)?);
        let delta = unpack_float(r.take(32)?);
        let value_bits = r.take(4)? + 1;
        let sequence = r.take_flag()?;
        let values = if kind == 1 {
            lookup1_values(entries, dims)
        } else {
            entries.saturating_mul(dims)
        };
        if values > MAX_LOOKUP_VALUES {
            return Err(Error::LimitExceeded("vorbis codebook lookup"));
        }
        Budget::spend(&mut budget.floats, values + entries.saturating_mul(dims))?;
        let mut multiplicands = Vec::with_capacity(values);
        for _ in 0..values {
            multiplicands.push(r.take(value_bits)? as f32);
        }
        let mut vectors = vec![0f32; entries * dims];
        for (entry, _) in lengths.iter().enumerate().filter(|(_, len)| **len != 0) {
            let mut last = 0f32;
            let mut divisor = 1usize;
            for i in 0..dims {
                let index = if kind == 1 {
                    (entry / divisor) % values
                } else {
                    entry * dims + i
                };
                let value = multiplicands[index] * delta + minimum + last;
                vectors[entry * dims + i] = value;
                if sequence {
                    last = value;
                }
                divisor = divisor.saturating_mul(values.max(1));
            }
        }
        Ok(vectors)
    }

    pub fn has_vectors(&self) -> bool {
        !self.vectors.is_empty()
    }

    /// The entry number of the next codeword, or `None` if the packet ends or the code is not assigned.
    pub fn scalar(&self, r: &mut BitReader) -> Option<u32> {
        if self.sorted.is_empty() {
            return None;
        }
        let slot =
            self.fast[(r.peek(self.fast_bits).reverse_bits() >> (32 - self.fast_bits)) as usize];
        let (entry, len) = if slot != 0 {
            (slot >> 8, slot & 0xFF)
        } else {
            let window = r.peek(32).reverse_bits();
            let above = self.sorted.partition_point(|c| c.left_justified <= window);
            let code = self.sorted[above.checked_sub(1)?];
            let len = u32::from(code.len);
            if window >> (32 - len) != code.left_justified >> (32 - len) {
                return None;
            }
            (code.entry, len)
        };
        r.skip(len);
        (!r.overrun()).then_some(entry)
    }

    pub fn vector(&self, r: &mut BitReader) -> Option<&[f32]> {
        let entry = self.scalar(r)? as usize;
        self.vectors.get(entry * self.dims..(entry + 1) * self.dims)
    }
}

#[cfg(test)]
mod tests {
    use super::assign_codes;

    /// The specification's wording, applied literally: each used entry in order takes the numerically lowest codeword
    /// of its length that is neither a prefix of, nor prefixed by, a codeword already taken.
    fn literal(lengths: &[u8]) -> Vec<(u32, u8)> {
        let mut taken: Vec<(u64, u32)> = Vec::new();
        let mut out = Vec::new();
        for &len in lengths.iter().filter(|&&l| l != 0) {
            let len = u32::from(len);
            let code = (0..1u64 << len)
                .find(|&c| {
                    taken.iter().all(|&(t, tl)| {
                        let shorter = tl.min(len);
                        c >> (len - shorter) != t >> (tl - shorter)
                    })
                })
                .expect("tree is full");
            taken.push((code, len));
            out.push(((code << (32 - len)) as u32, len as u8));
        }
        out
    }

    #[test]
    fn code_assignment_matches_the_specification_wording_on_random_complete_trees() {
        let mut seed = 0x1234_5678_9ABC_DEF1u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..300 {
            let entries = 2 + (next() % 40) as usize;
            let mut lengths = vec![0u8];
            while lengths.len() < entries {
                let at = (next() % lengths.len() as u64) as usize;
                if lengths[at] < 12 {
                    lengths[at] += 1;
                    let depth = lengths[at];
                    lengths.push(depth);
                }
            }
            for i in (1..lengths.len()).rev() {
                lengths.swap(i, (next() % (i as u64 + 1)) as usize);
            }
            let ours: Vec<(u32, u8)> = assign_codes(&lengths)
                .unwrap()
                .iter()
                .map(|c| (c.left_justified, c.len))
                .collect();
            assert_eq!(ours, literal(&lengths), "{lengths:?}");
        }
    }

    #[test]
    fn scalar_decoding_recovers_every_entry_of_deep_and_sparse_trees() {
        use super::{BitReader, Budget, Codebook};

        struct Writer {
            bytes: Vec<u8>,
            used: usize,
        }
        impl Writer {
            fn put(&mut self, value: u64, bits: u32) {
                for i in 0..bits {
                    if self.used.is_multiple_of(8) {
                        self.bytes.push(0);
                    }
                    if value >> i & 1 != 0 {
                        *self.bytes.last_mut().unwrap() |= 1 << (self.used % 8);
                    }
                    self.used += 1;
                }
            }
        }

        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..200 {
            let entries = 2 + (next() % 60) as usize;
            let mut lengths = vec![0u8];
            while lengths.len() < entries {
                let at = (next() % lengths.len() as u64) as usize;
                if lengths[at] < 20 {
                    lengths[at] += 1;
                    let depth = lengths[at];
                    lengths.push(depth);
                }
            }
            for i in (1..lengths.len()).rev() {
                lengths.swap(i, (next() % (i as u64 + 1)) as usize);
            }
            let mut w = Writer {
                bytes: Vec::new(),
                used: 0,
            };
            w.put(0x56_4342, 24);
            w.put(1, 16);
            w.put(entries as u64, 24);
            w.put(0, 1);
            w.put(0, 1);
            for &len in &lengths {
                w.put(u64::from(len) - 1, 5);
            }
            w.put(0, 4);
            let mut budget = Budget::new();
            let book = Codebook::parse(&mut BitReader::new(&w.bytes), &mut budget).unwrap();
            let codes = literal(&lengths);
            let mut stream = Writer {
                bytes: Vec::new(),
                used: 0,
            };
            let order: Vec<usize> = (0..300)
                .map(|_| (next() % entries as u64) as usize)
                .collect();
            for &entry in &order {
                let (code, len) = codes[entry];
                for bit in 0..u32::from(len) {
                    stream.put(u64::from(code >> (31 - bit) & 1), 1);
                }
            }
            stream.put(0, 64);
            let mut r = BitReader::new(&stream.bytes);
            for &entry in &order {
                assert_eq!(book.scalar(&mut r), Some(entry as u32), "{lengths:?}");
            }
        }
    }

    #[test]
    fn lookup_type_two_lists_every_vector_value_and_a_sequence_restarts_in_each_vector() {
        use super::{BitReader, Budget, Codebook};

        let build = |sequence: bool| {
            let mut bits: Vec<bool> = Vec::new();
            let mut put =
                |value: u64, count: u32| bits.extend((0..count).map(|i| value >> i & 1 != 0));
            put(0x56_4342, 24);
            put(2, 16);
            put(4, 24);
            put(0, 1);
            put(0, 1);
            for _ in 0..4 {
                put(1, 5);
            }
            put(2, 4);
            put((768 << 21) | 0x10_0000 | 0x8000_0000, 32);
            put((767 << 21) | 0x10_0000, 32);
            put(1, 4);
            put(u64::from(sequence), 1);
            for m in [0u64, 1, 2, 3, 3, 2, 1, 0] {
                put(m, 2);
            }
            let mut bytes = vec![0u8; bits.len().div_ceil(8)];
            for (i, _) in bits.iter().enumerate().filter(|(_, b)| **b) {
                bytes[i / 8] |= 1 << (i % 8);
            }
            Codebook::parse(&mut BitReader::new(&bytes), &mut Budget::new()).unwrap()
        };
        let plain = build(false);
        assert_eq!(plain.dims, 2);
        assert_eq!(
            plain.vectors,
            vec![-1.0, -0.5, 0.0, 0.5, 0.5, 0.0, -0.5, -1.0]
        );
        let running = build(true);
        assert_eq!(
            running.vectors,
            vec![-1.0, -1.5, 0.0, 0.5, 0.5, 0.5, -0.5, -1.5]
        );
    }
}
