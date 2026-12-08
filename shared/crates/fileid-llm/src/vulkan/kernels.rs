// SPDX-License-Identifier: Apache-2.0
//! The compute pipelines, built from the SPIR-V checked in under `shaders/spv`.

use std::sync::Arc;

use super::device::{Context, Pipeline};
use super::matrix::Format;
use crate::error::Result;

macro_rules! spirv {
    ($name:literal) => {
        include_bytes!(concat!("shaders/spv/", $name, ".spv"))
    };
}

/// Weight rows and tokens one matrix-product workgroup covers: a single token reads each weight
/// row once; a batch shares each weight read across eight tokens.
const DECODE_TILE: [u32; 2] = [4, 1];
const PREFILL_TILE: [u32; 2] = [2, 8];

pub struct Product {
    decode: Pipeline,
    prefill: Pipeline,
}

impl Product {
    fn new(ctx: &Arc<Context>, spirv: &[u8]) -> Result<Self> {
        Ok(Self {
            decode: Pipeline::new(ctx, spirv, &DECODE_TILE)?,
            prefill: Pipeline::new(ctx, spirv, &PREFILL_TILE)?,
        })
    }

    /// The pipeline for `tokens` inputs and the (rows, tokens) its workgroup covers.
    pub fn select(&self, tokens: usize) -> (&Pipeline, [u32; 2]) {
        if tokens == 1 {
            (&self.decode, DECODE_TILE)
        } else {
            (&self.prefill, PREFILL_TILE)
        }
    }
}

pub struct Kernels {
    q8_0: Product,
    q4_k: Product,
    q6_k: Product,
    pub quant_a: Pipeline,
    pub quant_b: Pipeline,
    pub rmsnorm: Pipeline,
    pub qk_norm_rope: Pipeline,
    pub attention: Pipeline,
    pub swiglu: Pipeline,
    pub add: Pipeline,
}

impl Kernels {
    pub fn new(ctx: &Arc<Context>) -> Result<Self> {
        Ok(Self {
            q8_0: Product::new(ctx, spirv!("mm_q8_0"))?,
            q4_k: Product::new(ctx, spirv!("mm_q4_k"))?,
            q6_k: Product::new(ctx, spirv!("mm_q6_k"))?,
            quant_a: Pipeline::new(ctx, spirv!("quant_a"), &[])?,
            quant_b: Pipeline::new(ctx, spirv!("quant_b"), &[])?,
            rmsnorm: Pipeline::new(ctx, spirv!("rmsnorm"), &[])?,
            qk_norm_rope: Pipeline::new(ctx, spirv!("qk_norm_rope"), &[])?,
            attention: Pipeline::new(ctx, spirv!("attention"), &[])?,
            swiglu: Pipeline::new(ctx, spirv!("swiglu"), &[])?,
            add: Pipeline::new(ctx, spirv!("add"), &[])?,
        })
    }

    pub fn product(&self, format: Format) -> &Product {
        match format {
            Format::Q8_0 => &self.q8_0,
            Format::Q4K => &self.q4_k,
            Format::Q6K => &self.q6_k,
        }
    }
}

/// The vision tower's pipelines: tiled products over many tokens, norms, rotary positions,
/// bidirectional attention, activations and pooling.
pub struct VisionKernels {
    pub gemm_f32: Pipeline,
    pub gemm_f16: Pipeline,
    pub gemm_q8_0: Pipeline,
    pub layernorm: Pipeline,
    pub rmsnorm: Pipeline,
    pub rope: Pipeline,
    pub attention: Pipeline,
    pub act: Pipeline,
    pub pool: Pipeline,
}

impl VisionKernels {
    pub fn new(ctx: &Arc<Context>) -> Result<Self> {
        Ok(Self {
            gemm_f32: Pipeline::new(ctx, spirv!("gemm_f32"), &[])?,
            gemm_f16: Pipeline::new(ctx, spirv!("gemm_f16"), &[])?,
            gemm_q8_0: Pipeline::new(ctx, spirv!("gemm_q8_0"), &[])?,
            layernorm: Pipeline::new(ctx, spirv!("layernorm"), &[])?,
            rmsnorm: Pipeline::new(ctx, spirv!("rmsnorm"), &[])?,
            rope: Pipeline::new(ctx, spirv!("rope2d"), &[])?,
            attention: Pipeline::new(ctx, spirv!("attention_full"), &[])?,
            act: Pipeline::new(ctx, spirv!("act"), &[])?,
            pool: Pipeline::new(ctx, spirv!("pool2d"), &[])?,
        })
    }
}
