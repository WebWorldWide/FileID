//! Mutator and per-document check shared by the fuzz test binaries.

use std::time::Duration;

use fileid_pdf::{Document, Limits};

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

fn fuzz_limits() -> Limits {
    Limits {
        deadline: Duration::from_millis(1500),
        ..Limits::default()
    }
}

pub fn exercise(bytes: Vec<u8>) {
    if let Ok(doc) = Document::open_with(bytes, fuzz_limits()) {
        let _ = doc.page_count();
        let _ = doc.metadata();
        let _ = doc.text_report(1 << 20);
        let _ = doc.page_text(0);
    }
}

const INTERESTING: &[&[u8]] = &[
    b"4294967295",
    b"-1",
    b"2147483648",
    b"999999999999",
    b"0",
    b"65536",
    b"18446744073709551616",
    b"1000000000",
];

pub fn mutate(rng: &mut Rng, base: &[u8]) -> Vec<u8> {
    let mut out = base.to_vec();
    for _ in 0..1 + rng.below(4) {
        if out.is_empty() {
            out.push(rng.next() as u8);
            continue;
        }
        let at = rng.below(out.len());
        match rng.below(9) {
            0 => out[at] ^= 1 << rng.below(8),
            1 => out[at] = rng.next() as u8,
            2 => out[at] = [0, 0xFF, b'(', b')', b'<', b'>', b'[', b'/'][rng.below(8)],
            3 => {
                let n = 1 + rng.below(16);
                out.splice(at..at, (0..n).map(|_| rng.next() as u8));
            }
            4 => {
                let end = (at + 1 + rng.below(64)).min(out.len());
                out.drain(at..end);
            }
            5 => {
                let end = (at + 1 + rng.below(64)).min(out.len());
                let copy = out[at..end].to_vec();
                let to = rng.below(out.len());
                out.splice(to..to, copy);
            }
            6 => out.truncate(at),
            7 => replace_number(rng, &mut out, at),
            _ => {
                let word = [
                    b"/Length ".as_slice(),
                    b"/Prev ",
                    b"/Kids ",
                    b"/Count ",
                    b"/W ",
                    b"/Index ",
                    b"/N ",
                    b"/First ",
                ][rng.below(8)];
                out.splice(at..at, word.iter().copied());
            }
        }
    }
    out
}

fn replace_number(rng: &mut Rng, out: &mut Vec<u8>, from: usize) {
    let Some(start) = (from..out.len()).find(|&i| out[i].is_ascii_digit()) else {
        return;
    };
    let end = (start..out.len())
        .find(|&i| !out[i].is_ascii_digit())
        .unwrap_or(out.len());
    let value = INTERESTING[rng.below(INTERESTING.len())];
    out.splice(start..end, value.iter().copied());
}
