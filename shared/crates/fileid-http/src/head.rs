//! Strict HTTP/1.1 response head parsing and body framing. These functions are pure so they can be fuzzed without a socket.

use crate::error::ProtocolError;

pub const MAX_HEAD_BYTES: usize = 64 * 1024;
pub const MAX_HEADERS: usize = 128;
pub const MAX_INTERIM_RESPONSES: usize = 8;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Headers(Vec<(String, String)>);

impl Headers {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn get_all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.0
            .iter()
            .filter(move |(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub minor_version: u8,
    pub status: u16,
    pub headers: Headers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyFraming {
    None,
    Length(u64),
    Chunked,
    UntilClose,
}

/// Parses one response head from the start of `buf`. Returns `Ok(None)` while the head is incomplete and otherwise the head with the number of bytes it occupies.
pub fn parse_head(buf: &[u8]) -> Result<Option<(Head, usize)>, ProtocolError> {
    reject_garbage_prefix(buf)?;
    let Some(end) = find_head_end(buf) else {
        let limit = buf.len().min(MAX_HEAD_BYTES);
        if has_bare_line_ending(&buf[..limit], true) {
            return Err(ProtocolError::BareLineFeed);
        }
        return if buf.len() >= MAX_HEAD_BYTES {
            Err(ProtocolError::HeadTooLarge)
        } else {
            Ok(None)
        };
    };
    let block = &buf[..end];
    if block.contains(&0) || has_bare_line_ending(block, false) {
        return Err(ProtocolError::BareLineFeed);
    }
    let mut lines = block
        .split(|&b| b == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line));
    let (minor_version, status) = parse_status_line(lines.next().unwrap_or_default())?;
    let mut headers = Vec::new();
    for line in lines {
        if headers.len() == MAX_HEADERS {
            return Err(ProtocolError::TooManyHeaders);
        }
        headers.push(parse_header_line(line)?);
    }
    Ok(Some((
        Head {
            minor_version,
            status,
            headers: Headers(headers),
        },
        end + 4,
    )))
}

fn reject_garbage_prefix(buf: &[u8]) -> Result<(), ProtocolError> {
    const PREFIX: &[u8] = b"HTTP/1.";
    let n = buf.len().min(PREFIX.len());
    if buf[..n] == PREFIX[..n] {
        Ok(())
    } else {
        Err(ProtocolError::BadStatusLine)
    }
}

fn find_head_end(buf: &[u8]) -> Option<usize> {
    let limit = buf.len().min(MAX_HEAD_BYTES);
    buf[..limit].windows(4).position(|w| w == b"\r\n\r\n")
}

/// True when a line feed has no carriage return before it, or a carriage return has no line feed after it. A carriage return in the last byte of a partial head is still waiting for its line feed.
fn has_bare_line_ending(block: &[u8], partial: bool) -> bool {
    block.iter().enumerate().any(|(i, &b)| match b {
        b'\n' => i == 0 || block[i - 1] != b'\r',
        b'\r' => match block.get(i + 1) {
            Some(&next) => next != b'\n',
            None => !partial,
        },
        _ => false,
    })
}

fn parse_status_line(line: &[u8]) -> Result<(u8, u16), ProtocolError> {
    let bad = ProtocolError::BadStatusLine;
    let rest = line.strip_prefix(b"HTTP/1.").ok_or(bad)?;
    let (&minor, rest) = rest.split_first().ok_or(bad)?;
    let minor_version = match minor {
        b'0' => 0,
        b'1' => 1,
        _ => return Err(bad),
    };
    let rest = rest.strip_prefix(b" ").ok_or(bad)?;
    let (digits, reason) = rest.split_at_checked(3).ok_or(bad)?;
    if !digits.iter().all(u8::is_ascii_digit) || !(reason.is_empty() || reason[0] == b' ') {
        return Err(bad);
    }
    if !reason
        .iter()
        .all(|&b| b == b'\t' || (0x20..0x7f).contains(&b) || b >= 0x80)
    {
        return Err(bad);
    }
    let status = digits
        .iter()
        .fold(0u16, |acc, d| acc * 10 + u16::from(d - b'0'));
    if status < 100 {
        return Err(bad);
    }
    Ok((minor_version, status))
}

fn parse_header_line(line: &[u8]) -> Result<(String, String), ProtocolError> {
    let bad = ProtocolError::BadHeader;
    if matches!(line.first(), Some(b' ' | b'\t')) {
        return Err(bad);
    }
    let colon = line.iter().position(|&b| b == b':').ok_or(bad)?;
    let (name, value) = (&line[..colon], &line[colon + 1..]);
    if name.is_empty() || !name.iter().copied().all(is_token_byte) {
        return Err(bad);
    }
    let value = trim_optional_whitespace(value);
    if !value
        .iter()
        .all(|&b| b == b'\t' || (0x20..0x7f).contains(&b) || b >= 0x80)
    {
        return Err(bad);
    }
    Ok((
        String::from_utf8_lossy(name).to_ascii_lowercase(),
        String::from_utf8_lossy(value).into_owned(),
    ))
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

fn trim_optional_whitespace(mut value: &[u8]) -> &[u8] {
    while let [b' ' | b'\t', rest @ ..] = value {
        value = rest;
    }
    while let [rest @ .., b' ' | b'\t'] = value {
        value = rest;
    }
    value
}

pub fn is_interim(status: u16) -> bool {
    (100..200).contains(&status) && status != 101
}

impl Head {
    /// The validated `Content-Length`, or `None` when absent. Several copies must agree and a list is refused.
    pub fn content_length(&self) -> Result<Option<u64>, ProtocolError> {
        let mut found: Option<u64> = None;
        for value in self.headers.get_all("content-length") {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(ProtocolError::BadContentLength);
            }
            let parsed = value
                .parse::<u64>()
                .map_err(|_| ProtocolError::BadContentLength)?;
            if found.is_some_and(|previous| previous != parsed) {
                return Err(ProtocolError::BadContentLength);
            }
            found = Some(parsed);
        }
        Ok(found)
    }

    pub fn framing(&self, request_was_head: bool) -> Result<BodyFraming, ProtocolError> {
        let length = self.content_length()?;
        let mut encodings = self.headers.get_all("transfer-encoding");
        let encoding = encodings.next();
        if encodings.next().is_some() {
            return Err(ProtocolError::UnsupportedTransferEncoding);
        }
        if let Some(encoding) = encoding
            && (!encoding.eq_ignore_ascii_case("chunked")
                || length.is_some()
                || self.minor_version == 0)
        {
            return Err(ProtocolError::UnsupportedTransferEncoding);
        }
        if request_was_head || self.status == 204 || self.status == 304 || is_interim(self.status) {
            return Ok(BodyFraming::None);
        }
        Ok(match (encoding, length) {
            (Some(_), _) => BodyFraming::Chunked,
            (None, Some(n)) => BodyFraming::Length(n),
            (None, None) => BodyFraming::UntilClose,
        })
    }

    pub fn keeps_connection_alive(&self) -> bool {
        let mut close = false;
        let mut keep_alive = false;
        for value in self.headers.get_all("connection") {
            for token in value.split(',').map(str::trim) {
                close |= token.eq_ignore_ascii_case("close");
                keep_alive |= token.eq_ignore_ascii_case("keep-alive");
            }
        }
        !close && (self.minor_version == 1 || keep_alive)
    }
}

const MAX_CHUNK_SIZE_DIGITS: u8 = 16;
const MAX_CHUNK_EXTENSION_BYTES: u16 = 1024;
const MAX_TRAILER_BYTES: u32 = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChunkState {
    Size { value: u64, digits: u8 },
    Extension { size: u64, bytes: u16 },
    SizeLineFeed { size: u64 },
    Data { remaining: u64 },
    DataCarriageReturn,
    DataLineFeed,
    TrailerLineStart { bytes: u32 },
    TrailerLine { bytes: u32 },
    TrailerLineFeed { bytes: u32 },
    EndLineFeed,
    Done,
}

/// Incremental decoder for `Transfer-Encoding: chunked`. Output never exceeds input, and framing state is a handful of integers.
#[derive(Debug, Clone)]
pub struct ChunkDecoder {
    state: ChunkState,
}

impl Default for ChunkDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl ChunkDecoder {
    pub fn new() -> Self {
        Self {
            state: ChunkState::Size {
                value: 0,
                digits: 0,
            },
        }
    }

    pub fn is_done(&self) -> bool {
        self.state == ChunkState::Done
    }

    /// Appends decoded body bytes to `out` and returns how many input bytes were consumed. Stops at the end of the message, leaving anything after it unconsumed.
    pub fn decode(&mut self, input: &[u8], out: &mut Vec<u8>) -> Result<usize, ProtocolError> {
        let bad = ProtocolError::BadChunk;
        let mut i = 0;
        while i < input.len() && self.state != ChunkState::Done {
            let b = input[i];
            match self.state {
                ChunkState::Data { remaining } => {
                    let take = usize::try_from(remaining)
                        .unwrap_or(usize::MAX)
                        .min(input.len() - i);
                    out.extend_from_slice(&input[i..i + take]);
                    i += take;
                    let left = remaining - take as u64;
                    self.state = if left == 0 {
                        ChunkState::DataCarriageReturn
                    } else {
                        ChunkState::Data { remaining: left }
                    };
                    continue;
                }
                ChunkState::Size { value, digits } => match b {
                    b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F' => {
                        if digits == MAX_CHUNK_SIZE_DIGITS {
                            return Err(bad);
                        }
                        let nibble = u64::from((b as char).to_digit(16).unwrap_or(0) as u8);
                        self.state = ChunkState::Size {
                            value: (value << 4) | nibble,
                            digits: digits + 1,
                        };
                    }
                    b';' | b' ' | b'\t' if digits > 0 => {
                        self.state = ChunkState::Extension {
                            size: value,
                            bytes: 0,
                        }
                    }
                    b'\r' if digits > 0 => self.state = ChunkState::SizeLineFeed { size: value },
                    _ => return Err(bad),
                },
                ChunkState::Extension { size, bytes } => match b {
                    b'\r' => self.state = ChunkState::SizeLineFeed { size },
                    b'\n' => return Err(ProtocolError::BareLineFeed),
                    _ if bytes == MAX_CHUNK_EXTENSION_BYTES
                        || (b < 0x20 && b != b'\t')
                        || b == 0x7f =>
                    {
                        return Err(bad);
                    }
                    _ => {
                        self.state = ChunkState::Extension {
                            size,
                            bytes: bytes + 1,
                        }
                    }
                },
                ChunkState::SizeLineFeed { size } => {
                    if b != b'\n' {
                        return Err(bad);
                    }
                    self.state = if size == 0 {
                        ChunkState::TrailerLineStart { bytes: 0 }
                    } else {
                        ChunkState::Data { remaining: size }
                    };
                }
                ChunkState::DataCarriageReturn => {
                    if b != b'\r' {
                        return Err(bad);
                    }
                    self.state = ChunkState::DataLineFeed;
                }
                ChunkState::DataLineFeed => {
                    if b != b'\n' {
                        return Err(bad);
                    }
                    self.state = ChunkState::Size {
                        value: 0,
                        digits: 0,
                    };
                }
                ChunkState::TrailerLineStart { bytes } => match b {
                    b'\r' => self.state = ChunkState::EndLineFeed,
                    b'\n' => return Err(ProtocolError::BareLineFeed),
                    _ => self.state = self.trailer_byte(bytes, b)?,
                },
                ChunkState::TrailerLine { bytes } => match b {
                    b'\r' => self.state = ChunkState::TrailerLineFeed { bytes: bytes + 1 },
                    b'\n' => return Err(ProtocolError::BareLineFeed),
                    _ => self.state = self.trailer_byte(bytes, b)?,
                },
                ChunkState::TrailerLineFeed { bytes } => {
                    if b != b'\n' {
                        return Err(bad);
                    }
                    self.state = ChunkState::TrailerLineStart { bytes: bytes + 1 };
                }
                ChunkState::EndLineFeed => {
                    if b != b'\n' {
                        return Err(bad);
                    }
                    self.state = ChunkState::Done;
                }
                ChunkState::Done => {}
            }
            i += 1;
        }
        Ok(i)
    }

    fn trailer_byte(&self, bytes: u32, b: u8) -> Result<ChunkState, ProtocolError> {
        if bytes >= MAX_TRAILER_BYTES {
            return Err(ProtocolError::TrailerTooLarge);
        }
        if (b < 0x20 && b != b'\t') || b == 0x7f {
            return Err(ProtocolError::BadChunk);
        }
        Ok(ChunkState::TrailerLine { bytes: bytes + 1 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(text: &str) -> Head {
        let (head, used) = parse_head(text.as_bytes()).unwrap().unwrap();
        assert_eq!(used, text.len());
        head
    }

    #[test]
    fn parses_status_and_headers_case_insensitively() {
        let h = head(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-9/100\r\nCONTENT-LENGTH:  10 \r\n\r\n",
        );
        assert_eq!(h.status, 206);
        assert_eq!(h.minor_version, 1);
        assert_eq!(h.headers.get("content-range"), Some("bytes 0-9/100"));
        assert_eq!(h.content_length().unwrap(), Some(10));
        assert_eq!(h.framing(false).unwrap(), BodyFraming::Length(10));
    }

    #[test]
    fn reports_incomplete_and_bytes_used() {
        assert_eq!(parse_head(b"HTTP/1.1 200 OK\r\nA: b\r\n").unwrap(), None);
        let (_, used) = parse_head(b"HTTP/1.1 200 OK\r\n\r\nBODY").unwrap().unwrap();
        assert_eq!(used, 19);
        assert_eq!(parse_head(b"").unwrap(), None);
        assert_eq!(parse_head(b"HTT").unwrap(), None);
    }

    #[test]
    fn rejects_malformed_heads() {
        for bad in [
            "HTTP/2 200 OK\r\n\r\n",
            "HTTP/1.2 200 OK\r\n\r\n",
            "HTTP/1.1 20 OK\r\n\r\n",
            "HTTP/1.1 2000 OK\r\n\r\n",
            "HTTP/1.1 099 OK\r\n\r\n",
            "HTTP/1.1 200OK\r\n\r\n",
            "HTTP/1.1 200 OK\n\r\n",
            "HTTP/1.1 200 OK\r\nA: b\n\r\n",
            "HTTP/1.1 200 OK\r\nA b\r\n\r\n",
            "HTTP/1.1 200 OK\r\n A: b\r\n\r\n",
            "HTTP/1.1 200 OK\r\nA : b\r\n\r\n",
            "HTTP/1.1 200 OK\r\n: b\r\n\r\n",
            "HTTP/1.1 200 OK\r\nA: b\0c\r\n\r\n",
            "HTTP/1.1 200 OK\r\nA: b\rc\r\n\r\n",
            "garbage\r\n\r\n",
        ] {
            assert!(
                parse_head(bad.as_bytes()).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn enforces_size_and_count_limits() {
        let mut many = String::from("HTTP/1.1 200 OK\r\n");
        for i in 0..=MAX_HEADERS {
            many.push_str(&format!("H{i}: v\r\n"));
        }
        many.push_str("\r\n");
        assert_eq!(
            parse_head(many.as_bytes()).unwrap_err(),
            ProtocolError::TooManyHeaders
        );

        let big = format!(
            "HTTP/1.1 200 OK\r\nX: {}\r\n\r\n",
            "a".repeat(MAX_HEAD_BYTES)
        );
        assert_eq!(
            parse_head(big.as_bytes()).unwrap_err(),
            ProtocolError::HeadTooLarge
        );
        let unterminated = format!("HTTP/1.1 200 OK\r\nX: {}", "a".repeat(MAX_HEAD_BYTES));
        assert_eq!(
            parse_head(unterminated.as_bytes()).unwrap_err(),
            ProtocolError::HeadTooLarge
        );
    }

    #[test]
    fn content_length_must_be_unambiguous() {
        assert_eq!(
            head("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 5\r\n\r\n")
                .content_length()
                .unwrap(),
            Some(5)
        );
        for bad in ["5, 5", "-1", "+5", "0x5", "", "99999999999999999999999"] {
            let h = head(&format!("HTTP/1.1 200 OK\r\nContent-Length: {bad}\r\n\r\n"));
            assert!(h.content_length().is_err(), "{bad:?}");
        }
        let conflicting = head("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\n");
        assert!(conflicting.content_length().is_err());
    }

    #[test]
    fn framing_follows_the_status_and_method() {
        assert_eq!(
            head("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n")
                .framing(true)
                .unwrap(),
            BodyFraming::None
        );
        assert_eq!(
            head("HTTP/1.1 204 No Content\r\n\r\n")
                .framing(false)
                .unwrap(),
            BodyFraming::None
        );
        assert_eq!(
            head("HTTP/1.1 304 Not Modified\r\n\r\n")
                .framing(false)
                .unwrap(),
            BodyFraming::None
        );
        assert_eq!(
            head("HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n")
                .framing(false)
                .unwrap(),
            BodyFraming::Chunked
        );
        assert_eq!(
            head("HTTP/1.1 200 OK\r\n\r\n").framing(false).unwrap(),
            BodyFraming::UntilClose
        );
    }

    #[test]
    fn smuggling_shaped_framing_is_refused() {
        for bad in [
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 5\r\n\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n",
            "HTTP/1.0 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
        ] {
            assert!(head(bad).framing(false).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn connection_reuse_follows_version_and_connection_tokens() {
        assert!(head("HTTP/1.1 200 OK\r\n\r\n").keeps_connection_alive());
        assert!(!head("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").keeps_connection_alive());
        assert!(!head("HTTP/1.0 200 OK\r\n\r\n").keeps_connection_alive());
        assert!(head("HTTP/1.0 200 OK\r\nConnection: Keep-Alive\r\n\r\n").keeps_connection_alive());
        assert!(
            !head("HTTP/1.1 200 OK\r\nConnection: keep-alive, close\r\n\r\n")
                .keeps_connection_alive()
        );
    }

    fn decode_all(input: &[u8], step: usize) -> Result<(Vec<u8>, usize, bool), ProtocolError> {
        let mut decoder = ChunkDecoder::new();
        let mut out = Vec::new();
        let mut consumed = 0;
        for piece in input.chunks(step) {
            consumed += decoder.decode(piece, &mut out)?;
            if decoder.is_done() {
                break;
            }
        }
        Ok((out, consumed, decoder.is_done()))
    }

    #[test]
    fn chunked_bodies_decode_at_any_split() {
        let wire = b"5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\nTrailer: x\r\n\r\nNEXT";
        for step in [1, 2, 3, 7, 64] {
            let (out, consumed, done) = decode_all(wire, step).unwrap();
            assert_eq!(out, b"hello world", "step {step}");
            assert!(done);
            assert_eq!(&wire[consumed..], b"NEXT");
        }
    }

    #[test]
    fn chunked_framing_errors_are_refused() {
        for bad in [
            &b"x\r\n"[..],
            b"\r\n",
            b"5\nhello\r\n",
            b"5\r\nhelloXX",
            b"5\r\nhello\n",
            b"11111111111111111\r\n",
            b"0\r\nbad\nline\r\n\r\n",
            b"0\r\n\n",
            b"5;ext\n",
        ] {
            assert!(decode_all(bad, 64).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn oversized_trailers_and_extensions_are_refused() {
        let mut trailer = b"0\r\n".to_vec();
        trailer.extend_from_slice(b"X: ");
        trailer.extend(std::iter::repeat_n(b'a', MAX_TRAILER_BYTES as usize + 10));
        assert_eq!(
            decode_all(&trailer, 4096).unwrap_err(),
            ProtocolError::TrailerTooLarge
        );

        let mut extension = b"5;".to_vec();
        extension.extend(std::iter::repeat_n(
            b'a',
            MAX_CHUNK_EXTENSION_BYTES as usize + 10,
        ));
        assert!(decode_all(&extension, 4096).is_err());
    }
}
