//! Object model and parser (ISO 32000-1 section 7.3).

use std::collections::BTreeMap;

use crate::error::{PdfError, Result};
use crate::lexer::{Lexer, Token, is_whitespace};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dict(BTreeMap<Vec<u8>, Object>);

impl Dict {
    pub fn get(&self, key: &str) -> Option<&Object> {
        self.0.get(key.as_bytes())
    }

    pub fn insert(&mut self, key: Vec<u8>, value: Object) {
        self.0.insert(key, value);
    }

    pub fn contains(&self, key: &str) -> bool {
        self.0.contains_key(key.as_bytes())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&[u8], &Object)> {
        self.0.iter().map(|(k, v)| (k.as_slice(), v))
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut Object> {
        self.0.values_mut()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn name(&self, key: &str) -> Option<&[u8]> {
        self.get(key).and_then(Object::as_name)
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(Object::as_i64)
    }
}

/// A stream's raw (still encoded) bytes live at `start..end` of the file buffer.
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub dict: Dict,
    pub start: usize,
    pub end: usize,
    /// Object number and generation of an encrypted file's stream, which its decryption key derives from.
    pub crypt_id: Option<(u32, u16)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Object {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Str(Vec<u8>),
    Name(Vec<u8>),
    Array(Vec<Object>),
    Dict(Dict),
    Stream(Box<Stream>),
    Ref(u32, u16),
}

impl Object {
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Object::Int(v) => Some(*v),
            Object::Real(v) if v.is_finite() => Some(*v as i64),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Object::Int(v) => Some(*v as f64),
            Object::Real(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_name(&self) -> Option<&[u8]> {
        match self {
            Object::Name(n) => Some(n),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&[u8]> {
        match self {
            Object::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Object]> {
        match self {
            Object::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Object::Dict(d) => Some(d),
            Object::Stream(s) => Some(&s.dict),
            _ => None,
        }
    }

    pub fn as_stream(&self) -> Option<&Stream> {
        match self {
            Object::Stream(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_ref(&self) -> Option<(u32, u16)> {
        match self {
            Object::Ref(n, g) => Some((*n, *g)),
            _ => None,
        }
    }
}

pub struct Parser<'a> {
    lexer: Lexer<'a>,
    max_depth: usize,
    allow_references: bool,
}

impl<'a> Parser<'a> {
    pub fn new(data: &'a [u8], pos: usize, max_depth: usize) -> Self {
        Self {
            lexer: Lexer::at(data, pos),
            max_depth,
            allow_references: true,
        }
    }

    /// Parser for PDF content streams, where indirect references (`N G R`) are forbidden (ISO 32000-1 §7.8.2)
    /// and every integer is parsed without speculative 2-token lookahead.
    pub fn new_content(data: &'a [u8], pos: usize, max_depth: usize) -> Self {
        Self {
            lexer: Lexer::at(data, pos),
            max_depth,
            allow_references: false,
        }
    }

    pub fn lexer(&mut self) -> &mut Lexer<'a> {
        &mut self.lexer
    }

    pub fn parse_object(&mut self) -> Result<Object> {
        self.parse_at_depth(0)
    }

    pub fn parse_from_token(&mut self, token: Token<'a>) -> Result<Object> {
        self.parse_token_at_depth(token, 0)
    }

    fn parse_at_depth(&mut self, depth: usize) -> Result<Object> {
        if depth > self.max_depth {
            return Err(PdfError::LimitExceeded("object nesting"));
        }
        let token = self.lexer.next_token()?;
        self.parse_token_at_depth(token, depth)
    }

    fn parse_token_at_depth(&mut self, token: Token<'a>, depth: usize) -> Result<Object> {
        if depth > self.max_depth {
            return Err(PdfError::LimitExceeded("object nesting"));
        }
        match token {
            Token::Int(n) => Ok(if self.allow_references {
                self.maybe_reference(n)
            } else {
                Object::Int(n)
            }),
            Token::Real(r) => Ok(Object::Real(r)),
            Token::Str(s) => Ok(Object::Str(s)),
            Token::Name(n) => Ok(Object::Name(n)),
            Token::ArrayStart => self.array(depth),
            Token::DictStart => self.dict(depth).map(Object::Dict),
            Token::Keyword(b"true") => Ok(Object::Bool(true)),
            Token::Keyword(b"false") => Ok(Object::Bool(false)),
            Token::Keyword(b"null") => Ok(Object::Null),
            Token::Keyword(_) => Err(PdfError::Malformed("unexpected keyword in object")),
            Token::ArrayEnd | Token::DictEnd => Err(PdfError::Malformed("unbalanced delimiter")),
            Token::Eof => Err(PdfError::Malformed("unexpected end of data")),
        }
    }

    fn maybe_reference(&mut self, first: i64) -> Object {
        let saved = self.lexer.pos();
        if let (Ok(Token::Int(generation)), Ok(Token::Keyword(b"R"))) =
            (self.lexer.next_token(), self.lexer.next_token())
        {
            return match (u32::try_from(first), u16::try_from(generation)) {
                (Ok(num), Ok(generation)) => Object::Ref(num, generation),
                // Keeps the rest of the enclosing array readable; the reference resolves to nothing.
                _ => Object::Null,
            };
        }
        self.lexer.set_pos(saved);
        Object::Int(first)
    }

    fn array(&mut self, depth: usize) -> Result<Object> {
        let mut items = Vec::new();
        loop {
            match self.lexer.next_token()? {
                Token::ArrayEnd => return Ok(Object::Array(items)),
                token => items.push(self.parse_token_at_depth(token, depth + 1)?),
            }
        }
    }

    fn dict(&mut self, depth: usize) -> Result<Dict> {
        let mut dict = Dict::default();
        loop {
            match self.lexer.next_token()? {
                Token::DictEnd => return Ok(dict),
                Token::Name(key) => match self.lexer.next_token()? {
                    Token::DictEnd => {
                        dict.insert(key, Object::Null);
                        return Ok(dict);
                    }
                    token => {
                        let value = self.parse_token_at_depth(token, depth + 1)?;
                        dict.insert(key, value);
                    }
                },
                Token::Eof => return Err(PdfError::Malformed("unterminated dictionary")),
                _ => {}
            }
        }
    }
}

/// An indirect object found at a byte offset, with its header numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct Indirect {
    pub num: u32,
    pub generation: u16,
    pub object: Object,
}

/// Parses `N G obj ... endobj` at `offset`. `stream_length` resolves a stream dictionary's `/Length`.
pub fn parse_indirect(
    data: &[u8],
    offset: usize,
    max_depth: usize,
    stream_length: &dyn Fn(&Dict) -> Option<usize>,
) -> Result<Indirect> {
    let mut parser = Parser::new(data, offset, max_depth);
    let lexer = parser.lexer();
    let (Token::Int(num), Token::Int(generation), Token::Keyword(b"obj")) = (
        lexer.next_token()?,
        lexer.next_token()?,
        lexer.next_token()?,
    ) else {
        return Err(PdfError::Malformed("missing object header"));
    };
    let num = u32::try_from(num).map_err(|_| PdfError::Malformed("object number"))?;
    let generation = u16::try_from(generation).unwrap_or(0);
    let object = match parser.parse_object() {
        Ok(o) => o,
        Err(PdfError::Malformed(_))
            if matches!(parser.lexer().peek(), Ok(Token::Keyword(b"endobj"))) =>
        {
            Object::Null
        }
        Err(e) => return Err(e),
    };
    let object = match (&object, parser.lexer().peek()) {
        (Object::Dict(_), Ok(Token::Keyword(b"stream"))) => {
            let Object::Dict(dict) = object else {
                unreachable!("matched a dictionary above")
            };
            read_stream_body(data, parser.lexer(), dict, stream_length)?
        }
        _ => object,
    };
    Ok(Indirect {
        num,
        generation,
        object,
    })
}

fn read_stream_body(
    data: &[u8],
    lexer: &mut Lexer<'_>,
    dict: Dict,
    stream_length: &dyn Fn(&Dict) -> Option<usize>,
) -> Result<Object> {
    lexer.next_token()?;
    let mut start = lexer.pos();
    if data.get(start) == Some(&b'\r') {
        start += 1;
    }
    if data.get(start) == Some(&b'\n') {
        start += 1;
    }
    let declared_end = stream_length(&dict)
        .and_then(|len| start.checked_add(len))
        .filter(|&end| end <= data.len() && ends_with_endstream(data, end));
    let end = match declared_end {
        Some(end) => end,
        None => scan_for_endstream(data, start),
    };
    Ok(Object::Stream(Box::new(Stream {
        dict,
        start,
        end,
        crypt_id: None,
    })))
}

fn ends_with_endstream(data: &[u8], end: usize) -> bool {
    let mut i = end;
    while data.get(i).is_some_and(|&b| is_whitespace(b)) {
        i += 1;
    }
    data[i..].starts_with(b"endstream")
}

fn scan_for_endstream(data: &[u8], start: usize) -> usize {
    let found = find(&data[start..], b"endstream").map_or(data.len(), |i| start + i);
    let mut end = found;
    if end > start && data[end - 1] == b'\n' {
        end -= 1;
    }
    if end > start && data[end - 1] == b'\r' {
        end -= 1;
    }
    end
}

pub fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let first = needle[0];
    let last_start = haystack.len() - needle.len();
    let mut i = 0;
    while i <= last_start {
        i += haystack[i..=last_start].iter().position(|&b| b == first)?;
        if haystack[i..].starts_with(needle) {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    (0..=haystack.len() - needle.len())
        .rev()
        .find(|&i| haystack[i..].starts_with(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &[u8]) -> Result<Object> {
        Parser::new(input, 0, 32).parse_object()
    }

    #[test]
    fn references_are_told_apart_from_integers() {
        let obj = parse(b"[1 0 R 2 3 4 0 R 5]").unwrap();
        assert_eq!(
            obj,
            Object::Array(vec![
                Object::Ref(1, 0),
                Object::Int(2),
                Object::Int(3),
                Object::Ref(4, 0),
                Object::Int(5)
            ])
        );
    }

    #[test]
    fn dictionaries_nest_and_tolerate_a_missing_last_value() {
        let obj = parse(b"<< /A 1 /B << /C [true false null] >> /D >>").unwrap();
        let dict = obj.as_dict().unwrap();
        assert_eq!(dict.int("A"), Some(1));
        assert_eq!(dict.get("D"), Some(&Object::Null));
        let inner = dict.get("B").and_then(Object::as_dict).unwrap();
        assert_eq!(
            inner
                .get("C")
                .and_then(Object::as_array)
                .map(<[Object]>::len),
            Some(3)
        );
    }

    #[test]
    fn nesting_depth_is_bounded() {
        let deep = vec![b'['; 100_000];
        assert_eq!(parse(&deep), Err(PdfError::LimitExceeded("object nesting")));
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        assert!(parse(b"[1 2").is_err());
        assert!(parse(b"<< /A").is_err());
        assert!(parse(b"]").is_err());
        assert!(parse(b"").is_err());
        assert!(parse(b"foo").is_err());
    }

    #[test]
    fn indirect_stream_uses_declared_length() {
        let src = b"7 0 obj\n<< /Length 5 >>\nstream\nhello\nendstream\nendobj";
        let ind = parse_indirect(src, 0, 32, &|d| d.int("Length").map(|v| v as usize)).unwrap();
        assert_eq!(ind.num, 7);
        let s = ind.object.as_stream().unwrap();
        assert_eq!(&src[s.start..s.end], b"hello");
    }

    #[test]
    fn indirect_stream_recovers_from_a_wrong_length() {
        let src = b"7 0 obj\n<< /Length 999 >>\nstream\r\nhello\r\nendstream\nendobj";
        let ind = parse_indirect(src, 0, 32, &|d| d.int("Length").map(|v| v as usize)).unwrap();
        let s = ind.object.as_stream().unwrap();
        assert_eq!(&src[s.start..s.end], b"hello");
    }

    #[test]
    fn indirect_without_header_is_rejected() {
        assert!(parse_indirect(b"hello", 0, 32, &|_| None).is_err());
        assert!(parse_indirect(b"1 0 obj", 0, 32, &|_| None).is_err());
    }

    #[test]
    fn find_helpers_locate_needles() {
        assert_eq!(find(b"abcabc", b"ca"), Some(2));
        assert_eq!(rfind(b"abcabc", b"bc"), Some(4));
        assert_eq!(find(b"ab", b"abc"), None);
    }

    #[test]
    fn content_parser_never_combines_integers_into_indirect_references() {
        assert_eq!(parse(b"5 0 R"), Ok(Object::Ref(5, 0)));
        let mut p = Parser::new_content(b"5 0 R", 0, 32);
        assert_eq!(p.parse_object(), Ok(Object::Int(5)));
        assert_eq!(p.parse_object(), Ok(Object::Int(0)));
        assert_eq!(p.lexer().next_token(), Ok(Token::Keyword(b"R")));
    }
}
