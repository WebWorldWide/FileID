//! 8x8 inverse DCT (separable, floating point).

use std::sync::OnceLock;

fn basis() -> &'static [[f32; 8]; 8] {
    static BASIS: OnceLock<[[f32; 8]; 8]> = OnceLock::new();
    BASIS.get_or_init(|| {
        let mut m = [[0.0f32; 8]; 8];
        for (x, row) in m.iter_mut().enumerate() {
            for (u, cell) in row.iter_mut().enumerate() {
                let scale = if u == 0 { (1.0f64 / 8.0).sqrt() } else { 0.5 };
                *cell = (scale
                    * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0).cos())
                    as f32;
            }
        }
        m
    })
}

pub fn idct_add_128(coefficients: &[i32; 64], out: &mut [u8], stride: usize) {
    if coefficients[1..].iter().all(|c| *c == 0) {
        let value = (coefficients[0] as f32 / 8.0 + 128.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        for row in out.chunks_mut(stride).take(8) {
            row[..8].fill(value);
        }
        return;
    }
    let m = basis();
    let mut tmp = [[0.0f32; 8]; 8];
    for v in 0..8 {
        for x in 0..8 {
            tmp[v][x] = (0..8)
                .map(|u| m[x][u] * coefficients[v * 8 + u] as f32)
                .sum();
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            let value: f32 = (0..8).map(|v| m[y][v] * tmp[v][x]).sum();
            out[y * stride + x] = (value + 128.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dc_only_block_is_flat() {
        let mut c = [0i32; 64];
        c[0] = 80;
        let mut out = [0u8; 64];
        idct_add_128(&c, &mut out, 8);
        assert!(out.iter().all(|v| *v == 138));
    }

    #[test]
    fn dc_shortcut_agrees_with_the_full_transform() {
        let mut c = [0i32; 64];
        c[0] = -333;
        let mut flat = [0u8; 64];
        idct_add_128(&c, &mut flat, 8);
        c[63] = 1;
        let mut full = [0u8; 64];
        idct_add_128(&c, &mut full, 8);
        for (a, b) in flat.iter().zip(&full) {
            assert!(a.abs_diff(*b) <= 1);
        }
    }
}
