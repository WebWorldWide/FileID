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
pub use config::{Config, RopeMode};
pub(crate) use ops::silu;
pub use decoder::{Model, ModelOptions, text_position};
pub use weights::Weights;

#[cfg(test)]
mod tests;
