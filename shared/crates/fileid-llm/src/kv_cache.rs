// SPDX-License-Identifier: Apache-2.0
//! Key/value cache stored as f16, laid out `[layer][kv_head][position][head_dim]` so the
//! attention scan over positions reads contiguous memory.

use crate::error::{LlmError, Result};
use crate::quant::f16::f32_to_f16;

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
