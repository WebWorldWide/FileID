//! Seeded property tests: `check` runs a property over generated inputs. It does not shrink a failure; it prints the
//! case's seed and full input instead, and `FILEID_PROP_SEED=<seed>` replays that input as case 0.

use std::fmt::Debug;
use std::ops::RangeInclusive;

pub(crate) const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
pub(crate) const DIGITS: &str = "0123456789";
pub(crate) const ALNUM: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

pub(crate) struct Gen {
    state: u64,
}

impl Gen {
    pub(crate) fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub(crate) fn u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(crate) fn u32(&mut self) -> u32 {
        (self.u64() >> 32) as u32
    }

    pub(crate) fn u8(&mut self) -> u8 {
        (self.u64() >> 56) as u8
    }

    pub(crate) fn bool(&mut self) -> bool {
        self.u64() >> 63 == 1
    }

    /// Uniform in the range; the multiply-shift bias is at most span / 2^64.
    pub(crate) fn range(&mut self, range: RangeInclusive<u64>) -> u64 {
        let (low, high) = range.into_inner();
        let span = u128::from(high - low) + 1;
        low + ((u128::from(self.u64()) * span) >> 64) as u64
    }

    pub(crate) fn usize(&mut self, range: RangeInclusive<usize>) -> usize {
        self.range(*range.start() as u64..=*range.end() as u64) as usize
    }

    pub(crate) fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.usize(0..=items.len() - 1)].clone()
    }

    pub(crate) fn vec<T>(&mut self, len: RangeInclusive<usize>, mut item: impl FnMut(&mut Gen) -> T) -> Vec<T> {
        let n = self.usize(len);
        (0..n).map(|_| item(self)).collect()
    }

    pub(crate) fn bytes(&mut self, len: RangeInclusive<usize>) -> Vec<u8> {
        self.vec(len, Gen::u8)
    }

    /// `len` characters from `alphabet`, a third of them from its punctuation: separators and dots find more bugs
    /// than letters (proptest weighted them likewise).
    pub(crate) fn string(&mut self, alphabet: &str, len: RangeInclusive<usize>) -> String {
        let chars: Vec<char> = alphabet.chars().collect();
        let punctuation: Vec<char> = chars.iter().copied().filter(|c| !c.is_ascii_alphanumeric()).collect();
        let n = self.usize(len);
        (0..n)
            .map(|_| {
                if !punctuation.is_empty() && self.range(0..=2) == 0 {
                    self.pick(&punctuation)
                } else {
                    self.pick(&chars)
                }
            })
            .collect()
    }

    /// Any scalar value that is not a control character: a fifth from characters that break escaping and encoding,
    /// and a fifth each of 1-, 2-, 3- and 4-byte UTF-8, so every encoded length shows up in a short string.
    pub(crate) fn non_control_char(&mut self) -> char {
        const TRICKY: &[char] = &[
            '/', '\\', '"', '\'', '`', '$', '.', '*', '{', '}', ':', '?', '%', '=', '&', '<', '>', '|', '\u{A5}',
            '\u{468}', '\u{23A}', '\u{2028}', '\u{2029}', '\u{FEFF}', '\u{FFFD}', '\u{202E}', '\u{1F574}',
        ];
        loop {
            let code = match self.range(0..=4) {
                0 => return self.pick(TRICKY),
                1 => self.range(0x20..=0x7E),
                2 => self.range(0xA0..=0x7FF),
                3 => self.range(0x800..=0xFFFF),
                _ => self.range(0x1_0000..=0x10_FFFF),
            };
            if let Some(c) = char::from_u32(code as u32) {
                return c;
            }
        }
    }

    pub(crate) fn non_control_string(&mut self, len: RangeInclusive<usize>) -> String {
        let n = self.usize(len);
        (0..n).map(|_| self.non_control_char()).collect()
    }
}

fn name_seed(name: &str) -> u64 {
    name.bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3))
}

fn env_seed() -> Option<u64> {
    let raw = std::env::var("FILEID_PROP_SEED").ok()?;
    let raw = raw.trim();
    let parsed = match raw.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => raw.parse(),
    };
    Some(parsed.unwrap_or_else(|_| panic!("FILEID_PROP_SEED={raw} is not a u64")))
}

struct FailureReport<'a, T: Debug> {
    name: &'a str,
    case: u32,
    seed: u64,
    input: &'a T,
}

impl<T: Debug> Drop for FailureReport<'_, T> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!(
                "property {} failed at case {} (seed {}); rerun with FILEID_PROP_SEED={} to replay it as case 0\ninput: {:?}",
                self.name, self.case, self.seed, self.seed, self.input
            );
        }
    }
}

/// Runs `property` (which panics on failure) over `cases` inputs from `generate`. Seeds come from `name` unless
/// `FILEID_PROP_SEED` is set; case `i` uses `base + i`, so a printed seed reproduces its case exactly.
pub(crate) fn check<T: Debug>(name: &str, cases: u32, generate: impl Fn(&mut Gen) -> T, property: impl Fn(&T)) {
    let base = env_seed().unwrap_or_else(|| name_seed(name));
    for case in 0..cases {
        let seed = base.wrapping_add(u64::from(case));
        let input = generate(&mut Gen::new(seed));
        let _report = FailureReport { name, case, seed, input: &input };
        property(&input);
    }
}

mod tests {
    use super::*;

    #[test]
    fn same_seed_same_values() {
        let mut a = Gen::new(42);
        let mut b = Gen::new(42);
        for _ in 0..100 {
            assert_eq!(a.u64(), b.u64());
        }
    }

    #[test]
    fn ranges_and_lengths_cover_both_ends() {
        let mut g = Gen::new(7);
        let mut seen = [false; 6];
        let mut lens = [false; 9];
        for _ in 0..2_000 {
            seen[g.usize(0..=5)] = true;
            let s = g.string(LOWER, 1..=8);
            assert!(s.chars().all(|c| c.is_ascii_lowercase()));
            lens[s.len()] = true;
        }
        assert!(seen.iter().all(|&s| s));
        assert!(lens[1..].iter().all(|&s| s) && !lens[0]);
        let alphabet = format!("{ALNUM}/");
        let slashes = (0..300).filter(|_| g.string(&alphabet, 1..=1) == "/").count();
        assert!((80..=130).contains(&slashes), "{slashes}");
        assert_eq!(g.range(u64::MAX..=u64::MAX), u64::MAX);
        let _ = g.range(0..=u64::MAX);
    }

    #[test]
    fn non_control_chars_span_every_utf8_length() {
        let mut g = Gen::new(1);
        let mut widths = [0usize; 5];
        for _ in 0..3_000 {
            let c = g.non_control_char();
            assert!(!c.is_control());
            widths[c.len_utf8()] += 1;
        }
        assert!(widths[1..].iter().all(|&n| n > 500), "{widths:?}");
    }

    #[test]
    fn case_seed_replays_the_same_input() {
        let base = name_seed("replay");
        let fifth = Gen::new(base.wrapping_add(5)).bytes(0..=50);
        assert_eq!(Gen::new(base.wrapping_add(5)).bytes(0..=50), fifth);
    }
}
