// SPDX-License-Identifier: Apache-2.0
//! Metal backend for the language model (macOS, feature `metal`). The Metal and Foundation
//! frameworks are reached through the Objective-C runtime; no crate wraps them.

mod device;
mod ffi;
mod kernels;
mod model;

pub use model::{CHUNK, MetalModel};

#[cfg(test)]
mod tests;
