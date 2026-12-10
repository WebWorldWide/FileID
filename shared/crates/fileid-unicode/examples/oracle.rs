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
        assert_eq!(fileid_unicode::grapheme_indices(&s).count(), count, "{line}");
        writeln!(out, "{count};{}", nfc.join(" ")).expect("stdout");
    }
}
