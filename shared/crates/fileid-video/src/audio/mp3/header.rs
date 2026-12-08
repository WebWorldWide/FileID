//! The four-byte MPEG audio frame header.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    V1,
    V2,
    V25,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Stereo,
    Joint,
    Dual,
    Mono,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    Invalid,
    FreeFormat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub version: Version,
    pub layer: u8,
    pub has_crc: bool,
    pub bitrate: u32,
    pub sample_rate: u32,
    /// Index into the nine sample rates in the order 44.1, 48, 32, 22.05, 24, 16, 11.025, 12, 8 kHz.
    pub rate_index: usize,
    pub mode: Mode,
    pub mode_ext: u8,
    pub frame_len: usize,
}

const RATES: [[u32; 3]; 3] = [
    [44_100, 48_000, 32_000],
    [22_050, 24_000, 16_000],
    [11_025, 12_000, 8_000],
];
const L1_V1: [u32; 14] = [
    32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
];
const L2_V1: [u32; 14] = [
    32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
];
const L3_V1: [u32; 14] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
const L1_V2: [u32; 14] = [
    32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
];
const L23_V2: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

impl Header {
    pub fn parse(bytes: [u8; 4]) -> Result<Self, HeaderError> {
        let word = u32::from_be_bytes(bytes);
        if word >> 21 != 0x7FF {
            return Err(HeaderError::Invalid);
        }
        let version = match (word >> 19) & 3 {
            0 => Version::V25,
            2 => Version::V2,
            3 => Version::V1,
            _ => return Err(HeaderError::Invalid),
        };
        let layer = match (word >> 17) & 3 {
            1 => 3,
            2 => 2,
            3 => 1,
            _ => return Err(HeaderError::Invalid),
        };
        let has_crc = (word >> 16) & 1 == 0;
        let bitrate_index = ((word >> 12) & 15) as usize;
        let rate_slot = ((word >> 10) & 3) as usize;
        if bitrate_index == 15 || rate_slot == 3 {
            return Err(HeaderError::Invalid);
        }
        let family = match version {
            Version::V1 => 0,
            Version::V2 => 1,
            Version::V25 => 2,
        };
        let sample_rate = RATES[family][rate_slot];
        if bitrate_index == 0 {
            return Err(HeaderError::FreeFormat);
        }
        let table = match (version, layer) {
            (Version::V1, 1) => &L1_V1,
            (Version::V1, 2) => &L2_V1,
            (Version::V1, _) => &L3_V1,
            (_, 1) => &L1_V2,
            _ => &L23_V2,
        };
        let bitrate = table[bitrate_index - 1] * 1000;
        let padding = ((word >> 9) & 1) as usize;
        let mode = match (word >> 6) & 3 {
            0 => Mode::Stereo,
            1 => Mode::Joint,
            2 => Mode::Dual,
            _ => Mode::Mono,
        };
        let mode_ext = if mode == Mode::Joint {
            ((word >> 4) & 3) as u8
        } else {
            0
        };
        let frame_len = match (layer, version) {
            (1, _) => (12 * bitrate / sample_rate) as usize * 4 + padding * 4,
            (2, _) | (3, Version::V1) => (144 * bitrate / sample_rate) as usize + padding,
            _ => (72 * bitrate / sample_rate) as usize + padding,
        };
        Ok(Self {
            version,
            layer,
            has_crc,
            bitrate,
            sample_rate,
            rate_index: family * 3 + rate_slot,
            mode,
            mode_ext,
            frame_len,
        })
    }

    pub fn channels(&self) -> usize {
        if self.mode == Mode::Mono { 1 } else { 2 }
    }

    pub fn samples_per_frame(&self) -> usize {
        match (self.layer, self.version) {
            (1, _) => 384,
            (3, Version::V2 | Version::V25) => 576,
            _ => 1152,
        }
    }

    pub fn is_lsf(&self) -> bool {
        self.version != Version::V1
    }

    pub fn side_info_len(&self) -> usize {
        match (self.is_lsf(), self.mode == Mode::Mono) {
            (false, true) => 17,
            (false, false) => 32,
            (true, true) => 9,
            (true, false) => 17,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_standard_header_gives_the_known_frame_length() {
        let header = Header::parse([0xFF, 0xFB, 0x90, 0x64]).unwrap();
        assert_eq!(
            (header.sample_rate, header.bitrate, header.frame_len),
            (44_100, 128_000, 417)
        );
        assert_eq!(header.channels(), 2);
    }

    #[test]
    fn free_format_and_reserved_values_are_told_apart() {
        assert_eq!(
            Header::parse([0xFF, 0xFB, 0x00, 0x64]),
            Err(HeaderError::FreeFormat)
        );
        assert_eq!(
            Header::parse([0xFF, 0xFB, 0xF0, 0x64]),
            Err(HeaderError::Invalid)
        );
        assert_eq!(
            Header::parse([0xFF, 0xEB, 0x90, 0x64]),
            Err(HeaderError::Invalid)
        );
    }
}
