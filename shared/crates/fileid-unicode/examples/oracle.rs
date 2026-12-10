//! Reads lines of space-separated hex scalars and prints `grapheme count;NFC as hex` per line, for
//! tools/verify.py to compare with Swift and Python.
use std::io::{BufRead, Write};

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for line in stdin.lock().lines() {
        let line = line.expect("stdin");
        let s: String = line
            .split_whitespace()
            .filter_map(|h| char::from_u32(u32::from_str_radix(h, 16).ok()?))
            .collect();
        let nfc: Vec<String> = fileid_unicode::nfc(&s)
            .chars()
            .map(|c| format!("{:04X}", c as u32))
            .collect();
        let count = fileid_unicode::grapheme_count(&s);
        if s.chars().all(fileid_unicode::is_single_scalar_cluster) {
            assert_eq!(count, s.chars().count(), "{line}");
        }
        let clusters: Vec<(usize, &str)> = fileid_unicode::grapheme_indices(&s).collect();
        assert_eq!(clusters.len(), count, "{line}");
        assert!(
            clusters
                .iter()
                .all(|&(i, c)| s[i..].starts_with(c) && fileid_unicode::grapheme_count(c) == 1),
            "{line}"
        );
        assert_eq!(clusters.iter().map(|c| c.1).collect::<String>(), s, "{line}");
        writeln!(out, "{count};{}", nfc.join(" ")).expect("stdout");
    }
}
