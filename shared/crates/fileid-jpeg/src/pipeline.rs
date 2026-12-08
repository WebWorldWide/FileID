//! Turns decoded component rows into output pixels: three-strip rings per component, upsampling, colour conversion.

use crate::color;
use crate::error::{Error, Result};
use crate::upsample;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transform {
    Gray,
    YCbCr,
    Rgb,
    Cmyk,
    Ycck,
}

impl Transform {
    pub fn channels(self) -> usize {
        match self {
            Transform::Gray => 1,
            Transform::YCbCr | Transform::Rgb => 3,
            Transform::Cmyk | Transform::Ycck => 4,
        }
    }
}

#[derive(Clone, Copy)]
enum Up {
    Copy,
    H2V1,
    V2,
    H2V2,
    Replicate { hf: usize, vf: usize },
}

pub struct CompGeometry {
    pub h: usize,
    pub v: usize,
    pub blocks_w: usize,
}

pub struct PComp {
    pub stride: usize,
    pub strip_len: usize,
    strip_rows: usize,
    w: usize,
    h: usize,
    up: Up,
    ring: Vec<u8>,
}

impl PComp {
    pub fn strip_mut(&mut self, mcu_row: usize) -> &mut [u8] {
        let slot = mcu_row % 3;
        &mut self.ring[slot * self.strip_len..(slot + 1) * self.strip_len]
    }

    fn row(&self, r: usize) -> &[u8] {
        let slot = (r / self.strip_rows) % 3;
        let off = slot * self.strip_len + (r % self.strip_rows) * self.stride;
        &self.ring[off..off + self.stride]
    }
}

pub struct Pipeline {
    pub comps: Vec<PComp>,
    transform: Transform,
    pub out_w: usize,
    pub out_h: usize,
    out: Vec<u8>,
    lines: Vec<Vec<u8>>,
    sums: Vec<u16>,
    strip_out_rows: usize,
    mcu_rows: usize,
}

fn ceil_div(a: usize, b: usize) -> usize {
    a.div_ceil(b)
}

impl Pipeline {
    pub fn new(
        width: usize,
        height: usize,
        scale: usize,
        geometry: &[CompGeometry],
        transform: Transform,
        mcu_rows: usize,
        max_output: usize,
    ) -> Result<Self> {
        let hmax = geometry.iter().map(|g| g.h).max().unwrap_or(1);
        let vmax = geometry.iter().map(|g| g.v).max().unwrap_or(1);
        let out_w = ceil_div(width * scale, 8);
        let out_h = ceil_div(height * scale, 8);
        let total = out_w
            .checked_mul(out_h)
            .and_then(|n| n.checked_mul(transform.channels()))
            .filter(|&n| n <= max_output)
            .ok_or(Error::TooLarge)?;
        let mut comps = Vec::with_capacity(geometry.len());
        let mut line_len = out_w;
        for g in geometry {
            let w = ceil_div(width * g.h * scale, hmax * 8);
            let h = ceil_div(height * g.v * scale, vmax * 8);
            let h1 = g.h == hmax || out_w == 1;
            let v1 = g.v == vmax || out_h == 1;
            let h2 = g.h * 2 == hmax;
            let v2 = g.v * 2 == vmax;
            let up = if h1 && v1 {
                Up::Copy
            } else if h2 && v1 {
                Up::H2V1
            } else if h1 && v2 {
                Up::V2
            } else if h2 && v2 {
                Up::H2V2
            } else if hmax % g.h != 0 || vmax % g.v != 0 {
                return Err(Error::Unsupported("non-integer subsampling ratio"));
            } else {
                Up::Replicate {
                    hf: hmax / g.h,
                    vf: vmax / g.v,
                }
            };
            let stride = g.blocks_w * scale;
            let strip_rows = g.v * scale;
            let strip_len = strip_rows * stride;
            line_len = line_len.max(w * (hmax / g.h).max(1));
            comps.push(PComp {
                stride,
                strip_len,
                strip_rows,
                w,
                h,
                up,
                ring: vec![0; strip_len * 3],
            });
        }
        Ok(Self {
            comps,
            transform,
            out_w,
            out_h,
            out: vec![0; total],
            lines: (0..geometry.len()).map(|_| vec![0; line_len + 32]).collect(),
            sums: vec![0; line_len + 40],
            strip_out_rows: vmax * scale,
            mcu_rows,
        })
    }

    pub fn finish_strip(&mut self, mcu_row: usize) {
        if mcu_row >= 1 {
            self.emit(mcu_row - 1);
        }
        if mcu_row + 1 == self.mcu_rows {
            self.emit(mcu_row);
        }
    }

    pub fn into_output(self) -> Vec<u8> {
        self.out
    }

    fn emit(&mut self, mcu_row: usize) {
        let y0 = mcu_row * self.strip_out_rows;
        let y1 = ((mcu_row + 1) * self.strip_out_rows).min(self.out_h);
        let Pipeline {
            comps,
            transform,
            out_w,
            out,
            lines,
            sums,
            ..
        } = self;
        let out_w = *out_w;
        let channels = transform.channels();
        for y in y0..y1 {
            for (c, line) in comps.iter().zip(lines.iter_mut()) {
                let near = y >> 1;
                let far = if y & 1 == 0 {
                    near.saturating_sub(1)
                } else {
                    (near + 1).min(c.h - 1)
                };
                match c.up {
                    Up::Copy => {}
                    Up::H2V1 => upsample::h2v1(&c.row(y)[..c.w], sums, line),
                    Up::V2 => upsample::v2(&c.row(near)[..out_w], &c.row(far)[..out_w], &mut line[..out_w]),
                    Up::H2V2 => upsample::h2v2(&c.row(near)[..c.w], &c.row(far)[..c.w], sums, line),
                    Up::Replicate { hf, vf } => upsample::replicate(&c.row(y / vf)[..c.w], hf, &mut line[..c.w * hf]),
                }
            }
            let src = |i: usize| -> &[u8] {
                let c = &comps[i];
                match c.up {
                    Up::Copy => &c.row(y)[..out_w],
                    _ => &lines[i][..out_w],
                }
            };
            let dst = &mut out[y * out_w * channels..(y + 1) * out_w * channels];
            match transform {
                Transform::Gray => dst.copy_from_slice(src(0)),
                Transform::YCbCr => color::ycbcr_row(src(0), src(1), src(2), dst),
                Transform::Rgb => color::rgb_row(src(0), src(1), src(2), dst),
                Transform::Cmyk => color::cmyk_row(src(0), src(1), src(2), src(3), dst),
                Transform::Ycck => color::ycck_row(src(0), src(1), src(2), src(3), dst),
            }
        }
    }
}
