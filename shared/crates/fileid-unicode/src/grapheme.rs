use crate::tables::{GCB_HIGH, PROPS, UNI_END, uni_lookup};

/// Grapheme-break classes; the first sixteen are the table values (see `GCB` in tools/gen_tables.py).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gcb {
    Other,
    Cr,
    Lf,
    Control,
    Extend,
    /// Extend with Indic_Conjunct_Break=Extend.
    ExtendInCb,
    /// Extend with Indic_Conjunct_Break=Linker.
    Linker,
    Zwj,
    Ri,
    Prepend,
    SpacingMark,
    L,
    V,
    T,
    ExtPict,
    /// Other with Indic_Conjunct_Break=Consonant.
    Consonant,
    Lv,
    Lvt,
}

const TABLE_CLASSES: [Gcb; 16] = [
    Gcb::Other,
    Gcb::Cr,
    Gcb::Lf,
    Gcb::Control,
    Gcb::Extend,
    Gcb::ExtendInCb,
    Gcb::Linker,
    Gcb::Zwj,
    Gcb::Ri,
    Gcb::Prepend,
    Gcb::SpacingMark,
    Gcb::L,
    Gcb::V,
    Gcb::T,
    Gcb::ExtPict,
    Gcb::Consonant,
];

#[inline]
fn class(c: char) -> Gcb {
    let cp = c as u32;
    if cp < 0x300 {
        return match cp {
            0x0D => Gcb::Cr,
            0x0A => Gcb::Lf,
            0..=0x1F | 0x7F..=0x9F | 0xAD => Gcb::Control,
            0xA9 | 0xAE => Gcb::ExtPict,
            _ => Gcb::Other,
        };
    }
    if (0xAC00..=0xD7A3).contains(&cp) {
        return if (cp - 0xAC00).is_multiple_of(28) {
            Gcb::Lv
        } else {
            Gcb::Lvt
        };
    }
    let v = if cp < UNI_END {
        PROPS[uni_lookup(cp) as usize].2
    } else {
        GCB_HIGH.iter().find(|r| r.0 <= cp && cp <= r.1).map_or(0, |r| r.2)
    };
    TABLE_CLASSES[v as usize]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pict {
    None,
    /// Extended_Pictographic Extend*
    Seen,
    /// Extended_Pictographic Extend* ZWJ
    Zwj,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Conjunct {
    None,
    /// InCB Consonant followed only by InCB Extend.
    Consonant,
    /// InCB Consonant [Extend Linker]* Linker [Extend Linker]*
    Linked,
}

/// UAX #29 GB3-GB999: no break between `prev` and `cur`.
#[inline]
fn joins(prev: Gcb, cur: Gcb, ri_odd: bool, pict: Pict, conjunct: Conjunct) -> bool {
    use Gcb::*;
    match (prev, cur) {
        (Cr, Lf) => true,
        (Control | Cr | Lf, _) | (_, Control | Cr | Lf) => false,
        (L, L | V | Lv | Lvt) | (Lv | V, V | T) | (Lvt | T, T) => true,
        (_, Extend | ExtendInCb | Linker | Zwj | SpacingMark) | (Prepend, _) => true,
        (_, Consonant) if conjunct == Conjunct::Linked => true,
        (Zwj, ExtPict) => pict == Pict::Zwj,
        (Ri, Ri) => ri_odd,
        _ => false,
    }
}

/// The UAX #29 state carried from one scalar to the next.
#[derive(Clone, Copy)]
struct Breaker {
    prev: Option<Gcb>,
    ri_odd: bool,
    pict: Pict,
    conjunct: Conjunct,
}

impl Breaker {
    const START: Self = Self {
        prev: None,
        ri_odd: false,
        pict: Pict::None,
        conjunct: Conjunct::None,
    };
    const AFTER_OTHER: Self = Self {
        prev: Some(Gcb::Other),
        ..Self::START
    };

    /// Feeds the next scalar; true when a cluster starts at it.
    #[inline]
    fn feed(&mut self, c: char) -> bool {
        let cur = class(c);
        // Other joins only a preceding Prepend, and clears every state.
        if cur == Gcb::Other {
            let boundary = self.prev != Some(Gcb::Prepend);
            *self = Self::AFTER_OTHER;
            return boundary;
        }
        let boundary = !self
            .prev
            .is_some_and(|p| joins(p, cur, self.ri_odd, self.pict, self.conjunct));
        self.pict = match cur {
            Gcb::ExtPict => Pict::Seen,
            Gcb::Extend | Gcb::ExtendInCb | Gcb::Linker if self.pict == Pict::Seen => Pict::Seen,
            Gcb::Zwj if self.pict == Pict::Seen => Pict::Zwj,
            _ => Pict::None,
        };
        self.conjunct = match cur {
            Gcb::Consonant => Conjunct::Consonant,
            Gcb::Linker if self.conjunct != Conjunct::None => Conjunct::Linked,
            Gcb::ExtendInCb | Gcb::Zwj => self.conjunct,
            _ => Conjunct::None,
        };
        self.ri_odd = cur == Gcb::Ri && !self.ri_odd;
        self.prev = Some(cur);
        boundary
    }
}

/// True when `c` never joins a neighbour that also passes this test (Other, Control except CR,
/// Extended_Pictographic, InCB Consonant, Hangul syllables): text made only of such scalars has one cluster per scalar,
/// so its clusters are its `chars()`.
#[inline]
pub fn is_single_scalar_cluster(c: char) -> bool {
    if (c as u32) < 0x300 {
        return c != '\r';
    }
    matches!(
        class(c),
        Gcb::Other | Gcb::Control | Gcb::ExtPict | Gcb::Consonant | Gcb::Lv | Gcb::Lvt
    )
}

/// Finds cluster starts one scalar at a time, for callers that walk `chars()` themselves.
#[derive(Clone, Copy)]
pub struct GraphemeBreaker(Breaker);

impl GraphemeBreaker {
    pub const fn new() -> Self {
        Self(Breaker::START)
    }

    /// Feeds the next scalar of the text; true when a cluster starts at it.
    #[inline]
    pub fn starts_cluster(&mut self, c: char) -> bool {
        if (' '..='~').contains(&c) {
            let boundary = self.0.prev != Some(Gcb::Prepend);
            self.0 = Breaker::AFTER_OTHER;
            return boundary;
        }
        self.0.feed(c)
    }
}

impl Default for GraphemeBreaker {
    fn default() -> Self {
        Self::new()
    }
}

/// Number of extended grapheme clusters in `s`, as Swift's `String.count` gives it.
pub fn grapheme_count(s: &str) -> usize {
    if s.is_ascii() {
        let bytes = s.as_bytes();
        if !bytes.contains(&b'\r') {
            return bytes.len();
        }
        return bytes.len() - bytes.windows(2).filter(|w| *w == b"\r\n").count();
    }
    let bytes = s.as_bytes();
    let mut breaker = Breaker::START;
    let mut count = 0;
    let mut i = 0;
    while i < bytes.len() {
        // Printable ASCII is Other: a cluster starts at it unless a Prepend precedes, and it resets every state.
        if (0x20..0x7F).contains(&bytes[i]) {
            count += usize::from(breaker.prev != Some(Gcb::Prepend));
            breaker = Breaker::AFTER_OTHER;
            i += 1;
            continue;
        }
        let Some(c) = s[i..].chars().next() else { break };
        count += usize::from(breaker.feed(c));
        i += c.len_utf8();
    }
    count
}

/// The extended grapheme clusters of `s` with their byte offsets, as Swift's `Character`s.
pub fn grapheme_indices(s: &str) -> GraphemeIndices<'_> {
    GraphemeIndices {
        s,
        pos: 0,
        fed: false,
        breaker: Breaker::START,
    }
}

/// Iterator returned by [`grapheme_indices`].
pub struct GraphemeIndices<'a> {
    s: &'a str,
    pos: usize,
    /// The scalar at `pos` already went through the breaker.
    fed: bool,
    breaker: Breaker,
}

impl<'a> Iterator for GraphemeIndices<'a> {
    type Item = (usize, &'a str);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let start = self.pos;
        let bytes = self.s.as_bytes();
        // A printable ASCII scalar followed by ASCII (or the end) is a cluster of its own.
        if bytes.get(start).is_some_and(|b| (0x20..0x7F).contains(b))
            && bytes.get(start + 1).is_none_or(|b| b.is_ascii())
        {
            self.breaker = Breaker::AFTER_OTHER;
            self.pos = start + 1;
            self.fed = false;
            return Some((start, &self.s[start..self.pos]));
        }
        let mut chars = self.s[start..].char_indices();
        let (_, first) = chars.next()?;
        if !self.fed {
            self.breaker.feed(first);
        }
        for (offset, c) in chars {
            if self.breaker.feed(c) {
                self.pos = start + offset;
                self.fed = true;
                return Some((start, &self.s[start..self.pos]));
            }
        }
        self.pos = self.s.len();
        self.fed = false;
        Some((start, &self.s[start..]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_clusters() {
        let cases: &[(&str, usize)] = &[
            ("", 0),
            ("abc", 3),
            ("a\r\nb", 3),
            ("e\u{301}", 1),
            ("\u{1112}\u{1161}\u{11ab}", 1),
            ("\u{d55c}\u{ad6d}", 2),
            ("\u{1f1e9}\u{1f1ea}\u{1f1eb}", 2),
            ("\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}", 1),
            ("\u{1f44d}\u{1f3fd}", 1),
            ("\u{915}\u{94d}\u{937}", 1),
            ("\u{915}\u{94d}\u{200d}\u{937}", 1),
            ("\u{600}1", 1),
            ("\u{915}\u{93f}", 1),
            ("a\u{200d}\u{1f600}", 2),
            ("\u{600}a\u{600}\u{600}b c", 4),
            ("\u{1f1e9}a\u{1f1ea}\u{1f1eb}", 3),
        ];
        for &(s, n) in cases {
            assert_eq!(grapheme_count(s), n, "{s:?}");
        }
    }

    #[test]
    fn follows_swift_where_it_departs_from_uax29_17() {
        // Kirat Rai vowel signs are not V to Swift, and U+1039 (Myanmar virama) does not link conjuncts.
        assert_eq!(grapheme_count("\u{16d63}\u{16d67}"), 2);
        assert_eq!(grapheme_count("\u{1000}\u{1039}\u{1000}"), 2);
    }

    #[test]
    fn indices_split_where_count_counts() {
        let s = "Ve\u{301}ro\u{1f468}\u{200d}\u{1f469}\r\n\u{1f1e9}\u{1f1ea}\u{1f1eb}!";
        let parts: Vec<(usize, &str)> = grapheme_indices(s).collect();
        assert_eq!(parts.len(), grapheme_count(s));
        assert_eq!(parts.iter().map(|p| p.1).collect::<String>(), s);
        assert_eq!(parts[1], (1, "e\u{301}"));
        assert_eq!(parts[4].1, "\u{1f468}\u{200d}\u{1f469}");
        assert_eq!(parts[5].1, "\r\n");
        assert_eq!(parts[6].1, "\u{1f1e9}\u{1f1ea}");
        assert_eq!(grapheme_indices("").next(), None);
    }

    #[test]
    fn single_scalar_text_has_one_cluster_per_scalar() {
        for s in [
            "caf\u{e9} \u{2019}s \u{2013} \u{4e00}\u{a9}",
            "\u{915}\u{937}",
            "a\u{1f600}b",
        ] {
            assert!(s.chars().all(is_single_scalar_cluster), "{s:?}");
            assert_eq!(grapheme_count(s), s.chars().count(), "{s:?}");
        }
        for c in [
            '\r',
            '\u{301}',
            '\u{200d}',
            '\u{94d}',
            '\u{1100}',
            '\u{1161}',
            '\u{11a8}',
            '\u{1f1e6}',
            '\u{600}',
            '\u{903}',
        ] {
            assert!(!is_single_scalar_cluster(c), "{c:?}");
        }
    }

    #[test]
    fn accented_forty_letter_label_is_forty() {
        let label = "e\u{301}".repeat(40);
        assert_eq!(label.chars().count(), 80);
        assert_eq!(grapheme_count(&label), 40);
    }
}
