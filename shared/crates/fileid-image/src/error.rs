use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file is malformed.
    Invalid(&'static str),
    /// The data ends before the image does.
    Truncated,
    /// The file uses a feature these codecs do not implement.
    Unsupported(&'static str),
    /// The image is larger than the caller's limits allow.
    LimitExceeded(&'static str),
    /// Reading or writing an image file failed.
    Io(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(what) => write!(f, "invalid image: {what}"),
            Error::Truncated => f.write_str("image data is truncated"),
            Error::Unsupported(what) => write!(f, "unsupported image: {what}"),
            Error::LimitExceeded(what) => write!(f, "image exceeds a limit: {what}"),
            Error::Io(what) => write!(f, "image i/o: {what}"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Io(error.to_string())
    }
}

impl std::error::Error for Error {}

impl From<fileid_jpeg::Error> for Error {
    fn from(error: fileid_jpeg::Error) -> Self {
        match error {
            fileid_jpeg::Error::Truncated => Error::Truncated,
            fileid_jpeg::Error::Unsupported(what) => Error::Unsupported(what),
            fileid_jpeg::Error::TooLarge => Error::LimitExceeded("JPEG size"),
            fileid_jpeg::Error::Malformed(what) => Error::Invalid(what),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
