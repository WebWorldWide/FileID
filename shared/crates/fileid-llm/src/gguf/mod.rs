// SPDX-License-Identifier: Apache-2.0
//! GGUF container: bounds-checked reader and streaming writer.

mod reader;
mod types;
mod writer;

pub use reader::Gguf;
pub use types::{GgmlType, MetaValue, TensorInfo};
pub use writer::{TensorDesc, write_gguf};

pub const MAGIC: [u8; 4] = *b"GGUF";
pub const DEFAULT_ALIGNMENT: u64 = 32;

#[cfg(test)]
mod tests;
