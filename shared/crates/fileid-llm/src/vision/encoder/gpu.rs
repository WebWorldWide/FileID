// SPDX-License-Identifier: Apache-2.0
//! The host side of a vision tower running on a Vulkan device: the same token order, rotary
//! angles, position embeddings and attention windows as the CPU towers, handed to the GPU, and
//! the merged tokens put back in the order the language model expects.

use std::io::{Read, Seek};
use std::sync::Arc;

use super::super::config::{Projector, VisionConfig};
use super::super::image::Preprocessed;
use super::super::posembed::resample;
use super::rms::{rotary, window_layout};
use super::{ImageEmbeddings, check_image, gather_patches, rotary_tables, token_order};
use crate::error::Result;
use crate::gguf::Gguf;
use crate::kernel::Pool;
use crate::quant;
use crate::vulkan::{Context, DeviceInfo, TowerInput, VisionTower};

pub(super) struct GpuTower {
    config: VisionConfig,
    device: VisionTower,
    /// Qwen3-VL's learned position grid, resized per image on the host.
    positions: Vec<f32>,
    position_side: usize,
    pool: Pool,
}

impl GpuTower {
    pub(super) fn load<R: Read + Seek>(
        gguf: &Gguf,
        source: &mut R,
        config: VisionConfig,
        context: Arc<Context>,
        threads: usize,
    ) -> Result<Self> {
        let device = VisionTower::load_qwen(context, gguf, source, &config)?;
        let (positions, position_side) = if config.projector == Projector::Qwen3 {
            let side = config.image_size / config.patch_size;
            let dims = [config.hidden as u64, (side * side) as u64];
            let info = gguf
                .tensor("v.position_embd.weight")
                .filter(|t| t.dims == dims)
                .ok_or_else(|| crate::LlmError::Missing("v.position_embd.weight".into()))?;
            let mut values = vec![0f32; config.hidden * side * side];
            quant::dequantize_row(info.dtype, &gguf.read_tensor(source, info)?, &mut values)?;
            (values, side)
        } else {
            (Vec::new(), 0)
        };
        Ok(Self {
            config,
            device,
            positions,
            position_side,
            pool: Pool::new(threads),
        })
    }

    pub(super) fn config(&self) -> &VisionConfig {
        &self.config
    }

    pub(super) fn threads(&self) -> usize {
        self.pool.threads()
    }

    pub(super) fn device(&self) -> &DeviceInfo {
        self.device.info()
    }

    pub(super) fn encode(&self, image: &Preprocessed) -> Result<ImageEmbeddings> {
        let c = &self.config;
        check_image(c, image)?;
        let (grid_w, grid_h) = (image.width / c.patch_size, image.height / c.patch_size);
        let n = grid_w * grid_h;
        // Attention does not depend on token order, so Pixtral also runs in merge order: each
        // 2x2 unit's patches are then adjacent rows for the merger.
        let layout = window_layout(c, token_order(grid_w, grid_h), grid_w, grid_h)?;
        let order = &layout.order;
        let patches = gather_patches(&self.pool, image, order, c.patch_size);
        let rotary = if c.projector == Projector::Qwen3 {
            let (mut cos, sin) = rotary_tables(c, order);
            cos.extend(sin);
            cos
        } else {
            let pairs = c.head_dim / 2;
            let mut both = vec![0f32; 2 * n * pairs];
            for (t, (y, x)) in order.iter().enumerate() {
                let (cos, sin) = rotary(c, *y, *x);
                both[t * pairs..(t + 1) * pairs].copy_from_slice(&cos);
                both[(n + t) * pairs..(n + t + 1) * pairs].copy_from_slice(&sin);
            }
            both
        };
        let positions = (c.projector == Projector::Qwen3).then(|| {
            let table = resample(
                &self.positions,
                self.position_side,
                c.hidden,
                grid_w,
                grid_h,
            );
            let mut rows = vec![0f32; n * c.hidden];
            for (dst, (py, px)) in rows.chunks_exact_mut(c.hidden).zip(order) {
                dst.copy_from_slice(&table[(py * grid_w + px) * c.hidden..][..c.hidden]);
            }
            rows
        });
        let spans = (c.window_pattern > 0).then(|| {
            let mut spans = vec![0u32; 2 * n];
            for (start, end) in &layout.windows {
                for t in *start..*end {
                    spans[2 * t] = *start as u32;
                    spans[2 * t + 1] = *end as u32;
                }
            }
            spans
        });
        let out = self.device.encode(&TowerInput {
            tokens: n,
            patches,
            positions,
            rotary: Some(rotary),
            spans,
        })?;
        let (units_w, units_h) = (grid_w / 2, grid_h / 2);
        let w = c.projection_dim;
        let main = match (c.projector, &layout.sources) {
            (Projector::Qwen25, Some(sources)) => {
                let mut restored = vec![0f32; out.main.len()];
                for (position, unit) in sources.iter().enumerate() {
                    restored[unit * w..(unit + 1) * w]
                        .copy_from_slice(&out.main[position * w..(position + 1) * w]);
                }
                restored
            }
            (Projector::Pixtral, _) => {
                let mut rows = Vec::with_capacity((units_w * units_h + units_h) * w);
                for row in 0..units_h {
                    rows.extend_from_slice(&out.main[row * units_w * w..(row + 1) * units_w * w]);
                    if row + 1 < units_h {
                        rows.extend_from_slice(self.device.img_break());
                    }
                }
                rows
            }
            _ => out.main,
        };
        Ok(ImageEmbeddings {
            grid_w: units_w,
            grid_h: units_h,
            width: w,
            main,
            deepstack: out.deepstack,
        })
    }
}
