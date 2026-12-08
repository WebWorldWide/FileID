// SPDX-License-Identifier: Apache-2.0
//! Builds GGUF tokenizer metadata from a Hugging Face `tokenizer.json` (byte-level BPE).

use crate::error::{LlmError, Result};
use crate::gguf::MetaValue;
use crate::json::Json;

const NORMAL: i32 = 1;
const CONTROL: i32 = 3;
const USER_DEFINED: i32 = 4;
const UNUSED: i32 = 5;

pub struct Vocabulary {
    pub tokens: Vec<String>,
    pub types: Vec<i32>,
    pub merges: Vec<String>,
}

/// `padded_size` is the embedding table's row count; ids past the vocabulary become unused entries.
pub fn from_tokenizer_json(json: &Json, padded_size: usize) -> Result<Vocabulary> {
    let model = json
        .get("model")
        .ok_or_else(|| LlmError::Missing("tokenizer.json model".into()))?;
    let vocab = model
        .get("vocab")
        .and_then(Json::as_object)
        .ok_or_else(|| LlmError::Missing("tokenizer.json model.vocab".into()))?;
    let mut tokens: Vec<Option<String>> = vec![None; padded_size];
    let mut types = vec![UNUSED; padded_size];
    let mut place = |id: f64, text: &str, kind: i32| -> Result<()> {
        let slot = tokens.get_mut(id as usize).ok_or_else(|| {
            LlmError::Shape(format!("token id {id} is outside the embedding table"))
        })?;
        *slot = Some(text.to_string());
        types[id as usize] = kind;
        Ok(())
    };
    for (text, id) in vocab {
        place(id.as_f64().unwrap_or(-1.0), text, NORMAL)?;
    }
    for added in json
        .get("added_tokens")
        .and_then(Json::as_array)
        .unwrap_or_default()
    {
        let text = added
            .get("content")
            .and_then(Json::as_str)
            .ok_or_else(|| LlmError::format("added token without content"))?;
        let id = added
            .get("id")
            .and_then(Json::as_f64)
            .ok_or_else(|| LlmError::format("added token without id"))?;
        let special = added
            .get("special")
            .and_then(Json::as_bool)
            .unwrap_or(false);
        place(id, text, if special { CONTROL } else { USER_DEFINED })?;
    }
    let tokens = tokens
        .into_iter()
        .enumerate()
        .map(|(i, t)| t.unwrap_or_else(|| format!("[unused{i}]")))
        .collect();
    let merges = model
        .get("merges")
        .and_then(Json::as_array)
        .ok_or_else(|| LlmError::Missing("tokenizer.json model.merges".into()))?
        .iter()
        .map(|m| match m {
            Json::Str(s) => Ok(s.clone()),
            Json::Array(pair) if pair.len() == 2 => Ok(format!(
                "{} {}",
                pair[0].as_str().unwrap_or(""),
                pair[1].as_str().unwrap_or("")
            )),
            _ => Err(LlmError::format("unrecognised merge entry")),
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Vocabulary {
        tokens,
        types,
        merges,
    })
}

impl Vocabulary {
    pub fn metadata(&self) -> Vec<(String, MetaValue)> {
        let strings = |items: &[String]| {
            MetaValue::Array(items.iter().cloned().map(MetaValue::Str).collect())
        };
        vec![
            ("tokenizer.ggml.model".into(), MetaValue::Str("gpt2".into())),
            ("tokenizer.ggml.pre".into(), MetaValue::Str("qwen2".into())),
            ("tokenizer.ggml.tokens".into(), strings(&self.tokens)),
            (
                "tokenizer.ggml.token_type".into(),
                MetaValue::Array(self.types.iter().map(|t| MetaValue::I32(*t)).collect()),
            ),
            ("tokenizer.ggml.merges".into(), strings(&self.merges)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_vocab_added_tokens_and_padding_by_id() {
        let json = Json::parse(
            r#"{"model":{"vocab":{"a":0,"b":1,"ab":2},"merges":[["a","b"],"ab a"]},
                "added_tokens":[{"id":3,"content":"<|x|>","special":true},{"id":4,"content":"<t>","special":false}]}"#,
        )
        .unwrap();
        let v = from_tokenizer_json(&json, 7).unwrap();
        assert_eq!(
            v.tokens,
            ["a", "b", "ab", "<|x|>", "<t>", "[unused5]", "[unused6]"]
        );
        assert_eq!(v.types, [1, 1, 1, 3, 4, 5, 5]);
        assert_eq!(v.merges, ["a b", "ab a"]);
        assert_eq!(v.metadata().len(), 5);
    }

    #[test]
    fn ids_beyond_the_embedding_table_are_rejected() {
        let json = Json::parse(r#"{"model":{"vocab":{"a":9},"merges":[]}}"#).unwrap();
        assert!(from_tokenizer_json(&json, 4).is_err());
    }
}
