use std::collections::HashSet;

use super::value::{Rational, SRational, Value};
use super::{Context, Error, Tag};

const MAX_TOP_LEVEL_IFDS: u16 = 8;
const MAX_ENTRIES_EXAMINED: usize = 1 << 18;
const ENTRY_LEN: usize = 12;
/// A run of separators would otherwise cost an empty string (24 bytes) per input byte.
const MAX_ASCII_STRINGS: usize = 1024;

const EXIF_POINTER: Tag = Tag::new(Context::Tiff, 0x8769);
const GPS_POINTER: Tag = Tag::new(Context::Tiff, 0x8825);
const INTEROP_POINTER: Tag = Tag::new(Context::Exif, 0xa005);

#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    pub ifd: u16,
    pub tag: Tag,
    kind: u16,
    count: u32,
    location: usize,
}

pub(super) struct Parsed {
    pub little_endian: bool,
    pub entries: Vec<Entry>,
}

pub(super) fn is_tiff(head: &[u8]) -> bool {
    head.starts_with(b"MM\0*") || head.starts_with(b"II*\0")
}

fn unit_len(kind: u16) -> usize {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

/// Parses the IFD chain of a TIFF structure. In `lenient` mode a malformed IFD ends the parse, or is skipped when
/// nested, and what was read so far is returned; a bad header is an error either way.
pub(super) fn parse(data: &[u8], lenient: bool) -> Result<Parsed, Error> {
    if data.len() < 8 {
        return Err(Error("Truncated TIFF header"));
    }
    let little_endian = match &data[..2] {
        b"MM" => false,
        b"II" => true,
        _ => return Err(Error("Invalid TIFF byte order")),
    };
    let mut parser = Parser {
        data,
        little_endian,
        lenient,
        exhausted: false,
        examined: 0,
        seen: HashSet::new(),
        entries: Vec::new(),
    };
    if parser.u16(2)? != 42 {
        return Err(Error("Invalid forty two"));
    }
    let first = parser.u32(4)? as usize;
    match parser.chain(first) {
        Ok(()) => {}
        Err(_) if lenient => {}
        Err(error) => return Err(error),
    }
    Ok(Parsed {
        little_endian,
        entries: parser.entries,
    })
}

struct Parser<'d> {
    data: &'d [u8],
    little_endian: bool,
    lenient: bool,
    exhausted: bool,
    examined: usize,
    seen: HashSet<u32>,
    entries: Vec<Entry>,
}

impl Parser<'_> {
    fn u16(&self, at: usize) -> Result<u16, Error> {
        let bytes: [u8; 2] = self.slice(at, 2)?.try_into().map_err(|_| Error("Truncated value"))?;
        Ok(if self.little_endian {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    }

    fn u32(&self, at: usize) -> Result<u32, Error> {
        let bytes: [u8; 4] = self.slice(at, 4)?.try_into().map_err(|_| Error("Truncated value"))?;
        Ok(if self.little_endian {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    }

    fn slice(&self, at: usize, len: usize) -> Result<&[u8], Error> {
        at.checked_add(len)
            .and_then(|end| self.data.get(at..end))
            .ok_or(Error("Truncated value"))
    }

    fn tolerate(&self, error: Error) -> Result<(), Error> {
        if self.lenient && !self.exhausted {
            Ok(())
        } else {
            Err(error)
        }
    }

    fn chain(&mut self, mut offset: usize) -> Result<(), Error> {
        let mut ifd: u16 = 0;
        while offset != 0 {
            if ifd >= MAX_TOP_LEVEL_IFDS {
                return Err(Error("Limit the IFD count to 8"));
            }
            offset = self.ifd(offset, Context::Tiff, ifd)?;
            ifd += 1;
        }
        Ok(())
    }

    fn ifd(&mut self, mut offset: usize, context: Context, ifd: u16) -> Result<usize, Error> {
        if self.data.len() < offset || self.data.len() - offset < 2 {
            return Err(Error("Truncated IFD count"));
        }
        let count = usize::from(self.u16(offset)?);
        if !self.seen.insert(offset as u32) {
            return Err(Error("Already visited IFD detected"));
        }
        offset += 2;
        for _ in 0..count {
            if self.data.len() - offset < ENTRY_LEN {
                return Err(Error("Truncated IFD"));
            }
            self.examined += 1;
            if self.examined > MAX_ENTRIES_EXAMINED {
                self.exhausted = true;
                return Err(Error("Too many IFD entries"));
            }
            let entry = self.entry(offset);
            offset += ENTRY_LEN;
            let (number, kind, count, location) = match entry {
                Ok(parsed) => parsed,
                Err(error) => {
                    self.tolerate(error)?;
                    continue;
                }
            };
            let tag = Tag::new(context, number);
            let child = match tag {
                EXIF_POINTER => Context::Exif,
                GPS_POINTER => Context::Gps,
                INTEROP_POINTER => Context::Interop,
                _ => {
                    self.entries.push(Entry {
                        ifd,
                        tag,
                        kind,
                        count,
                        location,
                    });
                    continue;
                }
            };
            let pointer = Entry {
                ifd,
                tag,
                kind,
                count,
                location,
            };
            if let Err(error) = self.child(&pointer, child, ifd) {
                self.tolerate(error)?;
            }
        }
        if self.data.len() - offset < 4 {
            return Err(Error("Truncated next IFD offset"));
        }
        Ok(self.u32(offset)? as usize)
    }

    fn entry(&self, offset: usize) -> Result<(u16, u16, u32, usize), Error> {
        let number = self.u16(offset)?;
        let kind = self.u16(offset + 2)?;
        let count = self.u32(offset + 4)?;
        let inline = offset + 8;
        let len = unit_len(kind)
            .checked_mul(count as usize)
            .ok_or(Error("Invalid entry count"))?;
        if len <= 4 {
            return Ok((number, kind, count, inline));
        }
        let location = self.u32(inline)? as usize;
        if self.data.len() < location || self.data.len() - location < len {
            return Err(Error("Truncated field value"));
        }
        Ok((number, kind, count, location))
    }

    fn child(&mut self, pointer: &Entry, context: Context, ifd: u16) -> Result<(), Error> {
        let target = read_value(self.data, self.little_endian, pointer)
            .get_uint(0)
            .ok_or(Error("Invalid pointer"))? as usize;
        match self.ifd(target, context, ifd)? {
            0 => Ok(()),
            _ => Err(Error("Unexpected next IFD")),
        }
    }
}

/// Decodes an entry's value from the TIFF data it was located in.
pub(super) fn read_value(data: &[u8], little_endian: bool, entry: &Entry) -> Value {
    let unit = unit_len(entry.kind);
    let unknown = || Value::Unknown {
        type_code: entry.kind,
        count: entry.count,
        offset: entry.location as u32,
    };
    if unit == 0 {
        return unknown();
    }
    let Some(bytes) = (entry.count as usize).checked_mul(unit).and_then(|len| {
        entry
            .location
            .checked_add(len)
            .and_then(|end| data.get(entry.location..end))
    }) else {
        return unknown();
    };
    let le = little_endian;
    let shorts = || {
        bytes.as_chunks::<2>().0.iter().map(move |&c| {
            if le {
                u16::from_le_bytes(c)
            } else {
                u16::from_be_bytes(c)
            }
        })
    };
    let longs = || {
        bytes.as_chunks::<4>().0.iter().map(move |&c| {
            if le {
                u32::from_le_bytes(c)
            } else {
                u32::from_be_bytes(c)
            }
        })
    };
    let quads = || {
        bytes.as_chunks::<8>().0.iter().map(move |&c| {
            if le {
                u64::from_le_bytes(c)
            } else {
                u64::from_be_bytes(c)
            }
        })
    };
    let pairs = || {
        bytes.as_chunks::<8>().0.iter().map(move |c| {
            let half = |part: [u8; 4]| {
                if le {
                    u32::from_le_bytes(part)
                } else {
                    u32::from_be_bytes(part)
                }
            };
            (half([c[0], c[1], c[2], c[3]]), half([c[4], c[5], c[6], c[7]]))
        })
    };
    match entry.kind {
        1 => Value::Byte(bytes.to_vec()),
        2 => {
            let mut pieces = bytes.split(|&b| b == 0);
            let mut parts: Vec<Vec<u8>> = pieces.by_ref().take(MAX_ASCII_STRINGS).map(<[u8]>::to_vec).collect();
            if pieces.next().is_none() && parts.last().is_some_and(Vec::is_empty) {
                parts.pop();
            }
            Value::Ascii(parts)
        }
        3 => Value::Short(shorts().collect()),
        4 => Value::Long(longs().collect()),
        5 => Value::Rational(pairs().map(|(num, denom)| Rational { num, denom }).collect()),
        6 => Value::SByte(bytes.iter().map(|&b| b as i8).collect()),
        7 => Value::Undefined(bytes.to_vec()),
        8 => Value::SShort(shorts().map(|v| v as i16).collect()),
        9 => Value::SLong(longs().map(|v| v as i32).collect()),
        10 => Value::SRational(
            pairs()
                .map(|(num, denom)| SRational {
                    num: num as i32,
                    denom: denom as i32,
                })
                .collect(),
        ),
        11 => Value::Float(longs().map(f32::from_bits).collect()),
        12 => Value::Double(quads().map(f64::from_bits).collect()),
        _ => unknown(),
    }
}
