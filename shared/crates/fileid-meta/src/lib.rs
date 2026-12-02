//! Readers for untrusted metadata. Every reader works on a byte slice, allocates no more than a small multiple of the
//! input, never panics on malformed input and never recurses.

#![forbid(unsafe_code)]

pub mod exif;
pub mod xml;
