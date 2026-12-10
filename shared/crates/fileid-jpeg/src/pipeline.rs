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

/// Widest tile of a turned or mirrored strip, in pixels: a multiple of the colour kernel's 16 pixels.
const TILE: usize = 96;

pub struct Pipeline {
    pub comps: Vec<PComp>,
    transform: Transform,
    pub out_w: usize,
    pub out_h: usize,
    total: usize,
    out: Vec<u8>,
    orientation: Orientation,
    /// Converted pixels of one tile, `tile_rows` rows of at most `tile_w`, on their way to their oriented place; empty
    /// when rows are converted straight into the frame.
    tile: Vec<MaybeUninit<u8>>,
    tile_w: usize,
    tile_rows: usize,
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
        let channels = transform.channels();
        let total = out_w
            .checked_mul(out_h)
            .and_then(|n| n.checked_mul(channels))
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
        let strip_out_rows = vmax * scale;
        // A quarter turn writes each input row down an output column. Tiles of a strip's rows place a run of pixels in
        // each output row at once instead of one; a tile holds no more than the one converted row it replaces.
        let (tile_w, tile_rows) = match orientation {
            Orientation::Upright | Orientation::FlipVertical => (out_w, 0),
            Orientation::FlipHorizontal | Orientation::Rotate180 => (TILE.min(out_w), 1),
            _ => match TILE.min(out_w / strip_out_rows) / 16 * 16 {
                tile_w if tile_w > 0 && strip_out_rows > 1 => (tile_w, strip_out_rows),
                _ => (out_w, 1),
            },
        };
        if tile_rows > 0 {
            line_len = tile_w;
        }
        Ok(Self {
            comps,
            transform,
            out_w,
            out_h,
            total,
            out: {
                let mut out = Vec::with_capacity(frame_capacity(total));
                // Turned rows land all over the frame; clearing it first faults its pages in order, which is faster
                // than faulting each in where a row's pixels first land.
                if orientation != Orientation::Upright {
                    out.resize(total, 0);
                }
                out
            },
            orientation,
            tile: vec![MaybeUninit::uninit(); tile_w * tile_rows * channels],
            tile_w,
            tile_rows,
            lines: (0..geometry.len()).map(|_| vec![0; line_len + 32]).collect(),
            sums: vec![0; line_len + 40],
            strip_out_rows,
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
        self.out.resize(self.total, 0);
        self.out
    }

    fn emit(&mut self, mcu_row: usize) {
        let y0 = mcu_row * self.strip_out_rows;
        let y1 = ((mcu_row + 1) * self.strip_out_rows).min(self.out_h);
        if self.tile_rows == 0 {
            for y in y0..y1 {
                self.convert_row(y);
            }
            return;
        }
        let Pipeline {
            comps,
            transform,
            out_w,
            out_h,
            out,
            orientation,
            tile,
            tile_w,
            tile_rows,
            lines,
            sums,
            ..
        } = self;
        let (out_w, out_h, tile_w, tile_rows) = (*out_w, *out_h, *tile_w, *tile_rows);
        let channels = transform.channels();
        let (origin, x_step, y_step) = steps(*orientation, out_w, out_h);
        for ty in (y0..y1).step_by(tile_rows) {
            let ty1 = (ty + tile_rows).min(y1);
            for x0 in (0..out_w).step_by(tile_w) {
                let x1 = (x0 + tile_w).min(out_w);
                let n = x1 - x0;
                for y in ty..ty1 {
                    let mut src: [&[u8]; 4] = [&[]; 4];
                    for (s, (c, line)) in src.iter_mut().zip(comps.iter().zip(lines.iter_mut())) {
                        *s = upsampled(c, line, sums, y, x0, x1);
                    }
                    convert(*transform, &src, &mut tile[(y - ty) * n * channels..][..n * channels]);
                }
                let len = (ty1 - ty) * n * channels;
                // SAFETY: the loop above converted rows `ty..ty1` of the tile into its first `len` bytes.
                #[allow(unsafe_code)]
                let px = unsafe { core::slice::from_raw_parts(tile.as_ptr().cast::<u8>(), len) };
                let first = origin + x0 as isize * x_step + ty as isize * y_step;
                match channels {
                    3 => place::<3>(px, n, out, first, x_step, y_step),
                    1 => place::<1>(px, n, out, first, x_step, y_step),
                    _ => place::<4>(px, n, out, first, x_step, y_step),
                }
            }
        }
    }

    /// Converts row `y` straight into its place in the frame: upright, or turned upside down by a vertical flip.
    fn convert_row(&mut self, y: usize) {
        let Pipeline {
            comps,
            transform,
            out_w,
            out_h,
            out,
            orientation,
            lines,
            sums,
            ..
        } = self;
        let out_w = *out_w;
        let mut src: [&[u8]; 4] = [&[]; 4];
        for (s, (c, line)) in src.iter_mut().zip(comps.iter().zip(lines.iter_mut())) {
            *s = upsampled(c, line, sums, y, 0, out_w);
        }
        let row_len = out_w * transform.channels();
        if *orientation == Orientation::Upright {
            // Rows arrive in order, so each is converted straight into the frame's unused capacity: zeroing the frame
            // up front, or each row before it is written, is a second pass over memory the conversion overwrites.
            out.resize(out.len().min(y * row_len), 0);
            out.reserve(row_len);
            convert(*transform, &src, &mut out.spare_capacity_mut()[..row_len]);
            // SAFETY: the conversion wrote all `row_len` bytes past the old length, within the capacity reserved.
            #[allow(unsafe_code)]
            unsafe {
                out.set_len(out.len() + row_len)
            };
        } else {
            let row = &mut out[(*out_h - 1 - y) * row_len..][..row_len];
            // SAFETY: `MaybeUninit<u8>` has the layout of `u8`, and the conversion writes only initialised bytes.
            #[allow(unsafe_code)]
            let row = unsafe { &mut *(core::ptr::from_mut(row) as *mut [MaybeUninit<u8>]) };
            convert(*transform, &src, row);
        }
    }
}

/// Columns `x0..x1` of upsampled row `y` of component `c`: read from its ring, or upsampled into `line`.
fn upsampled<'a>(c: &'a PComp, line: &'a mut [u8], sums: &mut [u16], y: usize, x0: usize, x1: usize) -> &'a [u8] {
    let near = y >> 1;
    let far = if y & 1 == 0 {
        near.saturating_sub(1)
    } else {
        (near + 1).min(c.h - 1)
    };
    let n = x1 - x0;
    match c.up {
        Up::Copy => &c.row(y)[x0..x1],
        Up::V2 => {
            upsample::v2(&c.row(near)[x0..x1], &c.row(far)[x0..x1], &mut line[..n]);
            &line[..n]
        }
        Up::H2V1 | Up::H2V2 => {
            // The triangle filter reads one neighbour on each side, so the input runs one sample past the tile on each
            // side; the outputs at those extra samples are dropped, and at the image's edges the filter's edge rule
            // applies as it does to a whole row.
            let (i0, i1) = (x0 / 2, x1.div_ceil(2));
            let (s, e) = (i0.saturating_sub(1), (i1 + 1).min(c.w));
            if let Up::H2V1 = c.up {
                upsample::h2v1(&c.row(y)[s..e], sums, line);
            } else {
                upsample::h2v2(&c.row(near)[s..e], &c.row(far)[s..e], sums, line);
            }
            &line[x0 - 2 * s..][..n]
        }
        Up::Replicate { hf, vf } => {
            let (i0, i1) = (x0 / hf, x1.div_ceil(hf).min(c.w));
            upsample::replicate(&c.row(y / vf)[i0..i1], hf, &mut line[..(i1 - i0) * hf]);
            &line[x0 - i0 * hf..][..n]
        }
    }
}

fn convert(transform: Transform, src: &[&[u8]; 4], dst: &mut [MaybeUninit<u8>]) {
    match transform {
        Transform::Gray => {
            dst.write_copy_of_slice(src[0]);
        }
        Transform::YCbCr => color::ycbcr_row(src[0], src[1], src[2], dst),
        Transform::Rgb => color::rgb_row(src[0], src[1], src[2], dst),
        Transform::Cmyk => color::cmyk_row(src[0], src[1], src[2], src[3], dst),
        Transform::Ycck => color::ycck_row(src[0], src[1], src[2], src[3], dst),
    }
}

/// Where `orientation` puts decoded pixel (x, y) of a `w`×`h` frame, with the same mapping as
/// `fileid_image::Image::oriented`: output pixel `origin + x * x_step + y * y_step`.
fn steps(orientation: Orientation, w: usize, h: usize) -> (isize, isize, isize) {
    let (w, h) = (w as isize, h as isize);
    match orientation {
        Orientation::Upright => (0, 1, w),
        Orientation::FlipHorizontal => (w - 1, -1, w),
        Orientation::FlipVertical => ((h - 1) * w, 1, -w),
        Orientation::Rotate180 => ((h - 1) * w + w - 1, -1, -w),
        Orientation::Rotate90 => (h - 1, h, -1),
        Orientation::Rotate270 => ((w - 1) * h, -h, 1),
        Orientation::Rotate90FlipH => (0, h, 1),
        Orientation::Rotate270FlipH => ((w - 1) * h + h - 1, -h, -1),
    }
}

/// Copies a tile of rows of `n` pixels, whose first pixel goes to output pixel `first`, to its oriented place.
fn place<const C: usize>(px: &[u8], n: usize, out: &mut [u8], first: isize, x_step: isize, y_step: isize) {
    let px = px.as_chunks::<C>().0;
    let out = out.as_chunks_mut::<C>().0;
    if y_step.abs() == 1 {
        // Turned: each column of the tile is one run of an output row.
        let m = px.len() / n;
        for x in 0..n {
            let at = first + x as isize * x_step;
            let column = px[x..].iter().step_by(n);
            if y_step > 0 {
                for (d, s) in out[at as usize..][..m].iter_mut().zip(column) {
                    *d = *s;
                }
            } else {
                for (d, s) in out[(at + 1) as usize - m..][..m].iter_mut().rev().zip(column) {
                    *d = *s;
                }
            }
        }
    } else {
        for (r, row) in px.chunks_exact(n).enumerate() {
            let at = first + r as isize * y_step;
            if x_step > 0 {
                out[at as usize..][..n].copy_from_slice(row);
            } else {
                for (d, s) in out[(at + 1) as usize - n..][..n].iter_mut().rev().zip(row) {
                    *d = *s;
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
