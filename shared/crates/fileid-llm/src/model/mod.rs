// SPDX-License-Identifier: Apache-2.0
//! Qwen3 decoder.

mod attention;
mod attention_half;
mod config;
mod decoder;
mod gpu;
mod ops;
mod weights;

pub mod synthetic;

pub use attention::AttentionShape;
pub use config::{Arch, Config, RopeMode};
pub use decoder::{Model, ModelOptions, Sequence, text_position};
pub(crate) use ops::{rms_norm, silu};
pub use weights::Weights;

#[cfg(all(test, feature = "metal", target_os = "macos"))]
pub(crate) use ops::Rope;
#[cfg(test)]
pub(crate) use ops::rms_norm as rms_norm_for_tests;

#[cfg(test)]
mod tests;
