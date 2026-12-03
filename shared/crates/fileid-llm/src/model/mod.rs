// SPDX-License-Identifier: Apache-2.0
//! Qwen3 decoder.

mod attention;
mod attention_half;
mod config;
mod decoder;
mod ops;
mod weights;

pub mod synthetic;

pub use attention::AttentionShape;
pub use config::{Arch, Config};
pub use decoder::{Model, ModelOptions, text_position};
pub(crate) use ops::rms_norm;
pub use weights::Weights;

#[cfg(test)]
mod tests;
