//! CMap parsing for `/ToUnicode` and embedded encoding CMaps.

use std::collections::HashMap;

use crate::lexer::{Lexer, Token};

#[derive(Debug, Clone, Default)]
pub struct CMap {
    pub codespaces: Vec<CodeSpace>,
    singles: HashMap<u32, String>,
    ranges: Vec<UnicodeRange>,
    cid_singles: HashMap<u32, u32>,
    cid_ranges: Vec<(u32, u32, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeSpace {
    pub lo: u32,
    pub hi: u32,
    pub len: usize,
}

#[derive(Debug, Clone)]
struct UnicodeRange {
    lo: u32,
    hi: u32,
    dst: Vec<u16>,
}

const MAX_ENTRIES: usize = 400_000;

fn be_value(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .take(4)
        .fold(0u32, |acc, &b| acc << 8 | u32::from(b))
}

fn utf16_be(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&p| u16::from_be_bytes(p))
        .collect()
}

fn units_to_string(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

enum Block {
    CodeSpace,
    BfChar,
    BfRange,
    CidChar,
    CidRange,
}

impl CMap {
    pub fn parse(data: &[u8]) -> Self {
        let mut cmap = CMap::default();
        let mut lexer = Lexer::new(data);
        let mut block: Option<Block> = None;
        let mut items: Vec<Item> = Vec::new();
        let mut array: Option<Vec<Vec<u8>>> = None;
        let mut entries = 0usize;
        while let Ok(token) = lexer.next_token() {
            match token {
                Token::Eof => break,
                Token::Keyword(word) => match word {
                    b"begincodespacerange" => start(&mut block, &mut items, Block::CodeSpace),
                    b"beginbfchar" => start(&mut block, &mut items, Block::BfChar),
                    b"beginbfrange" => start(&mut block, &mut items, Block::BfRange),
                    b"begincidchar" => start(&mut block, &mut items, Block::CidChar),
                    b"begincidrange" => start(&mut block, &mut items, Block::CidRange),
                    w if w.starts_with(b"end") => {
                        if let Some(b) = block.take() {
                            cmap.flush(&b, &items);
                        }
                        items.clear();
                    }
                    _ => {}
                },
                Token::ArrayStart if block.is_some() => array = Some(Vec::new()),
                Token::ArrayEnd => {
                    if let Some(list) = array.take() {
                        items.push(Item::List(list));
                    }
                }
                Token::Str(s) if block.is_some() => match &mut array {
                    Some(list) => list.push(s),
                    None => items.push(Item::Bytes(s)),
                },
                Token::Int(v) if block.is_some() => items.push(Item::Int(v)),
                _ => {}
            }
            entries += 1;
            if entries > MAX_ENTRIES * 4 {
                break;
            }
        }
        cmap.ranges.sort_by_key(|r| r.lo);
        cmap.cid_ranges.sort_by_key(|r| r.0);
        cmap
    }

    fn flush(&mut self, block: &Block, items: &[Item]) {
        match block {
            Block::CodeSpace => {
                for pair in items.chunks(2) {
                    if let [Item::Bytes(lo), Item::Bytes(hi)] = pair
                        && !lo.is_empty()
                        && lo.len() <= 4
                    {
                        self.codespaces.push(CodeSpace {
                            lo: be_value(lo),
                            hi: be_value(hi),
                            len: lo.len(),
                        });
                    }
                }
            }
            Block::BfChar => {
                for pair in items.chunks(2) {
                    if let [Item::Bytes(src), Item::Bytes(dst)] = pair
                        && self.singles.len() < MAX_ENTRIES
                    {
                        self.singles
                            .insert(be_value(src), units_to_string(&utf16_be(dst)));
                    }
                }
            }
            Block::BfRange => self.flush_bf_ranges(items),
            Block::CidChar => {
                for pair in items.chunks(2) {
                    if let [Item::Bytes(src), Item::Int(cid)] = pair
                        && self.cid_singles.len() < MAX_ENTRIES
                    {
                        self.cid_singles.insert(be_value(src), *cid as u32);
                    }
                }
            }
            Block::CidRange => {
                for triple in items.chunks(3) {
                    if let [Item::Bytes(lo), Item::Bytes(hi), Item::Int(cid)] = triple
                        && self.cid_ranges.len() < MAX_ENTRIES
                    {
                        self.cid_ranges
                            .push((be_value(lo), be_value(hi), *cid as u32));
                    }
                }
            }
        }
    }

    fn flush_bf_ranges(&mut self, items: &[Item]) {
        for triple in items.chunks(3) {
            match triple {
                [Item::Bytes(lo), Item::Bytes(hi), Item::Bytes(dst)]
                    if self.ranges.len() < MAX_ENTRIES =>
                {
                    self.ranges.push(UnicodeRange {
                        lo: be_value(lo),
                        hi: be_value(hi),
                        dst: utf16_be(dst),
                    });
                }
                [Item::Bytes(lo), Item::Bytes(_), Item::List(list)] => {
                    let start = be_value(lo);
                    for (i, dst) in list
                        .iter()
                        .enumerate()
                        .take(MAX_ENTRIES.saturating_sub(self.singles.len()))
                    {
                        self.singles.insert(
                            start.wrapping_add(i as u32),
                            units_to_string(&utf16_be(dst)),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.singles.is_empty() && self.ranges.is_empty()
    }

    pub fn unicode(&self, code: u32) -> Option<String> {
        let mut out = String::new();
        self.push_unicode(code, &mut out).then_some(out)
    }

    /// Appends the Unicode mapping of `code` to `out` without intermediate allocations, returning `true` when mapped.
    pub fn push_unicode(&self, code: u32, out: &mut String) -> bool {
        if let Some(s) = self.singles.get(&code) {
            out.push_str(s);
            return true;
        }
        let at = self.ranges.partition_point(|r| r.lo <= code);
        let Some(range) = self.ranges[..at]
            .iter()
            .rev()
            .take(4)
            .find(|r| code <= r.hi)
        else {
            return false;
        };
        let delta = (code - range.lo) as u16;
        if let Some((&last, prefix)) = range.dst.split_last() {
            let last = last.wrapping_add(delta);
            for r in char::decode_utf16(prefix.iter().copied().chain(std::iter::once(last))) {
                out.push(r.unwrap_or('\u{FFFD}'));
            }
        }
        true
    }

    pub fn cid(&self, code: u32) -> Option<u32> {
        if let Some(&cid) = self.cid_singles.get(&code) {
            return Some(cid);
        }
        let at = self.cid_ranges.partition_point(|r| r.0 <= code);
        let &(lo, _, base) = self.cid_ranges[..at]
            .iter()
            .rev()
            .take(4)
            .find(|r| code <= r.1)?;
        Some(base + (code - lo))
    }

    pub fn has_cid_mappings(&self) -> bool {
        !self.cid_singles.is_empty() || !self.cid_ranges.is_empty()
    }

    /// Splits `bytes` into codes using the code space ranges; unmatched bytes are taken one at a time.
    pub fn next_code(&self, bytes: &[u8]) -> (u32, usize) {
        for len in 1..=bytes.len().min(4) {
            let code = be_value(&bytes[..len]);
            if self
                .codespaces
                .iter()
                .any(|c| c.len == len && (c.lo..=c.hi).contains(&code))
            {
                return (code, len);
            }
        }
        let shortest = self
            .codespaces
            .iter()
            .map(|c| c.len)
            .min()
            .unwrap_or(1)
            .min(bytes.len())
            .max(1);
        (be_value(&bytes[..shortest]), shortest)
    }
}

enum Item {
    Bytes(Vec<u8>),
    Int(i64),
    List(Vec<Vec<u8>>),
}

fn start(block: &mut Option<Block>, items: &mut Vec<Item>, kind: Block) {
    *block = Some(kind);
    items.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &[u8] = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap
1 begincodespacerange <0000> <FFFF> endcodespacerange
2 beginbfchar <0003> <0020> <0004> <D83DDE00> endbfchar
3 beginbfrange <0010> <0012> <0041> <0020> <0021> [<0061> <00620063>] <0030> <0030> <FB01> endbfrange
endcmap";

    #[test]
    fn bfrange_array_starting_at_the_top_of_the_code_space_does_not_overflow() {
        let map =
            CMap::parse(b"1 beginbfrange <FFFFFFFF> <FFFFFFFF> [<0041> <0042>] endbfrange endcmap");
        assert_eq!(map.unicode(0xFFFF_FFFF).as_deref(), Some("A"));
    }

    #[test]
    fn bfchar_and_surrogates() {
        let map = CMap::parse(SAMPLE);
        assert_eq!(map.unicode(3).as_deref(), Some(" "));
        assert_eq!(map.unicode(4).as_deref(), Some("\u{1F600}"));
    }

    #[test]
    fn bfrange_increments_and_array_form() {
        let map = CMap::parse(SAMPLE);
        assert_eq!(map.unicode(0x10).as_deref(), Some("A"));
        assert_eq!(map.unicode(0x12).as_deref(), Some("C"));
        assert_eq!(map.unicode(0x20).as_deref(), Some("a"));
        assert_eq!(map.unicode(0x21).as_deref(), Some("bc"));
        assert_eq!(map.unicode(0x30).as_deref(), Some("\u{FB01}"));
        assert_eq!(map.unicode(0x99), None);
    }

    #[test]
    fn code_space_splits_mixed_widths() {
        let map = CMap::parse(b"2 begincodespacerange <00> <7F> <8000> <FFFF> endcodespacerange");
        assert_eq!(map.next_code(&[0x41, 0x80, 0x01]), (0x41, 1));
        assert_eq!(map.next_code(&[0x80, 0x01, 0x41]), (0x8001, 2));
    }

    #[test]
    fn cid_ranges_map_codes() {
        let map = CMap::parse(
            b"1 begincidrange <0100> <01FF> 500 endcidrange 1 begincidchar <0005> 9 endcidchar",
        );
        assert_eq!(map.cid(0x0100), Some(500));
        assert_eq!(map.cid(0x0110), Some(516));
        assert_eq!(map.cid(5), Some(9));
        assert_eq!(map.cid(0x300), None);
        assert!(map.has_cid_mappings());
    }

    #[test]
    fn junk_does_not_panic() {
        let map = CMap::parse(
            b"beginbfrange <00> <01> endbfrange beginbfchar <0> endbfchar 99999 begincidrange",
        );
        assert!(map.is_empty());
    }

    #[test]
    fn push_unicode_matches_unicode_for_singles_ranges_and_surrogates() {
        let map = CMap::parse(
            b"1 beginbfchar <0004> <D83DDE00> endbfchar
1 beginbfrange <0010> <0012> <0041> endbfrange
1 beginbfrange <0040> <0041> <D83DDE00> endbfrange",
        );
        let mut out = String::new();
        assert!(map.push_unicode(4, &mut out));
        assert!(map.push_unicode(0x10, &mut out));
        assert!(map.push_unicode(0x12, &mut out));
        assert!(map.push_unicode(0x41, &mut out));
        assert!(!map.push_unicode(0x99, &mut out));
        assert_eq!(out, "\u{1F600}AC\u{1F601}");
    }
}
