//! A pull tokenizer for the XML inside office documents. It reports start, empty and end tags, text, and `&...;`
//! references, and skips comments, CDATA sections, processing instructions and the DOCTYPE. It never expands
//! entities, never reads a DTD's declarations and never recurses; an element stack bounded by [`MAX_DEPTH`] is its only
//! growing state. The first malformed construct ends the stream.

use std::fmt;

/// Deepest element nesting accepted; real documents stay under a hundred, and the stack costs 16 bytes per level.
pub const MAX_DEPTH: usize = 1 << 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event<'a> {
    /// `<name ...>`; the payload is the name up to the first whitespace.
    Start(&'a str),
    /// `<name .../>`
    Empty(&'a str),
    /// `</name>`, with trailing whitespace removed.
    End(&'a str),
    /// Character data between markup and references, exactly as written.
    Text(&'a str),
    /// The text between `&` and `;`.
    Reference(&'a str),
    /// A comment, CDATA section, processing instruction, XML declaration or DOCTYPE.
    Other,
    Eof,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error(pub &'static str);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Text,
    Markup,
    Reference,
    Done,
}

pub struct Reader<'a> {
    source: &'a str,
    pos: usize,
    state: State,
    open: Vec<&'a str>,
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

impl<'a> Reader<'a> {
    pub fn new(source: &'a str) -> Self {
        let pos = if source.starts_with('\u{feff}') {
            '\u{feff}'.len_utf8()
        } else {
            0
        };
        Self {
            source,
            pos,
            state: State::Text,
            open: Vec::new(),
        }
    }

    /// The next event. After an error every further call returns [`Event::Eof`].
    pub fn next_event(&mut self) -> Result<Event<'a>, Error> {
        let result = match self.state {
            State::Done => return Ok(Event::Eof),
            State::Text => self.text(),
            State::Reference => self.reference(),
            State::Markup => self.markup(),
        };
        if result.is_err() || result == Ok(Event::Eof) {
            self.state = State::Done;
        }
        result
    }

    fn rest(&self) -> &'a [u8] {
        &self.source.as_bytes()[self.pos..]
    }

    fn text(&mut self) -> Result<Event<'a>, Error> {
        let rest = self.rest();
        match rest.iter().position(|&b| b == b'<' || b == b'&') {
            None if rest.is_empty() => Ok(Event::Eof),
            None => {
                let text = &self.source[self.pos..];
                self.pos = self.source.len();
                self.state = State::Done;
                Ok(Event::Text(text))
            }
            Some(0) => {
                self.state = if rest[0] == b'<' {
                    State::Markup
                } else {
                    State::Reference
                };
                self.next_event()
            }
            Some(at) => {
                let text = &self.source[self.pos..self.pos + at];
                self.pos += at;
                self.state = if rest[at] == b'<' {
                    State::Markup
                } else {
                    State::Reference
                };
                Ok(Event::Text(text))
            }
        }
    }

    fn reference(&mut self) -> Result<Event<'a>, Error> {
        let rest = self.rest();
        match rest[1..].iter().position(|&b| matches!(b, b';' | b'&' | b'<')) {
            Some(at) if rest[1 + at] == b';' => {
                let name = &self.source[self.pos + 1..self.pos + 1 + at];
                self.pos += at + 2;
                self.state = State::Text;
                Ok(Event::Reference(name))
            }
            _ => Err(Error("Unclosed reference")),
        }
    }

    fn markup(&mut self) -> Result<Event<'a>, Error> {
        self.state = State::Text;
        let rest = self.rest();
        match rest.get(1) {
            None => Err(Error("Unclosed tag")),
            Some(b'!') => self.bang(),
            Some(b'/') => {
                let end = tag_end(rest).ok_or(Error("Unclosed tag"))?;
                self.end_tag(end)
            }
            Some(b'?') => {
                let end = rest
                    .iter()
                    .enumerate()
                    .find(|&(at, &b)| b == b'>' && at > 0 && rest[at - 1] == b'?')
                    .map(|(at, _)| at)
                    .ok_or(Error("Unclosed processing instruction"))?;
                if end < 3 {
                    return Err(Error("Malformed processing instruction"));
                }
                self.pos += end + 1;
                Ok(Event::Other)
            }
            Some(_) => {
                let end = tag_end(rest).ok_or(Error("Unclosed tag"))?;
                self.start_tag(end)
            }
        }
    }

    fn start_tag(&mut self, end: usize) -> Result<Event<'a>, Error> {
        let content = &self.source[self.pos + 1..self.pos + end];
        self.pos += end + 1;
        if let Some(inner) = content.strip_suffix('/') {
            return Ok(Event::Empty(name_of(inner)));
        }
        let name = name_of(content);
        if self.open.len() >= MAX_DEPTH {
            return Err(Error("Elements nested too deeply"));
        }
        self.open.push(name);
        Ok(Event::Start(name))
    }

    fn end_tag(&mut self, end: usize) -> Result<Event<'a>, Error> {
        let content = &self.source[self.pos + 2..self.pos + end];
        self.pos += end + 1;
        let name = match content.bytes().rposition(|b| !is_space(b)) {
            Some(last) => &content[..last + 1],
            None => content,
        };
        match self.open.pop() {
            Some(expected) if expected == name => Ok(Event::End(name)),
            Some(_) => Err(Error("Mismatched end tag")),
            None => Err(Error("Unmatched end tag")),
        }
    }

    fn bang(&mut self) -> Result<Event<'a>, Error> {
        let rest = self.rest();
        let end = match rest.get(2) {
            Some(b'-') => rest
                .iter()
                .enumerate()
                .find(|&(at, &b)| b == b'>' && at > 5 && rest[..at].ends_with(b"--"))
                .map(|(at, _)| at),
            Some(b'[') => rest
                .iter()
                .enumerate()
                .find(|&(at, &b)| b == b'>' && rest[..at].ends_with(b"]]"))
                .map(|(at, _)| at),
            Some(b'D' | b'd') => skip_doctype(rest),
            _ => return Err(Error("Invalid markup declaration")),
        }
        .ok_or(Error("Unclosed markup declaration"))?;
        let declaration = &rest[..=end];
        let well_formed = match rest[2] {
            b'-' => declaration.starts_with(b"<!--"),
            b'[' => declaration.starts_with(b"<![CDATA["),
            _ => {
                declaration.len() >= 9
                    && declaration[..9].eq_ignore_ascii_case(b"<!DOCTYPE")
                    && declaration[9..declaration.len() - 1].iter().any(|&b| !is_space(b))
            }
        };
        if !well_formed {
            return Err(Error("Malformed markup declaration"));
        }
        self.pos += end + 1;
        Ok(Event::Other)
    }
}

/// The name of a tag: everything up to the first whitespace.
fn name_of(content: &str) -> &str {
    let len = content.bytes().position(is_space).unwrap_or(content.len());
    &content[..len]
}

/// Index of the `>` that closes the tag starting at `tag[0]`, ignoring any inside quoted attribute values.
fn tag_end(tag: &[u8]) -> Option<usize> {
    let mut quote = 0u8;
    for (at, &b) in tag.iter().enumerate() {
        match (quote, b) {
            (0, b'>') => return Some(at),
            (0, b'\'' | b'"') => quote = b,
            (q, b) if q != 0 && q == b => quote = 0,
            _ => {}
        }
    }
    None
}

fn find(haystack: &[u8], needle: u8) -> Option<usize> {
    haystack.iter().position(|&b| b == needle)
}

/// Index of the `>` closing a DOCTYPE that starts at `chunk[0]`. Declarations in the internal subset are skipped,
/// never interpreted.
fn skip_doctype(chunk: &[u8]) -> Option<usize> {
    enum Dtd {
        Before(u8),
        Inside,
        After,
        Comment,
        Instruction,
        Declaration,
        Quoted,
    }
    let mut state = Dtd::Before(0);
    let mut at = 0;
    while at < chunk.len() {
        let cur = &chunk[at..];
        match state {
            Dtd::Before(0) => {
                let i = cur.iter().position(|&b| matches!(b, b'\'' | b'"' | b'[' | b'>'))?;
                match cur[i] {
                    quote @ (b'\'' | b'"') => state = Dtd::Before(quote),
                    b'[' => state = Dtd::Inside,
                    _ => return Some(at + i),
                }
                at += i + 1;
            }
            Dtd::Before(quote) => {
                at += find(cur, quote)? + 1;
                state = Dtd::Before(0);
            }
            Dtd::Inside => {
                let i = cur.iter().position(|&b| b == b']' || b == b'<')?;
                if cur[i] == b']' {
                    state = Dtd::After;
                    at += i + 1;
                    continue;
                }
                let markup = &cur[i + 1..];
                let (next, skip) = if markup.starts_with(b"?") {
                    (Dtd::Instruction, 1)
                } else if markup.starts_with(b"!--") {
                    (Dtd::Comment, 3)
                } else if markup.starts_with(b"!ELEMENT") {
                    (Dtd::Declaration, 8)
                } else if markup.starts_with(b"!ENTITY") {
                    (Dtd::Quoted, 7)
                } else if markup.starts_with(b"!ATTLIST") {
                    (Dtd::Quoted, 8)
                } else if markup.starts_with(b"!NOTATION") {
                    (Dtd::Quoted, 9)
                } else {
                    let close = find(markup, b'>')?;
                    at += i + 1 + close + 1;
                    continue;
                };
                state = next;
                at += i + 1 + skip;
            }
            Dtd::After => return Some(at + find(cur, b'>')?),
            Dtd::Comment => {
                let close = cur
                    .iter()
                    .enumerate()
                    .find(|&(i, &b)| b == b'>' && cur[..i].ends_with(b"--"))?
                    .0;
                state = Dtd::Inside;
                at += close + 1;
            }
            Dtd::Instruction => {
                let close = cur
                    .iter()
                    .enumerate()
                    .find(|&(i, &b)| b == b'>' && i > 0 && cur[i - 1] == b'?')?
                    .0;
                state = Dtd::Inside;
                at += close;
            }
            Dtd::Declaration => {
                at += find(cur, b'>')? + 1;
                state = Dtd::Inside;
            }
            Dtd::Quoted => {
                at += tag_end(cur)?;
                state = Dtd::Inside;
            }
        }
    }
    None
}

/// What a `&name;` reference stands for: a character reference (`#65`, `#x41`) or one of the five predefined entities.
/// Anything else, including declared entities, resolves to nothing.
pub fn resolve_reference(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let (digits, radix) = match number.strip_prefix('x') {
            Some(hex) => (hex, 16),
            None => (number, 10),
        };
        if digits.starts_with(['+', '-']) {
            return None;
        }
        let code = u32::from_str_radix(digits, radix).ok().filter(|&code| code != 0)?;
        return char::from_u32(code);
    }
    match name {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "apos" => Some('\''),
        "quot" => Some('"'),
        _ => None,
    }
}
