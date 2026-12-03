// SPDX-License-Identifier: Apache-2.0
//! MLX affine quantisation: 4-bit values packed eight per little-endian u32, with a bf16
//! scale and bias per group of `group_size` weights (`w = scale * q + bias`).

use super::safetensors::{DType, Safetensors};
use crate::error::{LlmError, Result};

pub struct MlxQuantized {
    pub rows: usize,
    pub cols: usize,
    packed: Vec<u8>,
    scales: Vec<f32>,
    biases: Vec<f32>,
    group_size: usize,
}

impl MlxQuantized {
    pub fn load(st: &mut Safetensors, prefix: &str, group_size: usize) -> Result<Self> {
        let (entry, packed) = st.read(&format!("{prefix}.weight"))?;
        if entry.dtype != DType::U32 || entry.shape.len() != 2 {
            return Err(LlmError::format(format!(
                "{prefix}.weight is not a packed 2-D matrix"
            )));
        }
        let (rows, cols) = (entry.shape[0], entry.shape[1].saturating_mul(8));
        let (scale_shape, scales) = st.read_f32(&format!("{prefix}.scales"))?;
        let (_, biases) = st.read_f32(&format!("{prefix}.biases"))?;
        let packed_len = rows.checked_mul(cols).map(|n| n / 2);
        if packed_len != Some(packed.len())
            || scale_shape != [rows, cols / group_size]
            || biases.len() != scales.len()
        {
            return Err(LlmError::Shape(format!(
                "{prefix} scales {scale_shape:?} do not match {rows}x{cols}"
            )));
        }
        Ok(Self {
            rows,
            cols,
            packed,
            scales,
            biases,
            group_size,
        })
    }

    pub fn dequantize_row(&self, row: usize, out: &mut [f32]) {
        let words = &self.packed[row * self.cols / 2..(row + 1) * self.cols / 2];
        let groups = self.cols / self.group_size;
        let (scales, biases) = (
            &self.scales[row * groups..(row + 1) * groups],
            &self.biases[row * groups..(row + 1) * groups],
        );
        for (w, word) in words.chunks_exact(4).enumerate() {
            let bits = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
            for j in 0..8 {
                let col = w * 8 + j;
                let q = ((bits >> (4 * j)) & 0xf) as f32;
                out[col] = scales[col / self.group_size] * q + biases[col / self.group_size];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::testing::write_file;
    use std::path::Path;

    fn checkpoint(dir: &Path, name: &str, packed_bytes: usize) -> Safetensors {
        let path = dir.join(name);
        write_file(
            &path,
            &[
                ("p.weight", "U32", vec![2, 8], vec![0u8; packed_bytes]),
                ("p.scales", "BF16", vec![2, 1], vec![0u8; 4]),
                ("p.biases", "BF16", vec![2, 1], vec![0u8; 4]),
            ],
        );
        Safetensors::open(&path).unwrap()
    }

    #[test]
    fn packed_weights_must_fill_the_declared_shape() {
        let dir = std::env::temp_dir().join(format!("fileid-llm-mlx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut short = checkpoint(&dir, "short.safetensors", 32);
        assert!(MlxQuantized::load(&mut short, "p", 64).is_err());
        let mut exact = checkpoint(&dir, "exact.safetensors", 64);
        assert!(MlxQuantized::load(&mut exact, "p", 64).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
