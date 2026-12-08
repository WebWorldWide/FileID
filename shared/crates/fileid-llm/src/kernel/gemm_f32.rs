// SPDX-License-Identifier: Apache-2.0
//! Register-tiled single-precision products for float weights: four weight rows against `T`
//! inputs at a time, so every loaded weight vector feeds `T` fused multiply-adds. Plain loops over
//! small fixed arrays, which the compiler maps to vector registers on every target.

#[inline(always)]
fn fma(a: f32, b: f32, c: f32) -> f32 {
    #[cfg(target_arch = "aarch64")]
    {
        a.mul_add(b, c)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        a * b + c
    }
}

/// `result[t][r] = dot(w[r], x[t])`, accumulated in four lanes per product and summed
/// `(l0 + l1) + (l2 + l3)`. Every slice must have the same length.
pub fn tile<const T: usize>(w: [&[f32]; 4], x: [&[f32]; T]) -> [[f32; 4]; T] {
    let n = w[0].len();
    let mut acc = [[[0f32; 4]; 4]; T];
    let main = n / 4 * 4;
    for k in (0..main).step_by(4) {
        let wv: [[f32; 4]; 4] =
            std::array::from_fn(|r| [w[r][k], w[r][k + 1], w[r][k + 2], w[r][k + 3]]);
        for t in 0..T {
            let xv = [x[t][k], x[t][k + 1], x[t][k + 2], x[t][k + 3]];
            for r in 0..4 {
                for l in 0..4 {
                    acc[t][r][l] = fma(wv[r][l], xv[l], acc[t][r][l]);
                }
            }
        }
    }
    for k in main..n {
        for t in 0..T {
            for r in 0..4 {
                acc[t][r][0] = fma(w[r][k], x[t][k], acc[t][r][0]);
            }
        }
    }
    std::array::from_fn(|t| {
        std::array::from_fn(|r| {
            let a = acc[t][r];
            (a[0] + a[1]) + (a[2] + a[3])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_match_plain_dots_for_every_width_and_tile_size() {
        let mut rng = crate::rng::Rng::new(5);
        for n in [1usize, 3, 4, 7, 16, 21] {
            let w: Vec<Vec<f32>> = (0..4)
                .map(|_| (0..n).map(|_| rng.next_normal()).collect())
                .collect();
            let x: Vec<Vec<f32>> = (0..4)
                .map(|_| (0..n).map(|_| rng.next_normal()).collect())
                .collect();
            let wr = [&w[0][..], &w[1][..], &w[2][..], &w[3][..]];
            let got4 = tile::<4>(wr, [&x[0][..], &x[1][..], &x[2][..], &x[3][..]]);
            let got1 = tile::<1>(wr, [&x[2][..]]);
            for r in 0..4 {
                for t in 0..4 {
                    let want: f64 = w[r]
                        .iter()
                        .zip(&x[t])
                        .map(|(a, b)| f64::from(*a) * f64::from(*b))
                        .sum();
                    assert!((f64::from(got4[t][r]) - want).abs() < 1e-4, "n={n}");
                }
                assert_eq!(got1[0][r], got4[2][r]);
            }
        }
    }
}
