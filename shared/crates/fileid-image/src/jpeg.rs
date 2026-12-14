//! JPEG: decoding goes through `fileid-jpeg`; the encoder writes baseline 4:4:4 files with the standard tables scaled
//! by quality as libjpeg does.

use crate::bitmap::{Image, Layout};
use crate::{Error, Format, Info, Limits, Result};

fn jpeg_limits(limits: &Limits) -> fileid_jpeg::Limits {
    let alloc = usize::try_from(limits.max_alloc).unwrap_or(usize::MAX);
    fileid_jpeg::Limits {
        max_pixels: limits.max_pixels,
        max_output_bytes: alloc,
        max_coefficient_bytes: alloc,
    }
}

pub(crate) fn info(bytes: &[u8]) -> Result<Info> {
    let info = fileid_jpeg::info(bytes)?;
    let layout = if info.components == 1 {
        Layout::Gray
    } else {
        Layout::Rgb
    };
    Ok(Info {
        format: Format::Jpeg,
        width: info.width,
        height: info.height,
        layout,
        bits: 8,
    })
}

/// `x * y / 255` rounded as image decoders combine inverted CMYK.
fn blinn(x: u8, y: u8) -> u8 {
    let t = i32::from(x) * i32::from(y) + 128;
    ((t + (t >> 8)) >> 8) as u8
}

pub(crate) fn check_limits(bytes: &[u8], limits: &Limits) -> Result<()> {
    let info = fileid_jpeg::info(bytes)?;
    limits.check(info.width, info.height, if info.components == 1 { 1 } else { 3 })?;
    if info.coefficient_bytes(fileid_jpeg::Scale::Full) > limits.max_alloc {
        return Err(Error::LimitExceeded("JPEG size"));
    }
    Ok(())
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let info = fileid_jpeg::info(bytes)?;
    limits.check(info.width, info.height, if info.components == 1 { 1 } else { 3 })?;
    let image = fileid_jpeg::decode(bytes, fileid_jpeg::Scale::Full, &jpeg_limits(limits))?;
    to_image(image)
}

pub(crate) fn decode_samples(bytes: &[u8], limits: &Limits, columns: &[usize], rows: &[usize]) -> Result<Image> {
    let info = fileid_jpeg::info(bytes)?;
    let layout = if info.components == 1 {
        Layout::Gray
    } else {
        Layout::Rgb
    };
    limits.check(info.width, info.height, 0)?;
    crate::check_sample_grid(info.width, info.height, columns, rows, layout.channels(), limits)?;
    if columns.is_empty() || rows.is_empty() {
        return Ok(Image::new(columns.len() as u32, rows.len() as u32, layout));
    }
    let xs: Vec<u32> = columns.iter().map(|&x| x as u32).collect();
    let ys: Vec<u32> = rows.iter().map(|&y| y as u32).collect();
    let image = fileid_jpeg::decode_samples(
        bytes,
        fileid_jpeg::Scale::Full,
        &jpeg_limits(limits),
        fileid_jpeg::Orientation::Upright,
        &xs,
        &ys,
    )?;
    let mut out = to_image(image)?;
    // `fileid_jpeg::decode_samples` returns the whole frame's dimensions; wrap with the sampled grid's dimensions.
    let sampled_w = columns.len() as u32;
    let sampled_h = rows.len() as u32;
    let layout = out.layout();
    out = Image::from_raw(sampled_w, sampled_h, layout, out.into_data()).ok_or(Error::Invalid("JPEG output size"))?;
    Ok(out)
}

fn to_image(image: fileid_jpeg::Image) -> Result<Image> {
    let (layout, data) = match image.format {
        fileid_jpeg::PixelFormat::Gray8 => (Layout::Gray, image.pixels),
        fileid_jpeg::PixelFormat::Rgb8 => (Layout::Rgb, image.pixels),
        fileid_jpeg::PixelFormat::Cmyk8 => {
            let mut rgb = Vec::with_capacity(image.pixels.len() / 4 * 3);
            for p in image.pixels.as_chunks::<4>().0 {
                let k = 255 - p[3];
                rgb.extend_from_slice(&[blinn(255 - p[0], k), blinn(255 - p[1], k), blinn(255 - p[2], k)]);
            }
            (Layout::Rgb, rgb)
        }
    };
    Image::from_raw(image.width, image.height, layout, data).ok_or(Error::Invalid("JPEG output size"))
}

/// Segments before the first scan: (marker, body).
fn segments(bytes: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut pos = 2;
    std::iter::from_fn(move || {
        loop {
            if bytes.get(pos) != Some(&0xFF) {
                return None;
            }
            let marker = *bytes.get(pos + 1)?;
            if marker == 0xFF {
                pos += 1;
                continue;
            }
            if marker == 0xDA || marker == 0xD9 {
                return None;
            }
            if (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
                pos += 2;
                continue;
            }
            let len = usize::from(u16::from_be_bytes([*bytes.get(pos + 2)?, *bytes.get(pos + 3)?]));
            let body = bytes.get(pos + 4..(pos + 2 + len).max(pos + 4))?;
            pos += 2 + len.max(2);
            return Some((marker, body));
        }
    })
}

pub(crate) fn icc_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut parts: Vec<(u8, &[u8])> = segments(bytes)
        .filter(|(marker, body)| *marker == 0xE2 && body.len() >= 14 && body.starts_with(b"ICC_PROFILE\0"))
        .map(|(_, body)| (body[12], &body[14..]))
        .collect();
    if parts.is_empty() {
        return None;
    }
    parts.sort_by_key(|&(seq, _)| seq);
    Some(parts.into_iter().flat_map(|(_, data)| data.iter().copied()).collect())
}

#[rustfmt::skip]
const LUMA_Q: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92,
    49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
#[rustfmt::skip]
const CHROMA_Q: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];
#[rustfmt::skip]
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61,
    54, 47, 55, 62, 63,
];

const LUMA_DC_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const LUMA_DC_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const CHROMA_DC_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const CHROMA_DC_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const LUMA_AC_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D];
#[rustfmt::skip]
const LUMA_AC_VALUES: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71,
    0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72,
    0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x34, 0x35, 0x36, 0x37,
    0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59,
    0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83,
    0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3,
    0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3,
    0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2,
    0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
];
const CHROMA_AC_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
#[rustfmt::skip]
const CHROMA_AC_VALUES: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22,
    0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xA1, 0xB1, 0xC1, 0x09, 0x23, 0x33, 0x52, 0xF0, 0x15, 0x62, 0x72, 0xD1,
    0x0A, 0x16, 0x24, 0x34, 0xE1, 0x25, 0xF1, 0x17, 0x18, 0x19, 0x1A, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x35, 0x36,
    0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58,
    0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A,
    0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A,
    0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA,
    0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA,
    0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
];

/// (code length, code) per symbol, built as JPEG Annex C describes.
fn huffman_table(bits: &[u8; 16], values: &[u8]) -> [(u8, u16); 256] {
    let mut table = [(0u8, 0u16); 256];
    let mut code = 0u16;
    let mut k = 0;
    for (length, &count) in bits.iter().enumerate() {
        for _ in 0..count {
            table[values[k] as usize] = (length as u8 + 1, code);
            code += 1;
            k += 1;
        }
        code <<= 1;
    }
    table
}

struct Bits {
    out: Vec<u8>,
    acc: u32,
    count: u32,
}

impl Bits {
    #[inline]
    fn put(&mut self, code: u16, size: u8) {
        if size == 0 {
            return;
        }
        self.acc = self.acc << size | u32::from(code) & ((1 << size) - 1);
        self.count += u32::from(size);
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.acc >> self.count) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0);
            }
        }
    }

    fn flush(&mut self) {
        if self.count > 0 {
            let pad = 8 - self.count;
            self.put((1 << pad) - 1, pad as u8);
        }
    }
}

fn magnitude(value: i32) -> (u8, u16) {
    let bits = (32 - value.unsigned_abs().leading_zeros()) as u8;
    let code = if value < 0 { (value - 1) as u16 } else { value as u16 };
    (bits, code & ((1u32 << bits) - 1) as u16)
}

struct Tables {
    dc: [(u8, u16); 256],
    ac: [(u8, u16); 256],
    /// Reciprocal quantiser per natural-order coefficient, folded with the DCT normalisation.
    scale: [f32; 64],
}

fn quant_table(base: &[u8; 64], quality: u8) -> [u8; 64] {
    let q = u32::from(quality.clamp(1, 100));
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    base.map(|v| ((u32::from(v) * scale + 50) / 100).clamp(1, 255) as u8)
}

/// cos((2x+1)u pi / 16) scaled by the orthonormal DCT factor for u.
fn dct_matrix() -> [[f32; 8]; 8] {
    let mut m = [[0f32; 8]; 8];
    for (u, row) in m.iter_mut().enumerate() {
        let c = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
        for (x, v) in row.iter_mut().enumerate() {
            *v = 0.5 * c * (((2 * x + 1) * u) as f32 * std::f32::consts::PI / 16.0).cos();
        }
    }
    m
}

fn encode_block(block: &[f32; 64], matrix: &[[f32; 8]; 8], tables: &Tables, prev_dc: &mut i32, bits: &mut Bits) {
    let mut rows = [0f32; 64];
    for y in 0..8 {
        for u in 0..8 {
            let mut s = 0.0;
            for x in 0..8 {
                s += block[y * 8 + x] * matrix[u][x];
            }
            rows[y * 8 + u] = s;
        }
    }
    let mut coef = [0i32; 64];
    for u in 0..8 {
        for v in 0..8 {
            let mut s = 0.0;
            for y in 0..8 {
                s += rows[y * 8 + u] * matrix[v][y];
            }
            coef[v * 8 + u] = (s * tables.scale[v * 8 + u]).round() as i32;
        }
    }
    let diff = coef[0] - *prev_dc;
    *prev_dc = coef[0];
    let (size, code) = magnitude(diff);
    let (len, huff) = tables.dc[size as usize];
    bits.put(huff, len);
    bits.put(code, size);
    let mut run = 0;
    for &k in &ZIGZAG[1..] {
        let v = coef[k];
        if v == 0 {
            run += 1;
            continue;
        }
        while run > 15 {
            let (len, huff) = tables.ac[0xF0];
            bits.put(huff, len);
            run -= 16;
        }
        let (size, code) = magnitude(v);
        let (len, huff) = tables.ac[(run << 4 | size as usize) & 0xFF];
        bits.put(huff, len);
        bits.put(code, size);
        run = 0;
    }
    if run > 0 {
        let (len, huff) = tables.ac[0];
        bits.put(huff, len);
    }
}

fn segment(out: &mut Vec<u8>, marker: u8, body: &[u8]) {
    out.extend_from_slice(&[0xFF, marker]);
    out.extend_from_slice(&(body.len() as u16 + 2).to_be_bytes());
    out.extend_from_slice(body);
}

fn huffman_segment(class_id: u8, bits: &[u8; 16], values: &[u8]) -> Vec<u8> {
    let mut body = vec![class_id];
    body.extend_from_slice(bits);
    body.extend_from_slice(values);
    body
}

/// Baseline JPEG at `quality` (1-100). Grey layouts encode one component; alpha is dropped.
pub(crate) fn encode(image: &Image, quality: u8) -> Result<Vec<u8>> {
    image.check_encodable()?;
    let (width, height) = image.dimensions();
    if width > 65535 || height > 65535 {
        return Err(Error::Unsupported("JPEG dimensions above 65535"));
    }
    let gray = image.layout().is_gray();
    let components = if gray { 1 } else { 3 };
    let luma_q = quant_table(&LUMA_Q, quality);
    let chroma_q = quant_table(&CHROMA_Q, quality);

    let mut out = Vec::with_capacity(image.data().len() / 8 + 1024);
    out.extend_from_slice(&[0xFF, 0xD8]);
    segment(&mut out, 0xE0, &[b'J', b'F', b'I', b'F', 0, 1, 2, 0, 0, 1, 0, 1, 0, 0]);
    for (id, table) in [(0u8, &luma_q), (1, &chroma_q)]
        .into_iter()
        .take(if gray { 1 } else { 2 })
    {
        let mut body = vec![id];
        body.extend(ZIGZAG.iter().map(|&k| table[k]));
        segment(&mut out, 0xDB, &body);
    }
    let mut sof = vec![8];
    sof.extend_from_slice(&(height as u16).to_be_bytes());
    sof.extend_from_slice(&(width as u16).to_be_bytes());
    sof.push(components);
    for c in 0..components {
        sof.extend_from_slice(&[c + 1, 0x11, u8::from(c > 0)]);
    }
    segment(&mut out, 0xC0, &sof);
    segment(&mut out, 0xC4, &huffman_segment(0x00, &LUMA_DC_BITS, &LUMA_DC_VALUES));
    segment(&mut out, 0xC4, &huffman_segment(0x10, &LUMA_AC_BITS, &LUMA_AC_VALUES));
    if !gray {
        segment(
            &mut out,
            0xC4,
            &huffman_segment(0x01, &CHROMA_DC_BITS, &CHROMA_DC_VALUES),
        );
        segment(
            &mut out,
            0xC4,
            &huffman_segment(0x11, &CHROMA_AC_BITS, &CHROMA_AC_VALUES),
        );
    }
    let mut sos = vec![components];
    for c in 0..components {
        sos.extend_from_slice(&[c + 1, if c == 0 { 0x00 } else { 0x11 }]);
    }
    sos.extend_from_slice(&[0, 63, 0]);
    segment(&mut out, 0xDA, &sos);

    let make = |q: &[u8; 64], dc: [(u8, u16); 256], ac: [(u8, u16); 256]| Tables {
        dc,
        ac,
        scale: std::array::from_fn(|k| 1.0 / f32::from(q[k])),
    };
    let luma = make(
        &luma_q,
        huffman_table(&LUMA_DC_BITS, &LUMA_DC_VALUES),
        huffman_table(&LUMA_AC_BITS, &LUMA_AC_VALUES),
    );
    let chroma = make(
        &chroma_q,
        huffman_table(&CHROMA_DC_BITS, &CHROMA_DC_VALUES),
        huffman_table(&CHROMA_AC_BITS, &CHROMA_AC_VALUES),
    );
    let matrix = dct_matrix();
    let mut bits = Bits { out, acc: 0, count: 0 };
    let mut prev = [0i32; 3];
    let channels = image.layout().channels();
    let data = image.data();
    let stride = width as usize * channels;
    let mut planes = [[0f32; 64]; 3];
    for by in (0..height as usize).step_by(8) {
        for bx in (0..width as usize).step_by(8) {
            for y in 0..8 {
                let row = &data[(by + y).min(height as usize - 1) * stride..];
                for x in 0..8 {
                    let p = &row[(bx + x).min(width as usize - 1) * channels..];
                    if gray {
                        planes[0][y * 8 + x] = f32::from(p[0]) - 128.0;
                    } else {
                        let (r, g, b) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
                        let yy = (19595 * r + 38469 * g + 7471 * b + 32767) >> 16;
                        let cb = (-11059 * r - 21709 * g + 32768 * b + (128 << 16) + 32767) >> 16;
                        let cr = (32768 * r - 27439 * g - 5329 * b + (128 << 16) + 32767) >> 16;
                        planes[0][y * 8 + x] = yy as f32 - 128.0;
                        planes[1][y * 8 + x] = cb as f32 - 128.0;
                        planes[2][y * 8 + x] = cr as f32 - 128.0;
                    }
                }
            }
            encode_block(&planes[0], &matrix, &luma, &mut prev[0], &mut bits);
            if !gray {
                encode_block(&planes[1], &matrix, &chroma, &mut prev[1], &mut bits);
                encode_block(&planes[2], &matrix, &chroma, &mut prev[2], &mut bits);
            }
        }
    }
    bits.flush();
    let mut out = bits.out;
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_limits_counts_a_progressive_files_coefficients() {
        let frame = |marker: u8, w: u16, h: u16| {
            let mut out = vec![0xFF, 0xD8, 0xFF, marker, 0, 17, 8];
            out.extend(h.to_be_bytes());
            out.extend(w.to_be_bytes());
            out.extend([3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
            out.extend([0xFF, 0xD9]);
            out
        };
        let limits = Limits {
            max_pixels: 100_000_000,
            ..Limits::default()
        };
        // 10,000 × 10,000: a 300 MB frame fits in 512 MiB, but 1,252² blocks × 3 components × 128 bytes do not.
        assert_eq!(crate::check_limits(&frame(0xC0, 10_000, 10_000), &limits), Ok(()));
        assert_eq!(
            crate::check_limits(&frame(0xC2, 10_000, 10_000), &limits),
            Err(Error::LimitExceeded("JPEG size"))
        );
        assert_eq!(crate::check_limits(&frame(0xC2, 8_000, 8_000), &limits), Ok(()));
    }

    #[test]
    fn encoded_images_decode_close_to_their_source() {
        let image = Image::from_fn(61, 37, Layout::Rgb, |x, y| {
            [(x * 4) as u8, (y * 6) as u8, ((x + y) * 2) as u8, 0]
        });
        for quality in [50, 75, 95] {
            let bytes = encode(&image, quality).unwrap();
            let back = decode(&bytes, &Limits::default()).unwrap();
            assert_eq!(back.dimensions(), (61, 37));
            let worst = back
                .data()
                .iter()
                .zip(image.data())
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert!(
                worst <= if quality >= 95 { 6 } else { 24 },
                "quality {quality}: {worst}"
            );
        }
        let gray = Image::from_fn(20, 9, Layout::Gray, |x, _| [(x * 12) as u8, 0, 0, 0]);
        let back = decode(&encode(&gray, 90).unwrap(), &Limits::default()).unwrap();
        assert_eq!(back.layout(), Layout::Gray);
        let flat = Image::from_pixel(9, 9, Layout::Rgb, &[90, 140, 200]);
        let back = decode(&encode(&flat, 75).unwrap(), &Limits::default()).unwrap();
        assert!(
            back.data()
                .chunks(3)
                .all(|p| p[0].abs_diff(90) <= 2 && p[1].abs_diff(140) <= 2 && p[2].abs_diff(200) <= 2)
        );
    }
}
