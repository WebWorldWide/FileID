//! PNG: every colour type and bit depth, Adam7, PLTE and tRNS, 16-bit samples rounded to 8 bits. Only the default
//! image (IDAT) is decoded; APNG frames and chunk CRCs are ignored. The encoder writes 8-bit images with adaptive
//! row filters.

use crate::bitmap::{Image, Layout, narrow16};
use crate::{Error, Format, Info, Limits, Result, deflate};

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const MAX_ICC: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Color {
    Gray,
    Rgb,
    Indexed,
    GrayAlpha,
    Rgba,
}

impl Color {
    fn samples(self) -> usize {
        match self {
            Color::Gray | Color::Indexed => 1,
            Color::GrayAlpha => 2,
            Color::Rgb => 3,
            Color::Rgba => 4,
        }
    }
}

struct Header {
    width: u32,
    height: u32,
    depth: u8,
    color: Color,
    interlaced: bool,
}

struct Chunks<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Iterator for Chunks<'a> {
    type Item = Result<(&'a [u8; 4], &'a [u8])>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= self.data.len() {
            return None;
        }
        let Some(head) = self.data.get(self.pos..self.pos + 8) else {
            self.pos = self.data.len();
            return Some(Err(Error::Truncated));
        };
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let kind: &[u8; 4] = head[4..8].try_into().unwrap();
        let start = self.pos + 8;
        let Some(body) = start.checked_add(len).and_then(|end| self.data.get(start..end)) else {
            self.pos = self.data.len();
            return Some(Err(Error::Truncated));
        };
        self.pos = start + len + 4;
        Some(Ok((kind, body)))
    }
}

fn chunks(bytes: &[u8]) -> Result<Chunks<'_>> {
    if !bytes.starts_with(SIGNATURE) {
        return Err(Error::Invalid("not a PNG"));
    }
    Ok(Chunks {
        data: bytes,
        pos: SIGNATURE.len(),
    })
}

fn header(bytes: &[u8]) -> Result<Header> {
    let (kind, body) = chunks(bytes)?.next().ok_or(Error::Truncated)??;
    if kind != b"IHDR" || body.len() < 13 {
        return Err(Error::Invalid("PNG does not start with IHDR"));
    }
    let width = u32::from_be_bytes(body[0..4].try_into().unwrap());
    let height = u32::from_be_bytes(body[4..8].try_into().unwrap());
    let depth = body[8];
    let color = match body[9] {
        0 => Color::Gray,
        2 => Color::Rgb,
        3 => Color::Indexed,
        4 => Color::GrayAlpha,
        6 => Color::Rgba,
        _ => return Err(Error::Invalid("PNG colour type")),
    };
    let valid = match color {
        Color::Gray => matches!(depth, 1 | 2 | 4 | 8 | 16),
        Color::Indexed => matches!(depth, 1 | 2 | 4 | 8),
        _ => matches!(depth, 8 | 16),
    };
    if !valid {
        return Err(Error::Invalid("PNG bit depth for its colour type"));
    }
    if body[10] != 0 || body[11] != 0 {
        return Err(Error::Unsupported("PNG compression or filter method"));
    }
    let interlaced = match body[12] {
        0 => false,
        1 => true,
        _ => return Err(Error::Invalid("PNG interlace method")),
    };
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return Err(Error::Invalid("PNG dimensions"));
    }
    Ok(Header {
        width,
        height,
        depth,
        color,
        interlaced,
    })
}

/// tRNS turns grey and RGB into their alpha forms and a palette into RGBA.
fn output_layout(color: Color, has_trns: bool) -> Layout {
    match color {
        Color::Gray if has_trns => Layout::GrayAlpha,
        Color::Gray => Layout::Gray,
        Color::GrayAlpha => Layout::GrayAlpha,
        Color::Rgb | Color::Indexed if has_trns => Layout::Rgba,
        Color::Rgb | Color::Indexed => Layout::Rgb,
        Color::Rgba => Layout::Rgba,
    }
}

pub(crate) fn info(bytes: &[u8]) -> Result<Info> {
    let h = header(bytes)?;
    let mut has_trns = false;
    for chunk in chunks(bytes)? {
        let (kind, _) = chunk?;
        match kind {
            b"tRNS" => has_trns = true,
            b"IDAT" | b"IEND" => break,
            _ => {}
        }
    }
    Ok(Info {
        format: Format::Png,
        width: h.width,
        height: h.height,
        layout: output_layout(
            h.color,
            has_trns && matches!(h.color, Color::Gray | Color::Rgb | Color::Indexed),
        ),
        bits: h.depth,
    })
}

fn zlib_payload(stream: &[u8]) -> Result<&[u8]> {
    let [cmf, flg, ..] = *stream else {
        return Err(Error::Truncated);
    };
    if cmf & 0x0F != 8 || cmf >> 4 > 7 || (u16::from(cmf) << 8 | u16::from(flg)) % 31 != 0 || flg & 0x20 != 0 {
        return Err(Error::Invalid("zlib header"));
    }
    Ok(&stream[2..])
}

fn row_bytes(width: u32, header: &Header) -> usize {
    (width as usize * header.color.samples() * usize::from(header.depth)).div_ceil(8)
}

const ADAM7: [(u32, u32, u32, u32); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

fn pass_size(header: &Header, pass: usize) -> (u32, u32) {
    let (x0, y0, dx, dy) = ADAM7[pass];
    let w = if header.width > x0 {
        (header.width - x0).div_ceil(dx)
    } else {
        0
    };
    let h = if header.height > y0 {
        (header.height - y0).div_ceil(dy)
    } else {
        0
    };
    (w, h)
}

fn raw_size(header: &Header) -> Option<usize> {
    if !header.interlaced {
        return (row_bytes(header.width, header) + 1).checked_mul(header.height as usize);
    }
    let mut total = 0usize;
    for pass in 0..7 {
        let (w, h) = pass_size(header, pass);
        if w > 0 && h > 0 {
            total = total.checked_add((row_bytes(w, header) + 1).checked_mul(h as usize)?)?;
        }
    }
    Some(total)
}

#[inline(always)]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let ai = i16::from(a);
    let bi = i16::from(b);
    let ci = i16::from(c);
    let pa = (bi - ci).abs();
    let pb = (ai - ci).abs();
    let pc = (ai + bi - ci - ci).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

#[inline(always)]
fn add4(a: u32, b: u32) -> u32 {
    ((a & 0x7f7f_7f7f).wrapping_add(b & 0x7f7f_7f7f)) ^ ((a ^ b) & 0x8080_8080)
}

#[inline(always)]
fn avg4(a: u32, b: u32) -> u32 {
    (a & b).wrapping_add(((a ^ b) >> 1) & 0x7f7f_7f7f)
}

fn unfilter(kind: u8, row: &mut [u8], prev: &[u8], bpp: usize) -> Result<()> {
    let len = row.len().min(prev.len());
    let row = &mut row[..len];
    let prev = &prev[..len];
    match kind {
        0 => {}
        1 => match bpp {
            4 => {
                let chunks = row.as_chunks_mut::<4>().0;
                let mut a = 0u32;
                for px in chunks.iter_mut() {
                    a = add4(u32::from_ne_bytes(*px), a);
                    *px = a.to_ne_bytes();
                }
                for i in (chunks.len() * 4).max(4)..len {
                    row[i] = row[i].wrapping_add(row[i - 4]);
                }
            }
            3 => {
                let mut a = [0u8; 3];
                let chunks = row.as_chunks_mut::<3>().0;
                for px in chunks.iter_mut() {
                    for k in 0..3 {
                        a[k] = px[k].wrapping_add(a[k]);
                        px[k] = a[k];
                    }
                }
                for i in (chunks.len() * 3).max(3)..len {
                    row[i] = row[i].wrapping_add(row[i - 3]);
                }
            }
            _ => {
                for i in bpp..len {
                    row[i] = row[i].wrapping_add(row[i - bpp]);
                }
            }
        },
        2 => {
            for (r, &p) in row.iter_mut().zip(prev) {
                *r = r.wrapping_add(p);
            }
        }
        3 => {
            let head = bpp.min(len);
            for i in 0..head {
                row[i] = row[i].wrapping_add(prev[i] >> 1);
            }
            match bpp {
                4 if len >= 4 => {
                    let mut a = u32::from_ne_bytes([row[0], row[1], row[2], row[3]]);
                    let row_chunks = row[4..].as_chunks_mut::<4>().0;
                    let prev_chunks = prev[4..].as_chunks::<4>().0;
                    let n = row_chunks.len();
                    for (rp, &pp) in row_chunks.iter_mut().zip(prev_chunks) {
                        a = add4(u32::from_ne_bytes(*rp), avg4(a, u32::from_ne_bytes(pp)));
                        *rp = a.to_ne_bytes();
                    }
                    for i in (4 + n * 4)..len {
                        row[i] = row[i].wrapping_add(((u16::from(row[i - 4]) + u16::from(prev[i])) >> 1) as u8);
                    }
                }
                3 if len >= 3 => {
                    let mut a = [row[0], row[1], row[2]];
                    let row_chunks = row[3..].as_chunks_mut::<3>().0;
                    let prev_chunks = prev[3..].as_chunks::<3>().0;
                    let n = row_chunks.len();
                    for (rp, &pp) in row_chunks.iter_mut().zip(prev_chunks) {
                        for k in 0..3 {
                            a[k] = rp[k].wrapping_add(((u16::from(a[k]) + u16::from(pp[k])) >> 1) as u8);
                            rp[k] = a[k];
                        }
                    }
                    for i in (3 + n * 3)..len {
                        row[i] = row[i].wrapping_add(((u16::from(row[i - 3]) + u16::from(prev[i])) >> 1) as u8);
                    }
                }
                _ => {
                    for i in head..len {
                        row[i] = row[i].wrapping_add(((u16::from(row[i - bpp]) + u16::from(prev[i])) >> 1) as u8);
                    }
                }
            }
        }
        4 => {
            let head = bpp.min(len);
            for i in 0..head {
                row[i] = row[i].wrapping_add(prev[i]);
            }
            match bpp {
                4 => {
                    if len >= 4 {
                        let mut a = [row[0], row[1], row[2], row[3]];
                        let mut c = [prev[0], prev[1], prev[2], prev[3]];
                        for (rp, pp) in row[4..]
                            .as_chunks_mut::<4>()
                            .0
                            .iter_mut()
                            .zip(prev[4..].as_chunks::<4>().0)
                        {
                            for k in 0..4 {
                                let b = pp[k];
                                let p = rp[k].wrapping_add(paeth(a[k], b, c[k]));
                                rp[k] = p;
                                a[k] = p;
                                c[k] = b;
                            }
                        }
                    }
                }
                3 => {
                    if len >= 3 {
                        let mut a = [row[0], row[1], row[2]];
                        let mut c = [prev[0], prev[1], prev[2]];
                        for (rp, pp) in row[3..]
                            .as_chunks_mut::<3>()
                            .0
                            .iter_mut()
                            .zip(prev[3..].as_chunks::<3>().0)
                        {
                            for k in 0..3 {
                                let b = pp[k];
                                let p = rp[k].wrapping_add(paeth(a[k], b, c[k]));
                                rp[k] = p;
                                a[k] = p;
                                c[k] = b;
                            }
                        }
                    }
                }
                _ => {
                    for i in head..len {
                        row[i] = row[i].wrapping_add(paeth(row[i - bpp], prev[i], prev[i - bpp]));
                    }
                }
            }
        }
        _ => return Err(Error::Invalid("PNG filter type")),
    }
    Ok(())
}

struct Expander<'a> {
    header: &'a Header,
    trns: Option<&'a [u8]>,
    palette: [[u8; 4]; 256],
    layout: Layout,
}

impl Expander<'_> {
    /// Converts one unfiltered row of `width` pixels into 8-bit `layout` samples in `out`.
    fn expand(&self, row: &[u8], width: usize, out: &mut [u8]) {
        let h = self.header;
        let depth = h.depth;
        match h.color {
            Color::Indexed => {
                let channels = self.layout.channels();
                for (x, px) in out.chunks_exact_mut(channels).take(width).enumerate() {
                    let index = sub_byte(row, x, depth);
                    px.copy_from_slice(&self.palette[index as usize][..channels]);
                }
            }
            Color::Gray if depth < 8 => {
                let scale = 255 / ((1u16 << depth) - 1) as u8;
                if let Some(trns) = self.trns {
                    for (x, px) in out.as_chunks_mut::<2>().0.iter_mut().take(width).enumerate() {
                        let v = sub_byte(row, x, depth);
                        px[0] = v * scale;
                        px[1] = if v == trns[0] { 0 } else { 0xFF };
                    }
                } else {
                    for (x, px) in out.iter_mut().take(width).enumerate() {
                        *px = sub_byte(row, x, depth) * scale;
                    }
                }
            }
            _ => {
                let samples = h.color.samples();
                let bytes = if depth == 16 { 2 } else { 1 };
                let source_px = samples * bytes;
                match self.trns {
                    Some(trns) => {
                        let channels = samples + 1;
                        for (src, px) in row
                            .chunks_exact(source_px)
                            .zip(out.chunks_exact_mut(channels))
                            .take(width)
                        {
                            for c in 0..samples {
                                px[c] = if bytes == 2 {
                                    narrow16(u16::from_be_bytes([src[2 * c], src[2 * c + 1]]))
                                } else {
                                    src[c]
                                };
                            }
                            px[samples] = if src == trns { 0 } else { 0xFF };
                        }
                    }
                    None if bytes == 2 => {
                        for (o, s) in out[..width * samples].iter_mut().zip(row.as_chunks::<2>().0) {
                            *o = narrow16(u16::from_be_bytes([s[0], s[1]]));
                        }
                    }
                    None => out[..width * samples].copy_from_slice(&row[..width * samples]),
                }
            }
        }
    }
}

#[inline]
fn sub_byte(row: &[u8], x: usize, depth: u8) -> u8 {
    match depth {
        8 => row[x],
        _ => {
            let per_byte = 8 / usize::from(depth);
            let byte = row[x / per_byte];
            let shift = 8 - usize::from(depth) * (x % per_byte + 1);
            (byte >> shift) & ((1u16 << depth) - 1) as u8
        }
    }
}

fn rgba_palette(palette: &[u8], trns: &[u8]) -> [[u8; 4]; 256] {
    let entries = (palette.len() / 3).min(256);
    let trns = if trns.len() <= entries { trns } else { &[] };
    let mut out = [[0, 0, 0, 0xFF]; 256];
    for (i, rgba) in out.iter_mut().enumerate().take(entries) {
        rgba[..3].copy_from_slice(&palette[i * 3..i * 3 + 3]);
        rgba[3] = trns.get(i).copied().unwrap_or(0xFF);
    }
    out
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let header = header(bytes)?;
    let mut palette: Option<&[u8]> = None;
    let mut trns: Option<Vec<u8>> = None;
    let mut idat: Vec<&[u8]> = Vec::new();
    for chunk in chunks(bytes)? {
        let (kind, body) = match chunk {
            Ok(chunk) => chunk,
            Err(_) if !idat.is_empty() => break,
            Err(e) => return Err(e),
        };
        match kind {
            b"PLTE" if idat.is_empty() => palette = Some(body),
            b"tRNS" if idat.is_empty() => {
                if trns.is_some() {
                    return Err(Error::Invalid("PNG has two tRNS chunks"));
                }
                trns = Some(match header.color {
                    Color::Gray if body.len() < 2 => return Err(Error::Invalid("PNG tRNS too short")),
                    Color::Gray if header.depth < 16 => vec![body[1]],
                    Color::Rgb if body.len() < 6 => return Err(Error::Invalid("PNG tRNS too short")),
                    Color::Rgb if header.depth < 16 => vec![body[1], body[3], body[5]],
                    Color::Gray | Color::Rgb => body.to_vec(),
                    Color::Indexed if palette.is_none() => return Err(Error::Invalid("PNG tRNS before PLTE")),
                    Color::Indexed => body.to_vec(),
                    Color::GrayAlpha | Color::Rgba => return Err(Error::Invalid("PNG tRNS with an alpha channel")),
                });
            }
            b"IDAT" => idat.push(body),
            b"IEND" => break,
            _ if !idat.is_empty() => break,
            _ => {}
        }
    }
    if idat.is_empty() {
        return Err(Error::Truncated);
    }
    if header.color == Color::Indexed && palette.is_none() {
        return Err(Error::Invalid("PNG palette is missing"));
    }
    let layout = output_layout(header.color, trns.is_some());
    let raw_len = raw_size(&header).ok_or(Error::LimitExceeded("PNG size"))?;
    let out_px = layout.channels() as u64;
    limits.check(header.width, header.height, out_px)?;
    if (raw_len as u64).saturating_add(u64::from(header.width) * u64::from(header.height) * out_px) > limits.max_alloc {
        return Err(Error::LimitExceeded("image allocation"));
    }

    let joined;
    let stream: &[u8] = if idat.len() == 1 {
        idat[0]
    } else {
        joined = idat.concat();
        &joined
    };
    let (mut raw, _) =
        fileid_zip::inflate(zlib_payload(stream)?, raw_len).map_err(|_| Error::Invalid("PNG image data"))?;
    if raw.len() < raw_len {
        return Err(Error::Truncated);
    }

    let expander = Expander {
        header: &header,
        trns: trns.as_deref(),
        palette: rgba_palette(palette.unwrap_or(&[]), trns.as_deref().unwrap_or(&[])),
        layout,
    };
    let channels = layout.channels();
    let bpp = (header.color.samples() * usize::from(header.depth)).div_ceil(8).max(1);
    let out_stride = header.width as usize * channels;

    if !header.interlaced {
        let stride = row_bytes(header.width, &header);
        if header.depth == 8 && trns.is_none() && header.color != Color::Indexed && stride == out_stride {
            let zero = vec![0u8; stride];
            for y in 0..header.height as usize {
                let kind = raw[y * (stride + 1)];
                let src_start = y * (stride + 1) + 1;
                let dst_start = y * stride;
                let (done, rest) = raw.split_at_mut(src_start);
                let prev = if y == 0 {
                    &zero[..]
                } else {
                    &done[(y - 1) * stride..y * stride]
                };
                unfilter(kind, &mut rest[..stride], prev, bpp)?;
                raw.copy_within(src_start..src_start + stride, dst_start);
            }
            raw.truncate(header.height as usize * out_stride);
            return Image::from_raw(header.width, header.height, layout, raw)
                .ok_or(Error::Invalid("PNG size mismatch"));
        }
        let mut image = Image::new(header.width, header.height, layout);
        let zero = vec![0u8; stride];
        let out = image.data_mut();
        for y in 0..header.height as usize {
            let (done, rest) = raw.split_at_mut(y * (stride + 1));
            let prev = if y == 0 {
                &zero[..]
            } else {
                &done[done.len() - stride..]
            };
            let (kind, row) = rest[..stride + 1].split_first_mut().unwrap();
            unfilter(*kind, row, prev, bpp)?;
            expander.expand(
                row,
                header.width as usize,
                &mut out[y * out_stride..(y + 1) * out_stride],
            );
        }
        return Ok(image);
    }

    let mut image = Image::new(header.width, header.height, layout);
    let mut offset = 0;
    let mut line = vec![0u8; out_stride];
    for (pass, &(x0, y0, dx, dy)) in ADAM7.iter().enumerate() {
        let (w, h) = pass_size(&header, pass);
        if w == 0 || h == 0 {
            continue;
        }
        let stride = row_bytes(w, &header);
        let zero = vec![0u8; stride];
        let block = &mut raw[offset..offset + h as usize * (stride + 1)];
        offset += h as usize * (stride + 1);
        for r in 0..h as usize {
            let (done, rest) = block.split_at_mut(r * (stride + 1));
            let prev = if r == 0 {
                &zero[..]
            } else {
                &done[done.len() - stride..]
            };
            let (kind, row) = rest[..stride + 1].split_first_mut().unwrap();
            unfilter(*kind, row, prev, bpp)?;
            expander.expand(row, w as usize, &mut line);
            let y = y0 + r as u32 * dy;
            for i in 0..w {
                let x = x0 + i * dx;
                image.set_pixel(x, y, &line[i as usize * channels..(i as usize + 1) * channels]);
            }
        }
    }
    Ok(image)
}

pub(crate) fn icc_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    for chunk in chunks(bytes).ok()? {
        let (kind, body) = chunk.ok()?;
        match kind {
            b"iCCP" => {
                let name_end = body.iter().take(80).position(|&b| b == 0)?;
                if *body.get(name_end + 1)? != 0 {
                    return None;
                }
                let stream = zlib_payload(&body[name_end + 2..]).ok()?;
                let (profile, finished) = fileid_zip::inflate(stream, MAX_ICC).ok()?;
                return finished.then_some(profile);
            }
            b"IDAT" | b"IEND" => return None,
            _ => {}
        }
    }
    None
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out.extend_from_slice(&deflate::crc32(&[kind, body]).to_be_bytes());
}

/// Chooses each row's filter by the smallest sum of absolute signed residuals.
fn filter_rows(data: &[u8], stride: usize, bpp: usize) -> Vec<u8> {
    let rows = data.len() / stride.max(1);
    let mut out = Vec::with_capacity(rows * (stride + 1));
    let zero = vec![0u8; stride];
    let mut candidates: [Vec<u8>; 5] = std::array::from_fn(|_| vec![0u8; stride]);
    for y in 0..rows {
        let row = &data[y * stride..(y + 1) * stride];
        let prev = if y == 0 {
            &zero[..]
        } else {
            &data[(y - 1) * stride..y * stride]
        };
        for i in 0..stride {
            let left = if i >= bpp { row[i - bpp] } else { 0 };
            let upper_left = if i >= bpp { prev[i - bpp] } else { 0 };
            let up = prev[i];
            let v = row[i];
            candidates[0][i] = v;
            candidates[1][i] = v.wrapping_sub(left);
            candidates[2][i] = v.wrapping_sub(up);
            candidates[3][i] = v.wrapping_sub(((u16::from(left) + u16::from(up)) / 2) as u8);
            candidates[4][i] = v.wrapping_sub(paeth(left, up, upper_left));
        }
        let cost = |c: &[u8]| c.iter().map(|&b| u64::from((b as i8).unsigned_abs())).sum::<u64>();
        let best = (0..5).min_by_key(|&k| cost(&candidates[k])).unwrap();
        out.push(best as u8);
        out.extend_from_slice(&candidates[best]);
    }
    out
}

pub(crate) fn encode(image: &Image) -> Vec<u8> {
    let channels = image.layout().channels();
    let color_type = match image.layout() {
        Layout::Gray => 0u8,
        Layout::GrayAlpha => 4,
        Layout::Rgb => 2,
        Layout::Rgba => 6,
    };
    let mut out = SIGNATURE.to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&image.width().to_be_bytes());
    ihdr.extend_from_slice(&image.height().to_be_bytes());
    ihdr.extend_from_slice(&[8, color_type, 0, 0, 0]);
    write_chunk(&mut out, b"IHDR", &ihdr);
    let stride = image.width() as usize * channels;
    let filtered = if stride == 0 {
        Vec::new()
    } else {
        filter_rows(image.data(), stride, channels)
    };
    let compressed = deflate::zlib(&filtered);
    for part in compressed.chunks(1 << 20) {
        write_chunk(&mut out, b"IDAT", part);
    }
    if compressed.is_empty() {
        write_chunk(&mut out, b"IDAT", &[]);
    }
    write_chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_images_decode_to_the_same_pixels() {
        for layout in [Layout::Gray, Layout::GrayAlpha, Layout::Rgb, Layout::Rgba] {
            let image = Image::from_fn(37, 23, layout, |x, y| {
                [(x * 7) as u8, (y * 11) as u8, (x ^ y) as u8, 200]
            });
            let png = encode(&image);
            let back = decode(&png, &Limits::default()).unwrap();
            assert_eq!(back, image, "{layout:?}");
            let info = info(&png).unwrap();
            assert_eq!((info.width, info.height, info.layout, info.bits), (37, 23, layout, 8));
        }
    }

    #[test]
    fn swar_add4_and_avg4_match_scalar_across_all_byte_pairs() {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let a4 = u32::from_ne_bytes([a, a.wrapping_add(1), a ^ 0x55, !a]);
                let b4 = u32::from_ne_bytes([b, b.wrapping_add(3), b ^ 0xaa, !b]);
                let got_add = add4(a4, b4).to_ne_bytes();
                let got_avg = avg4(a4, b4).to_ne_bytes();
                for (lane, (x, y)) in [
                    (a, b),
                    (a.wrapping_add(1), b.wrapping_add(3)),
                    (a ^ 0x55, b ^ 0xaa),
                    (!a, !b),
                ]
                .into_iter()
                .enumerate()
                {
                    assert_eq!(got_add[lane], x.wrapping_add(y));
                    assert_eq!(got_avg[lane], ((u16::from(x) + u16::from(y)) >> 1) as u8);
                }
            }
        }
    }

    #[test]
    fn unfilter_matches_scalar_reference_for_all_filters_and_bpps() {
        fn scalar_unfilter(kind: u8, row: &mut [u8], prev: &[u8], bpp: usize) {
            for i in 0..row.len() {
                let left = if i >= bpp { row[i - bpp] } else { 0 };
                let up = prev[i];
                let up_left = if i >= bpp { prev[i - bpp] } else { 0 };
                let pred = match kind {
                    0 => 0,
                    1 => left,
                    2 => up,
                    3 => ((u16::from(left) + u16::from(up)) >> 1) as u8,
                    4 => paeth(left, up, up_left),
                    _ => unreachable!(),
                };
                row[i] = row[i].wrapping_add(pred);
            }
        }
        for bpp in [1, 2, 3, 4, 6, 8] {
            for width in [0, 1, 2, 7, 17, 64] {
                let len = width * bpp;
                let prev: Vec<u8> = (0..len).map(|i| ((i * 73 + 17) & 0xff) as u8).collect();
                let src: Vec<u8> = (0..len).map(|i| ((i * 199 + 41) & 0xff) as u8).collect();
                for kind in 0..=4u8 {
                    let mut fast = src.clone();
                    let mut expected = src.clone();
                    unfilter(kind, &mut fast, &prev, bpp).unwrap();
                    scalar_unfilter(kind, &mut expected, &prev, bpp);
                    assert_eq!(fast, expected, "kind={kind} bpp={bpp} len={len}");
                }
            }
        }
    }
}
