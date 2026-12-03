// SPDX-License-Identifier: Apache-2.0
//! Image input for Qwen3-VL: reads the llama.cpp-style projector (mmproj) GGUF and turns an image
//! into the embeddings the language model consumes in place of image tokens.

mod attention;
mod config;
mod encoder;
mod image;
mod math;
mod patch;
mod posembed;
mod resample;
pub mod synthetic;

pub use config::{Projector, VisionConfig};
pub use encoder::{ImageEmbeddings, VisionEncoder};
pub use image::{ImageLimits, Preprocessed, RgbImage, preprocess, target_size};

#[cfg(test)]
mod tests;
