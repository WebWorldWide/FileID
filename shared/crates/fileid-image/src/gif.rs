//! GIF: the first frame, expanded to RGBA and placed on a transparent canvas the size of the logical screen. A
//! palette index past the colour table stays transparent black; the background colour is ignored.

use crate::bitmap::{Image, Layout};
use crate::{Error, Format, Info, Limits, Result};

#[derive(Clone)]
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let out = self.data.get(self.pos..self.pos + n).ok_or(Error::Truncated)?;
        self.pos += n;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn skip_sub_blocks(&mut self) -> Result<()> {
        loop {
            let len = self.u8()? as usize;
            if len == 0 {
                return Ok(());
            }
            self.bytes(len)?;
        }
    }
}

fn screen(bytes: &[u8]) -> Result<(Reader<'_>, u16, u16, Option<&[u8]>)> {
    if !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Err(Error::Invalid("not a GIF"));
    }
    let mut r = Reader { data: bytes, pos: 6 };
    let width = r.u16()?;
    let height = r.u16()?;
    let flags = r.u8()?;
    r.bytes(2)?;
    let global = if flags & 0x80 != 0 {
        Some(r.bytes(3 << ((flags & 7) + 1))?)
    } else {
        None
    };
    Ok((r, width, height, global))
}

pub(crate) fn info(bytes: &[u8]) -> Result<Info> {
    let (_, width, height, _) = screen(bytes)?;
    Ok(Info {
        format: Format::Gif,
        width: u32::from(width),
        height: u32::from(height),
        layout: Layout::Rgba,
        bits: 8,
    })
}

struct SubBlocks<'a> {
    r: Reader<'a>,
    rem: usize,
    done: bool,
}

impl<'a> SubBlocks<'a> {
    fn new(r: Reader<'a>) -> Self {
        Self { r, rem: 0, done: false }
    }

    fn next_byte(&mut self) -> Result<Option<u8>> {
        while self.rem == 0 {
            if self.done {
                return Ok(None);
            }
            let len = self.r.u8()? as usize;
            if len == 0 {
                self.done = true;
                return Ok(None);
            }
            self.rem = len;
        }
        self.rem -= 1;
        Ok(Some(self.r.u8()?))
    }
}

struct Lzw {
    prefix: Vec<u16>,
    suffix: Vec<u8>,
    first: Vec<u8>,
    length: Vec<u16>,
    stack: Vec<u8>,
}

struct RowMapper {
    interlaced: bool,
    fh: usize,
    pass: usize,
    y: usize,
}

impl RowMapper {
    fn new(interlaced: bool, fh: usize) -> Self {
        Self {
            interlaced,
            fh,
            pass: 0,
            y: 0,
        }
    }

    fn current_y(&self) -> usize {
        self.y
    }

    fn advance(&mut self) {
        if !self.interlaced {
            self.y += 1;
            return;
        }
        const PASSES: [(usize, usize); 4] = [(0, 8), (4, 8), (2, 4), (1, 2)];
        self.y += PASSES[self.pass].1;
        while self.y >= self.fh {
            self.pass += 1;
            if self.pass >= 4 {
                break;
            }
            self.y = PASSES[self.pass].0;
        }
    }
}

/// Decodes GIF LZW (LSB-first codes, deferred clear allowed) row-by-row without allocating a full-frame index buffer.
fn lzw_decode_rows(
    mut blocks: SubBlocks<'_>,
    min_size: u8,
    fw: usize,
    fh: usize,
    interlaced: bool,
    row_needed: &mut dyn FnMut(usize) -> bool,
    on_row: &mut dyn FnMut(usize, &[u8]),
) -> Result<()> {
    if !(1..=11).contains(&min_size) {
        return Err(Error::Invalid("GIF LZW code size"));
    }
    let clear = 1u16 << min_size;
    let end = clear + 1;
    let mut t = Lzw {
        prefix: vec![0; 4096],
        suffix: vec![0; 4096],
        first: vec![0; 4096],
        length: vec![1; 4096],
        stack: Vec::with_capacity(4096),
    };
    for i in 0..clear {
        t.suffix[i as usize] = i as u8;
        t.first[i as usize] = i as u8;
    }
    let mut size = u32::from(min_size) + 1;
    let mut next = end + 1;
    let mut prev: Option<u16> = None;
    let (mut acc, mut nbits) = (0u32, 0u32);
    let mut row_buf = vec![0u8; fw];
    let mut mapper = RowMapper::new(interlaced, fh);
    let mut source_row = 0usize;
    let mut x = 0usize;
    let mut active = row_needed(mapper.current_y());

    while source_row < fh {
        while nbits < size {
            let Some(byte) = blocks.next_byte()? else {
                return Err(Error::Truncated);
            };
            acc |= u32::from(byte) << nbits;
            nbits += 8;
        }
        let code = (acc & ((1 << size) - 1)) as u16;
        acc >>= size;
        nbits -= size;
        if code == clear {
            size = u32::from(min_size) + 1;
            next = end + 1;
            prev = None;
            continue;
        }
        if code == end {
            return Err(Error::Truncated);
        }
        let Some(p) = prev else {
            if code >= clear {
                return Err(Error::Invalid("GIF LZW code"));
            }
            if active {
                row_buf[x] = code as u8;
            }
            x += 1;
            if x == fw {
                if active {
                    on_row(mapper.current_y(), &row_buf);
                }
                source_row += 1;
                if source_row < fh {
                    mapper.advance();
                    active = row_needed(mapper.current_y());
                }
                x = 0;
            }
            prev = Some(code);
            continue;
        };
        let first = if code < next {
            t.first[code as usize]
        } else if code == next {
            t.first[p as usize]
        } else {
            return Err(Error::Invalid("GIF LZW code"));
        };
        if next < 4096 {
            t.prefix[next as usize] = p;
            t.suffix[next as usize] = first;
            t.first[next as usize] = t.first[p as usize];
            t.length[next as usize] = t.length[p as usize] + 1;
            next += 1;
            if u32::from(next) == 1 << size && size < 12 {
                size += 1;
            }
        }
        let str_len = t.length[code as usize] as usize;
        if !active && x + str_len < fw {
            x += str_len;
            prev = Some(code);
            continue;
        }
        t.stack.clear();
        let mut c = code;
        while c > end {
            t.stack.push(t.suffix[c as usize]);
            c = t.prefix[c as usize];
        }
        t.stack.push(c as u8);
        for &b in t.stack.iter().rev() {
            if active {
                row_buf[x] = b;
            }
            x += 1;
            if x == fw {
                if active {
                    on_row(mapper.current_y(), &row_buf);
                }
                source_row += 1;
                if source_row >= fh {
                    break;
                }
                mapper.advance();
                active = row_needed(mapper.current_y());
                x = 0;
            }
        }
        prev = Some(code);
    }
    Ok(())
}

struct Frame<'a> {
    width: u16,
    height: u16,
    left: u32,
    top: u32,
    fw: usize,
    fh: usize,
    interlaced: bool,
    palette: &'a [u8],
    transparent: Option<u8>,
    min_size: u8,
    blocks: SubBlocks<'a>,
}

fn parse_first_frame(bytes: &[u8]) -> Result<Frame<'_>> {
    let (mut r, width, height, global) = screen(bytes)?;
    let mut transparent: Option<u8> = None;
    loop {
        match r.u8()? {
            0x21 => {
                let label = r.u8()?;
                if label == 0xF9 {
                    let len = r.u8()? as usize;
                    let body = r.bytes(len)?;
                    if len >= 4 {
                        transparent = (body[0] & 1 != 0).then_some(body[3]);
                    }
                }
                r.skip_sub_blocks()?;
            }
            0x2C => break,
            0x3B => return Err(Error::Invalid("GIF has no image")),
            _ => return Err(Error::Invalid("GIF block type")),
        }
    }
    let left = u32::from(r.u16()?);
    let top = u32::from(r.u16()?);
    let fw = r.u16()? as usize;
    let fh = r.u16()? as usize;
    let flags = r.u8()?;
    let local = if flags & 0x80 != 0 {
        Some(r.bytes(3 << ((flags & 7) + 1))?)
    } else {
        None
    };
    let palette = local
        .or(global)
        .ok_or(Error::Invalid("GIF frame has no colour table"))?;
    if fw == 0 || fh == 0 {
        return Err(Error::Invalid("GIF frame has no pixels"));
    }
    let min_size = r.u8()?;
    let mut check = r.clone();
    check.skip_sub_blocks()?;
    Ok(Frame {
        width,
        height,
        left,
        top,
        fw,
        fh,
        interlaced: flags & 0x40 != 0,
        palette,
        transparent,
        min_size,
        blocks: SubBlocks::new(r),
    })
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let f = parse_first_frame(bytes)?;
    limits.check(u32::from(f.width), u32::from(f.height), 4)?;
    if (f.fw as u64) * (f.fh as u64) * 5 > limits.max_alloc {
        return Err(Error::LimitExceeded("image allocation"));
    }
    let mut image = Image::new(u32::from(f.width), u32::from(f.height), Layout::Rgba);
    let (cw, ch) = (u32::from(f.width), u32::from(f.height));
    let stride = cw as usize * 4;
    let canvas = image.data_mut();
    lzw_decode_rows(
        f.blocks,
        f.min_size,
        f.fw,
        f.fh,
        f.interlaced,
        &mut |y| f.top + (y as u32) < ch,
        &mut |y, row| {
            let cy = f.top + y as u32;
            for (x, &index) in row.iter().enumerate() {
                let cx = f.left + x as u32;
                if cx >= cw {
                    break;
                }
                let Some(rgb) = f.palette.get(index as usize * 3..index as usize * 3 + 3) else {
                    continue;
                };
                let at = cy as usize * stride + cx as usize * 4;
                canvas[at..at + 3].copy_from_slice(rgb);
                canvas[at + 3] = if f.transparent == Some(index) { 0 } else { 0xFF };
            }
        },
    )?;
    Ok(image)
}

pub(crate) fn decode_samples(bytes: &[u8], limits: &Limits, columns: &[usize], rows: &[usize]) -> Result<Image> {
    let f = parse_first_frame(bytes)?;
    let (cw, ch) = (u32::from(f.width), u32::from(f.height));
    limits.check(cw, ch, 0)?;
    limits.check(f.fw as u32, f.fh as u32, 0)?;
    let sample_bytes = crate::check_sample_grid(cw, ch, columns, rows, 4, limits)?;
    let working_alloc = (f.fw as u64)
        .saturating_add(32 * 1024)
        .saturating_add(sample_bytes as u64);
    if working_alloc > limits.max_alloc {
        return Err(Error::LimitExceeded("image allocation"));
    }
    let mut out = Image::new(columns.len() as u32, rows.len() as u32, Layout::Rgba);
    if columns.is_empty() || rows.is_empty() {
        return Ok(out);
    }
    let (top, left, fw) = (f.top as usize, f.left as usize, f.fw);
    let mut sorted_rows: Vec<usize> = rows
        .iter()
        .copied()
        .filter(|&cy| cy >= top && cy < top + f.fh)
        .map(|cy| cy - top)
        .collect();
    sorted_rows.sort_unstable();
    sorted_rows.dedup();
    lzw_decode_rows(
        f.blocks,
        f.min_size,
        f.fw,
        f.fh,
        f.interlaced,
        &mut |y| sorted_rows.binary_search(&y).is_ok(),
        &mut |y, row| {
            let cy = top + y;
            for (ri, _) in rows.iter().enumerate().filter(|&(_, &ry)| ry == cy) {
                for (ci, &cx) in columns.iter().enumerate() {
                    if cx < left || cx >= left + fw {
                        continue;
                    }
                    let index = row[cx - left];
                    let Some(rgb) = f.palette.get(index as usize * 3..index as usize * 3 + 3) else {
                        continue;
                    };
                    let px = [
                        rgb[0],
                        rgb[1],
                        rgb[2],
                        if f.transparent == Some(index) { 0 } else { 0xFF },
                    ];
                    out.set_pixel(ci as u32, ri as u32, &px);
                }
            }
        },
    )?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lzw_encode_gif(min_size: u8, indices: &[u8]) -> Vec<u8> {
        let clear = 1u16 << min_size;
        let end = clear + 1;
        let mut out = Vec::new();
        let (mut acc, mut nbits) = (0u32, 0u32);
        let mut size = u32::from(min_size) + 1;
        let mut write_code = |code: u16, bits: u32| {
            acc |= u32::from(code) << nbits;
            nbits += bits;
            while nbits >= 8 {
                out.push(acc as u8);
                acc >>= 8;
                nbits -= 8;
            }
        };
        write_code(clear, size);
        let mut next = end + 1;
        let mut table: std::collections::HashMap<(u16, u8), u16> = std::collections::HashMap::new();
        if let Some((&first, rest)) = indices.split_first() {
            let mut prefix = u16::from(first);
            for &b in rest {
                if let Some(&code) = table.get(&(prefix, b)) {
                    prefix = code;
                } else {
                    write_code(prefix, size);
                    if next < 4096 {
                        table.insert((prefix, b), next);
                        next += 1;
                        if u32::from(next) > (1 << size) && size < 12 {
                            size += 1;
                        }
                    } else {
                        write_code(clear, size);
                        table.clear();
                        next = end + 1;
                        size = u32::from(min_size) + 1;
                    }
                    prefix = u16::from(b);
                }
            }
            write_code(prefix, size);
        }
        write_code(end, size);
        if nbits > 0 {
            out.push(acc as u8);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn build_gif(
        cw: u16,
        ch: u16,
        left: u16,
        top: u16,
        fw: u16,
        fh: u16,
        interlaced: bool,
        transparent: Option<u8>,
        palette: &[[u8; 3]],
        lzw_bytes: &[u8],
        min_size: u8,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"GIF89a");
        out.extend_from_slice(&cw.to_le_bytes());
        out.extend_from_slice(&ch.to_le_bytes());
        out.extend_from_slice(&[0x80, 0, 0]); // global table: 2^1 = 2 entries
        for i in 0..2 {
            out.extend_from_slice(&palette.get(i).copied().unwrap_or([0, 0, 0]));
        }
        if let Some(t) = transparent {
            out.extend_from_slice(&[0x21, 0xF9, 4, 1, 0, 0, t, 0]);
        }
        out.extend_from_slice(&[0x2C]);
        out.extend_from_slice(&left.to_le_bytes());
        out.extend_from_slice(&top.to_le_bytes());
        out.extend_from_slice(&fw.to_le_bytes());
        out.extend_from_slice(&fh.to_le_bytes());
        out.push(if interlaced { 0x40 } else { 0 });
        out.push(min_size);
        for chunk in lzw_bytes.chunks(250) {
            out.push(chunk.len() as u8);
            out.extend_from_slice(chunk);
        }
        out.push(0);
        out.push(0x3B);
        out
    }

    #[test]
    fn decode_samples_matches_decode_for_interlaced_and_subcanvas_gif() {
        let palette = [[10, 20, 30], [220, 140, 40]];
        let (cw, ch, left, top, fw, fh) = (25u16, 21u16, 3u16, 2u16, 17u16, 15u16);
        let rows: Vec<usize> = [(0, 8), (4, 8), (2, 4), (1, 2)]
            .iter()
            .flat_map(|&(start, step)| (start..fh as usize).step_by(step))
            .collect();
        let mut indices = Vec::with_capacity(fw as usize * fh as usize);
        for y in rows {
            for x in 0..fw as usize {
                indices.push(((x + y) % 2) as u8);
            }
        }
        let lzw = lzw_encode_gif(2, &indices);
        let gif = build_gif(cw, ch, left, top, fw, fh, true, Some(0), &palette, &lzw, 2);

        let full = decode(&gif, &Limits::default()).unwrap();
        let cols: Vec<usize> = (0..9).map(|i| i * cw as usize / 9).collect();
        let sample_rows: Vec<usize> = (0..8).map(|i| i * ch as usize / 8).collect();
        let sampled = decode_samples(&gif, &Limits::default(), &cols, &sample_rows).unwrap();
        for (r, &y) in sample_rows.iter().enumerate() {
            for (c, &x) in cols.iter().enumerate() {
                assert_eq!(sampled.pixel(c as u32, r as u32), full.pixel(x as u32, y as u32));
            }
        }
    }

    #[test]
    fn over_50mp_gif_streams_samples_and_enforces_guards() {
        let (w, h) = (10_000u16, 6_000u16); // 60 MP
        let palette = [[15, 25, 35], [240, 120, 60]];
        // Encode two 30 MP solid halves directly with deferred clears in 12-bit LZW (~150 KB).
        let min_size = 2u8;
        let clear = 1u16 << min_size;
        let end = clear + 1;
        let mut out = Vec::new();
        let (mut acc, mut nbits) = (0u32, 0u32);
        let mut size = u32::from(min_size) + 1;
        let mut write_code = |code: u16, bits: u32| {
            acc |= u32::from(code) << nbits;
            nbits += bits;
            while nbits >= 8 {
                out.push(acc as u8);
                acc >>= 8;
                nbits -= 8;
            }
        };
        let mut encode_solid = |symbol: u16, count: usize, size: &mut u32| {
            write_code(clear, *size);
            *size = u32::from(min_size) + 1;
            let mut next = end + 1;
            let mut lens = [1usize; 4096];
            write_code(symbol, *size);
            let mut prev = symbol;
            let mut written = 1usize;
            while next < 4096 && written < count {
                // Emitting `prev` causes the decoder to define `next = prev + symbol` of length `lens[prev] + 1`,
                // except on the first iteration when `prev` is `symbol` and the code emitted is `symbol` (len 1).
                let code = if next == end + 1 { symbol } else { next - 1 };
                let clen = lens[code as usize];
                if written + clen > count {
                    break;
                }
                write_code(code, *size);
                written += clen;
                lens[next as usize] = lens[prev as usize] + 1;
                prev = code;
                next += 1;
                if u32::from(next) == (1 << *size) && *size < 12 {
                    *size += 1;
                }
            }
            let max_code = next - 1;
            let max_len = lens[max_code as usize];
            while written + max_len <= count {
                write_code(max_code, *size);
                written += max_len;
            }
            while written < count {
                write_code(symbol, *size);
                written += 1;
            }
        };
        encode_solid(0, 30_000_000, &mut size);
        encode_solid(1, 30_000_000, &mut size);
        write_code(end, size);
        if nbits > 0 {
            out.push(acc as u8);
        }

        let gif = build_gif(w, h, 0, 0, w, h, false, None, &palette, &out, min_size);
        assert!(gif.len() < 100 * 1024, "compact 60 MP GIF: {}", gif.len());

        let cap_50mp = Limits {
            max_pixels: 50_000_000,
            ..Limits::default()
        };
        assert_eq!(
            decode(&gif, &cap_50mp).err(),
            Some(Error::LimitExceeded("image pixel count"))
        );

        let stream_limits = Limits {
            max_pixels: 128_000_000,
            max_alloc: 256 * 1024,
            ..Limits::default()
        };
        let sampled = decode_samples(&gif, &stream_limits, &[10, 9990], &[500, 4500]).unwrap();
        assert_eq!(sampled.pixel(0, 0), &[15, 25, 35, 255]);
        assert_eq!(sampled.pixel(1, 1), &[240, 120, 60, 255]);

        let too_tight = Limits {
            max_pixels: 128_000_000,
            max_alloc: 4096,
            ..Limits::default()
        };
        assert_eq!(
            decode_samples(&gif, &too_tight, &[0], &[0]).err(),
            Some(Error::LimitExceeded("image allocation"))
        );
    }
}
