//! PDF text strings: PDFDocEncoding, UTF-16 and UTF-8 with byte order marks (ISO 32000-1 section 7.9.2).

const PDF_DOC_HIGH: [char; 31] = [
    '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}', '\u{2044}',
    '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}', '\u{201D}', '\u{2018}',
    '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}', '\u{0141}', '\u{0152}', '\u{0160}',
    '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}', '\u{0153}', '\u{0161}', '\u{017E}',
];
const PDF_DOC_ACCENTS: [char; 8] = [
    '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}', '\u{02DC}',
];

pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, u16::from_be_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    bytes.iter().filter_map(|&b| pdf_doc_char(b)).collect()
}

fn utf16(bytes: &[u8], read: fn([u8; 2]) -> u16) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|&pair| read(pair));
    char::decode_utf16(units)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

fn pdf_doc_char(b: u8) -> Option<char> {
    match b {
        0x18..=0x1F => Some(PDF_DOC_ACCENTS[usize::from(b - 0x18)]),
        0x80..=0x9E => Some(PDF_DOC_HIGH[usize::from(b - 0x80)]),
        0x9F | 0xAD => None,
        0xA0 => Some('\u{20AC}'),
        0x09 | 0x0A | 0x0D | 0x20..=0x7E | 0xA1..=0xFF => Some(char::from(b)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_ascii_and_latin1() {
        assert_eq!(decode(b"Hello"), "Hello");
        assert_eq!(decode(&[b'c', b'a', b'f', 0xE9]), "caf\u{e9}");
    }

    #[test]
    fn pdf_doc_specials() {
        assert_eq!(decode(&[0x80, 0x84, 0xA0]), "\u{2022}\u{2014}\u{20AC}");
        assert_eq!(decode(&[0x9F, b'a', 0xAD]), "a");
    }

    #[test]
    fn utf16_both_orders_and_surrogates() {
        assert_eq!(decode(&[0xFE, 0xFF, 0x00, 0x48, 0x4E, 0x2D]), "H\u{4E2D}");
        assert_eq!(decode(&[0xFF, 0xFE, 0x48, 0x00]), "H");
        assert_eq!(decode(&[0xFE, 0xFF, 0xD8, 0x3D, 0xDE, 0x00]), "\u{1F600}");
        assert_eq!(decode(&[0xFE, 0xFF, 0xD8, 0x3D]), "\u{FFFD}");
    }

    #[test]
    fn utf8_bom() {
        assert_eq!(decode(&[0xEF, 0xBB, 0xBF, 0xE2, 0x82, 0xAC]), "\u{20AC}");
    }
}
