//! BMP: core and info headers (v1 to v5), 1/2/4/8-bit palettes, RLE4 and RLE8, 16- and 32-bit bit fields, 24- and
//! 32-bit RGB. Output is RGB, or RGBA when bit fields carry an alpha mask; 32-bit BI_RGB padding bytes are not alpha.

use crate::bitmap::{Image, Layout};
use crate::{Error, Format, Info, Limits, Result};

const MAX_SIDE: i32 = 0xFFFF;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Palette,
    Rgb16,
    Rgb24,
    Rgb32,
    Rle8,
    Rle4,
    Fields16,
    Fields32,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Field {
    shift: u32,
    len: u32,
}

const LUT3: [u8; 8] = [0, 36, 73, 109, 146, 182, 219, 255];
const LUT5: [u8; 32] = [
    0, 8, 16, 25, 33, 41, 49, 58, 66, 74, 82, 90, 99, 107, 115, 123, 132, 140, 148, 156, 165, 173, 181, 189, 197, 206,
    214, 222, 230, 239, 247, 255,
];
const LUT6: [u8; 64] = [
    0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 45, 49, 53, 57, 61, 65, 69, 73, 77, 81, 85, 89, 93, 97, 101, 105, 109,
    113, 117, 121, 125, 130, 134, 138, 142, 146, 150, 154, 158, 162, 166, 170, 174, 178, 182, 186, 190, 194, 198, 202,
    206, 210, 215, 219, 223, 227, 231, 235, 239, 243, 247, 251, 255,
];

impl Field {
    fn from_mask(mask: u32, max_len: u32) -> Result<Field> {
        if mask == 0 {
            return Ok(Field::default());
        }
        let mut shift = mask.trailing_zeros();
        let mut len = (!(mask >> shift)).trailing_zeros();
        if len != mask.count_ones() || len + shift > max_len {
            return Err(Error::Invalid("BMP bit field mask"));
        }
        if len > 8 {
            shift += len - 8;
            len = 8;
        }
        Ok(Field { shift, len })
    }

    #[inline]
    fn read(self, data: u32) -> u8 {
        let d = data >> self.shift;
        match self.len {
            1 => ((d & 1) * 0xFF) as u8,
            2 => ((d & 3) * 0x55) as u8,
            3 => LUT3[(d & 7) as usize],
            4 => ((d & 15) * 17) as u8,
            5 => LUT5[(d & 31) as usize],
            6 => LUT6[(d & 63) as usize],
            7 => (((d & 0x7F) << 1) | ((d & 0x7F) >> 6)) as u8,
            _ => (d & 0xFF) as u8,
        }
    }
}

struct Header {
    width: u32,
    height: u32,
    top_down: bool,
    kind: Kind,
    bits: u16,
    data_offset: usize,
    fields: [Field; 4],
    alpha: bool,
    palette: Vec<[u8; 3]>,
}

fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(at..at + 2).ok_or(Error::Truncated)?.try_into().unwrap(),
    ))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(at..at + 4).ok_or(Error::Truncated)?.try_into().unwrap(),
    ))
}

fn header(b: &[u8], with_palette: bool) -> Result<Header> {
    if !b.starts_with(b"BM") {
        return Err(Error::Invalid("not a BMP"));
    }
    let data_offset = u32_at(b, 10)? as usize;
    let size = u32_at(b, 14)?;
    let core = match size {
        12 => true,
        40 | 52 | 56 | 108 | 124 => false,
        _ if size < 12 => return Err(Error::Invalid("BMP header too small")),
        _ => return Err(Error::Unsupported("BMP header type")),
    };
    let (width, height, top_down, bits, kind, colors_used);
    if core {
        width = i32::from(u16_at(b, 18)?);
        height = i32::from(u16_at(b, 20)?);
        top_down = false;
        if u16_at(b, 22)? != 1 {
            return Err(Error::Invalid("BMP plane count"));
        }
        bits = u16_at(b, 24)?;
        kind = match bits {
            1 | 4 | 8 => Kind::Palette,
            24 => Kind::Rgb24,
            _ => return Err(Error::Invalid("BMP bit count")),
        };
        colors_used = 0;
    } else {
        let w = u32_at(b, 18)? as i32;
        let mut h = u32_at(b, 22)? as i32;
        if w < 0 {
            return Err(Error::Invalid("BMP width is negative"));
        }
        if w > MAX_SIDE || h > MAX_SIDE {
            return Err(Error::LimitExceeded("BMP dimensions"));
        }
        if h == i32::MIN {
            return Err(Error::Invalid("BMP height"));
        }
        top_down = h < 0;
        h = h.abs();
        (width, height) = (w, h);
        if u16_at(b, 26)? != 1 {
            return Err(Error::Invalid("BMP plane count"));
        }
        bits = u16_at(b, 28)?;
        let compression = u32_at(b, 30)?;
        if top_down && compression != 0 && compression != 3 {
            return Err(Error::Invalid("compressed top-down BMP"));
        }
        kind = match (compression, bits) {
            (0, 1 | 2 | 4 | 8) => Kind::Palette,
            (0, 16) => Kind::Rgb16,
            (0, 24) => Kind::Rgb24,
            (0, 32) => Kind::Rgb32,
            (1, 8) => Kind::Rle8,
            (2, 4) => Kind::Rle4,
            (3, 16) => Kind::Fields16,
            (3, 32) => Kind::Fields32,
            (0..=3, _) => return Err(Error::Invalid("BMP bit count")),
            _ => return Err(Error::Unsupported("BMP compression")),
        };
        colors_used = u32_at(b, 46)?;
    }
    if width <= 0 || height <= 0 {
        return Err(Error::Invalid("BMP has no pixels"));
    }
    let mut fields = [Field::default(); 4];
    let mut alpha = false;
    if matches!(kind, Kind::Fields16 | Kind::Fields32) {
        let max = if kind == Kind::Fields16 { 16 } else { 32 };
        let a_mask = if matches!(size, 56 | 108 | 124) {
            u32_at(b, 66)?
        } else {
            0
        };
        let masks = [u32_at(b, 54)?, u32_at(b, 58)?, u32_at(b, 62)?, a_mask];
        for (field, mask) in fields.iter_mut().zip(masks) {
            *field = Field::from_mask(mask, max)?;
        }
        if fields[..3].iter().any(|f| f.len == 0) {
            return Err(Error::Invalid("BMP bit field mask missing"));
        }
        alpha = a_mask != 0;
    } else if kind == Kind::Rgb16 {
        fields = [
            Field { shift: 10, len: 5 },
            Field { shift: 5, len: 5 },
            Field { shift: 0, len: 5 },
            Field::default(),
        ];
    }
    let mut palette = Vec::new();
    if with_palette && matches!(kind, Kind::Palette | Kind::Rle4 | Kind::Rle8) {
        let entries = if colors_used == 0 {
            1usize << bits
        } else if colors_used > 1 << bits {
            return Err(Error::Invalid("BMP palette larger than its bit count allows"));
        } else {
            colors_used as usize
        };
        let per = if core { 3 } else { 4 };
        let start = 14 + size as usize;
        let take = entries.min(256) * per;
        let raw = b.get(start..start + take).ok_or(Error::Truncated)?;
        palette = vec![[0u8; 3]; 256];
        for (i, entry) in raw.chunks_exact(per).enumerate() {
            palette[i] = [entry[2], entry[1], entry[0]];
        }
    }
    Ok(Header {
        width: width as u32,
        height: height as u32,
        top_down,
        kind,
        bits,
        data_offset,
        fields,
        alpha,
        palette,
    })
}

pub(crate) fn info(bytes: &[u8]) -> Result<Info> {
    let h = header(bytes, false)?;
    let layout = if h.alpha { Layout::Rgba } else { Layout::Rgb };
    Ok(Info {
        format: Format::Bmp,
        width: h.width,
        height: h.height,
        layout,
        bits: 8,
    })
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let h = header(bytes, true)?;
    let layout = if h.alpha { Layout::Rgba } else { Layout::Rgb };
    limits.check(h.width, h.height, layout.channels() as u64)?;
    let mut image = Image::new(h.width, h.height, layout);
    let channels = layout.channels();
    let width = h.width as usize;
    let stride = width * channels;
    let rows = h.height as usize;
    let data = bytes.get(h.data_offset..).ok_or(Error::Truncated)?;
    let out = image.data_mut();
    let row_at = |i: usize| if h.top_down { i } else { rows - 1 - i };

    if matches!(h.kind, Kind::Rle4 | Kind::Rle8) {
        rle(data, &h, out, stride)?;
        return Ok(image);
    }
    let src_row = match h.kind {
        Kind::Palette => (usize::from(h.bits) * width).div_ceil(32) * 4,
        Kind::Rgb16 | Kind::Fields16 => width * 2 + width % 2 * 2,
        Kind::Rgb24 => (width * 3).div_ceil(4) * 4,
        _ => width * 4,
    };
    for i in 0..rows {
        let src = data.get(i * src_row..(i + 1) * src_row).ok_or(Error::Truncated)?;
        let dst = &mut out[row_at(i) * stride..][..stride];
        match h.kind {
            Kind::Palette => {
                let per_byte = 8 / usize::from(h.bits);
                let mask = ((1u16 << h.bits) - 1) as u8;
                for (x, px) in dst.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let byte = src[x / per_byte];
                    let shift = 8 - usize::from(h.bits) * (x % per_byte + 1);
                    px.copy_from_slice(&h.palette[((byte >> shift) & mask) as usize]);
                }
            }
            Kind::Rgb24 => {
                for (px, s) in dst.as_chunks_mut::<3>().0.iter_mut().zip(src.as_chunks::<3>().0) {
                    px.copy_from_slice(&[s[2], s[1], s[0]]);
                }
            }
            Kind::Rgb32 => {
                for (px, s) in dst.as_chunks_mut::<3>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                    px.copy_from_slice(&[s[2], s[1], s[0]]);
                }
            }
            Kind::Rgb16 | Kind::Fields16 | Kind::Fields32 => {
                let size = if h.kind == Kind::Fields32 { 4 } else { 2 };
                let [r, g, b, a] = h.fields;
                for (px, s) in dst.chunks_exact_mut(channels).zip(src.chunks_exact(size)) {
                    let v = if size == 4 {
                        u32::from_le_bytes([s[0], s[1], s[2], s[3]])
                    } else {
                        u32::from(u16::from_le_bytes([s[0], s[1]]))
                    };
                    px[0] = r.read(v);
                    px[1] = g.read(v);
                    px[2] = b.read(v);
                    if channels == 4 {
                        px[3] = if a.len != 0 { a.read(v) } else { 0xFF };
                    }
                }
            }
            Kind::Rle4 | Kind::Rle8 => unreachable!(),
        }
    }
    Ok(image)
}

fn rle(data: &[u8], h: &Header, out: &mut [u8], stride: usize) -> Result<()> {
    let rle4 = h.kind == Kind::Rle4;
    let rows = h.height as usize;
    let width = h.width as usize;
    let row_start = |i: usize| (rows - 1 - i) * stride;
    let mut pos = 0;
    let mut next = |n: usize| -> Result<&[u8]> {
        let s = data.get(pos..pos + n).ok_or(Error::Truncated)?;
        pos += n;
        Ok(s)
    };
    let mut row = 0;
    while row < rows {
        let mut x = 0usize;
        loop {
            let pair = next(2)?;
            let (count, value) = (pair[0], pair[1]);
            if count != 0 {
                let base = row_start(row);
                if rle4 {
                    let nibbles = [value >> 4, value & 0xF];
                    for k in 0..count as usize {
                        if x >= width {
                            return Err(Error::Invalid("BMP RLE run overflows its row"));
                        }
                        out[base + x * 3..base + x * 3 + 3].copy_from_slice(&h.palette[nibbles[k % 2] as usize]);
                        x += 1;
                    }
                } else {
                    let rgb = h.palette[value as usize];
                    let n = (count as usize).min(width.saturating_sub(x));
                    for _ in 0..n {
                        out[base + x * 3..base + x * 3 + 3].copy_from_slice(&rgb);
                        x += 1;
                    }
                    x += count as usize - n;
                }
                continue;
            }
            match value {
                0 => {
                    let base = row_start(row);
                    if x < width {
                        out[base + x * 3..base + width * 3].fill(0);
                    }
                    break;
                }
                1 => {
                    let base = row_start(row);
                    if x < width {
                        out[base + x * 3..base + width * 3].fill(0);
                    }
                    for r in row + 1..rows {
                        out[row_start(r)..row_start(r) + width * 3].fill(0);
                    }
                    return Ok(());
                }
                2 => {
                    let delta = next(2)?;
                    let (dx, dy) = (delta[0] as usize, delta[1] as usize);
                    if dy > 0 {
                        let base = row_start(row);
                        if x < width {
                            out[base + x * 3..base + width * 3].fill(0);
                        }
                        if row + dy >= rows || x > width {
                            return Err(Error::Invalid("BMP RLE delta leaves the image"));
                        }
                        for r in row + 1..row + dy {
                            out[row_start(r)..row_start(r) + width * 3].fill(0);
                        }
                        row += dy;
                        out[row_start(row)..row_start(row) + x * 3].fill(0);
                    }
                    if x + dx > width {
                        return Err(Error::Invalid("BMP RLE delta leaves the row"));
                    }
                    let base = row_start(row);
                    out[base + x * 3..base + (x + dx) * 3].fill(0);
                    x += dx;
                }
                n => {
                    let n = n as usize;
                    let len = if rle4 { n.div_ceil(2) } else { n };
                    let bytes = next(len + (len & 1))?;
                    let base = row_start(row);
                    for k in 0..n {
                        if x >= width {
                            return Err(Error::Invalid("BMP RLE literal overflows its row"));
                        }
                        let index = if rle4 {
                            (bytes[k / 2] >> (4 * (1 - k % 2))) & 0xF
                        } else {
                            bytes[k]
                        };
                        out[base + x * 3..base + x * 3 + 3].copy_from_slice(&h.palette[index as usize]);
                        x += 1;
                    }
                }
            }
        }
        row += 1;
    }
    Ok(())
}

/// Bottom-up 24-bit BMP for opaque layouts, 32-bit BI_BITFIELDS with an alpha mask otherwise.
pub(crate) fn encode(image: &Image) -> Vec<u8> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let alpha = image.layout().has_alpha();
    let rgba = image.to_layout(if alpha { Layout::Rgba } else { Layout::Rgb });
    let (header_size, row) = if alpha {
        (108usize, w * 4)
    } else {
        (40, (w * 3).div_ceil(4) * 4)
    };
    let offset = 14 + header_size;
    let mut out = Vec::with_capacity(offset + row * h);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((offset + row * h) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(offset as u32).to_le_bytes());
    out.extend_from_slice(&(header_size as u32).to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(if alpha { 32u16 } else { 24 }).to_le_bytes());
    out.extend_from_slice(&(if alpha { 3u32 } else { 0 }).to_le_bytes());
    out.extend_from_slice(&((row * h) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    if alpha {
        for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000] {
            out.extend_from_slice(&mask.to_le_bytes());
        }
        out.extend_from_slice(b"BGRs");
        out.resize(offset, 0);
    }
    let data = rgba.data();
    for y in (0..h).rev() {
        let start = out.len();
        for p in data[y * w * if alpha { 4 } else { 3 }..]
            .chunks_exact(if alpha { 4 } else { 3 })
            .take(w)
        {
            out.extend_from_slice(&[p[2], p[1], p[0]]);
            if alpha {
                out.push(p[3]);
            }
        }
        out.resize(start + row, 0);
    }
    out
}
