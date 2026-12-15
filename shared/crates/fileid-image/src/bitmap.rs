use crate::{Error, Result};

/// Channel layout of an 8-bit [`Image`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    Gray,
    GrayAlpha,
    Rgb,
    Rgba,
}

impl Layout {
    pub fn channels(self) -> usize {
        match self {
            Layout::Gray => 1,
            Layout::GrayAlpha => 2,
            Layout::Rgb => 3,
            Layout::Rgba => 4,
        }
    }

    pub fn has_alpha(self) -> bool {
        matches!(self, Layout::GrayAlpha | Layout::Rgba)
    }

    pub fn is_gray(self) -> bool {
        matches!(self, Layout::Gray | Layout::GrayAlpha)
    }
}

/// EXIF orientation: the transform that turns the stored pixels upright.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Orientation {
    NoTransforms,
    FlipHorizontal,
    Rotate180,
    FlipVertical,
    Rotate90FlipH,
    Rotate90,
    Rotate270FlipH,
    Rotate270,
}

impl Orientation {
    /// The orientation an EXIF tag value names; `None` for 0 and values above 8.
    pub fn from_exif(value: u8) -> Option<Orientation> {
        Some(match value {
            1 => Orientation::NoTransforms,
            2 => Orientation::FlipHorizontal,
            3 => Orientation::Rotate180,
            4 => Orientation::FlipVertical,
            5 => Orientation::Rotate90FlipH,
            6 => Orientation::Rotate90,
            7 => Orientation::Rotate270FlipH,
            8 => Orientation::Rotate270,
            _ => return None,
        })
    }

    /// Whether this orientation swaps width and height (the quarter-turn transforms).
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH
        )
    }
}

/// An 8-bit image: rows top to bottom, pixels left to right, channels interleaved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    layout: Layout,
    data: Vec<u8>,
}

fn byte_len(width: u32, height: u32, layout: Layout) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(layout.channels())
}

impl Image {
    /// A black (and, with alpha, transparent) image.
    pub fn new(width: u32, height: u32, layout: Layout) -> Image {
        let len = byte_len(width, height, layout).expect("image size overflows usize");
        Image {
            width,
            height,
            layout,
            data: vec![0; len],
        }
    }

    /// Wraps `data`; `None` unless its length is exactly `width * height * channels`.
    pub fn from_raw(width: u32, height: u32, layout: Layout, data: Vec<u8>) -> Option<Image> {
        (byte_len(width, height, layout)? == data.len()).then_some(Image {
            width,
            height,
            layout,
            data,
        })
    }

    pub fn from_pixel(width: u32, height: u32, layout: Layout, pixel: &[u8]) -> Image {
        assert_eq!(pixel.len(), layout.channels(), "pixel does not match the layout");
        let len = byte_len(width, height, layout).expect("image size overflows usize");
        let mut data = Vec::with_capacity(len);
        for _ in 0..len / layout.channels().max(1) {
            data.extend_from_slice(pixel);
        }
        Image {
            width,
            height,
            layout,
            data,
        }
    }

    pub fn from_fn(width: u32, height: u32, layout: Layout, mut f: impl FnMut(u32, u32) -> [u8; 4]) -> Image {
        let channels = layout.channels();
        let len = byte_len(width, height, layout).expect("image size overflows usize");
        let mut data = Vec::with_capacity(len);
        for y in 0..height {
            for x in 0..width {
                data.extend_from_slice(&f(x, y)[..channels]);
            }
        }
        Image {
            width,
            height,
            layout,
            data,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    pub fn into_data(self) -> Vec<u8> {
        self.data
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        assert!(
            x < self.width && y < self.height,
            "pixel ({x}, {y}) is outside the image"
        );
        (y as usize * self.width as usize + x as usize) * self.layout.channels()
    }

    pub fn pixel(&self, x: u32, y: u32) -> &[u8] {
        let at = self.offset(x, y);
        &self.data[at..at + self.layout.channels()]
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, pixel: &[u8]) {
        let at = self.offset(x, y);
        let channels = self.layout.channels();
        self.data[at..at + channels].copy_from_slice(&pixel[..channels]);
    }

    /// Converts the layout as image decoders conventionally do: grey is copied into each colour channel, a missing
    /// alpha becomes opaque, a dropped alpha is discarded without blending, and colour turns grey by Rec. 709 luma.
    pub fn to_layout(&self, layout: Layout) -> Image {
        if layout == self.layout {
            return self.clone();
        }
        Image {
            width: self.width,
            height: self.height,
            layout,
            data: convert(&self.data, self.layout, layout),
        }
    }

    pub fn into_layout(self, layout: Layout) -> Image {
        if layout == self.layout {
            self
        } else {
            self.to_layout(layout)
        }
    }

    pub fn into_rgb(self) -> Vec<u8> {
        self.into_layout(Layout::Rgb).data
    }

    pub fn into_rgba(self) -> Vec<u8> {
        self.into_layout(Layout::Rgba).data
    }

    /// Copies `top` onto this image with its top-left corner at (`x`, `y`), clipped to the image; no blending.
    pub fn overlay(&mut self, top: &Image, x: i64, y: i64) {
        let top = top.to_layout(self.layout);
        let channels = self.layout.channels();
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + i64::from(top.width)).min(i64::from(self.width));
        let y1 = (y + i64::from(top.height)).min(i64::from(self.height));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let span = (x1 - x0) as usize * channels;
        for row in y0..y1 {
            let source = ((row - y) as usize * top.width as usize + (x0 - x) as usize) * channels;
            let target = (row as usize * self.width as usize + x0 as usize) * channels;
            self.data[target..target + span].copy_from_slice(&top.data[source..source + span]);
        }
    }

    /// Applies an EXIF orientation; quarter turns swap width and height.
    pub fn oriented(self, orientation: Orientation) -> Image {
        match orientation {
            Orientation::NoTransforms => self,
            Orientation::FlipHorizontal => self.flip_horizontal(),
            Orientation::FlipVertical => self.flip_vertical(),
            Orientation::Rotate180 => self.flip_horizontal().flip_vertical(),
            Orientation::Rotate90 => self.quarter_turn(true, false),
            Orientation::Rotate270 => self.quarter_turn(false, true),
            Orientation::Rotate90FlipH => self.quarter_turn(false, false),
            Orientation::Rotate270FlipH => self.quarter_turn(true, true),
        }
    }

    fn flip_horizontal(mut self) -> Image {
        let stride = self.width as usize * self.layout.channels();
        if stride == 0 {
            return self;
        }
        match self.layout {
            Layout::Gray => flip_rows::<1>(&mut self.data, stride),
            Layout::GrayAlpha => flip_rows::<2>(&mut self.data, stride),
            Layout::Rgb => flip_rows::<3>(&mut self.data, stride),
            Layout::Rgba => flip_rows::<4>(&mut self.data, stride),
        }
        self
    }

    fn flip_vertical(mut self) -> Image {
        let stride = self.width as usize * self.layout.channels();
        let height = self.height as usize;
        for y in 0..height / 2 {
            let (top, bottom) = self.data.split_at_mut((height - 1 - y) * stride);
            top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
        }
        self
    }

    /// Swaps the axes: source pixel (x, y) lands on output row x (or `width - 1 - x` with `flip_rows`) at column y (or `height - 1 - y` with `flip_columns`).
    fn quarter_turn(self, flip_columns: bool, flip_rows: bool) -> Image {
        let (w, h) = (self.width as usize, self.height as usize);
        let data = match self.layout {
            Layout::Gray => turn::<1>(&self.data, w, h, flip_columns, flip_rows),
            Layout::GrayAlpha => turn::<2>(&self.data, w, h, flip_columns, flip_rows),
            Layout::Rgb => turn::<3>(&self.data, w, h, flip_columns, flip_rows),
            Layout::Rgba => turn::<4>(&self.data, w, h, flip_columns, flip_rows),
        };
        Image {
            width: self.height,
            height: self.width,
            layout: self.layout,
            data,
        }
    }

    pub(crate) fn check_encodable(&self) -> Result<()> {
        if self.width == 0 || self.height == 0 {
            return Err(Error::Invalid("image has no pixels"));
        }
        Ok(())
    }

    /// [`crate::encode`]'s bytes written to `writer`. PNG and TIFF go out as they are made, so a large frame's encoded
    /// copy is never held whole; a failed write leaves a partial file.
    pub fn write_to<W: std::io::Write>(&self, writer: &mut W, format: crate::Format) -> Result<()> {
        match format {
            crate::Format::Png => crate::png::write(self, writer)?,
            crate::Format::Tiff => crate::tiff::write(self, writer)?,
            _ => writer.write_all(&crate::encode(self, format)?)?,
        }
        Ok(())
    }

    pub fn save_with_format(&self, path: impl AsRef<std::path::Path>, format: crate::Format) -> Result<()> {
        let bytes = crate::encode(self, format)?;
        std::fs::write(path.as_ref(), bytes)?;
        Ok(())
    }

    pub fn save(&self, path: impl AsRef<std::path::Path>) -> Result<()> {
        let path = path.as_ref();
        let format = crate::Format::from_path(path).ok_or(Error::Unsupported("unknown image extension"))?;
        self.save_with_format(path, format)
    }
}

fn flip_rows<const C: usize>(data: &mut [u8], stride: usize) {
    for row in data.chunks_exact_mut(stride) {
        let (pixels, _) = row.as_chunks_mut::<C>();
        pixels.reverse();
    }
}

/// Walks bands of eight source rows so each output row gets eight pixels per write, and a column tile keeps those output rows in cache.
fn turn<const C: usize>(src: &[u8], w: usize, h: usize, flip_columns: bool, flip_rows: bool) -> Vec<u8> {
    const BAND: usize = 8;
    const COLUMNS: usize = 256;
    let mut out = vec![0u8; src.len()];
    let (src, _) = src.as_chunks::<C>();
    let (dst, _) = out.as_chunks_mut::<C>();
    if src.len() < w * h {
        return out;
    }
    for x0 in (0..w).step_by(COLUMNS) {
        let x1 = (x0 + COLUMNS).min(w);
        let mut y0 = 0;
        while y0 < h {
            let n = BAND.min(h - y0);
            let rows: [&[[u8; C]]; BAND] = std::array::from_fn(|i| {
                let y = y0 + i.min(n - 1);
                &src[y * w + x0..y * w + x1]
            });
            for x in x0..x1 {
                let row = if flip_rows { w - 1 - x } else { x };
                let out_row = &mut dst[row * h..(row + 1) * h];
                let at = x - x0;
                if flip_columns {
                    let segment = &mut out_row[h - y0 - n..h - y0];
                    for (i, pixel) in segment.iter_mut().rev().enumerate() {
                        *pixel = rows[i][at];
                    }
                } else {
                    let segment = &mut out_row[y0..y0 + n];
                    for (i, pixel) in segment.iter_mut().enumerate() {
                        *pixel = rows[i][at];
                    }
                }
            }
            y0 += n;
        }
    }
    out
}

/// 16-bit sample to 8 bits, rounded: `round(v * 255 / 65535)`.
#[inline]
pub(crate) fn narrow16(v: u16) -> u8 {
    ((u32::from(v) + 128) / 257) as u8
}

#[inline]
fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((2126 * u32::from(r) + 7152 * u32::from(g) + 722 * u32::from(b)) / 10000) as u8
}

fn convert(data: &[u8], from: Layout, to: Layout) -> Vec<u8> {
    let pixels = data.len() / from.channels();
    let mut out = Vec::with_capacity(pixels * to.channels());
    match (from, to) {
        (Layout::Gray, Layout::Rgb) => {
            for &l in data {
                out.extend_from_slice(&[l, l, l]);
            }
        }
        (Layout::Gray, Layout::Rgba) => {
            for &l in data {
                out.extend_from_slice(&[l, l, l, 255]);
            }
        }
        (Layout::Gray, Layout::GrayAlpha) => {
            for &l in data {
                out.extend_from_slice(&[l, 255]);
            }
        }
        (Layout::GrayAlpha, Layout::Gray) => out.extend(data.as_chunks::<2>().0.iter().map(|p| p[0])),
        (Layout::GrayAlpha, Layout::Rgb) => {
            for p in data.as_chunks::<2>().0 {
                out.extend_from_slice(&[p[0], p[0], p[0]]);
            }
        }
        (Layout::GrayAlpha, Layout::Rgba) => {
            for p in data.as_chunks::<2>().0 {
                out.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
        }
        (Layout::Rgb, Layout::Rgba) => {
            for p in data.as_chunks::<3>().0 {
                out.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        (Layout::Rgba, Layout::Rgb) => {
            for p in data.as_chunks::<4>().0 {
                out.extend_from_slice(&p[..3]);
            }
        }
        (Layout::Rgb, Layout::Gray) => out.extend(data.as_chunks::<3>().0.iter().map(|p| luma(p[0], p[1], p[2]))),
        (Layout::Rgb, Layout::GrayAlpha) => {
            for p in data.as_chunks::<3>().0 {
                out.extend_from_slice(&[luma(p[0], p[1], p[2]), 255]);
            }
        }
        (Layout::Rgba, Layout::Gray) => out.extend(data.as_chunks::<4>().0.iter().map(|p| luma(p[0], p[1], p[2]))),
        (Layout::Rgba, Layout::GrayAlpha) => {
            for p in data.as_chunks::<4>().0 {
                out.extend_from_slice(&[luma(p[0], p[1], p[2]), p[3]]);
            }
        }
        _ => out.extend_from_slice(data),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(width: u32, height: u32) -> Image {
        Image::from_fn(width, height, Layout::Gray, |x, y| [(y * width + x) as u8, 0, 0, 0])
    }

    #[test]
    fn quarter_turns_match_their_definitions() {
        let image = numbered(3, 2);
        let cw = image.clone().oriented(Orientation::Rotate90);
        assert_eq!(cw.dimensions(), (2, 3));
        assert_eq!(cw.data(), &[3, 0, 4, 1, 5, 2]);
        let ccw = image.clone().oriented(Orientation::Rotate270);
        assert_eq!(ccw.data(), &[2, 5, 1, 4, 0, 3]);
        let half = image.clone().oriented(Orientation::Rotate180);
        assert_eq!(half.data(), &[5, 4, 3, 2, 1, 0]);
        let transposed = image.clone().oriented(Orientation::Rotate90FlipH);
        assert_eq!(transposed.data(), &[0, 3, 1, 4, 2, 5]);
    }

    #[test]
    fn every_orientation_matches_a_per_pixel_reference() {
        let orientations = [
            Orientation::NoTransforms,
            Orientation::FlipHorizontal,
            Orientation::FlipVertical,
            Orientation::Rotate180,
            Orientation::Rotate90,
            Orientation::Rotate270,
            Orientation::Rotate90FlipH,
            Orientation::Rotate270FlipH,
        ];
        for layout in [Layout::Gray, Layout::GrayAlpha, Layout::Rgb, Layout::Rgba] {
            for (w, h) in [(1, 1), (1, 5), (7, 1), (33, 65), (70, 31)] {
                let image = Image::from_fn(w, h, layout, |x, y| {
                    let v = (y * 131 + x * 7) as u8;
                    [v, v ^ 0x55, v.wrapping_add(3), !v]
                });
                for o in orientations {
                    let got = image.clone().oriented(o);
                    let ow = got.dimensions().0;
                    let c = layout.channels();
                    let (w, h) = (w as usize, h as usize);
                    for y in 0..h {
                        for x in 0..w {
                            let (nx, ny) = match o {
                                Orientation::NoTransforms => (x, y),
                                Orientation::FlipHorizontal => (w - 1 - x, y),
                                Orientation::FlipVertical => (x, h - 1 - y),
                                Orientation::Rotate180 => (w - 1 - x, h - 1 - y),
                                Orientation::Rotate90 => (h - 1 - y, x),
                                Orientation::Rotate270 => (y, w - 1 - x),
                                Orientation::Rotate90FlipH => (y, x),
                                Orientation::Rotate270FlipH => (h - 1 - y, w - 1 - x),
                            };
                            let from = (y * w + x) * c;
                            let to = (ny * ow as usize + nx) * c;
                            assert_eq!(
                                &got.data()[to..to + c],
                                &image.data()[from..from + c],
                                "{layout:?} {w}x{h} {o:?} at {x},{y}"
                            );
                        }
                    }
                    let quarter = matches!(
                        o,
                        Orientation::Rotate90
                            | Orientation::Rotate270
                            | Orientation::Rotate90FlipH
                            | Orientation::Rotate270FlipH
                    );
                    assert_eq!(
                        got.dimensions(),
                        if quarter {
                            (h as u32, w as u32)
                        } else {
                            (w as u32, h as u32)
                        }
                    );
                }
            }
        }
    }

    #[test]
    fn overlay_clips_to_the_canvas() {
        let mut canvas = Image::new(3, 3, Layout::Gray);
        canvas.overlay(&Image::from_pixel(2, 2, Layout::Gray, &[9]), -1, 2);
        assert_eq!(canvas.data(), &[0, 0, 0, 0, 0, 0, 9, 0, 0]);
    }
}
