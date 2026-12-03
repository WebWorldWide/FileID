//! CRC-32 (IEEE, reflected): the ARMv8 CRC instructions where present, otherwise slicing-by-16 over tables built at
//! compile time.

const POLY: u32 = 0xEDB8_8320;

const TABLES: [[u32; 256]; 16] = build();

const fn build() -> [[u32; 256]; 16] {
    let mut tables = [[0u32; 256]; 16];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ POLY } else { crc >> 1 };
            bit += 1;
        }
        tables[0][i] = crc;
        i += 1;
    }
    let mut slice = 1;
    while slice < 16 {
        let mut i = 0;
        while i < 256 {
            let previous = tables[slice - 1][i];
            tables[slice][i] = (previous >> 8) ^ tables[0][(previous & 0xFF) as usize];
            i += 1;
        }
        slice += 1;
    }
    tables
}

#[derive(Clone, Copy)]
pub(crate) struct Crc32(u32);

impl Crc32 {
    pub(crate) fn new() -> Self {
        Self(!0)
    }

    pub(crate) fn update(&mut self, data: &[u8]) {
        #[cfg(target_arch = "aarch64")]
        if std::arch::is_aarch64_feature_detected!("crc") {
            // SAFETY: the CRC instructions were just detected on this CPU.
            self.0 = unsafe { update_arm(self.0, data) };
            return;
        }
        self.0 = update_tables(self.0, data);
    }

    pub(crate) fn finish(self) -> u32 {
        !self.0
    }
}

#[cfg(target_arch = "aarch64")]
const STREAM_BYTES: usize = 1024;

/// Multiplication in GF(2)[x] modulo the CRC polynomial, bit-reflected: `a * b` with `a` and `b` as CRC registers.
#[cfg(target_arch = "aarch64")]
const fn multiply_mod(a: u32, mut b: u32) -> u32 {
    let mut mask = 1u32 << 31;
    let mut product = 0;
    loop {
        if a & mask != 0 {
            product ^= b;
            if a & (mask - 1) == 0 {
                break;
            }
        }
        mask >>= 1;
        b = if b & 1 != 0 { (b >> 1) ^ POLY } else { b >> 1 };
    }
    product
}

/// The register multiplier that appends `bytes` zero bytes to a message, that is x^(8 * bytes) mod P.
#[cfg(target_arch = "aarch64")]
const fn zeros_multiplier(bytes: usize) -> u32 {
    let mut result = 1u32 << 31;
    let mut square = 1u32 << 23;
    let mut bits = bytes;
    while bits != 0 {
        if bits & 1 != 0 {
            result = multiply_mod(square, result);
        }
        square = multiply_mod(square, square);
        bits >>= 1;
    }
    result
}

#[cfg(target_arch = "aarch64")]
const fn shift_tables(bytes: usize) -> [[u32; 256]; 4] {
    let multiplier = zeros_multiplier(bytes);
    let mut tables = [[0u32; 256]; 4];
    let mut lane = 0;
    while lane < 4 {
        let mut value = 0;
        while value < 256 {
            tables[lane][value] = multiply_mod(multiplier, (value as u32) << (8 * lane));
            value += 1;
        }
        lane += 1;
    }
    tables
}

#[cfg(target_arch = "aarch64")]
static SHIFT_ONE: [[u32; 256]; 4] = shift_tables(STREAM_BYTES);
#[cfg(target_arch = "aarch64")]
static SHIFT_TWO: [[u32; 256]; 4] = shift_tables(2 * STREAM_BYTES);

#[cfg(target_arch = "aarch64")]
fn shift(tables: &[[u32; 256]; 4], crc: u32) -> u32 {
    tables[0][(crc & 0xFF) as usize]
        ^ tables[1][((crc >> 8) & 0xFF) as usize]
        ^ tables[2][((crc >> 16) & 0xFF) as usize]
        ^ tables[3][(crc >> 24) as usize]
}

/// Three independent CRC instruction chains hide the instruction's latency; their results are merged with the
/// precomputed zero-append multipliers.
#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "crc")]
fn update_arm(mut crc: u32, mut data: &[u8]) -> u32 {
    use std::arch::aarch64::{__crc32b, __crc32d};
    const WORDS: usize = STREAM_BYTES / 8;
    while data.len() >= 3 * STREAM_BYTES {
        let (block, rest) = data.split_at(3 * STREAM_BYTES);
        let (first, tail) = block.split_at(STREAM_BYTES);
        let (second, third) = tail.split_at(STREAM_BYTES);
        let (mut a, mut b, mut c) = (crc, 0u32, 0u32);
        for index in 0..WORDS {
            let at = index * 8;
            a = __crc32d(a, u64::from_le_bytes(first[at..at + 8].try_into().unwrap()));
            b = __crc32d(b, u64::from_le_bytes(second[at..at + 8].try_into().unwrap()));
            c = __crc32d(c, u64::from_le_bytes(third[at..at + 8].try_into().unwrap()));
        }
        crc = shift(&SHIFT_TWO, a) ^ shift(&SHIFT_ONE, b) ^ c;
        data = rest;
    }
    let (words, rest) = data.as_chunks::<8>();
    for word in words {
        crc = __crc32d(crc, u64::from_le_bytes(*word));
    }
    for &byte in rest {
        crc = __crc32b(crc, byte);
    }
    crc
}

fn update_tables(mut crc: u32, data: &[u8]) -> u32 {
    let (chunks, remainder) = data.as_chunks::<16>();
    for chunk in chunks {
        let a = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) ^ crc;
        let t = &TABLES;
        crc = t[15][(a & 0xFF) as usize]
            ^ t[14][((a >> 8) & 0xFF) as usize]
            ^ t[13][((a >> 16) & 0xFF) as usize]
            ^ t[12][(a >> 24) as usize]
            ^ t[11][chunk[4] as usize]
            ^ t[10][chunk[5] as usize]
            ^ t[9][chunk[6] as usize]
            ^ t[8][chunk[7] as usize]
            ^ t[7][chunk[8] as usize]
            ^ t[6][chunk[9] as usize]
            ^ t[5][chunk[10] as usize]
            ^ t[4][chunk[11] as usize]
            ^ t[3][chunk[12] as usize]
            ^ t[2][chunk[13] as usize]
            ^ t[1][chunk[14] as usize]
            ^ t[0][chunk[15] as usize];
    }
    for &byte in remainder {
        crc = (crc >> 8) ^ TABLES[0][((crc ^ u32::from(byte)) & 0xFF) as usize];
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_standard_check_value() {
        let mut crc = Crc32::new();
        crc.update(b"123456789");
        assert_eq!(crc.finish(), 0xCBF4_3926);
    }

    #[test]
    fn hardware_and_table_paths_agree_on_every_length() {
        let data: Vec<u8> = (0..9000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        for len in (0..data.len())
            .filter(|len| *len < 300 || len % 7 == 0 || (3070..3080).contains(len) || (6140..6150).contains(len))
        {
            let mut hardware = Crc32::new();
            hardware.update(&data[..len]);
            assert_eq!(hardware.finish(), !update_tables(!0, &data[..len]), "length {len}");
        }
    }

    #[test]
    fn splitting_the_input_does_not_change_the_result() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 31 + 7) as u8).collect();
        let mut whole = Crc32::new();
        whole.update(&data);
        for split in [0, 1, 15, 16, 17, 500, 999, 1000] {
            let mut parts = Crc32::new();
            parts.update(&data[..split]);
            parts.update(&data[split..]);
            assert_eq!(parts.finish(), whole.finish(), "split at {split}");
        }
    }
}
