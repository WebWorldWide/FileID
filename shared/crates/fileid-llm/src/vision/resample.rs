// SPDX-License-Identifier: Apache-2.0
//! Separable image resampling in fixed-point arithmetic, written from the published Pillow
//! algorithm (22 fractional bits, filter support widened when shrinking) so a resized 8-bit image
//! can match the one llama.cpp's multimodal loader produces.

use super::image::RgbImage;

const PRECISION_BITS: u32 = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Bilinear,
    Bicubic,
}

impl Filter {
    fn support(self) -> f64 {
        match self {
            Self::Bilinear => 1.0,
            Self::Bicubic => 2.0,
        }
    }

    fn weight(self, x: f64) -> f64 {
        let x = x.abs();
        match self {
            Self::Bilinear => {
                if x < 1.0 {
                    1.0 - x
                } else {
                    0.0
                }
            }
            Self::Bicubic => {
                const A: f64 = -0.5;
                if x < 1.0 {
                    ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0
                } else if x < 2.0 {
                    (((x - 5.0) * x + 8.0) * x - 4.0) * A
                } else {
                    0.0
                }
            }
        }
    }
}

struct Taps {
    size: usize,
    /// `(first input index, count)` per output index.
    bounds: Vec<(usize, usize)>,
    weights: Vec<i32>,
}

fn taps(filter: Filter, input: usize, output: usize) -> Taps {
    let scale = input as f64 / output as f64;
    let filter_scale = scale.max(1.0);
    let support = filter.support() * filter_scale;
    let size = support.ceil() as usize * 2 + 1;
    let mut bounds = Vec::with_capacity(output);
    let mut weights = vec![0i32; output * size];
    let mut real = vec![0f64; size];
    for xx in 0..output {
        let center = (xx as f64 + 0.5) * scale;
        let first = ((center - support + 0.5) as i64).max(0) as usize;
        let last = (((center + support + 0.5) as i64).max(0) as usize).min(input);
        let count = last.saturating_sub(first);
        let mut total = 0.0;
        for (x, w) in real.iter_mut().enumerate().take(count) {
            *w = filter.weight(((x + first) as f64 - center + 0.5) / filter_scale);
            total += *w;
        }
        for (x, w) in real.iter().enumerate().take(size) {
            let value = if x < count && total != 0.0 {
                *w / total
            } else if x < count {
                *w
            } else {
                0.0
            };
            let scaled = value * f64::from(1u32 << PRECISION_BITS);
            weights[xx * size + x] = (scaled + if scaled < 0.0 { -0.5 } else { 0.5 }) as i32;
        }
        bounds.push((first, count));
    }
    Taps {
        size,
        bounds,
        weights,
    }
}

fn clip8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

fn horizontal(src: &[u8], width: usize, height: usize, out_width: usize, t: &Taps) -> Vec<u8> {
    let mut out = vec![0u8; out_width * height * 3];
    for y in 0..height {
        let row = &src[y * width * 3..][..width * 3];
        for x in 0..out_width {
            let (first, count) = t.bounds[x];
            let k = &t.weights[x * t.size..][..count];
            let mut acc = [1i32 << (PRECISION_BITS - 1); 3];
            for (i, w) in k.iter().enumerate() {
                let p = &row[(first + i) * 3..][..3];
                for c in 0..3 {
                    acc[c] = acc[c].wrapping_add(i32::from(p[c]).wrapping_mul(*w));
                }
            }
            for c in 0..3 {
                out[(y * out_width + x) * 3 + c] = clip8(acc[c] >> PRECISION_BITS);
            }
        }
    }
    out
}

fn vertical(src: &[u8], width: usize, out_height: usize, t: &Taps) -> Vec<u8> {
    let row_len = width * 3;
    let mut out = vec![0u8; row_len * out_height];
    let mut acc = vec![0i32; row_len];
    for y in 0..out_height {
        let (first, count) = t.bounds[y];
        acc.fill(1 << (PRECISION_BITS - 1));
        for (i, w) in t.weights[y * t.size..][..count].iter().enumerate() {
            let row = &src[(first + i) * row_len..][..row_len];
            for (a, p) in acc.iter_mut().zip(row) {
                *a = a.wrapping_add(i32::from(*p).wrapping_mul(*w));
            }
        }
        for (o, a) in out[y * row_len..][..row_len].iter_mut().zip(&acc) {
            *o = clip8(*a >> PRECISION_BITS);
        }
    }
    out
}

pub fn resize(src: &RgbImage, width: usize, height: usize, filter: Filter) -> RgbImage {
    let (width, height) = (width.max(1), height.max(1));
    let mut data = src.data.clone();
    let mut current_width = src.width;
    if width != src.width {
        data = horizontal(
            &data,
            src.width,
            src.height,
            width,
            &taps(filter, src.width, width),
        );
        current_width = width;
    }
    if height != src.height {
        data = vertical(
            &data,
            current_width,
            height,
            &taps(filter, src.height, height),
        );
    }
    RgbImage {
        width,
        height,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_colour_stays_flat_in_both_filters() {
        let image = RgbImage::new(7, 5, vec![77; 7 * 5 * 3]).unwrap();
        for filter in [Filter::Bilinear, Filter::Bicubic] {
            for (w, h) in [(3, 2), (14, 10), (7, 9)] {
                let out = resize(&image, w, h, filter);
                assert_eq!((out.width, out.height), (w, h));
                assert!(out.data.iter().all(|v| *v == 77), "{filter:?} {w}x{h}");
            }
        }
    }

    #[test]
    fn halving_two_columns_averages_them() {
        let image = RgbImage::new(2, 1, vec![0, 0, 0, 100, 100, 100]).unwrap();
        let out = resize(&image, 1, 1, Filter::Bilinear);
        assert_eq!(out.data, [50, 50, 50]);
    }
}
