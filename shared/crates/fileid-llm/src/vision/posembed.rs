// SPDX-License-Identifier: Apache-2.0
//! The learned position table, resampled to the image's patch grid.

/// For output cell `i` of `out` cells over `src` source cells: the first source cell that
/// contributes and the weight of each of the following ones, using a triangle filter that
/// widens when shrinking (antialiasing).
fn axis_weights(out: usize, src: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = out as f32 / src as f32;
    let support = (1.0 / scale).max(1.0);
    let inv_support = 1.0 / support;
    (0..out)
        .map(|i| {
            let center = (i as f32 + 0.5) / scale;
            let lo = ((center - support + 0.5) as i64).max(0) as usize;
            let hi = (((center + support + 0.5) as i64).max(0) as usize).min(src);
            let weights = (lo..hi)
                .map(|s| (1.0 - ((s as f32 - center + 0.5) * inv_support).abs()).max(0.0))
                .collect();
            (lo, weights)
        })
        .collect()
}

/// Resamples a `side x side` grid of `width`-float vectors (row-major, `y * side + x`) to
/// `grid_h x grid_w`, returned row-major. Each output value is one weighted sum over the source
/// cells that contribute, taken row by row with fused multiply-adds and divided by the total
/// weight, the order llama.cpp's bilinear antialiased resize uses.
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
    let wx = axis_weights(grid_w, side);
    let wy = axis_weights(grid_h, side);
    let mut out = vec![0f32; grid_h * grid_w * width];
    for (oy, (y0, ys)) in wy.iter().enumerate() {
        for (ox, (x0, xs)) in wx.iter().enumerate() {
            let mut taps = Vec::new();
            let mut total = 0f32;
            for (dy, weight_y) in ys.iter().enumerate() {
                for (dx, weight_x) in xs.iter().enumerate() {
                    let weight = weight_x * weight_y;
                    if weight > 0.0 {
                        taps.push((((y0 + dy) * side + x0 + dx) * width, weight));
                        total += weight;
                    }
                }
            }
            let dst = &mut out[(oy * grid_w + ox) * width..][..width];
            for (c, d) in dst.iter_mut().enumerate() {
                let mut value = 0f32;
                for (at, weight) in &taps {
                    value = table[at + c].mul_add(*weight, value);
                }
                if total > 0.0 {
                    value /= total;
                }
                *d = value;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_output_is_one_fused_weighted_sum_over_the_contributing_cells() {
        let (side, width, grid_w, grid_h) = (6usize, 3usize, 5usize, 4usize);
        let mut rng = crate::rng::Rng::new(77);
        let table: Vec<f32> = (0..side * side * width)
            .map(|_| rng.next_normal())
            .collect();
        let got = resample(&table, side, width, grid_w, grid_h);
        let tri = |v: f32| (1.0 - v.abs()).max(0.0);
        let (sx, sy) = (grid_w as f32 / side as f32, grid_h as f32 / side as f32);
        let (supx, supy) = ((1.0 / sx).max(1.0), (1.0 / sy).max(1.0));
        for oy in 0..grid_h {
            let y = (oy as f32 + 0.5) / sy;
            for ox in 0..grid_w {
                let x = (ox as f32 + 0.5) / sx;
                for c in 0..width {
                    let (mut value, mut total) = (0f32, 0f32);
                    let y_min = ((y - supy + 0.5) as i64).max(0);
                    let y_max = ((y + supy + 0.5) as i64).min(side as i64);
                    let x_min = ((x - supx + 0.5) as i64).max(0);
                    let x_max = ((x + supx + 0.5) as i64).min(side as i64);
                    for py in y_min..y_max {
                        let wy = tri((py as f32 - y + 0.5) * (1.0 / supy));
                        for px in x_min..x_max {
                            let w = tri((px as f32 - x + 0.5) * (1.0 / supx)) * wy;
                            if w <= 0.0 {
                                continue;
                            }
                            let cell = table[(py as usize * side + px as usize) * width + c];
                            value = cell.mul_add(w, value);
                            total += w;
                        }
                    }
                    if total > 0.0 {
                        value /= total;
                    }
                    assert_eq!(got[(oy * grid_w + ox) * width + c], value, "{oy},{ox},{c}");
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
