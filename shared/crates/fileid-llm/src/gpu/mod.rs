// SPDX-License-Identifier: Apache-2.0
//! Experimental GPU backends (feature `gpu-experimental`). Lab only; not wired into the decoder.
//! Design and measurements: ~/FileIDDev/briefs/runtimes/GPU.md.

#[cfg(target_os = "macos")]
pub mod metal;
