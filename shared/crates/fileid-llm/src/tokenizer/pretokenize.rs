// SPDX-License-Identifier: Apache-2.0
//! Qwen2/Qwen3 pre-tokenisation, a hand-written matcher for this pattern:
//!
//! ```text
//! (?i:'s|'t|'re|'ve|'m|'ll|'d) | [^\r\n\p{L}\p{N}]?\p{L}+ | \p{N}
//!   | ?[^\s\p{L}\p{N}]+[\r\n]* | \s*[\r\n]+ | \s+(?!\S) | \s+
//! ```

use super::unicode_tables::{LETTERS, MARKS, NUMBERS};

fn in_ranges(table: &[(u32, u32)], c: char) -> bool {
    let cp = c as u32;
    table
        .binary_search_by(|&(lo, hi)| {
            if cp < lo {
                std::cmp::Ordering::Greater
            } else if cp > hi {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

fn is_letter(c: char) -> bool {
    in_ranges(LETTERS, c)
}

fn is_number(c: char) -> bool {
    in_ranges(NUMBERS, c)
}

fn is_mark(c: char) -> bool {
    in_ranges(MARKS, c)
}

fn is_newline(c: char) -> bool {
    c == '\r' || c == '\n'
}

fn contraction_len(chars: &[char]) -> usize {
    if chars.first() != Some(&'\'') {
        return 0;
    }
    let lower = |i: usize| chars.get(i).map(|c| c.to_ascii_lowercase());
    match (lower(1), lower(2)) {
        (Some('r'), Some('e')) | (Some('v'), Some('e')) | (Some('l'), Some('l')) => 3,
        (Some('s' | 't' | 'm' | 'd'), _) => 2,
        _ => 0,
    }
}

fn letters_len(chars: &[char]) -> usize {
    let skip = usize::from(
        chars
            .first()
            .is_some_and(|c| !is_newline(*c) && !is_letter(*c) && !is_number(*c)),
    );
    let run = chars[skip..].iter().take_while(|c| is_letter(**c)).count();
    if run == 0 { 0 } else { skip + run }
}

fn punctuation_len(chars: &[char]) -> usize {
    punctuation_len_with(chars, |c| is_newline(c))
}

fn punctuation_len_with(chars: &[char], tail_char: impl Fn(char) -> bool) -> usize {
    let skip = usize::from(chars.first() == Some(&' '));
    let body = |c: &char| !c.is_whitespace() && !is_letter(*c) && !is_number(*c);
    let run = chars[skip..].iter().take_while(|c| body(c)).count();
    if run == 0 {
        return 0;
    }
    let tail = chars[skip + run..]
        .iter()
        .take_while(|c| tail_char(**c))
        .count();
    skip + run + tail
}

fn whitespace_len(chars: &[char]) -> usize {
    let run = chars.iter().take_while(|c| c.is_whitespace()).count();
    if run == 0 {
        return 0;
    }
    if let Some(last_newline) = chars[..run].iter().rposition(|c| is_newline(*c)) {
        return last_newline + 1;
    }
    if run == chars.len() {
        run
    } else if run > 1 {
        run - 1
    } else {
        1
    }
}

fn piece_len(chars: &[char]) -> usize {
    let contraction = contraction_len(chars);
    if contraction > 0 {
        return contraction;
    }
    let letters = letters_len(chars);
    if letters > 0 {
        return letters;
    }
    if is_number(chars[0]) {
        return 1;
    }
    let punctuation = punctuation_len(chars);
    if punctuation > 0 {
        return punctuation;
    }
    whitespace_len(chars).max(1)
}

pub fn pretokenize(text: &str) -> Vec<&str> {
    split_with(text, piece_len)
}

/// A letter or mark that is not a lower-case ASCII letter.
fn not_lower(c: char) -> bool {
    (is_letter(c) || is_mark(c)) && !c.is_ascii_lowercase()
}

/// A letter or mark that is not an upper-case ASCII letter.
fn not_upper(c: char) -> bool {
    (is_letter(c) || is_mark(c)) && !c.is_ascii_uppercase()
}

fn run(chars: &[char], test: fn(char) -> bool) -> usize {
    chars.iter().take_while(|c| test(**c)).count()
}

/// `[^\r\n\p{L}\p{N}]?` followed by `body`, trying the optional prefix first and backing off.
fn with_prefix(chars: &[char], body: fn(&[char]) -> usize) -> usize {
    let prefix = chars
        .first()
        .is_some_and(|c| !is_newline(*c) && !is_letter(*c) && !is_number(*c));
    if prefix {
        let len = body(&chars[1..]);
        if len > 0 {
            return 1 + len;
        }
    }
    body(chars)
}

/// `((?=[\p{L}\p{M}])([^a-z]))*((?=[\p{L}\p{M}])([^A-Z]))+`
fn capitalised_word(chars: &[char]) -> usize {
    let upper = run(chars, not_lower);
    for take in (0..=upper).rev() {
        let lower = run(&chars[take..], not_upper);
        if lower > 0 {
            return take + lower;
        }
    }
    0
}

/// `((?=[\p{L}\p{M}])([^a-z]))+((?=[\p{L}\p{M}])([^A-Z]))*`
fn shouting_word(chars: &[char]) -> usize {
    let upper = run(chars, not_lower);
    if upper == 0 {
        return 0;
    }
    upper + run(&chars[upper..], not_upper)
}

fn tekken_piece_len(chars: &[char]) -> usize {
    let word = with_prefix(chars, capitalised_word);
    if word > 0 {
        return word;
    }
    let word = with_prefix(chars, shouting_word);
    if word > 0 {
        return word;
    }
    if is_number(chars[0]) {
        return 1;
    }
    let punctuation = punctuation_len_with(chars, |c| is_newline(c) || c == '/');
    if punctuation > 0 {
        return punctuation;
    }
    whitespace_len(chars).max(1)
}

/// Mistral "Tekken" pre-tokenisation, the pattern llama.cpp uses:
///
/// ```text
/// [^\r\n\p{L}\p{N}]?[upper-or-other letters]*[lower-or-other letters]+
///   | [^\r\n\p{L}\p{N}]?[upper-or-other letters]+[lower-or-other letters]* | \p{N}
///   | ?[^\s\p{L}\p{N}]+[\r\n/]* | \s*[\r\n]+ | \s+(?!\S) | \s+
/// ```
pub fn pretokenize_tekken(text: &str) -> Vec<&str> {
    split_with(text, tekken_piece_len)
}

fn split_with(text: &str, piece: fn(&[char]) -> usize) -> Vec<&str> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let only_chars: Vec<char> = chars.iter().map(|(_, c)| *c).collect();
    let mut pieces = Vec::new();
    let mut at = 0;
    while at < only_chars.len() {
        let len = piece(&only_chars[at..]);
        let start = chars[at].0;
        let end = chars
            .get(at + len)
            .map_or(text.len(), |(offset, _)| *offset);
        pieces.push(&text[start..end]);
        at += len;
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Vec<&str> {
        pretokenize(text)
    }

    #[test]
    fn words_numbers_and_punctuation() {
        assert_eq!(split("Hello world"), ["Hello", " world"]);
        assert_eq!(split("a1234b"), ["a", "1", "2", "3", "4", "b"]);
        assert_eq!(split("Hi!!! ok"), ["Hi", "!!!", " ok"]);
        assert_eq!(split("x=(y)"), ["x", "=(", "y", ")"]);
    }

    #[test]
    fn contractions_match_case_insensitively() {
        assert_eq!(
            split("don't I'LL we're"),
            ["don", "'t", " I", "'LL", " we", "'re"]
        );
        assert_eq!(split("'x"), ["'x"]);
    }

    #[test]
    fn whitespace_rules() {
        assert_eq!(split("a  b"), ["a", " ", " b"]);
        assert_eq!(split("a \n\nb"), ["a", " \n\n", "b"]);
        assert_eq!(split("a\n b"), ["a", "\n", " b"]);
        assert_eq!(split("end   "), ["end", "   "]);
        assert_eq!(split("a.\n\nb"), ["a", ".\n\n", "b"]);
    }

    #[test]
    fn unicode_letters_and_symbols() {
        assert_eq!(split("日本語 テスト"), ["日本語", " テスト"]);
        assert_eq!(split("hi 😀😀 yo"), ["hi", " 😀😀", " yo"]);
        assert_eq!(split("٣٤"), ["٣", "٤"]);
    }

    #[test]
    fn pieces_always_cover_the_input_exactly() {
        for text in ["", " ", "\n\n \t", "a\u{301}b", "a\r\nb", "  x", "🙂x🙂"] {
            assert_eq!(split(text).concat(), text);
        }
    }
}
