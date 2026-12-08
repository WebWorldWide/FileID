// SPDX-License-Identifier: Apache-2.0
//! FileID's own transformer runtime: GGUF reader, quantised CPU kernels and a Qwen3 decoder.

pub mod batch;
pub mod convert;
pub mod error;
pub mod flash;
#[cfg(target_arch = "aarch64")]
mod flash_neon;
pub mod gemma_vlm;
pub mod gguf;
pub mod json;
pub mod kernel;
pub mod kv_cache;
#[cfg(all(feature = "metal", target_os = "macos"))]
pub mod metal;
pub mod model;
pub mod quant;
pub mod rng;
pub mod runtime;
pub mod sampler;
pub mod tokenizer;
pub mod vision;
pub mod vlm;
pub mod vulkan;

pub use error::LlmError;
