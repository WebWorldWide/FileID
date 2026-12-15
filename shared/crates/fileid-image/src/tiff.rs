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

/// TIFF LZW: MSB-first codes, 9 to 12 bits, widening one code early, streamed row-by-row.
fn lzw_rows(
    data: &[u8],
    chunk_row: usize,
    stop_at: usize,
    row_needed: &mut dyn FnMut(usize) -> bool,
    on_row: &mut dyn FnMut(usize, &mut [u8]) -> Result<()>,
) -> Result<()> {
    if stop_at == 0 || chunk_row == 0 {
        return Ok(());
    }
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
    struct RowSink<'a> {
        row_buf: Vec<u8>,
        chunk_row: usize,
        stop_at: usize,
        row_idx: usize,
        row_pos: usize,
        active: bool,
        row_needed: &'a mut dyn FnMut(usize) -> bool,
        on_row: &'a mut dyn FnMut(usize, &mut [u8]) -> Result<()>,
    }

    impl RowSink<'_> {
        fn push(&mut self, bytes: &[u8]) -> Result<bool> {
            let mut off = 0usize;
            while off < bytes.len() {
                let take = (self.chunk_row - self.row_pos).min(bytes.len() - off);
                if self.active {
                    self.row_buf[self.row_pos..self.row_pos + take].copy_from_slice(&bytes[off..off + take]);
                }
                self.row_pos += take;
                off += take;
                if self.row_pos == self.chunk_row {
                    if self.active {
                        (self.on_row)(self.row_idx, &mut self.row_buf)?;
                    }
                    self.row_idx += 1;
                    self.row_pos = 0;
                    if self.row_idx >= self.stop_at {
                        return Ok(true);
                    }
                    self.active = (self.row_needed)(self.row_idx);
                }
            }
            Ok(false)
        }
    }

    let first_active = row_needed(0);
    let mut sink = RowSink {
        row_buf: vec![0u8; chunk_row],
        chunk_row,
        stop_at,
        row_idx: 0,
        row_pos: 0,
        active: first_active,
        row_needed,
        on_row,
    };
    let mut tmp = [0u8; 4096];

    while sink.row_idx < stop_at {
        while nbits < size {
            let Some(&byte) = data.get(pos) else {
                return Err(Error::Truncated);
            };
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
            257 => return Err(Error::Truncated),
            _ => {}
        }
        let Some(p) = prev else {
            if code > 255 {
                return Err(Error::Invalid("TIFF LZW code"));
            }
            prev = Some(code);
            if sink.push(&[code as u8])? {
                return Ok(());
            }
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
        if !sink.active && sink.row_pos + n < chunk_row {
            sink.row_pos += n;
            prev = Some(code);
            continue;
        }
        let mut c = code;
        for i in (0..n).rev() {
            tmp[i] = suffix[c as usize];
            c = prefix[c as usize];
        }
        prev = Some(code);
        if sink.push(&tmp[..n])? {
            return Ok(());
        }
    }
    Ok(())
}

fn packbits_rows(
    data: &[u8],
    chunk_row: usize,
    stop_at: usize,
    row_needed: &mut dyn FnMut(usize) -> bool,
    on_row: &mut dyn FnMut(usize, &mut [u8]) -> Result<()>,
) -> Result<()> {
    if stop_at == 0 || chunk_row == 0 {
        return Ok(());
    }
    let mut row_buf = vec![0u8; chunk_row];
    let mut row_idx = 0usize;
    let mut row_pos = 0usize;
    let mut active = row_needed(0);
    let mut pos = 0usize;
    while row_idx < stop_at && pos < data.len() {
        let h = data[pos] as i8;
        pos += 1;
        if h >= 0 {
            let n = (h as usize + 1).min(data.len() - pos);
            let mut off = 0usize;
            while off < n {
                let take = (chunk_row - row_pos).min(n - off);
                if active {
                    row_buf[row_pos..row_pos + take].copy_from_slice(&data[pos + off..pos + off + take]);
                }
                row_pos += take;
                off += take;
                if row_pos == chunk_row {
                    if active {
                        on_row(row_idx, &mut row_buf)?;
                    }
                    row_idx += 1;
                    row_pos = 0;
                    if row_idx >= stop_at {
                        return Ok(());
                    }
                    active = row_needed(row_idx);
                }
            }
            pos += n;
        } else if h != -128 {
            let Some(&b) = data.get(pos) else { break };
            pos += 1;
            let mut rem = (1 - i32::from(h)) as usize;
            while rem > 0 {
                let take = (chunk_row - row_pos).min(rem);
                if active {
                    row_buf[row_pos..row_pos + take].fill(b);
                }
                row_pos += take;
                rem -= take;
                if row_pos == chunk_row {
                    if active {
                        on_row(row_idx, &mut row_buf)?;
                    }
                    row_idx += 1;
                    row_pos = 0;
                    if row_idx >= stop_at {
                        return Ok(());
                    }
                    active = row_needed(row_idx);
                }
            }
        }
    }
    if row_idx < stop_at {
        return Err(Error::Truncated);
    }
    Ok(())
}

fn inflate_rows(
    data: &[u8],
    chunk_row: usize,
    stop_at: usize,
    row_needed: &mut dyn FnMut(usize) -> bool,
    on_row: &mut dyn FnMut(usize, &mut [u8]) -> Result<()>,
) -> Result<()> {
    if stop_at == 0 || chunk_row == 0 {
        return Ok(());
    }
    let [cmf, _, ..] = *data else {
        return Err(Error::Truncated);
    };
    if cmf & 0x0F != 8 {
        return Err(Error::Invalid("TIFF zlib header"));
    }
    let want = stop_at
        .checked_mul(chunk_row)
        .ok_or(Error::LimitExceeded("TIFF chunk size"))?;
    let mut row_idx = 0usize;
    let mut next = 0usize;
    let mut callback_err: Option<Error> = None;
    let mut sink = |buffer: &mut [u8], base: usize, ready: usize| {
        while row_idx < stop_at && callback_err.is_none() {
            let start = next - base;
            if start + chunk_row > ready {
                break;
            }
            if row_needed(row_idx)
                && let Err(e) = on_row(row_idx, &mut buffer[start..start + chunk_row])
            {
                callback_err = Some(e);
                break;
            }
            next += chunk_row;
            row_idx += 1;
        }
        next
    };
    fileid_zip::inflate_with(&data[2..], want, chunk_row, &mut sink)
        .map_err(|_| Error::Invalid("TIFF deflate data"))?;
    if let Some(e) = callback_err {
        return Err(e);
    }
    if row_idx < stop_at {
        return Err(Error::Truncated);
    }
    Ok(())
}

fn decompress_rows(
    l: &Layout2,
    data: &[u8],
    chunk_row: usize,
    stop_at: usize,
    needs_mut_row: bool,
    row_needed: &mut dyn FnMut(usize) -> bool,
    on_row: &mut dyn FnMut(usize, &mut [u8]) -> Result<()>,
) -> Result<()> {
    if stop_at == 0 {
        return Ok(());
    }
    match l.compression {
        1 => {
            let need = stop_at
                .checked_mul(chunk_row)
                .ok_or(Error::LimitExceeded("TIFF chunk size"))?;
            if data.len() < need {
                return Err(Error::Truncated);
            }
            let mut row_buf = if needs_mut_row {
                vec![0u8; chunk_row]
            } else {
                Vec::new()
            };
            for r in 0..stop_at {
                if !row_needed(r) {
                    continue;
                }
                let src = &data[r * chunk_row..(r + 1) * chunk_row];
                if needs_mut_row {
                    row_buf.copy_from_slice(src);
                    on_row(r, &mut row_buf)?;
                } else {
                    // `on_row` won't mutate `row` when `needs_mut_row` is false, wait — we need `&mut [u8]`.
                    // Allocate once only when needed, or pass `row_buf` for 16-bit/predictor and handle 8-bit in caller.
                    row_buf.resize(chunk_row, 0);
                    row_buf.copy_from_slice(src);
                    on_row(r, &mut row_buf)?;
                }
            }
            Ok(())
        }
        5 => lzw_rows(data, chunk_row, stop_at, row_needed, on_row),
        32773 => packbits_rows(data, chunk_row, stop_at, row_needed, on_row),
        _ => inflate_rows(data, chunk_row, stop_at, row_needed, on_row),
    }
}

fn prepare_row(l: &Layout2, little: bool, w: usize, row: &mut [u8]) {
    let sample_bytes = if l.bits == 16 { 2 } else { 1 };
    if sample_bytes == 2 {
        for s in row.as_chunks_mut::<2>().0 {
            let v = if little {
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
}

#[inline]
fn read_sample(row: &[u8], idx: usize, bits16: bool) -> u16 {
    if bits16 {
        u16::from_ne_bytes([row[2 * idx], row[2 * idx + 1]])
    } else {
        u16::from(row[idx])
    }
}

#[inline]
fn convert_chunky_pixel(l: &Layout2, row: &[u8], x: usize, out: &mut [u8; 4]) {
    let bits16 = l.bits == 16;
    let base = x * l.samples;
    match l.color {
        Color::Gray { white_is_zero } if l.bits == 1 => {
            let bit = (row[x / 8] >> (7 - x % 8)) & 1 == 1;
            out[0] = if bit != white_is_zero { 0xFF } else { 0 };
        }
        Color::Gray { white_is_zero } => {
            let v = read_sample(row, base, bits16);
            out[0] = match (bits16, white_is_zero) {
                (true, true) => narrow16(0xFFFF - v),
                (true, false) => narrow16(v),
                (false, true) => !(v as u8),
                (false, false) => v as u8,
            };
        }
        Color::Cmyk => {
            let [c, m, y, k] = [
                read_sample(row, base, bits16),
                read_sample(row, base + 1, bits16),
                read_sample(row, base + 2, bits16),
                read_sample(row, base + 3, bits16),
            ];
            if bits16 {
                let kf = 1.0 - f32::from(k) / 65535.0;
                for (i, v) in [c, m, y].into_iter().enumerate() {
                    out[i] = narrow16(((65535.0 - f32::from(v)) * kf) as u16);
                }
            } else {
                let kf = 1.0 - f32::from(k) / 255.0;
                for (i, v) in [c, m, y].into_iter().enumerate() {
                    out[i] = ((255.0 - f32::from(v)) * kf) as u8;
                }
            }
        }
        Color::Rgb | Color::Rgba => {
            for (ch, slot) in out.iter_mut().enumerate().take(l.kept) {
                let v = read_sample(row, base + ch, bits16);
                *slot = if bits16 { narrow16(v) } else { v as u8 };
            }
        }
    }
}

struct ChunksMeta<'a> {
    l: Layout2,
    layout: Layout,
    little: bool,
    tiled: bool,
    chunk_w: u32,
    chunk_h: u32,
    across: u64,
    down: u64,
    planes: usize,
    offsets: Vec<u64>,
    counts: Vec<u64>,
    chunk_row: usize,
    bytes: &'a [u8],
}

fn parse_chunks<'a>(bytes: &'a [u8], limits: &Limits, check_full_frame: bool) -> Result<ChunksMeta<'a>> {
    let ifd = Ifd::parse(bytes)?;
    let l = layout_of(&ifd)?;
    let layout = output_layout(l.color);
    let sample_bytes = if l.bits == 16 { 2 } else { 1 };
    let native_px = (l.kept * sample_bytes) as u64;
    if check_full_frame {
        limits.check(l.width, l.height, native_px + layout.channels() as u64)?;
    } else {
        limits.check(l.width, l.height, 0)?;
    }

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
    let chunk_row = (chunk_w as usize)
        .checked_mul(px_bits)
        .map(|bits| bits.div_ceil(8))
        .ok_or(Error::LimitExceeded("TIFF chunk size"))?;
    if check_full_frame {
        let want = chunk_row
            .checked_mul(chunk_h as usize)
            .ok_or(Error::LimitExceeded("TIFF chunk size"))?;
        if want as u64 > limits.max_alloc {
            return Err(Error::LimitExceeded("TIFF chunk size"));
        }
    }
    Ok(ChunksMeta {
        l,
        layout,
        little: ifd.reader.little,
        tiled,
        chunk_w,
        chunk_h,
        across,
        down,
        planes,
        offsets,
        counts,
        chunk_row,
        bytes,
    })
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let m = parse_chunks(bytes, limits, true)?;
    let l = &m.l;
    let channels = m.layout.channels();
    let mut image = Image::new(l.width, l.height, m.layout);
    let out_stride = l.width as usize * channels;
    let bits16 = l.bits == 16;
    let needs_mut_row = bits16 || l.predictor;

    for plane in 0..m.planes {
        if plane >= l.kept {
            break;
        }
        for cy in 0..m.down {
            for cx in 0..m.across {
                let index = (plane as u64 * m.across * m.down + cy * m.across + cx) as usize;
                let start = usize::try_from(m.offsets[index]).map_err(|_| Error::Truncated)?;
                let len = usize::try_from(m.counts[index]).unwrap_or(usize::MAX);
                let raw = m
                    .bytes
                    .get(start..start.saturating_add(len).min(m.bytes.len()))
                    .ok_or(Error::Truncated)?;
                let x0 = cx as u32 * m.chunk_w;
                let y0 = cy as u32 * m.chunk_h;
                let w = m.chunk_w.min(l.width - x0) as usize;
                let h = m.chunk_h.min(l.height - y0) as usize;
                let stop_at = if m.tiled { m.chunk_h as usize } else { h };
                let data = image.data_mut();
                let mut px = [0u8; 4];
                decompress_rows(
                    l,
                    raw,
                    m.chunk_row,
                    stop_at,
                    needs_mut_row,
                    &mut |r| r < h,
                    &mut |r, row| {
                        prepare_row(l, m.little, w, row);
                        let y = y0 as usize + r;
                        let dst = &mut data[y * out_stride + x0 as usize * channels..];
                        if l.planar {
                            for x in 0..w {
                                let v = read_sample(row, x, bits16);
                                dst[x * channels + plane] = if bits16 { narrow16(v) } else { v as u8 };
                            }
                        } else if !bits16
                            && !l.predictor
                            && l.kept == l.samples
                            && matches!(l.color, Color::Rgb | Color::Rgba)
                        {
                            dst[..w * channels].copy_from_slice(&row[..w * channels]);
                        } else {
                            for x in 0..w {
                                convert_chunky_pixel(l, row, x, &mut px);
                                dst[x * channels..x * channels + channels].copy_from_slice(&px[..channels]);
                            }
                        }
                        Ok(())
                    },
                )?;
            }
        }
    }
    Ok(image)
}

pub(crate) fn decode_samples(bytes: &[u8], limits: &Limits, columns: &[usize], rows: &[usize]) -> Result<Image> {
    let m = parse_chunks(bytes, limits, false)?;
    let l = &m.l;
    let channels = m.layout.channels();
    let sample_bytes = crate::check_sample_grid(l.width, l.height, columns, rows, channels, limits)?;
    let codec_overhead = match l.compression {
        1 => m.chunk_row as u64,
        5 => (m.chunk_row as u64).saturating_add(24 * 1024),
        32773 => m.chunk_row as u64,
        _ => (m.chunk_row as u64).saturating_add(32 * 1024 + 256 * 1024 + 300),
    };
    if codec_overhead.saturating_add(sample_bytes as u64) > limits.max_alloc {
        return Err(Error::LimitExceeded("image allocation"));
    }

    let mut out = Image::new(columns.len() as u32, rows.len() as u32, m.layout);
    if columns.is_empty() || rows.is_empty() {
        return Ok(out);
    }

    let mut sorted_rows = rows.to_vec();
    sorted_rows.sort_unstable();
    sorted_rows.dedup();
    let mut sorted_cols = columns.to_vec();
    sorted_cols.sort_unstable();
    sorted_cols.dedup();

    let bits16 = l.bits == 16;
    let needs_mut_row = bits16 || l.predictor;

    for plane in 0..m.planes {
        if plane >= l.kept {
            break;
        }
        for cy in 0..m.down {
            let y0 = cy as u32 * m.chunk_h;
            let h = m.chunk_h.min(l.height - y0) as usize;
            let y_lo = y0 as usize;
            let y_hi = y_lo + h;
            let r_start = sorted_rows.partition_point(|&y| y < y_lo);
            let r_end = sorted_rows.partition_point(|&y| y < y_hi);
            if r_start == r_end {
                continue;
            }
            let local_max_r = sorted_rows[r_end - 1] - y_lo;

            for cx in 0..m.across {
                let x0 = cx as u32 * m.chunk_w;
                let w = m.chunk_w.min(l.width - x0) as usize;
                let x_lo = x0 as usize;
                let x_hi = x_lo + w;
                let c_start = sorted_cols.partition_point(|&x| x < x_lo);
                let c_end = sorted_cols.partition_point(|&x| x < x_hi);
                if c_start == c_end {
                    continue;
                }

                let index = (plane as u64 * m.across * m.down + cy * m.across + cx) as usize;
                let start = usize::try_from(m.offsets[index]).map_err(|_| Error::Truncated)?;
                let len = usize::try_from(m.counts[index]).unwrap_or(usize::MAX);
                let raw = m
                    .bytes
                    .get(start..start.saturating_add(len).min(m.bytes.len()))
                    .ok_or(Error::Truncated)?;

                let needed_slice = &sorted_rows[r_start..r_end];
                let out_stride = columns.len() * channels;
                let out_data = out.data_mut();
                let mut px = [0u8; 4];

                decompress_rows(
                    l,
                    raw,
                    m.chunk_row,
                    local_max_r + 1,
                    needs_mut_row,
                    &mut |r| needed_slice.binary_search(&(y_lo + r)).is_ok(),
                    &mut |r, row| {
                        prepare_row(l, m.little, w, row);
                        let y = y_lo + r;
                        for (ri, _) in rows.iter().enumerate().filter(|&(_, &ry)| ry == y) {
                            for (ci, &x) in columns.iter().enumerate() {
                                if x >= x_lo && x < x_hi {
                                    let lx = x - x_lo;
                                    let at = (ri * out_stride) + ci * channels;
                                    if l.planar {
                                        let v = read_sample(row, lx, bits16);
                                        out_data[at + plane] = if bits16 { narrow16(v) } else { v as u8 };
                                    } else {
                                        convert_chunky_pixel(l, row, lx, &mut px);
                                        out_data[at..at + channels].copy_from_slice(&px[..channels]);
                                    }
                                }
                            }
                        }
                        Ok(())
                    },
                )?;
            }
        }
    }
    Ok(out)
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

    fn lzw_encode_tiff(raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let (mut acc, mut nbits) = (0u64, 0u32);
        let mut write_code = |code: u16, bits: u32| {
            acc = (acc << bits) | u64::from(code);
            nbits += bits;
            while nbits >= 8 {
                nbits -= 8;
                out.push((acc >> nbits) as u8);
            }
        };
        // Emit Clear (256), literal runs with dictionary reset when full, and EOI (257).
        write_code(256, 9);
        let mut next = 258u16;
        let mut size = 9u32;
        let mut table: std::collections::HashMap<(u16, u8), u16> = std::collections::HashMap::new();
        if let Some((&first, rest)) = raw.split_first() {
            let mut prefix = u16::from(first);
            for &b in rest {
                if let Some(&code) = table.get(&(prefix, b)) {
                    prefix = code;
                } else {
                    write_code(prefix, size);
                    if next < 4094 {
                        table.insert((prefix, b), next);
                        next += 1;
                        if u32::from(next) >= 1 << size && size < 12 {
                            size += 1;
                        }
                    } else {
                        write_code(256, size);
                        table.clear();
                        next = 258;
                        size = 9;
                    }
                    prefix = u16::from(b);
                }
            }
            write_code(prefix, size);
        }
        write_code(257, size);
        if nbits > 0 {
            out.push((acc << (8 - nbits)) as u8);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn build_tiff(
        width: u32,
        height: u32,
        bits_per_sample: &[u16],
        compression: u16,
        photometric: u16,
        samples_per_pixel: u16,
        rows_per_strip: u32,
        predictor: u16,
        strips: &[&[u8]],
    ) -> Vec<u8> {
        let mut out = b"II*\0".to_vec();
        out.extend_from_slice(&8u32.to_le_bytes());
        let short = |v: &[u16]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let long = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let counts: Vec<u32> = strips.iter().map(|s| s.len() as u32).collect();
        let mut tags: Vec<(u16, u16, u32, Vec<u8>)> = vec![
            (256, 4, 1, long(&[width])),
            (257, 4, 1, long(&[height])),
            (258, 3, bits_per_sample.len() as u32, short(bits_per_sample)),
            (259, 3, 1, short(&[compression])),
            (262, 3, 1, short(&[photometric])),
            (273, 4, strips.len() as u32, vec![0; strips.len() * 4]),
            (277, 3, 1, short(&[samples_per_pixel])),
            (278, 4, 1, long(&[rows_per_strip])),
            (279, 4, strips.len() as u32, long(&counts)),
        ];
        if predictor != 1 {
            tags.push((317, 3, 1, short(&[predictor])));
        }
        tags.sort_by_key(|(t, _, _, _)| *t);
        let ifd_len = 2 + tags.len() * 12 + 4;
        let mut extra_at = 8 + ifd_len;
        let mut offsets_pos = 0usize;
        let mut data_at = extra_at;
        for (tag, _, _, val) in &tags {
            if val.len() > 4 {
                if *tag == 273 {
                    offsets_pos = data_at;
                }
                data_at += val.len();
            }
        }
        let mut strip_offsets = Vec::with_capacity(strips.len());
        let mut cur = data_at;
        for s in strips {
            strip_offsets.push(cur as u32);
            cur += s.len();
        }
        out.extend_from_slice(&(tags.len() as u16).to_le_bytes());
        let mut extra = Vec::new();
        for (tag, kind, count, val) in &tags {
            let val = if *tag == 273 { long(&strip_offsets) } else { val.clone() };
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&kind.to_le_bytes());
            out.extend_from_slice(&count.to_le_bytes());
            if val.len() <= 4 {
                let mut inline = [0u8; 4];
                inline[..val.len()].copy_from_slice(&val);
                out.extend_from_slice(&inline);
            } else {
                let _ = offsets_pos;
                out.extend_from_slice(&(extra_at as u32).to_le_bytes());
                extra_at += val.len();
                extra.extend_from_slice(&val);
            }
        }
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&extra);
        for s in strips {
            out.extend_from_slice(s);
        }
        out
    }

    #[test]
    fn decode_samples_matches_decode_for_lzw_16bit_and_predictor() {
        let (w, h) = (37u32, 23u32);
        // 16-bit RGB with horizontal differencing (predictor=2) and LZW compression across 2 strips
        let mut raw_rows = Vec::with_capacity(w as usize * h as usize * 6);
        for y in 0..h {
            for x in 0..w {
                let r = ((x * 1700 + y * 300) % 65536) as u16;
                let g = ((y * 2300 + x * 111) % 65536) as u16;
                let b = (((x ^ y) * 1900) % 65536) as u16;
                raw_rows.extend_from_slice(&r.to_le_bytes());
                raw_rows.extend_from_slice(&g.to_le_bytes());
                raw_rows.extend_from_slice(&b.to_le_bytes());
            }
        }
        let row_bytes = w as usize * 6;
        let mut pred_rows = raw_rows.clone();
        for y in 0..h as usize {
            let row = &mut pred_rows[y * row_bytes..(y + 1) * row_bytes];
            for i in (6..row_bytes).step_by(2).rev() {
                let v = u16::from_le_bytes([row[i], row[i + 1]]);
                let p = u16::from_le_bytes([row[i - 6], row[i - 5]]);
                row[i..i + 2].copy_from_slice(&v.wrapping_sub(p).to_le_bytes());
            }
        }
        let split = 12 * row_bytes;
        let s0 = lzw_encode_tiff(&pred_rows[..split]);
        let s1 = lzw_encode_tiff(&pred_rows[split..]);
        let tiff = build_tiff(w, h, &[16, 16, 16], 5, 2, 3, 12, 2, &[&s0, &s1]);

        let full = decode(&tiff, &Limits::default()).unwrap();
        let cols: Vec<usize> = (0..9).map(|i| i * w as usize / 9).collect();
        let rows: Vec<usize> = (0..8).map(|i| i * h as usize / 8).collect();
        let sampled = decode_samples(&tiff, &Limits::default(), &cols, &rows).unwrap();
        assert_eq!(sampled.layout(), full.layout());
        for (r, &y) in rows.iter().enumerate() {
            for (c, &x) in cols.iter().enumerate() {
                assert_eq!(sampled.pixel(c as u32, r as u32), full.pixel(x as u32, y as u32));
            }
        }
    }

    #[test]
    fn over_50mp_16bit_lzw_tiff_streams_samples_without_full_allocation() {
        // 10,000 x 6,000 (60 MP) 16-bit RGB LZW TIFF: full native + 8-bit frame = 540 MB (> 512 MiB default max_alloc).
        // Construct 600 strips of 10 rows each where strips 0..300 and 300..600 share 2 compact LZW payloads.
        let (w, h, rows_per_strip) = (10_000u32, 6_000u32, 10u32);
        let strip_len = w as usize * rows_per_strip as usize * 6;
        let make_strip = |rgb16: [u16; 3]| -> Vec<u8> {
            let mut raw = Vec::with_capacity(strip_len);
            for _ in 0..(w * rows_per_strip) {
                for ch in rgb16 {
                    raw.extend_from_slice(&ch.to_le_bytes());
                }
            }
            lzw_encode_tiff(&raw)
        };
        let top_lzw = make_strip([51400, 12850, 25700]); // narrows to [200, 50, 100]
        let bot_lzw = make_strip([7710, 46260, 56540]); // narrows to [30, 180, 220]
        let n_strips = (h / rows_per_strip) as usize;
        let mut tiff = b"II*\0".to_vec();
        tiff.extend_from_slice(&8u32.to_le_bytes());
        let short = |v: &[u16]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let long = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let mut counts = Vec::with_capacity(n_strips);
        for s in 0..n_strips {
            counts.push(if s < n_strips / 2 { top_lzw.len() } else { bot_lzw.len() } as u32);
        }
        let tags: Vec<(u16, u16, u32, Vec<u8>)> = vec![
            (256, 4, 1, long(&[w])),
            (257, 4, 1, long(&[h])),
            (258, 3, 3, short(&[16, 16, 16])),
            (259, 3, 1, short(&[5])),
            (262, 3, 1, short(&[2])),
            (273, 4, n_strips as u32, vec![0; n_strips * 4]),
            (277, 3, 1, short(&[3])),
            (278, 4, 1, long(&[rows_per_strip])),
            (279, 4, n_strips as u32, long(&counts)),
        ];
        let ifd_len = 2 + tags.len() * 12 + 4;
        let mut extra_at = 8 + ifd_len;
        let data_at = extra_at + 6 + n_strips * 4 + n_strips * 4;
        let top_off = data_at as u32;
        let bot_off = (data_at + top_lzw.len()) as u32;
        let offsets: Vec<u32> = (0..n_strips)
            .map(|s| if s < n_strips / 2 { top_off } else { bot_off })
            .collect();
        tiff.extend_from_slice(&(tags.len() as u16).to_le_bytes());
        let mut extra = Vec::new();
        for (tag, kind, count, val) in &tags {
            let val = if *tag == 273 { long(&offsets) } else { val.clone() };
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&kind.to_le_bytes());
            tiff.extend_from_slice(&count.to_le_bytes());
            if val.len() <= 4 {
                let mut inline = [0u8; 4];
                inline[..val.len()].copy_from_slice(&val);
                tiff.extend_from_slice(&inline);
            } else {
                tiff.extend_from_slice(&(extra_at as u32).to_le_bytes());
                extra_at += val.len();
                extra.extend_from_slice(&val);
            }
        }
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(&extra);
        tiff.extend_from_slice(&top_lzw);
        tiff.extend_from_slice(&bot_lzw);
        assert!(tiff.len() < 128 * 1024, "compact fixture: {}", tiff.len());

        assert_eq!(
            decode(&tiff, &Limits::default()).err(),
            Some(Error::LimitExceeded("image allocation"))
        );
        let cap_50mp = Limits {
            max_pixels: 50_000_000,
            ..Limits::default()
        };
        assert_eq!(
            decode(&tiff, &cap_50mp).err(),
            Some(Error::LimitExceeded("image pixel count"))
        );

        let stream_limits = Limits {
            max_pixels: 128_000_000,
            max_alloc: 1024 * 1024,
            ..Limits::default()
        };
        let sampled = decode_samples(&tiff, &stream_limits, &[5, 9995], &[15, 4505]).unwrap();
        assert_eq!(sampled.pixel(0, 0), &[200, 50, 100]);
        assert_eq!(sampled.pixel(1, 1), &[30, 180, 220]);

        let too_tight = Limits {
            max_pixels: 128_000_000,
            max_alloc: 8192, // smaller than 10_000 * 6 row buffer
            ..Limits::default()
        };
        assert_eq!(
            decode_samples(&tiff, &too_tight, &[0], &[0]).err(),
            Some(Error::LimitExceeded("image allocation"))
        );
    }
}
