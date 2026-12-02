//! Tokenizer and object parser on malformed or unusual syntax: nothing here panics, and each case has a defined result.

use fileid_pdf::lexer::{Lexer, Token};
use fileid_pdf::object::{Object, Parser};

fn first_token(src: &[u8]) -> Token<'_> {
    Lexer::new(src).next_token().unwrap()
}

fn parse(src: &[u8]) -> fileid_pdf::Result<Object> {
    Parser::new(src, 0, 64).parse_object()
}

#[test]
fn lone_slash_is_the_empty_name() {
    assert_eq!(first_token(b"/ "), Token::Name(Vec::new()));
}

#[test]
fn comment_runs_to_the_end_of_its_line() {
    assert_eq!(first_token(b"% note\n42"), Token::Int(42));
}

#[test]
fn empty_input_is_end_of_data() {
    assert_eq!(first_token(b""), Token::Eof);
}

#[test]
fn stray_closing_bracket_is_a_token_not_a_panic() {
    assert_eq!(first_token(b"]"), Token::ArrayEnd);
}

#[test]
fn literal_string_with_a_backslash_newline_joins_the_lines() {
    assert_eq!(first_token(b"(a\\\nb)"), Token::Str(b"ab".to_vec()));
}

#[test]
fn unterminated_array_is_an_error() {
    assert!(parse(b"[1 2").is_err());
}

#[test]
fn unterminated_dictionary_is_an_error() {
    assert!(parse(b"<< /A 1").is_err());
}

#[test]
fn reference_with_an_out_of_range_generation_becomes_null() {
    assert_eq!(
        parse(b"[1 70000 R 2]").unwrap(),
        Object::Array(vec![Object::Null, Object::Int(2)])
    );
}

#[test]
fn integer_followed_by_a_name_is_not_a_reference() {
    assert_eq!(
        parse(b"[1 /R]").unwrap(),
        Object::Array(vec![Object::Int(1), Object::Name(b"R".to_vec())])
    );
}

#[test]
fn dictionary_skips_stray_values_before_a_real_key() {
    let Ok(Object::Dict(dict)) = parse(b"<< 1 /A 2 >>") else {
        panic!("dictionary expected");
    };
    assert_eq!(dict.int("A"), Some(2));
    assert_eq!(dict.len(), 1);
}
