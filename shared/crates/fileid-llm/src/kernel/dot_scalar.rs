// SPDX-License-Identifier: Apache-2.0
//! Portable reference dot products. The NEON and x86 kernels must match these bit for bit.

use crate::quant::f16::f16_to_f32;

pub fn dot_f16(row: &[u8], x: &[f32]) -> f32 {
    let mut lanes = [0f32; 8];
    for (w, xs) in row.chunks_exact(16).zip(x.chunks_exact(8)) {
        for i in 0..8 {
            lanes[i] += f16_to_f32(u16::from_le_bytes([w[2 * i], w[2 * i + 1]])) * xs[i];
        }
    }
    let done = x.len() / 8 * 8;
    for (w, xs) in row[done * 2..].chunks_exact(2).zip(&x[done..]) {
        lanes[0] += f16_to_f32(u16::from_le_bytes([w[0], w[1]])) * xs;
    }
    lanes.iter().sum()
}

pub fn dot_f32_row(row: &[u8], x: &[f32]) -> f32 {
    let mut lanes = [0f32; 8];
    for (w, xs) in row.chunks_exact(32).zip(x.chunks_exact(8)) {
        for i in 0..8 {
            lanes[i] +=
                f32::from_le_bytes([w[4 * i], w[4 * i + 1], w[4 * i + 2], w[4 * i + 3]]) * xs[i];
        }
    }
    let done = x.len() / 8 * 8;
    for (w, xs) in row[done * 4..].chunks_exact(4).zip(&x[done..]) {
        lanes[0] += f32::from_le_bytes([w[0], w[1], w[2], w[3]]) * xs;
    }
    lanes.iter().sum()
}

pub fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            lanes[i] += x[i] * y[i];
        }
    }
    lanes.iter().sum::<f32>()
        + a.chunks_exact(8)
            .remainder()
            .iter()
            .zip(b.chunks_exact(8).remainder())
            .map(|(x, y)| x * y)
            .sum::<f32>()
}

/// Dot product of an f32 vector with a vector of f16 bit patterns (the KV cache format).
pub fn dot_f32_f16(a: &[f32], b: &[u16]) -> f32 {
    let mut lanes = [0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            lanes[i] += x[i] * f16_to_f32(y[i]);
        }
    }
    let tail = a
        .chunks_exact(8)
        .remainder()
        .iter()
        .zip(b.chunks_exact(8).remainder());
    lanes.iter().sum::<f32>() + tail.map(|(x, y)| x * f16_to_f32(*y)).sum::<f32>()
}

/// `dst[i] += weight * f16(values[i])`.
pub fn axpy_f16(weight: f32, values: &[u16], dst: &mut [f32]) {
    for (d, v) in dst.iter_mut().zip(values) {
        *d += weight * f16_to_f32(*v);
    }
}
