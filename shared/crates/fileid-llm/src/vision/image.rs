// SPDX-License-Identifier: Apache-2.0
//! Image input and the Qwen-VL resize / normalise step.
//!
//! The size rule follows the model's published "smart resize" (aligned to one merged token,
//! pixel count clamped between a token minimum and maximum). The resampling filter and whether the
//! picture is stretched to the grid or kept in proportion on a black border follow llama.cpp's
//! mtmd for each projector, so embeddings can be compared with it.

use super::config::VisionConfig;
use super::resample::{self, Filter};
use crate::error::{LlmError, Result};

const MAX_EDGE: usize = 32_768;
const MAX_PIXELS: usize = 1 << 28;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbImage {
    pub width: usize,
    pub height: usize,
    /// Interleaved R, G, B bytes, row by row.
    pub data: Vec<u8>,
}

impl RgbImage {
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Result<Self> {
        if width == 0 || height == 0 || width > MAX_EDGE || height > MAX_EDGE {
            return Err(LlmError::Shape(format!("image size {width}x{height}")));
        }
        let pixels = width
            .checked_mul(height)
            .filter(|p| *p <= MAX_PIXELS)
            .ok_or_else(|| LlmError::Shape(format!("image size {width}x{height}")))?;
        if data.len() != pixels * 3 {
            return Err(LlmError::Shape(format!(
                "{width}x{height} image needs {} bytes, got {}",
                pixels * 3,
                data.len()
            )));
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    /// Reads a binary PPM (`P6`, 8 bits per channel).
    pub fn from_ppm(bytes: &[u8]) -> Result<Self> {
        let mut at = 0usize;
        let token = |at: &mut usize| -> Option<String> {
            loop {
                while *at < bytes.len() && bytes[*at].is_ascii_whitespace() {
                    *at += 1;
                }
                if bytes.get(*at) == Some(&b'#') {
                    while *at < bytes.len() && bytes[*at] != b'\n' {
                        *at += 1;
                    }
                } else {
                    break;
                }
            }
            let start = *at;
            while *at < bytes.len() && !bytes[*at].is_ascii_whitespace() {
                *at += 1;
            }
            (*at > start && *at - start <= 16)
                .then(|| String::from_utf8_lossy(&bytes[start..*at]).into_owned())
        };
        let bad = || LlmError::format("not a binary PPM image");
        if token(&mut at).as_deref() != Some("P6") {
            return Err(bad());
        }
        let number = |at: &mut usize| -> Result<usize> {
            token(at).and_then(|t| t.parse().ok()).ok_or_else(bad)
        };
        let width = number(&mut at)?;
        let height = number(&mut at)?;
        if number(&mut at)? != 255 {
            return Err(LlmError::Unsupported(
                "PPM with a maximum other than 255".into(),
            ));
        }
        // Exactly one whitespace byte separates the header from the pixels.
        at += 1;
        let body = bytes.get(at..).ok_or_else(bad)?;
        let needed = width
            .checked_mul(height)
            .and_then(|p| p.checked_mul(3))
            .ok_or_else(bad)?;
        if body.len() < needed {
            return Err(LlmError::format("PPM pixel data is truncated"));
        }
        Self::new(width, height, body[..needed].to_vec())
    }
}

/// Bounds on how many merged tokens one image may become.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageLimits {
    pub min_tokens: usize,
    pub max_tokens: usize,
}

impl Default for ImageLimits {
    fn default() -> Self {
        Self {
            min_tokens: 8,
            max_tokens: 4096,
        }
    }
}

impl ImageLimits {
    /// `self`, with the projector's own maximum when `self` is still the default.
    pub fn for_projector(self, projector: super::config::Projector) -> Self {
        if self == Self::default() && projector == super::config::Projector::Pixtral {
            Self {
                min_tokens: 8,
                max_tokens: 1024,
            }
        } else {
            self
        }
    }
}

/// An image resized to the model's grid and normalised, as three planes (R, then G, then B).
#[derive(Debug, Clone)]
pub struct Preprocessed {
    pub width: usize,
    pub height: usize,
    pub planes: Vec<f32>,
}

/// Target `(width, height)`: both aligned to `align`, area within `[min_pixels, max_pixels]`.
pub fn target_size(
    width: usize,
    height: usize,
    align: usize,
    min_pixels: usize,
    max_pixels: usize,
) -> (usize, usize) {
    target_size_with(width, height, align, min_pixels, max_pixels, false)
}

/// Like [`target_size`]; `half_even` rounds halves to even, as Python's `round` does.
pub fn target_size_with(
    width: usize,
    height: usize,
    align: usize,
    min_pixels: usize,
    max_pixels: usize,
    half_even: bool,
) -> (usize, usize) {
    let f = align as f32;
    let round_by = |x: f32| {
        let q = x / f;
        (if half_even {
            q.round_ties_even()
        } else {
            q.round()
        }) as usize
            * align
    };
    let ceil_by = |x: f32| (x / f).ceil() as usize * align;
    let floor_by = |x: f32| (x / f).floor() as usize * align;
    let mut h_bar = align.max(round_by(height as f32));
    let mut w_bar = align.max(round_by(width as f32));
    let area = (height * width) as f32;
    if h_bar * w_bar > max_pixels {
        let beta = (area / max_pixels as f32).sqrt();
        h_bar = align.max(floor_by(height as f32 / beta));
        w_bar = align.max(floor_by(width as f32 / beta));
    } else if h_bar * w_bar < min_pixels {
        let beta = (min_pixels as f32 / area).sqrt();
        h_bar = ceil_by(height as f32 * beta);
        w_bar = ceil_by(width as f32 * beta);
    }
    (w_bar, h_bar)
}

fn resize_bilinear(src: &RgbImage, width: usize, height: usize) -> RgbImage {
    let (width, height) = (width.max(1), height.max(1));
    let x_ratio = if width > 1 {
        (src.width - 1) as f32 / (width - 1) as f32
    } else {
        0.0
    };
    let y_ratio = if height > 1 {
        (src.height - 1) as f32 / (height - 1) as f32
    } else {
        0.0
    };
    let lerp = |s: f32, e: f32, t: f32| s + (e - s) * t;
    let mut data = vec![0u8; width * height * 3];
    for y in 0..height {
        let py = y as f32 * y_ratio;
        let y0 = (py as usize).min(src.height - 1);
        let y1 = (y0 + 1).min(src.height - 1);
        let yf = py - y0 as f32;
        for x in 0..width {
            let px = x as f32 * x_ratio;
            let x0 = (px as usize).min(src.width - 1);
            let x1 = (x0 + 1).min(src.width - 1);
            let xf = px - x0 as f32;
            for c in 0..3 {
                let at = |yy: usize, xx: usize| f32::from(src.data[3 * (yy * src.width + xx) + c]);
                let top = lerp(at(y0, x0), at(y0, x1), xf);
                let bottom = lerp(at(y1, x0), at(y1, x1), xf);
                data[3 * (y * width + x) + c] = lerp(top, bottom, yf) as u8;
            }
        }
    }
    RgbImage {
        width,
        height,
        data,
    }
}

/// Resizes to `(width, height)` keeping the aspect ratio and centring on black.
pub(crate) fn fit_on_black(
    src: &RgbImage,
    width: usize,
    height: usize,
    filter: Option<Filter>,
) -> RgbImage {
    if src.width == width && src.height == height {
        return src.clone();
    }
    let scale = (width as f32 / src.width as f32).min(height as f32 / src.height as f32);
    let new_w = ((src.width as f32 * scale).ceil() as usize).min(width);
    let new_h = ((src.height as f32 * scale).ceil() as usize).min(height);
    let resized = match filter {
        Some(filter) => resample::resize(src, new_w, new_h, filter),
        None => resize_bilinear(src, new_w, new_h),
    };
    let mut data = vec![0u8; width * height * 3];
    let (off_x, off_y) = ((width - resized.width) / 2, (height - resized.height) / 2);
    for y in 0..resized.height {
        let from = y * resized.width * 3;
        let to = ((y + off_y) * width + off_x) * 3;
        data[to..to + resized.width * 3]
            .copy_from_slice(&resized.data[from..from + resized.width * 3]);
    }
    RgbImage {
        width,
        height,
        data,
    }
}

pub fn preprocess(
    image: &RgbImage,
    config: &VisionConfig,
    limits: ImageLimits,
) -> Result<Preprocessed> {
    if limits.min_tokens == 0 || limits.min_tokens > limits.max_tokens {
        return Err(LlmError::Shape(
            "image token limits are inconsistent".into(),
        ));
    }
    let edge = config.token_edge();
    let token_area = edge * edge;
    let (width, height) = target_size_with(
        image.width,
        image.height,
        edge,
        limits.min_tokens * token_area,
        limits.max_tokens * token_area,
        config.stretch_to_grid(),
    );
    if width == 0 || height == 0 || width > MAX_EDGE || height > MAX_EDGE {
        return Err(LlmError::Shape(format!("target size {width}x{height}")));
    }
    let fitted = if config.stretch_to_grid() {
        resample::resize(image, width, height, config.resize_filter())
    } else {
        fit_on_black(image, width, height, Some(config.resize_filter()))
    };
    let plane = width * height;
    let mut planes = vec![0f32; 3 * plane];
    for (i, px) in fitted.data.chunks_exact(3).enumerate() {
        for (c, v) in px.iter().enumerate() {
            planes[c * plane + i] = (f32::from(*v) / 255.0 - config.mean[c]) / config.std[c];
        }
    }
    Ok(Preprocessed {
        width,
        height,
        planes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_round_to_the_grid_and_follow_the_token_limits() {
        assert_eq!(target_size(400, 120, 32, 8 * 1024, 4096 * 1024), (416, 128));
        assert_eq!(
            target_size(1000, 667, 32, 8 * 1024, 4096 * 1024),
            (992, 672)
        );
        let (w, h) = target_size(4000, 3000, 32, 8 * 1024, 256 * 1024);
        assert!(w * h <= 256 * 1024 && w % 32 == 0 && h % 32 == 0);
        let (w, h) = target_size(16, 8, 32, 8 * 1024, 4096 * 1024);
        assert!(w * h >= 8 * 1024 && w % 32 == 0 && h % 32 == 0);
    }

    #[test]
    fn a_tiny_image_never_collapses_to_zero() {
        let (w, h) = target_size(1, 1, 32, 1024, 4096 * 1024);
        assert!(w >= 32 && h >= 32);
    }

    #[test]
    fn a_ppm_round_trips_and_rejects_truncation() {
        let mut bytes = b"P6\n# comment\n2 1\n255\n".to_vec();
        bytes.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
        let image = RgbImage::from_ppm(&bytes).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.data, [1, 2, 3, 4, 5, 6]);
        bytes.pop();
        assert!(RgbImage::from_ppm(&bytes).is_err());
        assert!(RgbImage::from_ppm(b"P5\n1 1\n255\n\0").is_err());
        assert!(RgbImage::from_ppm(b"P6\n99999999 99999999\n255\n").is_err());
    }

    #[test]
    fn resizing_to_the_same_size_copies_and_other_sizes_centre_on_black() {
        let image = RgbImage::new(2, 2, vec![200; 12]).unwrap();
        assert_eq!(fit_on_black(&image, 2, 2, None), image);
        let wide = fit_on_black(&image, 4, 2, None);
        assert_eq!(wide.data.len(), 24);
        assert_eq!(&wide.data[0..3], &[0, 0, 0]);
        assert_eq!(&wide.data[3..6], &[200, 200, 200]);
    }

    #[test]
    fn bilinear_keeps_a_flat_colour_and_the_corners() {
        let mut data = vec![0u8; 3 * 4 * 4];
        data[0..3].copy_from_slice(&[10, 20, 30]);
        let last = data.len() - 3;
        data[last..].copy_from_slice(&[90, 80, 70]);
        let image = RgbImage::new(4, 4, data).unwrap();
        let out = resize_bilinear(&image, 8, 8);
        assert_eq!(&out.data[0..3], &[10, 20, 30]);
        assert_eq!(&out.data[out.data.len() - 3..], &[90, 80, 70]);
    }
}
