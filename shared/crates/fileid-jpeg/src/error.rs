use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Truncated,
    Malformed(&'static str),
    Unsupported(&'static str),
    TooLarge,
}

pub type Result<T> = core::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Truncated => f.write_str("JPEG data ends early"),
            Error::Malformed(why) => write!(f, "malformed JPEG: {why}"),
            Error::Unsupported(what) => write!(f, "unsupported JPEG feature: {what}"),
            Error::TooLarge => f.write_str("JPEG is larger than the configured limits"),
        }
    }
}

impl std::error::Error for Error {}
