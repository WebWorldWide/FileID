// SPDX-License-Identifier: Apache-2.0
//! The reversible byte to printable-character mapping used by GPT-2 style byte-level BPE.

pub struct ByteMap {
    to_char: [char; 256],
}

impl ByteMap {
    pub fn new() -> Self {
        let mut to_char = ['\0'; 256];
        let mut spare = 0u32;
        for byte in 0..=255u32 {
            let printable = (0x21..=0x7e).contains(&byte)
                || (0xa1..=0xac).contains(&byte)
                || (0xae..=0xff).contains(&byte);
            to_char[byte as usize] = if printable {
                char::from_u32(byte)
            } else {
                spare += 1;
                char::from_u32(255 + spare)
            }
            .unwrap_or('\u{fffd}');
        }
        Self { to_char }
    }

    pub fn char_of(&self, byte: u8) -> char {
        self.to_char[usize::from(byte)]
    }

    pub fn byte_of(&self, c: char) -> Option<u8> {
        let cp = c as u32;
        if cp < 256 && self.to_char[cp as usize] == c {
            return Some(cp as u8);
        }
        self.to_char.iter().position(|x| *x == c).map(|b| b as u8)
    }
}

impl Default for ByteMap {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapping_is_a_bijection_with_known_anchors() {
        let map = ByteMap::new();
        assert_eq!(map.char_of(b'A'), 'A');
        assert_eq!(map.char_of(b' '), 'Ġ');
        assert_eq!(map.char_of(b'\n'), 'Ċ');
        assert_eq!(map.char_of(0), 'Ā');
        assert_eq!(map.char_of(0xad), 'Ń');
        let mut seen = std::collections::HashSet::new();
        for b in 0..=255u8 {
            let c = map.char_of(b);
            assert!(seen.insert(c));
            assert_eq!(map.byte_of(c), Some(b));
        }
        assert_eq!(map.byte_of('€'), None);
    }
}
