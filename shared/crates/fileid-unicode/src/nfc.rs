use crate::tables::{
    CJK0, CJK0_LOW, CJK0_PLANE2, CJK1, CJK1_LOW, CJK1_PLANE2, COMPOSE_INDEX, NFC_CJK_SUPPLEMENT, PAIR_FIRSTS,
    PAIR_KEYS, PAIR_SECONDS, PAIRS_SMP, PROPS, SECONDS, SINGLES, UNI_END, uni_lookup,
};
use std::borrow::Cow;

const QC_NO: u8 = 1;
const QC_MAYBE: u8 = 2;

const S_BASE: u32 = 0xAC00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11A7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = V_COUNT * T_COUNT;
const S_COUNT: u32 = L_COUNT * N_COUNT;

/// (canonical combining class, quick-check flags).
#[inline]
fn props(cp: u32) -> (u8, u8) {
    let p = if cp < UNI_END {
        PROPS[uni_lookup(cp) as usize]
    } else if (NFC_CJK_SUPPLEMENT.0..=NFC_CJK_SUPPLEMENT.1).contains(&cp) {
        PROPS[NFC_CJK_SUPPLEMENT.2 as usize]
    } else {
        return (0, 0);
    };
    (p.0, p.1)
}

/// First and second scalar of the BMP two-scalar decomposition at `i`.
#[inline]
fn bmp_pair(i: usize) -> (u32, u32) {
    (PAIR_FIRSTS[i] as u32, SECONDS[PAIR_SECONDS[i] as usize] as u32)
}

fn cjk(low: &[u16], plane2: &[u32], i: usize) -> Option<(u32, u32)> {
    let target = low[i] as u32;
    let high = if (plane2[i >> 5] >> (i & 31)) & 1 != 0 {
        0x20000
    } else {
        0
    };
    (target | high != 0).then_some((target | high, 0))
}

/// One level of canonical decomposition; a singleton has 0 as its second scalar.
fn decompose_once(cp: u32) -> Option<(u32, u32)> {
    if cp < 0xC0 {
        return None;
    }
    if cp < 0x10000 {
        if (S_BASE..S_BASE + S_COUNT).contains(&cp) {
            let s = cp - S_BASE;
            let t = s % T_COUNT;
            return Some(if t == 0 {
                (L_BASE + s / N_COUNT, V_BASE + (s % N_COUNT) / T_COUNT)
            } else {
                (cp - t, T_BASE + t)
            });
        }
        if (CJK0.0..=CJK0.1).contains(&cp) {
            return cjk(&CJK0_LOW, &CJK0_PLANE2, (cp - CJK0.0) as usize);
        }
        let key = cp as u16;
        if let Ok(i) = PAIR_KEYS.binary_search(&key) {
            return Some(bmp_pair(i));
        }
        return SINGLES
            .binary_search_by_key(&key, |w| (w >> 16) as u16)
            .ok()
            .map(|i| (SINGLES[i] & 0xFFFF, 0));
    }
    if (CJK1.0..=CJK1.1).contains(&cp) {
        return cjk(&CJK1_LOW, &CJK1_PLANE2, (cp - CJK1.0) as usize);
    }
    let i = PAIRS_SMP.binary_search_by_key(&cp, |w| (w >> 42) as u32).ok()?;
    let w = PAIRS_SMP[i];
    Some((((w >> 21) & 0x1F_FFFF) as u32, (w & 0x1F_FFFF) as u32))
}

/// The canonical decomposition of `c`, one level deep: `(first, Some(second))`, `(target, None)` for a
/// singleton, or `None`. Hangul syllables decompose algorithmically (LVT into LV and T).
pub fn canonical_decomposition(c: char) -> Option<(char, Option<char>)> {
    let (a, b) = decompose_once(c as u32)?;
    Some((char::from_u32(a)?, if b == 0 { None } else { Some(char::from_u32(b)?) }))
}

/// (first, second) and composite of the two-scalar decomposition at `pos` (BMP entries first).
#[inline]
fn pair_at(pos: usize) -> ((u32, u32), u32) {
    match PAIR_KEYS.get(pos) {
        Some(&key) => (bmp_pair(pos), key as u32),
        None => {
            let w = PAIRS_SMP[pos - PAIR_KEYS.len()];
            (
                (((w >> 21) & 0x1F_FFFF) as u32, (w & 0x1F_FFFF) as u32),
                (w >> 42) as u32,
            )
        }
    }
}

fn compose_pair(a: u32, b: u32) -> Option<u32> {
    if (L_BASE..L_BASE + L_COUNT).contains(&a) && (V_BASE..V_BASE + V_COUNT).contains(&b) {
        return Some(S_BASE + ((a - L_BASE) * V_COUNT + (b - V_BASE)) * T_COUNT);
    }
    if (S_BASE..S_BASE + S_COUNT).contains(&a)
        && (a - S_BASE).is_multiple_of(T_COUNT)
        && (T_BASE + 1..T_BASE + T_COUNT).contains(&b)
    {
        return Some(a + b - T_BASE);
    }
    let i = COMPOSE_INDEX
        .binary_search_by(|&pos| pair_at(pos as usize).0.cmp(&(a, b)))
        .ok()?;
    Some(pair_at(COMPOSE_INDEX[i] as usize).1)
}

/// Byte offset from which `s` has to be renormalized, or `None` when the quick check proves it NFC.
/// The offset is the last starter that cannot combine backwards, so the text before it is final.
fn first_unstable(s: &str) -> Option<usize> {
    let mut starter = 0;
    let mut last_ccc = 0;
    for (i, c) in s.char_indices() {
        let cp = c as u32;
        if cp < 0x300 {
            starter = i;
            last_ccc = 0;
            continue;
        }
        let (ccc, flags) = props(cp);
        if flags & (QC_NO | QC_MAYBE) != 0 || (ccc != 0 && last_ccc > ccc) {
            return Some(starter);
        }
        if ccc == 0 {
            starter = i;
        }
        last_ccc = ccc;
    }
    None
}

/// Scalar, combining class, and whether it may combine with a preceding starter.
type Unit = (u32, u8, bool);

fn decompose(cp: u32, buf: &mut Vec<Unit>) {
    if let Some((a, b)) = decompose_once(cp) {
        decompose(a, buf);
        if b != 0 {
            decompose(b, buf);
        }
        return;
    }
    let (ccc, flags) = if cp < 0x300 { (0, 0) } else { props(cp) };
    let mut i = buf.len();
    buf.push((cp, ccc, flags & QC_MAYBE != 0));
    // Canonical ordering: a stable insertion sort of each run of non-starters by combining class.
    while ccc != 0 && i > 0 && buf[i - 1].1 > ccc {
        buf.swap(i - 1, i);
        i -= 1;
    }
}

fn compose(buf: &mut Vec<Unit>) {
    let mut starter: Option<usize> = None;
    let mut w = 0;
    for r in 0..buf.len() {
        let unit = buf[r];
        if let Some(st) = starter
            && unit.2
            && (w == st + 1 || buf[w - 1].1 < unit.1)
            && let Some(composite) = compose_pair(buf[st].0, unit.0)
        {
            buf[st].0 = composite;
            continue;
        }
        if unit.1 == 0 {
            starter = Some(w);
        }
        buf[w] = unit;
        w += 1;
    }
    buf.truncate(w);
}

/// `s` in Unicode Normalization Form C. Text that is already NFC by the quick check (ASCII, composed
/// accents, most scripts) is returned borrowed without a copy.
pub fn nfc(s: &str) -> Cow<'_, str> {
    if s.is_ascii() {
        return Cow::Borrowed(s);
    }
    let Some(start) = first_unstable(s) else {
        return Cow::Borrowed(s);
    };
    let tail = &s[start..];
    let mut buf: Vec<Unit> = Vec::with_capacity(tail.len() + 4);
    for c in tail.chars() {
        decompose(c as u32, &mut buf);
    }
    compose(&mut buf);
    let mut out = String::with_capacity(s.len());
    out.push_str(&s[..start]);
    out.extend(buf.iter().filter_map(|u| char::from_u32(u.0)));
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_check_borrows_normalized_text() {
        for s in [
            "",
            "plain.txt",
            "caf\u{e9}.jpg",
            "\u{d55c}\u{ad6d}\u{c5b4}",
            "\u{65e5}\u{672c}",
        ] {
            assert!(matches!(nfc(s), Cow::Borrowed(_)), "{s:?}");
        }
    }

    #[test]
    fn composes_latin_stacked_hangul_and_reorders() {
        assert_eq!(nfc("cafe\u{301}"), "caf\u{e9}");
        assert_eq!(nfc("U\u{308}\u{304}"), "\u{1d5}");
        assert_eq!(nfc("e\u{302}\u{323}"), "\u{1ec7}");
        assert_eq!(nfc("e\u{323}\u{302}"), "\u{1ec7}");
        assert_eq!(nfc("\u{1112}\u{1161}\u{11ab}"), "\u{d55c}");
        assert_eq!(nfc("a\u{301}\u{328}"), "\u{105}\u{301}");
        assert_eq!(nfc("\u{212b}"), "\u{c5}");
        assert_eq!(nfc("\u{2f800}"), "\u{4e3d}");
        assert_eq!(nfc("\u{fa6c}"), "\u{242ee}");
        assert_eq!(nfc("\u{344}"), "\u{308}\u{301}");
        assert_eq!(nfc("\u{105d2}\u{307}"), "\u{105c9}");
        assert_eq!(nfc("/a/b/re\u{301}sume\u{301}.pdf"), "/a/b/r\u{e9}sum\u{e9}.pdf");
    }

    #[test]
    fn decomposition_is_one_level() {
        assert_eq!(canonical_decomposition('\u{1d5}'), Some(('\u{dc}', Some('\u{304}'))));
        assert_eq!(
            canonical_decomposition('\u{d55c}'),
            Some(('\u{d558}', Some('\u{11ab}')))
        );
        assert_eq!(canonical_decomposition('\u{212b}'), Some(('\u{c5}', None)));
        assert_eq!(canonical_decomposition('a'), None);
    }
}
