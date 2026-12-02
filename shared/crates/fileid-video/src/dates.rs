//! Recording dates that video containers carry in their headers: Windows Media (ASF), AVI and Matroska/WebM.
//! Only the first few hundred header elements are read, so a hostile file cannot make the walk long.

use std::io::{Read, Seek, SeekFrom};

use crate::walk::ebml_element_at;

const ASF_HEADER_GUID: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];
const ASF_FILE_PROPERTIES_GUID: [u8; 16] = [
    0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
];
const SECONDS_1601_TO_1970: u64 = 11_644_473_600;
const SECONDS_1970_TO_2001: i64 = 978_307_200;
const MAX_ELEMENTS: usize = 256;
const MAX_TEXT_BYTES: u32 = 64;
const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// A date the container states with no time zone, as the clock on the wall read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallClock {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContainerDate {
    /// Unix seconds, for containers that store an absolute time.
    Unix(f64),
    /// AVI states the clock time only; the caller decides which zone it was read in.
    WallClock(WallClock),
}

/// The date stored in an ASF, AVI or Matroska/WebM header, trying them in that order.
pub fn container_date<R: Read + Seek>(reader: &mut R, length: u64) -> Option<ContainerDate> {
    asf_creation(reader, length)
        .map(ContainerDate::Unix)
        .or_else(|| avi_creation(reader, length).map(ContainerDate::WallClock))
        .or_else(|| matroska_creation(reader, length).map(ContainerDate::Unix))
}

/// The File Properties object of a Windows Media header stores the creation date as 100 ns ticks since 1601.
pub fn asf_creation<R: Read + Seek>(reader: &mut R, length: u64) -> Option<f64> {
    reader.seek(SeekFrom::Start(0)).ok()?;
    let mut head = [0u8; 30];
    reader.read_exact(&mut head).ok()?;
    if head[..16] != ASF_HEADER_GUID {
        return None;
    }
    let count = u32::from_le_bytes(head[24..28].try_into().ok()?).min(MAX_ELEMENTS as u32);
    let mut at = 30u64;
    for _ in 0..count {
        if at.checked_add(24)? > length {
            return None;
        }
        reader.seek(SeekFrom::Start(at)).ok()?;
        let mut object = [0u8; 24];
        reader.read_exact(&mut object).ok()?;
        let size = u64::from_le_bytes(object[16..].try_into().ok()?);
        if object[..16] == ASF_FILE_PROPERTIES_GUID {
            let mut properties = [0u8; 32];
            reader.read_exact(&mut properties).ok()?;
            let ticks = u64::from_le_bytes(properties[24..].try_into().ok()?);
            return (ticks / 10_000_000)
                .checked_sub(SECONDS_1601_TO_1970)
                .map(|unix| unix as f64);
        }
        if size < 24 {
            return None;
        }
        at = at.checked_add(size)?;
    }
    None
}

/// The `IDIT` chunk of an AVI (a C `ctime` string such as `Mon Mar 10 15:04:05 2008`) or the `ICRD` entry of its
/// `LIST INFO` (`2008-03-10`, optionally with a time).
pub fn avi_creation<R: Read + Seek>(reader: &mut R, length: u64) -> Option<WallClock> {
    reader.seek(SeekFrom::Start(0)).ok()?;
    let mut head = [0u8; 12];
    reader.read_exact(&mut head).ok()?;
    if &head[..4] != b"RIFF" || &head[8..] != b"AVI " {
        return None;
    }
    let end = (u64::from(u32::from_le_bytes(head[4..8].try_into().ok()?)) + 8).min(length);
    riff_dates(reader, 12, end, 0)
}

fn riff_dates<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
    depth: u8,
) -> Option<WallClock> {
    let mut at = start;
    for _ in 0..MAX_ELEMENTS {
        if at.checked_add(8)? > end {
            return None;
        }
        reader.seek(SeekFrom::Start(at)).ok()?;
        let mut header = [0u8; 8];
        reader.read_exact(&mut header).ok()?;
        let size = u32::from_le_bytes(header[4..].try_into().ok()?);
        let payload = at + 8;
        let next = payload.checked_add(u64::from(size) + u64::from(size & 1))?;
        match &header[..4] {
            b"LIST" if depth < 2 && size >= 4 => {
                let mut kind = [0u8; 4];
                reader.read_exact(&mut kind).ok()?;
                if matches!(&kind, b"hdrl" | b"INFO")
                    && let Some(found) = riff_dates(reader, payload + 4, next.min(end), depth + 1)
                {
                    return Some(found);
                }
            }
            b"IDIT" => {
                if let Some(found) = chunk_text(reader, payload, size).and_then(|t| ctime_date(&t))
                {
                    return Some(found);
                }
            }
            b"ICRD" => {
                if let Some(found) = chunk_text(reader, payload, size).and_then(|t| info_date(&t)) {
                    return Some(found);
                }
            }
            _ => {}
        }
        at = next;
    }
    None
}

fn chunk_text<R: Read + Seek>(reader: &mut R, at: u64, size: u32) -> Option<String> {
    if size == 0 || size > MAX_TEXT_BYTES {
        return None;
    }
    reader.seek(SeekFrom::Start(at)).ok()?;
    let mut bytes = vec![0u8; size as usize];
    reader.read_exact(&mut bytes).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    Some(
        text.trim_matches(|c: char| c == '\0' || c.is_whitespace())
            .to_string(),
    )
}

fn ctime_date(text: &str) -> Option<WallClock> {
    let [weekday, month, day, time, year] = text.split_whitespace().collect::<Vec<_>>()[..] else {
        return None;
    };
    let weekday = name_index(&WEEKDAYS, weekday)?;
    let month = name_index(&MONTHS, month)? as u32 + 1;
    let (hour, minute, second) = clock(time)?;
    let date = WallClock {
        year: year.parse().ok().filter(|_| year.len() == 4)?,
        month,
        day: day.parse().ok()?,
        hour,
        minute,
        second,
    };
    (valid_date(&date) && weekday_of(&date) == weekday).then_some(date)
}

fn info_date(text: &str) -> Option<WallClock> {
    let (day, time) = match text.split_once([' ', 'T']) {
        Some((day, time)) => (day, Some(clock(time)?)),
        None => (text, None),
    };
    let mut parts = day.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 {
        return None;
    }
    let (hour, minute, second) = time.unwrap_or((0, 0, 0));
    let date = WallClock {
        year: year.parse().ok()?,
        month: month.parse().ok()?,
        day: day.parse().ok()?,
        hour,
        minute,
        second,
    };
    valid_date(&date).then_some(date)
}

fn name_index(names: &[&str], word: &str) -> Option<usize> {
    let word = word.to_ascii_lowercase();
    names
        .iter()
        .position(|name| word == *name || (word.len() > 3 && word.starts_with(name)))
}

fn clock(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.split(':');
    let (hour, minute, second) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let field = |s: &str, max: u32| s.parse::<u32>().ok().filter(|v| *v <= max);
    Some((field(hour, 23)?, field(minute, 59)?, field(second, 59)?))
}

fn valid_date(date: &WallClock) -> bool {
    let leap = date.year % 4 == 0 && (date.year % 100 != 0 || date.year % 400 == 0);
    let days = match date.month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(leap),
        _ => return false,
    };
    (1..=days).contains(&date.day)
}

/// Monday is 0. 1970-01-01 was a Thursday.
fn weekday_of(date: &WallClock) -> usize {
    let (year, month) = if date.month <= 2 {
        (i64::from(date.year) - 1, i64::from(date.month) + 12)
    } else {
        (i64::from(date.year), i64::from(date.month))
    };
    let days = 365 * year + year / 4 - year / 100
        + year / 400
        + (153 * (month - 3) + 2) / 5
        + i64::from(date.day)
        - 719_469;
    (days + 3).rem_euclid(7) as usize
}

/// The `DateUTC` of a Matroska or WebM segment (`Segment/Info`), which counts nanoseconds from 2001-01-01.
pub fn matroska_creation<R: Read + Seek>(reader: &mut R, length: u64) -> Option<f64> {
    const EBML: u32 = 0x1A45_DFA3;
    const SEGMENT: u32 = 0x1853_8067;
    const INFO: u32 = 0x1549_A966;
    const DATE_UTC: u32 = 0x4461;
    let (id, _, end) = ebml_element_at(reader, 0, length)?;
    if id != EBML {
        return None;
    }
    let mut at = end;
    for _ in 0..MAX_ELEMENTS {
        let (id, payload, end) = ebml_element_at(reader, at, length)?;
        if id == SEGMENT {
            return child_value(reader, payload, end, INFO, DATE_UTC);
        }
        at = end;
    }
    None
}

fn child_value<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
    container: u32,
    wanted: u32,
) -> Option<f64> {
    let mut at = start;
    for _ in 0..MAX_ELEMENTS {
        let (id, payload, next) = ebml_element_at(reader, at, end)?;
        if id == container {
            return date_in(reader, payload, next, wanted);
        }
        at = next;
    }
    None
}

fn date_in<R: Read + Seek>(reader: &mut R, start: u64, end: u64, wanted: u32) -> Option<f64> {
    let mut at = start;
    for _ in 0..MAX_ELEMENTS {
        let (id, payload, next) = ebml_element_at(reader, at, end)?;
        if id == wanted {
            if next - payload != 8 {
                return None;
            }
            reader.seek(SeekFrom::Start(payload)).ok()?;
            let mut value = [0u8; 8];
            reader.read_exact(&mut value).ok()?;
            let nanoseconds = i64::from_be_bytes(value);
            return Some((SECONDS_1970_TO_2001 + nanoseconds.div_euclid(1_000_000_000)) as f64);
        }
        at = next;
    }
    None
}
