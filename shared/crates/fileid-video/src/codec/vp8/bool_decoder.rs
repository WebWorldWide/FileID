//! The VP8 boolean entropy decoder (RFC 6386 section 7).

pub struct BoolDecoder<'a> {
    data: &'a [u8],
    pos: usize,
    value: u32,
    range: u32,
    bit_count: u32,
    overrun: u32,
}

impl<'a> BoolDecoder<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        let first = |i: usize| u32::from(data.get(i).copied().unwrap_or(0));
        Self {
            data,
            pos: 2,
            value: first(0) << 8 | first(1),
            range: 255,
            bit_count: 0,
            overrun: u32::from(data.len() < 2),
        }
    }

    fn next_byte(&mut self) -> u32 {
        let byte = self.data.get(self.pos).copied();
        self.pos += 1;
        if byte.is_none() {
            self.overrun += 1;
        }
        u32::from(byte.unwrap_or(0))
    }

    pub fn read_bool(&mut self, probability: u8) -> bool {
        let split = 1 + (((self.range - 1) * u32::from(probability)) >> 8);
        let scaled = split << 8;
        let bit = self.value >= scaled;
        if bit {
            self.range -= split;
            self.value -= scaled;
        } else {
            self.range = split;
        }
        while self.range < 128 {
            self.value <<= 1;
            self.range <<= 1;
            self.bit_count += 1;
            if self.bit_count == 8 {
                self.bit_count = 0;
                self.value |= self.next_byte();
            }
        }
        bit
    }

    pub fn read_flag(&mut self) -> bool {
        self.read_bool(128)
    }

    pub fn read_literal(&mut self, bits: u32) -> u32 {
        (0..bits).fold(0, |acc, _| acc << 1 | u32::from(self.read_flag()))
    }

    pub fn read_signed(&mut self, bits: u32) -> i32 {
        let magnitude = self.read_literal(bits) as i32;
        if self.read_flag() {
            -magnitude
        } else {
            magnitude
        }
    }

    pub fn read_optional_signed(&mut self, bits: u32) -> i32 {
        if self.read_flag() {
            self.read_signed(bits)
        } else {
            0
        }
    }

    pub fn ran_past_end(&self) -> bool {
        self.overrun > 2
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct BoolEncoder {
        out: Vec<u8>,
        range: u32,
        bottom: u32,
        bit_count: i32,
    }

    impl Default for BoolEncoder {
        fn default() -> Self {
            Self::new()
        }
    }

    impl BoolEncoder {
        pub fn new() -> Self {
            Self {
                out: Vec::new(),
                range: 255,
                bottom: 0,
                bit_count: 24,
            }
        }

        fn carry(&mut self) {
            for byte in self.out.iter_mut().rev() {
                if *byte == 255 {
                    *byte = 0;
                } else {
                    *byte += 1;
                    break;
                }
            }
        }

        pub fn write_bool(&mut self, bit: bool, probability: u8) {
            let split = 1 + (((self.range - 1) * u32::from(probability)) >> 8);
            if bit {
                self.bottom = self.bottom.wrapping_add(split);
                self.range -= split;
            } else {
                self.range = split;
            }
            while self.range < 128 {
                self.range <<= 1;
                if self.bottom & (1 << 31) != 0 {
                    self.carry();
                }
                self.bottom <<= 1;
                self.bit_count -= 1;
                if self.bit_count == 0 {
                    self.out.push((self.bottom >> 24) as u8);
                    self.bottom &= (1 << 24) - 1;
                    self.bit_count = 8;
                }
            }
        }

        pub fn write_literal(&mut self, value: u32, bits: u32) {
            for i in (0..bits).rev() {
                self.write_bool(value >> i & 1 == 1, 128);
            }
        }

        pub fn finish(mut self) -> Vec<u8> {
            let mut c = self.bit_count;
            let mut v = self.bottom;
            if v & (1 << (32 - c)) != 0 {
                self.carry();
            }
            v <<= c & 7;
            c >>= 3;
            while c > 0 {
                v <<= 8;
                c -= 1;
            }
            c = 4;
            while c > 0 {
                self.out.push((v >> 24) as u8);
                v <<= 8;
                c -= 1;
            }
            self.out
        }
    }

    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as u32
        }
    }

    #[test]
    fn decodes_what_the_test_encoder_wrote_for_random_probabilities() {
        let mut rng = Lcg(7);
        let symbols: Vec<(bool, u8)> = (0..20_000)
            .map(|_| (rng.next().is_multiple_of(3), 1 + (rng.next() % 255) as u8))
            .collect();
        let mut enc = BoolEncoder::new();
        for &(bit, p) in &symbols {
            enc.write_bool(bit, p);
        }
        let bytes = enc.finish();
        let mut dec = BoolDecoder::new(&bytes);
        for (i, &(bit, p)) in symbols.iter().enumerate() {
            assert_eq!(dec.read_bool(p), bit, "symbol {i}");
        }
    }

    #[test]
    fn literals_and_signed_values_round_trip() {
        let mut enc = BoolEncoder::new();
        enc.write_literal(0x5A, 7);
        enc.write_literal(1, 1);
        enc.write_literal(9, 4);
        enc.write_literal(1, 1);
        let bytes = enc.finish();
        let mut dec = BoolDecoder::new(&bytes);
        assert_eq!(dec.read_literal(7), 0x5A);
        assert!(dec.read_flag());
        assert_eq!(dec.read_signed(4), -9);
    }

    #[test]
    fn reading_past_the_end_yields_zeros_and_is_flagged() {
        let mut dec = BoolDecoder::new(&[]);
        for _ in 0..64 {
            dec.read_flag();
        }
        assert!(dec.ran_past_end());
    }
}
