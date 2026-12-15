//! Still-image codecs for FileID with no dependencies outside FileID's own crates.
//!
//! Decoding covers PNG, GIF (first frame), BMP, WebP (lossy, lossless, alpha, first animation frame), TIFF baseline
//! and JPEG (through `fileid-jpeg`). Every decoder returns an 8-bit [`Image`]; 16-bit samples are rounded to 8 bits.
//! Encoding covers PNG, baseline JPEG and uncompressed TIFF. [`Image`] also resizes, makes thumbnails and applies the
//! EXIF orientation. Headers are checked against [`Limits`] before any pixel buffer is allocated.

mod bitmap;
mod bmp;
mod deflate;
mod error;
mod gif;
mod jpeg;
mod png;
mod resize;
mod tiff;
mod webp;

pub use bitmap::{Image, Layout, Orientation};
pub use error::{Error, Result};
pub use resize::{Filter, fit_dimensions, resize_pixels};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    Bmp,
    Tiff,
    WebP,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Gif => "gif",
            Format::Bmp => "bmp",
            Format::Tiff => "tiff",
            Format::WebP => "webp",
        }
    }

    /// The format a file extension names, ignoring case.
    pub fn from_extension(extension: &str) -> Option<Format> {
        Some(match extension.to_ascii_lowercase().as_str() {
            "png" => Format::Png,
            "jpg" | "jpeg" | "jpe" | "jfif" => Format::Jpeg,
            "gif" => Format::Gif,
            "bmp" => Format::Bmp,
            "tif" | "tiff" => Format::Tiff,
            "webp" => Format::WebP,
            _ => return None,
        })
    }

    /// The format named by `path`'s extension, if recognised.
    pub fn from_path(path: &std::path::Path) -> Option<Format> {
        path.extension().and_then(|e| e.to_str()).and_then(Self::from_extension)
    }
}

/// The format of an encoded image, from its first bytes.
pub fn guess_format(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Format::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Format::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(Format::Gif)
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(Format::WebP)
    } else if bytes.starts_with(b"MM\x00*") || bytes.starts_with(b"II*\x00") {
        Some(Format::Tiff)
    } else if bytes.starts_with(b"BM") {
        Some(Format::Bmp)
    } else {
        None
    }
}

/// Caps checked from the header before a decoder allocates its output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_width: u32,
    pub max_height: u32,
    pub max_pixels: u64,
    /// Upper bound on the decoder's largest working allocations together (output plus intermediate planes).
    pub max_alloc: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_width: u32::MAX,
            max_height: u32::MAX,
            max_pixels: u64::MAX,
            max_alloc: 512 * 1024 * 1024,
        }
    }
}

impl Limits {
    pub(crate) fn check(&self, width: u32, height: u32, bytes_per_pixel: u64) -> Result<()> {
        if width == 0 || height == 0 {
            return Err(Error::Invalid("image has no pixels"));
        }
        if width > self.max_width || height > self.max_height {
            return Err(Error::LimitExceeded("image dimensions"));
        }
        let pixels = u64::from(width) * u64::from(height);
        if pixels > self.max_pixels {
            return Err(Error::LimitExceeded("image pixel count"));
        }
        if pixels.saturating_mul(bytes_per_pixel) > self.max_alloc {
            return Err(Error::LimitExceeded("image allocation"));
        }
        Ok(())
    }
}

pub(crate) fn check_sample_grid(
    width: u32,
    height: u32,
    columns: &[usize],
    rows: &[usize],
    channels: usize,
    limits: &Limits,
) -> Result<usize> {
    if columns.iter().any(|&x| x >= width as usize) || rows.iter().any(|&y| y >= height as usize) {
        return Err(Error::Invalid("sample coordinates out of bounds"));
    }
    let sample_pixels = columns
        .len()
        .checked_mul(rows.len())
        .ok_or(Error::LimitExceeded("image allocation"))?;
    let sample_bytes = sample_pixels
        .checked_mul(channels)
        .ok_or(Error::LimitExceeded("image allocation"))?;
    if sample_bytes as u64 > limits.max_alloc {
        return Err(Error::LimitExceeded("image allocation"));
    }
    Ok(sample_bytes)
}

/// What a header says about an image, read without decoding pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub format: Format,
    pub width: u32,
    pub height: u32,
    /// The layout `decode` returns.
    pub layout: Layout,
    /// Bits per sample in the file before rounding to 8 (1 to 16).
    pub bits: u8,
}

impl Info {
    /// Bytes of the decoded frame at the file's own sample depth, as image decoders conventionally report it.
    pub fn native_bytes(&self) -> u64 {
        let depth = if self.bits > 8 { 2 } else { 1 };
        u64::from(self.width) * u64::from(self.height) * self.layout.channels() as u64 * depth
    }
}

pub fn info(bytes: &[u8]) -> Result<Info> {
    match guess_format(bytes).ok_or(Error::Unsupported("unknown image format"))? {
        Format::Png => png::info(bytes),
        Format::Jpeg => jpeg::info(bytes),
        Format::Gif => gif::info(bytes),
        Format::Bmp => bmp::info(bytes),
        Format::Tiff => tiff::info(bytes),
        Format::WebP => webp::info(bytes),
    }
}

/// Decodes the first image of a file whose format is guessed from its bytes.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    decode_as(
        bytes,
        guess_format(bytes).ok_or(Error::Unsupported("unknown image format"))?,
        limits,
    )
}

pub fn decode_as(bytes: &[u8], format: Format, limits: &Limits) -> Result<Image> {
    match format {
        Format::Png => png::decode(bytes, limits),
        Format::Jpeg => jpeg::decode(bytes, limits),
        Format::Gif => gif::decode(bytes, limits),
        Format::Bmp => bmp::decode(bytes, limits),
        Format::Tiff => tiff::decode(bytes, limits),
        Format::WebP => webp::decode(bytes, limits),
    }
}

/// Refuses, from the header alone, a PNG or JPEG that [`decode`] would refuse under `limits`. A progressive JPEG's
/// coefficient store is counted as if every component were full size, so a few that `decode` takes are refused here.
/// Other formats get only the size check.
pub fn check_limits(bytes: &[u8], limits: &Limits) -> Result<()> {
    match guess_format(bytes).ok_or(Error::Unsupported("unknown image format"))? {
        Format::Png => png::check_limits(bytes, limits),
        Format::Jpeg => jpeg::check_limits(bytes, limits),
        _ => {
            let info = info(bytes)?;
            limits.check(info.width, info.height, info.layout.channels() as u64)
        }
    }
}

/// The pixels of a PNG's decoded image at each of `columns` in each of `rows` (all inside the image), as an image of
/// `columns.len()` × `rows.len()` in the layout [`decode`] gives. It holds two rows of the image, not the whole frame.
pub fn decode_png_samples(bytes: &[u8], limits: &Limits, columns: &[usize], rows: &[usize]) -> Result<Image> {
    png::decode_samples(bytes, limits, columns, rows)
}

/// Decodes only the pixels at each of `columns` in each of `rows` (all inside the image), as an image of
/// `columns.len()` × `rows.len()` in the layout [`decode`] gives, avoiding full-frame allocations where the format
/// supports streaming or strip/row sampling.
pub fn decode_samples(bytes: &[u8], limits: &Limits, columns: &[usize], rows: &[usize]) -> Result<Image> {
    decode_samples_as(
        bytes,
        guess_format(bytes).ok_or(Error::Unsupported("unknown image format"))?,
        limits,
        columns,
        rows,
    )
}

/// [`decode_samples`] with an already-known [`Format`].
pub fn decode_samples_as(
    bytes: &[u8],
    format: Format,
    limits: &Limits,
    columns: &[usize],
    rows: &[usize],
) -> Result<Image> {
    match format {
        Format::Png => png::decode_samples(bytes, limits, columns, rows),
        Format::Jpeg => jpeg::decode_samples(bytes, limits, columns, rows),
        Format::Gif => gif::decode_samples(bytes, limits, columns, rows),
        Format::Bmp => bmp::decode_samples(bytes, limits, columns, rows),
        Format::Tiff => tiff::decode_samples(bytes, limits, columns, rows),
        Format::WebP => webp::decode_samples(bytes, limits, columns, rows),
    }
}

/// The embedded ICC profile of a PNG, JPEG, WebP or TIFF file, if it has one.
pub fn icc_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    match guess_format(bytes)? {
        Format::Png => png::icc_profile(bytes),
        Format::Jpeg => jpeg::icc_profile(bytes),
        Format::WebP => webp::icc_profile(bytes),
        Format::Tiff => tiff::icc_profile(bytes),
        Format::Gif | Format::Bmp => None,
    }
}

/// Decodes the first image of the file at `path`, guessing the format from its bytes.
pub fn open(path: impl AsRef<std::path::Path>, limits: &Limits) -> Result<Image> {
    let bytes = std::fs::read(path.as_ref())?;
    decode(&bytes, limits)
}

/// Reads only `(width, height)` from `path`, trying the leading 64 KiB first and falling back to the full file if
/// the header sits deeper (e.g. a trailing TIFF IFD).
pub fn dimensions(path: impl AsRef<std::path::Path>) -> Result<(u32, u32)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path.as_ref())?;
    let mut head = vec![0u8; 65_536];
    let mut read = 0;
    while read < head.len() {
        let n = file.read(&mut head[read..])?;
        if n == 0 {
            break;
        }
        read += n;
    }
    head.truncate(read);
    match info(&head) {
        Ok(i) => Ok((i.width, i.height)),
        Err(Error::Truncated) => {
            file.read_to_end(&mut head)?;
            let i = info(&head)?;
            Ok((i.width, i.height))
        }
        Err(err) => Err(err),
    }
}

/// Encodes with each format's defaults: JPEG at quality 75 (alpha dropped, grey kept grey), PNG and TIFF in the
/// image's own layout.
pub fn encode(image: &Image, format: Format) -> Result<Vec<u8>> {
    match format {
        Format::Png => Ok(png::encode(image)),
        Format::Jpeg => jpeg::encode(image, 75),
        Format::Tiff => tiff::encode(image),
        Format::Gif | Format::Bmp | Format::WebP => Err(Error::Unsupported("no encoder for this format")),
    }
}

pub fn encode_jpeg(image: &Image, quality: u8) -> Result<Vec<u8>> {
    jpeg::encode(image, quality)
}

pub fn encode_png(image: &Image) -> Vec<u8> {
    png::encode(image)
}

pub fn encode_tiff(image: &Image) -> Result<Vec<u8>> {
    tiff::encode(image)
}

/// Uncompressed 24- or 32-bit BMP; used to build fixtures.
pub fn encode_bmp(image: &Image) -> Vec<u8> {
    bmp::encode(image)
}
