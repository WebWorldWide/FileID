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

/// The passes the image data holds, as (x0, y0, dx, dy): one for a plain image, Adam7's seven for an interlaced one.
fn passes(header: &Header) -> &'static [(u32, u32, u32, u32)] {
    if header.interlaced { &ADAM7 } else { &[(0, 0, 1, 1)] }
}

fn pass_size(header: &Header, (x0, y0, dx, dy): (u32, u32, u32, u32)) -> (u32, u32) {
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
    let mut total = 0usize;
    for &pass in passes(header) {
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

fn unfilter(kind: u8, row: &mut [u8], prev: &[u8], bpp: usize) -> Result<()> {
    match kind {
        0 => {}
        2 => {
            for (r, &p) in row.iter_mut().zip(prev) {
                *r = r.wrapping_add(p);
            }
        }
        1 | 3 | 4 => match bpp {
            1 => by_pixel::<1>(kind, row, prev),
            2 => by_pixel::<2>(kind, row, prev),
            3 => by_pixel::<3>(kind, row, prev),
            4 => by_pixel::<4>(kind, row, prev),
            6 => by_pixel::<6>(kind, row, prev),
            _ => by_pixel::<8>(kind, row, prev),
        },
        _ => return Err(Error::Invalid("PNG filter type")),
    }
    Ok(())
}

/// Sub, Average and Paeth for `N` bytes a pixel (1, 2, 3, 4, 6 or 8). A row is always whole pixels. Storing each byte
/// as it is made, not the pixel at the end, gave the fewest instructions for every `N`.
#[inline(always)]
fn by_pixel<const N: usize>(kind: u8, row: &mut [u8], prev: &[u8]) {
    let row = row.as_chunks_mut::<N>().0;
    let prev = prev.as_chunks::<N>().0;
    let (mut a, mut c) = ([0u8; N], [0u8; N]);
    match kind {
        1 => {
            for px in row {
                for k in 0..N {
                    a[k] = px[k].wrapping_add(a[k]);
                    px[k] = a[k];
                }
            }
        }
        3 => {
            for (px, up) in row.iter_mut().zip(prev) {
                for k in 0..N {
                    a[k] = px[k].wrapping_add(((u16::from(a[k]) + u16::from(up[k])) >> 1) as u8);
                    px[k] = a[k];
                }
            }
        }
        _ => {
            for (px, up) in row.iter_mut().zip(prev) {
                for k in 0..N {
                    let b = up[k];
                    a[k] = px[k].wrapping_add(paeth(a[k], b, c[k]));
                    px[k] = a[k];
                    c[k] = b;
                }
            }
        }
    }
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
            Color::Indexed if depth == 8 && self.layout.channels() == 4 => {
                for (px, &index) in out.as_chunks_mut::<4>().0.iter_mut().zip(row).take(width) {
                    *px = self.palette[usize::from(index)];
                }
            }
            Color::Indexed if depth == 8 => {
                for (px, &index) in out.as_chunks_mut::<3>().0.iter_mut().zip(row).take(width) {
                    px.copy_from_slice(&self.palette[usize::from(index)][..3]);
                }
            }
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

/// Takes an unfiltered row with its place: `(y, x0, dx, width, row)`.
type Row<'a> = dyn FnMut(u32, u32, u32, usize, &[u8]) + 'a;

/// Where `Parsed::rows` puts each unfiltered row.
enum Rows<'a> {
    /// Appended as soon as they are whole and unfiltered there: for an image that is not interlaced and whose rows
    /// are its pixels.
    Frame(&'a mut Vec<u8>),
    /// Handed over.
    Each(&'a mut Row<'a>),
}

/// A PNG's header, colour tables and image data, accepted by the same checks whichever way its pixels are decoded.
struct Parsed<'a> {
    header: Header,
    palette: Option<&'a [u8]>,
    trns: Option<Vec<u8>>,
    idat: Vec<&'a [u8]>,
    layout: Layout,
    raw_len: usize,
}

pub(crate) fn check_limits(bytes: &[u8], limits: &Limits) -> Result<()> {
    parse(bytes, limits, true).map(drop)
}

fn parse<'a>(bytes: &'a [u8], limits: &Limits, check_full_frame: bool) -> Result<Parsed<'a>> {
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
    if check_full_frame {
        limits.check(header.width, header.height, out_px)?;
        if (raw_len as u64).saturating_add(u64::from(header.width) * u64::from(header.height) * out_px)
            > limits.max_alloc
        {
            return Err(Error::LimitExceeded("image allocation"));
        }
    } else {
        limits.check(header.width, header.height, 0)?;
    }
    Ok(Parsed {
        header,
        palette,
        trns,
        idat,
        layout,
        raw_len,
    })
}

impl Parsed<'_> {
    fn expander(&self) -> Expander<'_> {
        Expander {
            header: &self.header,
            trns: self.trns.as_deref(),
            palette: rgba_palette(self.palette.unwrap_or(&[]), self.trns.as_deref().unwrap_or(&[])),
            layout: self.layout,
        }
    }

    /// Inflates and unfilters the image data a row at a time, each row in place in the inflate buffer once the decoder
    /// no longer reads it. For `Each` the buffer slides and holds the 32 KiB window and at most two rows more; for
    /// `Frame` it holds the whole stream, as the old whole-stream decode did, and is returned. An inflate error comes
    /// first, then a short stream, then a bad filter, as when the whole stream was inflated before any row was unfiltered.
    fn rows(&self, mut to: Rows<'_>) -> Result<Vec<u8>> {
        let header = &self.header;
        let joined;
        let stream: &[u8] = if self.idat.len() == 1 {
            self.idat[0]
        } else {
            joined = self.idat.concat();
            &joined
        };
        let bpp = (header.color.samples() * usize::from(header.depth)).div_ceil(8).max(1);
        let mut passes = passes(header)
            .iter()
            .map(|&pass| (pass, pass_size(header, pass)))
            .filter(|&(_, (w, h))| w > 0 && h > 0)
            .map(|(pass, (w, h))| (pass, (w, h), row_bytes(w, header)));
        let mut pass = passes.next();
        let full = row_bytes(header.width, header);
        let mut zero = Vec::new();
        // Output offsets of the next row's filter byte and of the previous row of this pass.
        let (mut next, mut prev, mut r) = (0, None, 0);
        let mut failed = false;
        let mut sink = |buffer: &mut [u8], base: usize, ready: usize| {
            let whole = if let Rows::Frame(_) = to { buffer.len() } else { ready };
            while let Some(((x0, y0, dx, dy), (w, h), stride)) = pass {
                let start = next + 1 - base;
                if start + stride > whole {
                    break;
                }
                if !failed {
                    let mut kind = buffer[start - 1];
                    if prev.is_none() {
                        // Above the first row is zero: Up adds nothing and Paeth picks the left byte.
                        kind = match kind {
                            2 => 0,
                            4 => 1,
                            _ => kind,
                        };
                        if kind == 3 && zero.is_empty() {
                            zero = vec![0u8; full];
                        }
                    }
                    match &mut to {
                        Rows::Frame(frame) => {
                            frame.extend_from_slice(&buffer[start..start + stride]);
                            let (done, line) = frame.split_at_mut(r as usize * stride);
                            let above = if r > 0 { &done[done.len() - stride..] } else { &zero[..] };
                            failed = unfilter(kind, line, above, bpp).is_err();
                        }
                        Rows::Each(row) => {
                            let (done, line) = buffer.split_at_mut(start);
                            let line = &mut line[..stride];
                            let above = match prev {
                                Some(at) => &done[at - base..at - base + stride],
                                None => &zero[..],
                            };
                            failed = unfilter(kind, line, above, bpp).is_err();
                            if !failed {
                                row(y0 + r * dy, x0, dx, w as usize, line);
                            }
                        }
                    }
                }
                prev = Some(next + 1);
                next += stride + 1;
                r += 1;
                if r == h {
                    (r, prev, pass) = (0, None, passes.next());
                }
            }
            match to {
                Rows::Frame(_) => next,
                Rows::Each(_) => prev.unwrap_or(next),
            }
        };
        let (frame, _) = fileid_zip::inflate_with(zlib_payload(stream)?, self.raw_len, 2 * (full + 1), &mut sink)
            .map_err(|_| Error::Invalid("PNG image data"))?;
        if pass.is_some() {
            return Err(Error::Truncated);
        }
        if failed {
            return Err(Error::Invalid("PNG filter type"));
        }
        Ok(frame)
    }
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let png = parse(bytes, limits, true)?;
    let (header, layout) = (&png.header, png.layout);
    let channels = layout.channels();
    let out_stride = header.width as usize * channels;
    // Grey, RGB and their alpha forms at 8 bits, not interlaced: the unfiltered rows are the frame.
    if !header.interlaced && header.depth == 8 && png.trns.is_none() && header.color != Color::Indexed {
        let mut frame = Vec::with_capacity(header.height as usize * out_stride);
        png.rows(Rows::Frame(&mut frame))?;
        return Image::from_raw(header.width, header.height, layout, frame).ok_or(Error::Invalid("PNG size mismatch"));
    }
    let mut image = Image::new(header.width, header.height, layout);
    let expander = png.expander();
    let mut line = Vec::new();
    png.rows(Rows::Each(&mut |y, x0, dx, width, row| {
        if dx == 1 {
            expander.expand(
                row,
                width,
                &mut image.data_mut()[y as usize * out_stride..][..out_stride],
            );
            return;
        }
        line.resize(out_stride, 0);
        expander.expand(row, width, &mut line);
        for (i, pixel) in line.chunks_exact(channels).take(width).enumerate() {
            image.set_pixel(x0 + i as u32 * dx, y, pixel);
        }
    }))?;
    Ok(image)
}

/// `decode`'s pixels at each of `columns` (all under the width) in each of `rows` (all under the height), as an image
/// of `columns.len()` × `rows.len()`. Only two rows of the image are held at a time.
pub(crate) fn decode_samples(bytes: &[u8], limits: &Limits, columns: &[usize], rows: &[usize]) -> Result<Image> {
    let png = parse(bytes, limits, false)?;
    let channels = png.layout.channels();
    let sample_bytes = crate::check_sample_grid(png.header.width, png.header.height, columns, rows, channels, limits)?;
    let full = row_bytes(png.header.width, &png.header);
    let line_bytes = (png.header.width as usize)
        .checked_mul(channels)
        .ok_or(Error::LimitExceeded("image allocation"))?;
    let inflate_window =
        (png.raw_len as u64).min((2u64.saturating_mul(full as u64 + 1)).saturating_add(32 * 1024 + 256 * 1024 + 300));
    let idat_concat = if png.idat.len() > 1 {
        png.idat.iter().map(|c| c.len() as u64).sum::<u64>()
    } else {
        0
    };
    let working_alloc = inflate_window
        .saturating_add(line_bytes as u64)
        .saturating_add(sample_bytes as u64)
        .saturating_add(idat_concat);
    if working_alloc > limits.max_alloc {
        return Err(Error::LimitExceeded("image allocation"));
    }
    let expander = png.expander();
    let mut line = vec![0u8; line_bytes];
    let mut out = Image::new(columns.len() as u32, rows.len() as u32, png.layout);
    if columns.is_empty() || rows.is_empty() {
        return Ok(out);
    }
    let mut sorted_rows = rows.to_vec();
    sorted_rows.sort_unstable();
    sorted_rows.dedup();
    png.rows(Rows::Each(&mut |y, x0, dx, width, row| {
        let (y, x0, dx) = (y as usize, x0 as usize, dx as usize);
        if sorted_rows.binary_search(&y).is_err() {
            return;
        }
        expander.expand(row, width, &mut line);
        for (r, _) in rows.iter().enumerate().filter(|&(_, &sampled)| sampled == y) {
            for (c, &x) in columns.iter().enumerate() {
                if x >= x0 && (x - x0) % dx == 0 {
                    out.set_pixel(c as u32, r as u32, &line[(x - x0) / dx * channels..]);
                }
            }
        }
    }))?;
    Ok(out)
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

fn write_chunk_to(writer: &mut dyn std::io::Write, kind: &[u8; 4], body: &[u8]) -> std::io::Result<()> {
    writer.write_all(&(body.len() as u32).to_be_bytes())?;
    writer.write_all(kind)?;
    writer.write_all(body)?;
    writer.write_all(&deflate::crc32(&[kind, body]).to_be_bytes())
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
    let mut out = Vec::new();
    write(image, &mut out).expect("writing to a Vec cannot fail");
    out
}

/// [`encode`]'s bytes written to `writer` as they are made: the compressed stream goes out a chunk at a time instead of
/// being held whole next to the filtered rows.
pub(crate) fn write(image: &Image, writer: &mut dyn std::io::Write) -> std::io::Result<()> {
    let channels = image.layout().channels();
    let color_type = match image.layout() {
        Layout::Gray => 0u8,
        Layout::GrayAlpha => 4,
        Layout::Rgb => 2,
        Layout::Rgba => 6,
    };
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&image.width().to_be_bytes());
    ihdr.extend_from_slice(&image.height().to_be_bytes());
    ihdr.extend_from_slice(&[8, color_type, 0, 0, 0]);
    writer.write_all(SIGNATURE)?;
    write_chunk_to(writer, b"IHDR", &ihdr)?;
    let stride = image.width() as usize * channels;
    let filtered = if stride == 0 {
        Vec::new()
    } else {
        filter_rows(image.data(), stride, channels)
    };
    let mut part = Vec::with_capacity(IDAT_BYTES);
    let mut written = Ok(());
    deflate::zlib_to(&filtered, &mut |mut bytes: &[u8]| {
        while !bytes.is_empty() {
            let take = bytes.len().min(IDAT_BYTES - part.len());
            part.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if part.len() == IDAT_BYTES {
                if written.is_ok() {
                    written = write_chunk_to(writer, b"IDAT", &part);
                }
                part.clear();
            }
        }
    });
    written?;
    if !part.is_empty() {
        write_chunk_to(writer, b"IDAT", &part)?;
    }
    write_chunk_to(writer, b"IEND", &[])
}

/// Compressed bytes per IDAT chunk.
const IDAT_BYTES: usize = 1 << 20;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_compressing_past_a_mebibyte_is_split_into_full_idat_chunks() {
        let mut state = 0x2545_F491u32;
        let image = Image::from_fn(1024, 512, Layout::Rgba, |_, _| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()
        });
        let mut written = Vec::new();
        image.write_to(&mut written, Format::Png).unwrap();
        assert_eq!(written, encode(&image));
        assert_eq!(decode(&written, &Limits::default()).unwrap(), image);
        let mut idat = Vec::new();
        let mut at = SIGNATURE.len();
        while at < written.len() {
            let len = u32::from_be_bytes(written[at..at + 4].try_into().unwrap()) as usize;
            if &written[at + 4..at + 8] == b"IDAT" {
                idat.push(len);
            }
            at += 12 + len;
        }
        assert!(idat.len() > 2, "{idat:?}");
        assert!(idat[..idat.len() - 1].iter().all(|&len| len == IDAT_BYTES), "{idat:?}");
    }

    #[test]
    fn check_limits_refuses_from_the_header_what_decode_refuses() {
        let png = |w: u32, h: u32| {
            let mut ihdr = w.to_be_bytes().to_vec();
            ihdr.extend(h.to_be_bytes());
            ihdr.extend([8, 2, 0, 0, 0]);
            let mut out = SIGNATURE.to_vec();
            write_chunk_to(&mut out, b"IHDR", &ihdr).unwrap();
            write_chunk_to(&mut out, b"IDAT", &[0x78, 0x01]).unwrap();
            write_chunk_to(&mut out, b"IEND", &[]).unwrap();
            out
        };
        // 9,500 × 9,500 RGB under the pixel cap: 271 MB of filtered rows plus a 271 MB frame is over 512 MiB.
        let limits = Limits {
            max_pixels: 100_000_000,
            ..Limits::default()
        };
        let refused = Err(Error::LimitExceeded("image allocation"));
        assert_eq!(crate::check_limits(&png(9500, 9500), &limits), refused);
        assert_eq!(decode(&png(9500, 9500), &limits).err(), refused.err());
        assert_eq!(crate::check_limits(&png(9000, 9000), &limits), Ok(()));
        assert_eq!(
            crate::check_limits(&png(10_001, 10_000), &limits),
            Err(Error::LimitExceeded("image pixel count"))
        );
    }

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
                    // The first row of a pass: Up and Paeth become None and Sub, which need no row above.
                    let mut first = src.clone();
                    let mut expected = src.clone();
                    let shortcut = [0, 1, 0, 3, 1][kind as usize];
                    let zero = vec![0u8; if shortcut == 3 { len } else { 0 }];
                    unfilter(shortcut, &mut first, &zero, bpp).unwrap();
                    scalar_unfilter(kind, &mut expected, &vec![0u8; len], bpp);
                    assert_eq!(first, expected, "first row kind={kind} bpp={bpp} len={len}");
                }
            }
        }
    }

    #[test]
    fn multi_idat_png_with_zero_and_one_byte_chunks_streams_identically() {
        for layout in [Layout::Rgb, Layout::Rgba, Layout::Gray] {
            let image = Image::from_fn(43, 31, layout, |x, y| {
                [(x * 7 + y) as u8, (y * 13) as u8, (x ^ y) as u8, ((x + y) * 3) as u8]
            });
            let single = encode(&image);
            let mut pos = SIGNATURE.len();
            let mut ihdr = Vec::new();
            let mut zlib = Vec::new();
            while pos < single.len() {
                let len = u32::from_be_bytes(single[pos..pos + 4].try_into().unwrap()) as usize;
                let kind = &single[pos + 4..pos + 8];
                let body = &single[pos + 8..pos + 8 + len];
                if kind == b"IHDR" {
                    ihdr = body.to_vec();
                } else if kind == b"IDAT" {
                    zlib.extend_from_slice(body);
                }
                pos += 12 + len;
            }

            let mut split = SIGNATURE.to_vec();
            write_chunk_to(&mut split, b"IHDR", &ihdr).unwrap();
            // Split zlib across a 0-byte IDAT, a 1-byte IDAT (splitting the zlib header!), and 29-byte IDATs.
            write_chunk_to(&mut split, b"IDAT", &[]).unwrap();
            write_chunk_to(&mut split, b"IDAT", &zlib[..1]).unwrap();
            for part in zlib[1..].chunks(29) {
                write_chunk_to(&mut split, b"IDAT", part).unwrap();
            }
            write_chunk_to(&mut split, b"IEND", &[]).unwrap();

            assert_eq!(decode(&split, &Limits::default()).unwrap(), image, "{layout:?}");
            let cols: Vec<usize> = (0..9).map(|i| i * 43 / 9).collect();
            let rows: Vec<usize> = (0..8).map(|i| i * 31 / 8).collect();
            let sampled = decode_samples(&split, &Limits::default(), &cols, &rows).unwrap();
            for (r, &y) in rows.iter().enumerate() {
                for (c, &x) in cols.iter().enumerate() {
                    assert_eq!(sampled.pixel(c as u32, r as u32), image.pixel(x as u32, y as u32));
                }
            }
        }
    }

    #[test]
    fn over_50mp_png_streams_samples_and_enforces_header_and_row_guards() {
        // Synthesize a compact valid 10,000 x 6,000 (60 MP) RGB PNG using fixed-Huffman LZ77 (~1 MB in memory).
        let (w, h) = (10_000u32, 6_000u32);
        let row_bytes = w as usize * 3 + 1;
        let mut zlib = vec![0x78u8, 0x01];
        let (mut acc, mut nbits) = (0u64, 0u32);
        let mut put_lsb = |val: u32, bits: u32| {
            acc |= u64::from(val) << nbits;
            nbits += bits;
            while nbits >= 8 {
                zlib.push(acc as u8);
                acc >>= 8;
                nbits -= 8;
            }
        };
        let put_lit = |put_lsb: &mut dyn FnMut(u32, u32), sym: u8| {
            if sym <= 143 {
                let code = (u32::from(sym) + 0x30).reverse_bits() >> 24;
                put_lsb(code, 8);
            } else {
                let code = (u32::from(sym) - 144 + 0x190).reverse_bits() >> 23;
                put_lsb(code, 9);
            }
        };
        // BFINAL=1, BTYPE=01 (fixed Huffman)
        put_lsb(1, 1);
        put_lsb(1, 2);

        let emit_solid_half = |put_lsb: &mut dyn FnMut(u32, u32), rgb: [u8; 3], rows: u32, adler: &mut (u32, u32)| {
            // One row: filter=0 followed by w copies of `rgb`.
            let mut row_pattern = Vec::with_capacity(row_bytes);
            row_pattern.push(0);
            for _ in 0..w {
                row_pattern.extend_from_slice(&rgb);
            }
            for _ in 0..rows {
                for &b in &row_pattern {
                    adler.0 = (adler.0 + u32::from(b)) % 65521;
                    adler.1 = (adler.1 + adler.0) % 65521;
                }
            }
            // Emit first row's filter byte (0) and first pixel [r, g, b] as literals, then 258-byte matches at dist=3.
            // Subsequent rows start with filter byte 0, then repeat `rgb`.
            for _ in 0..rows {
                put_lit(put_lsb, 0);
                put_lit(put_lsb, rgb[0]);
                put_lit(put_lsb, rgb[1]);
                put_lit(put_lsb, rgb[2]);
                let mut rem = w as usize * 3 - 3;
                while rem >= 258 {
                    // Symbol 285 (len=258): code 285 -> 0b11000101 reversed in 8 bits = 0b10100011 = 0xA3
                    put_lsb((285u32 - 280 + 0b11000000).reverse_bits() >> 24, 8);
                    // Distance 3 -> dist code 2: 5 bits reversed
                    put_lsb(2u32.reverse_bits() >> 27, 5);
                    rem -= 258;
                }
                while rem > 0 {
                    let take = rem.min(3);
                    for c in &rgb[3 - take..] {
                        let _ = c;
                    }
                    put_lit(put_lsb, rgb[0]);
                    if rem >= 2 {
                        put_lit(put_lsb, rgb[1]);
                    }
                    if rem >= 3 {
                        put_lit(put_lsb, rgb[2]);
                    }
                    rem -= take;
                }
            }
        };
        let mut adler = (1u32, 0u32);
        emit_solid_half(&mut put_lsb, [200, 40, 90], h / 2, &mut adler);
        emit_solid_half(&mut put_lsb, [30, 170, 220], h / 2, &mut adler);
        // End-of-block symbol 256: 7 bits 0000000
        put_lsb(0, 7);
        if nbits > 0 {
            zlib.push(acc as u8);
        }
        let checksum = (adler.1 << 16) | adler.0;
        zlib.extend_from_slice(&checksum.to_be_bytes());

        let mut ihdr = w.to_be_bytes().to_vec();
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        let mut png = SIGNATURE.to_vec();
        write_chunk_to(&mut png, b"IHDR", &ihdr).unwrap();
        for chunk in zlib.chunks(64 * 1024) {
            write_chunk_to(&mut png, b"IDAT", chunk).unwrap();
        }
        write_chunk_to(&mut png, b"IEND", &[]).unwrap();

        let cap_50mp = Limits {
            max_pixels: 50_000_000,
            ..Limits::default()
        };
        assert_eq!(
            decode(&png, &cap_50mp).err(),
            Some(Error::LimitExceeded("image pixel count"))
        );

        let stream_limits = Limits {
            max_pixels: 128_000_000,
            max_alloc: 4 * 1024 * 1024,
            ..Limits::default()
        };
        let sampled = decode_samples(&png, &stream_limits, &[5, 9995], &[500, 4500]).unwrap();
        assert_eq!(sampled.pixel(0, 0), &[200, 40, 90]);
        assert_eq!(sampled.pixel(1, 1), &[30, 170, 220]);

        let too_tight = Limits {
            max_pixels: 128_000_000,
            max_alloc: 4096,
            ..Limits::default()
        };
        assert_eq!(
            decode_samples(&png, &too_tight, &[0], &[0]).err(),
            Some(Error::LimitExceeded("image allocation"))
        );
    }
}
