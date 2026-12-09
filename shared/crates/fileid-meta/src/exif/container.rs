use std::borrow::Cow;

use super::{Error, tiff};

const DETECT_LEN: usize = 4096;
const MAX_HEIF_EXIF: usize = 131_070;

/// Finds the TIFF structure inside a container file.
pub(super) fn locate(bytes: &[u8]) -> Result<Cow<'_, [u8]>, Error> {
    let head = &bytes[..bytes.len().min(DETECT_LEN)];
    if tiff::is_tiff(head) {
        Ok(Cow::Borrowed(bytes))
    } else if head.starts_with(&[0xff, 0xd8]) {
        jpeg(bytes).map(Cow::Borrowed)
    } else if head.starts_with(PNG_SIGNATURE) {
        png(bytes).map(Cow::Borrowed)
    } else if is_heif(head) {
        heif(bytes).map(Cow::Owned)
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        webp(bytes).map(Cow::Borrowed)
    } else {
        Err(Error("Unknown image format"))
    }
}

const BROKEN: Error = Error("Truncated container");

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let end = self.pos.checked_add(len).ok_or(BROKEN)?;
        let taken = self.data.get(self.pos..end).ok_or(BROKEN)?;
        self.pos = end;
        Ok(taken)
    }

    fn u16(&mut self) -> Result<u16, Error> {
        let bytes = self.take(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }
}

fn jpeg(data: &[u8]) -> Result<&[u8], Error> {
    let mut cursor = Cursor { data, pos: 2 };
    loop {
        let rest = data.get(cursor.pos..).ok_or(BROKEN)?;
        cursor.pos += find_ff(rest).ok_or(BROKEN)? + 1;
        let code = loop {
            let byte = cursor.take(1)?[0];
            if byte != 0xff {
                break byte;
            }
        };
        match code {
            0x00 | 0x01 | 0xd0..=0xd7 => continue,
            0xd8 => return Err(Error("Unexpected SOI")),
            0xd9 => return Err(Error("No EXIF segment")),
            _ => {}
        }
        let len = usize::from(cursor.u16()?)
            .checked_sub(2)
            .ok_or(Error("Invalid segment length"))?;
        let segment = cursor.take(len)?;
        if code == 0xe1 && segment.starts_with(b"Exif\0\0") {
            return Ok(&segment[6..]);
        }
    }
}

/// Index of the first 0xFF byte, eight bytes per step: a JPEG without EXIF is walked to its EOI through the whole
/// entropy-coded scan.
fn find_ff(data: &[u8]) -> Option<usize> {
    const ONES: u64 = u64::from_le_bytes([0x01; 8]);
    const HIGHS: u64 = u64::from_le_bytes([0x80; 8]);
    let (chunks, _) = data.as_chunks::<8>();
    for (i, chunk) in chunks.iter().enumerate() {
        let inverted = !u64::from_le_bytes(*chunk);
        let zero_bytes = inverted.wrapping_sub(ONES) & !inverted & HIGHS;
        if zero_bytes != 0 {
            return Some(i * 8 + (zero_bytes.trailing_zeros() / 8) as usize);
        }
    }
    let done = chunks.len() * 8;
    data[done..].iter().position(|&b| b == 0xff).map(|p| done + p)
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn png(data: &[u8]) -> Result<&[u8], Error> {
    let mut cursor = Cursor {
        data,
        pos: PNG_SIGNATURE.len(),
    };
    loop {
        if cursor.pos >= data.len() {
            return Err(Error("No EXIF chunk"));
        }
        let header = cursor.take(8)?;
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        if &header[4..8] == b"eXIf" {
            return cursor.take(len);
        }
        cursor.take(len.checked_add(4).ok_or(Error("Invalid chunk length"))?)?;
    }
}

fn webp(data: &[u8]) -> Result<&[u8], Error> {
    let mut cursor = Cursor { data, pos: 12 };
    let declared = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let mut remaining = declared.checked_sub(4).ok_or(Error("Invalid header file size"))?;
    while remaining > 0 {
        remaining = remaining.checked_sub(8).ok_or(Error("Chunk overflowing parent"))?;
        let header = cursor.take(8)?;
        let mut size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        remaining = remaining.checked_sub(size).ok_or(Error("Chunk overflowing parent"))?;
        if &header[..4] == b"EXIF" {
            return cursor.take(size);
        }
        if !size.is_multiple_of(2) && remaining > 0 {
            remaining -= 1;
            size += 1;
        }
        cursor.take(size)?;
    }
    Err(Error("No EXIF chunk"))
}

const HEIF_BRANDS: [&[u8]; 2] = [b"mif1", b"msf1"];

struct Boxes<'a> {
    inner: &'a [u8],
}

impl<'a> Boxes<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let taken = self.inner.get(..len).ok_or(Error("Box too small"))?;
        self.inner = &self.inner[len..];
        Ok(taken)
    }

    fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, Error> {
        let b = self.take(8)?;
        Ok(u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }

    fn array4(&mut self) -> Result<[u8; 4], Error> {
        let b = self.take(4)?;
        Ok([b[0], b[1], b[2], b[3]])
    }

    fn child(&mut self) -> Result<([u8; 4], Boxes<'a>), Error> {
        let size = self.u32()? as usize;
        let kind = self.array4()?;
        let body_len = match size {
            0 => Some(self.inner.len()),
            1 => usize::try_from(self.u64()?).ok().and_then(|n| n.checked_sub(16)),
            _ => size.checked_sub(8),
        }
        .ok_or(Error("Invalid box size"))?;
        Ok((
            kind,
            Boxes {
                inner: self.take(body_len)?,
            },
        ))
    }

    fn full_box_version(&mut self) -> Result<u32, Error> {
        Ok(self.u32()? >> 24)
    }

    /// A 0-, 4- or 8-byte big-endian integer; any other width is invalid.
    fn sized(&mut self, width: usize) -> Result<u64, Error> {
        match width {
            0 => Ok(0),
            4 => self.u32().map(u64::from),
            8 => self.u64(),
            _ => Err(Error("Invalid field width")),
        }
    }
}

fn is_heif(head: &[u8]) -> bool {
    let mut boxes = Boxes { inner: head };
    while let Ok((kind, mut body)) = boxes.child() {
        if &kind == b"ftyp" {
            if body.take(8).is_err() {
                return false;
            }
            while let Ok(brand) = body.array4() {
                if HEIF_BRANDS.contains(&brand.as_slice()) {
                    return true;
                }
            }
            return false;
        }
    }
    false
}

struct Location {
    construction_method: u8,
    extents: Vec<(u64, u64)>,
    base_offset: u64,
}

fn box_body(data: &[u8], start: usize, size: u64) -> Result<&[u8], Error> {
    if size == u64::MAX {
        return Ok(&data[start..]);
    }
    let len = usize::try_from(size).map_err(|_| Error("Box is larger than the address space"))?;
    let end = start.checked_add(len).ok_or(BROKEN)?;
    data.get(start..end).ok_or(BROKEN)
}

fn heif(data: &[u8]) -> Result<Vec<u8>, Error> {
    let mut pos: u64 = 0;
    let mut ftyp_checked = false;
    loop {
        let start = usize::try_from(pos).unwrap_or(usize::MAX);
        if start >= data.len() {
            return Err(Error("No EXIF item"));
        }
        let mut header = Cursor { data, pos: start };
        let head = header.take(8)?;
        let size = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
            0 => Some(u64::MAX),
            1 => {
                let wide = header.take(8)?;
                u64::from_be_bytes([wide[0], wide[1], wide[2], wide[3], wide[4], wide[5], wide[6], wide[7]])
                    .checked_sub(16)
            }
            n => u64::from(n).checked_sub(8),
        }
        .ok_or(Error("Invalid box size"))?;
        let kind = &head[4..8];
        let body_start = header.pos;
        let body = || box_body(data, body_start, size);
        match kind {
            b"ftyp" => {
                let mut boxes = Boxes { inner: body()? };
                boxes.take(8)?;
                let mut found = false;
                while let Ok(brand) = boxes.array4() {
                    if HEIF_BRANDS.contains(&brand.as_slice()) {
                        found = true;
                        break;
                    }
                }
                if !found {
                    return Err(Error("No compatible brand recognized"));
                }
                ftyp_checked = true;
            }
            b"meta" => {
                if !ftyp_checked {
                    return Err(Error("MetaBox found before FileTypeBox"));
                }
                let exif = heif_meta(data, Boxes { inner: body()? })?;
                return heif_tiff_offset(exif);
            }
            _ => {}
        }
        pos = if size == u64::MAX {
            u64::try_from(data.len()).unwrap_or(u64::MAX)
        } else {
            i64::try_from(size).map_err(|_| Error("Large seek not supported"))?;
            body_start as u64 + size
        };
    }
}

fn heif_tiff_offset(mut block: Vec<u8>) -> Result<Vec<u8>, Error> {
    if block.len() < 4 {
        return Err(Error("ExifDataBlock too small"));
    }
    let offset = u32::from_be_bytes([block[0], block[1], block[2], block[3]]) as usize;
    if block.len() - 4 < offset {
        return Err(Error("Invalid Exif header offset"));
    }
    block.drain(..4 + offset);
    Ok(block)
}

fn heif_meta(data: &[u8], mut meta: Boxes<'_>) -> Result<Vec<u8>, Error> {
    if meta.full_box_version()? != 0 {
        return Err(Error("Unsupported MetaBox"));
    }
    let mut idat = None;
    let mut iloc = None;
    let mut exif_item = None;
    while !meta.inner.is_empty() {
        let (kind, body) = meta.child()?;
        match &kind {
            b"idat" => idat = Some(body.inner),
            b"iinf" => heif_iinf(body, &mut exif_item)?,
            b"iloc" => iloc = Some(body),
            _ => {}
        }
    }
    let item = exif_item.ok_or(Error("No EXIF item"))?;
    let location = heif_iloc(iloc.ok_or(Error("No ItemLocationBox"))?, item)?
        .ok_or(Error("No matching item in ItemLocationBox"))?;
    let mut out = Vec::new();
    match location.construction_method {
        0 => {
            for &(offset, length) in &location.extents {
                let offset = location
                    .base_offset
                    .checked_add(offset)
                    .ok_or(Error("Invalid offset"))?;
                let start = usize::try_from(offset).unwrap_or(usize::MAX);
                if length == 0 {
                    let rest = data.get(start..).unwrap_or(&[]);
                    if out.len() + rest.len() > MAX_HEIF_EXIF {
                        return Err(Error("Exif data too large"));
                    }
                    out.extend_from_slice(rest);
                } else {
                    let length = usize::try_from(length).map_err(|_| Error("Extent too large"))?;
                    let end = start.checked_add(length).ok_or(BROKEN)?;
                    if out.len() + length > MAX_HEIF_EXIF {
                        return Err(Error("Exif data too large"));
                    }
                    out.extend_from_slice(data.get(start..end).ok_or(BROKEN)?);
                }
            }
        }
        1 => {
            let idat = idat.ok_or(Error("No ItemDataBox"))?;
            for &(offset, length) in &location.extents {
                let offset = location
                    .base_offset
                    .checked_add(offset)
                    .ok_or(Error("Invalid offset"))?;
                let end = offset.checked_add(length).ok_or(Error("Invalid length"))?;
                let start = usize::try_from(offset).map_err(|_| Error("Offset too large"))?;
                let end = usize::try_from(end).map_err(|_| Error("Length too large"))?;
                let slice = if length == 0 {
                    idat.get(start..)
                } else {
                    idat.get(start..end)
                };
                let slice = slice.ok_or(Error("Out of ItemDataBox"))?;
                if out.len() + slice.len() > MAX_HEIF_EXIF {
                    return Err(Error("Exif data too large"));
                }
                out.extend_from_slice(slice);
            }
        }
        2 => return Err(Error("Construction by item offset is not supported")),
        _ => return Err(Error("Invalid construction_method")),
    }
    Ok(out)
}

fn heif_iinf(mut iinf: Boxes<'_>, exif_item: &mut Option<u32>) -> Result<(), Error> {
    let version = iinf.full_box_version()?;
    let entries = if version == 0 {
        u32::from(iinf.u16()?)
    } else {
        iinf.u32()?
    };
    for _ in 0..entries {
        let (kind, mut body) = iinf.child()?;
        if &kind != b"infe" {
            continue;
        }
        let item_id = match body.full_box_version()? {
            2 => u32::from(body.u16()?),
            3 => body.u32()?,
            _ => return Err(Error("Unsupported ItemInfoEntry")),
        };
        body.take(2)?;
        if body.take(4)? == b"Exif" {
            *exif_item = Some(item_id);
        }
    }
    Ok(())
}

fn heif_iloc(mut iloc: Boxes<'_>, item: u32) -> Result<Option<Location>, Error> {
    let version = iloc.full_box_version()?;
    let sizes = usize::from(iloc.u16()?);
    let (offset_size, length_size, base_offset_size) = (sizes >> 12, sizes >> 8 & 0xf, sizes >> 4 & 0xf);
    let index_size = if matches!(version, 1 | 2) { sizes & 0xf } else { 0 };
    let item_count = match version {
        0 | 1 => u32::from(iloc.u16()?),
        2 => iloc.u32()?,
        _ => return Err(Error("Unsupported ItemLocationBox")),
    };
    let mut found = None;
    for _ in 0..item_count {
        let item_id = if version == 2 {
            iloc.u32()?
        } else {
            u32::from(iloc.u16()?)
        };
        let construction_method = if version == 0 { 0 } else { iloc.take(2)?[1] & 0xf };
        let data_reference = iloc.u16()?;
        if construction_method == 0 && data_reference != 0 {
            return Err(Error("External data reference is not supported"));
        }
        let base_offset = iloc.sized(base_offset_size)?;
        let extent_count = usize::from(iloc.u16()?);
        if item_id == item {
            let mut extents = Vec::with_capacity(extent_count);
            for _ in 0..extent_count {
                iloc.sized(index_size)?;
                let offset = iloc.sized(offset_size)?;
                let length = iloc.sized(length_size)?;
                extents.push((offset, length));
            }
            found = Some(Location {
                construction_method,
                extents,
                base_offset,
            });
        } else {
            iloc.take((index_size + offset_size + length_size) * extent_count)?;
        }
    }
    Ok(found)
}

#[cfg(test)]
mod find_ff_tests {
    use super::find_ff;

    #[test]
    fn finds_the_first_ff_like_a_byte_scan() {
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        for len in 0..80 {
            for _ in 0..200 {
                let data: Vec<u8> = (0..len)
                    .map(|_| {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        [0xff, 0xfe, 0x7f, 0x00, 0x80, 0x01, x as u8][(x >> 40) as usize % 7]
                    })
                    .collect();
                assert_eq!(find_ff(&data), data.iter().position(|&b| b == 0xff), "{data:x?}");
            }
        }
    }
}
