// SPDX-License-Identifier: Apache-2.0
//! The learned position table, resampled to the image's patch grid.
//!
//! Qwen3-VL interpolates the table bilinearly with the corners aligned (the reference processor
//! samples `linspace(0, side - 1, n)` on each axis), and llama.cpp's upscale kernel does the same.
//! The weights and the sum follow that kernel: positions are `i / scale` with the scale
//! `(n - 1) / (side - 1)` in single precision, and the four products are added in the order the
//! compiler contracts its expression into fused multiply-adds.

/// For output cell `i` of `out` cells over `src` source cells: the two source cells and the
/// fraction of the second.
fn axis(out: usize, src: usize) -> Vec<(usize, usize, f32)> {
    let scale = if out > 1 && src > 1 {
        (out - 1) as f32 / (src - 1) as f32
    } else {
        out as f32 / src as f32
    };
    (0..out)
        .map(|i| {
            let at = i as f32 / scale;
            let first = at.floor();
            let lo = (first.max(0.0) as usize).min(src - 1);
            let hi = ((first + 1.0).max(0.0) as usize).min(src - 1);
            let fraction = (at - lo as f32).clamp(0.0, 1.0);
            (lo, hi, fraction)
        })
        .collect()
}

/// Resamples a `side x side` grid of `width`-float vectors (row-major, `y * side + x`) to
/// `grid_h x grid_w`, returned row-major.
pub fn resample(
    table: &[f32],
    side: usize,
    width: usize,
    grid_w: usize,
    grid_h: usize,
) -> Vec<f32> {
    if grid_w == side && grid_h == side {
        return table.to_vec();
    }
    let (xs, ys) = (axis(grid_w, side), axis(grid_h, side));
    let mut out = vec![0f32; grid_h * grid_w * width];
    let cell = |y: usize, x: usize| &table[(y * side + x) * width..][..width];
    for (oy, &(y0, y1, dy)) in ys.iter().enumerate() {
        for (ox, &(x0, x1, dx)) in xs.iter().enumerate() {
            let (a, b, c, d) = (cell(y0, x0), cell(y0, x1), cell(y1, x0), cell(y1, x1));
            let dst = &mut out[(oy * grid_w + ox) * width..][..width];
            for (k, v) in dst.iter_mut().enumerate() {
                let first = (a[k] * (1.0 - dx)).mul_add(1.0 - dy, b[k] * dx * (1.0 - dy));
                let third = (c[k] * (1.0 - dx)).mul_add(dy, first);
                *v = (d[k] * dx).mul_add(dy, third);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_corners_are_copied_and_the_inside_is_a_fused_bilinear_blend() {
        let (side, width, grid_w, grid_h) = (6usize, 3usize, 5usize, 9usize);
        let mut rng = crate::rng::Rng::new(77);
        let table: Vec<f32> = (0..side * side * width)
            .map(|_| rng.next_normal())
            .collect();
        let got = resample(&table, side, width, grid_w, grid_h);
        let at = |y: usize, x: usize, c: usize| table[(y * side + x) * width + c];
        let out = |y: usize, x: usize, c: usize| got[(y * grid_w + x) * width + c];
        for c in 0..width {
            assert_eq!(out(0, 0, c), at(0, 0, c));
            assert_eq!(out(grid_h - 1, grid_w - 1, c), at(side - 1, side - 1, c));
            assert_eq!(out(0, grid_w - 1, c), at(0, side - 1, c));
        }
        let (sx, sy) = (4.0f32 / 5.0, 8.0f32 / 5.0);
        for oy in 0..grid_h {
            let y = oy as f32 / sy;
            let (y0, dy) = (y.floor() as usize, y - y.floor());
            let y1 = (y0 + 1).min(side - 1);
            for ox in 0..grid_w {
                let x = ox as f32 / sx;
                let (x0, dx) = (x.floor() as usize, x - x.floor());
                let x1 = (x0 + 1).min(side - 1);
                for c in 0..width {
                    let s = (at(y0, x0, c) * (1.0 - dx))
                        .mul_add(1.0 - dy, at(y0, x1, c) * dx * (1.0 - dy));
                    let s = (at(y1, x0, c) * (1.0 - dx)).mul_add(dy, s);
                    let want = (at(y1, x1, c) * dx).mul_add(dy, s);
                    assert_eq!(out(oy, ox, c), want, "{oy},{ox},{c}");
                }
            }
        }
    }

    #[test]
    fn the_native_grid_is_returned_unchanged() {
        let table: Vec<f32> = (0..2 * 2 * 3).map(|i| i as f32).collect();
        assert_eq!(resample(&table, 2, 3, 2, 2), table);
    }

    #[test]
    fn a_constant_table_stays_constant_when_enlarged_or_shrunk() {
        let table = vec![0.75f32; 6 * 6 * 2];
        for (w, h) in [(9, 4), (3, 3), (6, 12), (1, 1), (13, 2)] {
            let out = resample(&table, 6, 2, w, h);
            assert_eq!(out.len(), w * h * 2);
            assert!(out.iter().all(|v| (v - 0.75).abs() < 1e-6), "{w}x{h}");
        }
    }

    #[test]
    fn doubling_a_ramp_keeps_it_monotonic_and_inside_the_source_range() {
        let table: Vec<f32> = (0..4 * 4).map(|i| (i % 4) as f32).collect();
        let out = resample(&table, 4, 1, 8, 4);
        for row in out.chunks_exact(8) {
            assert!(row.windows(2).all(|w| w[0] <= w[1] + 1e-6));
            assert!(row[0] >= 0.0 && row[7] <= 3.0);
        }
    }
}
