//! Baseline and progressive JPEG decoding with DCT-domain downscaling.
//!
//! `decode` returns 8-bit grey, RGB or CMYK pixels at 1/1, 1/2, 1/4 or 1/8 scale. EXIF orientation and colour
//! profiles are the caller's concern. Every allocation is bounded by [`Limits`].

mod bits;
mod color;
mod decoder;
mod error;
mod huffman;
mod idct;
mod pipeline;
mod upsample;

pub use error::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Eighth,
    Quarter,
    Half,
    Full,
}

impl Scale {
    pub(crate) fn size(self) -> usize {
        match self {
            Scale::Eighth => 1,
            Scale::Quarter => 2,
            Scale::Half => 4,
            Scale::Full => 8,
        }
    }

    /// The smallest scale whose output reaches the requested size in at least one axis.
    pub fn for_request(width: u32, height: u32, request_width: u32, request_height: u32) -> Scale {
        for scale in [Scale::Eighth, Scale::Quarter, Scale::Half] {
            if scale.output_len(width) >= request_width || scale.output_len(height) >= request_height {
                return scale;
            }
        }
        Scale::Full
    }

    pub fn output_len(self, len: u32) -> u32 {
        (u64::from(len) * self.size() as u64).div_ceil(8) as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Gray8,
    Rgb8,
    Cmyk8,
}

impl PixelFormat {
    pub fn channels(self) -> usize {
        match self {
            PixelFormat::Gray8 => 1,
            PixelFormat::Rgb8 => 3,
            PixelFormat::Cmyk8 => 4,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Limits {
    pub max_pixels: u64,
    pub max_output_bytes: usize,
    pub max_coefficient_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_pixels: 1 << 28,
            max_output_bytes: 1 << 30,
            max_coefficient_bytes: 1 << 30,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub components: u8,
    pub progressive: bool,
}

impl Info {
    /// Upper bound on the coefficient storage a progressive file needs at `scale`; zero for a file that streams.
    pub fn coefficient_bytes(&self, scale: Scale) -> u64 {
        let per_block: u64 = if scale == Scale::Eighth { 2 } else { 128 };
        let blocks = u64::from(self.width.next_multiple_of(32) / 8) * u64::from(self.height.next_multiple_of(32) / 8);
        if self.progressive {
            blocks * u64::from(self.components) * per_block
        } else {
            0
        }
    }
}

#[derive(Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub pixels: Vec<u8>,
}

pub fn info(data: &[u8]) -> Result<Info> {
    decoder::info(data)
}

pub fn decode(data: &[u8], scale: Scale, limits: &Limits) -> Result<Image> {
    decode_oriented(data, scale, limits, Orientation::Upright)
}

/// `decode` with the pixels written straight to their upright place, so a turned photo needs no second frame.
/// Quarter turns swap the returned width and height.
pub fn decode_oriented(data: &[u8], scale: Scale, limits: &Limits, orientation: Orientation) -> Result<Image> {
    decoder::Decoder::new(data, limits, scale, orientation).decode()
}

/// The pixels `decode_oriented` would return at columns `xs` of rows `ys`, without building the frame: rows the grid
/// does not read are entropy-decoded and transformed but never upsampled or colour-converted. `pixels` holds the grid
/// row by row, `xs.len()` pixels each; `width` and `height` are the whole frame's. A point outside the frame is an
/// error.
pub fn decode_samples(
    data: &[u8],
    scale: Scale,
    limits: &Limits,
    orientation: Orientation,
    xs: &[u32],
    ys: &[u32],
) -> Result<Image> {
    decoder::Decoder::new(data, limits, scale, orientation)
        .sampling(xs, ys)
        .decode()
}

/// The transform that turns the stored pixels upright, in EXIF order (values 1 to 8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    #[default]
    Upright,
    FlipHorizontal,
    Rotate180,
    FlipVertical,
    /// A clockwise quarter turn, then a horizontal flip: a transpose.
    Rotate90FlipH,
    /// A clockwise quarter turn.
    Rotate90,
    /// A counter-clockwise quarter turn, then a horizontal flip.
    Rotate270FlipH,
    /// A counter-clockwise quarter turn.
    Rotate270,
}

impl Orientation {
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Orientation::Rotate90FlipH | Orientation::Rotate90 | Orientation::Rotate270FlipH | Orientation::Rotate270
        )
    }
}
