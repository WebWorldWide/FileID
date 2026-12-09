//! Display width and grapheme clusters. Widths follow UAX #11 with the emoji, variation
//! selector and ligature rules the terminal stack this replaced applied (so every string
//! measures as it did); graphemes are UAX #29 extended clusters, including Indic conjuncts.

use super::unicode_tables::{
    EMOJI_SEQ_START, GRAPHEME_STARTS, GRAPHEME_VALUES, LIGATURE_TRANSPARENT, MODIFIER_BASE,
    OPAQUE_ZERO, TEXT_SEQ_START, WIDTH_STARTS, WIDTH_VALUES,
};

fn run_value(starts: &[u32], values: &[u8], cp: u32) -> u8 {
    let i = starts.partition_point(|&s| s <= cp);
    values[i - 1]
}

fn in_ranges(ranges: &[(u32, u32)], cp: u32) -> bool {
    let i = ranges.partition_point(|&(_, end)| end < cp);
    i < ranges.len() && ranges[i].0 <= cp
}

const CLASS_ALEF: u8 = 1;
const CLASS_KHMER: u8 = 2;
const CLASS_TIFINAGH: u8 = 3;
const CLASS_EMOJI: u8 = 4;

fn width_entry(c: char) -> (u8, u8) {
    let v = run_value(&WIDTH_STARTS, &WIDTH_VALUES, c as u32);
    (v & 3, v >> 2)
}

/// Right-to-left context carried between characters while measuring a string.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Ctx(u16);

impl Ctx {
    const DEFAULT: Ctx = Ctx(0);
    const LINE_FEED: Ctx = Ctx(0b0000_0000_0000_0001);
    const EMOJI_MODIFIER: Ctx = Ctx(0b0000_0000_0000_0010);
    const REGIONAL_INDICATOR: Ctx = Ctx(0b0000_0000_0000_0011);
    const SEVERAL_REGIONAL_INDICATOR: Ctx = Ctx(0b0000_0000_0000_0100);
    const EMOJI_PRESENTATION: Ctx = Ctx(0b0000_0000_0000_0101);
    const ZWJ_EMOJI_PRESENTATION: Ctx = Ctx(0b0001_0000_0000_0110);
    const VS16_ZWJ_EMOJI_PRESENTATION: Ctx = Ctx(0b1001_0000_0000_0110);
    const KEYCAP_ZWJ_EMOJI_PRESENTATION: Ctx = Ctx(0b0001_0000_0000_0111);
    const VS16_KEYCAP_ZWJ_EMOJI_PRESENTATION: Ctx = Ctx(0b1001_0000_0000_0111);
    const REGIONAL_INDICATOR_ZWJ_PRESENTATION: Ctx = Ctx(0b0000_0000_0000_1001);
    const EVEN_REGIONAL_INDICATOR_ZWJ_PRESENTATION: Ctx = Ctx(0b0000_0000_0000_1010);
    const ODD_REGIONAL_INDICATOR_ZWJ_PRESENTATION: Ctx = Ctx(0b0000_0000_0000_1011);
    const TAG_END: Ctx = Ctx(0b0000_0000_0001_0000);
    const TAG_D1: Ctx = Ctx(0b0000_0000_0001_0001);
    const TAG_D2: Ctx = Ctx(0b0000_0000_0001_0010);
    const TAG_D3: Ctx = Ctx(0b0000_0000_0001_0011);
    const TAG_A1: Ctx = Ctx(0b0000_0000_0001_1001);
    const TAG_A2: Ctx = Ctx(0b0000_0000_0001_1010);
    const TAG_A3: Ctx = Ctx(0b0000_0000_0001_1011);
    const TAG_A4: Ctx = Ctx(0b0000_0000_0001_1100);
    const TAG_A5: Ctx = Ctx(0b0000_0000_0001_1101);
    const TAG_A6: Ctx = Ctx(0b0000_0000_0001_1110);
    const KIRAT_RAI_E: Ctx = Ctx(0b0000_0000_0010_0000);
    const KIRAT_RAI_AI: Ctx = Ctx(0b0000_0000_0010_0001);
    const VS1_2_3: Ctx = Ctx(0b0000_0010_0000_0000);
    const VS15: Ctx = Ctx(0b0100_0000_0000_0000);
    const VS16: Ctx = Ctx(0b1000_0000_0000_0000);
    const ALEF: Ctx = Ctx(0b0011_0000_1111_1111);
    const HEBREW_LAMED: Ctx = Ctx(0b0011_1000_0000_0000);
    const ZWJ_HEBREW_LAMED: Ctx = Ctx(0b0011_1100_0000_0000);
    const BUGINESE_YA: Ctx = Ctx(0b0011_1000_0000_0001);
    const ZWJ_BUGINESE_YA: Ctx = Ctx(0b0011_1100_0000_0001);
    const BUGINESE_I_ZWJ_YA: Ctx = Ctx(0b0011_1100_0000_0010);
    const TIFINAGH: Ctx = Ctx(0b0011_1000_0000_0011);
    const ZWJ_TIFINAGH: Ctx = Ctx(0b0011_1100_0000_0011);
    const TIFINAGH_JOINER: Ctx = Ctx(0b0011_1100_0000_0100);
    const LISU_TONE: Ctx = Ctx(0b0011_1100_0000_0101);
    const OLD_TURKIC_I: Ctx = Ctx(0b0011_1000_0000_0110);
    const ZWJ_OLD_TURKIC_I: Ctx = Ctx(0b0011_1100_0000_0110);
    const KHMER: Ctx = Ctx(0b0011_1100_0000_0111);

    const LIGATURE: u16 = 0b0010_0000_0000_0000;

    fn ligature_transparent(self) -> bool {
        self.0 & 0b0000_1000_0000_0000 != 0
    }
    fn with_zwj(self) -> Ctx {
        Ctx(self.0 | 0b0000_0100_0000_0000)
    }
    fn is_emoji(self) -> bool {
        self.0 & Self::VS16.0 != 0
    }
    fn is_zwj_emoji(self) -> bool {
        self.0 & 0b1011_0000_0000_0000 == 0b1001_0000_0000_0000
    }
    // Inside a ligature, variation selectors accumulate rather than replace one another: the
    // reference implementation masks with `|` before `&`, and widths must match it exactly.
    fn set_emoji(self) -> Ctx {
        if self.0 & Self::LIGATURE != 0 || self.0 & 0b1001_0000_0000_0000 == 0b0001_0000_0000_0000 {
            Ctx(self.0 | Self::VS16.0)
        } else {
            Self::VS16
        }
    }
    fn unset_emoji(self) -> Ctx {
        if self.0 & Self::LIGATURE != 0 {
            Ctx(self.0 & !Self::VS16.0)
        } else {
            Self::DEFAULT
        }
    }
    fn is_text(self) -> bool {
        self.0 & Self::VS15.0 != 0
    }
    fn set_text(self) -> Ctx {
        if self.0 & Self::LIGATURE != 0 {
            Ctx(self.0 | Self::VS15.0)
        } else {
            Self::VS15
        }
    }
    fn unset_text(self) -> Ctx {
        Ctx(self.0 & !Self::VS15.0)
    }
    fn is_vs1_2_3(self) -> bool {
        self.0 & Self::VS1_2_3.0 != 0
    }
    fn set_vs1_2_3(self) -> Ctx {
        if self.0 & Self::LIGATURE != 0 {
            Ctx(self.0 | Self::VS1_2_3.0)
        } else {
            Self::VS1_2_3
        }
    }
    fn unset_vs1_2_3(self) -> Ctx {
        Ctx(self.0 & !Self::VS1_2_3.0)
    }
}

fn lookup(c: char) -> (i8, Ctx) {
    let (width, class) = width_entry(c);
    let ctx = match c {
        '\u{5DC}' => Ctx::HEBREW_LAMED,
        '\u{1A10}' => Ctx::BUGINESE_YA,
        '\u{A4FC}'..='\u{A4FD}' => Ctx::LISU_TONE,
        '\u{FE01}' => Ctx::VS1_2_3,
        '\u{FE0E}' => Ctx::VS15,
        '\u{FE0F}' => Ctx::VS16,
        '\u{10C03}' => Ctx::OLD_TURKIC_I,
        '\u{16D67}' => Ctx::KIRAT_RAI_E,
        '\u{16D68}' => Ctx::KIRAT_RAI_AI,
        '\u{1F1E6}'..='\u{1F1FF}' => Ctx::REGIONAL_INDICATOR,
        '\u{1F3FB}'..='\u{1F3FF}' => Ctx::EMOJI_MODIFIER,
        _ => match class {
            CLASS_ALEF => Ctx::ALEF,
            CLASS_KHMER => Ctx::KHMER,
            CLASS_TIFINAGH => Ctx::TIFINAGH,
            CLASS_EMOJI => Ctx::EMOJI_PRESENTATION,
            _ => Ctx::DEFAULT,
        },
    };
    (width as i8, ctx)
}

fn starts_emoji_seq(c: char) -> bool {
    in_ranges(&EMOJI_SEQ_START, c as u32)
}

fn transparent_zero(c: char) -> bool {
    width_entry(c).0 == 0 && !in_ranges(&OPAQUE_ZERO, c as u32)
}

fn is_tag_letter(c: char) -> bool {
    ('\u{E0061}'..='\u{E007A}').contains(&c)
}

fn is_tag_digit(c: char) -> bool {
    ('\u{E0030}'..='\u{E0039}').contains(&c)
}

fn is_ri(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

/// Width contribution of `c` given the context of the characters after it.
fn width_in_str(c: char, mut next: Ctx) -> (i8, Ctx) {
    if next.is_emoji() {
        if starts_emoji_seq(c) {
            let width = if next.is_zwj_emoji() { 0 } else { 2 };
            return (width, Ctx::EMOJI_PRESENTATION);
        }
        next = next.unset_emoji();
    }
    if c <= '\u{A0}' {
        return match c {
            '\n' => (1, Ctx::LINE_FEED),
            '\r' if next == Ctx::LINE_FEED => (0, Ctx::DEFAULT),
            _ => (1, Ctx::DEFAULT),
        };
    }
    if next != Ctx::DEFAULT {
        match c {
            '\u{FE0F}' => return (0, next.set_emoji()),
            '\u{FE01}' => return (0, next.set_vs1_2_3()),
            '\u{FE0E}' => return (0, next.set_text()),
            _ => {}
        }
        if next.is_text() {
            if in_ranges(&TEXT_SEQ_START, c as u32) {
                return (1, Ctx::DEFAULT);
            }
            next = next.unset_text();
        } else if next.is_vs1_2_3() {
            if matches!(c, '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}') {
                return (2, Ctx::DEFAULT);
            }
            next = next.unset_vs1_2_3();
        }
        if next.ligature_transparent() {
            if c == '\u{200D}' {
                return (0, next.with_zwj());
            }
            if in_ranges(&LIGATURE_TRANSPARENT, c as u32) {
                return (0, next);
            }
        }
        if let Some(result) = ligature(c, next) {
            return result;
        }
    }
    lookup(c)
}

fn ligature(c: char, next: Ctx) -> Option<(i8, Ctx)> {
    let r = match (next, c) {
        (Ctx::ALEF, '\u{644}' | '\u{6B5}'..='\u{6B8}' | '\u{76A}' | '\u{8A6}' | '\u{8C7}') => {
            (0, Ctx::DEFAULT)
        }
        (Ctx::ALEF, _) if transparent_zero(c) => (0, Ctx::ALEF),
        (Ctx::ZWJ_HEBREW_LAMED, '\u{5D0}') => (0, Ctx::DEFAULT),
        (Ctx::KHMER, '\u{17D2}') => (-1, Ctx::DEFAULT),
        (Ctx::ZWJ_BUGINESE_YA, '\u{1A17}') => (0, Ctx::BUGINESE_I_ZWJ_YA),
        (Ctx::BUGINESE_I_ZWJ_YA, '\u{1A15}') => (0, Ctx::DEFAULT),
        (Ctx::TIFINAGH | Ctx::ZWJ_TIFINAGH, '\u{2D7F}') => (1, Ctx::TIFINAGH_JOINER),
        (Ctx::ZWJ_TIFINAGH, '\u{2D31}'..='\u{2D65}' | '\u{2D6F}') => (0, Ctx::DEFAULT),
        (Ctx::TIFINAGH_JOINER, '\u{2D31}'..='\u{2D65}' | '\u{2D6F}') => (-1, Ctx::DEFAULT),
        (Ctx::LISU_TONE, '\u{A4F8}'..='\u{A4FB}') => (0, Ctx::DEFAULT),
        (Ctx::ZWJ_OLD_TURKIC_I, '\u{10C32}') => (0, Ctx::DEFAULT),
        (Ctx::EMOJI_MODIFIER, _) if in_ranges(&MODIFIER_BASE, c as u32) => {
            (0, Ctx::EMOJI_PRESENTATION)
        }
        (Ctx::REGIONAL_INDICATOR | Ctx::SEVERAL_REGIONAL_INDICATOR, _) if is_ri(c) => {
            (1, Ctx::SEVERAL_REGIONAL_INDICATOR)
        }
        (
            Ctx::EMOJI_PRESENTATION
            | Ctx::SEVERAL_REGIONAL_INDICATOR
            | Ctx::EVEN_REGIONAL_INDICATOR_ZWJ_PRESENTATION
            | Ctx::ODD_REGIONAL_INDICATOR_ZWJ_PRESENTATION
            | Ctx::EMOJI_MODIFIER,
            '\u{200D}',
        ) => (0, Ctx::ZWJ_EMOJI_PRESENTATION),
        (Ctx::ZWJ_EMOJI_PRESENTATION, '\u{20E3}') => (0, Ctx::KEYCAP_ZWJ_EMOJI_PRESENTATION),
        (Ctx::VS16_ZWJ_EMOJI_PRESENTATION, _) if starts_emoji_seq(c) => {
            (0, Ctx::EMOJI_PRESENTATION)
        }
        (Ctx::VS16_KEYCAP_ZWJ_EMOJI_PRESENTATION, '0'..='9' | '#' | '*') => {
            (0, Ctx::EMOJI_PRESENTATION)
        }
        (Ctx::ZWJ_EMOJI_PRESENTATION, _) if is_ri(c) => {
            (1, Ctx::REGIONAL_INDICATOR_ZWJ_PRESENTATION)
        }
        (
            Ctx::REGIONAL_INDICATOR_ZWJ_PRESENTATION | Ctx::ODD_REGIONAL_INDICATOR_ZWJ_PRESENTATION,
            _,
        ) if is_ri(c) => (-1, Ctx::EVEN_REGIONAL_INDICATOR_ZWJ_PRESENTATION),
        (Ctx::EVEN_REGIONAL_INDICATOR_ZWJ_PRESENTATION, _) if is_ri(c) => {
            (3, Ctx::ODD_REGIONAL_INDICATOR_ZWJ_PRESENTATION)
        }
        (Ctx::ZWJ_EMOJI_PRESENTATION, '\u{1F3FB}'..='\u{1F3FF}') => (0, Ctx::EMOJI_MODIFIER),
        (Ctx::ZWJ_EMOJI_PRESENTATION, '\u{E007F}') => (0, Ctx::TAG_END),
        (Ctx::TAG_END, _) if is_tag_letter(c) => (0, Ctx::TAG_A1),
        (Ctx::TAG_A1, _) if is_tag_letter(c) => (0, Ctx::TAG_A2),
        (Ctx::TAG_A2, _) if is_tag_letter(c) => (0, Ctx::TAG_A3),
        (Ctx::TAG_A3, _) if is_tag_letter(c) => (0, Ctx::TAG_A4),
        (Ctx::TAG_A4, _) if is_tag_letter(c) => (0, Ctx::TAG_A5),
        (Ctx::TAG_A5, _) if is_tag_letter(c) => (0, Ctx::TAG_A6),
        (Ctx::TAG_END | Ctx::TAG_A1 | Ctx::TAG_A2 | Ctx::TAG_A3 | Ctx::TAG_A4, _)
            if is_tag_digit(c) =>
        {
            (0, Ctx::TAG_D1)
        }
        (Ctx::TAG_D1, _) if is_tag_digit(c) => (0, Ctx::TAG_D2),
        (Ctx::TAG_D2, _) if is_tag_digit(c) => (0, Ctx::TAG_D3),
        (Ctx::TAG_A3 | Ctx::TAG_A4 | Ctx::TAG_A5 | Ctx::TAG_A6 | Ctx::TAG_D3, '\u{1F3F4}') => {
            (0, Ctx::EMOJI_PRESENTATION)
        }
        (Ctx::ZWJ_EMOJI_PRESENTATION, _) if lookup(c).1 == Ctx::EMOJI_PRESENTATION => {
            (0, Ctx::EMOJI_PRESENTATION)
        }
        (Ctx::KIRAT_RAI_E, '\u{16D63}') => (0, Ctx::DEFAULT),
        (Ctx::KIRAT_RAI_E, '\u{16D67}') => (0, Ctx::KIRAT_RAI_AI),
        (Ctx::KIRAT_RAI_E, '\u{16D68}') => (1, Ctx::KIRAT_RAI_E),
        (Ctx::KIRAT_RAI_E, '\u{16D69}') => (0, Ctx::DEFAULT),
        (Ctx::KIRAT_RAI_AI, '\u{16D63}') => (0, Ctx::DEFAULT),
        _ => return None,
    };
    Some(r)
}

/// Display width of `s` in columns.
pub fn str_width(s: &str) -> usize {
    if s.is_ascii() {
        if !s.as_bytes().contains(&b'\r') {
            return s.len();
        }
        return s.len() - s.matches("\r\n").count();
    }
    s.chars()
        .rfold((0usize, Ctx::DEFAULT), |(sum, next), c| {
            let (add, ctx) = width_in_str(c, next);
            (sum.wrapping_add_signed(isize::from(add)), ctx)
        })
        .0
}

const HALFWIDTH_VOICED: char = '\u{FF9E}';
const HALFWIDTH_SEMI_VOICED: char = '\u{FF9F}';

/// Columns one grapheme cluster occupies in a cell grid. Halfwidth katakana sound marks take a
/// column of their own in terminals even though Unicode gives them none.
pub fn cluster_width(g: &str) -> u16 {
    if g.len() == 1 {
        return 1;
    }
    let marks = g
        .chars()
        .filter(|&c| c == HALFWIDTH_VOICED || c == HALFWIDTH_SEMI_VOICED)
        .count();
    (str_width(g) as u16).saturating_add(marks as u16)
}

const OTHER: u8 = 0;
const CR: u8 = 1;
const LF: u8 = 2;
const CONTROL: u8 = 3;
const EXTEND: u8 = 4;
const ZWJ: u8 = 5;
const RI: u8 = 6;
const PREPEND: u8 = 7;
const SPACING: u8 = 8;
const L: u8 = 9;
const V: u8 = 10;
const T: u8 = 11;
const LV: u8 = 12;
const LVT: u8 = 13;
const PICT: u8 = 0x10;
const INCB_MASK: u8 = 0x60;
const INCB_CONSONANT: u8 = 0x20;
const INCB_LINKER: u8 = 0x40;
const INCB_EXTEND: u8 = 0x60;

fn grapheme_props(c: char) -> u8 {
    let cp = c as u32;
    if cp < 0x7F {
        return match c {
            '\r' => CR,
            '\n' => LF,
            '\0'..='\x1F' => CONTROL,
            _ => OTHER,
        };
    }
    run_value(&GRAPHEME_STARTS, &GRAPHEME_VALUES, cp)
}

/// Iterator over the extended grapheme clusters of a string.
pub struct Graphemes<'a> {
    rest: &'a str,
}

pub fn graphemes(s: &str) -> Graphemes<'_> {
    Graphemes { rest: s }
}

impl<'a> Iterator for Graphemes<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let s = self.rest;
        let mut chars = s.char_indices();
        let (_, first) = chars.next()?;
        let mut prev = grapheme_props(first);
        let mut end = first.len_utf8();
        let mut ri_run = usize::from(prev & 0xF == RI);
        let mut pict_zwj = if prev & PICT != 0 { 1u8 } else { 0 };
        let mut incb = match prev & INCB_MASK {
            INCB_CONSONANT => 1u8,
            _ => 0,
        };
        for (i, c) in chars {
            let cur = grapheme_props(c);
            if is_boundary(prev, cur, ri_run, pict_zwj, incb) {
                break;
            }
            end = i + c.len_utf8();
            let class = cur & 0xF;
            ri_run = if class == RI { ri_run + 1 } else { 0 };
            pict_zwj = match (pict_zwj, class) {
                _ if cur & PICT != 0 => 1,
                (1, EXTEND) => 1,
                (1, ZWJ) => 2,
                _ => 0,
            };
            incb = match (cur & INCB_MASK, incb) {
                (INCB_CONSONANT, _) => 1,
                (INCB_LINKER, 1 | 2) => 2,
                (INCB_EXTEND, n @ (1 | 2)) => n,
                _ => 0,
            };
            prev = cur;
        }
        let (head, tail) = s.split_at(end);
        self.rest = tail;
        Some(head)
    }
}

/// `pict_zwj` is 2 after Extended_Pictographic Extend* ZWJ; `incb` is 1 after an Indic
/// consonant and 2 once a linker followed it.
fn is_boundary(prev: u8, cur: u8, ri_run: usize, pict_zwj: u8, incb: u8) -> bool {
    let (p, c) = (prev & 0xF, cur & 0xF);
    match (p, c) {
        (CR, LF) => false,
        (CR | LF | CONTROL, _) | (_, CR | LF | CONTROL) => true,
        (L, L | V | LV | LVT) | (LV | V, V | T) | (LVT | T, T) => false,
        (_, EXTEND | ZWJ | SPACING) | (PREPEND, _) => false,
        _ if incb == 2 && cur & INCB_MASK == INCB_CONSONANT => false,
        (ZWJ, _) if pict_zwj == 2 && cur & PICT != 0 => false,
        (RI, RI) => ri_run.is_multiple_of(2),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_of_common_cases() {
        assert_eq!(str_width("abc"), 3);
        assert_eq!(str_width("東京"), 4);
        assert_eq!(str_width("e\u{301}"), 1);
        assert_eq!(str_width("👨\u{200d}👩\u{200d}👧"), 2);
        assert_eq!(str_width("🇯🇵"), 2);
        assert_eq!(str_width("❤\u{fe0f}"), 2);
        assert_eq!(str_width("لا"), 1);
        assert_eq!(str_width("a\r\nb"), 3);
    }

    #[test]
    fn clusters_of_common_cases() {
        fn split(s: &str) -> Vec<&str> {
            graphemes(s).collect()
        }
        assert_eq!(split("ab"), ["a", "b"]);
        assert_eq!(split("e\u{301}x"), ["e\u{301}", "x"]);
        assert_eq!(split("\r\n\n"), ["\r\n", "\n"]);
        assert_eq!(split("🇯🇵🇺"), ["🇯🇵", "🇺"]);
        assert_eq!(split("👨\u{200d}👩!"), ["👨\u{200d}👩", "!"]);
        assert_eq!(split("क्ष"), ["क्ष"]);
        assert_eq!(
            split("\u{1100}\u{1161}\u{11a8}가"),
            ["\u{1100}\u{1161}\u{11a8}", "가"]
        );
        assert!(split("").is_empty());
    }
}
