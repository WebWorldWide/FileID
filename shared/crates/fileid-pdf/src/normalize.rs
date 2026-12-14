//! Unicode canonical composition (NFC) and combining-mark helpers for extracted text.

use std::borrow::Cow;
use std::cmp::Ordering;

use crate::unicode_tables::{COMBINING_CLASSES, COMPOSITIONS, DECOMPOSITIONS, NONSPACING_MARKS};

const HANGUL_S_BASE: u32 = 0xAC00;
const HANGUL_L_BASE: u32 = 0x1100;
const HANGUL_V_BASE: u32 = 0x1161;
const HANGUL_T_BASE: u32 = 0x11A7;
const HANGUL_L_COUNT: u32 = 19;
const HANGUL_V_COUNT: u32 = 21;
const HANGUL_T_COUNT: u32 = 28;
const HANGUL_N_COUNT: u32 = HANGUL_V_COUNT * HANGUL_T_COUNT;
const HANGUL_S_COUNT: u32 = HANGUL_L_COUNT * HANGUL_N_COUNT;
const FIRST_COMBINING: char = '\u{300}';

pub fn nfc(text: &str) -> Cow<'_, str> {
    if text.is_ascii() || text.chars().all(|c| c < FIRST_COMBINING) {
        return Cow::Borrowed(text);
    }
    let mut decomposed = Vec::with_capacity(text.len());
    for c in text.chars() {
        decompose(c, &mut decomposed);
    }
    order_marks(&mut decomposed);
    Cow::Owned(compose(&decomposed).into_iter().collect())
}

/// True for characters that only modify the character before them and take no room of their own.
pub fn is_nonspacing_mark(c: char) -> bool {
    NONSPACING_MARKS
        .binary_search_by(|&(lo, hi)| range_order(lo, hi, c))
        .is_ok()
}

fn range_order(lo: char, hi: char, c: char) -> Ordering {
    if hi < c {
        Ordering::Less
    } else if lo > c {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

fn combining_class(c: char) -> u8 {
    COMBINING_CLASSES
        .binary_search_by(|&(lo, hi, _)| range_order(lo, hi, c))
        .map_or(0, |i| COMBINING_CLASSES[i].2)
}

fn decompose(c: char, out: &mut Vec<char>) {
    let code = u32::from(c);
    if (HANGUL_S_BASE..HANGUL_S_BASE + HANGUL_S_COUNT).contains(&code) {
        let index = code - HANGUL_S_BASE;
        let parts = [
            HANGUL_L_BASE + index / HANGUL_N_COUNT,
            HANGUL_V_BASE + (index % HANGUL_N_COUNT) / HANGUL_T_COUNT,
            HANGUL_T_BASE + index % HANGUL_T_COUNT,
        ];
        let used = if index.is_multiple_of(HANGUL_T_COUNT) {
            2
        } else {
            3
        };
        out.extend(parts[..used].iter().filter_map(|&p| char::from_u32(p)));
        return;
    }
    match DECOMPOSITIONS.binary_search_by_key(&c, |&(from, _)| from) {
        Ok(i) => out.extend(DECOMPOSITIONS[i].1.chars()),
        Err(_) => out.push(c),
    }
}

fn order_marks(chars: &mut [char]) {
    let mut start = 0;
    while start < chars.len() {
        if combining_class(chars[start]) == 0 {
            start += 1;
            continue;
        }
        let end = chars[start..]
            .iter()
            .position(|&c| combining_class(c) == 0)
            .map_or(chars.len(), |len| start + len);
        sort_marks(&mut chars[start..end]);
        start = end;
    }
}

/// A stable sort of one run of marks by combining class. Runs are short, so insertion sort; a long run (mark spam)
/// takes a counting sort over the 256 classes, still linear. No `slice::sort` copy is compiled for it.
fn sort_marks(run: &mut [char]) {
    if run.len() <= 16 {
        for i in 1..run.len() {
            let mut j = i;
            while j > 0 && combining_class(run[j - 1]) > combining_class(run[j]) {
                run.swap(j - 1, j);
                j -= 1;
            }
        }
        return;
    }
    let mut starts = [0usize; 257];
    for &c in run.iter() {
        starts[usize::from(combining_class(c)) + 1] += 1;
    }
    for class in 1..starts.len() {
        starts[class] += starts[class - 1];
    }
    let mut sorted = vec!['\0'; run.len()];
    for &c in run.iter() {
        let slot = &mut starts[usize::from(combining_class(c))];
        sorted[*slot] = c;
        *slot += 1;
    }
    run.copy_from_slice(&sorted);
}

fn compose(chars: &[char]) -> Vec<char> {
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let mut starter: Option<usize> = None;
    let mut last_class = 0;
    for &c in chars {
        let class = combining_class(c);
        if let Some(at) = starter {
            let blocked = out.len() - 1 > at && (last_class == 0 || last_class >= class);
            if !blocked && let Some(joined) = compose_pair(out[at], c) {
                out[at] = joined;
                continue;
            }
        }
        if class == 0 {
            starter = Some(out.len());
        }
        last_class = class;
        out.push(c);
    }
    out
}

fn compose_pair(first: char, second: char) -> Option<char> {
    let (a, b) = (u32::from(first), u32::from(second));
    if (HANGUL_L_BASE..HANGUL_L_BASE + HANGUL_L_COUNT).contains(&a)
        && (HANGUL_V_BASE..HANGUL_V_BASE + HANGUL_V_COUNT).contains(&b)
    {
        let index = (a - HANGUL_L_BASE) * HANGUL_N_COUNT + (b - HANGUL_V_BASE) * HANGUL_T_COUNT;
        return char::from_u32(HANGUL_S_BASE + index);
    }
    let is_lv = (HANGUL_S_BASE..HANGUL_S_BASE + HANGUL_S_COUNT).contains(&a)
        && (a - HANGUL_S_BASE).is_multiple_of(HANGUL_T_COUNT);
    if is_lv && (HANGUL_T_BASE + 1..HANGUL_T_BASE + HANGUL_T_COUNT).contains(&b) {
        return char::from_u32(a + (b - HANGUL_T_BASE));
    }
    COMPOSITIONS
        .binary_search_by_key(&(first, second), |&(a, b, _)| (a, b))
        .ok()
        .map(|i| COMPOSITIONS[i].2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_letter_and_its_accent_become_one_character() {
        assert_eq!(nfc("e\u{301}"), "\u{e9}");
        assert_eq!(nfc("A\u{30a}ngstro\u{308}m"), "\u{c5}ngstr\u{f6}m");
    }

    #[test]
    fn marks_are_put_in_canonical_order_before_composing() {
        assert_eq!(nfc("a\u{302}\u{323}"), "\u{1ead}");
        assert_eq!(nfc("a\u{323}\u{302}"), "\u{1ead}");
    }

    #[test]
    fn precomposed_text_and_plain_text_are_unchanged() {
        assert_eq!(
            nfc("T\u{1ec6}NG VI\u{1ec6}T cafe"),
            "T\u{1ec6}NG VI\u{1ec6}T cafe"
        );
        assert!(matches!(nfc("plain ascii"), Cow::Borrowed(_)));
    }

    #[test]
    fn mark_runs_sort_like_the_standard_stable_sort() {
        let marks: Vec<char> = COMBINING_CLASSES
            .iter()
            .flat_map(|&(lo, hi, _)| [lo, hi])
            .collect();
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        for len in (0..40).chain([200, 1_000]) {
            for _ in 0..50 {
                let run: Vec<char> = (0..len)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        marks[(seed % marks.len() as u64) as usize]
                    })
                    .collect();
                let mut expected = run.clone();
                expected.sort_by_key(|&c| combining_class(c));
                let mut got = run;
                sort_marks(&mut got);
                assert_eq!(got, expected);
            }
        }
    }

    #[test]
    fn canonical_singletons_are_replaced() {
        assert_eq!(nfc("\u{212b}"), "\u{c5}");
        assert_eq!(nfc("\u{2126}"), "\u{3a9}");
    }

    #[test]
    fn compatibility_forms_are_left_alone() {
        assert_eq!(nfc("\u{fb01}\u{fe8e}\u{ff21}"), "\u{fb01}\u{fe8e}\u{ff21}");
    }

    #[test]
    fn hangul_jamo_compose_into_syllables() {
        assert_eq!(nfc("\u{1112}\u{1161}\u{11ab}"), "\u{d55c}");
        assert_eq!(nfc("\u{d55c}\u{1100}"), "\u{d55c}\u{1100}");
        assert_eq!(nfc("\u{ac00}\u{11a8}"), "\u{ac01}");
    }

    #[test]
    fn a_mark_with_no_base_stays_where_it_is() {
        assert_eq!(nfc("\u{301}x"), "\u{301}x");
        assert_eq!(nfc("x\u{301}\u{301}"), "x\u{301}\u{301}");
    }

    #[test]
    fn marks_are_recognised() {
        assert!(is_nonspacing_mark('\u{301}'));
        assert!(is_nonspacing_mark('\u{5b0}'));
        assert!(!is_nonspacing_mark('e'));
        assert!(!is_nonspacing_mark('\u{93f}'));
    }
}
