//! Decoded planes, colour conversion and size fitting.

use crate::{Error, Frame, Result};

pub const MAX_OUTPUT_DIMENSION: u32 = 1280;

#[derive(Clone, Debug)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub data: Vec<u8>,
}

impl Plane {
    pub fn row(&self, y: usize) -> &[u8] {
        &self.data[y * self.stride..y * self.stride + self.width]
    }
}

#[derive(Clone, Debug)]
pub struct Planes {
    pub width: u32,
    pub height: u32,
    pub planes: Vec<Plane>,
}

fn clamp8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

pub fn planes_to_rgb(planes: &Planes) -> Result<Vec<u8>> {
    let (width, height) = (planes.width as usize, planes.height as usize);
    let luma = planes
        .planes
        .first()
        .ok_or(Error::Malformed("no luma plane"))?;
    let mut rgb = vec![0u8; width * height * 3];
    match planes.planes.as_slice() {
        [_] => {
            for y in 0..height {
                for (x, &v) in luma.row(y).iter().enumerate().take(width) {
                    rgb[(y * width + x) * 3..][..3].fill(v);
                }
            }
        }
        [_, cb, cr] => {
            for y in 0..height {
                for x in 0..width {
                    let yy = i32::from(luma.data[y * luma.stride + x]);
                    let u = sample(cb, x, y, width, height) - 128;
                    let v = sample(cr, x, y, width, height) - 128;
                    let out = &mut rgb[(y * width + x) * 3..][..3];
                    out[0] = clamp8(yy + ((91_881 * v) >> 16));
                    out[1] = clamp8(yy - ((22_554 * u + 46_802 * v) >> 16));
                    out[2] = clamp8(yy + ((116_130 * u) >> 16));
                }
            }
        }
        _ => return Err(Error::Malformed("unsupported component count")),
    }
    Ok(rgb)
}

fn sample(plane: &Plane, x: usize, y: usize, width: usize, height: usize) -> i32 {
    let (sx, sy) = (x * plane.width / width, y * plane.height / height);
    i32::from(plane.data[sy * plane.stride + sx])
}

pub fn fit(frame: Frame, max_dimension: u32) -> Frame {
    let longest = frame.width.max(frame.height);
    if longest <= max_dimension {
        return frame;
    }
    let scale = f64::from(max_dimension) / f64::from(longest);
    let width = ((f64::from(frame.width) * scale).round() as u32).max(1);
    let height = ((f64::from(frame.height) * scale).round() as u32).max(1);
    let mut rgb = vec![0u8; width as usize * height as usize * 3];
    for y in 0..height as usize {
        let (y0, y1) = span(y, height, frame.height);
        for x in 0..width as usize {
            let (x0, x1) = span(x, width, frame.width);
            let mut sum = [0u32; 3];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = &frame.rgb[(sy * frame.width as usize + sx) * 3..][..3];
                    sum[0] += u32::from(p[0]);
                    sum[1] += u32::from(p[1]);
                    sum[2] += u32::from(p[2]);
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            let out = &mut rgb[(y * width as usize + x) * 3..][..3];
            for c in 0..3 {
                out[c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    Frame { width, height, rgb }
}

fn span(index: usize, target: u32, source: u32) -> (usize, usize) {
    let start = index * source as usize / target as usize;
    let end = ((index + 1) * source as usize / target as usize).max(start + 1);
    (start, end.min(source as usize))
}

pub fn into_frame(planes: &Planes) -> Result<Frame> {
    Ok(fit(
        Frame {
            width: planes.width,
            height: planes.height,
            rgb: planes_to_rgb(planes)?,
        },
        MAX_OUTPUT_DIMENSION,
    ))
}
