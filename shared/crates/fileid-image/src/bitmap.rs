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

    pub fn to_exif(self) -> u8 {
        match self {
            Orientation::NoTransforms => 1,
            Orientation::FlipHorizontal => 2,
            Orientation::Rotate180 => 3,
            Orientation::FlipVertical => 4,
            Orientation::Rotate90FlipH => 5,
            Orientation::Rotate90 => 6,
            Orientation::Rotate270FlipH => 7,
            Orientation::Rotate270 => 8,
        }
    }

    /// Whether the transform swaps width and height.
    pub fn swaps_dimensions(self) -> bool {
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
            Orientation::Rotate90 => self.rotate(true),
            Orientation::Rotate270 => self.rotate(false),
            Orientation::Rotate90FlipH => self.rotate(true).flip_horizontal(),
            Orientation::Rotate270FlipH => self.rotate(false).flip_horizontal(),
        }
    }

    fn flip_horizontal(mut self) -> Image {
        let channels = self.layout.channels();
        let stride = self.width as usize * channels;
        if stride == 0 {
            return self;
        }
        for row in self.data.chunks_exact_mut(stride) {
            let width = row.len() / channels;
            for x in 0..width / 2 {
                for c in 0..channels {
                    row.swap(x * channels + c, (width - 1 - x) * channels + c);
                }
            }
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

    /// A quarter turn, clockwise or counter-clockwise.
    fn rotate(self, clockwise: bool) -> Image {
        let channels = self.layout.channels();
        let (w, h) = (self.width as usize, self.height as usize);
        let mut out = vec![0u8; self.data.len()];
        for y in 0..h {
            for x in 0..w {
                let (nx, ny) = if clockwise { (h - 1 - y, x) } else { (y, w - 1 - x) };
                let from = (y * w + x) * channels;
                let to = (ny * h + nx) * channels;
                out[to..to + channels].copy_from_slice(&self.data[from..from + channels]);
            }
        }
        Image {
            width: self.height,
            height: self.width,
            layout: self.layout,
            data: out,
        }
    }

    pub(crate) fn check_encodable(&self) -> Result<()> {
        if self.width == 0 || self.height == 0 {
            return Err(Error::Invalid("image has no pixels"));
        }
        Ok(())
    }

    pub fn write_to<W: std::io::Write>(&self, writer: &mut W, format: crate::Format) -> Result<()> {
        let bytes = crate::encode(self, format)?;
        writer.write_all(&bytes)?;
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
    fn overlay_clips_to_the_canvas() {
        let mut canvas = Image::new(3, 3, Layout::Gray);
        canvas.overlay(&Image::from_pixel(2, 2, Layout::Gray, &[9]), -1, 2);
        assert_eq!(canvas.data(), &[0, 0, 0, 0, 0, 0, 9, 0, 0]);
    }
}
