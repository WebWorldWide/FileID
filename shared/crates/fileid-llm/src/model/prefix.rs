// SPDX-License-Identifier: Apache-2.0
//! Reuse of the keys and values of a prompt's opening run (the chat template head and the
//! instruction text before the image) by the next request that opens the same way.
//!
//! Only an exact match of the whole run is reused. Splitting a run in two changes the arithmetic
//! of the later part (llama.cpp-style attention picks its kernel by batch size, and Q6_K tiles
//! round differently for trailing tokens), so a partial match would not give the tokens the
//! uncached path gives.

use super::{Model, text_position};
use crate::error::Result;
use crate::kv_cache::KvCache;

pub(super) struct PrefixCache {
    enabled: bool,
    stored: Option<Stored>,
}

impl Default for PrefixCache {
    fn default() -> Self {
        Self {
            enabled: true,
            stored: None,
        }
    }
}

/// On the CPU the keys and values are a copy; on a Vulkan device they are the first positions of
/// the device cache, valid until something writes there again.
struct Stored {
    ids: Vec<u32>,
    next_position: usize,
    cache: Option<KvCache>,
}

impl PrefixCache {
    pub(super) fn clear(&mut self) {
        self.stored = None;
    }

    /// The model's cache starts over at position 0; a device copy is overwritten from there.
    pub(super) fn cache_restarted(&mut self, on_device: bool) {
        if on_device {
            self.stored = None;
        }
    }
}

impl Model {
    /// Turns reuse of the opening run on or off (on by default); off forgets what is stored.
    pub fn set_prefix_cache(&mut self, on: bool) {
        self.prefix.enabled = on;
        self.prefix.clear();
    }

    pub fn prefix_cache_enabled(&self) -> bool {
        self.prefix.enabled
    }

    /// Starts a new sequence with room for `capacity` positions and feeds `head` as its first run
    /// of text tokens, as `resize_context` followed by `forward_embeddings` of `head` at text
    /// positions `0..head.len()` would. When `head` equals the opening run of the last sequence
    /// started this way, its keys and values are reused instead of computed. Returns how many
    /// tokens were reused.
    pub fn start_with_prefix(&mut self, head: &[u32], capacity: usize) -> Result<usize> {
        let usable = self.prefix.enabled
            && !head.is_empty()
            && self.row_trace.is_none()
            && self.layer_trace.is_none();
        if usable && self.reuse_prefix(head, capacity)? {
            return Ok(head.len());
        }
        self.resize_context(capacity);
        if head.is_empty() {
            return Ok(0);
        }
        let rows = self.embed_tokens(head)?;
        let positions: Vec<[u32; 4]> = (0..head.len()).map(text_position).collect();
        self.forward_embeddings(&rows, &positions, &[], head.len(), false)?;
        if usable {
            let cache = if self.gpu.is_some() {
                None
            } else {
                let c = &self.config;
                let mut copy = KvCache::new(c.n_layers, c.n_kv_heads, c.head_dim, head.len());
                copy.copy_prefix_from(&self.cache, head.len())?;
                Some(copy)
            };
            self.prefix.stored = Some(Stored {
                ids: head.to_vec(),
                next_position: self.next_position,
                cache,
            });
        }
        Ok(0)
    }

    fn reuse_prefix(&mut self, head: &[u32], capacity: usize) -> Result<bool> {
        let capacity = capacity.min(self.config.max_ctx).max(1);
        let Some(stored) = self.prefix.stored.as_ref() else {
            return Ok(false);
        };
        if stored.ids != head || capacity <= head.len() {
            return Ok(false);
        }
        match (&self.gpu, &stored.cache) {
            (Some(gpu), _) if capacity > gpu.model.capacity() => return Ok(false),
            (Some(_), _) => {
                if self.cache.capacity() < capacity {
                    self.cache = self.new_cache(capacity);
                }
            }
            (None, Some(copy)) => {
                let mut cache = self.new_cache(capacity);
                cache.copy_prefix_from(copy, head.len())?;
                self.cache = cache;
            }
            (None, None) => return Ok(false),
        }
        self.cache.commit(head.len());
        self.next_position = stored.next_position;
        Ok(true)
    }
}
