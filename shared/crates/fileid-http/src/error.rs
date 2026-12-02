use std::fmt;
use std::io;

#[derive(Debug)]
pub enum Error {
    InvalidUrl(String),
    InvalidHeader(&'static str),
    Proxy(String),
    Config(String),
    Connect(io::Error),
    Io(io::Error),
    Timeout(Phase),
    Protocol(ProtocolError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Connect,
    Write,
    Read,
    Total,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolError {
    BadStatusLine,
    BadHeader,
    BareLineFeed,
    HeadTooLarge,
    TooManyHeaders,
    BadContentLength,
    UnsupportedTransferEncoding,
    BadChunk,
    TrailerTooLarge,
    UnexpectedInterim,
    ConnectionClosed,
}

impl Error {
    pub fn is_timeout(&self) -> bool {
        matches!(self, Error::Timeout(_))
    }

    pub(crate) fn closed_before_response(&self) -> bool {
        matches!(self, Error::Protocol(ProtocolError::ConnectionClosed))
            || matches!(self, Error::Io(e) if matches!(
                e.kind(),
                io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionAborted
            ))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidUrl(reason) => write!(f, "invalid URL: {reason}"),
            Error::InvalidHeader(reason) => write!(f, "invalid request header: {reason}"),
            Error::Proxy(reason) => write!(f, "proxy: {reason}"),
            Error::Config(reason) => write!(f, "client configuration: {reason}"),
            Error::Connect(_) => f.write_str("error trying to connect"),
            Error::Io(_) => f.write_str("connection error"),
            Error::Timeout(Phase::Connect) => f.write_str("timed out connecting"),
            Error::Timeout(Phase::Write) => f.write_str("timed out sending the request"),
            Error::Timeout(Phase::Read) => f.write_str("timed out waiting for data"),
            Error::Timeout(Phase::Total) => f.write_str("request exceeded its time limit"),
            Error::Protocol(p) => write!(f, "malformed HTTP response: {p}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Connect(e) | Error::Io(e) => Some(e),
            Error::Protocol(p) => Some(p),
            _ => None,
        }
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ProtocolError::BadStatusLine => "bad status line",
            ProtocolError::BadHeader => "bad header line",
            ProtocolError::BareLineFeed => "line ended without a carriage return",
            ProtocolError::HeadTooLarge => "response head is too large",
            ProtocolError::TooManyHeaders => "too many header lines",
            ProtocolError::BadContentLength => "bad or conflicting Content-Length",
            ProtocolError::UnsupportedTransferEncoding => "unsupported Transfer-Encoding",
            ProtocolError::BadChunk => "bad chunked framing",
            ProtocolError::TrailerTooLarge => "chunked trailer is too large",
            ProtocolError::UnexpectedInterim => "unexpected interim response",
            ProtocolError::ConnectionClosed => "connection closed before the response was complete",
        })
    }
}

impl std::error::Error for ProtocolError {}

impl From<ProtocolError> for Error {
    fn from(p: ProtocolError) -> Self {
        Error::Protocol(p)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
