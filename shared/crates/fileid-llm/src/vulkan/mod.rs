// SPDX-License-Identifier: Apache-2.0
//! Vulkan compute backend. The system loader is opened at run time (`vulkan-1.dll`,
//! `libvulkan.so.1`, or the library named by `FILEID_VULKAN_LIB`); nothing is linked or bundled.

mod device;
mod ffi;
mod kernels;
mod loader;
mod matrix;
mod model;
mod vision;

pub use device::{Context, DeviceInfo};
pub use loader::LIBRARY_ENV;
pub use model::GpuModel;
pub(crate) use vision::{TowerInput, VisionTower};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod vision_tests;
