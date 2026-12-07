// SPDX-License-Identifier: Apache-2.0
//! Key/value cache stored as f16, laid out `[layer][kv_head][position][head_dim]` so the
//! attention scan over positions reads contiguous memory.

use crate::error::{LlmError, Result};
use crate::kernel::Pool;
use crate::quant::f16::f32_to_f16;

struct SendPtr(*mut u16);

// SAFETY: the pointer is only used to write disjoint per-head ranges while the cache is borrowed.
unsafe impl Sync for SendPtr {}

impl SendPtr {
    fn get(&self) -> *mut u16 {
        self.0
    }
}

pub struct KvCache {
    n_kv_heads: usize,
    head_dim: usize,
    max_ctx: usize,
    len: usize,
    keys: Vec<u16>,
    values: Vec<u16>,
}

impl KvCache {
    pub fn new(n_layers: usize, n_kv_heads: usize, head_dim: usize, max_ctx: usize) -> Self {
        let size = [n_kv_heads, max_ctx, head_dim]
            .into_iter()
            .try_fold(n_layers, usize::checked_mul)
            .expect("the key/value cache size overflows");
        Self {
            n_kv_heads,
            head_dim,
            max_ctx,
            len: 0,
            keys: vec![0; size],
            values: vec![0; size],
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn capacity(&self) -> usize {
        self.max_ctx
    }

    pub fn reset(&mut self) {
        self.len = 0;
    }

    pub fn bytes(&self) -> usize {
        (self.keys.len() + self.values.len()) * 2
    }

    fn base(&self, layer: usize, head: usize, pos: usize) -> usize {
        ((layer * self.n_kv_heads + head) * self.max_ctx + pos) * self.head_dim
    }

    /// Stores one token's keys and values (`n_kv_heads * head_dim` floats each) for `layer`.
    pub fn write(&mut self, layer: usize, pos: usize, k: &[f32], v: &[f32]) -> Result<()> {
        if pos >= self.max_ctx {
            return Err(LlmError::ContextFull {
                capacity: self.max_ctx,
            });
        }
        for head in 0..self.n_kv_heads {
            let at = self.base(layer, head, pos);
            let src = head * self.head_dim..(head + 1) * self.head_dim;
            for (dst, x) in self.keys[at..at + self.head_dim]
                .iter_mut()
                .zip(&k[src.clone()])
            {
                *dst = f32_to_f16(*x);
            }
            for (dst, x) in self.values[at..at + self.head_dim]
                .iter_mut()
                .zip(&v[src.clone()])
            {
                *dst = f32_to_f16(*x);
            }
        }
        Ok(())
    }

    /// Stores `tokens` consecutive rows (`k` and `v` hold `n_kv_heads * head_dim` floats per row)
    /// from position `first_pos` on, one pool chunk per head.
    pub fn write_rows(
        &mut self,
        pool: &Pool,
        layer: usize,
        first_pos: usize,
        k: &[f32],
        v: &[f32],
    ) -> Result<()> {
        let width = self.n_kv_heads * self.head_dim;
        let tokens = k.len() / width;
        assert!(
            k.len() == tokens * width && v.len() == k.len(),
            "key and value rows disagree"
        );
        if first_pos + tokens > self.max_ctx {
            return Err(LlmError::ContextFull {
                capacity: self.max_ctx,
            });
        }
        let dim = self.head_dim;
        assert!(
            (layer + 1) * self.n_kv_heads * self.max_ctx * dim <= self.keys.len(),
            "layer {layer} is outside the cache"
        );
        let keys = SendPtr(self.keys.as_mut_ptr());
        let values = SendPtr(self.values.as_mut_ptr());
        let (n_kv_heads, max_ctx) = (self.n_kv_heads, self.max_ctx);
        pool.run(n_kv_heads, &|head| {
            let at = ((layer * n_kv_heads + head) * max_ctx + first_pos) * dim;
            for t in 0..tokens {
                let src = t * width + head * dim;
                // SAFETY: head `head` owns positions `first_pos..first_pos + tokens` of its own
                // `[layer][head]` plane, which lies inside the buffers (checked against
                // `max_ctx` above) and no other chunk writes.
                let (key, value) = unsafe {
                    (
                        std::slice::from_raw_parts_mut(keys.get().add(at + t * dim), dim),
                        std::slice::from_raw_parts_mut(values.get().add(at + t * dim), dim),
                    )
                };
                for ((dk, dv), (x, y)) in key
                    .iter_mut()
                    .zip(value)
                    .zip(k[src..src + dim].iter().zip(&v[src..src + dim]))
                {
                    *dk = f32_to_f16(*x);
                    *dv = f32_to_f16(*y);
                }
            }
        });
        Ok(())
    }

    /// Copies positions `0..len` of every layer and head from `other`, which must have the same
    /// layer, head and head-size counts.
    pub fn copy_prefix_from(&mut self, other: &KvCache, len: usize) -> Result<()> {
        if len > self.max_ctx || len > other.max_ctx {
            return Err(LlmError::ContextFull {
                capacity: self.max_ctx.min(other.max_ctx),
            });
        }
        let planes = self.keys.len() / (self.max_ctx * self.head_dim);
        assert!(
            self.n_kv_heads == other.n_kv_heads
                && self.head_dim == other.head_dim
                && planes == other.keys.len() / (other.max_ctx * other.head_dim),
            "caches of different shapes"
        );
        let n = len * self.head_dim;
        for plane in 0..planes {
            let to = plane * self.max_ctx * self.head_dim;
            let from = plane * other.max_ctx * other.head_dim;
            self.keys[to..to + n].copy_from_slice(&other.keys[from..from + n]);
            self.values[to..to + n].copy_from_slice(&other.values[from..from + n]);
        }
        Ok(())
    }

    pub fn commit(&mut self, new_len: usize) {
        self.len = new_len;
    }

    pub fn key(&self, layer: usize, head: usize, pos: usize) -> &[u16] {
        let at = self.base(layer, head, pos);
        &self.keys[at..at + self.head_dim]
    }

    pub fn value(&self, layer: usize, head: usize, pos: usize) -> &[u16] {
        let at = self.base(layer, head, pos);
        &self.values[at..at + self.head_dim]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::f16::f16_to_f32;

    #[test]
    fn written_rows_read_back_in_their_own_slots() {
        let mut cache = KvCache::new(2, 2, 4, 8);
        let k: Vec<f32> = (0..8).map(|i| i as f32).collect();
        let v: Vec<f32> = (0..8).map(|i| -(i as f32)).collect();
        cache.write(1, 3, &k, &v).unwrap();
        let read = |row: &[u16]| row.iter().map(|h| f16_to_f32(*h)).collect::<Vec<_>>();
        assert_eq!(read(cache.key(1, 0, 3)), [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(read(cache.key(1, 1, 3)), [4.0, 5.0, 6.0, 7.0]);
        assert_eq!(read(cache.value(1, 1, 3)), [-4.0, -5.0, -6.0, -7.0]);
        assert_eq!(read(cache.key(0, 0, 3)), [0.0; 4]);
        assert_eq!(read(cache.key(1, 0, 2)), [0.0; 4]);
    }

    #[test]
    fn writing_rows_in_parallel_matches_writing_them_one_by_one() {
        let (heads, dim, tokens) = (3, 8, 7);
        let k: Vec<f32> = (0..tokens * heads * dim)
            .map(|i| (i as f32 * 0.37).sin())
            .collect();
        let v: Vec<f32> = (0..tokens * heads * dim)
            .map(|i| (i as f32 * 0.11).cos())
            .collect();
        let mut one = KvCache::new(2, heads, dim, 16);
        let mut many = KvCache::new(2, heads, dim, 16);
        let width = heads * dim;
        for t in 0..tokens {
            one.write(1, 4 + t, &k[t * width..][..width], &v[t * width..][..width])
                .unwrap();
        }
        many.write_rows(&Pool::new(3), 1, 4, &k, &v).unwrap();
        assert_eq!(one.keys, many.keys);
        assert_eq!(one.values, many.values);
        assert!(matches!(
            many.write_rows(&Pool::new(1), 0, 10, &k, &v),
            Err(LlmError::ContextFull { capacity: 16 })
        ));
    }

    #[test]
    fn writing_past_capacity_is_an_error_and_reset_empties() {
        let mut cache = KvCache::new(1, 1, 2, 2);
        assert!(cache.is_empty());
        cache.write(0, 1, &[1.0, 2.0], &[1.0, 2.0]).unwrap();
        cache.commit(2);
        assert_eq!(cache.len(), 2);
        assert!(matches!(
            cache.write(0, 2, &[0.0; 2], &[0.0; 2]),
            Err(LlmError::ContextFull { capacity: 2 })
        ));
        cache.reset();
        assert!(cache.is_empty());
        assert_eq!(cache.capacity(), 2);
        assert_eq!(cache.bytes(), 16);
    }
}
