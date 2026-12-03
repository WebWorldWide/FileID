// SPDX-License-Identifier: Apache-2.0
//! Byte-level BPE tokenizer built from GGUF vocabulary metadata.

mod byte_map;
mod chat;
mod pretokenize;
mod unicode_tables;

use std::collections::HashMap;

use crate::error::{LlmError, Result};
use crate::gguf::Gguf;
pub use byte_map::ByteMap;
pub use chat::{ChatMessage, Role, render_chatml};
pub use pretokenize::{pretokenize, pretokenize_tekken};

const TYPE_CONTROL: i64 = 3;
const TYPE_USER_DEFINED: i64 = 4;

/// How text is split into words before byte-pair merging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreTokenizer {
    /// Qwen2 / Qwen3.
    Qwen,
    /// Mistral Tekken; a word that is a whole vocabulary entry is taken without merging.
    Tekken,
}

pub struct Tokenizer {
    pre: PreTokenizer,
    special_starts: [bool; 256],
    tokens: Vec<String>,
    token_ids: HashMap<String, u32>,
    merges: HashMap<(u32, u32), (u32, u32)>,
    byte_ids: [u32; 256],
    specials: Vec<(String, u32)>,
    byte_map: ByteMap,
}

impl Tokenizer {
    pub fn from_gguf(gguf: &Gguf) -> Result<Self> {
        let tokens = string_array(gguf, "tokenizer.ggml.tokens")?;
        let merges = string_array(gguf, "tokenizer.ggml.merges")?;
        let types: Vec<i64> = gguf
            .meta("tokenizer.ggml.token_type")
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .map(|v| v.as_u64().map_or(1, |x| x as i64))
                    .collect()
            })
            .unwrap_or_default();
        let pre = match gguf.meta("tokenizer.ggml.pre").and_then(|v| v.as_str()) {
            Some("tekken") => PreTokenizer::Tekken,
            _ => PreTokenizer::Qwen,
        };
        Self::with_pre(tokens, &merges, &types, pre)
    }

    pub fn new(tokens: Vec<String>, merges: &[String], types: &[i64]) -> Result<Self> {
        Self::with_pre(tokens, merges, types, PreTokenizer::Qwen)
    }

    pub fn with_pre(
        tokens: Vec<String>,
        merges: &[String],
        types: &[i64],
        pre: PreTokenizer,
    ) -> Result<Self> {
        let token_ids: HashMap<String, u32> = tokens
            .iter()
            .enumerate()
            .map(|(i, t)| (t.clone(), i as u32))
            .collect();
        let byte_map = ByteMap::new();
        let mut byte_ids = [0u32; 256];
        for byte in 0..=255u8 {
            let key = byte_map.char_of(byte).to_string();
            byte_ids[usize::from(byte)] = *token_ids
                .get(&key)
                .ok_or_else(|| LlmError::Missing(format!("vocabulary entry for byte {byte}")))?;
        }
        let mut ranked = HashMap::with_capacity(merges.len());
        for (rank, line) in merges.iter().enumerate() {
            let (left, right) = line
                .split_once(' ')
                .ok_or_else(|| LlmError::format(format!("merge {rank} has no separator")))?;
            let (Some(l), Some(r)) = (token_ids.get(left), token_ids.get(right)) else {
                continue;
            };
            let Some(merged) = token_ids.get(&format!("{left}{right}")) else {
                continue;
            };
            ranked.entry((*l, *r)).or_insert((rank as u32, *merged));
        }
        let mut specials: Vec<(String, u32)> = tokens
            .iter()
            .enumerate()
            .filter(|(i, t)| {
                // An empty special matches at every position and would stall `encode`.
                !t.is_empty() && matches!(types.get(*i), Some(&TYPE_CONTROL | &TYPE_USER_DEFINED))
            })
            .map(|(i, t)| (t.clone(), i as u32))
            .collect();
        specials.sort_by_key(|(text, _)| std::cmp::Reverse(text.len()));
        let mut special_starts = [false; 256];
        for (text, _) in &specials {
            special_starts[usize::from(text.as_bytes()[0])] = true;
        }
        Ok(Self {
            pre,
            special_starts,
            tokens,
            token_ids,
            merges: ranked,
            byte_ids,
            specials,
            byte_map,
        })
    }

    pub fn vocab_size(&self) -> usize {
        self.tokens.len()
    }

    pub fn token_id(&self, text: &str) -> Option<u32> {
        self.token_ids.get(text).copied()
    }

    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        let mut plain_start = 0;
        let mut at = 0;
        while at < text.len() {
            if let Some((special, id)) = self.special_at(&text[at..]) {
                self.encode_plain(&text[plain_start..at], &mut ids);
                ids.push(id);
                at += special.len();
                plain_start = at;
            } else {
                at += text[at..].chars().next().map_or(1, char::len_utf8);
            }
        }
        self.encode_plain(&text[plain_start..], &mut ids);
        ids
    }

    fn special_at(&self, rest: &str) -> Option<(&str, u32)> {
        if !self.special_starts[usize::from(*rest.as_bytes().first()?)] {
            return None;
        }
        self.specials
            .iter()
            .find(|(text, _)| rest.starts_with(text.as_str()))
            .map(|(text, id)| (text.as_str(), *id))
    }

    fn encode_plain(&self, text: &str, out: &mut Vec<u32>) {
        let pieces = match self.pre {
            PreTokenizer::Qwen => pretokenize(text),
            PreTokenizer::Tekken => pretokenize_tekken(text),
        };
        for piece in pieces {
            if self.pre == PreTokenizer::Tekken {
                let mapped: String = piece.bytes().map(|b| self.byte_map.char_of(b)).collect();
                if let Some(id) = self.token_ids.get(&mapped) {
                    out.push(*id);
                    continue;
                }
            }
            let mut symbols: Vec<u32> = piece
                .bytes()
                .map(|b| self.byte_ids[usize::from(b)])
                .collect();
            self.merge(&mut symbols);
            out.extend(symbols);
        }
    }

    fn merge(&self, symbols: &mut Vec<u32>) {
        loop {
            let best = symbols
                .windows(2)
                .enumerate()
                .filter_map(|(i, pair)| self.merges.get(&(pair[0], pair[1])).map(|m| (m.0, i, m.1)))
                .min();
            let Some((_, at, merged)) = best else { return };
            symbols[at] = merged;
            symbols.remove(at + 1);
        }
    }

    /// Raw bytes of one token; control tokens decode to their literal text.
    pub fn token_bytes(&self, id: u32) -> Vec<u8> {
        let Some(token) = self.tokens.get(id as usize) else {
            return Vec::new();
        };
        if self.specials.iter().any(|(_, special)| *special == id) {
            return token.as_bytes().to_vec();
        }
        token
            .chars()
            .filter_map(|c| self.byte_map.byte_of(c))
            .collect()
    }

    pub fn decode(&self, ids: &[u32]) -> String {
        let bytes: Vec<u8> = ids.iter().flat_map(|id| self.token_bytes(*id)).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

fn string_array(gguf: &Gguf, key: &str) -> Result<Vec<String>> {
    gguf.meta(key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| LlmError::Missing(key.to_string()))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .ok_or_else(|| LlmError::format(format!("{key} holds a non-string")))
        })
        .collect()
}

#[cfg(test)]
mod tests;
