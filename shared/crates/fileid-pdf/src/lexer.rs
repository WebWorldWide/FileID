//! Tokenizer for PDF syntax (ISO 32000-1 section 7.2).

use crate::error::{PdfError, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum Token<'a> {
    Int(i64),
    Real(f64),
    Str(Vec<u8>),
    Name(Vec<u8>),
    Keyword(&'a [u8]),
    ArrayStart,
    ArrayEnd,
    DictStart,
    DictEnd,
    Eof,
}

pub fn is_whitespace(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

pub fn is_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn is_regular(b: u8) -> bool {
    !is_whitespace(b) && !is_delimiter(b)
}

fn hex_value(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct Lexer<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn at(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos: pos.min(data.len()),
        }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn set_pos(&mut self, pos: usize) {
        self.pos = pos.min(self.data.len());
    }

    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    pub fn skip_whitespace(&mut self) {
        while let Some(&b) = self.data.get(self.pos) {
            if is_whitespace(b) {
                self.pos += 1;
            } else if b == b'%' {
                while let Some(&c) = self.data.get(self.pos) {
                    if c == b'\n' || c == b'\r' {
                        break;
                    }
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    pub fn peek(&mut self) -> Result<Token<'a>> {
        let saved = self.pos;
        let token = self.next_token();
        self.pos = saved;
        token
    }

    pub fn next_token(&mut self) -> Result<Token<'a>> {
        self.skip_whitespace();
        let Some(&b) = self.data.get(self.pos) else {
            return Ok(Token::Eof);
        };
        match b {
            b'(' => self.literal_string(),
            b'<' => {
                if self.data.get(self.pos + 1) == Some(&b'<') {
                    self.pos += 2;
                    Ok(Token::DictStart)
                } else {
                    self.hex_string()
                }
            }
            b'>' => {
                if self.data.get(self.pos + 1) == Some(&b'>') {
                    self.pos += 2;
                    Ok(Token::DictEnd)
                } else {
                    self.pos += 1;
                    self.next_token()
                }
            }
            b'[' => {
                self.pos += 1;
                Ok(Token::ArrayStart)
            }
            b']' => {
                self.pos += 1;
                Ok(Token::ArrayEnd)
            }
            b'{' | b'}' | b')' => {
                self.pos += 1;
                Ok(Token::Keyword(&self.data[self.pos - 1..self.pos]))
            }
            b'/' => {
                self.pos += 1;
                Ok(self.name())
            }
            _ => Ok(self.regular()),
        }
    }

    fn name(&mut self) -> Token<'a> {
        let mut out = Vec::new();
        while let Some(&b) = self.data.get(self.pos) {
            if !is_regular(b) {
                break;
            }
            self.pos += 1;
            if b == b'#' {
                let hi = self.data.get(self.pos).copied().and_then(hex_value);
                let lo = self.data.get(self.pos + 1).copied().and_then(hex_value);
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    out.push(hi << 4 | lo);
                    self.pos += 2;
                    continue;
                }
            }
            out.push(b);
        }
        Token::Name(out)
    }

    fn literal_string(&mut self) -> Result<Token<'a>> {
        self.pos += 1;
        let mut out = Vec::new();
        let mut depth = 1usize;
        loop {
            let Some(&b) = self.data.get(self.pos) else {
                return Err(PdfError::Malformed("unterminated string"));
            };
            self.pos += 1;
            match b {
                b'(' => {
                    depth += 1;
                    out.push(b);
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(Token::Str(out));
                    }
                    out.push(b);
                }
                b'\r' => {
                    if self.data.get(self.pos) == Some(&b'\n') {
                        self.pos += 1;
                    }
                    out.push(b'\n');
                }
                b'\\' => self.escape(&mut out),
                _ => out.push(b),
            }
        }
    }

    fn escape(&mut self, out: &mut Vec<u8>) {
        let Some(&c) = self.data.get(self.pos) else {
            return;
        };
        self.pos += 1;
        match c {
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'\r' => {
                if self.data.get(self.pos) == Some(&b'\n') {
                    self.pos += 1;
                }
            }
            b'\n' => {}
            b'0'..=b'7' => {
                let mut value = u32::from(c - b'0');
                for _ in 0..2 {
                    match self.data.get(self.pos) {
                        Some(&d @ b'0'..=b'7') => {
                            value = value * 8 + u32::from(d - b'0');
                            self.pos += 1;
                        }
                        _ => break,
                    }
                }
                out.push((value & 0xFF) as u8);
            }
            other => out.push(other),
        }
    }

    fn hex_string(&mut self) -> Result<Token<'a>> {
        self.pos += 1;
        let mut out = Vec::new();
        let mut high: Option<u8> = None;
        loop {
            let Some(&b) = self.data.get(self.pos) else {
                return Err(PdfError::Malformed("unterminated hex string"));
            };
            self.pos += 1;
            if b == b'>' {
                if let Some(h) = high {
                    out.push(h << 4);
                }
                return Ok(Token::Str(out));
            }
            if let Some(v) = hex_value(b) {
                match high.take() {
                    Some(h) => out.push(h << 4 | v),
                    None => high = Some(v),
                }
            }
        }
    }

    fn regular(&mut self) -> Token<'a> {
        let start = self.pos;
        while self.data.get(self.pos).is_some_and(|&b| is_regular(b)) {
            self.pos += 1;
        }
        let word = &self.data[start..self.pos];
        parse_number(word).unwrap_or(Token::Keyword(word))
    }
}

fn parse_number(word: &[u8]) -> Option<Token<'static>> {
    let first = *word.first()?;
    if !(first.is_ascii_digit() || matches!(first, b'+' | b'-' | b'.')) {
        return None;
    }
    let mut i = 0;
    let mut negative = false;
    while let Some(&b) = word.get(i) {
        match b {
            b'-' => negative = !negative,
            b'+' => {}
            _ => break,
        }
        i += 1;
    }
    let mut int_part: i64 = 0;
    let mut digits = 0usize;
    let mut overflow = false;
    while let Some(&b) = word.get(i).filter(|b| b.is_ascii_digit()) {
        match int_part
            .checked_mul(10)
            .and_then(|v| v.checked_add(i64::from(b - b'0')))
        {
            Some(v) => int_part = v,
            None => overflow = true,
        }
        digits += 1;
        i += 1;
    }
    let mut fraction = 0.0f64;
    let mut is_real = overflow;
    if word.get(i) == Some(&b'.') {
        is_real = true;
        i += 1;
        let mut scale = 0.1f64;
        while let Some(&b) = word.get(i).filter(|b| b.is_ascii_digit()) {
            fraction += f64::from(b - b'0') * scale;
            scale /= 10.0;
            digits += 1;
            i += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if is_real {
        let magnitude = if overflow {
            f64::MAX
        } else {
            int_part as f64 + fraction
        };
        Some(Token::Real(if negative { -magnitude } else { magnitude }))
    } else {
        Some(Token::Int(if negative { -int_part } else { int_part }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(input: &[u8]) -> Vec<Token<'_>> {
        let mut lexer = Lexer::new(input);
        let mut out = Vec::new();
        loop {
            match lexer.next_token().expect("valid input") {
                Token::Eof => return out,
                t => out.push(t),
            }
        }
    }

    #[test]
    fn names_decode_hash_escapes() {
        assert_eq!(
            tokens(b"/A#20B /Plain /#41"),
            vec![
                Token::Name(b"A B".to_vec()),
                Token::Name(b"Plain".to_vec()),
                Token::Name(b"A".to_vec())
            ]
        );
    }

    #[test]
    fn literal_strings_nest_and_escape() {
        let t = tokens(b"(a(b)c\\)\\n\\101\\\nz)");
        assert_eq!(t, vec![Token::Str(b"a(b)c)\nAz".to_vec())]);
    }

    #[test]
    fn octal_escape_stops_after_three_digits() {
        assert_eq!(tokens(b"(\\0531)"), vec![Token::Str(b"+1".to_vec())]);
    }

    #[test]
    fn hex_strings_ignore_whitespace_and_pad_odd_digit() {
        assert_eq!(
            tokens(b"<48 65 6C6c 6F7>"),
            vec![Token::Str(vec![0x48, 0x65, 0x6C, 0x6C, 0x6F, 0x70])]
        );
    }

    #[test]
    fn numbers_cover_signs_and_leading_zeros() {
        assert_eq!(
            tokens(b"+5 -3 007 .5 -.25 4. 0"),
            vec![
                Token::Int(5),
                Token::Int(-3),
                Token::Int(7),
                Token::Real(0.5),
                Token::Real(-0.25),
                Token::Real(4.0),
                Token::Int(0)
            ]
        );
    }

    #[test]
    fn huge_integers_become_reals_without_panicking() {
        let t = tokens(b"99999999999999999999999");
        assert!(matches!(t[0], Token::Real(_)));
    }

    #[test]
    fn comments_and_delimiters_are_skipped_or_tokenized() {
        let t = tokens(b"% hi\n[1 2]<</A 1>> obj");
        assert_eq!(t[0], Token::ArrayStart);
        assert_eq!(t[3], Token::ArrayEnd);
        assert_eq!(t[4], Token::DictStart);
        assert_eq!(t[7], Token::DictEnd);
        assert_eq!(t[8], Token::Keyword(b"obj"));
    }

    #[test]
    fn truncated_strings_are_errors() {
        assert!(Lexer::new(b"(abc").next_token().is_err());
        assert!(Lexer::new(b"<4865").next_token().is_err());
    }

    #[test]
    fn lone_minus_is_a_keyword() {
        assert_eq!(
            tokens(b"- +"),
            vec![Token::Keyword(b"-"), Token::Keyword(b"+")]
        );
    }
}
