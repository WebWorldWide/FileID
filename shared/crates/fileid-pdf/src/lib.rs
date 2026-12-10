//! Dependency-free PDF reader for FileID: page count, metadata, text and the dominant page image.
//!
//! `Document::open` takes the file bytes; every limit in [`Limits`] bounds time and memory so damaged
//! or hostile files return an error instead of hanging. Encrypted files that open without a password
//! are decrypted; others are refused with [`PdfError::Encrypted`]. JPX, JBIG2 and CCITT images are
//! reported as unsupported.
#![forbid(unsafe_code)]

pub mod bidi;
pub mod content;
pub mod crypt;
pub mod doc;
pub mod error;
pub mod extract;
pub mod filters;
pub mod font;
pub mod image;
pub mod lexer;
pub mod limits;
pub mod matrix;
pub mod meta;
pub mod normalize;
pub mod object;
pub mod objstm;
pub mod pages;
pub mod recover;
#[doc(hidden)]
pub mod testkit;
pub mod text;
pub mod textstring;
mod unicode_tables;
pub mod xref;

pub use doc::Document;
pub use error::{PdfError, Result};
pub use extract::TextReport;
pub use image::{ImagePixels, PageImage};
pub use limits::Limits;
pub use meta::Metadata;
