// SPDX-License-Identifier: Apache-2.0
//! SentencePiece-style tokenizer: text is split into characters and the adjacent pair whose
//! merged text is the best-scoring vocabulary entry is merged until none is left; pieces that
//! are not in the vocabulary fall back to byte tokens.

use std::collections::{BinaryHeap, HashMap};

use crate::error::{LlmError, Result};

const TYPE_UNKNOWN: i64 = 2;
const TYPE_CONTROL: i64 = 3;
const TYPE_USER_DEFINED: i64 = 4;
const TYPE_BYTE: i64 = 6;
const SPACE_MARK: &str = "\u{2581}";

pub struct Spm {
    tokens: Vec<String>,
    scores: Vec<f32>,
    types: Vec<i64>,
    token_ids: HashMap<String, u32>,
    specials: Vec<u32>,
    byte_ids: [Option<u32>; 256],
    add_space_prefix: bool,
    bos: Option<u32>,
}

#[derive(Clone, Copy)]
struct Symbol {
    start: usize,
    len: usize,
    prev: isize,
    next: isize,
}

struct Bigram {
    left: usize,
    right: usize,
    score: f32,
    len: usize,
}

impl PartialEq for Bigram {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Bigram {}

impl PartialOrd for Bigram {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Bigram {
    /// The best score comes first; equal scores take the leftmost pair.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.score
            .total_cmp(&other.score)
            .then_with(|| other.left.cmp(&self.left))
    }
}

impl Spm {
    pub fn new(
        tokens: Vec<String>,
        scores: Vec<f32>,
        types: Vec<i64>,
        add_space_prefix: bool,
    ) -> Result<Self> {
        if scores.len() != tokens.len() {
            return Err(LlmError::format("token scores and tokens differ in length"));
        }
        let mut types = types;
        types.resize(tokens.len(), 1);
        let mut token_ids = HashMap::with_capacity(tokens.len());
        for (i, token) in tokens.iter().enumerate() {
            token_ids.entry(token.clone()).or_insert(i as u32);
        }
        let mut byte_ids = [None; 256];
        for (byte, slot) in byte_ids.iter_mut().enumerate() {
            let name = format!("<0x{byte:02X}>");
            *slot = token_ids
                .get(&name)
                .or_else(|| token_ids.get(&char::from(byte as u8).to_string()))
                .copied();
        }
        let mut specials: Vec<u32> = (0..tokens.len() as u32)
            .filter(|i| {
                !tokens[*i as usize].is_empty()
                    && matches!(
                        types[*i as usize],
                        TYPE_UNKNOWN | TYPE_CONTROL | TYPE_USER_DEFINED
                    )
            })
            .collect();
        specials.sort_by_key(|i| std::cmp::Reverse(tokens[*i as usize].len()));
        Ok(Self {
            tokens,
            scores,
            types,
            token_ids,
            specials,
            byte_ids,
            add_space_prefix,
            bos: None,
        })
    }

    pub fn bos(&self) -> Option<u32> {
        self.bos
    }

    pub fn set_bos(&mut self, bos: Option<u32>) {
        self.bos = bos;
    }

    pub fn vocab_size(&self) -> usize {
        self.tokens.len()
    }

    pub fn token_id(&self, text: &str) -> Option<u32> {
        self.token_ids.get(text).copied()
    }

    /// Splits `text` around special tokens, longest first, the way llama.cpp does, then tokenizes
    /// the plain parts.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        enum Part<'a> {
            Text(&'a str),
            Token(u32),
        }
        let mut parts = vec![Part::Text(text)];
        if text.is_empty() {
            parts.clear();
        }
        for special in &self.specials {
            let needle = self.tokens[*special as usize].as_str();
            let mut next = Vec::with_capacity(parts.len());
            for part in parts {
                let Part::Text(mut rest) = part else {
                    next.push(part);
                    continue;
                };
                while let Some(at) = rest.find(needle) {
                    if at > 0 {
                        next.push(Part::Text(&rest[..at]));
                    }
                    next.push(Part::Token(*special));
                    rest = &rest[at + needle.len()..];
                }
                if !rest.is_empty() {
                    next.push(Part::Text(rest));
                }
            }
            parts = next;
        }
        let mut out = Vec::new();
        let mut previous_special = true;
        for part in parts {
            match part {
                Part::Text(plain) => {
                    let mut text = String::with_capacity(plain.len() + 1);
                    if self.add_space_prefix && previous_special {
                        text.push(' ');
                    }
                    text.push_str(plain);
                    self.tokenize(&text.replace(' ', SPACE_MARK), &mut out);
                    previous_special = false;
                }
                Part::Token(id) => {
                    out.push(id);
                    previous_special = true;
                }
            }
        }
        out
    }

    fn tokenize(&self, text: &str, out: &mut Vec<u32>) {
        let mut symbols: Vec<Symbol> = Vec::new();
        for (start, c) in text.char_indices() {
            let index = symbols.len() as isize;
            symbols.push(Symbol {
                start,
                len: c.len_utf8(),
                prev: index - 1,
                next: index + 1,
            });
        }
        if let Some(last) = symbols.last_mut() {
            last.next = -1;
        }
        let mut queue = BinaryHeap::new();
        let mut reverse: HashMap<&str, (usize, usize)> = HashMap::new();
        for i in 1..symbols.len() as isize {
            self.try_add(text, &symbols, (&mut queue, &mut reverse), (i - 1, i));
        }
        while let Some(bigram) = queue.pop() {
            let (l, r) = (symbols[bigram.left], symbols[bigram.right]);
            if l.len == 0 || r.len == 0 || l.len + r.len != bigram.len {
                continue;
            }
            symbols[bigram.left].len += r.len;
            symbols[bigram.right].len = 0;
            symbols[bigram.left].next = r.next;
            if r.next >= 0 {
                symbols[r.next as usize].prev = bigram.left as isize;
            }
            let (prev, next) = (symbols[bigram.left].prev, symbols[bigram.left].next);
            self.try_add(
                text,
                &symbols,
                (&mut queue, &mut reverse),
                (prev, bigram.left as isize),
            );
            self.try_add(
                text,
                &symbols,
                (&mut queue, &mut reverse),
                (bigram.left as isize, next),
            );
        }
        let mut at = if symbols.is_empty() { -1 } else { 0 };
        while at >= 0 {
            let symbol = symbols[at as usize];
            self.resegment(text, &symbols, &reverse, symbol, out);
            at = symbol.next;
        }
    }

    fn try_add<'t>(
        &self,
        text: &'t str,
        symbols: &[Symbol],
        (queue, reverse): (
            &mut BinaryHeap<Bigram>,
            &mut HashMap<&'t str, (usize, usize)>,
        ),
        (left, right): (isize, isize),
    ) {
        if left < 0 || right < 0 {
            return;
        }
        let (l, r) = (symbols[left as usize], symbols[right as usize]);
        let piece = &text[l.start..l.start + l.len + r.len];
        let Some(&id) = self.token_ids.get(piece) else {
            return;
        };
        queue.push(Bigram {
            left: left as usize,
            right: right as usize,
            score: self.scores[id as usize],
            len: piece.len(),
        });
        reverse.insert(piece, (left as usize, right as usize));
    }

    fn resegment(
        &self,
        text: &str,
        symbols: &[Symbol],
        reverse: &HashMap<&str, (usize, usize)>,
        symbol: Symbol,
        out: &mut Vec<u32>,
    ) {
        let piece = &text[symbol.start..symbol.start + symbol.len];
        if let Some(&id) = self.token_ids.get(piece) {
            out.push(id);
            return;
        }
        match reverse.get(piece) {
            Some(&(left, right)) => {
                self.resegment(text, symbols, reverse, symbols[left], out);
                self.resegment(text, symbols, reverse, symbols[right], out);
            }
            None => {
                for byte in piece.bytes() {
                    if let Some(id) = self.byte_ids[usize::from(byte)] {
                        out.push(id);
                    }
                }
            }
        }
    }

    /// The text a token stands for: control tokens give their literal text, byte tokens one byte.
    pub fn token_bytes(&self, id: u32) -> Vec<u8> {
        let Some(token) = self.tokens.get(id as usize) else {
            return Vec::new();
        };
        match self.types[id as usize] {
            TYPE_BYTE => token
                .strip_prefix("<0x")
                .and_then(|h| h.strip_suffix('>'))
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .map(|b| vec![b])
                .unwrap_or_default(),
            TYPE_CONTROL | TYPE_USER_DEFINED | TYPE_UNKNOWN => token.as_bytes().to_vec(),
            _ => token.replace(SPACE_MARK, " ").into_bytes(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab() -> Spm {
        let entries: [(&str, f32, i64); 12] = [
            ("<unk>", 0.0, 2),
            ("<s>", 0.0, 3),
            ("<0x0A>", 0.0, 6),
            ("\u{2581}", -1.0, 1),
            ("h", -2.0, 1),
            ("i", -2.0, 1),
            ("\u{2581}h", -3.0, 1),
            ("hi", -2.5, 1),
            ("\u{2581}hi", -1.5, 1),
            ("<0x20>", 0.0, 6),
            ("<end>", 0.0, 3),
            ("<0xC3>", 0.0, 6),
        ];
        Spm::new(
            entries.iter().map(|e| e.0.to_string()).collect(),
            entries.iter().map(|e| e.1).collect(),
            entries.iter().map(|e| e.2).collect(),
            false,
        )
        .unwrap()
    }

    #[test]
    fn the_best_scoring_merge_wins_and_spaces_become_marks() {
        let spm = vocab();
        assert_eq!(spm.encode(" hi"), vec![8]);
        assert_eq!(spm.encode("hi hi"), vec![7, 8]);
    }

    #[test]
    fn special_tokens_split_the_text_and_unknown_bytes_use_byte_tokens() {
        let spm = vocab();
        assert_eq!(spm.encode("<s>hi<end>"), vec![1, 7, 10]);
        assert_eq!(spm.encode("\n"), vec![2]);
        assert_eq!(spm.encode("\u{e9}"), vec![11]);
    }

    #[test]
    fn decoding_restores_spaces_and_bytes() {
        let spm = vocab();
        assert_eq!(spm.token_bytes(8), b" hi");
        assert_eq!(spm.token_bytes(2), b"\n");
        assert_eq!(spm.token_bytes(1), b"<s>");
    }

    #[test]
    fn a_space_prefix_is_added_only_in_front_of_leading_plain_text() {
        let mut spm = vocab();
        spm.add_space_prefix = true;
        assert_eq!(spm.encode("hi"), vec![8]);
        assert_eq!(spm.encode("<s>hi"), vec![1, 8]);
        assert_eq!(spm.encode("hi<s>hi"), vec![8, 1, 8]);
    }
}
