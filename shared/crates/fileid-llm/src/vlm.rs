// SPDX-License-Identifier: Apache-2.0
//! Image description with a Qwen3-VL model: text GGUF plus its projector (mmproj) GGUF.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crate::error::{LlmError, Result};
use crate::gguf::Gguf;
use crate::kernel::Isa;
use crate::model::{Model, ModelOptions, text_position};
use crate::sampler::argmax;
use crate::tokenizer::Tokenizer;
use crate::vision::{ImageEmbeddings, ImageLimits, Projector, RgbImage, VisionEncoder, preprocess};
use crate::vulkan::Context;

const QWEN25_SYSTEM: &str = "<|im_start|>system\nYou are a helpful assistant.<|im_end|>\n";
const START: &str = "<|vision_start|>";
const END: &str = "<|vision_end|>";
const PLAIN_GENERATION_PROMPT: &str =
    "{%- if add_generation_prompt %}\n    {{- '<|im_start|>assistant\\n' }}\n{%- endif %}";

#[derive(Debug, Clone, Copy)]
pub struct VlmOptions {
    pub threads: usize,
    pub isa: Option<Isa>,
    pub limits: ImageLimits,
    /// Follow llama.cpp's CPU arithmetic in the vision tower and the language model (half-precision
    /// attention for small batches, its Q8_0 accumulation order and rounding) so greedy text agrees
    /// with it. On by default on AArch64 with half-precision arithmetic, off elsewhere; off selects the
    /// f32 attention path.
    pub llama_attention: bool,
    /// Run the language model and the vision tower on a Vulkan device (the system loader, or
    /// `FILEID_VULKAN_LIB`). Either stays on the CPU when the device cannot run it (a layout or
    /// limit it lacks); loading fails only when neither can use the device.
    pub vulkan: bool,
    /// Run the language model on the Metal GPU (macOS with the `metal` feature); the vision
    /// tower stays on the CPU. Takes precedence over `vulkan`.
    pub metal: bool,
}

impl Default for VlmOptions {
    fn default() -> Self {
        Self {
            threads: 4,
            isa: None,
            limits: ImageLimits::default(),
            llama_attention: llama_arithmetic_is_native(),
            vulkan: false,
            metal: false,
        }
    }
}

#[cfg(all(feature = "metal", target_os = "macos"))]
fn load_metal(gguf: &Gguf, source: &mut BufReader<File>, options: ModelOptions) -> Result<Model> {
    Model::load_metal(gguf, source, options)
}

#[cfg(not(all(feature = "metal", target_os = "macos")))]
fn load_metal(_: &Gguf, _: &mut BufReader<File>, _: ModelOptions) -> Result<Model> {
    Err(LlmError::Unsupported(
        "metal: built without the metal feature on macOS".into(),
    ))
}

/// llama.cpp's half-precision attention is what its AArch64 kernels do; without native half
/// arithmetic (or off AArch64) following it costs software emulation for no agreement benefit, so
/// the default there is the fast path.
pub fn llama_arithmetic_is_native() -> bool {
    #[cfg(target_arch = "aarch64")]
    {
        crate::kernel::fp16_neon::available()
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        false
    }
}

/// Where the image sits relative to the question inside the user turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImagePlacement {
    /// `<image> question`, as llama-mtmd-cli sends it.
    BeforeText,
    /// `question <image>`, as the FileID engine's llama-server request orders its content parts.
    AfterText,
}

#[derive(Debug, Clone)]
pub struct Timings {
    pub encode_seconds: f64,
    pub prefill_seconds: f64,
    pub decode_seconds: f64,
}

#[derive(Debug, Clone)]
pub struct Description {
    pub text: String,
    pub ids: Vec<u32>,
    pub image_tokens: usize,
    pub prompt_tokens: usize,
    /// Prompt tokens whose keys and values came from the previous request instead of a prefill.
    pub cached_tokens: usize,
    /// With `force`: for each forced token, whether greedy decoding would have chosen it, and the
    /// logit gap between the greedy choice and the forced token.
    pub forced_agreement: Vec<(bool, f32)>,
    /// Gap between the best and second-best first-token logits; small means a near tie.
    pub first_margin: f32,
    pub timings: Timings,
}

/// Generated token ids and, per forced token, whether greedy decoding agreed and by what logit gap.
type Decoded = (Vec<u32>, Vec<(bool, f32)>);

/// A prompt fed up to its last token: the logits that choose the first generated token.
pub(crate) struct Prefilled {
    pub(crate) logits: Vec<f32>,
    pub(crate) image_tokens: usize,
    pub(crate) prompt_tokens: usize,
    pub(crate) cached_tokens: usize,
    pub(crate) first_margin: f32,
    pub(crate) timings: Timings,
}

/// Gap between the best and second-best logits.
pub(crate) fn margin(logits: &[f32]) -> f32 {
    let best = argmax(logits) as usize;
    let second = logits
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != best)
        .fold(f32::NEG_INFINITY, |m, (_, v)| m.max(*v));
    logits[best] - second
}

/// The model family a text model and projector pair belong to; it decides the prompt layout and
/// how image tokens take rotary positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Qwen3,
    Qwen25,
    Mistral,
}

pub struct Vlm {
    family: Family,
    bos: Option<u32>,
    model: Model,
    tokenizer: Tokenizer,
    vision: VisionEncoder,
    stop_tokens: Vec<u32>,
    limits: ImageLimits,
    trace_dir: Option<PathBuf>,
    cancel: Option<Box<dyn Fn() -> bool + Send>>,
}

impl Vlm {
    pub fn load(text_model: &Path, projector: &Path, options: VlmOptions) -> Result<Self> {
        let read = |path: &Path| -> Result<(Gguf, BufReader<File>)> {
            let file = File::open(path)?;
            let len = file.metadata()?.len();
            let gguf = Gguf::read(BufReader::new(file), len)?;
            Ok((gguf, BufReader::with_capacity(1 << 20, File::open(path)?)))
        };
        let (text_gguf, mut text_source) = read(text_model)?;
        let (mm_gguf, mut mm_source) = read(projector)?;
        let model_options = ModelOptions {
            threads: options.threads,
            max_ctx: 1,
            isa: options.isa,
        };
        let (mut model, model_error, context) = if options.metal {
            (
                load_metal(&text_gguf, &mut text_source, model_options)?,
                None,
                None,
            )
        } else if options.vulkan {
            let ctx = Context::open(false)?;
            match Model::load_vulkan_on(
                Arc::clone(&ctx),
                &text_gguf,
                &mut text_source,
                model_options,
            ) {
                Ok(model) => (model, None, Some(ctx)),
                Err(e) => (
                    Model::load(&text_gguf, &mut text_source, model_options)?,
                    Some(e),
                    Some(ctx),
                ),
            }
        } else {
            (
                Model::load(&text_gguf, &mut text_source, model_options)?,
                None,
                None,
            )
        };
        model.set_llama_attention(options.llama_attention);
        let gpu_vision = context
            .map(|ctx| VisionEncoder::load_vulkan(&mm_gguf, &mut mm_source, ctx, options.threads));
        let vision = match (gpu_vision, model_error) {
            (Some(Ok(vision)), _) => vision,
            (Some(Err(_)), Some(model_error)) => return Err(model_error),
            _ if options.llama_attention => VisionEncoder::load_llama_compatible(
                &mm_gguf,
                &mut mm_source,
                options.threads,
                options.isa,
            )?,
            _ => VisionEncoder::load(&mm_gguf, &mut mm_source, options.threads, options.isa)?,
        };
        let arch = text_gguf
            .meta("general.architecture")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let family = match (arch, vision.config().projector) {
            ("qwen3vl", Projector::Qwen3) => Family::Qwen3,
            ("qwen2vl", Projector::Qwen25) => Family::Qwen25,
            ("llama", Projector::Pixtral) => Family::Mistral,
            _ => {
                return Err(LlmError::Unsupported(format!(
                    "language model {arch} with this projector"
                )));
            }
        };
        let limits = options.limits.for_projector(vision.config().projector);
        let config = model.config();
        if vision.config().projection_dim != config.hidden
            || vision.config().deepstack_layers.len() != config.n_deepstack
        {
            return Err(LlmError::Shape(
                "projector and language model do not belong together".into(),
            ));
        }
        let tokenizer = Tokenizer::from_gguf(&text_gguf)?;
        let stop_names: &[&str] = if family == Family::Mistral {
            &["</s>"]
        } else {
            &["<|im_end|>", "<|endoftext|>"]
        };
        let stop_tokens = stop_names
            .iter()
            .filter_map(|t| tokenizer.token_id(t))
            .collect();
        let bos = (family == Family::Mistral).then(|| {
            text_gguf
                .meta("tokenizer.ggml.bos_token_id")
                .and_then(|v| v.as_u64())
                .map_or(1, |id| id as u32)
        });
        Ok(Self {
            family,
            bos,
            model,
            tokenizer,
            vision,
            stop_tokens,
            limits,
            trace_dir: None,
            cancel: None,
        })
    }

    /// Whether `text_model` is a GGUF this runtime can drive together with a vision projector: the
    /// `qwen3vl` architecture with a chat template whose generation prompt is a plain open assistant
    /// turn (the thinking variants open a reasoning block this runtime does not write), `qwen2vl`,
    /// or a Tekken-tokenised `llama` model (Mistral).
    pub fn supports(text_model: &Path) -> bool {
        let Ok(file) = File::open(text_model) else {
            return false;
        };
        let Ok(len) = file.metadata().map(|m| m.len()) else {
            return false;
        };
        Gguf::read(BufReader::new(file), len).is_ok_and(|gguf| {
            let text = |key: &str| gguf.meta(key).and_then(|m| m.as_str());
            match text("general.architecture") {
                Some("qwen3vl") => text("tokenizer.chat_template")
                    .is_some_and(|template| template.contains(PLAIN_GENERATION_PROMPT)),
                Some("qwen2vl") => true,
                Some("llama") => text("tokenizer.ggml.pre") == Some("tekken"),
                _ => false,
            }
        })
    }

    /// Generation stops with `LlmError::Cancelled` once `cancelled` returns true; it is checked
    /// between the prompt stages and before every generated token.
    pub fn set_cancel(&mut self, cancelled: Option<Box<dyn Fn() -> bool + Send>>) {
        self.cancel = cancelled;
    }

    fn check_cancel(&self) -> Result<()> {
        match &self.cancel {
            Some(cancelled) if cancelled() => Err(LlmError::Cancelled),
            _ => Ok(()),
        }
    }

    /// Writes every row of every layer's output, per decode call, into `dir` for comparison with
    /// another runtime. Slow and large; for debugging only.
    pub fn trace_to(&mut self, dir: PathBuf) {
        self.model.trace_rows(true);
        self.trace_dir = Some(dir);
    }

    fn write_trace(&mut self, call: usize) -> Result<()> {
        let Some(dir) = self.trace_dir.clone() else {
            return Ok(());
        };
        let hidden = self.model.config().hidden;
        for (name, rows) in self.model.take_row_trace() {
            let bytes: Vec<u8> = rows.iter().flat_map(|v| v.to_le_bytes()).collect();
            let width = if name.starts_with("Kcur") || name.starts_with("Vcur") {
                self.model.config().kv_width()
            } else if name.starts_with("ffn_gate")
                || name.starts_with("ffn_up")
                || name.starts_with("ffn_swiglu")
            {
                self.model.config().ffn
            } else {
                hidden
            };
            let file = format!("c{call}_{name}_{width}x{}.f32", rows.len() / width);
            std::fs::write(dir.join(file), bytes)?;
        }
        Ok(())
    }

    pub fn family(&self) -> Family {
        self.family
    }

    pub fn vision(&self) -> &VisionEncoder {
        &self.vision
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn encode_text(&self, text: &str) -> Vec<u32> {
        self.tokenizer.encode(text)
    }

    pub fn embed(&self, image: &RgbImage) -> Result<ImageEmbeddings> {
        self.vision
            .encode(&preprocess(image, self.vision.config(), self.limits)?)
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
            self.describe_embeddings(&embeddings, prompt, max_tokens, placement)?;
        description.timings.encode_seconds = encode_seconds;
        Ok(description)
    }

    pub fn describe_embeddings(
        &mut self,
        embeddings: &ImageEmbeddings,
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
    ) -> Result<Description> {
        self.describe_forced(embeddings, prompt, max_tokens, placement, &[])
    }

    fn decode(
        &mut self,
        mut logits: Vec<f32>,
        max_tokens: usize,
        force: &[u32],
    ) -> Result<Decoded> {
        let mut ids = Vec::new();
        let mut forced_agreement = Vec::new();
        let mut pick = None;
        while ids.len() < max_tokens {
            self.check_cancel()?;
            let mut next = pick.take().unwrap_or_else(|| argmax(&logits));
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
            if force.len() > ids.len() {
                logits = self.model.forward(&[next])?.to_vec();
            } else {
                pick = Some(self.model.forward_greedy(&[next])?);
            }
            self.write_trace(1000 + ids.len() - 1)?;
        }
        Ok((ids, forced_agreement))
    }

    fn chat_tokens(&self, prompt: &str) -> Vec<u32> {
        match self.family {
            Family::Qwen3 => self.tokenizer.encode(&format!(
                "<|im_start|>user\n{prompt}<|im_end|>\n<|im_start|>assistant\n"
            )),
            Family::Qwen25 => self.tokenizer.encode(&format!(
                "{QWEN25_SYSTEM}<|im_start|>user\n{prompt}<|im_end|>\n<|im_start|>assistant\n"
            )),
            Family::Mistral => {
                let mut ids: Vec<u32> = self.bos.into_iter().collect();
                ids.extend(self.tokenizer.encode(&format!("[INST]{prompt}[/INST]")));
                ids
            }
        }
    }

    /// The token ids before and after the image for a question placed `placement` the image.
    fn prompt_parts(&self, prompt: &str, placement: ImagePlacement) -> (Vec<u32>, Vec<u32>) {
        let (open, close) = match self.family {
            Family::Mistral => ("[INST]", "[IMG_END]"),
            _ => (START, END),
        };
        let (head, tail) = match (self.family, placement) {
            (Family::Mistral, ImagePlacement::BeforeText) => {
                (open.to_string(), format!("{close}{prompt}[/INST]"))
            }
            (Family::Mistral, ImagePlacement::AfterText) => {
                (format!("{open}{prompt}"), format!("{close}[/INST]"))
            }
            (_, ImagePlacement::BeforeText) => (
                format!("<|im_start|>user\n{open}"),
                format!("{close}{prompt}<|im_end|>\n<|im_start|>assistant\n"),
            ),
            (_, ImagePlacement::AfterText) => (
                format!("<|im_start|>user\n{prompt}{open}"),
                format!("{close}<|im_end|>\n<|im_start|>assistant\n"),
            ),
        };
        let head = match self.family {
            Family::Qwen25 => format!("{QWEN25_SYSTEM}{head}"),
            _ => head,
        };
        let mut head_ids: Vec<u32> = self.bos.into_iter().collect();
        head_ids.extend(self.tokenizer.encode(&head));
        (head_ids, self.tokenizer.encode(&tail))
    }

    /// Answers a text-only `prompt` with greedy decoding, at most `max_tokens` new tokens.
    pub fn chat(&mut self, prompt: &str, max_tokens: usize) -> Result<Description> {
        self.check_cancel()?;
        let tokens = self.chat_tokens(prompt);
        self.model
            .resize_context(tokens.len() + max_tokens.saturating_add(1));
        let started = Instant::now();
        let logits = self.model.forward(&tokens)?.to_vec();
        let prefill_seconds = started.elapsed().as_secs_f64();
        let decode_started = Instant::now();
        let (ids, forced_agreement) = self.decode(logits, max_tokens, &[])?;
        let decode_seconds = decode_started.elapsed().as_secs_f64();
        let shown: Vec<u32> = ids
            .iter()
            .copied()
            .filter(|id| !self.stop_tokens.contains(id))
            .collect();
        Ok(Description {
            text: self.tokenizer.decode(&shown),
            ids,
            image_tokens: 0,
            prompt_tokens: tokens.len(),
            cached_tokens: 0,
            forced_agreement,
            first_margin: 0.0,
            timings: Timings {
                encode_seconds: 0.0,
                prefill_seconds,
                decode_seconds,
            },
        })
    }

    /// Like `describe_embeddings`, but feeds `force` instead of its own choices and records how
    /// often greedy decoding agrees with it. Used to compare against another runtime's output.
    pub fn describe_forced(
        &mut self,
        embeddings: &ImageEmbeddings,
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
        force: &[u32],
    ) -> Result<Description> {
        self.describe_images_forced(
            std::slice::from_ref(embeddings),
            prompt,
            max_tokens,
            placement,
            force,
        )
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
        let mut description =
            self.describe_images_forced(&embeddings, prompt, max_tokens, placement, &[])?;
        description.timings.encode_seconds = encode_seconds;
        Ok(description)
    }

    /// Token runs around `images` images: the first before the first image, one between each
    /// pair, and the last after the last image.
    fn prompt_runs(&self, prompt: &str, placement: ImagePlacement, images: usize) -> Vec<Vec<u32>> {
        let (head, tail) = self.prompt_parts(prompt, placement);
        let between = match self.family {
            Family::Mistral => "[IMG_END]".to_string(),
            _ => format!("{END}{START}"),
        };
        let between = self.tokenizer.encode(&between);
        let mut runs = vec![head];
        runs.extend(std::iter::repeat_n(between, images.saturating_sub(1)));
        runs.push(tail);
        runs
    }

    fn image_positions(
        &self,
        embeddings: &ImageEmbeddings,
        origin: usize,
    ) -> (Vec<[u32; 4]>, usize) {
        let image_tokens = embeddings.tokens();
        let (gw, gh) = (embeddings.grid_w, embeddings.grid_h);
        if self.family == Family::Mistral {
            return (
                (0..image_tokens)
                    .map(|i| text_position(origin + i))
                    .collect(),
                origin + image_tokens,
            );
        }
        (
            (0..image_tokens)
                .map(|i| {
                    let (y, x) = ((i / gw) as u32, (i % gw) as u32);
                    let t = origin as u32;
                    [t, t + y, t + x, 0]
                })
                .collect(),
            origin + gw.max(gh),
        )
    }

    fn describe_images_forced(
        &mut self,
        images: &[ImageEmbeddings],
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
        force: &[u32],
    ) -> Result<Description> {
        let mut prefilled = self.prefill_images(images, prompt, max_tokens, placement)?;
        let decode_started = Instant::now();
        let logits = std::mem::take(&mut prefilled.logits);
        let (ids, forced_agreement) = self.decode(logits, max_tokens, force)?;
        let mut description = self.finish(ids, prefilled, decode_started.elapsed().as_secs_f64());
        description.forced_agreement = forced_agreement;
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
        let shown: Vec<u32> = ids
            .iter()
            .copied()
            .filter(|id| !self.stop_tokens.contains(id))
            .collect();
        Description {
            text: self.tokenizer.decode(&shown),
            ids,
            image_tokens: prefilled.image_tokens,
            prompt_tokens: prefilled.prompt_tokens,
            cached_tokens: prefilled.cached_tokens,
            forced_agreement: Vec::new(),
            first_margin: prefilled.first_margin,
            timings: Timings {
                decode_seconds,
                ..prefilled.timings
            },
        }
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
        let mut prefilled = self.prefill_images(
            std::slice::from_ref(&embeddings),
            prompt,
            max_tokens,
            placement,
        )?;
        prefilled.timings.encode_seconds = encode_seconds;
        Ok(prefilled)
    }

    fn prefill_images(
        &mut self,
        images: &[ImageEmbeddings],
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
    ) -> Result<Prefilled> {
        if images.is_empty() {
            return Err(LlmError::Shape("a description needs an image".into()));
        }
        let hidden = self.model.config().hidden;
        let n_deepstack = self.model.config().n_deepstack;
        if images
            .iter()
            .any(|e| e.width != hidden || e.deepstack.len() != n_deepstack)
        {
            return Err(LlmError::Shape(
                "embeddings do not fit the language model".into(),
            ));
        }
        let runs = self.prompt_runs(prompt, placement, images.len());
        let image_tokens: usize = images.iter().map(ImageEmbeddings::tokens).sum();
        let prompt_tokens = runs.iter().map(Vec::len).sum::<usize>() + image_tokens;

        self.check_cancel()?;
        let started = Instant::now();
        let cached_tokens = self
            .model
            .start_with_prefix(&runs[0], prompt_tokens + max_tokens.saturating_add(1))?;
        self.write_trace(0)?;
        let mut call = 1;
        let mut logits = None;
        for (index, run) in runs.iter().enumerate().skip(1) {
            let embeddings = &images[index - 1];
            let (positions, after) = self.image_positions(embeddings, self.model.next_position());
            let extra: Vec<&[f32]> = embeddings.deepstack.iter().map(Vec::as_slice).collect();
            self.model
                .forward_embeddings(&embeddings.main, &positions, &extra, after, false)?;
            self.write_trace(call)?;
            call += 1;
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
            self.write_trace(call)?;
            call += 1;
        }
        let logits = logits.ok_or_else(|| LlmError::Shape("no logits produced".into()))?;
        if let Some(dir) = &self.trace_dir {
            let bytes: Vec<u8> = logits.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(dir.join("logits.f32"), bytes)?;
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::{MetaValue, write_gguf};

    fn file_with_architecture(tag: &str, arch: &str, template: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("fileid-llm-vlm-{tag}-{}.gguf", std::process::id()));
        let metadata = vec![
            (
                "general.architecture".to_string(),
                MetaValue::Str(arch.into()),
            ),
            (
                "tokenizer.chat_template".to_string(),
                MetaValue::Str(template.into()),
            ),
        ];
        let mut bytes = Vec::new();
        write_gguf(&mut bytes, &metadata, &[], |_| Ok(Vec::new())).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    const PLAIN: &str =
        "{%- if add_generation_prompt %}\n    {{- '<|im_start|>assistant\\n' }}\n{%- endif %}";
    const THINKING: &str = "{%- if add_generation_prompt %}\n    {{- '<|im_start|>assistant\\n<think>\\n' }}\n{%- endif %}";

    #[test]
    fn only_plain_qwen3vl_text_models_are_supported() {
        let vl = file_with_architecture("vl", "qwen3vl", PLAIN);
        let thinking = file_with_architecture("thinking", "qwen3vl", THINKING);
        let text = file_with_architecture("text", "qwen3", PLAIN);
        let llama = file_with_architecture("llama", "llama", PLAIN);
        assert!(Vlm::supports(&vl));
        assert!(!Vlm::supports(&thinking));
        assert!(!Vlm::supports(&text));
        assert!(!Vlm::supports(&llama));
        assert!(!Vlm::supports(Path::new("/nonexistent/model.gguf")));
        for path in [vl, thinking, text, llama] {
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn a_file_that_is_not_gguf_is_not_supported() {
        let path =
            std::env::temp_dir().join(format!("fileid-llm-vlm-junk-{}.gguf", std::process::id()));
        std::fs::write(&path, b"not a gguf file").unwrap();
        assert!(!Vlm::supports(&path));
        let _ = std::fs::remove_file(path);
    }
}
