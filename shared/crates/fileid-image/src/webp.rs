//! WebP: lossy (VP8 through `fileid-video`, fancy chroma upsampling), lossless (VP8L), lossy with an ALPH chunk, and
//! the first frame of an animation composited onto a transparent canvas. Output is RGBA when the file says it has
//! alpha, RGB otherwise.

use crate::bitmap::{Image, Layout};
use crate::{Error, Format, Info, Limits, Result};

const MAX_SIDE: u32 = 16384;

struct Chunk<'a> {
    id: [u8; 4],
    data: &'a [u8],
    complete: bool,
}

impl<'a> Chunk<'a> {
    fn body(&self) -> Result<&'a [u8]> {
        if self.complete {
            Ok(self.data)
        } else {
            Err(Error::Truncated)
        }
    }
}

/// Reads the chunk header at `pos`; the body is clipped to the end of the file.
fn chunk_at(bytes: &[u8], pos: usize) -> Option<(Chunk<'_>, usize)> {
    let head = bytes.get(pos..pos.checked_add(8)?)?;
    let id: [u8; 4] = head[..4].try_into().unwrap();
    let size = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
    let start = pos + 8;
    let end = start.saturating_add(size);
    let data = bytes.get(start..end.min(bytes.len()))?;
    Some((
        Chunk {
            id,
            data,
            complete: end <= bytes.len(),
        },
        start.saturating_add(size + (size & 1)),
    ))
}

enum Kind<'a> {
    Lossy(&'a [u8]),
    Lossless(&'a [u8]),
    Extended {
        alpha: bool,
        animation: bool,
        chunks: Vec<Chunk<'a>>,
    },
}

struct Parsed<'a> {
    width: u32,
    height: u32,
    has_alpha: bool,
    kind: Kind<'a>,
}

fn u24(b: &[u8]) -> u32 {
    u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16
}

fn parse(bytes: &[u8]) -> Result<Parsed<'_>> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err(Error::Invalid("not a WebP"));
    }
    let riff_size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let (first, next) = chunk_at(bytes, 12).ok_or(Error::Truncated)?;
    match &first.id {
        b"VP8 " => {
            let d = first.data;
            if d.len() < 10 {
                return Err(Error::Truncated);
            }
            if u24(d) & 1 != 0 {
                return Err(Error::Unsupported("WebP whose VP8 frame is not a key frame"));
            }
            if d[3..6] != [0x9D, 0x01, 0x2A] {
                return Err(Error::Invalid("VP8 start code"));
            }
            let width = u32::from(u16::from_le_bytes([d[6], d[7]]) & 0x3FFF);
            let height = u32::from(u16::from_le_bytes([d[8], d[9]]) & 0x3FFF);
            if width == 0 || height == 0 {
                return Err(Error::Invalid("WebP dimensions"));
            }
            Ok(Parsed {
                width,
                height,
                has_alpha: false,
                kind: Kind::Lossy(first.body()?),
            })
        }
        b"VP8L" => {
            let d = first.data;
            if d.len() < 5 {
                return Err(Error::Truncated);
            }
            if d[0] != 0x2F {
                return Err(Error::Invalid("VP8L signature"));
            }
            let header = u32::from_le_bytes(d[1..5].try_into().unwrap());
            if header >> 29 != 0 {
                return Err(Error::Invalid("VP8L version"));
            }
            Ok(Parsed {
                width: (1 + header) & 0x3FFF,
                height: (1 + (header >> 14)) & 0x3FFF,
                has_alpha: (header >> 28) & 1 != 0,
                kind: Kind::Lossless(first.body()?),
            })
        }
        b"VP8X" => {
            let d = first.data;
            if d.len() < 10 {
                return Err(Error::Truncated);
            }
            let flags = d[0];
            let width = u24(&d[4..7]) + 1;
            let height = u24(&d[7..10]) + 1;
            if width.checked_mul(height).is_none() {
                return Err(Error::LimitExceeded("WebP canvas"));
            }
            let (alpha, exif, xmp, animation) = (
                flags & 0x10 != 0,
                flags & 0x08 != 0,
                flags & 0x04 != 0,
                flags & 0x02 != 0,
            );
            let mut chunks = Vec::new();
            let mut pos = next;
            let end = pos.saturating_add(riff_size.saturating_sub(12));
            while pos < end {
                let Some((chunk, after)) = chunk_at(bytes, pos) else {
                    break;
                };
                if chunk.id == *b"ANMF" && chunk.data.len() < 24 {
                    return Err(Error::Invalid("WebP ANMF chunk is too small"));
                }
                chunks.push(chunk);
                pos = after;
            }
            let has = |id: &[u8; 4]| chunks.iter().any(|c| &c.id == id);
            if animation && (!has(b"ANIM") || !has(b"ANMF"))
                || exif && !has(b"EXIF")
                || xmp && !has(b"XMP ")
                || !animation && has(b"VP8 ") == has(b"VP8L")
            {
                return Err(Error::Invalid("WebP is missing a chunk its header announces"));
            }
            if animation {
                let anim = chunks.iter().find(|c| &c.id == b"ANIM").unwrap();
                if anim.data.len() != 6 {
                    return Err(Error::Invalid("WebP ANIM chunk size"));
                }
            }
            Ok(Parsed {
                width,
                height,
                has_alpha: alpha,
                kind: Kind::Extended {
                    alpha,
                    animation,
                    chunks,
                },
            })
        }
        _ => Err(Error::Invalid("WebP first chunk")),
    }
}

pub(crate) fn info(bytes: &[u8]) -> Result<Info> {
    let p = parse(bytes)?;
    let layout = if p.has_alpha { Layout::Rgba } else { Layout::Rgb };
    Ok(Info {
        format: Format::WebP,
        width: p.width,
        height: p.height,
        layout,
        bits: 8,
    })
}

pub(crate) fn icc_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    match parse(bytes).ok()?.kind {
        Kind::Extended { chunks, .. } => chunks.iter().find(|c| &c.id == b"ICCP").map(|c| c.data.to_vec()),
        _ => None,
    }
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let p = parse(bytes)?;
    let layout = if p.has_alpha { Layout::Rgba } else { Layout::Rgb };
    limits.check(p.width, p.height, 4 + layout.channels() as u64)?;
    let (w, h) = (p.width, p.height);
    let rgba = match p.kind {
        Kind::Lossy(data) => {
            let mut out = vec![0u8; w as usize * h as usize * 3];
            lossy(data, w, h, 3, &mut out, limits)?;
            return Ok(Image::from_raw(w, h, Layout::Rgb, out).unwrap());
        }
        Kind::Lossless(data) => lossless(data, w, h, limits)?,
        Kind::Extended {
            animation: true,
            alpha,
            chunks,
        } => {
            let canvas = first_frame(&chunks, w, h, limits)?;
            if alpha {
                canvas
            } else {
                return Ok(Image::from_raw(w, h, Layout::Rgba, canvas)
                    .unwrap()
                    .to_layout(Layout::Rgb));
            }
        }
        Kind::Extended { alpha, chunks, .. } => {
            let find = |id: &[u8; 4]| chunks.iter().find(|c| &c.id == id);
            if let Some(vp8l) = find(b"VP8L") {
                lossless(vp8l.body()?, w, h, limits)?
            } else {
                let vp8 = find(b"VP8 ").ok_or(Error::Invalid("WebP has no image chunk"))?;
                if !alpha {
                    let mut out = vec![0u8; w as usize * h as usize * 3];
                    lossy(vp8.body()?, w, h, 3, &mut out, limits)?;
                    return Ok(Image::from_raw(w, h, Layout::Rgb, out).unwrap());
                }
                let alph = find(b"ALPH").ok_or(Error::Invalid("WebP alpha chunk is missing"))?;
                lossy_with_alpha(vp8.body()?, alph.body()?, w, h, limits)?
            }
        }
    };
    let image = Image::from_raw(w, h, Layout::Rgba, rgba).ok_or(Error::Invalid("WebP output size"))?;
    Ok(if p.has_alpha {
        image
    } else {
        image.to_layout(Layout::Rgb)
    })
}

pub(crate) fn decode_samples(bytes: &[u8], limits: &Limits, columns: &[usize], rows: &[usize]) -> Result<Image> {
    let p = parse(bytes)?;
    let layout = if p.has_alpha { Layout::Rgba } else { Layout::Rgb };
    let channels = layout.channels();
    limits.check(p.width, p.height, 0)?;
    let sample_bytes = crate::check_sample_grid(p.width, p.height, columns, rows, channels, limits)?;
    let (w, h) = (p.width, p.height);
    if columns.is_empty() || rows.is_empty() {
        return Ok(Image::new(columns.len() as u32, rows.len() as u32, layout));
    }
    let mut out = vec![0u8; sample_bytes];
    let grid = SampleGrid { columns, rows };
    match p.kind {
        Kind::Lossy(data) => {
            lossy_samples(data, w, h, channels, &mut out, grid, limits)?;
        }
        Kind::Lossless(data) => {
            lossless_samples(data, w, h, channels, &mut out, grid, limits)?;
        }
        Kind::Extended {
            animation: true,
            alpha,
            chunks,
        } => {
            first_frame_samples(&chunks, w, h, alpha, &mut out, grid, limits)?;
        }
        Kind::Extended { alpha, chunks, .. } => {
            let find = |id: &[u8; 4]| chunks.iter().find(|c| &c.id == id);
            if let Some(vp8l) = find(b"VP8L") {
                lossless_samples(vp8l.body()?, w, h, channels, &mut out, grid, limits)?;
            } else {
                let vp8 = find(b"VP8 ").ok_or(Error::Invalid("WebP has no image chunk"))?;
                if !alpha {
                    lossy_samples(vp8.body()?, w, h, channels, &mut out, grid, limits)?;
                } else {
                    let alph = find(b"ALPH").ok_or(Error::Invalid("WebP alpha chunk is missing"))?;
                    lossy_samples(vp8.body()?, w, h, 4, &mut out, grid, limits)?;
                    apply_alpha_samples(alph.body()?, w, h, &mut out, columns, rows, limits)?;
                }
            }
        }
    }
    Image::from_raw(columns.len() as u32, rows.len() as u32, layout, out).ok_or(Error::Invalid("WebP output size"))
}

#[derive(Clone, Copy)]
struct SampleGrid<'a> {
    columns: &'a [usize],
    rows: &'a [usize],
}

fn check_vp8_alloc(width: u32, height: u32, extra_bytes: usize, limits: &Limits) -> Result<()> {
    let yuv_bytes = u64::from(width).saturating_mul(u64::from(height)).saturating_mul(3) / 2;
    if yuv_bytes.saturating_add(extra_bytes as u64) > limits.max_alloc {
        return Err(Error::LimitExceeded("VP8 frame"));
    }
    Ok(())
}

fn lossy_samples(
    data: &[u8],
    width: u32,
    height: u32,
    bpp: usize,
    out: &mut [u8],
    grid: SampleGrid<'_>,
    limits: &Limits,
) -> Result<()> {
    check_vp8_alloc(width, height, out.len(), limits)?;
    let mut decoder = fileid_video::codec::vp8::Decoder::with_max_pixels(limits.max_pixels.min(1 << 28));
    decoder.decode_frame(data).map_err(|e| match e {
        fileid_video::Error::Truncated => Error::Truncated,
        fileid_video::Error::LimitExceeded(_) => Error::LimitExceeded("VP8 frame"),
        _ => Error::Invalid("VP8 frame"),
    })?;
    let planes = decoder.output().map_err(|_| Error::Invalid("VP8 frame"))?;
    if planes.width != width || planes.height != height {
        return Err(Error::Invalid("VP8 frame size differs from the WebP header"));
    }
    let (w, h) = (width as usize, height as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let (yp, up, vp) = (&planes.planes[0].data, &planes.planes[1].data, &planes.planes[2].data);
    let stride = grid.columns.len() * bpp;
    for (r, &row) in grid.rows.iter().enumerate() {
        for (c, &x) in grid.columns.iter().enumerate() {
            let rgb = yuv_pixel(yp, up, vp, w, cw, ch, x, row);
            let at = r * stride + c * bpp;
            out[at..at + 3].copy_from_slice(&rgb);
            if bpp == 4 {
                out[at + 3] = 0xFF;
            }
        }
    }
    Ok(())
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn yuv_pixel(y: &[u8], u: &[u8], v: &[u8], width: usize, cw: usize, ch: usize, x: usize, row: usize) -> [u8; 3] {
    let near_r = row / 2;
    let far_r = if row % 2 == 1 {
        (near_r + 1).min(ch - 1)
    } else {
        near_r.saturating_sub(1)
    };
    let near_c = x / 2;
    let far_c = if x % 2 == 1 {
        (near_c + 1).min(cw - 1)
    } else {
        near_c.saturating_sub(1)
    };
    let (a, b, c, d) = (
        near_r * cw + near_c,
        near_r * cw + far_c,
        far_r * cw + near_c,
        far_r * cw + far_c,
    );
    let uu = fancy(u[a], u[b], u[c], u[d]);
    let vv = fancy(v[a], v[b], v[c], v[d]);
    let yy = mulhi(y[row * width + x], 19077);
    [
        clip(yy + mulhi(vv, 26149) - 14234),
        clip(yy - mulhi(uu, 6419) - mulhi(vv, 13320) + 8708),
        clip(yy + mulhi(uu, 33050) - 17685),
    ]
}

fn lossy(data: &[u8], width: u32, height: u32, bpp: usize, out: &mut [u8], limits: &Limits) -> Result<()> {
    let mut decoder = fileid_video::codec::vp8::Decoder::with_max_pixels(limits.max_pixels.min(1 << 28));
    decoder.decode_frame(data).map_err(|e| match e {
        fileid_video::Error::Truncated => Error::Truncated,
        fileid_video::Error::LimitExceeded(_) => Error::LimitExceeded("VP8 frame"),
        _ => Error::Invalid("VP8 frame"),
    })?;
    let planes = decoder.output().map_err(|_| Error::Invalid("VP8 frame"))?;
    if planes.width != width || planes.height != height {
        return Err(Error::Invalid("VP8 frame size differs from the WebP header"));
    }
    yuv_to_rgb(
        &planes.planes[0].data,
        &planes.planes[1].data,
        &planes.planes[2].data,
        width as usize,
        height as usize,
        bpp,
        out,
    );
    Ok(())
}

fn lossy_with_alpha(vp8: &[u8], alph: &[u8], width: u32, height: u32, limits: &Limits) -> Result<Vec<u8>> {
    let mut out = vec![0u8; width as usize * height as usize * 4];
    lossy(vp8, width, height, 4, &mut out, limits)?;
    apply_alpha(alph, width, height, &mut out, limits)?;
    Ok(out)
}

#[inline]
fn clip(v: i32) -> u8 {
    (v >> 6).clamp(0, 255) as u8
}

#[inline]
fn mulhi(v: u8, c: u16) -> i32 {
    ((u32::from(v) * u32::from(c)) >> 8) as i32
}

#[inline]
fn fancy(near: u8, side: u8, other_row: u8, diagonal: u8) -> u8 {
    ((9 * u16::from(near) + 3 * u16::from(side) + 3 * u16::from(other_row) + u16::from(diagonal) + 8) / 16) as u8
}

/// Bilinear ("fancy") chroma upsampling and BT.601 conversion as libwebp does it.
fn yuv_to_rgb(y: &[u8], u: &[u8], v: &[u8], width: usize, height: usize, bpp: usize, out: &mut [u8]) {
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    let mut u_row = vec![0u8; width];
    let mut v_row = vec![0u8; width];
    for row in 0..height {
        let near_r = row / 2;
        let far_r = if row % 2 == 1 {
            (near_r + 1).min(ch - 1)
        } else {
            near_r.saturating_sub(1)
        };
        for x in 0..width {
            let near_c = x / 2;
            let far_c = if x % 2 == 1 {
                (near_c + 1).min(cw - 1)
            } else {
                near_c.saturating_sub(1)
            };
            let (a, b, c, d) = (
                near_r * cw + near_c,
                near_r * cw + far_c,
                far_r * cw + near_c,
                far_r * cw + far_c,
            );
            u_row[x] = fancy(u[a], u[b], u[c], u[d]);
            v_row[x] = fancy(v[a], v[b], v[c], v[d]);
        }
        let y_row = &y[row * width..(row + 1) * width];
        for (x, px) in out[row * width * bpp..(row + 1) * width * bpp]
            .chunks_exact_mut(bpp)
            .enumerate()
        {
            let (yy, uu, vv) = (mulhi(y_row[x], 19077), u_row[x], v_row[x]);
            px[0] = clip(yy + mulhi(vv, 26149) - 14234);
            px[1] = clip(yy - mulhi(uu, 6419) - mulhi(vv, 13320) + 8708);
            px[2] = clip(yy + mulhi(uu, 33050) - 17685);
        }
    }
}

fn apply_alpha(alph: &[u8], width: u32, height: u32, rgba: &mut [u8], limits: &Limits) -> Result<()> {
    let (&info, body) = alph.split_first().ok_or(Error::Truncated)?;
    if (info >> 4) & 3 > 1 {
        return Err(Error::Invalid("WebP alpha preprocessing"));
    }
    let filter = (info >> 2) & 3;
    let (w, h) = (width as usize, height as usize);
    let values = match info & 3 {
        0 => body.get(..w * h).ok_or(Error::Truncated)?.to_vec(),
        1 => {
            let mut reader = Bits::new(body);
            let argb = vp8l_frame(&mut reader, width, height, limits)?;
            argb.as_chunks::<4>().0.iter().map(|p| p[1]).collect()
        }
        _ => return Err(Error::Invalid("WebP alpha compression")),
    };
    for y in 0..h {
        for x in 0..w {
            let at = |xx: usize, yy: usize| rgba[(yy * w + xx) * 4 + 3];
            let predictor = match (filter, x, y) {
                (0, _, _) | (_, 0, 0) => 0,
                (1, 0, _) | (2, 0, _) => at(0, y - 1),
                (1, _, _) => at(x - 1, y),
                (2, _, 0) => at(x - 1, 0),
                (2, _, _) => at(x, y - 1),
                (_, 0, _) => at(0, y - 1),
                (_, _, 0) => at(x - 1, 0),
                _ => (i16::from(at(x - 1, y)) + i16::from(at(x, y - 1)) - i16::from(at(x - 1, y - 1))).clamp(0, 255)
                    as u8,
            };
            rgba[(y * w + x) * 4 + 3] = predictor.wrapping_add(values[y * w + x]);
        }
    }
    Ok(())
}

fn apply_alpha_samples(
    alph: &[u8],
    width: u32,
    height: u32,
    rgba: &mut [u8],
    columns: &[usize],
    rows: &[usize],
    limits: &Limits,
) -> Result<()> {
    let (&info, body) = alph.split_first().ok_or(Error::Truncated)?;
    if (info >> 4) & 3 > 1 {
        return Err(Error::Invalid("WebP alpha preprocessing"));
    }
    let filter = (info >> 2) & 3;
    let (w, h) = (width as usize, height as usize);
    let raw_slice: &[u8];
    let owned_argb: Vec<u8>;
    let step = match info & 3 {
        0 => {
            raw_slice = body.get(..w * h).ok_or(Error::Truncated)?;
            1
        }
        1 => {
            let mut reader = Bits::new(body);
            owned_argb = vp8l_frame(&mut reader, width, height, limits)?;
            raw_slice = &owned_argb;
            4
        }
        _ => return Err(Error::Invalid("WebP alpha compression")),
    };
    let val_at = |x: usize, y: usize| -> u8 {
        if step == 1 {
            raw_slice[y * w + x]
        } else {
            raw_slice[(y * w + x) * 4 + 1]
        }
    };
    let stride = columns.len() * 4;
    if filter == 0 {
        for (r, &y) in rows.iter().enumerate() {
            for (c, &x) in columns.iter().enumerate() {
                rgba[r * stride + c * 4 + 3] = val_at(x, y);
            }
        }
        return Ok(());
    }
    if (w as u64) * 2 > limits.max_alloc {
        return Err(Error::LimitExceeded("image allocation"));
    }
    let max_y = rows.iter().copied().max().unwrap_or(0);
    let mut prev = vec![0u8; w];
    let mut curr = vec![0u8; w];
    for y in 0..=max_y {
        for x in 0..w {
            let predictor = match (filter, x, y) {
                (_, 0, 0) => 0,
                (1, 0, _) | (2, 0, _) => prev[0],
                (1, _, _) => curr[x - 1],
                (2, _, 0) => curr[x - 1],
                (2, _, _) => prev[x],
                (_, 0, _) => prev[0],
                (_, _, 0) => curr[x - 1],
                _ => (i16::from(curr[x - 1]) + i16::from(prev[x]) - i16::from(prev[x - 1])).clamp(0, 255) as u8,
            };
            curr[x] = predictor.wrapping_add(val_at(x, y));
        }
        for (r, _) in rows.iter().enumerate().filter(|&(_, &ry)| ry == y) {
            for (c, &x) in columns.iter().enumerate() {
                rgba[r * stride + c * 4 + 3] = curr[x];
            }
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    Ok(())
}

fn first_frame_samples(
    chunks: &[Chunk<'_>],
    width: u32,
    height: u32,
    canvas_alpha: bool,
    out: &mut [u8],
    grid: SampleGrid<'_>,
    limits: &Limits,
) -> Result<()> {
    let anmf = chunks.iter().find(|c| &c.id == b"ANMF").unwrap();
    let d = anmf.body()?;
    let fx = u24(&d[0..3]) * 2;
    let fy = u24(&d[3..6]) * 2;
    let fw = u24(&d[6..9]) + 1;
    let fh = u24(&d[9..12]) + 1;
    if fw > MAX_SIDE || fh > MAX_SIDE {
        return Err(Error::LimitExceeded("WebP frame"));
    }
    if fx + fw > width || fy + fh > height {
        return Err(Error::Invalid("WebP frame lies outside the canvas"));
    }
    let blending = d[15] & 0x02 == 0;
    let (first, after) = chunk_at(d, 16).ok_or(Error::Truncated)?;
    let (fx_u, fy_u, fw_u, fh_u) = (fx as usize, fy as usize, fw as usize, fh as usize);
    let mut local_cols = Vec::new();
    let mut col_map = Vec::new();
    for (ci, &cx) in grid.columns.iter().enumerate() {
        if cx >= fx_u && cx < fx_u + fw_u {
            local_cols.push(cx - fx_u);
            col_map.push(ci);
        }
    }
    let mut local_rows = Vec::new();
    let mut row_map = Vec::new();
    for (ri, &cy) in grid.rows.iter().enumerate() {
        if cy >= fy_u && cy < fy_u + fh_u {
            local_rows.push(cy - fy_u);
            row_map.push(ri);
        }
    }
    if local_cols.is_empty() || local_rows.is_empty() {
        return Ok(());
    }
    let local_grid = SampleGrid {
        columns: &local_cols,
        rows: &local_rows,
    };
    let (frame_samples, frame_alpha) = match &first.id {
        b"VP8 " => {
            let mut rgb = vec![0u8; local_cols.len() * local_rows.len() * 3];
            lossy_samples(first.body()?, fw, fh, 3, &mut rgb, local_grid, limits)?;
            (rgb, false)
        }
        b"VP8L" => {
            let mut rgba = vec![0u8; local_cols.len() * local_rows.len() * 4];
            lossless_samples(first.body()?, fw, fh, 4, &mut rgba, local_grid, limits)?;
            (rgba, true)
        }
        b"ALPH" => {
            let (vp8, _) = chunk_at(d, after).ok_or(Error::Truncated)?;
            if vp8.id != *b"VP8 " {
                return Err(Error::Invalid("WebP ALPH chunk is not followed by VP8"));
            }
            let mut rgba = vec![0u8; local_cols.len() * local_rows.len() * 4];
            lossy_samples(vp8.body()?, fw, fh, 4, &mut rgba, local_grid, limits)?;
            apply_alpha_samples(first.body()?, fw, fh, &mut rgba, &local_cols, &local_rows, limits)?;
            (rgba, true)
        }
        _ => return Err(Error::Invalid("WebP frame chunk")),
    };
    let fbpp = if frame_alpha { 4 } else { 3 };
    let obpp = if canvas_alpha { 4 } else { 3 };
    let full_size = fx_u == 0 && fy_u == 0 && fw_u == width as usize && fh_u == height as usize;
    let out_stride = grid.columns.len() * obpp;
    let frame_stride = local_cols.len() * fbpp;
    for (lr, &ri) in row_map.iter().enumerate() {
        for (lc, &ci) in col_map.iter().enumerate() {
            let s = &frame_samples[lr * frame_stride + lc * fbpp..][..fbpp];
            let src = [s[0], s[1], s[2], if frame_alpha { s[3] } else { 0xFF }];
            let px = if frame_alpha && blending && !(full_size && !blending) {
                blend(src, [0, 0, 0, 0])
            } else {
                src
            };
            let at = ri * out_stride + ci * obpp;
            out[at..at + obpp].copy_from_slice(&px[..obpp]);
        }
    }
    Ok(())
}

fn div_by_255(v: u32) -> u32 {
    (((v + 0x80) >> 8) + v + 0x80) >> 8
}

/// Non-premultiplied "source over" as image-webp computes it.
fn blend(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let src_a = src[3];
    if src_a == 0 {
        return dst;
    }
    let dst_a = div_by_255(u32::from(dst[3]) * (255 - u32::from(src_a)));
    let blend_a = u32::from(src_a) + dst_a;
    let scale = (1u32 << 24) / blend_a;
    let channel = |i: usize| {
        let unscaled = u32::from(src[i]) * u32::from(src_a) + u32::from(dst[i]) * dst_a;
        ((u64::from(unscaled) * u64::from(scale)) >> 24) as u8
    };
    [channel(0), channel(1), channel(2), blend_a as u8]
}

fn first_frame(chunks: &[Chunk<'_>], width: u32, height: u32, limits: &Limits) -> Result<Vec<u8>> {
    let anmf = chunks.iter().find(|c| &c.id == b"ANMF").unwrap();
    let d = anmf.body()?;
    let fx = u24(&d[0..3]) * 2;
    let fy = u24(&d[3..6]) * 2;
    let fw = u24(&d[6..9]) + 1;
    let fh = u24(&d[9..12]) + 1;
    if fw > MAX_SIDE || fh > MAX_SIDE {
        return Err(Error::LimitExceeded("WebP frame"));
    }
    if fx + fw > width || fy + fh > height {
        return Err(Error::Invalid("WebP frame lies outside the canvas"));
    }
    let blending = d[15] & 0x02 == 0;
    let (first, after) = chunk_at(d, 16).ok_or(Error::Truncated)?;
    let (frame, frame_alpha) = match &first.id {
        b"VP8 " => {
            let mut rgb = vec![0u8; fw as usize * fh as usize * 3];
            lossy(first.body()?, fw, fh, 3, &mut rgb, limits)?;
            (rgb, false)
        }
        b"VP8L" => (lossless(first.body()?, fw, fh, limits)?, true),
        b"ALPH" => {
            let (vp8, _) = chunk_at(d, after).ok_or(Error::Truncated)?;
            if vp8.id != *b"VP8 " {
                return Err(Error::Invalid("WebP ALPH chunk is not followed by VP8"));
            }
            (lossy_with_alpha(vp8.body()?, first.body()?, fw, fh, limits)?, true)
        }
        _ => return Err(Error::Invalid("WebP frame chunk")),
    };
    let (cw, fw, fh, fx, fy) = (width as usize, fw as usize, fh as usize, fx as usize, fy as usize);
    let mut canvas = vec![0u8; cw * height as usize * 4];
    let full_size = fx == 0 && fy == 0 && fw == cw && fh == height as usize;
    let bpp = if frame_alpha { 4 } else { 3 };
    for y in 0..fh {
        for x in 0..fw {
            let s = &frame[(y * fw + x) * bpp..][..bpp];
            let src = [s[0], s[1], s[2], if frame_alpha { s[3] } else { 0xFF }];
            let at = ((y + fy) * cw + x + fx) * 4;
            let px = if frame_alpha && blending && !(full_size && !blending) {
                blend(src, canvas[at..at + 4].try_into().unwrap())
            } else {
                src
            };
            canvas[at..at + 4].copy_from_slice(&px);
        }
    }
    Ok(canvas)
}

fn lossless(data: &[u8], width: u32, height: u32, limits: &Limits) -> Result<Vec<u8>> {
    let mut r = Bits::new(data);
    if r.read(8)? != 0x2F {
        return Err(Error::Invalid("VP8L signature"));
    }
    let w = r.read(14)? + 1;
    let h = r.read(14)? + 1;
    if w != width || h != height {
        return Err(Error::Invalid("VP8L size differs from the WebP header"));
    }
    r.read(1)?;
    if r.read(3)? != 0 {
        return Err(Error::Invalid("VP8L version"));
    }
    vp8l_frame(&mut r, width, height, limits)
}

/// LSB-first bit reader; reading past the end is an error.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Bits {
            data,
            pos: 0,
            acc: 0,
            count: 0,
        }
    }

    #[inline]
    fn refill(&mut self) {
        while self.count <= 56 {
            let Some(&b) = self.data.get(self.pos) else { return };
            self.acc |= u64::from(b) << self.count;
            self.count += 8;
            self.pos += 1;
        }
    }

    #[inline]
    fn peek(&mut self, n: u32) -> u32 {
        if self.count < n {
            self.refill();
        }
        (self.acc & ((1u64 << n) - 1)) as u32
    }

    #[inline]
    fn consume(&mut self, n: u32) -> Result<()> {
        if self.count < n {
            self.refill();
            if self.count < n {
                return Err(Error::Truncated);
            }
        }
        self.acc >>= n;
        self.count -= n;
        Ok(())
    }

    #[inline]
    fn read(&mut self, n: u32) -> Result<u32> {
        let v = self.peek(n);
        self.consume(n)?;
        Ok(v)
    }
}

const PRIMARY_BITS: u32 = 8;

/// Canonical prefix code: an 8-bit lookup table, then a canonical walk for longer codes.
enum Huffman {
    Single(u16),
    Table {
        /// (symbol << 8 | length) for codes up to `PRIMARY_BITS` long; 0 where a longer code starts.
        primary: Vec<u32>,
        counts: [u16; 16],
        sorted: Vec<u16>,
    },
}

impl Huffman {
    fn from_lengths(lengths: &[u8]) -> Result<Huffman> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let used: u32 = counts.iter().map(|&c| u32::from(c)).sum();
        if used == 0 {
            return Err(Error::Invalid("VP8L prefix code is empty"));
        }
        if used == 1 {
            return Ok(Huffman::Single(lengths.iter().position(|&l| l != 0).unwrap() as u16));
        }
        let max = (1..16).rev().find(|&l| counts[l] != 0).unwrap();
        let mut code = 0u32;
        let mut next = [0u32; 16];
        for l in 1..=max {
            next[l] = code;
            code = (code + u32::from(counts[l])) << 1;
        }
        if code != 2 << max {
            return Err(Error::Invalid("VP8L prefix code is not complete"));
        }
        let mut offsets = [0usize; 16];
        for l in 1..15 {
            offsets[l + 1] = offsets[l] + counts[l] as usize;
        }
        let mut sorted = vec![0u16; used as usize];
        let mut primary = vec![0u32; 1 << PRIMARY_BITS];
        for (symbol, &l) in lengths.iter().enumerate() {
            if l == 0 {
                continue;
            }
            let l = l as usize;
            sorted[offsets[l]] = symbol as u16;
            offsets[l] += 1;
            let c = next[l];
            next[l] += 1;
            if l as u32 <= PRIMARY_BITS {
                let reversed = (c.reverse_bits() >> (32 - l)) as usize;
                let entry = (symbol as u32) << 8 | l as u32;
                for fill in (reversed..1 << PRIMARY_BITS).step_by(1 << l) {
                    primary[fill] = entry;
                }
            }
        }
        Ok(Huffman::Table {
            primary,
            counts,
            sorted,
        })
    }

    fn two(zero: u16, one: u16) -> Huffman {
        let mut primary = vec![0u32; 1 << PRIMARY_BITS];
        for (i, e) in primary.iter_mut().enumerate() {
            *e = u32::from(if i & 1 == 0 { zero } else { one }) << 8 | 1;
        }
        Huffman::Table {
            primary,
            counts: [0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            sorted: vec![zero, one],
        }
    }

    #[inline]
    fn read(&self, r: &mut Bits<'_>) -> Result<u16> {
        match self {
            Huffman::Single(s) => Ok(*s),
            Huffman::Table {
                primary,
                counts,
                sorted,
            } => {
                let entry = primary[r.peek(PRIMARY_BITS) as usize];
                if entry != 0 {
                    r.consume(entry & 0xFF)?;
                    return Ok((entry >> 8) as u16);
                }
                let bits = r.peek(15);
                let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
                for (l, &count) in counts.iter().enumerate().skip(1) {
                    code |= ((bits >> (l - 1)) & 1) as i32;
                    let count = i32::from(count);
                    if code - first < count {
                        r.consume(l as u32)?;
                        return Ok(sorted[(index + code - first) as usize]);
                    }
                    index += count;
                    first = (first + count) << 1;
                    code <<= 1;
                }
                Err(Error::Invalid("VP8L prefix code"))
            }
        }
    }
}

const CODE_LENGTH_ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const ALPHABET: [usize; 5] = [256 + 24, 256, 256, 256, 40];

fn read_code(r: &mut Bits<'_>, alphabet: usize) -> Result<Huffman> {
    if r.read(1)? == 1 {
        let symbols = r.read(1)? + 1;
        let first_bits = if r.read(1)? == 1 { 8 } else { 1 };
        let zero = r.read(first_bits)? as usize;
        if zero >= alphabet {
            return Err(Error::Invalid("VP8L symbol"));
        }
        if symbols == 1 {
            return Ok(Huffman::Single(zero as u16));
        }
        let one = r.read(8)? as usize;
        if one >= alphabet {
            return Err(Error::Invalid("VP8L symbol"));
        }
        return Ok(Huffman::two(zero as u16, one as u16));
    }
    let mut code_lengths = [0u8; 19];
    let n = 4 + r.read(4)? as usize;
    for &i in &CODE_LENGTH_ORDER[..n] {
        code_lengths[i] = r.read(3)? as u8;
    }
    let table = Huffman::from_lengths(&code_lengths)?;
    let mut max_symbol = if r.read(1)? == 1 {
        let nbits = 2 + 2 * r.read(3)?;
        let m = r.read(nbits)? as usize;
        if m > alphabet - 2 {
            return Err(Error::Invalid("VP8L max symbol"));
        }
        2 + m
    } else {
        alphabet
    };
    let mut lengths = vec![0u8; alphabet];
    let mut prev = 8u8;
    let mut symbol = 0;
    while symbol < alphabet && max_symbol > 0 {
        max_symbol -= 1;
        let len = table.read(r)?;
        if len < 16 {
            lengths[symbol] = len as u8;
            symbol += 1;
            if len != 0 {
                prev = len as u8;
            }
            continue;
        }
        let (extra, offset, value) = match len {
            16 => (2, 3, prev),
            17 => (3, 3, 0),
            _ => (7, 11, 0),
        };
        let repeat = r.read(extra)? as usize + offset;
        if symbol + repeat > alphabet {
            return Err(Error::Invalid("VP8L code length repeat"));
        }
        lengths[symbol..symbol + repeat].fill(value);
        symbol += repeat;
    }
    Huffman::from_lengths(&lengths)
}

fn subsample(size: u32, bits: u32) -> u32 {
    (size + (1 << bits) - 1) >> bits
}

struct Groups {
    groups: Vec<[Huffman; 5]>,
    bits: u32,
    xsize: u32,
    image: Vec<u16>,
}

fn read_codes(
    r: &mut Bits<'_>,
    xsize: u32,
    ysize: u32,
    meta: bool,
    cache_bits: u32,
    limits: &Limits,
) -> Result<Groups> {
    let mut groups_needed = 1usize;
    let (mut bits, mut hx, mut image) = (0, 1, Vec::new());
    if meta && r.read(1)? == 1 {
        bits = r.read(3)? + 2;
        hx = subsample(xsize, bits);
        let hy = subsample(ysize, bits);
        let data = image_stream(r, hx, hy, false, limits)?;
        image = data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                let code = u16::from(p[0]) << 8 | u16::from(p[1]);
                groups_needed = groups_needed.max(usize::from(code) + 1);
                code
            })
            .collect();
    }
    let alphabet_green = ALPHABET[0] + if cache_bits > 0 { 1 << cache_bits } else { 0 };
    let per_group = (5 * ((1 << PRIMARY_BITS) * 4 + 64) + 2 * (alphabet_green + 808)) as u64;
    if groups_needed as u64 * per_group > limits.max_alloc {
        return Err(Error::LimitExceeded("VP8L prefix codes"));
    }
    let mut groups = Vec::with_capacity(groups_needed);
    for _ in 0..groups_needed {
        let green = read_code(r, alphabet_green)?;
        let red = read_code(r, ALPHABET[1])?;
        let blue = read_code(r, ALPHABET[2])?;
        let alpha = read_code(r, ALPHABET[3])?;
        let dist = read_code(r, ALPHABET[4])?;
        groups.push([green, red, blue, alpha, dist]);
    }
    Ok(Groups {
        groups,
        bits,
        xsize: hx,
        image,
    })
}

#[rustfmt::skip]
const DISTANCE_MAP: [(i8, i8); 120] = [
    (0, 1), (1, 0), (1, 1), (-1, 1), (0, 2), (2, 0), (1, 2), (-1, 2), (2, 1), (-2, 1), (2, 2), (-2, 2), (0, 3), (3, 0),
    (1, 3), (-1, 3), (3, 1), (-3, 1), (2, 3), (-2, 3), (3, 2), (-3, 2), (0, 4), (4, 0), (1, 4), (-1, 4), (4, 1),
    (-4, 1), (3, 3), (-3, 3), (2, 4), (-2, 4), (4, 2), (-4, 2), (0, 5), (3, 4), (-3, 4), (4, 3), (-4, 3), (5, 0),
    (1, 5), (-1, 5), (5, 1), (-5, 1), (2, 5), (-2, 5), (5, 2), (-5, 2), (4, 4), (-4, 4), (3, 5), (-3, 5), (5, 3),
    (-5, 3), (0, 6), (6, 0), (1, 6), (-1, 6), (6, 1), (-6, 1), (2, 6), (-2, 6), (6, 2), (-6, 2), (4, 5), (-4, 5),
    (5, 4), (-5, 4), (3, 6), (-3, 6), (6, 3), (-6, 3), (0, 7), (7, 0), (1, 7), (-1, 7), (5, 5), (-5, 5), (7, 1),
    (-7, 1), (4, 6), (-4, 6), (6, 4), (-6, 4), (2, 7), (-2, 7), (7, 2), (-7, 2), (3, 7), (-3, 7), (7, 3), (-7, 3),
    (5, 6), (-5, 6), (6, 5), (-6, 5), (8, 0), (4, 7), (-4, 7), (7, 4), (-7, 4), (8, 1), (8, 2), (6, 6), (-6, 6),
    (8, 3), (5, 7), (-5, 7), (7, 5), (-7, 5), (8, 4), (6, 7), (-6, 7), (7, 6), (-7, 6), (8, 5), (7, 7), (-7, 7),
    (8, 6), (8, 7),
];

fn prefix_value(r: &mut Bits<'_>, symbol: u16) -> Result<usize> {
    if symbol < 4 {
        return Ok(usize::from(symbol) + 1);
    }
    let extra = u32::from((symbol - 2) >> 1);
    let offset = (2 + (usize::from(symbol) & 1)) << extra;
    Ok(offset + r.read(extra)? as usize + 1)
}

fn cache_index(p: &[u8], bits: u32) -> usize {
    let argb = u32::from(p[3]) << 24 | u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]);
    (0x1E35_A7BDu32.wrapping_mul(argb) >> (32 - bits)) as usize
}

/// Decodes one entropy-coded image of `xsize` x `ysize` pixels as RGBA bytes.
fn image_stream(r: &mut Bits<'_>, xsize: u32, ysize: u32, meta: bool, limits: &Limits) -> Result<Vec<u8>> {
    let cache_bits = if r.read(1)? == 1 {
        let b = r.read(4)?;
        if !(1..=11).contains(&b) {
            return Err(Error::Invalid("VP8L colour cache size"));
        }
        b
    } else {
        0
    };
    let codes = read_codes(r, xsize, ysize, meta, cache_bits, limits)?;
    let total = (xsize as usize)
        .checked_mul(ysize as usize)
        .ok_or(Error::LimitExceeded("VP8L image"))?;
    let data_bytes = total.checked_mul(4).ok_or(Error::LimitExceeded("VP8L image"))?;
    if data_bytes as u64 > limits.max_alloc {
        return Err(Error::LimitExceeded("VP8L image"));
    }
    let mut data = vec![0u8; data_bytes];
    let mut cache = vec![[0u8; 4]; if cache_bits > 0 { 1 << cache_bits } else { 0 }];
    let width = xsize as usize;
    let mask = if codes.bits == 0 {
        usize::MAX
    } else {
        (1 << codes.bits) - 1
    };
    let group_at = |x: usize, y: usize| -> usize {
        if codes.bits == 0 {
            0
        } else {
            usize::from(codes.image[(y >> codes.bits) * codes.xsize as usize + (x >> codes.bits)])
        }
    };
    let mut index = 0;
    let mut group = &codes.groups[0];
    let mut next_block = 0;
    let mut cached_upto = 0;
    while index < total {
        if index >= next_block {
            let (x, y) = (index % width, index / width);
            next_block = (x | mask).min(width - 1) + y * width + 1;
            group = &codes.groups[group_at(x, y)];
        }
        let code = group[0].read(r)?;
        if code < 256 {
            let red = group[1].read(r)? as u8;
            let blue = group[2].read(r)? as u8;
            let alpha = group[3].read(r)? as u8;
            data[index * 4..index * 4 + 4].copy_from_slice(&[red, code as u8, blue, alpha]);
            index += 1;
        } else if code < 280 {
            let length = prefix_value(r, code - 256)?;
            let dist_symbol = group[4].read(r)?;
            let dist_code = prefix_value(r, dist_symbol)?;
            let dist = if dist_code > 120 {
                dist_code - 120
            } else {
                let (dx, dy) = DISTANCE_MAP[dist_code - 1];
                (i64::from(dx) + i64::from(dy) * width as i64).max(1) as usize
            };
            if index < dist || total - index < length {
                return Err(Error::Invalid("VP8L back reference"));
            }
            for i in index * 4..(index + length) * 4 {
                data[i] = data[i - dist * 4];
            }
            index += length;
        } else {
            let key = usize::from(code - 280);
            let color = *cache.get(key).ok_or(Error::Invalid("VP8L colour cache index"))?;
            data[index * 4..index * 4 + 4].copy_from_slice(&color);
            index += 1;
        }
        if cache_bits > 0 {
            while cached_upto < index {
                let p = &data[cached_upto * 4..cached_upto * 4 + 4];
                cache[cache_index(p, cache_bits)] = p.try_into().unwrap();
                cached_upto += 1;
            }
        }
    }
    Ok(data)
}

enum Transform {
    Predictor { bits: u32, data: Vec<u8> },
    Color { bits: u32, data: Vec<u8> },
    SubtractGreen,
    Indexing { size: usize, table: Vec<u8> },
}

fn lossless_samples(
    data: &[u8],
    width: u32,
    height: u32,
    bpp: usize,
    out: &mut [u8],
    grid: SampleGrid<'_>,
    limits: &Limits,
) -> Result<()> {
    let mut r = Bits::new(data);
    if r.read(8)? != 0x2F {
        return Err(Error::Invalid("VP8L signature"));
    }
    let w = r.read(14)? + 1;
    let h = r.read(14)? + 1;
    if w != width || h != height {
        return Err(Error::Invalid("VP8L size differs from the WebP header"));
    }
    r.read(1)?;
    if r.read(3)? != 0 {
        return Err(Error::Invalid("VP8L version"));
    }
    vp8l_frame_samples(&mut r, width, height, bpp, out, grid, limits)
}

fn vp8l_frame_samples(
    r: &mut Bits<'_>,
    width: u32,
    height: u32,
    bpp: usize,
    out: &mut [u8],
    grid: SampleGrid<'_>,
    limits: &Limits,
) -> Result<()> {
    limits.check(width, height, 0)?;
    let mut xsize = width;
    let mut transforms = Vec::new();
    let mut seen = [false; 4];
    while r.read(1)? == 1 {
        let kind = r.read(2)? as usize;
        if seen[kind] {
            return Err(Error::Invalid("VP8L repeats a transform"));
        }
        seen[kind] = true;
        transforms.push(match kind {
            0 | 1 => {
                let bits = r.read(3)? + 2;
                let data = image_stream(r, subsample(xsize, bits), subsample(height, bits), false, limits)?;
                if kind == 0 {
                    Transform::Predictor { bits, data }
                } else {
                    Transform::Color { bits, data }
                }
            }
            2 => Transform::SubtractGreen,
            _ => {
                let size = r.read(8)? as usize + 1;
                let mut table = image_stream(r, size as u32, 1, false, limits)?;
                for i in 4..table.len() {
                    table[i] = table[i].wrapping_add(table[i - 4]);
                }
                let bits = match size {
                    0..=2 => 3,
                    3..=4 => 2,
                    5..=16 => 1,
                    _ => 0,
                };
                xsize = subsample(xsize, bits);
                Transform::Indexing { size, table }
            }
        });
    }
    let mut data = image_stream(r, xsize, height, true, limits)?;
    let mut w = xsize as usize;
    let h = height as usize;
    let has_spatial = transforms
        .iter()
        .any(|t| matches!(t, Transform::Predictor { .. } | Transform::Color { .. }));
    let out_stride = grid.columns.len() * bpp;
    if !has_spatial {
        let indexing = transforms.iter().find_map(|t| match t {
            Transform::Indexing { size, table } => Some((*size, table.as_slice())),
            _ => None,
        });
        let sub_green_pos = transforms.iter().position(|t| matches!(t, Transform::SubtractGreen));
        let idx_pos = transforms.iter().position(|t| matches!(t, Transform::Indexing { .. }));
        let sub_green_after_indexing = match (sub_green_pos, idx_pos) {
            (Some(sg), Some(ix)) => sg < ix,
            (Some(_), None) => true,
            _ => false,
        };
        for (ri, &y) in grid.rows.iter().enumerate() {
            for (ci, &x) in grid.columns.iter().enumerate() {
                let mut px = if let Some((size, table)) = indexing {
                    let bits = match size {
                        0..=2 => 3,
                        3..=4 => 2,
                        5..=16 => 1,
                        _ => 0,
                    };
                    let per = 1usize << bits;
                    let index_bits = 8 >> bits;
                    let packed = data[(y * w + (x >> bits)) * 4 + 1];
                    let k = if bits == 0 {
                        packed
                    } else {
                        (packed >> ((x % per) * index_bits)) & ((1u8 << index_bits) - 1)
                    } as usize;
                    if k < size {
                        [table[k * 4], table[k * 4 + 1], table[k * 4 + 2], table[k * 4 + 3]]
                    } else {
                        [0, 0, 0, 0]
                    }
                } else {
                    let at = (y * w + x) * 4;
                    [data[at], data[at + 1], data[at + 2], data[at + 3]]
                };
                if sub_green_after_indexing {
                    px[0] = px[0].wrapping_add(px[1]);
                    px[2] = px[2].wrapping_add(px[1]);
                }
                let at = ri * out_stride + ci * bpp;
                out[at..at + bpp].copy_from_slice(&px[..bpp]);
            }
        }
        return Ok(());
    }

    for t in transforms.iter().rev() {
        match t {
            Transform::Predictor { bits, data: modes } => predict(&mut data, w, h, *bits, modes),
            Transform::Color { bits, data: deltas } => {
                let bw = subsample(w as u32, *bits) as usize;
                for y in 0..h {
                    for x in 0..w {
                        let m = &deltas[((y >> bits) * bw + (x >> bits)) * 4..];
                        let (red_to_blue, green_to_blue, green_to_red) = (m[0] as i8, m[1] as i8, m[2] as i8);
                        let p = &mut data[(y * w + x) * 4..(y * w + x) * 4 + 4];
                        let green = p[1] as i8;
                        let delta = |t: i8, c: i8| ((i32::from(t) * i32::from(c)) as u32 >> 5) as u8;
                        let red = p[0].wrapping_add(delta(green_to_red, green));
                        let blue = p[2]
                            .wrapping_add(delta(green_to_blue, green))
                            .wrapping_add(delta(red_to_blue, red as i8));
                        p[0] = red;
                        p[2] = blue;
                    }
                }
            }
            Transform::SubtractGreen => {
                for p in data.as_chunks_mut::<4>().0 {
                    p[0] = p[0].wrapping_add(p[1]);
                    p[2] = p[2].wrapping_add(p[1]);
                }
            }
            Transform::Indexing { size, table } => {
                let full_bytes = (width as u64).saturating_mul(h as u64).saturating_mul(4);
                if full_bytes > limits.max_alloc {
                    return Err(Error::LimitExceeded("VP8L image"));
                }
                let bits = match size {
                    0..=2 => 3,
                    3..=4 => 2,
                    5..=16 => 1,
                    _ => 0,
                };
                let full = width as usize;
                let mut out_full = vec![0u8; full * h * 4];
                let per = 1usize << bits;
                let index_bits = 8 >> bits;
                for y in 0..h {
                    for x in 0..full {
                        let packed = data[(y * w + (x >> bits)) * 4 + 1];
                        let k = if bits == 0 {
                            packed
                        } else {
                            (packed >> ((x % per) * index_bits)) & ((1u8 << index_bits) - 1)
                        };
                        let k = usize::from(k);
                        if k < *size {
                            out_full[(y * full + x) * 4..(y * full + x) * 4 + 4]
                                .copy_from_slice(&table[k * 4..k * 4 + 4]);
                        }
                    }
                }
                data = out_full;
                w = full;
            }
        }
    }
    for (ri, &y) in grid.rows.iter().enumerate() {
        for (ci, &x) in grid.columns.iter().enumerate() {
            let src = (y * w + x) * 4;
            let dst = ri * out_stride + ci * bpp;
            out[dst..dst + bpp].copy_from_slice(&data[src..src + bpp]);
        }
    }
    Ok(())
}

fn vp8l_frame(r: &mut Bits<'_>, width: u32, height: u32, limits: &Limits) -> Result<Vec<u8>> {
    limits.check(width, height, 4)?;
    let mut xsize = width;
    let mut transforms = Vec::new();
    let mut seen = [false; 4];
    while r.read(1)? == 1 {
        let kind = r.read(2)? as usize;
        if seen[kind] {
            return Err(Error::Invalid("VP8L repeats a transform"));
        }
        seen[kind] = true;
        transforms.push(match kind {
            0 | 1 => {
                let bits = r.read(3)? + 2;
                let data = image_stream(r, subsample(xsize, bits), subsample(height, bits), false, limits)?;
                if kind == 0 {
                    Transform::Predictor { bits, data }
                } else {
                    Transform::Color { bits, data }
                }
            }
            2 => Transform::SubtractGreen,
            _ => {
                let size = r.read(8)? as usize + 1;
                let mut table = image_stream(r, size as u32, 1, false, limits)?;
                for i in 4..table.len() {
                    table[i] = table[i].wrapping_add(table[i - 4]);
                }
                let bits = match size {
                    0..=2 => 3,
                    3..=4 => 2,
                    5..=16 => 1,
                    _ => 0,
                };
                xsize = subsample(xsize, bits);
                Transform::Indexing { size, table }
            }
        });
    }
    let mut data = image_stream(r, xsize, height, true, limits)?;
    let mut w = xsize as usize;
    let h = height as usize;
    for t in transforms.iter().rev() {
        match t {
            Transform::Predictor { bits, data: modes } => predict(&mut data, w, h, *bits, modes),
            Transform::Color { bits, data: deltas } => {
                let bw = subsample(w as u32, *bits) as usize;
                for y in 0..h {
                    for x in 0..w {
                        let m = &deltas[((y >> bits) * bw + (x >> bits)) * 4..];
                        let (red_to_blue, green_to_blue, green_to_red) = (m[0] as i8, m[1] as i8, m[2] as i8);
                        let p = &mut data[(y * w + x) * 4..(y * w + x) * 4 + 4];
                        let green = p[1] as i8;
                        let delta = |t: i8, c: i8| ((i32::from(t) * i32::from(c)) as u32 >> 5) as u8;
                        let red = p[0].wrapping_add(delta(green_to_red, green));
                        let blue = p[2]
                            .wrapping_add(delta(green_to_blue, green))
                            .wrapping_add(delta(red_to_blue, red as i8));
                        p[0] = red;
                        p[2] = blue;
                    }
                }
            }
            Transform::SubtractGreen => {
                for p in data.as_chunks_mut::<4>().0 {
                    p[0] = p[0].wrapping_add(p[1]);
                    p[2] = p[2].wrapping_add(p[1]);
                }
            }
            Transform::Indexing { size, table } => {
                let bits = match size {
                    0..=2 => 3,
                    3..=4 => 2,
                    5..=16 => 1,
                    _ => 0,
                };
                let full = width as usize;
                let mut out = vec![0u8; full * h * 4];
                let per = 1usize << bits;
                let index_bits = 8 >> bits;
                for y in 0..h {
                    for x in 0..full {
                        let packed = data[(y * w + (x >> bits)) * 4 + 1];
                        let k = if bits == 0 {
                            packed
                        } else {
                            (packed >> ((x % per) * index_bits)) & ((1u8 << index_bits) - 1)
                        };
                        let k = usize::from(k);
                        if k < *size {
                            out[(y * full + x) * 4..(y * full + x) * 4 + 4].copy_from_slice(&table[k * 4..k * 4 + 4]);
                        }
                    }
                }
                data = out;
                w = full;
            }
        }
    }
    Ok(data)
}

fn avg(a: u8, b: u8) -> u8 {
    ((u16::from(a) + u16::from(b)) / 2) as u8
}

fn predict(data: &mut [u8], w: usize, h: usize, bits: u32, modes: &[u8]) {
    data[3] = data[3].wrapping_add(255);
    for i in 4..w * 4 {
        data[i] = data[i].wrapping_add(data[i - 4]);
    }
    for y in 1..h {
        for c in 0..4 {
            data[y * w * 4 + c] = data[y * w * 4 + c].wrapping_add(data[(y - 1) * w * 4 + c]);
        }
    }
    let bw = subsample(w as u32, bits) as usize;
    for y in 1..h {
        for x in 1..w {
            let mode = modes[((y >> bits) * bw + (x >> bits)) * 4 + 1];
            let at = (y * w + x) * 4;
            let up = at - w * 4;
            for c in 0..4 {
                let l = data[at - 4 + c];
                let t = data[up + c];
                let tl = data[up - 4 + c];
                let tr = data[up + 4 + c];
                let p = match mode {
                    0 => {
                        if c == 3 {
                            255
                        } else {
                            0
                        }
                    }
                    1 => l,
                    2 => t,
                    3 => tr,
                    4 => tl,
                    5 => avg(avg(l, tr), t),
                    6 => avg(l, tl),
                    7 => avg(l, t),
                    8 => avg(tl, t),
                    9 => avg(t, tr),
                    10 => avg(avg(l, tl), avg(t, tr)),
                    11 => {
                        let (mut pl, mut pt) = (0i16, 0i16);
                        for k in 0..4 {
                            let (l, t, tl) = (
                                i16::from(data[at - 4 + k]),
                                i16::from(data[up + k]),
                                i16::from(data[up - 4 + k]),
                            );
                            pl += (t - tl).abs();
                            pt += (l - tl).abs();
                        }
                        if pl < pt { l } else { t }
                    }
                    12 => (i16::from(l) + i16::from(t) - i16::from(tl)).clamp(0, 255) as u8,
                    13 => {
                        let a = (i16::from(l) + i16::from(t)) / 2;
                        (a + (a - i16::from(tl)) / 2).clamp(0, 255) as u8
                    }
                    _ => 0,
                };
                data[at + c] = data[at + c].wrapping_add(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_samples_matches_decode_on_lossless_webp() {
        for (w, h, has_alpha) in [(37u32, 23u32, false), (29, 19, true)] {
            let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
            for y in 0..h {
                for x in 0..w {
                    rgba.extend_from_slice(&[
                        ((x * 19 + y * 3) % 256) as u8,
                        ((y * 29 + x * 7) % 256) as u8,
                        (((x ^ y) * 11) % 256) as u8,
                        if has_alpha { ((x + y * 5) % 256) as u8 } else { 255 },
                    ]);
                }
            }
            let dyn_img = if has_alpha {
                image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, rgba).unwrap())
            } else {
                let rgb: Vec<u8> = rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2]])
                    .collect();
                image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, rgb).unwrap())
            };
            let mut webp = Vec::new();
            dyn_img
                .write_to(&mut std::io::Cursor::new(&mut webp), image::ImageFormat::WebP)
                .unwrap();

            let full = decode(&webp, &Limits::default()).unwrap();
            let cols: Vec<usize> = (0..9).map(|i| i * w as usize / 9).collect();
            let rows: Vec<usize> = (0..8).map(|i| i * h as usize / 8).collect();
            let sampled = decode_samples(&webp, &Limits::default(), &cols, &rows).unwrap();
            assert_eq!(sampled.layout(), full.layout());
            for (r, &y) in rows.iter().enumerate() {
                for (c, &x) in cols.iter().enumerate() {
                    assert_eq!(sampled.pixel(c as u32, r as u32), full.pixel(x as u32, y as u32));
                }
            }
        }
    }

    #[test]
    fn over_50mp_webp_header_refuses_before_allocating() {
        // VP8L header with width=10_000, height=6_000 (60 MP)
        let w_minus_1 = 9_999u32;
        let h_minus_1 = 5_999u32;
        let packed = w_minus_1 | (h_minus_1 << 14);
        let mut vp8l = vec![0x2F];
        vp8l.extend_from_slice(&packed.to_le_bytes());
        vp8l.extend_from_slice(&[0u8; 8]);
        let mut riff = Vec::new();
        riff.extend_from_slice(b"RIFF");
        riff.extend_from_slice(&((4 + 8 + vp8l.len()) as u32).to_le_bytes());
        riff.extend_from_slice(b"WEBP");
        riff.extend_from_slice(b"VP8L");
        riff.extend_from_slice(&(vp8l.len() as u32).to_le_bytes());
        riff.extend_from_slice(&vp8l);

        let cap_50mp = Limits {
            max_pixels: 50_000_000,
            ..Limits::default()
        };
        assert_eq!(
            decode(&riff, &cap_50mp).err(),
            Some(Error::LimitExceeded("image pixel count"))
        );
        assert_eq!(
            decode_samples(&riff, &cap_50mp, &[0], &[0]).err(),
            Some(Error::LimitExceeded("image pixel count"))
        );

        let tight_alloc = Limits {
            max_pixels: 128_000_000,
            max_alloc: 16 * 1024 * 1024,
            ..Limits::default()
        };
        assert!(matches!(
            decode_samples(&riff, &tight_alloc, &[0], &[0]),
            Err(Error::LimitExceeded(_) | Error::Truncated | Error::Invalid(_))
        ));
    }
}
