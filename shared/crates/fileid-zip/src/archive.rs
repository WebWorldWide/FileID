use std::borrow::Cow;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;

use crate::crc32::Crc32;
use crate::inflate::{Inflater, MIN_ROOM, Status, WINDOW};
use crate::{Error, Result, cp437};

const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const END_SIGNATURE: u32 = 0x0605_4b50;
const ZIP64_END_SIGNATURE: u32 = 0x0606_4b50;
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
const END_RECORD_LEN: usize = 22;
const ZIP64_LOCATOR_LEN: usize = 20;
const ZIP64_END_LEN: usize = 56;
const CENTRAL_HEADER_LEN: usize = 46;
const LOCAL_HEADER_LEN: usize = 30;
const MAX_COMMENT: usize = 65_535;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;
const FLAG_ENCRYPTED: u16 = 1;
const FLAG_STRONG_ENCRYPTION: u16 = 1 << 6;

const STREAM_INPUT: usize = 64 * 1024;
const STREAM_OUTPUT: usize = WINDOW + 256 * 1024;
const MAX_DEFLATE_RATIO: u64 = 1032;

#[derive(Clone, Debug)]
pub struct Limits {
    pub max_entries: usize,
    pub max_central_directory_bytes: u64,
    pub allow_zip64: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 10_000,
            max_central_directory_bytes: 32 * 1024 * 1024,
            allow_zip64: true,
        }
    }
}

#[derive(Clone, Debug)]
struct Entry {
    name_start: u32,
    name_end: u32,
    made_by: u16,
    flags: u16,
    method: u16,
    crc: u32,
    compressed: u64,
    size: u64,
    offset: u64,
    external_attributes: u32,
}

pub struct Archive<R> {
    reader: R,
    names: String,
    entries: Vec<Entry>,
    central_offset: u64,
    scratch: Vec<u8>,
}

#[derive(Clone, Copy)]
pub struct EntryInfo<'a> {
    name: &'a str,
    entry: &'a Entry,
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut word = [0u8; 8];
    word.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(word)
}

fn decode_name(raw: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(raw) {
        Ok(name) => Cow::Borrowed(name),
        Err(_) => Cow::Owned(cp437::decode(raw)),
    }
}

impl<R: Read + Seek> Archive<R> {
    pub fn new(mut reader: R, limits: &Limits) -> Result<Self> {
        let length = reader.seek(SeekFrom::End(0))?;
        let tail_len = length.min((END_RECORD_LEN + MAX_COMMENT) as u64) as usize;
        if tail_len < END_RECORD_LEN {
            return Err(Error::Invalid("file is too short to be a zip archive"));
        }
        reader.seek(SeekFrom::Start(length - tail_len as u64))?;
        let mut tail = vec![0u8; tail_len];
        reader.read_exact(&mut tail)?;

        let end = (0..=tail_len - END_RECORD_LEN)
            .rev()
            .find(|&at| {
                u32_at(&tail, at) == END_SIGNATURE
                    && at + END_RECORD_LEN + usize::from(u16_at(&tail, at + 20)) == tail_len
            })
            .ok_or(Error::Invalid("end of central directory record is missing"))?;
        let end_position = length - tail_len as u64 + end as u64;

        let disk = u16_at(&tail, end + 4);
        let central_disk = u16_at(&tail, end + 6);
        let disk_entries = u16_at(&tail, end + 8);
        let mut entry_count = u64::from(u16_at(&tail, end + 10));
        let mut central_size = u64::from(u32_at(&tail, end + 12));
        let mut central_offset = u64::from(u32_at(&tail, end + 16));
        if disk != 0 && disk != u16::MAX
            || central_disk != 0 && central_disk != u16::MAX
            || disk_entries != u16_at(&tail, end + 10)
        {
            return Err(Error::Unsupported("multi-disk archives are not accepted"));
        }

        let mut directory_end = end_position;
        let needs_zip64 = u64::from(u16_at(&tail, end + 10)) == u64::from(u16::MAX)
            || central_size == u64::from(u32::MAX)
            || central_offset == u64::from(u32::MAX);
        if needs_zip64 {
            if !limits.allow_zip64 {
                return Err(Error::Unsupported("ZIP64 archives are not accepted here"));
            }
            if end_position < (ZIP64_LOCATOR_LEN + ZIP64_END_LEN) as u64 {
                return Err(Error::Invalid("ZIP64 end of central directory is missing"));
            }
            let mut locator = [0u8; ZIP64_LOCATOR_LEN];
            reader.seek(SeekFrom::Start(end_position - ZIP64_LOCATOR_LEN as u64))?;
            reader.read_exact(&mut locator)?;
            if u32_at(&locator, 0) != ZIP64_LOCATOR_SIGNATURE || u32_at(&locator, 4) != 0 || u32_at(&locator, 16) > 1 {
                return Err(Error::Invalid("ZIP64 end of central directory locator is invalid"));
            }
            let record_at = u64_at(&locator, 8);
            if record_at
                .checked_add(ZIP64_END_LEN as u64)
                .is_none_or(|stop| stop > end_position - ZIP64_LOCATOR_LEN as u64)
            {
                return Err(Error::Invalid("ZIP64 end of central directory record is out of range"));
            }
            let mut record = [0u8; ZIP64_END_LEN];
            reader.seek(SeekFrom::Start(record_at))?;
            reader.read_exact(&mut record)?;
            if u32_at(&record, 0) != ZIP64_END_SIGNATURE || u32_at(&record, 16) != 0 || u32_at(&record, 20) != 0 {
                return Err(Error::Invalid("ZIP64 end of central directory record is invalid"));
            }
            if u64_at(&record, 24) != u64_at(&record, 32) {
                return Err(Error::Unsupported("multi-disk archives are not accepted"));
            }
            entry_count = u64_at(&record, 32);
            central_size = u64_at(&record, 40);
            central_offset = u64_at(&record, 48);
            directory_end = record_at;
        }

        if entry_count > limits.max_entries as u64 {
            return Err(Error::TooLarge("too many entries"));
        }
        if central_size > limits.max_central_directory_bytes {
            return Err(Error::TooLarge("central directory is too large"));
        }
        if central_offset.checked_add(central_size) != Some(directory_end) {
            return Err(Error::Invalid("central directory layout is inconsistent"));
        }
        if central_size < entry_count * CENTRAL_HEADER_LEN as u64 {
            return Err(Error::Invalid(
                "central directory is smaller than its entry count needs",
            ));
        }

        let mut directory = vec![0u8; central_size as usize];
        reader.seek(SeekFrom::Start(central_offset))?;
        reader.read_exact(&mut directory)?;
        let (names, entries) = parse_directory(&directory, entry_count as usize, central_offset)?;
        Ok(Self {
            reader,
            names,
            entries,
            central_offset,
            scratch: Vec::new(),
        })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<EntryInfo<'_>> {
        let entry = self.entries.get(index)?;
        Some(EntryInfo {
            name: &self.names[entry.name_start as usize..entry.name_end as usize],
            entry,
        })
    }

    pub fn entries(&self) -> impl ExactSizeIterator<Item = EntryInfo<'_>> {
        self.entries.iter().map(|entry| EntryInfo {
            name: &self.names[entry.name_start as usize..entry.name_end as usize],
            entry,
        })
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.entries().position(|entry| entry.name == name)
    }

    /// Reads one entry whole. Fails before decompressing if the declared size exceeds `max_bytes`.
    pub fn read_entry(&mut self, index: usize, max_bytes: u64) -> Result<Vec<u8>> {
        let entry = self.entry_for_open(index)?;
        if entry.size > max_bytes {
            return Err(Error::TooLarge("entry is larger than the caller allows"));
        }
        let size = entry.size as usize;
        let data_start = self.data_start(index)?;
        self.reader.seek(SeekFrom::Start(data_start))?;
        let mut crc = Crc32::new();
        let output = if entry.method == METHOD_STORED {
            let mut data = vec![0u8; size];
            self.reader.read_exact(&mut data)?;
            data
        } else {
            let mut compressed = vec![0u8; entry.compressed as usize];
            self.reader.read_exact(&mut compressed)?;
            let mut out = vec![0u8; size + MIN_ROOM];
            let mut produced = 0;
            let (_, status) = Inflater::new().run(&compressed, true, &mut out, &mut produced)?;
            if status != Status::Done {
                return Err(Error::TooLarge("entry decompresses to more than it declares"));
            }
            if produced != size {
                return Err(Error::Invalid(
                    "entry decompresses to a different size than it declares",
                ));
            }
            out.truncate(size);
            out
        };
        crc.update(&output);
        if crc.finish() != entry.crc {
            return Err(Error::Invalid("entry checksum does not match"));
        }
        Ok(output)
    }

    /// Opens one entry as a stream. The stream never yields more than the declared size and checks the checksum at the end.
    pub fn open(&mut self, index: usize) -> Result<EntryReader<'_, R>> {
        let entry = self.entry_for_open(index)?;
        let data_start = self.data_start(index)?;
        self.reader.seek(SeekFrom::Start(data_start))?;
        let deflate = if entry.method == METHOD_DEFLATE {
            let output_len = (entry.size as usize).saturating_add(MIN_ROOM).min(STREAM_OUTPUT);
            let input_len = (entry.compressed as usize).min(STREAM_INPUT);
            Some(Box::new(DeflateState {
                inflater: Inflater::new(),
                input: vec![0u8; input_len],
                input_start: 0,
                input_end: 0,
                window: vec![0u8; output_len],
                produced: 0,
                handed_out: 0,
                finished: false,
            }))
        } else {
            None
        };
        Ok(EntryReader {
            source: &mut self.reader,
            compressed_left: entry.compressed,
            size: entry.size,
            expected_crc: entry.crc,
            total_out: 0,
            crc: Crc32::new(),
            deflate,
            checked: false,
        })
    }

    fn entry_for_open(&self, index: usize) -> Result<Entry> {
        let entry = self.entries.get(index).ok_or(Error::Invalid("no such entry"))?.clone();
        if entry.flags & (FLAG_ENCRYPTED | FLAG_STRONG_ENCRYPTION) != 0 {
            return Err(Error::Encrypted);
        }
        match entry.method {
            METHOD_STORED => {
                if entry.compressed != entry.size {
                    return Err(Error::Invalid(
                        "stored entry has different compressed and uncompressed sizes",
                    ));
                }
            }
            METHOD_DEFLATE => {
                if entry.size > entry.compressed.saturating_mul(MAX_DEFLATE_RATIO).saturating_add(1024) {
                    return Err(Error::TooLarge("entry declares a larger size than deflate can produce"));
                }
            }
            _ => return Err(Error::Unsupported("compression method")),
        }
        Ok(entry)
    }

    fn data_start(&mut self, index: usize) -> Result<u64> {
        let entry = &self.entries[index];
        let name = &self.names[entry.name_start as usize..entry.name_end as usize];
        self.reader.seek(SeekFrom::Start(entry.offset))?;
        let mut header = [0u8; LOCAL_HEADER_LEN];
        self.reader.read_exact(&mut header)?;
        if u32_at(&header, 0) != LOCAL_SIGNATURE {
            return Err(Error::Invalid("local file header signature is wrong"));
        }
        let name_len = usize::from(u16_at(&header, 26));
        let extra_len = u64::from(u16_at(&header, 28));
        self.scratch.resize(name_len, 0);
        self.reader.read_exact(&mut self.scratch)?;
        if decode_name(&self.scratch) != name {
            return Err(Error::Invalid(
                "local file header name differs from the central directory",
            ));
        }
        let start = entry.offset + LOCAL_HEADER_LEN as u64 + name_len as u64 + extra_len;
        match start.checked_add(entry.compressed) {
            Some(stop) if stop <= self.central_offset => Ok(start),
            _ => Err(Error::Invalid("entry data runs past the central directory")),
        }
    }
}

fn parse_directory(directory: &[u8], count: usize, central_offset: u64) -> Result<(String, Vec<Entry>)> {
    let mut names = String::new();
    let mut entries = Vec::with_capacity(count);
    let mut at = 0usize;
    for _ in 0..count {
        let header = directory
            .get(at..at + CENTRAL_HEADER_LEN)
            .ok_or(Error::Invalid("central directory is truncated"))?;
        if u32_at(header, 0) != CENTRAL_SIGNATURE {
            return Err(Error::Invalid("central directory entry signature is wrong"));
        }
        let name_len = usize::from(u16_at(header, 28));
        let extra_len = usize::from(u16_at(header, 30));
        let comment_len = usize::from(u16_at(header, 32));
        let total = CENTRAL_HEADER_LEN + name_len + extra_len + comment_len;
        let record = directory
            .get(at..at + total)
            .ok_or(Error::Invalid("central directory entry is truncated"))?;
        let raw_name = &record[CENTRAL_HEADER_LEN..CENTRAL_HEADER_LEN + name_len];
        let extra = &record[CENTRAL_HEADER_LEN + name_len..CENTRAL_HEADER_LEN + name_len + extra_len];

        let mut size = u64::from(u32_at(header, 24));
        let mut compressed = u64::from(u32_at(header, 20));
        let mut offset = u64::from(u32_at(header, 42));
        let disk = u16_at(header, 34);
        let wants_size = size == u64::from(u32::MAX);
        let wants_compressed = compressed == u64::from(u32::MAX);
        let wants_offset = offset == u64::from(u32::MAX);
        if wants_size || wants_compressed || wants_offset || disk == u16::MAX {
            let mut fields = zip64_field(extra).ok_or(Error::Invalid("ZIP64 entry has no ZIP64 extra field"))?;
            let mut next = |wanted: bool, current: &mut u64| -> Result<()> {
                if wanted {
                    let (value, rest) = fields
                        .split_first_chunk::<8>()
                        .ok_or(Error::Invalid("ZIP64 extra field is short"))?;
                    *current = u64::from_le_bytes(*value);
                    fields = rest;
                }
                Ok(())
            };
            next(wants_size, &mut size)?;
            next(wants_compressed, &mut compressed)?;
            next(wants_offset, &mut offset)?;
        } else if disk != 0 {
            return Err(Error::Unsupported("entry on another disk"));
        }
        if offset >= central_offset {
            return Err(Error::Invalid("entry starts inside or after the central directory"));
        }

        let name_start = names.len();
        names.push_str(&decode_name(raw_name));
        if names.len() > u32::MAX as usize {
            return Err(Error::TooLarge("entry names are too long"));
        }
        entries.push(Entry {
            name_start: name_start as u32,
            name_end: names.len() as u32,
            made_by: u16_at(header, 4),
            flags: u16_at(header, 8),
            method: u16_at(header, 10),
            crc: u32_at(header, 16),
            compressed,
            size,
            offset,
            external_attributes: u32_at(header, 38),
        });
        at += total;
    }
    if at != directory.len() {
        return Err(Error::Invalid("central directory has bytes after its last entry"));
    }
    let mut seen: Vec<&str> = entries
        .iter()
        .map(|entry| &names[entry.name_start as usize..entry.name_end as usize])
        .collect();
    seen.sort_unstable();
    if seen.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(Error::Invalid("two entries have the same name"));
    }
    Ok((names, entries))
}

fn zip64_field(mut extra: &[u8]) -> Option<&[u8]> {
    while extra.len() >= 4 {
        let id = u16_at(extra, 0);
        let len = usize::from(u16_at(extra, 2));
        let body = extra.get(4..4 + len)?;
        if id == 1 {
            return Some(body);
        }
        extra = &extra[4 + len..];
    }
    None
}

impl EntryInfo<'_> {
    pub fn name(&self) -> &str {
        self.name
    }

    pub fn size(&self) -> u64 {
        self.entry.size
    }

    pub fn compressed_size(&self) -> u64 {
        self.entry.compressed
    }

    pub fn crc32(&self) -> u32 {
        self.entry.crc
    }

    pub fn is_dir(&self) -> bool {
        matches!(self.name.as_bytes().last(), Some(b'/' | b'\\'))
    }

    pub fn is_encrypted(&self) -> bool {
        self.entry.flags & (FLAG_ENCRYPTED | FLAG_STRONG_ENCRYPTION) != 0
    }

    pub fn unix_mode(&self) -> Option<u32> {
        let attributes = self.entry.external_attributes;
        if attributes == 0 {
            return None;
        }
        let high = attributes >> 16;
        match self.entry.made_by >> 8 {
            3 => Some(high & !0o7000),
            0 => {
                let dos = attributes & 0xFF;
                let mut mode = if dos & 0x10 != 0 {
                    0o040_000 | 0o775
                } else {
                    0o100_000 | 0o664
                };
                if dos & 0x01 != 0 {
                    mode &= !0o222;
                }
                Some(mode)
            }
            _ if high != 0 => Some(high & !0o7000),
            _ => None,
        }
    }

    /// The name as a relative path that stays inside the extraction root, or `None` if it would escape it. Both
    /// separators are accepted, a leading drive letter or root is dropped, and network and device prefixes are refused.
    pub fn enclosed_name(&self) -> Option<PathBuf> {
        if self.name.contains('\0') {
            return None;
        }
        let mut rest = self.name;
        if rest.starts_with(['/', '\\']) && rest[1..].starts_with(['/', '\\']) {
            return None;
        }
        if is_drive_prefix(rest) {
            rest = &rest[2..];
        }
        let mut depth = 0usize;
        let mut path = PathBuf::new();
        for part in rest.split(['/', '\\']) {
            match part {
                "" | "." => {}
                ".." => {
                    depth = depth.checked_sub(1)?;
                    path.pop();
                }
                // On Windows a colon names a drive (PathBuf::push would then replace the whole path, e.g. `a/C:/x`
                // becomes `C:x`) or an NTFS alternate data stream, never part of a file name.
                normal if cfg!(windows) && normal.contains(':') => return None,
                normal => {
                    depth += 1;
                    path.push(normal);
                }
            }
        }
        Some(path)
    }
}

fn is_drive_prefix(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

struct DeflateState {
    inflater: Inflater,
    input: Vec<u8>,
    input_start: usize,
    input_end: usize,
    window: Vec<u8>,
    produced: usize,
    handed_out: usize,
    finished: bool,
}

pub struct EntryReader<'a, R: Read + Seek> {
    source: &'a mut R,
    compressed_left: u64,
    size: u64,
    expected_crc: u32,
    total_out: u64,
    crc: Crc32,
    deflate: Option<Box<DeflateState>>,
    checked: bool,
}

impl<R: Read + Seek> EntryReader<'_, R> {
    fn finish(&mut self) -> io::Result<()> {
        if self.checked {
            return Ok(());
        }
        self.checked = true;
        if self.total_out != self.size {
            return Err(Error::Invalid("entry is shorter than it declares").into());
        }
        if self.crc.finish() != self.expected_crc {
            return Err(Error::Invalid("entry checksum does not match").into());
        }
        Ok(())
    }

    fn read_stored(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.size - self.total_out;
        let want = buf.len().min(left.min(usize::MAX as u64) as usize);
        if want == 0 {
            self.finish()?;
            return Ok(0);
        }
        let count = self.source.read(&mut buf[..want])?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.crc.update(&buf[..count]);
        self.total_out += count as u64;
        Ok(count)
    }

    fn read_deflate(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let Some(state) = self.deflate.as_mut() else {
            return Ok(0);
        };
        loop {
            if state.handed_out < state.produced {
                let count = buf.len().min(state.produced - state.handed_out);
                buf[..count].copy_from_slice(&state.window[state.handed_out..state.handed_out + count]);
                state.handed_out += count;
                return Ok(count);
            }
            if state.finished {
                self.finish()?;
                return Ok(0);
            }
            if state.produced + MIN_ROOM > state.window.len() {
                let keep = state.produced.min(WINDOW);
                state.window.copy_within(state.produced - keep..state.produced, 0);
                state.produced = keep;
                state.handed_out = keep;
            }
            if state.input_end - state.input_start < 2048 && self.compressed_left > 0 {
                state.input.copy_within(state.input_start..state.input_end, 0);
                state.input_end -= state.input_start;
                state.input_start = 0;
                while state.input_end < state.input.len() && self.compressed_left > 0 {
                    let want =
                        (state.input.len() - state.input_end).min(self.compressed_left.min(usize::MAX as u64) as usize);
                    let count = self
                        .source
                        .read(&mut state.input[state.input_end..state.input_end + want])?;
                    if count == 0 {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    state.input_end += count;
                    self.compressed_left -= count as u64;
                }
            }
            let before = state.produced;
            let last_input = self.compressed_left == 0;
            let (used, status) = state.inflater.run(
                &state.input[state.input_start..state.input_end],
                last_input,
                &mut state.window,
                &mut state.produced,
            )?;
            state.input_start += used;
            let fresh = &state.window[before..state.produced];
            self.total_out += fresh.len() as u64;
            if self.total_out > self.size {
                return Err(Error::TooLarge("entry decompresses to more than it declares").into());
            }
            self.crc.update(fresh);
            match status {
                Status::Done => state.finished = true,
                Status::NeedOutput => {}
                Status::NeedInput => {
                    if used == 0 && fresh.is_empty() && self.compressed_left == 0 {
                        return Err(Error::Invalid("deflate stream ends early").into());
                    }
                }
            }
        }
    }
}

impl<R: Read + Seek> Read for EntryReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.deflate.is_some() {
            self.read_deflate(buf)
        } else {
            self.read_stored(buf)
        }
    }
}
