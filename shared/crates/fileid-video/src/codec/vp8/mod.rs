//! VP8 key-frame decoding (RFC 6386): entropy decoder, headers, tokens, intra prediction,
//! inverse transforms and loop filter. Inter frames are not decoded.

pub mod bool_decoder;
pub mod decode;
pub mod header;
pub mod loop_filter;
pub mod predict;
#[rustfmt::skip]
pub mod tables;
pub mod transform;

pub use decode::decode as decode_planes;
