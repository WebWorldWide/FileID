// SPDX-License-Identifier: Apache-2.0
//! The GPU backends the decoder can hand its layers to.

use std::borrow::Cow;

use crate::error::Result;
#[cfg(all(feature = "metal", target_os = "macos"))]
use crate::metal::MetalModel;
use crate::vulkan::{DeviceInfo, GpuModel};

pub(super) enum Backend {
    Vulkan(Box<GpuModel>),
    #[cfg(all(feature = "metal", target_os = "macos"))]
    Metal(Box<MetalModel>),
}

type Rotations = [(Vec<f32>, Vec<f32>)];

impl Backend {
    /// Runs the rows through every layer; returns the last row's logits when asked.
    pub fn run(
        &mut self,
        x: &[f32],
        rotations: &Rotations,
        deepstack: &[&[f32]],
        start: usize,
        (want_logits, bidirectional): (bool, bool),
    ) -> Result<Option<Cow<'_, [f32]>>> {
        match self {
            Self::Vulkan(m) => {
                let _ = bidirectional;
                Ok(m.run(x, rotations, deepstack, start, want_logits)?
                    .map(Cow::Owned))
            }
            #[cfg(all(feature = "metal", target_os = "macos"))]
            Self::Metal(m) => {
                m.run(x, rotations, deepstack, start, (want_logits, bidirectional))?;
                Ok(want_logits.then(|| Cow::Borrowed(m.logits())))
            }
        }
    }

    /// The greedy pick of the last logits when the device computed it.
    pub fn argmax(&self) -> Option<u32> {
        match self {
            Self::Vulkan(_) => None,
            #[cfg(all(feature = "metal", target_os = "macos"))]
            Self::Metal(m) => Some(m.argmax()),
        }
    }

    pub fn capacity(&self) -> usize {
        match self {
            Self::Vulkan(m) => m.capacity(),
            #[cfg(all(feature = "metal", target_os = "macos"))]
            Self::Metal(m) => m.capacity(),
        }
    }

    pub fn ensure_capacity(&mut self, positions: usize) -> Result<()> {
        match self {
            Self::Vulkan(m) => m.ensure_capacity(positions),
            #[cfg(all(feature = "metal", target_os = "macos"))]
            Self::Metal(m) => m.ensure_capacity(positions),
        }
    }

    pub fn trace_layers(&mut self, on: bool) {
        match self {
            Self::Vulkan(m) => m.trace_layers(on),
            #[cfg(all(feature = "metal", target_os = "macos"))]
            Self::Metal(m) => m.trace_layers(on),
        }
    }

    pub fn take_layer_trace(&mut self) -> Vec<Vec<f32>> {
        match self {
            Self::Vulkan(m) => m.take_layer_trace(),
            #[cfg(all(feature = "metal", target_os = "macos"))]
            Self::Metal(m) => m.take_layer_trace(),
        }
    }

    pub fn vulkan_info(&self) -> Option<&DeviceInfo> {
        match self {
            Self::Vulkan(m) => Some(m.info()),
            #[cfg(all(feature = "metal", target_os = "macos"))]
            Self::Metal(_) => None,
        }
    }

    pub fn resident_bytes(&self) -> usize {
        match self {
            Self::Vulkan(m) => m.resident_bytes(),
            #[cfg(all(feature = "metal", target_os = "macos"))]
            Self::Metal(m) => m.resident_bytes(),
        }
    }

    /// Dequantises a token's embedding row from the device's own copy, when it keeps one the
    /// CPU can read.
    pub fn embed_row(&self, token: u32, out: &mut [f32]) -> Option<Result<()>> {
        match self {
            Self::Vulkan(_) => {
                let _ = (token, out);
                None
            }
            #[cfg(all(feature = "metal", target_os = "macos"))]
            Self::Metal(m) => Some(m.embed_row(token, out)),
        }
    }
}
