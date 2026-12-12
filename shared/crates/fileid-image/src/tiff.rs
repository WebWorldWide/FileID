//! TIFF baseline: the first image of a classic or BigTIFF file, in strips or tiles, uncompressed or compressed with
//! LZW, Deflate or PackBits, with or without the horizontal predictor. Grey (1, 8 and 16 bits, either polarity), RGB,
//! RGBA and CMYK (8 and 16 bits) decode; palette, YCbCr, float samples and JPEG or fax compression are refused. The
//! encoder writes uncompressed little-endian strips.

use crate::bitmap::{Image, Layout, narrow16};
use crate::{Error, Format, Info, Limits, Result};

const MAX_ENTRIES: u64 = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Color {
    Gray { white_is_zero: bool },
    Rgb,
    Rgba,
    Cmyk,
}

struct Reader<'a> {
    data: &'a [u8],
    little: bool,
    big: bool,
}

impl Reader<'_> {
    fn bytes(&self, at: u64, n: u64) -> Result<&[u8]> {
        let start = usize::try_from(at).map_err(|_| Error::Truncated)?;
        let end = start
            .checked_add(usize::try_from(n).map_err(|_| Error::Truncated)?)
            .ok_or(Error::Truncated)?;
        self.data.get(start..end).ok_or(Error::Truncated)
    }

    fn u16(&self, at: u64) -> Result<u16> {
        let b: [u8; 2] = self.bytes(at, 2)?.try_into().unwrap();
        Ok(if self.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    fn u32(&self, at: u64) -> Result<u32> {
        let b: [u8; 4] = self.bytes(at, 4)?.try_into().unwrap();
        Ok(if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }

    fn u64(&self, at: u64) -> Result<u64> {
        let b: [u8; 8] = self.bytes(at, 8)?.try_into().unwrap();
        Ok(if self.little {
            u64::from_le_bytes(b)
        } else {
            u64::from_be_bytes(b)
        })
    }
}

struct Entry {
    kind: u16,
    count: u64,
    /// Offset of the value bytes, inline or not.
    at: u64,
}

fn type_size(kind: u16) -> Option<u64> {
    Some(match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 | 16 | 17 | 18 => 8,
        _ => return None,
    })
}

struct Ifd<'a> {
    reader: Reader<'a>,
    entries: Vec<(u16, Entry)>,
}

impl<'a> Ifd<'a> {
    fn parse(data: &'a [u8]) -> Result<Ifd<'a>> {
        let little = match data.get(..2) {
            Some(b"II") => true,
            Some(b"MM") => false,
            _ => return Err(Error::Invalid("not a TIFF")),
        };
        let mut reader = Reader {
            data,
            little,
            big: false,
        };
        let (count, mut at, entry_size, inline) = match reader.u16(2)? {
            42 => {
                let at = u64::from(reader.u32(4)?);
                (u64::from(reader.u16(at)?), at + 2, 12u64, 4u64)
            }
            43 => {
                reader.big = true;
                if reader.u16(4)? != 8 {
                    return Err(Error::Invalid("BigTIFF offset size"));
                }
                let at = reader.u64(8)?;
                (reader.u64(at)?, at + 8, 20, 8)
            }
            _ => return Err(Error::Invalid("not a TIFF")),
        };
        if count > MAX_ENTRIES {
            return Err(Error::Invalid("TIFF directory is too large"));
        }
        let mut entries = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let tag = reader.u16(at)?;
            let kind = reader.u16(at + 2)?;
            let count = if reader.big {
                reader.u64(at + 4)?
            } else {
                u64::from(reader.u32(at + 4)?)
            };
            let value_at = at + if reader.big { 12 } else { 8 };
            at += entry_size;
            let Some(size) = type_size(kind) else { continue };
            let total = size.checked_mul(count).ok_or(Error::Invalid("TIFF tag size"))?;
            let at = if total <= inline {
                value_at
            } else if reader.big {
                reader.u64(value_at)?
            } else {
                u64::from(reader.u32(value_at)?)
            };
            entries.push((tag, Entry { kind, count, at }));
        }
        Ok(Ifd { reader, entries })
    }

    fn entry(&self, tag: u16) -> Option<&Entry> {
        self.entries.iter().find(|(t, _)| *t == tag).map(|(_, e)| e)
    }

    fn values(&self, tag: u16, max: u64) -> Result<Option<Vec<u64>>> {
        let Some(e) = self.entry(tag) else { return Ok(None) };
        if e.count > max {
            return Err(Error::LimitExceeded("TIFF tag count"));
        }
        let r = &self.reader;
        let mut out = Vec::with_capacity(e.count as usize);
        for i in 0..e.count {
            out.push(match e.kind {
                1 | 7 => u64::from(r.bytes(e.at + i, 1)?[0]),
                3 => u64::from(r.u16(e.at + i * 2)?),
                4 | 13 => u64::from(r.u32(e.at + i * 4)?),
                16 | 18 => r.u64(e.at + i * 8)?,
                _ => return Err(Error::Invalid("TIFF tag type")),
            });
        }
        Ok(Some(out))
    }

    fn value(&self, tag: u16) -> Result<Option<u64>> {
        Ok(self.values(tag, MAX_ENTRIES)?.and_then(|v| v.first().copied()))
    }

    fn bytes(&self, tag: u16) -> Option<&'a [u8]> {
        let e = self.entry(tag)?;
        let size = type_size(e.kind)?;
        let r = &self.reader;
        let start = usize::try_from(e.at).ok()?;
        let len = usize::try_from(e.count.checked_mul(size)?).ok()?;
        r.data.get(start..start.checked_add(len)?)
    }
}

struct Layout2 {
    width: u32,
    height: u32,
    color: Color,
    bits: u8,
    samples: usize,
    /// Leading samples that carry colour (and alpha); the rest are dropped.
    kept: usize,
    planar: bool,
    compression: u16,
    predictor: bool,
}

fn layout_of(ifd: &Ifd) -> Result<Layout2> {
    let width = ifd.value(256)?.ok_or(Error::Invalid("TIFF width is missing"))?;
    let height = ifd.value(257)?.ok_or(Error::Invalid("TIFF height is missing"))?;
    if width == 0 || height == 0 || width > u64::from(u32::MAX) || height > u64::from(u32::MAX) {
        return Err(Error::Invalid("TIFF dimensions"));
    }
    let photometric = ifd
        .value(262)?
        .ok_or(Error::Unsupported("TIFF without a photometric interpretation"))?;
    let compression = ifd.value(259)?.unwrap_or(1);
    let samples = ifd.value(277)?.unwrap_or(1);
    if samples == 0 || samples > 64 {
        return Err(Error::Invalid("TIFF samples per pixel"));
    }
    let extra = ifd.values(338, 64)?.unwrap_or_default();
    let Some(photometric_samples) = samples.checked_sub(extra.len() as u64) else {
        return Err(Error::Invalid("TIFF extra samples"));
    };
    let bits = ifd.values(258, 64)?.unwrap_or_else(|| vec![1]);
    if bits.len() as u64 != samples && bits.len() != 1 {
        return Err(Error::Invalid("TIFF bits per sample"));
    }
    if bits.iter().any(|&b| b != bits[0]) || bits[0] == 0 {
        return Err(Error::Unsupported("TIFF with mixed bits per sample"));
    }
    let bits = bits[0];
    if let Some(formats) = ifd.values(339, 64)?
        && formats.iter().any(|&f| f != 1)
    {
        return Err(Error::Unsupported("TIFF sample format other than unsigned integers"));
    }
    let alpha_extra = matches!(extra.first(), Some(1 | 2));
    let (color, kept) = match (photometric, photometric_samples) {
        (0 | 1, _) if samples == 1 => (
            Color::Gray {
                white_is_zero: photometric == 0,
            },
            1,
        ),
        (0 | 1, _) => return Err(Error::Unsupported("TIFF grey with extra samples")),
        (2, 3) if alpha_extra => (Color::Rgba, 4),
        (2, 3) => (Color::Rgb, 3),
        (2, 4) => (Color::Rgba, 4),
        (5, 4) if !alpha_extra => (Color::Cmyk, 4),
        (3, _) => return Err(Error::Unsupported("palette TIFF")),
        (6, _) => return Err(Error::Unsupported("YCbCr TIFF")),
        _ => return Err(Error::Unsupported("TIFF photometric interpretation")),
    };
    let depth_ok = match color {
        Color::Gray { .. } => matches!(bits, 1 | 8 | 16),
        _ => matches!(bits, 8 | 16),
    };
    if !depth_ok {
        return Err(Error::Unsupported("TIFF bit depth"));
    }
    let planar = match ifd.value(284)?.unwrap_or(1) {
        1 => false,
        2 => true,
        _ => return Err(Error::Invalid("TIFF planar configuration")),
    };
    if planar && (color == Color::Cmyk || bits == 1) {
        return Err(Error::Unsupported("planar TIFF that needs colour conversion"));
    }
    let predictor = match ifd.value(317)?.unwrap_or(1) {
        1 => false,
        2 => true,
        3 => return Err(Error::Unsupported("TIFF floating-point predictor")),
        _ => return Err(Error::Invalid("TIFF predictor")),
    };
    match compression {
        1 | 5 | 8 | 32946 | 32773 => {}
        6 | 7 => return Err(Error::Unsupported("JPEG-compressed TIFF")),
        _ => return Err(Error::Unsupported("TIFF compression")),
    }
    Ok(Layout2 {
        width: width as u32,
        height: height as u32,
        color,
        bits: bits as u8,
        samples: samples as usize,
        kept,
        planar,
        compression: compression as u16,
        predictor,
    })
}

fn output_layout(color: Color) -> Layout {
    match color {
        Color::Gray { .. } => Layout::Gray,
        Color::Rgb | Color::Cmyk => Layout::Rgb,
        Color::Rgba => Layout::Rgba,
    }
}

pub(crate) fn info(bytes: &[u8]) -> Result<Info> {
    let ifd = Ifd::parse(bytes)?;
    let l = layout_of(&ifd)?;
    Ok(Info {
        format: Format::Tiff,
        width: l.width,
        height: l.height,
        layout: output_layout(l.color),
        bits: l.bits,
    })
}

pub(crate) fn icc_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    Ifd::parse(bytes).ok()?.bytes(34675).map(<[u8]>::to_vec)
}

/// TIFF LZW: MSB-first codes, 9 to 12 bits, widening one code early.
fn lzw(data: &[u8], out: &mut Vec<u8>, want: usize) -> Result<()> {
    let mut prefix = vec![0u16; 4096];
    let mut suffix = vec![0u8; 4096];
    let mut first = vec![0u8; 4096];
    let mut length = vec![0u16; 4096];
    for i in 0..256 {
        suffix[i] = i as u8;
        first[i] = i as u8;
        length[i] = 1;
    }
    let mut size = 9u32;
    let mut next = 258u16;
    let mut prev: Option<u16> = None;
    let (mut acc, mut nbits, mut pos) = (0u64, 0u32, 0usize);
    while out.len() < want {
        while nbits < size {
            let Some(&byte) = data.get(pos) else { return Ok(()) };
            acc = acc << 8 | u64::from(byte);
            nbits += 8;
            pos += 1;
        }
        let code = ((acc >> (nbits - size)) & ((1 << size) - 1)) as u16;
        nbits -= size;
        match code {
            256 => {
                size = 9;
                next = 258;
                prev = None;
                continue;
            }
            257 => return Ok(()),
            _ => {}
        }
        let Some(p) = prev else {
            if code > 255 {
                return Err(Error::Invalid("TIFF LZW code"));
            }
            out.push(code as u8);
            prev = Some(code);
            continue;
        };
        let head = if code < next {
            first[code as usize]
        } else if code == next {
            first[p as usize]
        } else {
            return Err(Error::Invalid("TIFF LZW code"));
        };
        if next < 4096 {
            prefix[next as usize] = p;
            suffix[next as usize] = head;
            first[next as usize] = first[p as usize];
            length[next as usize] = length[p as usize] + 1;
            next += 1;
            if u32::from(next) + 1 >= 1 << size && size < 12 {
                size += 1;
            }
        }
        let n = length[code as usize] as usize;
        let start = out.len();
        out.resize(start + n, 0);
        let mut c = code;
        for i in (0..n).rev() {
            out[start + i] = suffix[c as usize];
            c = prefix[c as usize];
        }
        prev = Some(code);
    }
    out.truncate(want);
    Ok(())
}

fn packbits(data: &[u8], out: &mut Vec<u8>, want: usize) {
    let mut pos = 0;
    while out.len() < want && pos < data.len() {
        let h = data[pos] as i8;
        pos += 1;
        if h >= 0 {
            let n = (h as usize + 1).min(data.len() - pos);
            out.extend_from_slice(&data[pos..pos + n]);
            pos += n;
        } else if h != -128 {
            let Some(&b) = data.get(pos) else { break };
            pos += 1;
            out.resize(out.len() + (1 - i32::from(h)) as usize, b);
        }
    }
    out.truncate(want);
}

fn decompress(l: &Layout2, data: &[u8], want: usize) -> Result<Vec<u8>> {
    let out = match l.compression {
        1 => data.get(..want).ok_or(Error::Truncated)?.to_vec(),
        5 => {
            let mut out = Vec::with_capacity(want);
            lzw(data, &mut out, want)?;
            out
        }
        32773 => {
            let mut out = Vec::with_capacity(want);
            packbits(data, &mut out, want);
            out
        }
        _ => {
            let [cmf, _, ..] = *data else {
                return Err(Error::Truncated);
            };
            if cmf & 0x0F != 8 {
                return Err(Error::Invalid("TIFF zlib header"));
            }
            fileid_zip::inflate(&data[2..], want)
                .map_err(|_| Error::Invalid("TIFF deflate data"))?
                .0
        }
    };
    if out.len() < want {
        return Err(Error::Truncated);
    }
    Ok(out)
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let ifd = Ifd::parse(bytes)?;
    let l = layout_of(&ifd)?;
    let layout = output_layout(l.color);
    let sample_bytes = if l.bits == 16 { 2 } else { 1 };
    let native_px = (l.kept * sample_bytes) as u64;
    limits.check(l.width, l.height, native_px + layout.channels() as u64)?;

    let tiled = ifd.entry(322).is_some();
    let (chunk_w, chunk_h, offsets_tag, counts_tag) = if tiled {
        let tw = ifd.value(322)?.ok_or(Error::Invalid("TIFF tile width"))?;
        let th = ifd.value(323)?.ok_or(Error::Invalid("TIFF tile length"))?;
        if tw == 0 || th == 0 || tw > 1 << 16 || th > 1 << 16 {
            return Err(Error::Invalid("TIFF tile size"));
        }
        (tw as u32, th as u32, 324, 325)
    } else {
        let rows = ifd.value(278)?.unwrap_or(u64::from(u32::MAX)).min(u64::from(l.height));
        if rows == 0 {
            return Err(Error::Invalid("TIFF rows per strip"));
        }
        (l.width, rows as u32, 273, 279)
    };
    let across = l.width.div_ceil(chunk_w) as u64;
    let down = l.height.div_ceil(chunk_h) as u64;
    let planes = if l.planar { l.samples } else { 1 };
    let chunks = across * down * planes as u64;
    let offsets = ifd
        .values(offsets_tag, chunks.max(1))?
        .ok_or(Error::Invalid("TIFF data offsets are missing"))?;
    let counts = ifd
        .values(counts_tag, chunks.max(1))?
        .ok_or(Error::Invalid("TIFF byte counts are missing"))?;
    if (offsets.len() as u64) < chunks || (counts.len() as u64) < chunks {
        return Err(Error::Invalid("TIFF has too few data chunks"));
    }

    let px_bits = usize::from(l.bits) * if l.planar { 1 } else { l.samples };
    let chunk_row = (chunk_w as usize * px_bits).div_ceil(8);
    let want = chunk_row
        .checked_mul(chunk_h as usize)
        .ok_or(Error::LimitExceeded("TIFF chunk size"))?;
    if want as u64 > limits.max_alloc {
        return Err(Error::LimitExceeded("TIFF chunk size"));
    }

    let kept_samples = if l.planar { 1 } else { l.kept };
    let out_row = (l.width as usize * l.kept * usize::from(l.bits)).div_ceil(8);
    let mut native = vec![0u8; out_row * l.height as usize];
    for plane in 0..planes {
        if plane >= l.kept {
            break;
        }
        for cy in 0..down {
            for cx in 0..across {
                let index = (plane as u64 * across * down + cy * across + cx) as usize;
                let start = usize::try_from(offsets[index]).map_err(|_| Error::Truncated)?;
                let len = usize::try_from(counts[index]).unwrap_or(usize::MAX);
                let raw = bytes
                    .get(start..start.saturating_add(len).min(bytes.len()))
                    .ok_or(Error::Truncated)?;
                let x0 = cx as u32 * chunk_w;
                let y0 = cy as u32 * chunk_h;
                let w = chunk_w.min(l.width - x0) as usize;
                let h = chunk_h.min(l.height - y0) as usize;
                let chunk_want = if tiled { want } else { chunk_row * h };
                let mut chunk = decompress(&l, raw, chunk_want)?;
                for r in 0..h {
                    let row = &mut chunk[r * chunk_row..(r + 1) * chunk_row];
                    if sample_bytes == 2 {
                        for s in row.as_chunks_mut::<2>().0 {
                            let v = if ifd.reader.little {
                                u16::from_le_bytes([s[0], s[1]])
                            } else {
                                u16::from_be_bytes([s[0], s[1]])
                            };
                            s.copy_from_slice(&v.to_ne_bytes());
                        }
                    }
                    let step = if l.planar { 1 } else { l.samples };
                    if l.predictor {
                        if sample_bytes == 2 {
                            for i in (step * 2..w * step * 2).step_by(2) {
                                let v = u16::from_ne_bytes([row[i], row[i + 1]]);
                                let p = u16::from_ne_bytes([row[i - step * 2], row[i - step * 2 + 1]]);
                                row[i..i + 2].copy_from_slice(&v.wrapping_add(p).to_ne_bytes());
                            }
                        } else if l.bits == 8 {
                            for i in step..w * step {
                                row[i] = row[i].wrapping_add(row[i - step]);
                            }
                        }
                    }
                    let y = y0 as usize + r;
                    if l.planar {
                        let px = sample_bytes * l.kept;
                        for x in 0..w {
                            let to = y * out_row + (x0 as usize + x) * px + plane * sample_bytes;
                            native[to..to + sample_bytes]
                                .copy_from_slice(&row[x * sample_bytes..(x + 1) * sample_bytes]);
                        }
                    } else if l.bits == 1 {
                        for x in 0..w {
                            let bit = (row[x / 8] >> (7 - x % 8)) & 1;
                            let xx = x0 as usize + x;
                            native[y * out_row + xx / 8] |= bit << (7 - xx % 8);
                        }
                    } else if kept_samples == l.samples {
                        let px = sample_bytes * l.samples;
                        let to = y * out_row + x0 as usize * px;
                        native[to..to + w * px].copy_from_slice(&row[..w * px]);
                    } else {
                        let (src_px, dst_px) = (sample_bytes * l.samples, sample_bytes * l.kept);
                        for x in 0..w {
                            let to = y * out_row + (x0 as usize + x) * dst_px;
                            native[to..to + dst_px].copy_from_slice(&row[x * src_px..x * src_px + dst_px]);
                        }
                    }
                }
            }
        }
    }

    let pixels = l.width as usize * l.height as usize;
    let sample = |i: usize| -> u16 {
        if sample_bytes == 2 {
            u16::from_ne_bytes([native[2 * i], native[2 * i + 1]])
        } else {
            u16::from(native[i])
        }
    };
    let data = match l.color {
        Color::Gray { white_is_zero } if l.bits == 1 => {
            let mut out = Vec::with_capacity(pixels);
            for y in 0..l.height as usize {
                for x in 0..l.width as usize {
                    let bit = (native[y * out_row + x / 8] >> (7 - x % 8)) & 1 == 1;
                    out.push(if bit != white_is_zero { 0xFF } else { 0 });
                }
            }
            out
        }
        Color::Cmyk => {
            let mut out = Vec::with_capacity(pixels * 3);
            for i in 0..pixels {
                let [c, m, y, k] = [sample(4 * i), sample(4 * i + 1), sample(4 * i + 2), sample(4 * i + 3)];
                if sample_bytes == 2 {
                    let kf = 1.0 - f32::from(k) / 65535.0;
                    for v in [c, m, y] {
                        out.push(narrow16(((65535.0 - f32::from(v)) * kf) as u16));
                    }
                } else {
                    let kf = 1.0 - f32::from(k) / 255.0;
                    for v in [c, m, y] {
                        out.push(((255.0 - f32::from(v)) * kf) as u8);
                    }
                }
            }
            out
        }
        Color::Gray { white_is_zero } => (0..pixels)
            .map(|i| {
                let v = sample(i);
                match (sample_bytes, white_is_zero) {
                    (2, true) => narrow16(0xFFFF - v),
                    (2, false) => narrow16(v),
                    (_, true) => !(v as u8),
                    _ => v as u8,
                }
            })
            .collect(),
        Color::Rgb | Color::Rgba if sample_bytes == 2 => (0..pixels * l.kept).map(|i| narrow16(sample(i))).collect(),
        Color::Rgb | Color::Rgba => native,
    };
    Image::from_raw(l.width, l.height, layout, data).ok_or(Error::Invalid("TIFF output size"))
}

/// Little-endian, uncompressed, chunky strips of about 64 KiB. Grey with alpha is written as RGBA.
pub(crate) fn encode(image: &Image) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    write(image, &mut out)?;
    Ok(out)
}

/// [`encode`]'s bytes written to `writer`: the header and tags, then the pixels straight from `image`, never a copy.
pub(crate) fn write(image: &Image, writer: &mut dyn std::io::Write) -> Result<()> {
    image.check_encodable()?;
    let image = if image.layout() == Layout::GrayAlpha {
        std::borrow::Cow::Owned(image.to_layout(Layout::Rgba))
    } else {
        std::borrow::Cow::Borrowed(image)
    };
    let (width, height) = image.dimensions();
    let channels = image.layout().channels();
    let stride = width as usize * channels;
    if image.data().len() as u64 + 4096 > u64::from(u32::MAX) {
        return Err(Error::Unsupported("TIFF larger than 4 GiB"));
    }
    let rows_per_strip = (65536 / stride.max(1)).clamp(1, height as usize);
    let strips = (height as usize).div_ceil(rows_per_strip);

    let mut out = Vec::with_capacity(512 + strips * 8);
    out.extend_from_slice(b"II*\0");
    out.extend_from_slice(&8u32.to_le_bytes());
    let mut tags: Vec<(u16, u16, u32, Vec<u8>)> = Vec::new();
    let short = |v: &[u16]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let long = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    tags.push((256, 4, 1, long(&[width])));
    tags.push((257, 4, 1, long(&[height])));
    tags.push((258, 3, channels as u32, short(&vec![8; channels])));
    tags.push((259, 3, 1, short(&[1])));
    tags.push((262, 3, 1, short(&[if image.layout().is_gray() { 1 } else { 2 }])));
    tags.push((273, 4, strips as u32, Vec::new()));
    tags.push((277, 3, 1, short(&[channels as u16])));
    tags.push((278, 4, 1, long(&[rows_per_strip as u32])));
    let counts: Vec<u32> = (0..strips)
        .map(|s| ((rows_per_strip.min(height as usize - s * rows_per_strip)) * stride) as u32)
        .collect();
    tags.push((279, 4, strips as u32, long(&counts)));
    tags.push((282, 5, 1, long(&[1, 1])));
    tags.push((283, 5, 1, long(&[1, 1])));
    tags.push((296, 3, 1, short(&[1])));
    if image.layout().has_alpha() {
        tags.push((338, 3, 1, short(&[2])));
    }

    let ifd_len = 2 + tags.len() * 12 + 4;
    let mut extra_at = 8 + ifd_len;
    let data_at = {
        let mut end = extra_at;
        for (tag, _, _, value) in &tags {
            let len = if *tag == 273 { strips * 4 } else { value.len() };
            if len > 4 {
                end += len;
            }
        }
        end
    };
    let offsets: Vec<u32> = (0..strips)
        .map(|s| (data_at + s * rows_per_strip * stride) as u32)
        .collect();
    let mut extra = Vec::new();
    out.extend_from_slice(&(tags.len() as u16).to_le_bytes());
    for (tag, kind, count, value) in &tags {
        let value = if *tag == 273 { long(&offsets) } else { value.clone() };
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        if value.len() <= 4 {
            let mut inline = [0u8; 4];
            inline[..value.len()].copy_from_slice(&value);
            out.extend_from_slice(&inline);
        } else {
            out.extend_from_slice(&(extra_at as u32).to_le_bytes());
            extra_at += value.len();
            extra.extend_from_slice(&value);
        }
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&extra);
    debug_assert_eq!(out.len(), data_at);
    writer.write_all(&out)?;
    writer.write_all(image.data())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_images_decode_to_the_same_pixels() {
        for layout in [Layout::Gray, Layout::Rgb, Layout::Rgba] {
            let image = Image::from_fn(300, 260, layout, |x, y| {
                [(x * 7) as u8, (y * 11) as u8, (x ^ y) as u8, 99]
            });
            let tiff = encode(&image).unwrap();
            assert_eq!(decode(&tiff, &Limits::default()).unwrap(), image, "{layout:?}");
        }
    }
}
