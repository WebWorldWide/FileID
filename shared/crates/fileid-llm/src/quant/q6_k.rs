// SPDX-License-Identifier: Apache-2.0
//! Q6_K: super-blocks of 256 weights with sixteen int8 scales over runs of 16.
//!
//! Layout (210 bytes): 128 bytes of low nibbles, 64 bytes of the upper two bits, 16 int8 scales,
//! f16 `d`. Weight = `d * scale * (q - 32)`. The CPU kernels do not read this format; the GPU
//! backend and the embedding lookup do.

use super::f16::f16_to_f32;

pub const BLOCK_ELEMS: usize = 256;
pub const BLOCK_BYTES: usize = 210;

pub fn dequantize_row(bytes: &[u8], out: &mut [f32]) {
    for (block, out) in bytes
        .chunks_exact(BLOCK_BYTES)
        .zip(out.chunks_exact_mut(BLOCK_ELEMS))
    {
        let (ql, rest) = block.split_at(128);
        let (qh, rest) = rest.split_at(64);
        let (scales, d) = rest.split_at(16);
        let d = f16_to_f32(u16::from_le_bytes([d[0], d[1]]));
        for half in 0..2 {
            let ql = &ql[64 * half..];
            let qh = &qh[32 * half..];
            let sc = &scales[8 * half..];
            let out = &mut out[128 * half..];
            for l in 0..32 {
                let q = [
                    (ql[l] & 0xf) | ((qh[l] & 3) << 4),
                    (ql[l + 32] & 0xf) | (((qh[l] >> 2) & 3) << 4),
                    (ql[l] >> 4) | (((qh[l] >> 4) & 3) << 4),
                    (ql[l + 32] >> 4) | (((qh[l] >> 6) & 3) << 4),
                ];
                for (part, q) in q.iter().enumerate() {
                    let scale = f32::from(sc[l / 16 + 2 * part] as i8);
                    out[l + 32 * part] = d * scale * (f32::from(*q) - 32.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_block_decodes_by_the_published_layout() {
        let mut block = vec![0u8; BLOCK_BYTES];
        block[0] = 0x1f;
        block[32] = 0x03;
        block[128] = 0b1110_0100;
        block[192] = 2;
        block[194] = 3;
        block[196] = 0xfe;
        block[198] = 5;
        block[208..210].copy_from_slice(&0x3c00u16.to_le_bytes());
        let mut out = vec![0f32; BLOCK_ELEMS];
        dequantize_row(&block, &mut out);
        assert_eq!(out[0], 2.0 * f32::from(0x0f - 32i8));
        assert_eq!(out[32], 3.0 * f32::from(0x03 - 32i8) + 0.0);
        assert_eq!(out[64], -2.0 * f32::from(0x01 + (3 << 4) - 32i8));
        assert_eq!(out[96], 5.0 * f32::from(((0b11) << 4) - 32i8));
    }
}
