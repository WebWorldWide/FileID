// SPDX-License-Identifier: Apache-2.0
use fileid_llm::json::Json;
use fileid_llm::tokenizer::Tokenizer;

fn unhex(s: &str) -> String {
    let bytes: Vec<u8> = (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    String::from_utf8(bytes).unwrap()
}

/// Builds the tokenizer from the same `tokenizer.json` layout that `bench/ref_bpe.py` reads.
fn toy_tokenizer() -> Tokenizer {
    let doc = Json::parse(include_str!("golden/toy_tokenizer.json")).unwrap();
    let model = doc.get("model").unwrap();
    let vocab = model.get("vocab").and_then(Json::as_object).unwrap();
    let merges: Vec<String> = model
        .get("merges")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap().to_string())
        .collect();
    let added = doc.get("added_tokens").and_then(Json::as_array).unwrap();

    let slots = vocab.len() + added.len();
    let mut tokens = vec![None; slots];
    let mut types = vec![1i64; slots];
    for (text, id) in vocab {
        tokens[id.as_f64().unwrap() as usize] = Some(text.clone());
    }
    for item in added {
        let id = item.get("id").and_then(Json::as_f64).unwrap() as usize;
        tokens[id] = Some(
            item.get("content")
                .and_then(Json::as_str)
                .unwrap()
                .to_string(),
        );
        types[id] = 3;
    }
    let tokens = tokens.into_iter().map(|t| t.expect("dense ids")).collect();
    Tokenizer::new(tokens, &merges, &types).unwrap()
}

#[test]
fn toy_vocabulary_ids_match_the_reference_bpe() {
    let tokenizer = toy_tokenizer();
    let mut cases = 0;
    for line in include_str!("golden/toy_ids.tsv").lines() {
        let (text, ids) = line.split_once('\t').unwrap();
        let text = unhex(text);
        let want: Vec<u32> = ids
            .split(' ')
            .filter(|i| !i.is_empty())
            .map(|i| i.parse().unwrap())
            .collect();
        assert_eq!(tokenizer.encode(&text), want, "text {text:?}");
        assert_eq!(tokenizer.decode(&want), text, "text {text:?}");
        cases += 1;
    }
    assert_eq!(cases, 218);
}
