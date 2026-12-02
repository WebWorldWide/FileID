use std::fmt;

use crate::types::Codec;

#[derive(Debug)]
pub enum Error {
    Truncated,
    Malformed(&'static str),
    LimitExceeded(&'static str),
    DeadlineExceeded,
    UnknownContainer,
    NoVideoTrack,
    Unsupported { codec: Codec },
    Refused(&'static str),
    Io(std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("input ends before the structure it describes"),
            Self::Malformed(why) => write!(f, "malformed input: {why}"),
            Self::LimitExceeded(what) => write!(f, "limit exceeded: {what}"),
            Self::DeadlineExceeded => f.write_str("time budget exceeded"),
            Self::UnknownContainer => f.write_str("not a recognised video container"),
            Self::NoVideoTrack => f.write_str("container has no video track"),
            Self::Unsupported { codec } => write!(f, "no in-process decoder for {codec:?}"),
            Self::Refused(why) => write!(f, "cannot write this stream: {why}"),
            Self::Io(err) => write!(f, "read failed: {err}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        if err.kind() == std::io::ErrorKind::UnexpectedEof {
            Self::Truncated
        } else {
            Self::Io(err)
        }
    }
}
