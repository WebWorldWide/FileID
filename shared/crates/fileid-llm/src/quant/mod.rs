// SPDX-License-Identifier: Apache-2.0
//! Block quantisation formats and the activation quantiser used by the integer dot kernels.

pub mod activation;
pub mod bf16;
pub mod f16;
pub mod legacy;
pub mod q4_k;
pub mod q5_k;
pub mod q6_k;
pub mod q8_0;

use crate::error::{LlmError, Result};
use crate::gguf::GgmlType;

/// Decodes one row of `dtype` into f32.
pub fn dequantize_row(dtype: GgmlType, bytes: &[u8], out: &mut [f32]) -> Result<()> {
    match dtype {
        GgmlType::F32 => {
            for (o, c) in out.iter_mut().zip(bytes.chunks_exact(4)) {
                *o = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            }
        }
        GgmlType::F16 => {
            for (o, c) in out.iter_mut().zip(bytes.chunks_exact(2)) {
                *o = f16::f16_to_f32(u16::from_le_bytes([c[0], c[1]]));
            }
        }
        GgmlType::BF16 => bf16::dequantize_row(bytes, out),
        GgmlType::Q4_0 | GgmlType::Q4_1 | GgmlType::Q5_0 | GgmlType::Q5_1 => {
            let kind = legacy::Kind::of(dtype).expect("a legacy type");
            legacy::dequantize_row(kind, bytes, out);
        }
        GgmlType::Q8_0 => q8_0::dequantize_row(bytes, out),
        GgmlType::Q4K => q4_k::dequantize_row(bytes, out),
        GgmlType::Q5K => q5_k::dequantize_row(bytes, out),
        GgmlType::Q6K => q6_k::dequantize_row(bytes, out),
        GgmlType::Other(id) => return Err(LlmError::Unsupported(format!("tensor type {id}"))),
    }
    Ok(())
}

pub fn quantize_row(dtype: GgmlType, x: &[f32], out: &mut Vec<u8>) -> Result<()> {
    match dtype {
        GgmlType::F32 => out.extend(x.iter().flat_map(|v| v.to_le_bytes())),
        GgmlType::F16 => out.extend(x.iter().flat_map(|v| f16::f32_to_f16(*v).to_le_bytes())),
        GgmlType::BF16 => bf16::quantize_row(x, out),
        GgmlType::Q4_0 | GgmlType::Q4_1 | GgmlType::Q5_0 | GgmlType::Q5_1 => {
            let kind = legacy::Kind::of(dtype).expect("a legacy type");
            legacy::quantize_row(kind, x, out);
        }
        GgmlType::Q8_0 => q8_0::quantize_row(x, out),
        GgmlType::Q4K => q4_k::quantize_row(x, out),
        GgmlType::Q5K => q5_k::quantize_row(x, out),
        GgmlType::Q6K => q6_k::quantize_row(x, out),
        GgmlType::Other(id) => return Err(LlmError::Unsupported(format!("tensor type {id}"))),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_round_trips_every_supported_type() {
        let x: Vec<f32> = (0..256).map(|i| (i as f32 - 128.0) / 100.0).collect();
        for (dtype, tolerance) in [
            (GgmlType::F32, 0.0),
            (GgmlType::F16, 0.002),
            (GgmlType::Q8_0, 0.01),
            (GgmlType::Q4K, 0.12),
            (GgmlType::BF16, 0.01),
            (GgmlType::Q4_0, 0.15),
            (GgmlType::Q4_1, 0.1),
            (GgmlType::Q5_0, 0.08),
            (GgmlType::Q5_1, 0.05),
            (GgmlType::Q5K, 0.06),
            (GgmlType::Q6K, 0.03),
        ] {
            let mut bytes = Vec::new();
            quantize_row(dtype, &x, &mut bytes).unwrap();
            assert_eq!(bytes.len(), dtype.row_bytes(256).unwrap());
            let mut back = vec![0f32; 256];
            dequantize_row(dtype, &bytes, &mut back).unwrap();
            let worst = x
                .iter()
                .zip(&back)
                .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(worst <= tolerance, "{dtype:?}: {worst}");
        }
        assert!(dequantize_row(GgmlType::Other(99), &[], &mut []).is_err());
    }
}
