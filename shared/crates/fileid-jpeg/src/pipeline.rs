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

/// Where the pipeline's pixels go: at most `max_bytes` of them, turned by `orientation`. With `samples`, only the
/// pixels at columns `.0` of rows `.1` of the turned frame are kept, row by row, and no frame is built.
pub struct Output<'a> {
    pub max_bytes: usize,
    pub orientation: Orientation,
    pub samples: Option<(&'a [u32], &'a [u32])>,
}

/// The stored pixels a sample grid reads, in the order rows arrive: stored row, stored column, slot in the output.
/// `strips` marks the MCU rows those rows are converted from: their own and, for chroma upsampling, the ones on
/// either side. The others need no transform.
struct SamplePlan {
    points: Vec<(usize, usize, usize)>,
    next: usize,
    strips: Vec<bool>,
}

/// Widest tile of a turned or mirrored strip, in pixels: a multiple of the colour kernel's 16 pixels.
const TILE: usize = 384;

pub struct Pipeline {
    pub comps: Vec<PComp>,
    transform: Transform,
    pub out_w: usize,
    pub out_h: usize,
    out: Vec<u8>,
    orientation: Orientation,
    /// Converted pixels of one tile, `tile_rows()` rows of at most `tile_w`, on their way to their oriented place.
    /// With no tiles it holds the one row a quarter turn places at a time, and is empty when rows are converted
    /// straight into the frame.
    tile: Vec<MaybeUninit<u8>>,
    // The two counters are `u32` (JPEG sides are 16-bit) so that the pipeline keeps the size it had before tiles:
    // a larger one shifted the decoder's hot loop and cost upright decodes about 1% of cycles at quarter scale.
    tile_w: u32,
    /// Rows already in their oriented place.
    placed: u32,
    lines: Vec<Vec<u8>>,
    sums: Vec<u16>,
    strip_out_rows: usize,
    mcu_rows: usize,
    samples: Option<Box<SamplePlan>>,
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
            samples,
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
        // each output row at once instead of one; a tile holds no more than the one converted row it replaces. Strips
        // of one or two rows (eighth scale, or quarter scale with no vertical subsampling) stay rows.
        let (tile_w, tile_rows) = match orientation {
            _ if samples.is_some() => (out_w, 0),
            Orientation::Upright | Orientation::FlipVertical => (out_w, 0),
            Orientation::FlipHorizontal | Orientation::Rotate180 => (TILE.min(out_w), 1),
            _ => match TILE.min(out_w / strip_out_rows) / 16 * 16 {
                tile_w if tile_w > 0 && strip_out_rows.is_multiple_of(4) => (tile_w, strip_out_rows),
                _ => (out_w, 0),
            },
        };
        if tile_rows > 0 {
            line_len = tile_w;
        }
        if let Some((xs, ys)) = samples {
            let mut plan = sample_plan(orientation, out_w, out_h, xs, ys)?;
            plan.strips = vec![false; mcu_rows];
            for &(y, ..) in &plan.points {
                let strip = y / strip_out_rows;
                plan.strips[strip.saturating_sub(1)..(strip + 2).min(mcu_rows)].fill(true);
            }
            return Ok(Self {
                comps,
                transform,
                out_w,
                out_h,
                out: vec![0; xs.len() * ys.len() * channels],
                orientation,
                tile: vec![MaybeUninit::uninit(); out_w * channels],
                tile_w: tile_w as u32,
                placed: 0,
                lines: (0..geometry.len()).map(|_| vec![0; line_len + 32]).collect(),
                sums: vec![0; line_len + 40],
                strip_out_rows,
                mcu_rows,
                samples: Some(Box::new(plan)),
            });
        }
        Ok(Self {
            comps,
            transform,
            out_w,
            out_h,
            out: {
                let mut out = Vec::<u8>::with_capacity(frame_capacity(total));
                // Turned rows placed one at a time land all over the frame; clearing it first faults its pages in order,
                // which is faster than faulting each in where a row's pixels first land. Tiles, and rows that stay rows,
                // write every byte of the frame without it.
                if orientation.swaps_axes() && tile_rows == 0 {
                    // SAFETY: the capacity holds at least `total` bytes.
                    #[allow(unsafe_code)]
                    unsafe {
                        out.as_mut_ptr().write_bytes(0, total)
                    };
                }
                out
            },
            orientation,
            tile: vec![MaybeUninit::uninit(); tile_w * tile_rows.max(usize::from(orientation.swaps_axes())) * channels],
            tile_w: tile_w as u32,
            placed: 0,
            lines: (0..geometry.len()).map(|_| vec![0; line_len + 32]).collect(),
            sums: vec![0; line_len + 40],
            strip_out_rows,
            mcu_rows,
            samples: None,
        })
    }

    /// Whether MCU row `mcu_row` can be left untransformed: no sampled pixel is converted from it.
    #[inline]
    pub fn skips_strip(&self, mcu_row: usize) -> bool {
        self.samples.as_deref().is_some_and(|plan| !plan.strips[mcu_row])
    }

    pub fn sampled(&self) -> bool {
        self.samples.is_some()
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

    fn total(&self) -> usize {
        self.out_w * self.out_h * self.transform.channels()
    }

    /// Rows per tile: 0 when rows are converted one at a time.
    fn tile_rows(&self) -> usize {
        match self.orientation {
            Orientation::Upright | Orientation::FlipVertical => 0,
            Orientation::FlipHorizontal | Orientation::Rotate180 => 1,
            _ if (self.tile_w as usize) < self.out_w => self.strip_out_rows,
            _ => 0,
        }
    }

    pub fn into_output(mut self) -> Vec<u8> {
        if self.samples.is_some() {
            return self.out;
        }
        let total = self.total();
        if self.orientation == Orientation::Upright {
            self.out.resize(total, 0);
            return self.out;
        }
        if (self.placed as usize) < self.out_h {
            self.zero_missing_rows();
        }
        // SAFETY: rows `0..out_h` were each placed once, and an orientation maps them onto every byte of the frame.
        #[allow(unsafe_code)]
        unsafe {
            self.out.set_len(total)
        };
        self.out
    }

    /// Writes zeros where the rows that never arrived (a truncated file) belong, so every byte of the frame is written.
    #[cold]
    #[inline(never)]
    fn zero_missing_rows(&mut self) {
        let channels = self.transform.channels();
        let (origin, x_step, y_step) = steps(self.orientation, self.out_w, self.out_h);
        let zeros = vec![0; self.out_w * channels];
        let total = self.total();
        let frame = &mut self.out.spare_capacity_mut()[..total];
        for y in self.placed as usize..self.out_h {
            place(
                channels,
                &zeros,
                self.out_w,
                frame,
                origin + y as isize * y_step,
                x_step,
                y_step,
            );
        }
    }

    fn emit(&mut self, mcu_row: usize) {
        let y0 = mcu_row * self.strip_out_rows;
        let y1 = ((mcu_row + 1) * self.strip_out_rows).min(self.out_h);
        let tile_rows = self.tile_rows();
        let total = self.total();
        if tile_rows == 0 {
            for y in y0..y1 {
                self.convert_row(y);
            }
            self.placed = y1 as u32;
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
            placed,
            lines,
            sums,
            ..
        } = self;
        let (out_w, out_h, tile_w) = (*out_w, *out_h, *tile_w as usize);
        let channels = transform.channels();
        let (origin, x_step, y_step) = steps(*orientation, out_w, out_h);
        *placed = y1 as u32;
        let out = &mut out.spare_capacity_mut()[..total];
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
                place(channels, px, n, out, first, x_step, y_step);
            }
        }
    }

    /// `finish_strip` of a sampled decode: the strips it completes are only sampled.
    #[cold]
    #[inline(never)]
    pub fn finish_sampled_strip(&mut self, mcu_row: usize) {
        let done = if mcu_row + 1 == self.mcu_rows {
            mcu_row + 1
        } else {
            mcu_row
        };
        self.emit_samples((done * self.strip_out_rows).min(self.out_h));
    }

    /// Converts each stored row below `y1` that the sample grid reads, and copies the sampled pixels out of it. Rows
    /// nothing samples are never upsampled or converted. A row's pixels are those its tile conversion gives.
    fn emit_samples(&mut self, y1: usize) {
        let Pipeline {
            comps,
            transform,
            out_w,
            out,
            tile,
            placed,
            lines,
            sums,
            samples,
            ..
        } = self;
        *placed = y1 as u32;
        let Some(plan) = samples.as_deref_mut() else {
            return;
        };
        let channels = transform.channels();
        let row_len = *out_w * channels;
        let mut converted = None;
        while let Some(&(y, x, slot)) = plan.points.get(plan.next) {
            if y >= y1 {
                break;
            }
            if converted != Some(y) {
                let mut src: [&[u8]; 4] = [&[]; 4];
                for (s, (c, line)) in src.iter_mut().zip(comps.iter().zip(lines.iter_mut())) {
                    *s = upsampled(c, line, sums, y, 0, *out_w);
                }
                convert(*transform, &src, &mut tile[..row_len]);
                converted = Some(y);
            }
            // SAFETY: the conversion above wrote all `row_len` bytes of the tile.
            #[allow(unsafe_code)]
            let row = unsafe { core::slice::from_raw_parts(tile.as_ptr().cast::<u8>(), row_len) };
            out[slot * channels..][..channels].copy_from_slice(&row[x * channels..][..channels]);
            plan.next += 1;
        }
    }

    /// Converts row `y` straight into its place in the frame (upright, or upside down for a vertical flip), or into
    /// `tile` and from there to the column a quarter turn puts it in.
    fn convert_row(&mut self, y: usize) {
        let total = self.total();
        let Pipeline {
            comps,
            transform,
            out_w,
            out_h,
            out,
            orientation,
            tile,
            lines,
            sums,
            ..
        } = self;
        let out_w = *out_w;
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
        let channels = transform.channels();
        let row_len = out_w * channels;
        let dst = match orientation {
            Orientation::Upright => {
                // Rows arrive in order, so each is converted straight into the frame's unused capacity: zeroing the
                // frame up front, or each row before it is written, is a second pass over memory the conversion
                // overwrites.
                out.resize(out.len().min(y * row_len), 0);
                out.reserve(row_len);
                &mut out.spare_capacity_mut()[..row_len]
            }
            Orientation::FlipVertical => &mut out.spare_capacity_mut()[(*out_h - 1 - y) * row_len..][..row_len],
            _ => &mut tile[..row_len],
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
        match orientation {
            Orientation::Upright => {
                // SAFETY: the conversion wrote all `row_len` bytes past the old length, within the capacity reserved.
                #[allow(unsafe_code)]
                unsafe {
                    out.set_len(out.len() + row_len)
                };
            }
            Orientation::FlipVertical => {}
            _ => {
                // SAFETY: the conversion wrote every byte of the row.
                #[allow(unsafe_code)]
                let row = unsafe { core::slice::from_raw_parts(tile.as_ptr().cast::<u8>(), row_len) };
                let (origin, x_step, y_step) = steps(*orientation, out_w, *out_h);
                let frame = &mut out.spare_capacity_mut()[..total];
                let first = origin + y as isize * y_step;
                place(channels, row, out_w, frame, first, x_step, y_step);
            }
        }
    }
}

/// Columns `x0..x1` of upsampled row `y` of component `c`: read from its ring, or upsampled into `line`.
#[inline(never)]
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

#[inline(never)]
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

/// The stored pixel behind each point of the turned frame's grid (columns `xs` of rows `ys`), sorted by stored row: the
/// inverse of `steps`. A point outside the turned `w`×`h` frame is an error.
fn sample_plan(orientation: Orientation, w: usize, h: usize, xs: &[u32], ys: &[u32]) -> Result<SamplePlan> {
    let (ow, oh) = if orientation.swaps_axes() { (h, w) } else { (w, h) };
    if xs.iter().any(|&x| x as usize >= ow) || ys.iter().any(|&y| y as usize >= oh) {
        return Err(Error::Unsupported("sample outside the image"));
    }
    let mut grid = Vec::with_capacity(xs.len() * ys.len());
    for (j, &oy) in ys.iter().enumerate() {
        for (i, &ox) in xs.iter().enumerate() {
            let (ox, oy) = (ox as usize, oy as usize);
            let (x, y) = match orientation {
                Orientation::Upright => (ox, oy),
                Orientation::FlipHorizontal => (w - 1 - ox, oy),
                Orientation::FlipVertical => (ox, h - 1 - oy),
                Orientation::Rotate180 => (w - 1 - ox, h - 1 - oy),
                Orientation::Rotate90 => (oy, h - 1 - ox),
                Orientation::Rotate270 => (w - 1 - oy, ox),
                Orientation::Rotate90FlipH => (oy, ox),
                Orientation::Rotate270FlipH => (w - 1 - oy, h - 1 - ox),
            };
            grid.push((y, x, j * xs.len() + i));
        }
    }
    // A counting sort by row: it needs no comparison sort in the binary, and the order within a row does not matter.
    let mut at = vec![0usize; h + 1];
    for &(y, ..) in &grid {
        at[y + 1] += 1;
    }
    for y in 1..=h {
        at[y] += at[y - 1];
    }
    let mut points = vec![(0, 0, 0); grid.len()];
    for point in grid {
        points[at[point.0]] = point;
        at[point.0] += 1;
    }
    Ok(SamplePlan {
        points,
        next: 0,
        strips: Vec::new(),
    })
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

/// Copies a tile of rows of `n` pixels of `c` bytes, whose first pixel goes to output pixel `first`, to its oriented
/// place.
fn place(c: usize, px: &[u8], n: usize, out: &mut [MaybeUninit<u8>], first: isize, x_step: isize, y_step: isize) {
    #[cfg(target_arch = "aarch64")]
    let done = if c == 3 {
        neon::place_rgb(px, n, out, first, x_step, y_step)
    } else {
        0
    };
    #[cfg(not(target_arch = "aarch64"))]
    let done = if c == 3 {
        place_columns::<3>(px, n, out, first, x_step, y_step)
    } else {
        0
    };
    // What the vector code leaves (the last columns, grey and CMYK, missing rows), a row at a time.
    for (r, row) in px.chunks_exact(n * c).enumerate() {
        let start = first + r as isize * y_step;
        for (x, pixel) in row.chunks_exact(c).enumerate().skip(done) {
            let at = (start + x as isize * x_step) as usize * c;
            out[at..at + c].write_copy_of_slice(pixel);
        }
    }
}

/// `place` for the targets without vector code: a turned tile's columns are each one run of an output row. Returns how
/// many leading columns it placed.
#[cfg(not(target_arch = "aarch64"))]
fn place_columns<const C: usize>(
    px: &[u8],
    n: usize,
    out: &mut [MaybeUninit<u8>],
    first: isize,
    x_step: isize,
    y_step: isize,
) -> usize {
    if y_step.abs() != 1 {
        return 0;
    }
    let px = px.as_chunks::<C>().0;
    let out = out.as_chunks_mut::<C>().0;
    let m = px.len() / n;
    for x in 0..n {
        let at = first + x as isize * x_step;
        let column = px[x..].iter().step_by(n);
        if y_step > 0 {
            for (d, s) in out[at as usize..][..m].iter_mut().zip(column) {
                *d = s.map(MaybeUninit::new);
            }
        } else {
            for (d, s) in out[(at + 1) as usize - m..][..m].iter_mut().rev().zip(column) {
                *d = s.map(MaybeUninit::new);
            }
        }
    }
    n
}

#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code)]
mod neon {
    use core::arch::aarch64::*;
    use core::mem::MaybeUninit;

    /// The panic for pixels that would land outside the frame, which the callers' arithmetic rules out. One shared
    /// message keeps the bounds checks small.
    #[cold]
    #[inline(never)]
    fn outside() -> ! {
        panic!("pixels outside the frame")
    }

    /// Transposes an 8x8 block of bytes: lane `k` of row `r` becomes lane `r` of row `k`.
    #[inline(always)]
    fn transpose(a: [uint8x8_t; 8]) -> [uint8x8_t; 8] {
        // SAFETY: NEON is baseline on aarch64; these are register operations.
        unsafe {
            let p = |i: usize| (vtrn1_u8(a[i], a[i + 1]), vtrn2_u8(a[i], a[i + 1]));
            let ((p0, p1), (p2, p3), (p4, p5), (p6, p7)) = (p(0), p(2), p(4), p(6));
            let h = vreinterpret_u16_u8;
            let (q0, q2) = (vtrn1_u16(h(p0), h(p2)), vtrn2_u16(h(p0), h(p2)));
            let (q1, q3) = (vtrn1_u16(h(p1), h(p3)), vtrn2_u16(h(p1), h(p3)));
            let (q4, q6) = (vtrn1_u16(h(p4), h(p6)), vtrn2_u16(h(p4), h(p6)));
            let (q5, q7) = (vtrn1_u16(h(p5), h(p7)), vtrn2_u16(h(p5), h(p7)));
            let w = vreinterpret_u32_u16;
            let b = |x: uint32x2_t| vreinterpret_u8_u32(x);
            [
                b(vtrn1_u32(w(q0), w(q4))),
                b(vtrn1_u32(w(q1), w(q5))),
                b(vtrn1_u32(w(q2), w(q6))),
                b(vtrn1_u32(w(q3), w(q7))),
                b(vtrn2_u32(w(q0), w(q4))),
                b(vtrn2_u32(w(q1), w(q5))),
                b(vtrn2_u32(w(q2), w(q6))),
                b(vtrn2_u32(w(q3), w(q7))),
            ]
        }
    }

    /// `place` for RGB pixels. Returns how many leading columns of each row it placed.
    pub fn place_rgb(
        px: &[u8],
        n: usize,
        out: &mut [MaybeUninit<u8>],
        first: isize,
        x_step: isize,
        y_step: isize,
    ) -> usize {
        let m = px.len() / 3 / n;
        if y_step.abs() == 1 {
            // Turned: each column of the tile is one run of an output row.
            match m {
                1 => scatter_rgb(px, out, first, x_step),
                _ if m.is_multiple_of(4) => turn_rgb(px, n, m, out, first, x_step, y_step),
                _ => 0,
            }
        } else if x_step < 0 {
            let mut done = 0;
            for (r, row) in px.chunks_exact(n * 3).enumerate() {
                let at = first + r as isize * y_step;
                done = reverse_rgb(row, &mut out[((at + 1) as usize - n) * 3..][..n * 3]);
            }
            done
        } else {
            0
        }
    }

    /// `place` for a turned tile of RGB pixels, `m` rows (a multiple of 4) of `n`, in blocks of 8 pixels by 8 or 4
    /// rows. Returns how many leading columns it placed.
    pub fn turn_rgb(
        px: &[u8],
        n: usize,
        m: usize,
        out: &mut [MaybeUninit<u8>],
        first: isize,
        x_step: isize,
        y_step: isize,
    ) -> usize {
        if px.len() < m * n * 3 {
            outside()
        }
        // A run that goes up the output row takes the tile's rows in reverse.
        let up = y_step < 0;
        let done = n / 8 * 8;
        for x in (0..done).step_by(8) {
            if !m.is_multiple_of(8) {
                let (p, step) = columns(out, first, x, m - 4, 4, x_step, y_step);
                let row = |r: usize| m - 4 + if up { 3 - r } else { r };
                // SAFETY: rows `m - 4..m` and columns `x..x + 8` lie inside `px`, whose length was asserted.
                let rows = core::array::from_fn(|r| unsafe { vld3_u8(px.as_ptr().add((row(r) * n + x) * 3)) });
                // SAFETY: `columns` checked that all 8 runs of 4 pixels from `p` lie inside `out`.
                unsafe { turn_8x4(rows, p, step) };
            }
            for r0 in (0..m / 8 * 8).step_by(8) {
                let (p, step) = columns(out, first, x, r0, 8, x_step, y_step);
                let row = |r: usize| r0 + if up { 7 - r } else { r };
                // SAFETY: as above, for rows `r0..r0 + 8`.
                let rows: [uint8x8x3_t; 8] =
                    core::array::from_fn(|r| unsafe { vld3_u8(px.as_ptr().add((row(r) * n + x) * 3)) });
                let red = transpose(core::array::from_fn(|r| rows[r].0));
                let green = transpose(core::array::from_fn(|r| rows[r].1));
                let blue = transpose(core::array::from_fn(|r| rows[r].2));
                for k in 0..8 {
                    // SAFETY: NEON is baseline on aarch64; `columns` checked that run `k` lies inside `out`.
                    unsafe { vst3_u8(p.offset(k as isize * step), uint8x8x3_t(red[k], green[k], blue[k])) };
                }
            }
        }
        done
    }

    /// Where the runs of rows `r0..r0 + len` of columns `x..x + 8` of a turned tile go: a pointer to the lowest byte of
    /// column `x`'s run and the byte step to the next column's. Panics unless every run lies inside `out`.
    fn columns(
        out: &mut [MaybeUninit<u8>],
        first: isize,
        x: usize,
        r0: usize,
        len: usize,
        x_step: isize,
        y_step: isize,
    ) -> (*mut u8, isize) {
        // A run that goes up the output row starts at its last row.
        let back = if y_step > 0 { 0 } else { len as isize - 1 };
        let low = first + x as isize * x_step + r0 as isize * y_step - back;
        let high = low + 7 * x_step;
        if low.min(high) < 0 || (low.max(high) as usize + len) * 3 > out.len() {
            outside()
        }
        (out.as_mut_ptr().cast::<u8>().wrapping_offset(low * 3), x_step * 3)
    }

    /// Stores 4 rows of 8 RGB pixels as 8 runs of 4 pixels, `step` bytes apart from `p`.
    ///
    /// # Safety
    /// Every run of 12 bytes lies inside one allocation.
    #[inline(always)]
    unsafe fn turn_8x4(rows: [uint8x8x3_t; 4], p: *mut u8, step: isize) {
        // Byte `i` of a column pair's table is red, green, then blue of lane `i % 8`; lanes 0-3 are rows 0-3 of column
        // k and lanes 4-7 those of column k + 4.
        const ORDER: [[u8; 16]; 2] = [
            [0, 8, 16, 1, 9, 17, 2, 10, 18, 3, 11, 19, 0, 0, 0, 0],
            [4, 12, 20, 5, 13, 21, 6, 14, 22, 7, 15, 23, 0, 0, 0, 0],
        ];
        // SAFETY: NEON is baseline on aarch64; the caller vouches for the stores.
        unsafe {
            // Two rounds of an 8x8 transpose leave rows 0-3 of columns k and k + 4 in pair k.
            let pairs = |c: [uint8x8_t; 4]| {
                let (p0, p1) = (vtrn1_u8(c[0], c[1]), vtrn2_u8(c[0], c[1]));
                let (p2, p3) = (vtrn1_u8(c[2], c[3]), vtrn2_u8(c[2], c[3]));
                let h = vreinterpret_u16_u8;
                let b = vreinterpret_u8_u16;
                [
                    b(vtrn1_u16(h(p0), h(p2))),
                    b(vtrn1_u16(h(p1), h(p3))),
                    b(vtrn2_u16(h(p0), h(p2))),
                    b(vtrn2_u16(h(p1), h(p3))),
                ]
            };
            let red = pairs(core::array::from_fn(|r| rows[r].0));
            let green = pairs(core::array::from_fn(|r| rows[r].1));
            let blue = pairs(core::array::from_fn(|r| rows[r].2));
            for k in 0..4 {
                let table = uint8x16x2_t(vcombine_u8(red[k], green[k]), vcombine_u8(blue[k], vdup_n_u8(0)));
                for (half, idx) in ORDER.iter().enumerate() {
                    let v = vqtbl2q_u8(table, vld1q_u8(idx.as_ptr()));
                    let dst = p.offset((k + 4 * half) as isize * step);
                    vst1_u8(dst, vget_low_u8(v));
                    dst.add(8)
                        .cast::<u32>()
                        .write_unaligned(vgetq_lane_u32::<2>(vreinterpretq_u32_u8(v)));
                }
            }
        }
    }

    /// `place` for one turned row of RGB pixels: pixel `x` goes to output pixel `first + x * x_step`. Returns how many
    /// leading pixels it placed.
    pub fn scatter_rgb(px: &[u8], out: &mut [MaybeUninit<u8>], first: isize, x_step: isize) -> usize {
        let done = px.len() / 3 / 8 * 8;
        if done == 0 {
            return 0;
        }
        let last = first + (done as isize - 1) * x_step;
        if first.min(last) < 0 || (first.max(last) as usize + 1) * 3 > out.len() {
            outside()
        }
        let step = x_step * 3;
        // SAFETY: NEON is baseline on aarch64; each load reads 24 bytes of `px`, and every pixel stored lies between
        // `first` and `last`, which the check keeps inside `out`.
        unsafe {
            for x in (0..done).step_by(8) {
                let v = vld3_u8(px.as_ptr().add(x * 3));
                let p = out.as_mut_ptr().cast::<u8>().offset((first + x as isize * x_step) * 3);
                vst3_lane_u8::<0>(p, v);
                vst3_lane_u8::<1>(p.offset(step), v);
                vst3_lane_u8::<2>(p.offset(2 * step), v);
                vst3_lane_u8::<3>(p.offset(3 * step), v);
                vst3_lane_u8::<4>(p.offset(4 * step), v);
                vst3_lane_u8::<5>(p.offset(5 * step), v);
                vst3_lane_u8::<6>(p.offset(6 * step), v);
                vst3_lane_u8::<7>(p.offset(7 * step), v);
            }
        }
        done
    }

    /// Copies RGB pixels to `out` in reverse order, as `place` does for a mirrored row: the first pixel lands last.
    /// Returns how many leading pixels it copied.
    pub fn reverse_rgb(px: &[u8], out: &mut [MaybeUninit<u8>]) -> usize {
        let n = px.len() / 3;
        let done = n / 16 * 16;
        for x in (0..done).step_by(16) {
            let src = &px[x * 3..][..48];
            let dst = &mut out[(n - x - 16) * 3..][..48];
            // SAFETY: NEON is baseline on aarch64; the load reads the 48 bytes of `src`, the store writes those of `dst`.
            unsafe {
                let v = vld3q_u8(src.as_ptr());
                let flip = |c: uint8x16_t| {
                    let r = vrev64q_u8(c);
                    vextq_u8::<8>(r, r)
                };
                vst3q_u8(dst.as_mut_ptr().cast(), uint8x16x3_t(flip(v.0), flip(v.1), flip(v.2)));
            }
        }
        done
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
            samples: None,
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

    /// Runs a pipeline over strips of noise and returns its output size and frame.
    fn noise_frame(
        width: usize,
        height: usize,
        scale: usize,
        sampling: &[(usize, usize)],
        transform: Transform,
        orientation: Orientation,
    ) -> ((usize, usize), Vec<u8>) {
        let hmax = sampling.iter().map(|s| s.0).max().unwrap();
        let vmax = sampling.iter().map(|s| s.1).max().unwrap();
        let mcu_rows = height.div_ceil(8 * vmax);
        let geometry: Vec<CompGeometry> = sampling
            .iter()
            .map(|&(h, v)| CompGeometry {
                h,
                v,
                blocks_w: width.div_ceil(8 * hmax) * h,
            })
            .collect();
        let output = Output {
            max_bytes: 1 << 30,
            orientation,
            samples: None,
        };
        let mut pipe = Pipeline::new(width, height, scale, &geometry, transform, mcu_rows, output).unwrap();
        let mut seed = 0x9e37_79b9u32;
        for my in 0..mcu_rows {
            for c in &mut pipe.comps {
                for b in c.strip_mut(my) {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    *b = (seed >> 24) as u8;
                }
            }
            pipe.finish_strip(my);
        }
        (pipe.output_size(), pipe.into_output())
    }

    /// Where `fileid_image::Image::oriented` moves pixel (x, y) of a `w`×`h` frame.
    fn turned(x: usize, y: usize, w: usize, h: usize, orientation: Orientation) -> (usize, usize) {
        match orientation {
            Orientation::Upright => (x, y),
            Orientation::FlipHorizontal => (w - 1 - x, y),
            Orientation::FlipVertical => (x, h - 1 - y),
            Orientation::Rotate180 => (w - 1 - x, h - 1 - y),
            Orientation::Rotate90 => (h - 1 - y, x),
            Orientation::Rotate270 => (y, w - 1 - x),
            Orientation::Rotate90FlipH => (y, x),
            Orientation::Rotate270FlipH => (h - 1 - y, w - 1 - x),
        }
    }

    #[test]
    fn tiles_of_every_orientation_match_the_upright_rows_turned() {
        let layouts: [(&[(usize, usize)], Transform); 10] = [
            (&[(1, 1)], Transform::Gray),
            (&[(2, 2), (1, 1), (1, 1)], Transform::YCbCr),
            (&[(2, 1), (1, 1), (1, 1)], Transform::YCbCr),
            (&[(1, 2), (1, 1), (1, 1)], Transform::YCbCr),
            (&[(1, 1), (1, 1), (1, 1)], Transform::Rgb),
            (&[(3, 1), (1, 1), (1, 1)], Transform::YCbCr),
            (&[(4, 2), (1, 1), (2, 2)], Transform::YCbCr),
            (&[(1, 3), (1, 1), (1, 1)], Transform::YCbCr),
            (&[(1, 1), (1, 1), (1, 1), (1, 1)], Transform::Cmyk),
            (&[(2, 2), (1, 1), (1, 1), (2, 2)], Transform::Ycck),
        ];
        let orientations = [
            Orientation::FlipHorizontal,
            Orientation::Rotate180,
            Orientation::FlipVertical,
            Orientation::Rotate90FlipH,
            Orientation::Rotate90,
            Orientation::Rotate270FlipH,
            Orientation::Rotate270,
        ];
        for (sampling, transform) in layouts {
            for (width, height) in [(1, 9), (37, 70), (1700, 41), (1553, 18)] {
                for scale in [1, 2, 4, 8] {
                    let ((w, h), upright) =
                        noise_frame(width, height, scale, sampling, transform, Orientation::Upright);
                    let c = transform.channels();
                    for o in orientations {
                        let ((tw, th), got) = noise_frame(width, height, scale, sampling, transform, o);
                        assert_eq!((tw, th), if o.swaps_axes() { (h, w) } else { (w, h) });
                        let mut want = vec![0; upright.len()];
                        for y in 0..h {
                            for x in 0..w {
                                let (dx, dy) = turned(x, y, w, h, o);
                                want[(dy * tw + dx) * c..][..c].copy_from_slice(&upright[(y * w + x) * c..][..c]);
                            }
                        }
                        assert!(got == want, "{sampling:?} {width}x{height} scale {scale} {o:?}");
                    }
                }
            }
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
