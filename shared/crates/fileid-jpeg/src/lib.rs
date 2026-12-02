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
    decoder::Decoder::new(data, limits, scale).decode()
}
