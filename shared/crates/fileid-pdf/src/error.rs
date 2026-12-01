use std::fmt;

/// Why a PDF could not be read. Every failure path returns one of these; the reader never panics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfError {
    Encrypted,
    Malformed(&'static str),
    Unsupported(&'static str),
    LimitExceeded(&'static str),
}

pub type Result<T> = std::result::Result<T, PdfError>;

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PdfError::Encrypted => f.write_str("the PDF is encrypted"),
            PdfError::Malformed(why) => write!(f, "malformed PDF: {why}"),
            PdfError::Unsupported(what) => write!(f, "unsupported PDF feature: {what}"),
            PdfError::LimitExceeded(what) => write!(f, "PDF limit exceeded: {what}"),
        }
    }
}

impl std::error::Error for PdfError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_the_cause() {
        assert_eq!(PdfError::Encrypted.to_string(), "the PDF is encrypted");
        assert!(PdfError::Malformed("xref").to_string().contains("xref"));
        assert!(
            PdfError::LimitExceeded("depth")
                .to_string()
                .contains("depth")
        );
    }
}
