//! GIF: the first frame, expanded to RGBA and placed on a transparent canvas the size of the logical screen. A
//! palette index past the colour table stays transparent black; the background colour is ignored.

use crate::bitmap::{Image, Layout};
use crate::{Error, Format, Info, Limits, Result};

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

struct Lzw {
    prefix: Vec<u16>,
    suffix: Vec<u8>,
    first: Vec<u8>,
    stack: Vec<u8>,
}

/// Decodes GIF LZW (LSB-first codes, deferred clear allowed) into `out` until it is full.
fn lzw_decode(data: &[u8], min_size: u8, out: &mut [u8]) -> Result<()> {
    if !(1..=11).contains(&min_size) {
        return Err(Error::Invalid("GIF LZW code size"));
    }
    let clear = 1u16 << min_size;
    let end = clear + 1;
    let mut t = Lzw {
        prefix: vec![0; 4096],
        suffix: vec![0; 4096],
        first: vec![0; 4096],
        stack: Vec::with_capacity(4096),
    };
    for i in 0..clear {
        t.suffix[i as usize] = i as u8;
        t.first[i as usize] = i as u8;
    }
    let mut size = u32::from(min_size) + 1;
    let mut next = end + 1;
    let mut prev: Option<u16> = None;
    let (mut acc, mut nbits, mut pos, mut written) = (0u32, 0u32, 0usize, 0usize);
    while written < out.len() {
        while nbits < size {
            let Some(&byte) = data.get(pos) else {
                return Err(Error::Truncated);
            };
            acc |= u32::from(byte) << nbits;
            nbits += 8;
            pos += 1;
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
            out[written] = code as u8;
            written += 1;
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
            next += 1;
            if u32::from(next) == 1 << size && size < 12 {
                size += 1;
            }
        }
        t.stack.clear();
        let mut c = code;
        while c > end {
            t.stack.push(t.suffix[c as usize]);
            c = t.prefix[c as usize];
        }
        t.stack.push(c as u8);
        for &b in t.stack.iter().rev() {
            if written == out.len() {
                break;
            }
            out[written] = b;
            written += 1;
        }
        prev = Some(code);
    }
    Ok(())
}

pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let (mut r, width, height, global) = screen(bytes)?;
    limits.check(u32::from(width), u32::from(height), 4)?;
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
    if (fw as u64) * (fh as u64) * 5 > limits.max_alloc {
        return Err(Error::LimitExceeded("image allocation"));
    }
    let min_size = r.u8()?;
    let mut stream = Vec::new();
    loop {
        let len = r.u8()? as usize;
        if len == 0 {
            break;
        }
        stream.extend_from_slice(r.bytes(len)?);
    }
    let mut indices = vec![0u8; fw * fh];
    lzw_decode(&stream, min_size, &mut indices)?;

    let rows: Vec<usize> = if flags & 0x40 != 0 {
        [(0, 8), (4, 8), (2, 4), (1, 2)]
            .iter()
            .flat_map(|&(start, step)| (start..fh).step_by(step))
            .collect()
    } else {
        (0..fh).collect()
    };
    let mut image = Image::new(u32::from(width), u32::from(height), Layout::Rgba);
    let (cw, ch) = (u32::from(width), u32::from(height));
    let stride = cw as usize * 4;
    let canvas = image.data_mut();
    for (source_row, &y) in rows.iter().enumerate() {
        let cy = top + y as u32;
        if cy >= ch {
            continue;
        }
        let row = &indices[source_row * fw..(source_row + 1) * fw];
        for (x, &index) in row.iter().enumerate() {
            let cx = left + x as u32;
            if cx >= cw {
                break;
            }
            let Some(rgb) = palette.get(index as usize * 3..index as usize * 3 + 3) else {
                continue;
            };
            let at = cy as usize * stride + cx as usize * 4;
            canvas[at..at + 3].copy_from_slice(rgb);
            canvas[at + 3] = if transparent == Some(index) { 0 } else { 0xFF };
        }
    }
    Ok(image)
}
