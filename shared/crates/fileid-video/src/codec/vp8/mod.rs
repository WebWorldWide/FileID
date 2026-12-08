//! VP8 decoding (RFC 6386): entropy decoder, headers, tokens, intra and inter prediction, inverse
//! transforms and loop filter.

pub mod bool_decoder;
pub mod decode;
pub mod header;
pub mod inter;
#[rustfmt::skip]
pub mod inter_tables;
pub mod loop_filter;
pub mod modes;
pub mod predict;
#[rustfmt::skip]
pub mod tables;
pub mod tokens;
pub mod transform;

pub use decode::{Decoder, decode as decode_planes};
