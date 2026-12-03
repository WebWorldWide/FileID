// SPDX-License-Identifier: Apache-2.0
//! Continuous batching of single-image descriptions: each request is encoded and prefilled on its
//! own, then joins the sequences already decoding, and every step feeds one token to each of them
//! in a single pass over the weights. A request may join or leave between any two steps. Greedy
//! output is token for token what `Runtime::describe` gives for the same request.

use std::sync::Arc;
use std::time::Instant;

use crate::error::{LlmError, Result};
use crate::model::{Model, Sequence};
use crate::runtime::Runtime;
use crate::sampler::argmax;
use crate::vision::RgbImage;
use crate::vlm::{Description, ImagePlacement, Prefilled};

pub type CancelCheck = Arc<dyn Fn() -> bool + Send + Sync>;

pub struct DescribeRequest {
    pub image: RgbImage,
    pub prompt: String,
    pub max_tokens: usize,
    pub placement: ImagePlacement,
    /// Checked while the request is encoded and prefilled and before every step.
    pub cancelled: Option<CancelCheck>,
}

struct Live<K> {
    key: K,
    sequence: Sequence,
    ids: Vec<u32>,
    max_tokens: usize,
    cancelled: Option<CancelCheck>,
    prefilled: Prefilled,
    decode_started: Instant,
}

/// The sequences decoding together, each tagged with the caller's key.
pub struct Batch<K> {
    live: Vec<Live<K>>,
}

impl<K> Default for Batch<K> {
    fn default() -> Self {
        Self { live: Vec::new() }
    }
}

impl<K> Batch<K> {
    pub fn len(&self) -> usize {
        self.live.len()
    }

    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    /// Bytes of key/value cache the sequences hold.
    pub fn kv_bytes(&self) -> usize {
        self.live.iter().map(|l| l.sequence.kv_bytes()).sum()
    }
}

/// Whether the token just chosen ends the sequence.
fn finished(ids: &[u32], max_tokens: usize, stop: &[u32]) -> bool {
    ids.len() >= max_tokens || ids.last().is_some_and(|id| stop.contains(id))
}

fn is_cancelled(cancelled: &Option<CancelCheck>) -> bool {
    cancelled.as_ref().is_some_and(|c| c())
}

impl Runtime {
    fn model_mut(&mut self) -> &mut Model {
        match self {
            Self::Qwen(vlm) => vlm.model_mut(),
            Self::Gemma(vlm) => vlm.model_mut(),
        }
    }

    fn model(&self) -> &Model {
        match self {
            Self::Qwen(vlm) => vlm.model(),
            Self::Gemma(vlm) => vlm.model(),
        }
    }

    fn stop_tokens(&self) -> &[u32] {
        match self {
            Self::Qwen(vlm) => vlm.stop_tokens(),
            Self::Gemma(vlm) => vlm.stop_tokens(),
        }
    }

    fn finish(&self, ids: Vec<u32>, prefilled: Prefilled, decode_seconds: f64) -> Description {
        match self {
            Self::Qwen(vlm) => vlm.finish(ids, prefilled, decode_seconds),
            Self::Gemma(vlm) => vlm.finish(ids, prefilled, decode_seconds),
        }
    }

    /// Whether several sequences can decode together: not when the language model runs on a
    /// Vulkan device, where `admit` completes every request by itself.
    pub fn supports_batch(&self) -> bool {
        self.model().supports_batch()
    }

    /// Key/value cache bytes one position of one sequence takes on the host.
    pub fn kv_bytes_per_token(&self) -> usize {
        let c = self.model().config();
        c.n_layers * c.n_kv_heads * c.head_dim * 2 * 2
    }

    /// Reuse of the prompt's opening run from the previous request; on by default.
    pub fn set_prefix_cache(&mut self, on: bool) {
        self.model_mut().set_prefix_cache(on);
    }

    /// Encodes and prefills `request`. A request whose first token already ends it, or that runs
    /// on a Vulkan device, comes back finished; any other joins `batch` for `step`.
    pub fn admit<K>(
        &mut self,
        batch: &mut Batch<K>,
        key: K,
        request: DescribeRequest,
    ) -> Result<Option<Description>> {
        let DescribeRequest {
            image,
            prompt,
            max_tokens,
            placement,
            cancelled,
        } = request;
        self.set_cancel(cancelled.clone().map(|c| {
            let check: Box<dyn Fn() -> bool + Send> = Box::new(move || c());
            check
        }));
        let result = if self.supports_batch() {
            self.prefill_image(&image, &prompt, max_tokens, placement)
                .map(Ok)
        } else {
            self.describe(&image, &prompt, max_tokens, placement)
                .map(Err)
        };
        self.set_cancel(None);
        let mut prefilled = match result? {
            Ok(prefilled) => prefilled,
            Err(description) => return Ok(Some(description)),
        };
        let decode_started = Instant::now();
        let mut ids = Vec::new();
        if max_tokens > 0 {
            if is_cancelled(&cancelled) {
                return Err(LlmError::Cancelled);
            }
            ids.push(argmax(&std::mem::take(&mut prefilled.logits)));
        }
        if max_tokens == 0 || finished(&ids, max_tokens, self.stop_tokens()) {
            let seconds = decode_started.elapsed().as_secs_f64();
            return Ok(Some(self.finish(ids, prefilled, seconds)));
        }
        let sequence = self.model_mut().detach_sequence()?;
        batch.live.push(Live {
            key,
            sequence,
            ids,
            max_tokens,
            cancelled,
            prefilled,
            decode_started,
        });
        Ok(None)
    }

    fn prefill_image(
        &mut self,
        image: &RgbImage,
        prompt: &str,
        max_tokens: usize,
        placement: ImagePlacement,
    ) -> Result<Prefilled> {
        match self {
            Self::Qwen(vlm) => vlm.prefill_image(image, prompt, max_tokens, placement),
            Self::Gemma(vlm) => vlm.prefill_image(image, prompt, max_tokens, placement),
        }
    }

    /// Feeds every sequence in `batch` its last token and picks the next. Returns the sequences
    /// that ended (stop token or token limit), were cancelled, or failed; the rest stay.
    pub fn step<K>(&mut self, batch: &mut Batch<K>) -> Vec<(K, Result<Description>)> {
        let mut done = Vec::new();
        let mut index = 0;
        while index < batch.live.len() {
            if is_cancelled(&batch.live[index].cancelled) {
                let live = batch.live.swap_remove(index);
                done.push((live.key, Err(LlmError::Cancelled)));
            } else {
                index += 1;
            }
        }
        if batch.live.is_empty() {
            return done;
        }
        let tokens: Vec<u32> = batch
            .live
            .iter()
            .map(|l| *l.ids.last().expect("a live sequence has a token"))
            .collect();
        let mut sequences: Vec<&mut Sequence> =
            batch.live.iter_mut().map(|l| &mut l.sequence).collect();
        let logits = match self.model_mut().decode_batch(&mut sequences, &tokens) {
            Ok(logits) => logits,
            Err(error) => {
                let message = error.to_string();
                let mut lives = std::mem::take(&mut batch.live).into_iter();
                if let Some(first) = lives.next() {
                    done.push((first.key, Err(error)));
                }
                done.extend(lives.map(|l| (l.key, Err(LlmError::Shape(message.clone())))));
                return done;
            }
        };
        let vocab = logits.len() / tokens.len();
        for (live, row) in batch.live.iter_mut().zip(logits.chunks_exact(vocab)) {
            live.ids.push(argmax(row));
        }
        let mut index = 0;
        while index < batch.live.len() {
            let live = &batch.live[index];
            if finished(&live.ids, live.max_tokens, self.stop_tokens()) {
                let live = batch.live.swap_remove(index);
                let seconds = live.decode_started.elapsed().as_secs_f64();
                let description = self.finish(live.ids, live.prefilled, seconds);
                done.push((live.key, Ok(description)));
            } else {
                index += 1;
            }
        }
        done
    }

    /// Describes every request, at most `limit` decoding together, admitting the next request as
    /// soon as one ends. Results come back in request order.
    pub fn describe_batch(
        &mut self,
        requests: Vec<DescribeRequest>,
        limit: usize,
    ) -> Vec<Result<Description>> {
        let mut results: Vec<Option<Result<Description>>> = std::iter::repeat_with(|| None)
            .take(requests.len())
            .collect();
        let mut batch = Batch::default();
        let mut queue = requests.into_iter().enumerate();
        loop {
            while batch.len() < limit.max(1) {
                let Some((key, request)) = queue.next() else {
                    break;
                };
                match self.admit(&mut batch, key, request) {
                    Ok(None) => {}
                    Ok(Some(description)) => results[key] = Some(Ok(description)),
                    Err(error) => results[key] = Some(Err(error)),
                }
            }
            if batch.is_empty() {
                break;
            }
            for (key, result) in self.step(&mut batch) {
                results[key] = Some(result);
            }
        }
        results
            .into_iter()
            .map(|r| r.expect("every request ends"))
            .collect()
    }
}
