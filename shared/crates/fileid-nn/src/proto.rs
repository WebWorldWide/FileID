//! Protocol-buffer wire reader. Every length is checked against the bytes that remain before it is
//! used, so a malformed or truncated file is an error and never a large allocation.

use crate::error::{Result, bail, ensure};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

impl<'a> Field<'a> {
    pub fn varint(self) -> Result<u64> {
        match self {
            Field::Varint(v) => Ok(v),
            _ => bail!("protobuf: expected a varint"),
        }
    }

    pub fn int(self) -> Result<i64> {
        Ok(self.varint()? as i64)
    }

    pub fn bytes(self) -> Result<&'a [u8]> {
        match self {
            Field::Bytes(b) => Ok(b),
            _ => bail!("protobuf: expected a length-delimited field"),
        }
    }

    pub fn string(self) -> Result<String> {
        match std::str::from_utf8(self.bytes()?) {
            Ok(s) => Ok(s.to_owned()),
            Err(_) => bail!("protobuf: string is not UTF-8"),
        }
    }

    pub fn float(self) -> Result<f32> {
        match self {
            Field::Fixed32(v) => Ok(f32::from_bits(v)),
            _ => bail!("protobuf: expected a 32-bit float"),
        }
    }
}

pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn read_varint(&mut self) -> Result<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let Some(&byte) = self.buf.get(self.pos) else {
                bail!("protobuf: truncated varint")
            };
            self.pos += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        bail!("protobuf: varint longer than 10 bytes")
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        ensure!(
            len <= self.buf.len() - self.pos,
            "protobuf: field of {len} bytes runs past the end"
        );
        let slice = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    /// The next `(field number, value)`, or `None` at the end of the message.
    pub fn next_field(&mut self) -> Result<Option<(u32, Field<'a>)>> {
        if self.pos == self.buf.len() {
            return Ok(None);
        }
        let key = self.read_varint()?;
        let number = key >> 3;
        ensure!(
            number > 0 && number <= u64::from(u32::MAX >> 3),
            "protobuf: bad field number {number}"
        );
        let field = match key & 7 {
            0 => Field::Varint(self.read_varint()?),
            1 => Field::Fixed64(u64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            2 => {
                let len = self.read_varint()?;
                let len = usize::try_from(len).map_err(|_| crate::error::Error::new("protobuf: length overflow"))?;
                Field::Bytes(self.take(len)?)
            }
            5 => Field::Fixed32(u32::from_le_bytes(self.take(4)?.try_into().unwrap())),
            wire => bail!("protobuf: unsupported wire type {wire}"),
        };
        Ok(Some((number as u32, field)))
    }
}

/// A field whose payload is still in the file: length-delimited fields come back as their location.
#[derive(Debug, Clone, Copy)]
pub enum Located {
    Value(Field<'static>),
    Bytes { offset: u64, len: u64 },
}

/// Reads a protobuf message straight from a file, so a large model is never held twice. Headers go
/// through a small window; payloads are read only when asked for, and every length is checked
/// against the enclosing message before anything is allocated.
pub struct FileSource {
    file: std::fs::File,
    len: u64,
    window: Vec<u8>,
    window_start: u64,
}

const WINDOW: usize = 64 << 10;

impl FileSource {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            file,
            len,
            window: Vec::new(),
            window_start: 0,
        })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    fn byte(&mut self, pos: u64) -> Result<u8> {
        if pos < self.window_start || pos >= self.window_start + self.window.len() as u64 {
            ensure!(pos < self.len, "protobuf: truncated file");
            let size = (self.len - pos).min(WINDOW as u64) as usize;
            self.window.resize(size, 0);
            self.read_exact_at(pos, 0, size)?;
            self.window_start = pos;
        }
        Ok(self.window[(pos - self.window_start) as usize])
    }

    fn read_exact_at(&mut self, pos: u64, start: usize, size: usize) -> Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        self.file.seek(SeekFrom::Start(pos))?;
        self.file.read_exact(&mut self.window[start..start + size])?;
        Ok(())
    }

    /// Fills `out` from `offset`; the range must lie inside the file.
    pub fn read_into(&mut self, offset: u64, out: &mut [u8]) -> Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        ensure!(
            offset.checked_add(out.len() as u64).is_some_and(|end| end <= self.len),
            "protobuf: read past the end of the file"
        );
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(out)?;
        Ok(())
    }

    pub fn read(&mut self, offset: u64, len: u64) -> Result<Vec<u8>> {
        ensure!(
            offset.checked_add(len).is_some_and(|end| end <= self.len),
            "protobuf: read past the end of the file"
        );
        let mut out = vec![0u8; len as usize];
        self.read_into(offset, &mut out)?;
        Ok(out)
    }

    fn varint(&mut self, pos: &mut u64, end: u64) -> Result<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            ensure!(*pos < end, "protobuf: truncated varint");
            let byte = self.byte(*pos)?;
            *pos += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        bail!("protobuf: varint longer than 10 bytes")
    }

    fn fixed(&mut self, pos: &mut u64, end: u64, width: usize) -> Result<u64> {
        ensure!(end - *pos >= width as u64, "protobuf: truncated fixed-width field");
        let mut value = 0u64;
        for i in 0..width {
            value |= u64::from(self.byte(*pos + i as u64)?) << (8 * i);
        }
        *pos += width as u64;
        Ok(value)
    }

    /// The next field of the message that ends at `end`, advancing `pos` past it.
    pub fn next_field(&mut self, pos: &mut u64, end: u64) -> Result<Option<(u32, Located)>> {
        if *pos >= end {
            return Ok(None);
        }
        let key = self.varint(pos, end)?;
        let number = key >> 3;
        ensure!(
            number > 0 && number <= u64::from(u32::MAX >> 3),
            "protobuf: bad field number {number}"
        );
        let field = match key & 7 {
            0 => Located::Value(Field::Varint(self.varint(pos, end)?)),
            1 => Located::Value(Field::Fixed64(self.fixed(pos, end, 8)?)),
            2 => {
                let len = self.varint(pos, end)?;
                ensure!(len <= end - *pos, "protobuf: field of {len} bytes runs past the end");
                let offset = *pos;
                *pos += len;
                Located::Bytes { offset, len }
            }
            5 => Located::Value(Field::Fixed32(self.fixed(pos, end, 4)? as u32)),
            wire => bail!("protobuf: unsupported wire type {wire}"),
        };
        Ok(Some((number as u32, field)))
    }
}

/// Appends a repeated varint field that may be packed or not.
pub fn push_ints(field: Field<'_>, out: &mut Vec<i64>) -> Result<()> {
    match field {
        Field::Varint(v) => out.push(v as i64),
        Field::Bytes(bytes) => {
            let mut reader = Reader::new(bytes);
            while reader.pos < bytes.len() {
                out.push(reader.read_varint()? as i64);
            }
        }
        _ => bail!("protobuf: expected repeated integers"),
    }
    Ok(())
}

/// Appends a repeated float field that may be packed or not.
pub fn push_floats(field: Field<'_>, out: &mut Vec<f32>) -> Result<()> {
    match field {
        Field::Fixed32(v) => out.push(f32::from_bits(v)),
        Field::Bytes(bytes) => {
            ensure!(
                bytes.len() % 4 == 0,
                "protobuf: packed floats are not a multiple of 4 bytes"
            );
            out.extend(bytes.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)));
        }
        _ => bail!("protobuf: expected repeated floats"),
    }
    Ok(())
}

/// Appends a repeated double field that may be packed or not.
pub fn push_doubles(field: Field<'_>, out: &mut Vec<f64>) -> Result<()> {
    match field {
        Field::Fixed64(v) => out.push(f64::from_bits(v)),
        Field::Bytes(bytes) => {
            ensure!(
                bytes.len() % 8 == 0,
                "protobuf: packed doubles are not a multiple of 8 bytes"
            );
            out.extend(bytes.as_chunks::<8>().0.iter().map(|c| f64::from_le_bytes(*c)));
        }
        _ => bail!("protobuf: expected repeated doubles"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints_and_lengths_are_bounded() {
        assert!(Reader::new(&[0x80; 11]).read_varint().is_err());
        assert!(Reader::new(&[0x80]).read_varint().is_err());
        assert_eq!(Reader::new(&[0xac, 0x02]).read_varint().unwrap(), 300);
        let mut huge = Reader::new(&[0x0a, 0xff, 0xff, 0xff, 0xff, 0x0f]);
        assert!(huge.next_field().is_err());
        let mut fixed = Reader::new(&[0x0d, 1, 2]);
        assert!(fixed.next_field().is_err());
        assert!(
            Reader::new(&[0x0b]).next_field().is_err(),
            "group wire types are refused"
        );
        assert!(
            Reader::new(&[0x00]).next_field().is_err(),
            "field number zero is refused"
        );
    }

    #[test]
    fn packed_and_unpacked_repeats_decode() {
        let mut ints = Vec::new();
        push_ints(Field::Varint(5), &mut ints).unwrap();
        push_ints(Field::Bytes(&[1, 0xac, 0x02]), &mut ints).unwrap();
        assert_eq!(ints, [5, 1, 300]);
        let mut floats = Vec::new();
        push_floats(Field::Bytes(&1.5f32.to_le_bytes()), &mut floats).unwrap();
        assert_eq!(floats, [1.5]);
        assert!(push_floats(Field::Bytes(&[0; 3]), &mut floats).is_err());
    }
}
