//! Bounded zip reader for the archives FileID opens: document containers (docx, xlsx, pptx, epub) whose XML text is
//! extracted, and runtime packs that are unpacked into a staging directory.
//!
//! It reads the central directory (with ZIP64), and stored and deflate entries. Encrypted entries, other compression
//! methods, multi-disk archives and archives with prefixed data are refused. Sizes are checked against the file and
//! against caller limits before any data is decompressed, and output never exceeds the size the directory declares.

#![deny(unsafe_code)]

mod archive;
mod cp437;
#[allow(unsafe_code)]
mod crc32;
mod inflate;

#[cfg(feature = "writer")]
pub mod writer;

pub use archive::{Archive, EntryInfo, EntryReader, Limits};

use std::fmt;
use std::io;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The archive is malformed or inconsistent.
    Invalid(&'static str),
    /// The archive uses a feature this reader refuses: another compression method, multiple disks or ZIP64 when disallowed.
    Unsupported(&'static str),
    /// A size in the archive exceeds a limit.
    TooLarge(&'static str),
    /// The entry is encrypted.
    Encrypted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(error) => write!(f, "zip read failed: {error}"),
            Error::Invalid(message) => write!(f, "invalid zip archive: {message}"),
            Error::Unsupported(message) => write!(f, "unsupported zip archive: {message}"),
            Error::TooLarge(message) => write!(f, "zip archive exceeds a limit: {message}"),
            Error::Encrypted => f.write_str("zip entry is encrypted"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Io(error)
    }
}

impl From<Error> for io::Error {
    fn from(error: Error) -> Self {
        match error {
            Error::Io(error) => error,
            other => io::Error::new(io::ErrorKind::InvalidData, other),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Inflates a raw deflate stream into at most `limit` bytes. Returns the output and whether the stream's final block
/// ended within it; a stream whose input runs out first is an error.
pub fn inflate(input: &[u8], limit: usize) -> Result<(Vec<u8>, bool)> {
    let room = limit
        .checked_add(inflate::MIN_ROOM)
        .ok_or(Error::TooLarge("inflate limit"))?;
    let mut out = vec![0u8; room];
    let mut pos = 0;
    let mut inflater = inflate::Inflater::new();
    let (_, status) = inflater.run(input, true, &mut out, &mut pos)?;
    let finished = match status {
        inflate::Status::Done => true,
        inflate::Status::NeedOutput => false,
        inflate::Status::NeedInput => return Err(Error::Invalid("deflate stream ends early")),
    };
    out.truncate(pos.min(limit));
    Ok((out, finished && pos <= limit))
}
