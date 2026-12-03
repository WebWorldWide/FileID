// SPDX-License-Identifier: Apache-2.0
//! One decode step for several independent sequences: every matrix multiplies a
//! `[sequences x hidden]` activation, so the quantised weights stream from memory once per step
//! for all of them. Each row's result is bit for bit what decoding its sequence alone gives.

use super::{
    Arch, AttentionShape, Gate, Model, RopeMode, Scratch, attend_sequences, attention_half,
    gate_quantize_rows, inputs, norm_quantize_rows, norm_rows, quantize_rows, rms_norm,
    rms_norm_heads, rows_per_chunk, text_position,
};
use crate::error::{LlmError, Result};
use crate::kernel::{Isa, Pool, QMatrix};
use crate::kv_cache::KvCache;
use crate::quant::activation::QuantizedActivation;

/// A sequence's keys and values and rotary position, held outside the model between steps.
pub struct Sequence {
    cache: KvCache,
    next_position: usize,
}

impl Sequence {
    /// Cache slots in use.
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.cache.capacity()
    }

    pub fn kv_bytes(&self) -> usize {
        self.cache.bytes()
    }
}

fn project_alone<const N: usize>(
    matrices: [&QMatrix; N],
    x: &[f32],
    width: usize,
    acts: &[QuantizedActivation],
    outs: [&mut Vec<f32>; N],
    (pool, isa): (&Pool, Isa),
) {
    let rows = inputs(x, width, acts);
    let mut slices: Vec<&mut [f32]> = Vec::with_capacity(N);
    for (m, out) in matrices.iter().zip(outs) {
        out.resize(rows.len() * m.rows, 0.0);
        slices.push(out.as_mut_slice());
    }
    QMatrix::matmul_group_alone(&matrices, &mut slices, &rows, pool, isa);
}

impl Model {
    /// Whether `detach_sequence` and `decode_batch` work: on the CPU, not on a Vulkan device.
    pub fn supports_batch(&self) -> bool {
        self.gpu.is_none()
    }

    /// Takes everything fed since the last `resize_context` (or `start_with_prefix`) out of the
    /// model as a sequence for `decode_batch`, leaving the model empty.
    pub fn detach_sequence(&mut self) -> Result<Sequence> {
        if self.gpu.is_some() {
            return Err(LlmError::Unsupported(
                "sequences cannot leave a Vulkan device".into(),
            ));
        }
        let empty = self.new_cache(1);
        Ok(Sequence {
            cache: std::mem::replace(&mut self.cache, empty),
            next_position: std::mem::take(&mut self.next_position),
        })
    }

    /// Feeds `tokens[i]` to `sequences[i]` and returns every row's logits, `vocab` values per row,
    /// each equal to what `forward(&[tokens[i]])` returns for that sequence alone.
    pub fn decode_batch(
        &mut self,
        sequences: &mut [&mut Sequence],
        tokens: &[u32],
    ) -> Result<Vec<f32>> {
        let t = tokens.len();
        if t == 0 || sequences.len() != t {
            return Err(LlmError::Shape(
                "a batch step needs one token per sequence".into(),
            ));
        }
        if self.gpu.is_some() {
            return Err(LlmError::Unsupported(
                "batched decoding on a Vulkan device".into(),
            ));
        }
        if let Some(full) = sequences.iter().find(|s| s.len() >= s.capacity()) {
            return Err(LlmError::ContextFull {
                capacity: full.capacity(),
            });
        }
        let mut x = self.embed_tokens(tokens)?;
        let starts: Vec<usize> = sequences.iter().map(|s| s.len()).collect();
        let positions: Vec<[u32; 4]> = sequences
            .iter()
            .map(|s| text_position(s.next_position))
            .collect();
        let c = &self.config;
        let h = c.hidden;
        let rotations: Vec<_> = positions
            .iter()
            .map(|p| match c.rope_mode {
                RopeMode::Neox | RopeMode::Adjacent if c.arch == Arch::Gemma3 => {
                    self.rope.angles_scaled(p[0] as usize, c.rope_scale)
                }
                RopeMode::Neox | RopeMode::Adjacent => self.rope.angles(p[0] as usize),
                RopeMode::Interleaved => self.rope.angles_interleaved(*p, c.rope_sections),
                RopeMode::Sectioned => self.rope.angles_sectioned(*p, c.rope_sections),
            })
            .collect();
        let local_rotations: Vec<_> = if c.has_local_rope() {
            positions
                .iter()
                .map(|p| self.rope_local.angles(p[0] as usize))
                .collect()
        } else {
            Vec::new()
        };
        let mut scratch = std::mem::take(&mut self.scratch);
        let Scratch {
            acts,
            normed,
            q,
            k,
            v,
            attn,
            projected,
            gate,
            up,
            hidden,
            down,
        } = &mut scratch;
        acts.resize_with(t, QuantizedActivation::default);
        normed.resize(t * h, 0.0);
        let (pool, isa, super_form) = (&self.pool, self.isa, self.super_form);
        let (q_width, kv_width) = (c.q_width(), c.kv_width());

        for (index, layer) in self.weights.layers.iter().enumerate() {
            let sliding = c.is_sliding(index);
            let rotations = if sliding {
                &local_rotations
            } else {
                &rotations
            };
            let shape = AttentionShape {
                n_heads: c.n_heads,
                n_kv_heads: c.n_kv_heads,
                head_dim: c.head_dim,
                window: if sliding { c.sliding_window } else { 0 },
                bidirectional: false,
            };
            norm_quantize_rows(
                pool,
                &x,
                &layer.attn_norm,
                c.rms_eps,
                normed,
                acts,
                super_form,
            );
            project_alone(
                [&layer.wq, &layer.wk, &layer.wv],
                normed,
                h,
                acts,
                [&mut *q, &mut *k, &mut *v],
                (pool, isa),
            );
            if c.qkv_bias {
                super::add_bias_rows(pool, q, &layer.bq);
                super::add_bias_rows(pool, k, &layer.bk);
                super::add_bias_rows(pool, v, &layer.bv);
            }
            let per = rows_per_chunk(pool, t);
            pool.for_each_chunk_pair_mut(
                q,
                per * q_width,
                k,
                per * kv_width,
                &|chunk, q_rows, k_rows| {
                    let rows = q_rows
                        .chunks_exact_mut(q_width)
                        .zip(k_rows.chunks_exact_mut(kv_width));
                    for (i, (q_row, k_row)) in rows.enumerate() {
                        let (cos, sin) = &rotations[chunk * per + i];
                        if c.qk_norm {
                            rms_norm_heads(q_row, &layer.q_norm, c.rms_eps);
                            rms_norm_heads(k_row, &layer.k_norm, c.rms_eps);
                        }
                        if c.rope_mode == RopeMode::Adjacent {
                            self.rope.apply_adjacent(q_row, cos, sin);
                            self.rope.apply_adjacent(k_row, cos, sin);
                        } else {
                            self.rope.apply(q_row, cos, sin);
                            self.rope.apply(k_row, cos, sin);
                        }
                    }
                },
            );
            for (i, sequence) in sequences.iter_mut().enumerate() {
                let rows = i * kv_width..(i + 1) * kv_width;
                sequence
                    .cache
                    .write(index, starts[i], &k[rows.clone()], &v[rows])?;
            }
            attn.resize(t * q_width, 0.0);
            let caches: Vec<&KvCache> = sequences.iter().map(|s| &s.cache).collect();
            if self.llama_attention && c.arch == Arch::Qwen3 {
                attention_half::attend_half_sequences(
                    pool,
                    &caches,
                    (index, shape),
                    q,
                    &starts,
                    attn,
                );
            } else {
                attend_sequences(pool, isa, &caches, (index, shape), q, &starts, attn);
            }
            quantize_rows(pool, acts, attn, q_width, super_form);
            project_alone(
                [&layer.wo],
                attn,
                q_width,
                acts,
                [&mut *projected],
                (pool, isa),
            );
            if let Some(weight) = &layer.post_attn_norm {
                norm_rows(projected, weight, c.rms_eps);
            }
            x.iter_mut().zip(&*projected).for_each(|(a, b)| *a += b);

            norm_quantize_rows(
                pool,
                &x,
                &layer.ffn_norm,
                c.rms_eps,
                normed,
                acts,
                super_form,
            );
            project_alone(
                [&layer.w_gate, &layer.w_up],
                normed,
                h,
                acts,
                [&mut *gate, &mut *up],
                (pool, isa),
            );
            hidden.resize(gate.len(), 0.0);
            gate_quantize_rows(
                pool,
                (gate, up),
                hidden,
                acts,
                (Gate::of(c.arch), super_form),
            );
            project_alone(
                [&layer.w_down],
                hidden,
                c.ffn,
                acts,
                [&mut *down],
                (pool, isa),
            );
            if let Some(weight) = &layer.post_ffn_norm {
                norm_rows(down, weight, c.rms_eps);
            }
            x.iter_mut().zip(&*down).for_each(|(a, b)| *a += b);
        }
        self.scratch = scratch;
        for (sequence, start) in sequences.iter_mut().zip(&starts) {
            sequence.cache.commit(start + 1);
            sequence.next_position += 1;
        }

        let mut final_norm = vec![0f32; t * h];
        let mut acts: Vec<QuantizedActivation> =
            (0..t).map(|_| QuantizedActivation::default()).collect();
        for ((row, out), act) in x
            .chunks_exact(h)
            .zip(final_norm.chunks_exact_mut(h))
            .zip(&mut acts)
        {
            rms_norm(row, &self.weights.output_norm, c.rms_eps, out);
            act.quantize_for(out, self.super_form);
        }
        let head = self.weights.output_head();
        let mut logits = vec![0f32; t * head.rows];
        QMatrix::matmul_group_alone(
            &[head],
            &mut [logits.as_mut_slice()],
            &inputs(&final_norm, h, &acts),
            &self.pool,
            self.isa,
        );
        if c.final_softcap != 0.0 {
            for v in &mut logits {
                *v = (*v * (1.0 / c.final_softcap)).tanh() * c.final_softcap;
            }
        }
        Ok(logits)
    }
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;
