//! Separable resampling (vertical pass into f32, then horizontal pass rounded to 8 bits) and the area-average
//! thumbnail. The arithmetic and its order follow image-rs 0.25, so results are bit-identical to it; the loops run
//! over contiguous rows instead of per-pixel accessors.

use crate::bitmap::Image;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Nearest,
    Triangle,
    CatmullRom,
    Lanczos3,
}

impl Filter {
    fn support(self) -> f32 {
        match self {
            Filter::Nearest => 0.0,
            Filter::Triangle => 1.0,
            Filter::CatmullRom => 2.0,
            Filter::Lanczos3 => 3.0,
        }
    }

    fn weight(self, x: f32) -> f32 {
        match self {
            Filter::Nearest => 1.0,
            Filter::Triangle => {
                if x.abs() < 1.0 {
                    1.0 - x.abs()
                } else {
                    0.0
                }
            }
            Filter::CatmullRom => catmull_rom(x),
            Filter::Lanczos3 => {
                if x.abs() < 3.0 {
                    sinc(x) * sinc(x / 3.0)
                } else {
                    0.0
                }
            }
        }
    }
}

fn sinc(t: f32) -> f32 {
    let a = t * std::f32::consts::PI;
    if t == 0.0 { 1.0 } else { a.sin() / a }
}

fn catmull_rom(x: f32) -> f32 {
    let (b, c) = (0.0f32, 0.5f32);
    let a = x.abs();
    let k = if a < 1.0 {
        (12.0 - 9.0 * b - 6.0 * c) * a.powi(3) + (-18.0 + 12.0 * b + 6.0 * c) * a.powi(2) + (6.0 - 2.0 * b)
    } else if a < 2.0 {
        (-b - 6.0 * c) * a.powi(3)
            + (6.0 * b + 30.0 * c) * a.powi(2)
            + (-12.0 * b - 48.0 * c) * a
            + (8.0 * b + 24.0 * c)
    } else {
        0.0
    };
    k / 6.0
}

/// The largest size with the source's aspect ratio that fits in `max_width` x `max_height` (it may be larger than
/// the source), never below 1 pixel.
pub fn fit_dimensions(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    let ratio = (f64::from(max_width) / f64::from(width)).min(f64::from(max_height) / f64::from(height));
    let nw = ((f64::from(width) * ratio).round() as u64).max(1);
    let nh = ((f64::from(height) * ratio).round() as u64).max(1);
    if nw > u64::from(u32::MAX) {
        let ratio = f64::from(u32::MAX) / f64::from(width);
        (u32::MAX, ((f64::from(height) * ratio).round() as u32).max(1))
    } else if nh > u64::from(u32::MAX) {
        let ratio = f64::from(u32::MAX) / f64::from(height);
        (((f64::from(width) * ratio).round() as u32).max(1), u32::MAX)
    } else {
        (nw as u32, nh as u32)
    }
}

/// One output position's source span and normalised weights.
struct Taps {
    start: Vec<usize>,
    count: Vec<usize>,
    weights: Vec<f32>,
    stride: usize,
}

fn taps(source: u32, target: u32, filter: Filter) -> Taps {
    let ratio = source as f32 / target as f32;
    let sratio = if ratio < 1.0 { 1.0 } else { ratio };
    let support = filter.support() * sratio;
    let stride = (2.0 * support).ceil() as usize + 3;
    let mut out = Taps {
        start: Vec::with_capacity(target as usize),
        count: Vec::with_capacity(target as usize),
        weights: vec![0.0; stride * target as usize],
        stride,
    };
    for index in 0..target {
        let center = (index as f32 + 0.5) * ratio;
        let left = ((center - support).floor() as i64).clamp(0, i64::from(source) - 1);
        let right = ((center + support).ceil() as i64).clamp(left + 1, i64::from(source));
        let center = center - 0.5;
        let weights = &mut out.weights[index as usize * stride..][..stride];
        let count = (right - left) as usize;
        let mut sum = 0.0;
        for (slot, i) in (left..right).enumerate() {
            let w = filter.weight((i as f32 - center) / sratio);
            weights[slot] = w;
            sum += w;
        }
        for w in &mut weights[..count] {
            *w /= sum;
        }
        out.start.push(left as usize);
        out.count.push(count);
    }
    out
}

fn vertical(src: &[u8], row_len: usize, height: u32, new_height: u32, filter: Filter) -> Vec<f32> {
    let taps = taps(height, new_height, filter);
    let mut out = vec![0.0f32; row_len * new_height as usize];
    for (y, acc) in out.chunks_exact_mut(row_len).enumerate() {
        let weights = &taps.weights[y * taps.stride..][..taps.count[y]];
        for (i, &w) in weights.iter().enumerate() {
            let row = &src[(taps.start[y] + i) * row_len..][..row_len];
            for (a, &v) in acc.iter_mut().zip(row) {
                *a += f32::from(v) * w;
            }
        }
    }
    out
}

fn round_u8(t: f32) -> u8 {
    t.clamp(0.0, 255.0).round() as u8
}

fn horizontal<const C: usize>(src: &[f32], width: u32, height: u32, new_width: u32, filter: Filter) -> Vec<u8> {
    let taps = taps(width, new_width, filter);
    let mut out = vec![0u8; new_width as usize * height as usize * C];
    let in_row = width as usize * C;
    let out_row = new_width as usize * C;
    for (row, dst) in src.chunks_exact(in_row).zip(out.chunks_exact_mut(out_row)) {
        for (x, px) in dst.as_chunks_mut::<C>().0.iter_mut().enumerate() {
            let weights = &taps.weights[x * taps.stride..][..taps.count[x]];
            let base = taps.start[x] * C;
            let mut acc = [0.0f32; C];
            for (i, &w) in weights.iter().enumerate() {
                let p = &row[base + i * C..][..C];
                for c in 0..C {
                    acc[c] += p[c] * w;
                }
            }
            for c in 0..C {
                px[c] = round_u8(acc[c]);
            }
        }
    }
    out
}

impl Image {
    /// Resamples to exactly `width` x `height`.
    pub fn resize(&self, width: u32, height: u32, filter: Filter) -> Image {
        let layout = self.layout();
        if self.width() == 0 || self.height() == 0 {
            return Image::new(width, height, layout);
        }
        if (width, height) == self.dimensions() {
            return self.clone();
        }
        if width == 0 || height == 0 {
            return Image::new(width, height, layout);
        }
        let channels = layout.channels();
        let tmp = vertical(
            self.data(),
            self.width() as usize * channels,
            self.height(),
            height,
            filter,
        );
        let data = match channels {
            1 => horizontal::<1>(&tmp, self.width(), height, width, filter),
            2 => horizontal::<2>(&tmp, self.width(), height, width, filter),
            3 => horizontal::<3>(&tmp, self.width(), height, width, filter),
            _ => horizontal::<4>(&tmp, self.width(), height, width, filter),
        };
        Image::from_raw(width, height, layout, data).expect("resampled buffer matches its size")
    }

    /// Resamples to the largest size with the same aspect ratio within `max_width` x `max_height`; the bounds equal
    /// to the current size return a copy.
    pub fn resize_to_fit(&self, max_width: u32, max_height: u32, filter: Filter) -> Image {
        if (max_width, max_height) == self.dimensions() {
            return self.clone();
        }
        let (w, h) = fit_dimensions(self.width(), self.height(), max_width, max_height);
        self.resize(w, h, filter)
    }

    /// Area-average thumbnail fitted inside `max_width` x `max_height`; each source pixel contributes to one target
    /// pixel when shrinking, neighbours are interpolated when enlarging.
    pub fn thumbnail(&self, max_width: u32, max_height: u32) -> Image {
        let (w, h) = fit_dimensions(self.width(), self.height(), max_width, max_height);
        self.thumbnail_exact(w, h)
    }

    pub fn thumbnail_exact(&self, new_width: u32, new_height: u32) -> Image {
        let layout = self.layout();
        let (width, height) = self.dimensions();
        let mut out = Image::new(new_width, new_height, layout);
        if width == 0 || height == 0 {
            return out;
        }
        let channels = layout.channels();
        let src = self.data();
        let stride = width as usize * channels;
        let at = |x: u32, y: u32| y as usize * stride + x as usize * channels;
        let x_ratio = width as f32 / new_width as f32;
        let y_ratio = height as f32 / new_height as f32;
        let mut pixel = [0u8; 4];
        for outy in 0..new_height {
            let bottomf = outy as f32 * y_ratio;
            let topf = bottomf + y_ratio;
            let bottom = (bottomf.ceil() as u32).clamp(0, height - 1);
            let top = (topf.ceil() as u32).clamp(bottom, height);
            for outx in 0..new_width {
                let leftf = outx as f32 * x_ratio;
                let rightf = leftf + x_ratio;
                let left = (leftf.ceil() as u32).clamp(0, width - 1);
                let right = (rightf.ceil() as u32).clamp(left, width);
                if bottom != top && left != right {
                    let mut sum = [0u32; 4];
                    for y in bottom..top {
                        for x in left..right {
                            let p = &src[at(x, y)..][..channels];
                            for c in 0..channels {
                                sum[c] += u32::from(p[c]);
                            }
                        }
                    }
                    let n = (right - left) * (top - bottom);
                    for c in 0..channels {
                        pixel[c] = ((sum[c] + n / 2) / n).min(255) as u8;
                    }
                } else if bottom != top {
                    let fract = (leftf.fract() + rightf.fract()) / 2.0;
                    let x = right - 1;
                    let (mut sum_left, mut sum_right) = ([0u32; 4], [0u32; 4]);
                    for y in bottom..top {
                        let l = &src[at(x, y)..][..channels];
                        let r = &src[at((x + 1).min(width - 1), y)..][..channels];
                        for c in 0..channels {
                            sum_left[c] += u32::from(l[c]);
                            sum_right[c] += u32::from(r[c]);
                        }
                    }
                    let fact_right = fract / ((top - bottom) as f32);
                    let fact_left = (1. - fract) / ((top - bottom) as f32);
                    for c in 0..channels {
                        pixel[c] = (fact_left * sum_left[c] as f32 + fact_right * sum_right[c] as f32) as u8;
                    }
                } else if left != right {
                    let fract = (topf.fract() + bottomf.fract()) / 2.0;
                    let y = top - 1;
                    let (mut sum_bot, mut sum_top) = ([0u32; 4], [0u32; 4]);
                    for x in left..right {
                        let b = &src[at(x, y)..][..channels];
                        let t = &src[at(x, (y + 1).min(height - 1))..][..channels];
                        for c in 0..channels {
                            sum_bot[c] += u32::from(b[c]);
                            sum_top[c] += u32::from(t[c]);
                        }
                    }
                    let fact_top = fract / ((right - left) as f32);
                    let fact_bot = (1. - fract) / ((right - left) as f32);
                    for c in 0..channels {
                        pixel[c] = (fact_bot * sum_bot[c] as f32 + fact_top * sum_top[c] as f32) as u8;
                    }
                } else {
                    let frac_v = (topf.fract() + bottomf.fract()) / 2.0;
                    let frac_h = (leftf.fract() + rightf.fract()) / 2.0;
                    let (x, y) = (right - 1, top - 1);
                    let bl = &src[at(x, y)..][..channels];
                    let (x1, y1) = ((x + 1).min(width - 1), (y + 1).min(height - 1));
                    let tl = &src[at(x, y1)..][..channels];
                    let br = &src[at(x1, y)..][..channels];
                    let tr = &src[at(x1, y1)..][..channels];
                    let fact_tr = frac_v * frac_h;
                    let fact_tl = frac_v * (1. - frac_h);
                    let fact_br = (1. - frac_v) * frac_h;
                    let fact_bl = (1. - frac_v) * (1. - frac_h);
                    for c in 0..channels {
                        pixel[c] = (fact_br * f32::from(br[c])
                            + fact_tr * f32::from(tr[c])
                            + fact_bl * f32::from(bl[c])
                            + fact_tl * f32::from(tl[c])) as u8;
                    }
                }
                out.set_pixel(outx, outy, &pixel[..channels]);
            }
        }
        out
    }
}
