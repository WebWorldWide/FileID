//! Differential check of the TUI's own terminal stack against the crates it replaced:
//! display width of every code point and of random mixed-script strings against
//! unicode-width, grapheme clusters against unicode-segmentation, per-cluster cell width
//! against ratatui's `CellWidth`, and layout splits against ratatui's solver.
//!
//! usage: tui_parity [random-strings] [seed]
#![allow(dead_code)]

#[path = "../../../../../platforms/tui/src/term/layout.rs"]
mod layout;
#[path = "../../../../../platforms/tui/src/term/unicode.rs"]
mod unicode;
#[rustfmt::skip]
#[path = "../../../../../platforms/tui/src/term/unicode_tables.rs"]
mod unicode_tables;

use ratatui::buffer::CellWidth as _;
use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Code points that drive the width and segmentation state machines.
const INTERESTING: &[u32] = &[
    0x0A, 0x0D, 0x09, 0x1B, 0x7F, 0x85, 0xA0, 0xAD, 0x20, 0x41, 0x61, 0x301, 0x34F, 0x200B, 0x200C,
    0x200D, 0x2060, 0xFE0E, 0xFE0F, 0xFE01, 0x20E3, 0x1F1E6, 0x1F1EF, 0x1F1F5, 0x1F1FA, 0x1F1F8,
    0x1F3FB, 0x1F3FF, 0x1F468, 0x1F469, 0x1F467, 0x1F3F4, 0xE0067, 0xE0062, 0xE0065, 0xE006E,
    0xE007F, 0xE0031, 0x2764, 0x263A, 0x2618, 0x23, 0x2A, 0x30, 0x39, 0x2018, 0x201D, 0x1100,
    0x1161, 0x11A8, 0xAC00, 0xAC01, 0x915, 0x937, 0x94D, 0x93F, 0x940, 0x902, 0x627, 0x644, 0x622,
    0x5D0, 0x5DC, 0x5B4, 0x1780, 0x17D2, 0x17B6, 0x1A10, 0x1A17, 0x1A15, 0x2D31, 0x2D7F, 0x2D6F,
    0x2D68, 0x2D6E, 0x2D70, 0x2D7E, 0xA4FC, 0xA4F8, 0x10C03, 0x10C32, 0x16D67, 0x16D68, 0x16D63,
    0x16D69, 0x600, 0x110BD, 0x4E00, 0x6771, 0x3042, 0xFF21, 0xFF76, 0xFF9E, 0xFF9F, 0x1F600,
    0x1F44D, 0x1F9D1, 0x1F91D, 0x2695, 0x1F52C, 0x26A7, 0x2640, 0x2642, 0x1F308, 0xE01EF, 0x180B,
    0x17B4, 0x1D173, 0xD7B0, 0x11D46, 0x1F1E6, 0x1FAF1, 0x1FAF2, 0x3030, 0x303D, 0x2122, 0xA9,
    0x1F004, 0x1F0CF,
];

fn random_char(rng: &mut Rng) -> char {
    loop {
        let cp = match rng.below(10) {
            0..=5 => INTERESTING[rng.below(INTERESTING.len())],
            6 => rng.below(0x80) as u32,
            7 => rng.below(0x3000) as u32,
            8 => 0x1F000 + rng.below(0x1000) as u32,
            _ => rng.below(0x110000) as u32,
        };
        if let Some(c) = char::from_u32(cp) {
            return c;
        }
    }
}

fn check_unicode(strings: usize, seed: u64) -> bool {
    let mut ok = true;
    let mut width_mismatch = 0;
    for cp in 0..=0x10FFFFu32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        let s = c.to_string();
        if s.width() != unicode::str_width(&s) {
            width_mismatch += 1;
            if width_mismatch <= 10 {
                eprintln!(
                    "width U+{cp:04X}: crate {} own {}",
                    s.width(),
                    unicode::str_width(&s)
                );
            }
        }
    }
    println!("code points: {width_mismatch} width mismatches over all 1,112,064 scalar values");
    ok &= width_mismatch == 0;

    let mut rng = Rng(seed | 1);
    let (mut w_bad, mut g_bad, mut c_bad, mut clusters) = (0, 0, 0, 0usize);
    for _ in 0..strings {
        let len = 1 + rng.below(12);
        let s: String = (0..len).map(|_| random_char(&mut rng)).collect();
        if s.width() != unicode::str_width(&s) {
            w_bad += 1;
            if w_bad <= 10 {
                eprintln!(
                    "width {s:?}: crate {} own {}",
                    s.width(),
                    unicode::str_width(&s)
                );
            }
        }
        let theirs: Vec<&str> = s.graphemes(true).collect();
        let ours: Vec<&str> = unicode::graphemes(&s).collect();
        if theirs != ours {
            g_bad += 1;
            if g_bad <= 10 {
                eprintln!("graphemes {s:?}: crate {theirs:?} own {ours:?}");
            }
        }
        for g in theirs {
            clusters += 1;
            if g.cell_width() != unicode::cluster_width(g) {
                c_bad += 1;
                if c_bad <= 10 {
                    eprintln!(
                        "cell width {g:?}: ratatui {} own {}",
                        g.cell_width(),
                        unicode::cluster_width(g)
                    );
                }
            }
        }
    }
    println!(
        "random strings: {strings} strings, {clusters} clusters: {w_bad} width, {g_bad} segmentation, {c_bad} cell-width mismatches"
    );
    ok && w_bad == 0 && g_bad == 0 && c_bad == 0
}

fn theirs(constraints: &[layout::Constraint], vertical: bool, n: u16) -> Vec<(u16, u16)> {
    use ratatui::layout::{Constraint as C, Layout, Rect};
    let cs: Vec<C> = constraints
        .iter()
        .map(|c| match *c {
            layout::Constraint::Length(v) => C::Length(v),
            layout::Constraint::Min(v) => C::Min(v),
            layout::Constraint::Percentage(v) => C::Percentage(v),
        })
        .collect();
    let (area, l) = if vertical {
        (Rect::new(2, 3, 7, n), Layout::vertical(cs))
    } else {
        (Rect::new(2, 3, n, 7), Layout::horizontal(cs))
    };
    l.split(area)
        .iter()
        .map(|r| {
            if vertical {
                (r.y, r.height)
            } else {
                (r.x, r.width)
            }
        })
        .collect()
}

fn ours(constraints: &[layout::Constraint], vertical: bool, n: u16) -> Vec<(u16, u16)> {
    let area = if vertical {
        layout::Rect::new(2, 3, 7, n)
    } else {
        layout::Rect::new(2, 3, n, 7)
    };
    layout::split(vertical, constraints, area)
        .iter()
        .map(|r| {
            if vertical {
                (r.y, r.height)
            } else {
                (r.x, r.width)
            }
        })
        .collect()
}

/// Everything is satisfiable: the floors, the lengths and the percentages all fit.
fn fits(constraints: &[layout::Constraint], n: u16) -> bool {
    let need: u32 = constraints
        .iter()
        .map(|c| match *c {
            layout::Constraint::Length(v) | layout::Constraint::Min(v) => u32::from(v) * 100,
            layout::Constraint::Percentage(p) => u32::from(p) * u32::from(n),
        })
        .sum();
    need <= u32::from(n) * 100
}

fn check_layout(seed: u64) -> bool {
    use layout::Constraint::{Length, Min, Percentage};
    let ui: Vec<Vec<layout::Constraint>> = vec![
        vec![Length(2), Min(0), Length(1), Length(1)],
        vec![Length(1), Min(0)],
        vec![Length(2), Min(0)],
        vec![Length(3), Min(0)],
        vec![Length(1), Length(1), Length(1)],
        vec![Length(1), Length(1)],
        vec![Percentage(55), Percentage(45)],
        vec![Percentage(45), Percentage(55)],
        vec![Percentage(44), Percentage(56)],
        vec![Min(0), Length(22)],
        vec![Min(0), Length(9)],
        vec![Length(1), Length(2), Min(3), Length(1)],
        vec![Length(1), Length(2), Min(3), Length(7), Length(1)],
        vec![Length(1), Length(2), Min(3), Length(1), Length(1)],
        vec![
            Length(1),
            Length(2),
            Min(3),
            Length(4),
            Length(1),
            Length(1),
        ],
    ];
    let mut rng = Rng(seed.rotate_left(17) | 1);
    let mut cases = ui.clone();
    for _ in 0..3000 {
        let k = 1 + rng.below(6);
        let min_at = rng.below(k + 1);
        let pct = rng.below(4) == 0;
        let list: Vec<layout::Constraint> = (0..k)
            .map(|i| {
                if i == min_at {
                    Min(rng.below(6) as u16)
                } else if pct {
                    Percentage(rng.below(101) as u16)
                } else {
                    Length(rng.below(11) as u16)
                }
            })
            .collect();
        cases.push(list);
    }
    let (mut fit_cases, mut fit_bad, mut tight_cases, mut tight_bad) = (0, 0, 0, 0);
    let mut ui_tight_bad = 0;
    let mut tight_digest = 0xcbf2_9ce4_8422_2325u64;
    for (index, constraints) in cases.iter().enumerate() {
        for n in 0..=130u16 {
            for vertical in [true, false] {
                let a = theirs(constraints, vertical, n);
                let b = ours(constraints, vertical, n);
                if fits(constraints, n) {
                    fit_cases += 1;
                    if a != b {
                        fit_bad += 1;
                        if fit_bad <= 10 {
                            eprintln!("fits {constraints:?} n={n}: ratatui {a:?} own {b:?}");
                        }
                    }
                } else {
                    for (start, len) in &a {
                        for byte in [*start, *len].iter().flat_map(|v| v.to_le_bytes()) {
                            tight_digest =
                                (tight_digest ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
                        }
                    }
                    tight_cases += 1;
                    if a != b {
                        tight_bad += 1;
                        if index < ui.len() {
                            ui_tight_bad += 1;
                        }
                    }
                }
            }
        }
    }
    println!(
        "layout: {} constraint lists × sizes 0-130 × both axes: {fit_cases} satisfiable splits, {fit_bad} mismatches; \
         {tight_cases} over-constrained splits, {tight_bad} differ ({ui_tight_bad} of them from the UI's own lists)",
        cases.len()
    );
    println!(
        "ratatui's own over-constrained results digest {tight_digest:016x} (differs between processes when its solver is nondeterministic)"
    );
    fit_bad == 0
}

fn main() {
    let mut args = std::env::args().skip(1);
    let strings = args
        .next()
        .and_then(|a| a.parse().ok())
        .unwrap_or(1_000_000);
    let seed = args
        .next()
        .and_then(|a| a.parse().ok())
        .unwrap_or(0x5eed_f11e);
    let unicode_ok = check_unicode(strings, seed);
    let layout_ok = check_layout(seed);
    if !(unicode_ok && layout_ok) {
        std::process::exit(1);
    }
}
