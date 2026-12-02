// SPDX-License-Identifier: Apache-2.0
use std::fmt;

#[derive(Debug)]
pub enum LlmError {
    Io(std::io::Error),
    Format(String),
    Unsupported(String),
    Missing(String),
    Shape(String),
    ContextFull { capacity: usize },
    Cancelled,
}

impl LlmError {
    pub fn format(message: impl Into<String>) -> Self {
        Self::Format(message.into())
    }
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "i/o error: {e}"),
            Self::Format(m) => write!(f, "invalid file: {m}"),
            Self::Unsupported(m) => write!(f, "unsupported: {m}"),
            Self::Missing(m) => write!(f, "missing: {m}"),
            Self::Shape(m) => write!(f, "shape mismatch: {m}"),
            Self::ContextFull { capacity } => {
                write!(f, "context window of {capacity} tokens is full")
            }
            Self::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for LlmError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for LlmError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, LlmError>;
