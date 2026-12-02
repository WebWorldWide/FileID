// SPDX-License-Identifier: Apache-2.0
use super::*;
use crate::tokenizer::byte_map::ByteMap;

fn toy() -> Tokenizer {
    let map = ByteMap::new();
    let mut tokens: Vec<String> = (0..=255u8).map(|b| map.char_of(b).to_string()).collect();
    let mut types = vec![1i64; 256];
    let merges = ["h e", "l l", "he ll", "hell o", "Ġ w", "o r"];
    let extra = [
        "he",
        "ll",
        "hell",
        "hello",
        "Ġw",
        "or",
        "<|im_start|>",
        "<|im_end|>",
    ];
    for (i, t) in extra.iter().enumerate() {
        tokens.push((*t).to_string());
        types.push(if i >= 6 { 3 } else { 1 });
    }
    let merges: Vec<String> = merges.iter().map(|m| (*m).to_string()).collect();
    Tokenizer::new(tokens, &merges, &types).unwrap()
}

#[test]
fn merges_apply_in_rank_order() {
    let t = toy();
    let ids = t.encode("hello");
    assert_eq!(ids, vec![t.token_id("hello").unwrap()]);
    let ids = t.encode("hell");
    assert_eq!(ids, vec![t.token_id("hell").unwrap()]);
    assert_eq!(t.encode("he").len(), 1);
}

#[test]
fn unmerged_text_falls_back_to_bytes_and_round_trips() {
    let t = toy();
    for text in [
        "",
        "xyz",
        " wor",
        "héllo wörld",
        "日本語 😀",
        "tab\tand\nnewline",
        "  spaced  ",
    ] {
        assert_eq!(t.decode(&t.encode(text)), text, "{text:?}");
    }
}

#[test]
fn special_tokens_are_isolated_from_surrounding_text() {
    let t = toy();
    let ids = t.encode("a<|im_start|>hello<|im_end|>b");
    let start = t.token_id("<|im_start|>").unwrap();
    let end = t.token_id("<|im_end|>").unwrap();
    assert_eq!(ids[1], start);
    assert_eq!(ids[ids.len() - 2], end);
    assert_eq!(ids.len(), 5);
    assert_eq!(t.decode(&ids), "a<|im_start|>hello<|im_end|>b");
}

#[test]
fn lookalike_text_that_is_not_special_is_plain() {
    let t = toy();
    let ids = t.encode("<|im_star");
    assert!(!ids.contains(&t.token_id("<|im_start|>").unwrap()));
    assert_eq!(t.decode(&ids), "<|im_star");
}

#[test]
fn missing_byte_vocabulary_is_an_error() {
    assert!(Tokenizer::new(vec!["a".into()], &[], &[]).is_err());
}

#[test]
fn random_utf8_round_trips() {
    let t = toy();
    let mut rng = crate::rng::Rng::new(21);
    let pool: Vec<char> = "abc hello\n\t😀é日<|>'0".chars().collect();
    for _ in 0..300 {
        let len = (rng.next_u64() % 40) as usize;
        let text: String = (0..len)
            .map(|_| pool[(rng.next_u64() % pool.len() as u64) as usize])
            .collect();
        assert_eq!(t.decode(&t.encode(&text)), text);
    }
}

fn byte_vocab() -> (Vec<String>, Vec<i64>) {
    let map = ByteMap::new();
    let tokens = (0..=255u8).map(|b| map.char_of(b).to_string()).collect();
    (tokens, vec![1; 256])
}

#[test]
fn empty_control_tokens_are_not_special() {
    let (mut tokens, mut types) = byte_vocab();
    tokens.push(String::new());
    types.push(3);
    let t = Tokenizer::new(tokens, &[], &types).unwrap();
    assert!(t.specials.is_empty());
}

#[test]
fn merge_lines_without_a_separator_are_an_error() {
    let (tokens, types) = byte_vocab();
    assert!(Tokenizer::new(tokens, &["hello".to_string()], &types).is_err());
}

#[test]
fn merges_with_a_missing_piece_or_result_are_skipped() {
    let (tokens, types) = byte_vocab();
    let merges = ["x y".to_string(), "a b".to_string()];
    let t = Tokenizer::new(tokens, &merges, &types).unwrap();
    let bytes = [t.token_id("a").unwrap(), t.token_id("b").unwrap()];
    assert_eq!(t.encode("ab"), bytes);
}

#[test]
fn unknown_ids_decode_to_nothing() {
    let t = toy();
    assert_eq!(t.decode(&[u32::MAX, 1_000_000]), "");
    assert!(t.token_bytes(1_000_000).is_empty());
}

#[test]
fn longer_special_wins_when_one_is_a_prefix_of_another() {
    let (mut tokens, mut types) = byte_vocab();
    for text in ["<x>", "<x><y>"] {
        tokens.push(text.to_string());
        types.push(3);
    }
    let t = Tokenizer::new(tokens, &[], &types).unwrap();
    assert_eq!(t.encode("<x><y>"), [t.token_id("<x><y>").unwrap()]);
    assert_eq!(t.encode("<x>"), [t.token_id("<x>").unwrap()]);
}

#[test]
fn text_ending_in_a_special_token_ends_with_its_id() {
    let t = toy();
    let ids = t.encode("ok<|im_end|>");
    assert_eq!(ids.last().copied(), t.token_id("<|im_end|>"));
}
