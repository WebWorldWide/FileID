//! Generates `platforms/tui/src/term/unicode_tables.rs`: the character properties the TUI's
//! in-house width and grapheme code needs, read out of the crates it replaced (unicode-width
//! 0.2.2, unicode-segmentation 1.13.3) through their public behaviour only, so the tables agree
//! with what ratatui rendered. `tui_parity` then checks every code point and random strings.
//!
//! usage: cargo run --release -p bench-old --features tui --bin tui_unicode_gen > platforms/tui/src/term/unicode_tables.rs

use std::fmt::Write as _;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

fn chars() -> impl Iterator<Item = char> {
    (0u32..=0x10FFFF).filter_map(char::from_u32)
}

fn w(s: &str) -> usize {
    s.width()
}

fn cw(c: char) -> usize {
    if (c as u32) < 0xA0 {
        1
    } else {
        c.width().unwrap_or(1)
    }
}

fn joins(a: &str, b: &str) -> bool {
    let s = format!("{a}{b}");
    !s.grapheme_indices(true).any(|(i, _)| i == a.len())
}

const DEFAULT: u8 = 0;
const ALEF: u8 = 1;
const KHMER: u8 = 2;
const TIFINAGH: u8 = 3;
const EMOJI: u8 = 4;

fn width_class(c: char) -> u8 {
    let cp = c as u32;
    let width = cw(c);
    if (0x622..=0x882).contains(&cp) && w(&format!("\u{644}{c}")) == width {
        return ALEF;
    }
    if (0x1780..=0x17AF).contains(&cp) && width == 1 && w(&format!("\u{17D2}{c}")) == 0 {
        return KHMER;
    }
    if (0x2D31..=0x2D6F).contains(&cp) && width == 1 && w(&format!("\u{2D31}\u{200D}{c}")) == 1 {
        return TIFINAGH;
    }
    let fixed = matches!(cp, 0x1F1E6..=0x1F1FF | 0x1F3FB..=0x1F3FF);
    if !fixed && width == 2 && w(&format!("👩\u{200D}{c}")) == 2 {
        return EMOJI;
    }
    DEFAULT
}

fn emoji_seq_start(c: char) -> bool {
    match cw(c) {
        2 => w(&format!("{c}\u{FE0F}\u{200D}👩")) == 2,
        _ => w(&format!("{c}\u{FE0F}")) == 2,
    }
}

fn text_seq_start(c: char) -> bool {
    cw(c) != 1 && (c as u32) > 0xA0 && w(&format!("{c}\u{FE0E}")) == 1
}

fn modifier_base(c: char) -> bool {
    w(&format!("👩\u{200D}{c}\u{1F3FB}")) == 2 && w(&format!("{c}\u{1F3FB}")) == 2
}

fn transparent_zero(c: char) -> bool {
    (c as u32) > 0xA0 && w(&format!("\u{644}{c}\u{627}")) == 1
}

fn ligature_transparent(c: char) -> bool {
    (c as u32) > 0xA0 && w(&format!("\u{5D0}\u{200D}{c}\u{5DC}")) == 1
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
const INCB_CONSONANT: u8 = 0x20;
const INCB_LINKER: u8 = 0x40;
const INCB_EXTEND: u8 = 0x60;

fn grapheme_class(c: char) -> u8 {
    let s = c.to_string();
    match c {
        '\r' => return CR,
        '\n' => return LF,
        '\u{200D}' => return ZWJ | INCB_EXTEND,
        '\u{1F1E6}'..='\u{1F1FF}' => return RI,
        _ => {}
    }
    if !joins(&s, "\u{301}") {
        return CONTROL;
    }
    if joins("a", &s) {
        if !joins(&format!("😀{s}\u{200D}"), "😀") {
            return SPACING;
        }
        let incb = if joins(&format!("क{s}"), "क") {
            INCB_LINKER
        } else if joins(&format!("क\u{94D}{s}"), "क") {
            INCB_EXTEND
        } else {
            0
        };
        return EXTEND | incb;
    }
    if joins(&s, "a") {
        return PREPEND;
    }
    let after_l = joins("\u{1100}", &s);
    let before_v = joins(&s, "\u{1161}");
    let before_t = joins(&s, "\u{11A8}");
    let before_l = joins(&s, "\u{1100}");
    let after_v = joins("\u{1161}", &s);
    let hangul = match (after_l, before_v, before_t, before_l, after_v) {
        (true, true, false, true, false) => Some(L),
        (true, true, true, false, true) => Some(V),
        (false, false, true, false, true) => Some(T),
        (true, true, true, false, false) => Some(LV),
        (true, false, true, false, false) => Some(LVT),
        _ => None,
    };
    if let Some(h) = hangul {
        return h;
    }
    let mut class = OTHER;
    if joins("😀\u{200D}", &s) {
        class |= PICT;
    }
    if joins("क\u{94D}", &s) {
        class |= INCB_CONSONANT;
    }
    class
}

/// `(first code point, value)` runs: each value holds until the next run starts.
fn runs(f: impl Fn(char) -> u8) -> Vec<(u32, u8)> {
    let mut out: Vec<(u32, u8)> = Vec::new();
    let mut prev: Option<u8> = None;
    for cp in 0u32..=0x10FFFF {
        let v = char::from_u32(cp).map_or(prev.unwrap_or(0), &f);
        if prev != Some(v) {
            out.push((cp, v));
            prev = Some(v);
        }
    }
    out
}

/// Sorted inclusive ranges where `f` holds.
fn ranges(f: impl Fn(char) -> bool) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for c in chars() {
        if f(c) {
            let cp = c as u32;
            match out.last_mut() {
                Some(last) if last.1 + 1 == cp => last.1 = cp,
                _ => out.push((cp, cp)),
            }
        }
    }
    out
}

fn emit_runs(out: &mut String, name: &str, doc: &str, runs: &[(u32, u8)]) {
    let _ = writeln!(out, "/// {doc}");
    let _ = writeln!(
        out,
        "pub(super) static {name}_STARTS: [u32; {}] = [",
        runs.len()
    );
    for chunk in runs.chunks(10) {
        let line: Vec<String> = chunk.iter().map(|(s, _)| format!("0x{s:X}")).collect();
        let _ = writeln!(out, "    {},", line.join(", "));
    }
    let _ = writeln!(out, "];");
    let _ = writeln!(
        out,
        "pub(super) static {name}_VALUES: [u8; {}] = [",
        runs.len()
    );
    for chunk in runs.chunks(20) {
        let line: Vec<String> = chunk.iter().map(|(_, v)| format!("{v}")).collect();
        let _ = writeln!(out, "    {},", line.join(", "));
    }
    let _ = writeln!(out, "];\n");
}

fn emit_ranges(out: &mut String, name: &str, doc: &str, ranges: &[(u32, u32)]) {
    let _ = writeln!(out, "/// {doc}");
    let _ = writeln!(
        out,
        "pub(super) static {name}: [(u32, u32); {}] = [",
        ranges.len()
    );
    for chunk in ranges.chunks(6) {
        let line: Vec<String> = chunk
            .iter()
            .map(|(a, b)| format!("(0x{a:X}, 0x{b:X})"))
            .collect();
        let _ = writeln!(out, "    {},", line.join(", "));
    }
    let _ = writeln!(out, "];\n");
}

fn main() {
    let mut out = String::new();
    out.push_str(
        "// Generated by shared/bench/old/src/bin/tui_unicode_gen.rs from Unicode 17 character data as\n\
         // unicode-width 0.2.2 and unicode-segmentation 1.13.3 apply it. Do not edit by hand.\n\
         #![cfg_attr(rustfmt, rustfmt_skip)]\n\n",
    );
    emit_runs(
        &mut out,
        "WIDTH",
        "Column width (bits 0-1) and width class (bits 2-4: alef, khmer, tifinagh, emoji) per code point run.",
        &runs(|c| {
            let width = if (c as u32) < 0xA0 {
                1
            } else {
                cw(c).min(3) as u8
            };
            width | (width_class(c) << 2)
        }),
    );
    emit_runs(
        &mut out,
        "GRAPHEME",
        "Grapheme break class (bits 0-3), Extended_Pictographic (bit 4) and Indic conjunct break (bits 5-6) per code point run.",
        &runs(grapheme_class),
    );
    emit_ranges(
        &mut out,
        "EMOJI_SEQ_START",
        "Characters VS16 turns into a 2-column emoji.",
        &ranges(emoji_seq_start),
    );
    emit_ranges(
        &mut out,
        "TEXT_SEQ_START",
        "Wide or zero-width characters VS15 turns into 1-column text.",
        &ranges(text_seq_start),
    );
    emit_ranges(
        &mut out,
        "MODIFIER_BASE",
        "Emoji a skin-tone modifier merges into.",
        &ranges(modifier_base),
    );
    assert!(chars().all(|c| !transparent_zero(c) || cw(c) == 0));
    emit_ranges(
        &mut out,
        "OPAQUE_ZERO",
        "Zero-width characters that break an Arabic lam-alef ligature (every other zero-width one may sit inside it).",
        &ranges(|c| (c as u32) > 0xA0 && cw(c) == 0 && !transparent_zero(c)),
    );
    emit_ranges(
        &mut out,
        "LIGATURE_TRANSPARENT",
        "Characters that may sit inside the rarer script ligatures.",
        &ranges(ligature_transparent),
    );
    print!("{out}");
}
