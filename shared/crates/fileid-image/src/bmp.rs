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

fn row_byte_len(h: &Header) -> Result<usize> {
    let width = h.width as usize;
    match h.kind {
        Kind::Palette => (usize::from(h.bits))
            .checked_mul(width)
            .map(|bits| bits.div_ceil(32) * 4)
            .ok_or(Error::LimitExceeded("BMP dimensions")),
        Kind::Rgb16 | Kind::Fields16 => width
            .checked_mul(2)
            .and_then(|n| n.checked_add((width % 2) * 2))
            .ok_or(Error::LimitExceeded("BMP dimensions")),
        Kind::Rgb24 => width
            .checked_mul(3)
            .map(|n| n.div_ceil(4) * 4)
            .ok_or(Error::LimitExceeded("BMP dimensions")),
        _ => width.checked_mul(4).ok_or(Error::LimitExceeded("BMP dimensions")),
    }
}

#[inline]
fn read_uncompressed_pixel(h: &Header, src: &[u8], x: usize, channels: usize, px: &mut [u8; 4]) {
    match h.kind {
        Kind::Palette => {
            let per_byte = 8 / usize::from(h.bits);
            let mask = ((1u16 << h.bits) - 1) as u8;
            let byte = src[x / per_byte];
            let shift = 8 - usize::from(h.bits) * (x % per_byte + 1);
            px[..3].copy_from_slice(&h.palette[((byte >> shift) & mask) as usize]);
        }
        Kind::Rgb24 => {
            let s = &src[x * 3..x * 3 + 3];
            px[0] = s[2];
            px[1] = s[1];
            px[2] = s[0];
        }
        Kind::Rgb32 => {
            let s = &src[x * 4..x * 4 + 4];
            px[0] = s[2];
            px[1] = s[1];
            px[2] = s[0];
        }
        Kind::Rgb16 | Kind::Fields16 | Kind::Fields32 => {
            let [r, g, b, a] = h.fields;
            let v = if h.kind == Kind::Fields32 {
                let s = &src[x * 4..x * 4 + 4];
                u32::from_le_bytes([s[0], s[1], s[2], s[3]])
            } else {
                let s = &src[x * 2..x * 2 + 2];
                u32::from(u16::from_le_bytes([s[0], s[1]]))
            };
            px[0] = r.read(v);
            px[1] = g.read(v);
            px[2] = b.read(v);
            if channels == 4 {
                px[3] = if a.len != 0 { a.read(v) } else { 0xFF };
            }
        }
        Kind::Rle4 | Kind::Rle8 => unreachable!(),
    }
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
        rle_rows(data, &h, &mut |_| true, &mut |y, row_buf| {
            out[y * stride..][..stride].copy_from_slice(row_buf);
        })?;
        return Ok(image);
    }
    let src_row = row_byte_len(&h)?;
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

pub(crate) fn decode_samples(bytes: &[u8], limits: &Limits, columns: &[usize], rows: &[usize]) -> Result<Image> {
    let h = header(bytes, true)?;
    let layout = if h.alpha { Layout::Rgba } else { Layout::Rgb };
    let channels = layout.channels();
    limits.check(h.width, h.height, 0)?;
    let sample_bytes = crate::check_sample_grid(h.width, h.height, columns, rows, channels, limits)?;
    let data = bytes.get(h.data_offset..).ok_or(Error::Truncated)?;
    let total_rows = h.height as usize;
    let mut out = Image::new(columns.len() as u32, rows.len() as u32, layout);

    if matches!(h.kind, Kind::Rle4 | Kind::Rle8) {
        let row_bytes = (h.width as usize)
            .checked_mul(3)
            .ok_or(Error::LimitExceeded("image allocation"))?;
        if (row_bytes as u64).saturating_add(sample_bytes as u64) > limits.max_alloc {
            return Err(Error::LimitExceeded("image allocation"));
        }
        let mut sorted_rows = rows.to_vec();
        sorted_rows.sort_unstable();
        sorted_rows.dedup();
        let mut needed = |y: usize| sorted_rows.binary_search(&y).is_ok();
        rle_rows(data, &h, &mut needed, &mut |y, row_buf| {
            for (r, _) in rows.iter().enumerate().filter(|&(_, &ry)| ry == y) {
                for (c, &x) in columns.iter().enumerate() {
                    out.set_pixel(c as u32, r as u32, &row_buf[x * 3..x * 3 + 3]);
                }
            }
        })?;
        return Ok(out);
    }

    let src_row = row_byte_len(&h)?;
    let need = total_rows.checked_mul(src_row).ok_or(Error::Truncated)?;
    if data.len() < need {
        return Err(Error::Truncated);
    }
    let mut px = [0u8; 4];
    for (r, &y) in rows.iter().enumerate() {
        let file_row = if h.top_down { y } else { total_rows - 1 - y };
        let src = &data[file_row * src_row..(file_row + 1) * src_row];
        for (c, &x) in columns.iter().enumerate() {
            read_uncompressed_pixel(&h, src, x, channels, &mut px);
            out.set_pixel(c as u32, r as u32, &px[..channels]);
        }
    }
    Ok(out)
}

fn rle_rows(
    data: &[u8],
    h: &Header,
    row_needed: &mut dyn FnMut(usize) -> bool,
    on_row: &mut dyn FnMut(usize, &[u8]),
) -> Result<()> {
    let rle4 = h.kind == Kind::Rle4;
    let rows = h.height as usize;
    let width = h.width as usize;
    let mut row_buf = vec![0u8; width * 3];
    let mut pos = 0;
    let mut next = |n: usize| -> Result<&[u8]> {
        let s = data.get(pos..pos + n).ok_or(Error::Truncated)?;
        pos += n;
        Ok(s)
    };
    let mut row = 0;
    while row < rows {
        let mut y = rows - 1 - row;
        let mut active = row_needed(y);
        let mut x = 0usize;
        loop {
            let pair = next(2)?;
            let (count, value) = (pair[0], pair[1]);
            if count != 0 {
                if rle4 {
                    if x + count as usize > width {
                        return Err(Error::Invalid("BMP RLE run overflows its row"));
                    }
                    if active {
                        let nibbles = [value >> 4, value & 0xF];
                        for k in 0..count as usize {
                            row_buf[(x + k) * 3..(x + k) * 3 + 3].copy_from_slice(&h.palette[nibbles[k % 2] as usize]);
                        }
                    }
                    x += count as usize;
                } else {
                    if active {
                        let rgb = h.palette[value as usize];
                        let n = (count as usize).min(width.saturating_sub(x));
                        for k in 0..n {
                            row_buf[(x + k) * 3..(x + k) * 3 + 3].copy_from_slice(&rgb);
                        }
                    }
                    x += count as usize;
                }
                continue;
            }
            match value {
                0 => {
                    if active {
                        if x < width {
                            row_buf[x * 3..].fill(0);
                        }
                        on_row(y, &row_buf);
                    }
                    break;
                }
                1 => {
                    if active {
                        if x < width {
                            row_buf[x * 3..].fill(0);
                        }
                        on_row(y, &row_buf);
                    }
                    for r in row + 1..rows {
                        let ry = rows - 1 - r;
                        if row_needed(ry) {
                            row_buf.fill(0);
                            on_row(ry, &row_buf);
                        }
                    }
                    return Ok(());
                }
                2 => {
                    let delta = next(2)?;
                    let (dx, dy) = (delta[0] as usize, delta[1] as usize);
                    if dy > 0 {
                        if active {
                            if x < width {
                                row_buf[x * 3..].fill(0);
                            }
                            on_row(y, &row_buf);
                        }
                        if row + dy >= rows || x > width {
                            return Err(Error::Invalid("BMP RLE delta leaves the image"));
                        }
                        for r in row + 1..row + dy {
                            let ry = rows - 1 - r;
                            if row_needed(ry) {
                                row_buf.fill(0);
                                on_row(ry, &row_buf);
                            }
                        }
                        row += dy;
                        y = rows - 1 - row;
                        active = row_needed(y);
                        if active {
                            row_buf[..x * 3].fill(0);
                        }
                    }
                    if x + dx > width {
                        return Err(Error::Invalid("BMP RLE delta leaves the row"));
                    }
                    if active {
                        row_buf[x * 3..(x + dx) * 3].fill(0);
                    }
                    x += dx;
                }
                n => {
                    let n = n as usize;
                    let len = if rle4 { n.div_ceil(2) } else { n };
                    let bytes = next(len + (len & 1))?;
                    if x + n > width {
                        return Err(Error::Invalid("BMP RLE literal overflows its row"));
                    }
                    if active {
                        for k in 0..n {
                            let index = if rle4 {
                                (bytes[k / 2] >> (4 * (1 - k % 2))) & 0xF
                            } else {
                                bytes[k]
                            };
                            row_buf[(x + k) * 3..(x + k) * 3 + 3].copy_from_slice(&h.palette[index as usize]);
                        }
                    }
                    x += n;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_samples_match_decode(bytes: &[u8], label: &str) {
        let full = decode(bytes, &Limits::default()).unwrap();
        let (w, h) = full.dimensions();
        let cols: Vec<usize> = (0..9).map(|i| (i * w as usize / 9).min(w as usize - 1)).collect();
        let rows: Vec<usize> = (0..8).map(|i| (i * h as usize / 8).min(h as usize - 1)).collect();
        let sampled = decode_samples(bytes, &Limits::default(), &cols, &rows).unwrap();
        assert_eq!(sampled.layout(), full.layout(), "{label}");
        for (r, &y) in rows.iter().enumerate() {
            for (c, &x) in cols.iter().enumerate() {
                assert_eq!(
                    sampled.pixel(c as u32, r as u32),
                    full.pixel(x as u32, y as u32),
                    "{label} at ({x}, {y})"
                );
            }
        }
    }

    fn rle8_bmp(width: u32, height: u32, palette: &[[u8; 3]], rle_body: &[u8]) -> Vec<u8> {
        let header_size = 40u32;
        let palette_bytes = palette.len() * 4;
        let offset = 14 + header_size as usize + palette_bytes;
        let mut out = Vec::with_capacity(offset + rle_body.len());
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&((offset + rle_body.len()) as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        out.extend_from_slice(&header_size.to_le_bytes());
        out.extend_from_slice(&(width as i32).to_le_bytes());
        out.extend_from_slice(&(height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes()); // BI_RLE8
        out.extend_from_slice(&(rle_body.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&(palette.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for c in palette {
            out.extend_from_slice(&[c[2], c[1], c[0], 0]);
        }
        out.extend_from_slice(rle_body);
        out
    }

    #[test]
    fn decode_samples_matches_decode_across_bmp_variants() {
        let rgb = Image::from_fn(29, 19, Layout::Rgb, |x, y| {
            [(x * 9) as u8, (y * 13) as u8, ((x ^ y) * 7) as u8, 255]
        });
        assert_samples_match_decode(&encode(&rgb), "24-bit RGB");

        let rgba = Image::from_fn(25, 17, Layout::Rgba, |x, y| {
            [(x * 7) as u8, (y * 11) as u8, (x + y) as u8, ((x * 3 + y) % 256) as u8]
        });
        assert_samples_match_decode(&encode(&rgba), "32-bit RGBA bitfields");

        // Top-down 24-bit BMP (negative height)
        let mut top_down = encode(&rgb);
        top_down[22..26].copy_from_slice(&(-19i32).to_le_bytes());
        assert_samples_match_decode(&top_down, "top-down 24-bit");

        // RLE8 with runs, literal, delta, EOL, EOF
        let palette = [[10, 20, 30], [200, 100, 50], [40, 220, 80]];
        let mut rle_body = Vec::new();
        rle_body.extend_from_slice(&[6, 1, 0, 3, 0, 1, 2, 0, 0, 0]); // row 0: 6x1, literal [0,1,2], pad, EOL
        rle_body.extend_from_slice(&[0, 2, 2, 2]); // delta dx=2, dy=2 (skips row 1)
        rle_body.extend_from_slice(&[5, 2, 0, 1]); // row 3: 5x2, EOF
        let rle_bmp = rle8_bmp(12, 5, &palette, &rle_body);
        assert_samples_match_decode(&rle_bmp, "RLE8");
    }

    #[test]
    fn over_50mp_rle8_bmp_streams_samples_and_enforces_guards() {
        let (w, h) = (10_000u32, 6_000u32); // 60 MP
        let palette = [[20, 40, 60], [210, 180, 30]];
        let mut rle_body = Vec::with_capacity(h as usize * 84);
        for row in 0..h {
            // Bottom-up: row 0..3000 is bottom half (y >= 3000), row 3000..6000 is top half (y < 3000)
            let idx = u8::from(row >= 3000);
            for _ in 0..39 {
                rle_body.extend_from_slice(&[250, idx]);
            }
            rle_body.extend_from_slice(&[250, idx]); // 40 * 250 = 10_000
            rle_body.extend_from_slice(&[0, 0]); // EOL
        }
        let bmp = rle8_bmp(w, h, &palette, &rle_body);
        assert!(bmp.len() < 600 * 1024, "fixture should stay compact: {}", bmp.len());

        let cap_50mp = Limits {
            max_pixels: 50_000_000,
            ..Limits::default()
        };
        assert_eq!(
            decode(&bmp, &cap_50mp).err(),
            Some(Error::LimitExceeded("image pixel count"))
        );

        let stream_limits = Limits {
            max_pixels: 128_000_000,
            max_alloc: 2 * 1024 * 1024,
            ..Limits::default()
        };
        let sampled = decode_samples(&bmp, &stream_limits, &[0, 9999], &[500, 4500]).unwrap();
        assert_eq!(sampled.pixel(0, 0), &[210, 180, 30]); // y=500 -> top half -> idx=1
        assert_eq!(sampled.pixel(1, 1), &[20, 40, 60]); // y=4500 -> bottom half -> idx=0

        let too_tight = Limits {
            max_pixels: 128_000_000,
            max_alloc: 4096, // smaller than 10_000 * 3 row buffer
            ..Limits::default()
        };
        assert_eq!(
            decode_samples(&bmp, &too_tight, &[0], &[0]).err(),
            Some(Error::LimitExceeded("image allocation"))
        );
    }
}
