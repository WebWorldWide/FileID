// SPDX-License-Identifier: Apache-2.0
//! Image description and chat with a Gemma 3 model: text GGUF plus its SigLIP projector (mmproj) GGUF.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Instant;

use crate::error::{LlmError, Result};
use crate::gguf::Gguf;
use crate::kernel::Isa;
use crate::model::{Arch, Model, ModelOptions, text_position};
use crate::sampler::argmax;
use crate::tokenizer::{ChatMessage, Role, Tokenizer, render_gemma};
use crate::vision::{RgbImage, SiglipEncoder};
use crate::vlm::{Description, ImagePlacement, Prefilled, Timings, margin};
use crate::vulkan::Context;

const IMAGE_START: &str = "<start_of_image>";
const IMAGE_END: &str = "<end_of_image>";
const OPEN_MODEL_TURN: &str = "<start_of_turn>model\n";

/// Whether a forced token was also the greedy pick, and the logit margin between them.
type Agreement = (bool, f32);

pub struct GemmaVlm {
    model: Model,
    tokenizer: Tokenizer,
    vision: SiglipEncoder,
    stop_tokens: Vec<u32>,
    cancel: Option<Box<dyn Fn() -> bool + Send>>,
}

impl GemmaVlm {
    pub fn load(
        text_model: &Path,
        projector: &Path,
        threads: usize,
        isa: Option<Isa>,
    ) -> Result<Self> {
        Self::load_with(text_model, projector, threads, isa, false)
    }

    /// With `vulkan`, the SigLIP tower runs on a Vulkan device (the language model stays on the
    /// CPU); loading fails when the device cannot run it.
    pub fn load_with(
        text_model: &Path,
        projector: &Path,
        threads: usize,
        isa: Option<Isa>,
        vulkan: bool,
    ) -> Result<Self> {
        let read = |path: &Path| -> Result<(Gguf, BufReader<File>)> {
            let file = File::open(path)?;
            let len = file.metadata()?.len();
            let gguf = Gguf::read(BufReader::new(file), len)?;
            Ok((gguf, BufReader::with_capacity(1 << 20, File::open(path)?)))
        };
        let (text_gguf, mut text_source) = read(text_model)?;
        let (mm_gguf, mut mm_source) = read(projector)?;
        let options = ModelOptions {
            threads,
            max_ctx: 1,
            isa,
        };
        let model = Model::load(&text_gguf, &mut text_source, options)?;
        if model.config().arch != Arch::Gemma3 {
            return Err(LlmError::Unsupported("not a Gemma 3 language model".into()));
        }
        let vision = if vulkan {
            let context = Context::open(false)?;
            SiglipEncoder::load_vulkan(&mm_gguf, &mut mm_source, context, threads)?
        } else {
            SiglipEncoder::load(&mm_gguf, &mut mm_source, threads, isa)?
        };
        if vision.config().projection_dim != model.config().hidden {
            return Err(LlmError::Shape(
                "projector and language model do not belong together".into(),
            ));
        }
        let tokenizer = Tokenizer::from_gguf(&text_gguf)?;
        let stop_tokens = ["<end_of_turn>", "<eos>"]
            .iter()
            .filter_map(|t| tokenizer.token_id(t))
            .collect();
        Ok(Self {
            model,
            tokenizer,
            vision,
            stop_tokens,
            cancel: None,
        })
    }

    /// Whether `text_model` is a Gemma 3 GGUF.
    pub fn supports(text_model: &Path) -> bool {
        let Ok(file) = File::open(text_model) else {
            return false;
        };
        let Ok(len) = file.metadata().map(|m| m.len()) else {
            return false;
        };
        Gguf::read(BufReader::new(file), len).is_ok_and(|gguf| {
            gguf.meta("general.architecture").and_then(|m| m.as_str()) == Some("gemma3")
        })
    }

    pub fn set_cancel(&mut self, cancelled: Option<Box<dyn Fn() -> bool + Send>>) {
        self.cancel = cancelled;
    }

    fn check_cancel(&self) -> Result<()> {
        match &self.cancel {
            Some(cancelled) if cancelled() => Err(LlmError::Cancelled),
            _ => Ok(()),
        }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn vision(&self) -> &SiglipEncoder {
        &self.vision
    }

    pub fn tokenizer(&self) -> &Tokenizer {
        &self.tokenizer
    }

    pub fn embed(&self, image: &RgbImage) -> Result<Vec<f32>> {
        self.vision.encode(&self.vision.preprocess(image))
    }

    fn decode(
        &mut self,
        mut logits: Vec<f32>,
        max_tokens: usize,
        force: &[u32],
    ) -> Result<(Vec<u32>, Vec<Agreement>)> {
        let mut ids = Vec::new();
        let mut forced_agreement = Vec::new();
        while ids.len() < max_tokens {
            self.check_cancel()?;
            let mut next = argmax(&logits);
            if let Some(want) = force.get(ids.len()) {
                forced_agreement.push((
                    next == *want,
                    logits[next as usize] - logits[*want as usize],
                ));
                next = *want;
            }
            ids.push(next);
            if self.stop_tokens.contains(&next) || ids.len() >= max_tokens {
                break;
            }
            logits = self.model.forward(&[next])?.to_vec();
        }
        Ok((ids, forced_agreement))
    }

    fn describe_generated(
        &self,
        ids: Vec<u32>,
        forced_agreement: Vec<Agreement>,
        (image_tokens, prompt_tokens, cached_tokens): (usize, usize, usize),
        first_margin: f32,
        timings: Timings,
    ) -> Description {
        let shown: Vec<u32> = ids
            .iter()
            .copied()
            .filter(|id| !self.stop_tokens.contains(id))
            .collect();
        Description {
            text: self.tokenizer.decode(&shown),
            ids,
            image_tokens,
            prompt_tokens,
            cached_tokens,
            forced_agreement,
            first_margin,
            timings,
        }
    }

    /// Answers a text-only `prompt` with greedy decoding, at most `max_tokens` new tokens.
    pub fn chat(&mut self, prompt: &str, max_tokens: usize) -> Result<Description> {
        self.check_cancel()?;
        let tokens = self.tokenizer.encode(&render_gemma(&[ChatMessage {
            role: Role::User,
            content: prompt.to_string(),
        }]));
        self.model
            .resize_context(tokens.len() + max_tokens.saturating_add(1));
        let started = Instant::now();
        let logits = self.model.forward(&tokens)?.to_vec();
        let prefill_seconds = started.elapsed().as_secs_f64();
        let decode_started = Instant::now();
        let (ids, forced) = self.decode(logits, max_tokens, &[])?;
        Ok(self.describe_generated(
            ids,
            forced,
            (0, tokens.len(), 0),
            0.0,
            Timings {
                encode_seconds: 0.0,
                prefill_seconds,
                decode_seconds: decode_started.elapsed().as_secs_f64(),
            },
        ))
    }

    /// Answers `prompt` about `image` with greedy decoding, at most `max_tokens` new tokens.
    pub fn describe(
        &mut self,
        image: &RgbImage,
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
    ) -> Result<Description> {
        self.check_cancel()?;
        let started = Instant::now();
        let embeddings = self.embed(image)?;
        let encode_seconds = started.elapsed().as_secs_f64();
        let mut description =
            self.describe_embeddings(&embeddings, prompt, max_tokens, placement, &[])?;
        description.timings.encode_seconds = encode_seconds;
        Ok(description)
    }

    /// Like `describe` for precomputed image tokens; `force` replaces the model's own choices (see
    /// `Description::forced_agreement`).
    pub fn describe_embeddings(
        &mut self,
        embeddings: &[f32],
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
        force: &[u32],
    ) -> Result<Description> {
        self.describe_images(&[embeddings], prompt, max_tokens, placement, force)
    }

    /// Answers `prompt` about several images in one user turn, the images next to each other in
    /// the order given, as llama-server lays out a request with several image parts.
    pub fn describe_many(
        &mut self,
        images: &[RgbImage],
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
    ) -> Result<Description> {
        let started = Instant::now();
        let mut embeddings = Vec::with_capacity(images.len());
        for image in images {
            self.check_cancel()?;
            embeddings.push(self.embed(image)?);
        }
        let encode_seconds = started.elapsed().as_secs_f64();
        let slices: Vec<&[f32]> = embeddings.iter().map(Vec::as_slice).collect();
        let mut description = self.describe_images(&slices, prompt, max_tokens, placement, &[])?;
        description.timings.encode_seconds = encode_seconds;
        Ok(description)
    }

    fn describe_images(
        &mut self,
        images: &[&[f32]],
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
        force: &[u32],
    ) -> Result<Description> {
        let mut prefilled = self.prefill_images(images, prompt, max_tokens, placement)?;
        let decode_started = Instant::now();
        let logits = std::mem::take(&mut prefilled.logits);
        let (ids, forced) = self.decode(logits, max_tokens, force)?;
        let mut description = self.finish(ids, prefilled, decode_started.elapsed().as_secs_f64());
        description.forced_agreement = forced;
        Ok(description)
    }

    pub(crate) fn model_mut(&mut self) -> &mut Model {
        &mut self.model
    }

    pub(crate) fn stop_tokens(&self) -> &[u32] {
        &self.stop_tokens
    }

    /// The description of generated `ids` after `prefilled`, decoded in `decode_seconds`.
    pub(crate) fn finish(
        &self,
        ids: Vec<u32>,
        prefilled: Prefilled,
        decode_seconds: f64,
    ) -> Description {
        self.describe_generated(
            ids,
            Vec::new(),
            (
                prefilled.image_tokens,
                prefilled.prompt_tokens,
                prefilled.cached_tokens,
            ),
            prefilled.first_margin,
            Timings {
                decode_seconds,
                ..prefilled.timings
            },
        )
    }

    /// Encodes `image` and feeds the prompt around it, up to the logits of the first new token.
    pub(crate) fn prefill_image(
        &mut self,
        image: &RgbImage,
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
    ) -> Result<Prefilled> {
        self.check_cancel()?;
        let started = Instant::now();
        let embeddings = self.embed(image)?;
        let encode_seconds = started.elapsed().as_secs_f64();
        let mut prefilled = self.prefill_images(&[&embeddings], prompt, max_tokens, placement)?;
        prefilled.timings.encode_seconds = encode_seconds;
        Ok(prefilled)
    }

    fn prefill_images(
        &mut self,
        images: &[&[f32]],
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
    ) -> Result<Prefilled> {
        let hidden = self.model.config().hidden;
        if images.is_empty()
            || images
                .iter()
                .any(|e| e.is_empty() || !e.len().is_multiple_of(hidden))
        {
            return Err(LlmError::Shape(
                "image tokens do not fit the language model".into(),
            ));
        }
        let image_tokens: usize = images.iter().map(|e| e.len() / hidden).sum();
        let (head, tail) = match placement {
            ImagePlacement::BeforeText => (
                format!("<bos><start_of_turn>user\n{IMAGE_START}"),
                format!(
                    "{IMAGE_END}{}<end_of_turn>\n{OPEN_MODEL_TURN}",
                    prompt.trim_end()
                ),
            ),
            ImagePlacement::AfterText => (
                format!(
                    "<bos><start_of_turn>user\n{}{IMAGE_START}",
                    prompt.trim_start()
                ),
                format!("{IMAGE_END}<end_of_turn>\n{OPEN_MODEL_TURN}"),
            ),
        };
        let between = self.tokenizer.encode(&format!("{IMAGE_END}{IMAGE_START}"));
        let mut runs = vec![self.tokenizer.encode(&head)];
        runs.extend(std::iter::repeat_n(between, images.len() - 1));
        runs.push(self.tokenizer.encode(&tail));
        let prompt_tokens = runs.iter().map(Vec::len).sum::<usize>() + image_tokens;

        self.check_cancel()?;
        let started = Instant::now();
        let cached_tokens = self
            .model
            .start_with_prefix(&runs[0], prompt_tokens + max_tokens.saturating_add(1))?;
        let mut logits = None;
        for (index, run) in runs.iter().enumerate().skip(1) {
            let embeddings = images[index - 1];
            let origin = self.model.next_position();
            let count = embeddings.len() / hidden;
            let positions: Vec<[u32; 4]> = (0..count).map(|i| text_position(origin + i)).collect();
            self.model.forward_embeddings_with(
                embeddings,
                &positions,
                &[],
                origin + count,
                (false, true),
            )?;
            self.check_cancel()?;
            let last = index + 1 == runs.len();
            let rows = self.model.embed_tokens(run)?;
            let base = self.model.next_position();
            let positions: Vec<[u32; 4]> =
                (0..run.len()).map(|i| text_position(base + i)).collect();
            logits = self
                .model
                .forward_embeddings(&rows, &positions, &[], base + run.len(), last)?
                .map(<[f32]>::to_vec);
        }
        let logits = logits.ok_or_else(|| LlmError::Shape("no logits produced".into()))?;
        Ok(Prefilled {
            first_margin: margin(&logits),
            logits,
            image_tokens,
            prompt_tokens,
            cached_tokens,
            timings: Timings {
                encode_seconds: 0.0,
                prefill_seconds: started.elapsed().as_secs_f64(),
                decode_seconds: 0.0,
            },
        })
    }
}
