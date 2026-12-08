use std::borrow::Cow;
use std::fmt;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A parse, type or I/O error. Displays like serde_json's: the message, then ` at line L column C` when the error has
/// a place in the input. One pointer wide, so `Result<T>` stays small on the happy path.
pub struct Error(Box<Inner>);

struct Inner {
    message: Cow<'static, str>,
    line: usize,
    column: usize,
    io: Option<std::io::Error>,
}

impl Error {
    #[cold]
    pub fn custom(message: impl fmt::Display) -> Self {
        Self::new(Cow::Owned(message.to_string()))
    }

    #[cold]
    pub(crate) fn new(message: Cow<'static, str>) -> Self {
        Self(Box::new(Inner {
            message,
            line: 0,
            column: 0,
            io: None,
        }))
    }

    #[cold]
    pub(crate) fn io(error: std::io::Error) -> Self {
        Self(Box::new(Inner {
            message: Cow::Owned(error.to_string()),
            line: 0,
            column: 0,
            io: Some(error),
        }))
    }

    #[cold]
    pub fn missing_field(name: &str) -> Self {
        Self::custom(format_args!("missing field `{name}`"))
    }

    #[cold]
    pub fn duplicate_field(name: &str) -> Self {
        Self::custom(format_args!("duplicate field `{name}`"))
    }

    #[cold]
    pub fn unknown_field(name: &str, expected: &[&str]) -> Self {
        Self::custom(format_args!(
            "unknown field `{name}`, {}",
            OneOf(expected, "there are no fields")
        ))
    }

    #[cold]
    pub fn unknown_variant(name: &str, expected: &[&str]) -> Self {
        Self::custom(format_args!(
            "unknown variant `{name}`, {}",
            OneOf(expected, "there are no variants")
        ))
    }

    #[cold]
    pub fn invalid_value(unexpected: impl fmt::Display, expected: &str) -> Self {
        Self::custom(format_args!("invalid value: {unexpected}, expected {expected}"))
    }

    #[cold]
    pub fn invalid_length(len: usize, expected: &str) -> Self {
        Self::custom(format_args!("invalid length {len}, expected {expected}"))
    }

    /// 1-based line of the error in the input, or 0 when the error has no place (serialization, `from_value`).
    pub fn line(&self) -> usize {
        self.0.line
    }

    /// Byte column within [`Error::line`]; 0 when the error has no place, or is at the start of a line.
    pub fn column(&self) -> usize {
        self.0.column
    }

    /// True when the input ended before the value did.
    pub fn is_eof(&self) -> bool {
        self.0.message.starts_with("EOF while parsing")
    }

    pub(crate) fn has_position(&self) -> bool {
        self.0.line != 0
    }

    pub(crate) fn at(mut self, line: usize, column: usize) -> Self {
        self.0.line = line;
        self.0.column = column;
        self
    }

    pub(crate) fn without_position(mut self) -> Self {
        self.0.line = 0;
        self.0.column = 0;
        self
    }
}

struct OneOf<'a>(&'a [&'a str], &'static str);

impl fmt::Display for OneOf<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            [] => f.write_str(self.1),
            [only] => write!(f, "expected `{only}`"),
            [first, second] => write!(f, "expected `{first}` or `{second}`"),
            names => {
                f.write_str("expected one of ")?;
                for (index, name) in names.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "`{name}`")?;
                }
                Ok(())
            }
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.line == 0 {
            f.write_str(&self.0.message)
        } else {
            write!(f, "{} at line {} column {}", self.0.message, self.0.line, self.0.column)
        }
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Error({:?}, line: {}, column: {})",
            self.0.message, self.0.line, self.0.column
        )
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.io.as_ref().map(|error| error as _)
    }
}

impl From<Error> for std::io::Error {
    fn from(error: Error) -> Self {
        match error.0.io {
            Some(io) => io,
            None => std::io::Error::new(std::io::ErrorKind::InvalidData, error),
        }
    }
}
