//! Turns decoded component rows into output pixels: three-strip rings per component, upsampling, colour conversion.

use core::mem::MaybeUninit;

use crate::Orientation;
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

/// Where the pipeline's pixels go: at most `max_bytes` of them, turned by `orientation`.
pub struct Output {
    pub max_bytes: usize,
    pub orientation: Orientation,
}

pub struct Pipeline {
    pub comps: Vec<PComp>,
    transform: Transform,
    pub out_w: usize,
    pub out_h: usize,
    total: usize,
    out: Vec<u8>,
    orientation: Orientation,
    /// One strip of converted rows on their way to their oriented place; empty when upright. A quarter turn writes
    /// each input row down an output column, so placing a strip at a time fills each output cache line in one visit.
    strip: Vec<MaybeUninit<u8>>,
    /// Rows already in their oriented place.
    placed: usize,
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
        output: Output,
    ) -> Result<Self> {
        let Output {
            max_bytes: max_output,
            orientation,
        } = output;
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
            total,
            out: Vec::with_capacity(frame_capacity(total)),
            orientation,
            strip: if orientation == Orientation::Upright {
                Vec::new()
            } else {
                vec![MaybeUninit::uninit(); vmax * scale * out_w * transform.channels()]
            },
            placed: 0,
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

    /// Width and height of the output, after the orientation.
    pub fn output_size(&self) -> (usize, usize) {
        if self.orientation.swaps_axes() {
            (self.out_h, self.out_w)
        } else {
            (self.out_w, self.out_h)
        }
    }

    pub fn into_output(mut self) -> Vec<u8> {
        if self.orientation == Orientation::Upright {
            self.out.resize(self.total, 0);
            return self.out;
        }
        // Every row is placed by the time the decoder asks for the output; any that were not are placed as zeros, so
        // that every byte of the frame is written.
        let channels = self.transform.channels();
        let row_len = self.out_w * channels;
        while self.placed < self.out_h {
            let y0 = self.placed;
            let n = (self.out_h - y0).min(self.strip_out_rows);
            self.strip[..n * row_len].fill(MaybeUninit::new(0));
            // SAFETY: the line above initialised the first `n * row_len` bytes of `strip`.
            #[allow(unsafe_code)]
            let rows = unsafe { core::slice::from_raw_parts(self.strip.as_ptr().cast::<u8>(), n * row_len) };
            let frame = &mut self.out.spare_capacity_mut()[..self.total];
            place_strip(rows, frame, y0, self.out_w, self.out_h, channels, self.orientation);
            self.placed += n;
        }
        // SAFETY: rows `0..out_h` were each placed once, and an orientation maps them onto every byte of the frame.
        #[allow(unsafe_code)]
        unsafe {
            self.out.set_len(self.total)
        };
        self.out
    }

    fn emit(&mut self, mcu_row: usize) {
        let y0 = mcu_row * self.strip_out_rows;
        let y1 = ((mcu_row + 1) * self.strip_out_rows).min(self.out_h);
        let Pipeline {
            comps,
            transform,
            out_w,
            out_h,
            out,
            orientation,
            strip,
            placed,
            total,
            lines,
            sums,
            ..
        } = self;
        let (out_w, out_h) = (*out_w, *out_h);
        let channels = transform.channels();
        let upright = *orientation == Orientation::Upright;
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
            // Rows arrive in order, so each is converted straight into the frame's unused capacity: zeroing the frame
            // up front, or each row before it is written, is a second pass over memory the conversion overwrites.
            let row_len = out_w * channels;
            let dst = if upright {
                out.resize(out.len().min(y * row_len), 0);
                out.reserve(row_len);
                &mut out.spare_capacity_mut()[..row_len]
            } else {
                &mut strip[(y - y0) * row_len..][..row_len]
            };
            match transform {
                Transform::Gray => {
                    dst.write_copy_of_slice(src(0));
                }
                Transform::YCbCr => color::ycbcr_row(src(0), src(1), src(2), dst),
                Transform::Rgb => color::rgb_row(src(0), src(1), src(2), dst),
                Transform::Cmyk => color::cmyk_row(src(0), src(1), src(2), src(3), dst),
                Transform::Ycck => color::ycck_row(src(0), src(1), src(2), src(3), dst),
            }
            if upright {
                // SAFETY: the conversion wrote all `row_len` bytes past the old length, within the capacity reserved.
                #[allow(unsafe_code)]
                unsafe {
                    out.set_len(out.len() + row_len)
                };
            }
        }
        if !upright && y1 > y0 {
            let len = (y1 - y0) * out_w * channels;
            // SAFETY: the loop above converted rows `y0..y1` into the first `len` bytes of `strip`.
            #[allow(unsafe_code)]
            let rows = unsafe { core::slice::from_raw_parts(strip.as_ptr().cast::<u8>(), len) };
            place_strip(
                rows,
                &mut out.spare_capacity_mut()[..*total],
                y0,
                out_w,
                out_h,
                channels,
                *orientation,
            );
            *placed = y1;
        }
    }
}

/// Copies decoded rows `y0..` of a `w`×`h` frame to where `orientation` puts them, with the same pixel mapping as
/// `fileid_image::Image::oriented`.
fn place_strip(
    rows: &[u8],
    out: &mut [MaybeUninit<u8>],
    y0: usize,
    w: usize,
    h: usize,
    channels: usize,
    orientation: Orientation,
) {
    let (w, h, y0) = (w as isize, h as isize, y0 as isize);
    // Output pixel index of input (x, y) is origin + x * x_step + y * y_step.
    let (origin, x_step, y_step) = match orientation {
        Orientation::Upright => (0, 1, w),
        Orientation::FlipHorizontal => (w - 1, -1, w),
        Orientation::FlipVertical => ((h - 1) * w, 1, -w),
        Orientation::Rotate180 => ((h - 1) * w + w - 1, -1, -w),
        Orientation::Rotate90 => (h - 1, h, -1),
        Orientation::Rotate270 => ((w - 1) * h, -h, 1),
        Orientation::Rotate90FlipH => (0, h, 1),
        Orientation::Rotate270FlipH => ((w - 1) * h + h - 1, -h, -1),
    };
    let start = origin + y0 * y_step;
    let w = w as usize;
    match channels {
        3 => place::<3>(rows, out, w, start, x_step, y_step),
        1 => place::<1>(rows, out, w, start, x_step, y_step),
        _ => place::<4>(rows, out, w, start, x_step, y_step),
    }
}

fn place<const C: usize>(
    rows: &[u8],
    out: &mut [MaybeUninit<u8>],
    w: usize,
    start: isize,
    x_step: isize,
    y_step: isize,
) {
    let pixels = rows.as_chunks::<C>().0;
    let n = pixels.len() / w;
    let out = out.as_chunks_mut::<C>().0;
    if x_step.abs() == 1 {
        for (r, row) in pixels.chunks_exact(w).enumerate() {
            let line = start + r as isize * y_step;
            for (x, pixel) in row.iter().enumerate() {
                out[(line + x as isize * x_step) as usize].write_copy_of_slice(pixel);
            }
        }
    } else {
        // Input column x becomes one run of `n` output pixels, so walk the strip by column.
        for x in 0..w {
            let first = start + x as isize * x_step;
            let low = if y_step > 0 { first } else { first + 1 - n as isize } as usize;
            let run = &mut out[low..low + n];
            if y_step > 0 {
                for (r, d) in run.iter_mut().enumerate() {
                    d.write_copy_of_slice(&pixels[r * w + x]);
                }
            } else {
                for (r, d) in run.iter_mut().rev().enumerate() {
                    d.write_copy_of_slice(&pixels[r * w + x]);
                }
            }
        }
    }
}

/// macOS's malloc keeps freed blocks over 2 MiB cached, counted in the footprint, and reuses one only for a request of
/// more than half its size. A power of two plus one page lets a freed frame serve any later frame of its class or the
/// class below, whatever the image's exact size; pages past the frame are never touched.
fn frame_capacity(total: usize) -> usize {
    const LARGE: usize = 2 << 20;
    const PAGE: usize = 16 << 10;
    if cfg!(target_vendor = "apple") && total > LARGE {
        total
            .checked_next_power_of_two()
            .and_then(|class| class.checked_add(PAGE))
            .unwrap_or(total)
    } else {
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(width: usize, height: usize, mcu_rows: usize, orientation: Orientation) -> Pipeline {
        let geometry = [CompGeometry {
            h: 1,
            v: 1,
            blocks_w: width.div_ceil(8),
        }];
        let output = Output {
            max_bytes: 1 << 20,
            orientation,
        };
        Pipeline::new(width, height, 8, &geometry, Transform::Gray, mcu_rows, output).unwrap()
    }

    fn count(frame: &[u8], value: u8) -> usize {
        frame.iter().filter(|&&v| v == value).count()
    }

    #[test]
    fn rows_that_never_arrive_come_out_as_zeros_in_every_orientation() {
        for orientation in [Orientation::Upright, Orientation::Rotate90, Orientation::FlipHorizontal] {
            let mut pipe = gray(20, 13, 2, orientation);
            pipe.comps[0].strip_mut(0).fill(7);
            pipe.finish_strip(0);
            pipe.comps[0].strip_mut(1).fill(9);
            pipe.finish_strip(1);
            let full = pipe.into_output();
            assert_eq!(
                (full.len(), count(&full, 7), count(&full, 9)),
                (20 * 13, 20 * 8, 20 * 5),
                "{orientation:?}"
            );

            // Three strips, of which only the first is emitted.
            let mut pipe = gray(20, 20, 3, orientation);
            pipe.comps[0].strip_mut(0).fill(7);
            pipe.finish_strip(0);
            pipe.comps[0].strip_mut(1).fill(9);
            pipe.finish_strip(1);
            let partial = pipe.into_output();
            assert_eq!(
                (partial.len(), count(&partial, 7), count(&partial, 0)),
                (20 * 20, 20 * 8, 20 * 12),
                "{orientation:?}"
            );
        }
    }

    #[test]
    fn frames_fall_into_shared_size_classes_on_apple() {
        assert_eq!(frame_capacity(2 << 20), 2 << 20);
        for total in [(2 << 20) + 1, 5 << 20, 24_556_032] {
            assert!(frame_capacity(total) >= total);
            if !cfg!(target_vendor = "apple") {
                assert_eq!(frame_capacity(total), total);
            }
        }
        if cfg!(target_vendor = "apple") {
            assert_eq!(frame_capacity(17 << 20), frame_capacity(24_556_032));
            assert!(frame_capacity(24_556_032) < 2 * frame_capacity(9 << 20));
        }
    }
}
