// SPDX-License-Identifier: Apache-2.0
//! One entry point over the model families this crate runs: Qwen3-VL and Gemma 3.

use std::path::Path;

use crate::error::Result;
use crate::gemma_vlm::GemmaVlm;
use crate::vision::RgbImage;
use crate::vlm::{Description, ImagePlacement, Vlm, VlmOptions};

pub enum Runtime {
    Qwen(Box<Vlm>),
    Gemma(Box<GemmaVlm>),
}

impl Runtime {
    /// Whether `text_model` is a GGUF one of the supported families can run.
    pub fn supports(text_model: &Path) -> bool {
        Vlm::supports(text_model) || GemmaVlm::supports(text_model)
    }

    pub fn load(text_model: &Path, projector: &Path, options: VlmOptions) -> Result<Self> {
        if GemmaVlm::supports(text_model) {
            return Ok(Self::Gemma(Box::new(GemmaVlm::load_with(
                text_model,
                projector,
                options.threads,
                options.isa,
                options.vulkan,
            )?)));
        }
        Ok(Self::Qwen(Box::new(Vlm::load(
            text_model, projector, options,
        )?)))
    }

    pub fn set_cancel(&mut self, cancelled: Option<Box<dyn Fn() -> bool + Send>>) {
        match self {
            Self::Qwen(vlm) => vlm.set_cancel(cancelled),
            Self::Gemma(vlm) => vlm.set_cancel(cancelled),
        }
    }

    pub fn describe(
        &mut self,
        image: &RgbImage,
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
    ) -> Result<Description> {
        match self {
            Self::Qwen(vlm) => vlm.describe(image, prompt, max_tokens, placement),
            Self::Gemma(vlm) => vlm.describe(image, prompt, max_tokens, placement),
        }
    }

    /// Several images in one user turn, next to each other in the order given.
    pub fn describe_many(
        &mut self,
        images: &[RgbImage],
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
    ) -> Result<Description> {
        match self {
            Self::Qwen(vlm) => vlm.describe_many(images, prompt, max_tokens, placement),
            Self::Gemma(vlm) => vlm.describe_many(images, prompt, max_tokens, placement),
        }
    }

    pub fn chat(&mut self, prompt: &str, max_tokens: usize) -> Result<Description> {
        match self {
            Self::Qwen(vlm) => vlm.chat(prompt, max_tokens),
            Self::Gemma(vlm) => vlm.chat(prompt, max_tokens),
        }
    }
}
