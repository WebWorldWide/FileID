use crate::error::{Error, Result};
use crate::value::{Map, Number, Value};
use std::borrow::Cow;
use std::fmt;

/// serde_json's limit: a 128th nested array or object is refused.
const MAX_DEPTH: u32 = 127;

/// A number as it appeared on the wire: integers stay exact, anything with a fraction or exponent (or an integer
/// beyond 64 bits) is the nearest `f64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    U(u64),
    I(i64),
    F(f64),
}

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Num::U(n) => write!(f, "integer `{n}`"),
            Num::I(n) => write!(f, "integer `{n}`"),
            Num::F(n) => {
                let mut buf = Vec::new();
                crate::write::write_f64(&mut buf, n);
                write!(f, "floating point `{}`", String::from_utf8_lossy(&buf))
            }
        }
    }
}

/// Pull parser over UTF-8 text. [`crate::FromJson`] impls drive it token by token, so typed decoding builds no
/// intermediate [`Value`]; strict RFC 8259 throughout (no comments, no trailing commas, no NaN), nesting capped at 127,
/// and no allocation sized from the input other than the strings and containers it actually holds.
pub struct Parser<'a> {
    src: &'a str,
    pos: usize,
    depth: u32,
    first: bool,
    key_end: usize,
}

const LO: u64 = 0x0101_0101_0101_0101;
const HI: u64 = 0x8080_8080_8080_8080;

/// Index of the first `"`, `\` or control byte at or after `i`, or `bytes.len()`.
#[inline]
pub(crate) fn find_special(bytes: &[u8], mut i: usize) -> usize {
    while let Some(chunk) = bytes.get(i..i + 8) {
        let word = u64::from_le_bytes(chunk.try_into().unwrap_or([0; 8]));
        let quote = word ^ (LO * u64::from(b'"'));
        let slash = word ^ (LO * u64::from(b'\\'));
        let hits = ((quote.wrapping_sub(LO) & !quote)
            | (slash.wrapping_sub(LO) & !slash)
            | (word.wrapping_sub(LO * 0x20) & !word))
            & HI;
        if hits != 0 {
            return i + (hits.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    while let Some(&b) = bytes.get(i) {
        if b == b'"' || b == b'\\' || b < 0x20 {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

fn hex(b: u8) -> Option<u16> {
    match b {
        b'0'..=b'9' => Some(u16::from(b - b'0')),
        b'a'..=b'f' => Some(u16::from(b - b'a' + 10)),
        b'A'..=b'F' => Some(u16::from(b - b'A' + 10)),
        _ => None,
    }
}

impl<'a> Parser<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            depth: 0,
            first: false,
            key_end: 0,
        }
    }

    #[inline]
    fn bytes(&self) -> &'a [u8] {
        self.src.as_bytes()
    }

    /// Byte offset of the next unread byte.
    pub fn offset(&self) -> usize {
        self.pos
    }

    /// Next non-whitespace byte, not consumed.
    #[inline]
    pub fn peek(&mut self) -> Option<u8> {
        let bytes = self.bytes();
        while let Some(&b) = bytes.get(self.pos) {
            if !matches!(b, b' ' | b'\n' | b'\r' | b'\t') {
                return Some(b);
            }
            self.pos += 1;
        }
        None
    }

    /// Places `error` at `end` (exclusive): line and column of the byte before it, as serde_json counts them.
    #[cold]
    pub(crate) fn locate(&self, error: Error, end: usize) -> Error {
        if error.has_position() {
            return error;
        }
        let end = end.min(self.src.len() + 1);
        let before = &self.bytes()[..end.min(self.src.len())];
        let line = 1 + before.iter().filter(|&&b| b == b'\n').count();
        let line_start = before.iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1);
        error.at(line, end - line_start)
    }

    /// An error just past the end of the input (where invalid UTF-8 starts).
    #[cold]
    pub(crate) fn locate_end(&self, error: Error) -> Error {
        self.locate(error, self.src.len() + 1)
    }

    /// An error that has no place yet is put where the parser stopped.
    #[cold]
    pub(crate) fn place(&self, error: Error) -> Error {
        self.locate(error, self.pos)
    }

    #[cold]
    fn syntax(&self, message: &'static str) -> Error {
        self.locate(Error::new(Cow::Borrowed(message)), self.pos + 1)
    }

    #[cold]
    fn eof(&self, what: &'static str) -> Error {
        self.locate(Error::new(Cow::Borrowed(what)), self.src.len())
    }

    /// Fails unless only whitespace is left.
    pub fn finish(&mut self) -> Result<()> {
        match self.peek() {
            None => Ok(()),
            Some(_) => Err(self.syntax("trailing characters")),
        }
    }

    /// `invalid type: <what is next>, expected <expected>`, or the syntax error at the next byte.
    #[cold]
    pub fn invalid_type(&mut self, expected: &str) -> Error {
        let start = self.pos;
        let unexpected = match self.peek() {
            None => return self.eof("EOF while parsing a value"),
            Some(b'"') => {
                self.pos += 1;
                match self.string_body() {
                    Ok(text) => format!("string {text:?}"),
                    Err(error) => return error,
                }
            }
            Some(b't' | b'f') => match self.bool_literal() {
                Ok(value) => format!("boolean `{value}`"),
                Err(error) => return error,
            },
            Some(b'n') => match self.literal(b"null") {
                Ok(()) => "null".to_owned(),
                Err(error) => return error,
            },
            Some(b'[') => "sequence".to_owned(),
            Some(b'{') => "map".to_owned(),
            Some(b'-' | b'0'..=b'9') => match self.number_token() {
                Ok(num) => num.to_string(),
                Err(error) => return error,
            },
            Some(_) => return self.syntax("expected value"),
        };
        let error = Error::custom(format_args!("invalid type: {unexpected}, expected {expected}"));
        self.locate(error, self.pos.max(start))
    }

    fn literal(&mut self, word: &'static [u8]) -> Result<()> {
        let bytes = self.bytes();
        for &expected in word {
            match bytes.get(self.pos) {
                None => return Err(self.eof("EOF while parsing a value")),
                Some(&b) if b == expected => self.pos += 1,
                Some(_) => return Err(self.syntax("expected ident")),
            }
        }
        Ok(())
    }

    fn bool_literal(&mut self) -> Result<bool> {
        if self.bytes().get(self.pos) == Some(&b't') {
            self.literal(b"true").map(|()| true)
        } else {
            self.literal(b"false").map(|()| false)
        }
    }

    /// Consumes `null` and returns true, or returns false and consumes nothing.
    #[inline]
    pub fn null(&mut self) -> Result<bool> {
        if self.peek() == Some(b'n') {
            self.literal(b"null")?;
            return Ok(true);
        }
        Ok(false)
    }

    #[inline]
    pub fn bool(&mut self) -> Result<bool> {
        match self.peek() {
            Some(b't' | b'f') => self.bool_literal(),
            _ => Err(self.invalid_type("a boolean")),
        }
    }

    /// A number; `expected` names the target type in the error when the next value is not one.
    #[inline]
    pub fn number(&mut self, expected: &str) -> Result<Num> {
        match self.peek() {
            Some(b'-' | b'0'..=b'9') => self.number_token(),
            _ => Err(self.invalid_type(expected)),
        }
    }

    fn number_token(&mut self) -> Result<Num> {
        self.scan_number(true)
    }

    /// Validates a number; with `convert` false (skipping) a float is not converted, so its range is not checked.
    fn scan_number(&mut self, convert: bool) -> Result<Num> {
        let bytes = self.bytes();
        let start = self.pos;
        let mut i = start;
        let negative = bytes[i] == b'-';
        if negative {
            i += 1;
        }
        let mut value: u64 = 0;
        let mut overflow = false;
        match bytes.get(i) {
            Some(b'0') => {
                i += 1;
                if bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    self.pos = i;
                    return Err(self.syntax("invalid number"));
                }
            }
            Some(&d @ b'1'..=b'9') => {
                value = u64::from(d - b'0');
                i += 1;
                while let Some(&d) = bytes.get(i) {
                    if !d.is_ascii_digit() {
                        break;
                    }
                    match value.checked_mul(10).and_then(|v| v.checked_add(u64::from(d - b'0'))) {
                        Some(next) => value = next,
                        None => overflow = true,
                    }
                    i += 1;
                }
            }
            Some(_) => {
                self.pos = i;
                return Err(self.syntax("invalid number"));
            }
            None => return Err(self.eof("EOF while parsing a value")),
        }
        let mut float = overflow;
        if bytes.get(i) == Some(&b'.') {
            i += 1;
            i = self.digits(i)?;
            float = true;
        }
        if matches!(bytes.get(i), Some(b'e' | b'E')) {
            i += 1;
            if matches!(bytes.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            i = self.digits(i)?;
            float = true;
        }
        self.pos = i;
        if !convert && float {
            return Ok(Num::F(0.0));
        }
        if !float {
            return Ok(match (negative, value) {
                (false, v) => Num::U(v),
                (true, 0) => Num::F(-0.0),
                (true, v) if v <= 1 << 63 => Num::I((v as i64).wrapping_neg()),
                (true, v) => Num::F(-(v as f64)),
            });
        }
        match self.src[start..i].parse::<f64>() {
            Ok(f) if f.is_finite() => Ok(Num::F(f)),
            _ => {
                self.pos = start;
                Err(self.locate(Error::new(Cow::Borrowed("number out of range")), i))
            }
        }
    }

    fn digits(&mut self, mut i: usize) -> Result<usize> {
        let bytes = self.bytes();
        match bytes.get(i) {
            Some(d) if d.is_ascii_digit() => {}
            Some(_) => {
                self.pos = i;
                return Err(self.syntax("invalid number"));
            }
            None => return Err(self.eof("EOF while parsing a value")),
        }
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        Ok(i)
    }

    /// A string, borrowed from the input when it has no escapes.
    #[inline]
    pub fn str(&mut self, expected: &str) -> Result<Cow<'a, str>> {
        if self.peek() != Some(b'"') {
            return Err(self.invalid_type(expected));
        }
        self.pos += 1;
        self.string_body()
    }

    /// The rest of a string whose opening quote is consumed.
    fn string_body(&mut self) -> Result<Cow<'a, str>> {
        let bytes = self.bytes();
        let start = self.pos;
        let mut i = find_special(bytes, start);
        match bytes.get(i) {
            Some(b'"') => {
                self.pos = i + 1;
                return Ok(Cow::Borrowed(&self.src[start..i]));
            }
            Some(b'\\') => {}
            Some(_) => {
                self.pos = i;
                return Err(self.syntax("control character (\\u0000-\\u001F) found while parsing a string"));
            }
            None => return Err(self.eof("EOF while parsing a string")),
        }
        let mut out = String::with_capacity(i - start + 16);
        out.push_str(&self.src[start..i]);
        loop {
            match bytes.get(i) {
                Some(b'"') => {
                    self.pos = i + 1;
                    return Ok(Cow::Owned(out));
                }
                Some(b'\\') => {
                    i = self.escape(i + 1, Some(&mut out))?;
                }
                Some(_) => {
                    self.pos = i;
                    return Err(self.syntax("control character (\\u0000-\\u001F) found while parsing a string"));
                }
                None => return Err(self.eof("EOF while parsing a string")),
            }
            let next = find_special(bytes, i);
            out.push_str(&self.src[i..next]);
            i = next;
        }
    }

    /// Decodes the escape after a backslash at `i`; returns the index after it. Without `out` it only validates,
    /// as serde_json does for values it ignores (hex digits are checked, surrogate pairing is not).
    fn escape(&mut self, i: usize, out: Option<&mut String>) -> Result<usize> {
        let bytes = self.bytes();
        let Some(&code) = bytes.get(i) else {
            return Err(self.eof("EOF while parsing a string"));
        };
        let simple = match code {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => return self.unicode_escape(i + 1, out),
            _ => {
                self.pos = i;
                return Err(self.syntax("invalid escape"));
            }
        };
        if let Some(out) = out {
            out.push(simple);
        }
        Ok(i + 1)
    }

    fn hex4(&mut self, i: usize) -> Result<u16> {
        let Some(digits) = self.bytes().get(i..i + 4) else {
            return Err(self.eof("EOF while parsing a string"));
        };
        let mut value = 0u16;
        for &b in digits {
            match hex(b) {
                Some(digit) => value = value << 4 | digit,
                None => {
                    self.pos = i + 3;
                    return Err(self.syntax("invalid escape"));
                }
            }
        }
        Ok(value)
    }

    fn unicode_escape(&mut self, i: usize, out: Option<&mut String>) -> Result<usize> {
        let first = self.hex4(i)?;
        let Some(out) = out else {
            return Ok(i + 4);
        };
        let bytes = self.bytes();
        let (scalar, end) = match first {
            0xD800..=0xDBFF => {
                match (bytes.get(i + 4), bytes.get(i + 5)) {
                    (Some(b'\\'), Some(b'u')) => {}
                    (None, _) | (Some(b'\\'), None) => return Err(self.eof("EOF while parsing a string")),
                    _ => {
                        self.pos = i + 4;
                        return Err(self.syntax("unexpected end of hex escape"));
                    }
                }
                let second = self.hex4(i + 6)?;
                if !(0xDC00..=0xDFFF).contains(&second) {
                    self.pos = i + 9;
                    return Err(self.syntax("lone leading surrogate in hex escape"));
                }
                (
                    0x10000 + ((u32::from(first) - 0xD800) << 10 | (u32::from(second) - 0xDC00)),
                    i + 10,
                )
            }
            0xDC00..=0xDFFF => {
                self.pos = i + 3;
                return Err(self.syntax("lone leading surrogate in hex escape"));
            }
            _ => (u32::from(first), i + 4),
        };
        match char::from_u32(scalar) {
            Some(c) => out.push(c),
            None => {
                self.pos = end - 1;
                return Err(self.syntax("invalid unicode code point"));
            }
        }
        Ok(end)
    }

    fn skip_string(&mut self) -> Result<()> {
        let bytes = self.bytes();
        let mut i = self.pos;
        loop {
            i = find_special(bytes, i);
            match bytes.get(i) {
                Some(b'"') => {
                    self.pos = i + 1;
                    return Ok(());
                }
                Some(b'\\') => i = self.escape(i + 1, None)?,
                Some(_) => {
                    self.pos = i;
                    return Err(self.syntax("control character (\\u0000-\\u001F) found while parsing a string"));
                }
                None => return Err(self.eof("EOF while parsing a string")),
            }
        }
    }

    fn enter(&mut self) -> Result<()> {
        if self.depth >= MAX_DEPTH {
            return Err(self.syntax("recursion limit exceeded"));
        }
        self.depth += 1;
        self.pos += 1;
        self.first = true;
        Ok(())
    }

    /// Consumes `{`; then call [`Parser::next_key`] until it returns `None`.
    #[inline]
    pub fn begin_object(&mut self, expected: &str) -> Result<()> {
        if self.peek() != Some(b'{') {
            return Err(self.invalid_type(expected));
        }
        self.enter()
    }

    /// The next key of the object (the `:` after it is consumed), or `None` after its closing `}`.
    #[inline]
    pub fn next_key(&mut self) -> Result<Option<Cow<'a, str>>> {
        let Some(mut b) = self.peek() else {
            return Err(self.eof("EOF while parsing an object"));
        };
        if b == b'}' {
            self.pos += 1;
            self.depth -= 1;
            self.first = false;
            return Ok(None);
        }
        if self.first {
            self.first = false;
        } else {
            if b != b',' {
                return Err(self.syntax("expected `,` or `}`"));
            }
            self.pos += 1;
            match self.peek() {
                Some(b'}') => return Err(self.syntax("trailing comma")),
                Some(next) => b = next,
                None => return Err(self.eof("EOF while parsing a value")),
            }
        }
        if b != b'"' {
            return Err(self.syntax("key must be a string"));
        }
        self.pos += 1;
        let key = self.string_body()?;
        self.key_end = self.pos;
        match self.peek() {
            Some(b':') => {
                self.pos += 1;
                Ok(Some(key))
            }
            Some(_) => Err(self.syntax("expected `:`")),
            None => Err(self.eof("EOF while parsing an object")),
        }
    }

    /// Places an error about the key [`Parser::next_key`] last returned (unknown, duplicate) at that key.
    #[cold]
    pub fn key_error(&self, error: Error) -> Error {
        self.locate(error, self.key_end)
    }

    /// The name of a fieldless enum variant: a string, where serde_json reports anything else as `expected value`.
    #[inline]
    pub fn variant_name(&mut self) -> Result<Cow<'a, str>> {
        if self.peek() != Some(b'"') {
            return Err(self.syntax("expected value"));
        }
        self.pos += 1;
        self.string_body()
    }

    /// Opens `{"tag": payload}` and returns the tag; read the payload, then call [`Parser::end_tagged`].
    /// A bare string names a variant without its payload, refused as `variants`' unknown or payload-less.
    pub fn begin_tagged(&mut self, variants: &[&str]) -> Result<Cow<'a, str>> {
        match self.peek() {
            Some(b'{') => self.enter()?,
            Some(b'"') => {
                self.pos += 1;
                let name = self.string_body()?;
                if !variants.contains(&&*name) {
                    return Err(self.place(Error::unknown_variant(&name, variants)));
                }
                return Err(Error::custom("invalid type: unit variant, expected newtype variant"));
            }
            None => return Err(self.eof("EOF while parsing a value")),
            Some(_) => return Err(self.syntax("expected value")),
        }
        if self.peek() == Some(b'}') {
            return Err(self.syntax("expected value"));
        }
        match self.next_key()? {
            Some(tag) => Ok(tag),
            None => Err(self.syntax("expected value")),
        }
    }

    /// Closes the object [`Parser::begin_tagged`] opened, which must hold nothing after the payload.
    pub fn end_tagged(&mut self) -> Result<()> {
        match self.peek() {
            Some(b'}') => {
                self.pos += 1;
                self.depth -= 1;
                self.first = false;
                Ok(())
            }
            Some(_) => Err(self.locate(Error::new(Cow::Borrowed("expected value")), self.pos)),
            None => Err(self.eof("EOF while parsing an object")),
        }
    }

    /// `trailing characters` at the next byte: an array holds more elements than a tuple or fixed array takes.
    #[cold]
    pub fn trailing_error(&self) -> Error {
        self.syntax("trailing characters")
    }

    /// Consumes `[`; then call [`Parser::next_element`] before each element until it returns false.
    #[inline]
    pub fn begin_array(&mut self, expected: &str) -> Result<()> {
        if self.peek() != Some(b'[') {
            return Err(self.invalid_type(expected));
        }
        self.enter()
    }

    /// True when another element follows (its separator consumed); false after the closing `]`.
    #[inline]
    pub fn next_element(&mut self) -> Result<bool> {
        let Some(b) = self.peek() else {
            return Err(self.eof("EOF while parsing a list"));
        };
        if b == b']' {
            self.pos += 1;
            self.depth -= 1;
            self.first = false;
            return Ok(false);
        }
        if self.first {
            self.first = false;
            return Ok(true);
        }
        if b != b',' {
            return Err(self.syntax("expected `,` or `]`"));
        }
        self.pos += 1;
        match self.peek() {
            Some(b']') => Err(self.syntax("trailing comma")),
            Some(_) => Ok(true),
            None => Err(self.eof("EOF while parsing a value")),
        }
    }

    /// Validates and skips one value without allocating.
    pub fn skip_value(&mut self) -> Result<()> {
        match self.peek() {
            None => Err(self.eof("EOF while parsing a value")),
            Some(b'"') => {
                self.pos += 1;
                self.skip_string()
            }
            Some(b'{') => {
                self.enter()?;
                while self.next_key()?.is_some() {
                    self.skip_value()?;
                }
                Ok(())
            }
            Some(b'[') => {
                self.enter()?;
                while self.next_element()? {
                    self.skip_value()?;
                }
                Ok(())
            }
            Some(b't' | b'f') => self.bool_literal().map(drop),
            Some(b'n') => self.literal(b"null"),
            Some(b'-' | b'0'..=b'9') => self.scan_number(false).map(drop),
            Some(_) => Err(self.syntax("expected value")),
        }
    }

    /// Parses one value into a tree.
    pub fn value(&mut self) -> Result<Value> {
        match self.peek() {
            None => Err(self.eof("EOF while parsing a value")),
            Some(b'"') => {
                self.pos += 1;
                Ok(Value::String(self.string_body()?.into_owned()))
            }
            Some(b'{') => {
                self.enter()?;
                let mut map = Map::new();
                while let Some(key) = self.next_key()? {
                    let value = self.value()?;
                    map.insert(key.into_owned(), value);
                }
                Ok(Value::Object(map))
            }
            Some(b'[') => {
                self.enter()?;
                let mut items = Vec::new();
                while self.next_element()? {
                    items.push(self.value()?);
                }
                Ok(Value::Array(items))
            }
            Some(b't' | b'f') => self.bool_literal().map(Value::Bool),
            Some(b'n') => self.literal(b"null").map(|()| Value::Null),
            Some(b'-' | b'0'..=b'9') => Ok(Value::Number(match self.number_token()? {
                Num::U(n) => Number::from(n),
                Num::I(n) => Number::from(n),
                Num::F(f) => Number::from_finite(f),
            })),
            Some(_) => Err(self.syntax("expected value")),
        }
    }
}
