//! Base single-byte encodings, mapped straight to Unicode.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseEncoding {
    Standard,
    WinAnsi,
    MacRoman,
}

impl BaseEncoding {
    pub fn from_name(name: &[u8]) -> Option<Self> {
        match name {
            b"WinAnsiEncoding" => Some(Self::WinAnsi),
            b"MacRomanEncoding" => Some(Self::MacRoman),
            b"StandardEncoding" | b"MacExpertEncoding" => Some(Self::Standard),
            _ => None,
        }
    }

    /// Unicode for every code; `'\0'` marks an unassigned code.
    pub fn table(self) -> [char; 256] {
        let mut table = ['\0'; 256];
        for (code, slot) in table.iter_mut().enumerate().take(0x7F).skip(0x20) {
            *slot = code as u8 as char;
        }
        match self {
            Self::Standard => fill_standard(&mut table),
            Self::WinAnsi => fill_win_ansi(&mut table),
            Self::MacRoman => fill_mac_roman(&mut table),
        }
        table
    }
}

fn fill_standard(table: &mut [char; 256]) {
    table[0x27] = '\u{2019}';
    table[0x60] = '\u{2018}';
    const HIGH: &[(u8, char)] = &[
        (0xA1, '¡'),
        (0xA2, '¢'),
        (0xA3, '£'),
        (0xA4, '\u{2044}'),
        (0xA5, '¥'),
        (0xA6, 'ƒ'),
        (0xA7, '§'),
        (0xA8, '¤'),
        (0xA9, '\''),
        (0xAA, '\u{201C}'),
        (0xAB, '«'),
        (0xAC, '\u{2039}'),
        (0xAD, '\u{203A}'),
        (0xAE, '\u{FB01}'),
        (0xAF, '\u{FB02}'),
        (0xB1, '\u{2013}'),
        (0xB2, '\u{2020}'),
        (0xB3, '\u{2021}'),
        (0xB4, '·'),
        (0xB6, '¶'),
        (0xB7, '\u{2022}'),
        (0xB8, '\u{201A}'),
        (0xB9, '\u{201E}'),
        (0xBA, '\u{201D}'),
        (0xBB, '»'),
        (0xBC, '\u{2026}'),
        (0xBD, '\u{2030}'),
        (0xBF, '¿'),
        (0xC1, '`'),
        (0xC2, '´'),
        (0xC3, '\u{02C6}'),
        (0xC4, '\u{02DC}'),
        (0xC5, '¯'),
        (0xC6, '\u{02D8}'),
        (0xC7, '\u{02D9}'),
        (0xC8, '¨'),
        (0xCA, '\u{02DA}'),
        (0xCB, '¸'),
        (0xCD, '\u{02DD}'),
        (0xCE, '\u{02DB}'),
        (0xCF, '\u{02C7}'),
        (0xD0, '\u{2014}'),
        (0xE1, 'Æ'),
        (0xE3, 'ª'),
        (0xE8, 'Ł'),
        (0xE9, 'Ø'),
        (0xEA, 'Œ'),
        (0xEB, 'º'),
        (0xF1, 'æ'),
        (0xF5, 'ı'),
        (0xF8, 'ł'),
        (0xF9, 'ø'),
        (0xFA, 'œ'),
        (0xFB, 'ß'),
    ];
    for &(code, ch) in HIGH {
        table[usize::from(code)] = ch;
    }
}

fn fill_win_ansi(table: &mut [char; 256]) {
    const CP1252: [char; 32] = [
        '€', '•', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '•', 'Ž', '•', '•', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '•', 'ž', 'Ÿ',
    ];
    for (i, &ch) in CP1252.iter().enumerate() {
        table[0x80 + i] = ch;
    }
    for code in 0xA1..=0xFFu32 {
        table[code as usize] = char::from_u32(code).unwrap_or('\0');
    }
    table[0xA0] = ' ';
    table[0xAD] = '-';
}

const MAC_ROMAN_HIGH: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{A0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{F8FF}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

fn fill_mac_roman(table: &mut [char; 256]) {
    for (i, ch) in MAC_ROMAN_HIGH.chars().enumerate() {
        table[0x80 + i] = ch;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_tables_cover_ascii() {
        for enc in [
            BaseEncoding::Standard,
            BaseEncoding::WinAnsi,
            BaseEncoding::MacRoman,
        ] {
            let t = enc.table();
            assert_eq!(t[b'A' as usize], 'A');
            assert_eq!(t[b'~' as usize], '~');
            assert_eq!(t[0x20], ' ');
        }
    }

    #[test]
    fn win_ansi_high_codes() {
        let t = BaseEncoding::WinAnsi.table();
        assert_eq!(t[0x80], '€');
        assert_eq!(t[0x93], '“');
        assert_eq!(t[0xE9], 'é');
        assert_eq!(t[0xFF], 'ÿ');
    }

    #[test]
    fn mac_roman_high_codes() {
        let t = BaseEncoding::MacRoman.table();
        assert_eq!(t[0x80], 'Ä');
        assert_eq!(t[0x8E], 'é');
        assert_eq!(t[0xD2], '“');
        assert_eq!(t[0xFF], 'ˇ');
        assert_eq!(MAC_ROMAN_HIGH.chars().count(), 128);
    }

    #[test]
    fn standard_quotes_differ_from_ascii() {
        let t = BaseEncoding::Standard.table();
        assert_eq!(t[0x27], '\u{2019}');
        assert_eq!(t[0xAE], '\u{FB01}');
        assert_eq!(t[0xFB], 'ß');
    }

    #[test]
    fn names_select_encodings() {
        assert_eq!(
            BaseEncoding::from_name(b"WinAnsiEncoding"),
            Some(BaseEncoding::WinAnsi)
        );
        assert_eq!(BaseEncoding::from_name(b"Identity-H"), None);
    }
}
