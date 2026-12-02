// SPDX-License-Identifier: Apache-2.0
//! FileID's own transformer runtime: GGUF reader, quantised CPU kernels and a Qwen3 decoder.

pub mod cli;
pub mod convert;
pub mod error;
pub mod flash;
pub mod gguf;
#[cfg(feature = "gpu-experimental")]
pub mod gpu;
pub mod json;
pub mod kernel;
pub mod kv_cache;
pub mod model;
pub mod quant;
pub mod rng;
pub mod sampler;
pub mod tokenizer;
pub mod vision;
pub mod vlm;

pub use error::LlmError;
