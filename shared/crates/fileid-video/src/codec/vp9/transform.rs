//! Inverse transforms and reconstruction: DCT and ADST of 4 to 32 points, and the lossless Walsh-Hadamard.

use super::transform_gen::{iadst4, iadst8, iadst16, idct4, idct8, idct16, idct32};

type Transform = fn(&[i64], &mut [i64]);

/// A one-dimensional transform whose input is out of range is replaced by zeros. The high-bit-depth reference
/// refuses inputs of 2^25 and over; the 8-bit reference computes whatever it is given, and the bound here only
/// keeps the 64-bit arithmetic from overflowing.
const MAX_MAGNITUDE_HIGH: i64 = 1 << 25;
const MAX_MAGNITUDE_8: i64 = 1 << 40;

const ROUND_SHIFT: [u32; 4] = [4, 5, 6, 6];

pub const DCT_DCT: u8 = 0;
const ADST_VERTICAL: u8 = 1;
const ADST_HORIZONTAL: u8 = 2;

fn transform(size_log2: usize, adst: bool) -> Transform {
    match (size_log2, adst) {
        (0, false) => idct4,
        (0, true) => iadst4,
        (1, false) => idct8,
        (1, true) => iadst8,
        (2, false) => idct16,
        (2, true) => iadst16,
        _ => idct32,
    }
}

fn run(f: Transform, input: &[i64], output: &mut [i64], limit: i64) {
    if input.iter().any(|v| v.abs() >= limit) {
        output.fill(0);
    } else {
        f(input, output);
    }
}

fn add(pixel: &mut u16, delta: i64, max: i64) {
    *pixel = (i64::from(*pixel) + delta).clamp(0, max) as u16;
}

/// Adds the inverse transform of `coefficients` (row-major, `4 << size_log2` square) to the block at
/// `dst[0]`. `tx_type` is the VP9 transform type; 32x32 blocks are always DCT.
pub fn inverse_add(
    coefficients: &[i32],
    size_log2: usize,
    tx_type: u8,
    dst: &mut [u16],
    stride: usize,
    bit_depth: u32,
) {
    let n = 4 << size_log2;
    let max = (1i64 << bit_depth) - 1;
    let tx_type = if size_log2 == 3 { DCT_DCT } else { tx_type };
    let rows = transform(size_log2, tx_type & ADST_HORIZONTAL != 0);
    let columns = transform(size_log2, tx_type & ADST_VERTICAL != 0);
    let shift = ROUND_SHIFT[size_log2];
    let limit = if bit_depth > 8 {
        MAX_MAGNITUDE_HIGH
    } else {
        MAX_MAGNITUDE_8
    };

    let mut intermediate = [0i64; 32 * 32];
    let mut row_in = [0i64; 32];
    for (row, out) in coefficients
        .chunks_exact(n)
        .zip(intermediate.chunks_exact_mut(n))
    {
        if row.iter().all(|c| *c == 0) {
            continue;
        }
        for (dst, src) in row_in.iter_mut().zip(row) {
            *dst = i64::from(*src);
        }
        run(rows, &row_in[..n], out, limit);
        if bit_depth == 8 {
            for value in out.iter_mut() {
                *value = i64::from(*value as i16);
            }
        }
    }
    let mut column_in = [0i64; 32];
    let mut column_out = [0i64; 32];
    for x in 0..n {
        for y in 0..n {
            column_in[y] = intermediate[y * n + x];
        }
        run(columns, &column_in[..n], &mut column_out[..n], limit);
        for y in 0..n {
            let delta = (column_out[y] + (1 << (shift - 1))) >> shift;
            add(&mut dst[y * stride + x], delta, max);
        }
    }
}

/// The lossless 4x4 Walsh-Hadamard transform.
pub fn inverse_wht_add(coefficients: &[i32], dst: &mut [u16], stride: usize, bit_depth: u32) {
    let max = (1i64 << bit_depth) - 1;
    let mut intermediate = [0i64; 16];
    for (row, out) in coefficients[..16]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(intermediate.as_chunks_mut::<4>().0)
    {
        let mut a = i64::from(row[0]) >> 2;
        let mut c = i64::from(row[1]) >> 2;
        let mut d = i64::from(row[2]) >> 2;
        let mut b = i64::from(row[3]) >> 2;
        wht_butterfly(&mut a, &mut b, &mut c, &mut d);
        out.copy_from_slice(&[a, b, c, d]);
    }
    for x in 0..4 {
        let mut a = intermediate[x];
        let mut c = intermediate[4 + x];
        let mut d = intermediate[8 + x];
        let mut b = intermediate[12 + x];
        wht_butterfly(&mut a, &mut b, &mut c, &mut d);
        for (y, value) in [a, b, c, d].into_iter().enumerate() {
            add(&mut dst[y * stride + x], value, max);
        }
    }
}

fn wht_butterfly(a: &mut i64, b: &mut i64, c: &mut i64, d: &mut i64) {
    *a += *c;
    *d -= *b;
    let e = (*a - *d) >> 1;
    *b = e - *b;
    *c = e - *c;
    *a -= *b;
    *d += *c;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dc_only_block_adds_a_flat_offset() {
        let mut coefficients = [0i32; 16];
        coefficients[0] = 64;
        let mut block = [100u16; 16];
        inverse_add(&coefficients, 0, DCT_DCT, &mut block, 4, 8);
        assert!(block.iter().all(|p| *p == block[0]));
        assert!(block[0] > 100);
    }

    #[test]
    fn hostile_input_leaves_the_block_unchanged() {
        let mut coefficients = [0i32; 64];
        coefficients[0] = i32::MAX;
        let mut block = [7u16; 64];
        inverse_add(&coefficients, 1, DCT_DCT, &mut block, 8, 8);
        assert!(block.iter().all(|p| *p == 7));
    }

    #[test]
    fn the_walsh_hadamard_of_a_dc_value_spreads_it_over_the_block() {
        let mut coefficients = [0i32; 16];
        coefficients[0] = 16 << 2;
        let mut block = [50u16; 16];
        inverse_wht_add(&coefficients, &mut block, 4, 8);
        assert!(block.iter().all(|p| *p == 54), "{block:?}");
    }
}
