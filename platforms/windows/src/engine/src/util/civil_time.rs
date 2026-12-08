//! Proleptic Gregorian civil time over Unix seconds: the calendar maths (Howard Hinnant's days-from-civil algorithms),
//! the date text the engine writes and reads, and the machine's UTC offset at an instant, asked of the OS
//! (`localtime_r` on Unix, the dynamic time-zone API on Windows). Ranges, parsing and formatting follow chrono 0.4.45,
//! which this replaced, so stored dates and accepted inputs did not change. Two local-time results differ on purpose:
//! chrono on Unix listed a repeated wall time's instants latest-first, so its `latest()` gave the earlier one there
//! (but not on Windows), and it misread the first wall second after a transition; [`unix_from_wall`] does neither.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

const SECONDS_PER_DAY: i64 = 86_400;
const NANOS_PER_SECOND: u32 = 1_000_000_000;
const MIN_YEAR: i32 = -262_143;
const MAX_YEAR: i32 = 262_142;
const FIRST_DAY: i64 = days_from_civil(MIN_YEAR as i64, 1, 1);
const LAST_DAY: i64 = days_from_civil(MAX_YEAR as i64, 12, 31);
const MONTH_NAMES: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Days since 1970-01-01 of a proleptic Gregorian date.
pub const fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month = month as i64;
    let day_of_year = (153 * if month > 2 { month - 3 } else { month + 9 } + 2) / 5 + day as i64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Proleptic Gregorian date for a count of days since 1970-01-01.
pub const fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 } as u32;
    let year = year_of_era + era * 400 + (month <= 2) as i64;
    (year, month, day)
}

const fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `%Y`: four digits from 0 to 9999, otherwise a sign and at least four digits.
fn write_year(out: &mut impl fmt::Write, year: i32) -> fmt::Result {
    if (0..=9999).contains(&year) { out.write_str(Text::new().digits(year as u32, 4).as_str()) } else { write!(out, "{year:+05}") }
}

/// A date as `%Y-%m-%d`, the year written into `text` when it has four digits and to `out` before it otherwise.
fn date_text(out: &mut impl fmt::Write, date: Date) -> Result<Text, fmt::Error> {
    let text = if (0..=9999).contains(&date.year) {
        Text::new().digits(date.year as u32, 4)
    } else {
        write_year(out, date.year)?;
        Text::new()
    };
    Ok(text.byte(b'-').digits(date.month(), 2).byte(b'-').digits(date.day(), 2))
}

/// Short date text built on the stack, so one `write_str` carries it.
struct Text {
    bytes: [u8; 40],
    len: usize,
}

impl Text {
    fn new() -> Self {
        Self { bytes: [0; 40], len: 0 }
    }

    fn byte(mut self, byte: u8) -> Self {
        self.bytes[self.len] = byte;
        self.len += 1;
        self
    }

    fn bytes(mut self, bytes: &[u8]) -> Self {
        self.bytes[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        self
    }

    fn digits(mut self, mut value: u32, width: usize) -> Self {
        for at in (self.len..self.len + width).rev() {
            self.bytes[at] = b'0' + (value % 10) as u8;
            value /= 10;
        }
        self.len += width;
        self
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    year: i32,
    month: u8,
    day: u8,
}

impl Date {
    pub fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        let valid = (MIN_YEAR..=MAX_YEAR).contains(&year) && (1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month);
        valid.then_some(Self { year, month: month as u8, day: day as u8 })
    }

    const fn from_days(days: i64) -> Self {
        let (year, month, day) = civil_from_days(days);
        Self { year: year as i32, month: month as u8, day: day as u8 }
    }

    pub fn year(self) -> i32 {
        self.year
    }

    pub fn month(self) -> u32 {
        u32::from(self.month)
    }

    pub fn day(self) -> u32 {
        u32::from(self.day)
    }

    pub fn days_since_epoch(self) -> i64 {
        days_from_civil(i64::from(self.year), self.month(), self.day())
    }

    /// `%B`, for example `September`.
    pub fn month_name(self) -> &'static str {
        MONTH_NAMES[usize::from(self.month) - 1]
    }

    /// `%b`, for example `Sep`.
    pub fn short_month_name(self) -> &'static str {
        &self.month_name()[..3]
    }

    /// `%Y`, as in [`Date`]'s display.
    pub fn padded_year(self) -> impl fmt::Display {
        struct Year(i32);
        impl fmt::Display for Year {
            fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_year(out, self.0)
            }
        }
        Year(self.year)
    }

    /// Text in the form `%Y-%m-%d`.
    pub fn parse_ymd(text: &str) -> Option<Self> {
        use Item::{Day, Literal, Month, Year};
        scan_all(&[Year, Literal(b'-'), Month, Literal(b'-'), Day], text)?.date()
    }
}

/// `%Y-%m-%d`.
impl fmt::Display for Date {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = date_text(out, *self)?;
        out.write_str(text.as_str())
    }
}

/// A date and wall-clock time with no zone. Nanoseconds reach past one second only for a leap second (`:60`), which
/// is kept as second 59.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateTime {
    date: Date,
    second_of_day: u32,
    nanos: u32,
}

impl DateTime {
    pub fn new(date: Date, hour: u32, minute: u32, second: u32) -> Option<Self> {
        (hour < 24 && minute < 60 && second < 60).then_some(Self { date, second_of_day: hour * 3600 + minute * 60 + second, nanos: 0 })
    }

    /// The UTC date and time of a Unix second.
    pub fn from_unix(seconds: i64) -> Option<Self> {
        let days = seconds.div_euclid(SECONDS_PER_DAY);
        (FIRST_DAY..=LAST_DAY).contains(&days).then(|| Self::from_unix_unchecked(seconds))
    }

    fn from_unix_unchecked(seconds: i64) -> Self {
        let days = seconds.div_euclid(SECONDS_PER_DAY);
        Self { date: Date::from_days(days), second_of_day: seconds.rem_euclid(SECONDS_PER_DAY) as u32, nanos: 0 }
    }

    pub fn date(self) -> Date {
        self.date
    }

    pub fn hour(self) -> u32 {
        self.second_of_day / 3600
    }

    pub fn minute(self) -> u32 {
        self.second_of_day / 60 % 60
    }

    pub fn second(self) -> u32 {
        self.second_of_day % 60
    }

    /// Unix seconds if this wall time were UTC.
    pub fn wall_seconds(self) -> i64 {
        self.date.days_since_epoch() * SECONDS_PER_DAY + i64::from(self.second_of_day)
    }

    /// EXIF `DateTime*` text, `%Y:%m:%d %H:%M:%S`. Fields may be short or space-padded, a space may be missing, and
    /// second 60 is a leap second, as chrono read them.
    pub fn parse_exif(text: &str) -> Option<Self> {
        use Item::{Day, Hour, Literal, Minute, Month, Second, Space, Year};
        const EXIF: [Item; 11] = [Year, Literal(b':'), Month, Literal(b':'), Day, Space, Hour, Literal(b':'), Minute, Literal(b':'), Second];
        scan_all(&EXIF, text)?.date_time()
    }
}

/// A UTC instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp {
    seconds: i64,
    nanos: u32,
}

impl Timestamp {
    pub fn now() -> Self {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(after) => Self { seconds: after.as_secs() as i64, nanos: after.subsec_nanos() },
            Err(before) => {
                let before = before.duration();
                match before.subsec_nanos() {
                    0 => Self { seconds: -(before.as_secs() as i64), nanos: 0 },
                    nanos => Self { seconds: -(before.as_secs() as i64) - 1, nanos: NANOS_PER_SECOND - nanos },
                }
            }
        }
    }

    pub fn from_unix(seconds: i64, nanos: u32) -> Option<Self> {
        (nanos < NANOS_PER_SECOND && DateTime::from_unix(seconds).is_some()).then_some(Self { seconds, nanos })
    }

    pub fn unix_seconds(self) -> i64 {
        self.seconds
    }

    pub fn unix_millis(self) -> i64 {
        self.seconds * 1000 + i64::from(self.nanos / 1_000_000)
    }

    pub fn utc(self) -> DateTime {
        DateTime { nanos: self.nanos, ..DateTime::from_unix_unchecked(self.seconds) }
    }

    /// RFC 3339 with a `+00:00` offset and as many fraction digits as the nanoseconds need (none, 3, 6 or 9).
    pub fn to_rfc3339(self) -> String {
        let mut text = String::with_capacity(40);
        let _ = write_rfc3339(&mut text, self.utc(), false);
        text
    }

    /// Strict RFC 3339: `YYYY-MM-DD`, `T`, `t` or a space, `hh:mm:ss`, an optional fraction, then `Z` or `±hh:mm`.
    pub fn parse_rfc3339(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let fixed: &[u8; 19] = bytes.get(..19)?.try_into().ok()?;
        let digit = |at: usize| fixed[at].is_ascii_digit().then(|| u32::from(fixed[at] - b'0'));
        let pair = |at: usize| Some(digit(at)? * 10 + digit(at + 1)?);
        let year = pair(0)? * 100 + pair(2)?;
        if fixed[4] != b'-' {
            return None;
        }
        let month = pair(5)?;
        if fixed[7] != b'-' {
            return None;
        }
        let date = Date::new(year as i32, month, pair(8)?)?;
        if !matches!(fixed[10], b't' | b'T' | b' ') {
            return None;
        }
        let hour = pair(11)?;
        if fixed[13] != b':' {
            return None;
        }
        let minute = pair(14)?;
        if fixed[16] != b':' {
            return None;
        }
        let (second, leap) = match pair(17)? {
            60 => (59, NANOS_PER_SECOND),
            second => (second, 0),
        };
        let (rest, fraction) = match text[19..].strip_prefix('.') {
            Some(digits) => fraction(digits)?,
            None => (&text[19..], 0),
        };
        if hour >= 24 || minute >= 60 || second >= 60 {
            return None;
        }
        let (rest, offset) = utc_offset(rest, true, Colon::Required)?;
        if !rest.is_empty() {
            return None;
        }
        let wall = DateTime { date, second_of_day: hour * 3600 + minute * 60 + second, nanos: leap + fraction };
        instant(wall, offset)
    }

    /// RFC 3339 as chrono's `DateTime` deserializer read it: spaces allowed between fields, a space separator, an
    /// offset with or without its colon, and `UTC` for `Z`.
    pub fn parse_rfc3339_relaxed(text: &str) -> Option<Self> {
        use Item::{Day, Fraction, Hour, Literal, Minute, Month, Second, Space, Year};
        const DATE: [Item; 7] = [Year, Space, Literal(b'-'), Month, Space, Literal(b'-'), Day];
        const TIME: [Item; 9] = [Hour, Space, Literal(b':'), Minute, Space, Literal(b':'), Second, Fraction, Space];
        let mut fields = Fields::default();
        let rest = scan(&DATE, text, &mut fields)?;
        let rest = match rest.as_bytes().first()? {
            b't' | b'T' | b' ' => &rest[1..],
            _ => return None,
        };
        let rest = scan(&TIME, rest, &mut fields)?.trim_start();
        let (rest, offset) = match rest.get(..3) {
            Some(zone) if zone.eq_ignore_ascii_case("UTC") => (&rest[3..], 0),
            _ => utc_offset(rest, true, Colon::Optional)?,
        };
        if !rest.trim_start().is_empty() {
            return None;
        }
        instant(fields.date_time()?, offset)
    }

    /// `%Y-%m-%dT%H:%M:%S%.f%z`, the form Apple writes to `com.apple.quicktime.creationdate`.
    pub fn parse_iso8601_offset(text: &str) -> Option<Self> {
        use Item::{Day, Fraction, Hour, Literal, Minute, Month, Offset, Second, Year};
        const FORMAT: [Item; 13] =
            [Year, Literal(b'-'), Month, Literal(b'-'), Day, Literal(b'T'), Hour, Literal(b':'), Minute, Literal(b':'), Second, Fraction, Offset];
        let fields = scan_all(&FORMAT, text)?;
        instant(fields.date_time()?, fields.offset?)
    }
}

/// RFC 3339 with a `Z` and as many fraction digits as the nanoseconds need (none, 3, 6 or 9).
impl fmt::Display for Timestamp {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_rfc3339(out, self.utc(), true)
    }
}

fn write_rfc3339(out: &mut impl fmt::Write, time: DateTime, zulu: bool) -> fmt::Result {
    let (mut second, mut nanos) = (time.second(), time.nanos);
    if nanos >= NANOS_PER_SECOND {
        second += 1;
        nanos -= NANOS_PER_SECOND;
    }
    let text = date_text(out, time.date)?.byte(b'T').digits(time.hour(), 2).byte(b':').digits(time.minute(), 2).byte(b':').digits(second, 2);
    let text = match nanos {
        0 => text,
        _ if nanos % 1_000_000 == 0 => text.byte(b'.').digits(nanos / 1_000_000, 3),
        _ if nanos % 1_000 == 0 => text.byte(b'.').digits(nanos / 1_000, 6),
        _ => text.byte(b'.').digits(nanos, 9),
    };
    out.write_str(if zulu { text.byte(b'Z') } else { text.bytes(b"+00:00") }.as_str())
}

fn instant(wall: DateTime, offset: i32) -> Option<Timestamp> {
    let offset = FixedOffset::east(offset)?;
    let seconds = wall.wall_seconds() - i64::from(offset.0);
    DateTime::from_unix(seconds)?;
    Some(Timestamp { seconds, nanos: wall.nanos })
}

/// A time zone: its offset from UTC, in seconds east, at a Unix second.
pub trait Zone {
    fn utc_offset(&self, unix: i64) -> Option<i32>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FixedOffset(i32);

impl FixedOffset {
    pub const UTC: Self = Self(0);

    /// Seconds east of UTC, under one day either way.
    pub fn east(seconds: i32) -> Option<Self> {
        (-86_400 < seconds && seconds < 86_400).then_some(Self(seconds))
    }

    pub fn west(seconds: i32) -> Option<Self> {
        Self::east(seconds.checked_neg()?)
    }

    pub fn seconds_east(self) -> i32 {
        self.0
    }
}

impl Zone for FixedOffset {
    fn utc_offset(&self, _: i64) -> Option<i32> {
        Some(self.0)
    }
}

/// The machine's time zone, daylight-saving time included.
#[derive(Clone, Copy, Debug, Default)]
pub struct Local;

impl Zone for Local {
    fn utc_offset(&self, unix: i64) -> Option<i32> {
        os_offset(unix)
    }
}

/// The wall time in `zone` at a Unix second.
pub fn wall_time(zone: &impl Zone, unix: i64) -> Option<DateTime> {
    DateTime::from_unix(unix)?;
    Some(DateTime::from_unix_unchecked(unix + i64::from(zone.utc_offset(unix)?)))
}

/// The Unix seconds a wall time in some zone may stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapped {
    /// Skipped when the clocks went forward.
    None,
    Single(i64),
    /// Repeated when the clocks went back: the earlier and the later instant.
    Ambiguous(i64, i64),
}

impl Mapped {
    pub fn single(self) -> Option<i64> {
        match self {
            Self::Single(unix) => Some(unix),
            _ => None,
        }
    }

    pub fn latest(self) -> Option<i64> {
        match self {
            Self::Single(unix) | Self::Ambiguous(_, unix) => Some(unix),
            Self::None => None,
        }
    }
}

/// Every instant whose wall time in `zone` is `wall`. The offsets a day either side cover any one transition near
/// it; each is kept when the zone really has that offset at the instant it gives.
pub fn unix_from_wall(zone: &impl Zone, wall: DateTime) -> Mapped {
    let seconds = wall.wall_seconds();
    let at = |offset: Option<i32>| {
        let offset = offset?;
        let unix = seconds - i64::from(offset);
        (zone.utc_offset(unix) == Some(offset) && DateTime::from_unix(unix).is_some()).then_some(unix)
    };
    let (before, after) = (zone.utc_offset(seconds - SECONDS_PER_DAY), zone.utc_offset(seconds + SECONDS_PER_DAY));
    match (at(before), if after == before { None } else { at(after) }) {
        (Some(first), Some(second)) => Mapped::Ambiguous(first.min(second), first.max(second)),
        (Some(unix), None) | (None, Some(unix)) => Mapped::Single(unix),
        (None, None) => Mapped::None,
    }
}

#[cfg(unix)]
fn os_offset(unix: i64) -> Option<i32> {
    let time = libc::time_t::try_from(unix).ok()?;
    // SAFETY: `tm` is plain data; `localtime_r` only writes into it and keeps no pointer past the call.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let filled = unsafe { libc::localtime_r(&time, &mut tm) };
    (!filled.is_null()).then_some(tm.tm_gmtoff as i32)
}

#[cfg(windows)]
fn os_offset(unix: i64) -> Option<i32> {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx};
    const TIME_ZONE_ID_INVALID: u32 = u32::MAX;
    const FIRST: i64 = days_from_civil(1601, 1, 2) * SECONDS_PER_DAY;
    const LAST: i64 = days_from_civil(30827, 12, 30) * SECONDS_PER_DAY;
    let at = unix.clamp(FIRST, LAST);
    let utc = DateTime::from_unix_unchecked(at);
    let universal = SYSTEMTIME {
        wYear: utc.date.year as u16,
        wMonth: u16::from(utc.date.month),
        wDayOfWeek: 0,
        wDay: u16::from(utc.date.day),
        wHour: utc.hour() as u16,
        wMinute: utc.minute() as u16,
        wSecond: utc.second() as u16,
        wMilliseconds: 0,
    };
    let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: both calls only write into the structures passed, which outlive them.
    unsafe {
        if GetDynamicTimeZoneInformation(&mut zone) == TIME_ZONE_ID_INVALID {
            return None;
        }
        SystemTimeToTzSpecificLocalTimeEx(Some(&raw const zone), &universal, &mut local).ok()?;
    }
    let wall = days_from_civil(i64::from(local.wYear), u32::from(local.wMonth), u32::from(local.wDay)) * SECONDS_PER_DAY
        + i64::from(local.wHour) * 3600
        + i64::from(local.wMinute) * 60
        + i64::from(local.wSecond);
    i32::try_from(wall - at).ok()
}

#[cfg(not(any(unix, windows)))]
fn os_offset(_: i64) -> Option<i32> {
    Some(0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Year,
    Month,
    Day,
    Hour,
    Minute,
    Second,
    Literal(u8),
    Space,
    Fraction,
    Offset,
}

#[derive(Default)]
struct Fields {
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
    hour: Option<u32>,
    minute: Option<u32>,
    second: Option<u32>,
    nanos: Option<u32>,
    offset: Option<i32>,
}

impl Fields {
    fn date(&self) -> Option<Date> {
        Date::new(self.year?, self.month?, self.day?)
    }

    fn date_time(&self) -> Option<DateTime> {
        let (second, leap) = match self.second? {
            60 => (59, NANOS_PER_SECOND),
            second => (second, 0),
        };
        let wall = DateTime::new(self.date()?, self.hour?, self.minute?, second)?;
        Some(DateTime { nanos: leap + self.nanos.unwrap_or(0), ..wall })
    }
}

fn scan_all(items: &[Item], text: &str) -> Option<Fields> {
    let mut fields = Fields::default();
    scan(items, text, &mut fields)?.is_empty().then_some(fields)
}

/// Reads `items` from the front of `text` and returns the rest. A number skips leading whitespace and takes one digit
/// up to its width; a year with a sign takes any number of digits.
fn scan<'a>(items: &[Item], mut text: &'a str, fields: &mut Fields) -> Option<&'a str> {
    for &item in items {
        match item {
            Item::Literal(byte) => text = text.strip_prefix(char::from(byte))?,
            Item::Space => text = text.trim_start(),
            Item::Fraction => {
                if let Some(digits) = text.strip_prefix('.') {
                    let (rest, nanos) = fraction(digits)?;
                    fields.nanos = Some(nanos);
                    text = rest;
                }
            }
            Item::Offset => {
                let (rest, offset) = utc_offset(text.trim_start(), false, Colon::Optional)?;
                fields.offset = Some(offset);
                text = rest;
            }
            Item::Year => {
                text = text.trim_start();
                let (rest, year) = match text.as_bytes().first() {
                    Some(b'-') => number(&text[1..], usize::MAX).map(|(rest, value)| (rest, -value))?,
                    Some(b'+') => number(&text[1..], usize::MAX)?,
                    _ => number(text, 4)?,
                };
                fields.year = Some(i32::try_from(year).ok()?);
                text = rest;
            }
            numeric => {
                let (rest, value) = number(text.trim_start(), 2)?;
                let (slot, limit) = match numeric {
                    Item::Month => (&mut fields.month, 1..=12),
                    Item::Day => (&mut fields.day, 1..=31),
                    Item::Hour => (&mut fields.hour, 0..=23),
                    Item::Minute => (&mut fields.minute, 0..=59),
                    _ => (&mut fields.second, 0..=60),
                };
                *slot = Some(limit.contains(&value).then_some(value as u32)?);
                text = rest;
            }
        }
    }
    Some(text)
}

/// One to `width` ASCII digits.
fn number(text: &str, width: usize) -> Option<(&str, i64)> {
    let digits = text.bytes().take(width).take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let value = text.as_bytes()[..digits].iter().try_fold(0i64, |value, digit| value.checked_mul(10)?.checked_add(i64::from(digit - b'0')))?;
    Some((&text[digits..], value))
}

/// Fraction digits after the point: the first nine count, the rest are skipped.
fn fraction(text: &str) -> Option<(&str, u32)> {
    const SCALE: [u32; 10] = [0, 100_000_000, 10_000_000, 1_000_000, 100_000, 10_000, 1_000, 100, 10, 1];
    let (rest, value) = number(text, 9)?;
    let nanos = value as u32 * SCALE[text.len() - rest.len()];
    Some((rest.trim_start_matches(|c: char| c.is_ascii_digit()), nanos))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Colon {
    Required,
    /// Any run of colons and whitespace, or none.
    Optional,
}

/// `±hh:mm` (a U+2212 minus sign too), or `Z` when `zulu`.
fn utc_offset(text: &str, zulu: bool, colon: Colon) -> Option<(&str, i32)> {
    if zulu && let Some(rest) = text.strip_prefix(['Z', 'z']) {
        return Some((rest, 0));
    }
    let (negative, text) = match text.strip_prefix('+') {
        Some(rest) => (false, rest),
        None => (true, text.strip_prefix(['-', '\u{2212}'])?),
    };
    let two_digits = |text: &str, first: std::ops::RangeInclusive<u8>| match text.as_bytes() {
        [tens, ones, ..] if first.contains(tens) && ones.is_ascii_digit() => Some(i32::from(tens - b'0') * 10 + i32::from(ones - b'0')),
        _ => None,
    };
    let hours = two_digits(text, b'0'..=b'9')?;
    let text = match colon {
        Colon::Required => text[2..].strip_prefix(':')?,
        Colon::Optional => text[2..].trim_start_matches(|c: char| c == ':' || c.is_whitespace()),
    };
    let minutes = two_digits(text, b'0'..=b'5')?;
    let seconds = hours * 3600 + minutes * 60;
    Some((&text[2..], if negative { -seconds } else { seconds }))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every expected value below was recorded from chrono 0.4.45 before it was removed, except where a comment says
    // otherwise.

    #[test]
    fn civil_days_round_trip_across_the_whole_range() {
        for days in (FIRST_DAY..=LAST_DAY).step_by(9_973).chain([FIRST_DAY, LAST_DAY, -1, 0, 1, 11_016, 11_017, 18_321]) {
            let (year, month, day) = civil_from_days(days);
            assert_eq!(days_from_civil(year, month, day), days, "day {days}");
            assert!(Date::new(year as i32, month, day).is_some(), "day {days}");
        }
        assert_eq!((FIRST_DAY, LAST_DAY), (-96_465_292, 95_026_236));
        assert_eq!(civil_from_days(-719_528), (0, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(2_932_896), (9999, 12, 31));
        assert_eq!(Date::new(1900, 2, 29), None);
        assert_eq!(Date::new(2100, 2, 29), None);
        assert!(Date::new(2000, 2, 29).is_some() && Date::new(2024, 2, 29).is_some());
        assert_eq!((Date::new(2023, 4, 31), Date::new(2023, 13, 1), Date::new(2023, 1, 0)), (None, None, None));
        assert_eq!((Date::new(MAX_YEAR + 1, 1, 1), Date::new(MIN_YEAR - 1, 12, 31)), (None, None));
    }

    #[test]
    fn utc_text_matches_chrono() {
        for (seconds, nanos, wire, rfc3339, minute, spoken) in [
            (0i64, 0u32, "1970-01-01T00:00:00Z", "1970-01-01T00:00:00+00:00", "1970-01-01 00:00 UTC", "Jan 1, 1970 / January / 01-01"),
            (-1, 0, "1969-12-31T23:59:59Z", "1969-12-31T23:59:59+00:00", "1969-12-31 23:59 UTC", "Dec 31, 1969 / December / 12-31"),
            (951782400, 0, "2000-02-29T00:00:00Z", "2000-02-29T00:00:00+00:00", "2000-02-29 00:00 UTC", "Feb 29, 2000 / February / 02-29"),
            (951868799, 999999999, "2000-02-29T23:59:59.999999999Z", "2000-02-29T23:59:59.999999999+00:00", "2000-02-29 23:59 UTC", "Feb 29, 2000 / February / 02-29"),
            (1709164800, 120000000, "2024-02-29T00:00:00.120Z", "2024-02-29T00:00:00.120+00:00", "2024-02-29 00:00 UTC", "Feb 29, 2024 / February / 02-29"),
            (1777723200, 123456000, "2026-05-02T12:00:00.123456Z", "2026-05-02T12:00:00.123456+00:00", "2026-05-02 12:00 UTC", "May 2, 2026 / May / 05-02"),
            (1777723200, 123456789, "2026-05-02T12:00:00.123456789Z", "2026-05-02T12:00:00.123456789+00:00", "2026-05-02 12:00 UTC", "May 2, 2026 / May / 05-02"),
            (253402300799, 0, "9999-12-31T23:59:59Z", "9999-12-31T23:59:59+00:00", "9999-12-31 23:59 UTC", "Dec 31, 9999 / December / 12-31"),
            (253402300800, 0, "+10000-01-01T00:00:00Z", "+10000-01-01T00:00:00+00:00", "+10000-01-01 00:00 UTC", "Jan 1, +10000 / January / 01-01"),
            (-62167219200, 0, "0000-01-01T00:00:00Z", "0000-01-01T00:00:00+00:00", "0000-01-01 00:00 UTC", "Jan 1, 0000 / January / 01-01"),
            (-62167219201, 0, "-0001-12-31T23:59:59Z", "-0001-12-31T23:59:59+00:00", "-0001-12-31 23:59 UTC", "Dec 31, -0001 / December / 12-31"),
            (-2208988800, 5000, "1900-01-01T00:00:00.000005Z", "1900-01-01T00:00:00.000005+00:00", "1900-01-01 00:00 UTC", "Jan 1, 1900 / January / 01-01"),
            (8210266876799, 0, "+262142-12-31T23:59:59Z", "+262142-12-31T23:59:59+00:00", "+262142-12-31 23:59 UTC", "Dec 31, +262142 / December / 12-31"),
            (-8334601228800, 0, "-262143-01-01T00:00:00Z", "-262143-01-01T00:00:00+00:00", "-262143-01-01 00:00 UTC", "Jan 1, -262143 / January / 01-01"),
        ] {
            let time = Timestamp::from_unix(seconds, nanos).unwrap();
            let (wall, date) = (time.utc(), time.utc().date());
            assert_eq!(time.to_string(), wire);
            assert_eq!(time.to_rfc3339(), rfc3339);
            assert_eq!(format!("{date} {:02}:{:02} UTC", wall.hour(), wall.minute()), minute);
            let text = format!("{} {}, {} / {} / {:02}-{:02}", date.short_month_name(), date.day(), date.padded_year(), date.month_name(), date.month(), date.day());
            assert_eq!(text, spoken);
            assert_eq!(time.unix_millis(), seconds * 1000 + i64::from(nanos / 1_000_000));
            assert_eq!(Timestamp::parse_rfc3339(wire).is_some(), (0..=9999).contains(&date.year()), "{wire}");
            assert_eq!(Timestamp::parse_rfc3339_relaxed(wire), Some(time), "{wire}");
        }
        assert_eq!((DateTime::from_unix(8_210_266_876_800), DateTime::from_unix(-8_334_601_228_801)), (None, None));
        assert_eq!((Timestamp::from_unix(0, 1_000_000_000), Timestamp::from_unix(i64::MAX, 0)), (None, None));
    }

    #[test]
    fn exif_text_parses_as_chrono_did() {
        for (text, wall) in [
            ("2019:07:04 12:00:00", Some(1562241600)),
            ("2024:02:29 23:59:59", Some(1709251199)),
            ("2023:02:29 12:00:00", None),
            ("1900:02:29 12:00:00", None),
            ("2000:02:29 12:00:00", Some(951825600)),
            ("2019:7:4 9:5:3", Some(1562231103)),
            ("2019: 7: 4 12:00:00", Some(1562241600)),
            ("2019:07:0412:00:00", Some(1562241600)),
            ("2019:07:04  12:00:00", Some(1562241600)),
            ("2019:07:04\t12:00:00", Some(1562241600)),
            ("2019:07:04 12:00:60", Some(1562241659)),
            ("2019:07:04 12:00:61", None),
            ("2019:07:04 24:00:00", None),
            ("2019:07:04 12:60:00", None),
            ("2019:13:04 12:00:00", None),
            ("2019:00:04 12:00:00", None),
            ("2019:07:32 12:00:00", None),
            ("0000:00:00 00:00:00", None),
            ("    :  :     :  :  ", None),
            ("2019:07:04 12:00", None),
            ("2019:07:04 12:00:00 ", None),
            ("2019:07:04 12:00:00\0", None),
            ("2019:07:04 12:00:00Z", None),
            ("2019-07-04 12:00:00", None),
            ("+2019:07:04 12:00:00", Some(1562241600)),
            ("-0001:01:01 00:00:00", Some(-62198755200)),
            ("20190:07:04 12:00:00", None),
            ("1969:12:31 23:59:59", Some(-1)),
            ("1970:01:01 00:00:00", Some(0)),
            ("9999:12:31 23:59:59", Some(253402300799)),
            ("+10000:01:01 00:00:00", Some(253402300800)),
            (" 2019:07:04 12:00:00", Some(1562241600)),
            ("2019:07:04 12:00:00.5", None),
        ] {
            assert_eq!(DateTime::parse_exif(text).map(DateTime::wall_seconds), wall, "{text:?}");
        }
        let leap = DateTime::parse_exif("2019:07:04 12:00:60").unwrap();
        assert_eq!((leap.second(), leap.nanos), (59, NANOS_PER_SECOND));
    }

    #[test]
    fn log_file_dates_parse_as_chrono_did() {
        for (text, date) in [
            ("2020-01-07", Some("2020-01-07")),
            ("2020-1-7", Some("2020-01-07")),
            ("2020-01-7x", None),
            ("2020-02-30", None),
            ("2024-02-29", Some("2024-02-29")),
            ("notadate", None),
            ("2020-01-07 ", None),
            ("+2020-01-07", Some("2020-01-07")),
            ("02020-01-07", None),
            ("-0044-03-15", Some("-0044-03-15")),
            (" 2020-01-07", Some("2020-01-07")),
            ("2020-01-07.gz", None),
            ("2020- 01-07", Some("2020-01-07")),
        ] {
            assert_eq!(Date::parse_ymd(text).map(|day| day.to_string()).as_deref(), date, "{text:?}");
        }
    }

    #[test]
    fn offset_date_times_parse_as_chrono_did() {
        // (text, strict RFC 3339 then `%Y-%m-%dT%H:%M:%S%.f%z`, strict alone, the relaxed form serde read)
        for (text, either, strict, relaxed) in [
            ("2019-06-14T15:00:23-0700", Some(1560549623), None, Some(1560549623)),
            ("2019-06-14T22:00:23+00:00", Some(1560549623), Some(1560549623), Some(1560549623)),
            ("2019-06-14T22:00:23Z", Some(1560549623), Some(1560549623), Some(1560549623)),
            ("2019-06-14T22:00:23.250+0000", Some(1560549623), None, Some(1560549623)),
            ("2019-06-14T22:00:23.250Z", Some(1560549623), Some(1560549623), Some(1560549623)),
            ("2019-06-14 22:00:23Z", Some(1560549623), Some(1560549623), Some(1560549623)),
            ("2019-06-14t22:00:23z", Some(1560549623), Some(1560549623), Some(1560549623)),
            ("2019-06-14T22:00:23", None, None, None),
            ("2019-06-14T22:00:23+05", None, None, None),
            ("2019-06-14T22:00:23 +05:30", Some(1560529823), None, Some(1560529823)),
            ("2019-06-14T22:00:23\u{2212}05:30", Some(1560569423), Some(1560569423), Some(1560569423)),
            ("2019-06-14T22:00:60Z", Some(1560549659), Some(1560549659), Some(1560549659)),
            ("2019-06-14T22:00:23+24:00", None, None, None),
            ("2019-6-14T22:00:23-0700", Some(1560574823), None, Some(1560574823)),
            ("yesterday", None, None, None),
        ] {
            let seconds = |time: Option<Timestamp>| time.map(Timestamp::unix_seconds);
            assert_eq!(seconds(Timestamp::parse_rfc3339(text).or_else(|| Timestamp::parse_iso8601_offset(text))), either, "{text:?}");
            assert_eq!(seconds(Timestamp::parse_rfc3339(text)), strict, "{text:?}");
            assert_eq!(seconds(Timestamp::parse_rfc3339_relaxed(text)), relaxed, "{text:?}");
        }
        assert_eq!(Timestamp::parse_rfc3339("2019-06-14T22:00:60.5Z").unwrap().to_string(), "2019-06-14T22:00:60.500Z");
    }

    #[test]
    fn fixed_offsets_and_now() {
        assert_eq!((FixedOffset::east(86_400), FixedOffset::east(-86_400), FixedOffset::west(i32::MIN)), (None, None, None));
        assert_eq!(FixedOffset::west(18_000).map(FixedOffset::seconds_east), Some(-18_000));
        let wall = DateTime::new(Date::new(2026, 11, 1).unwrap(), 1, 30, 0).unwrap();
        assert_eq!(unix_from_wall(&FixedOffset::west(18_000).unwrap(), wall), Mapped::Single(1_793_514_600));
        assert_eq!(unix_from_wall(&FixedOffset::east(3_600).unwrap(), DateTime::from_unix(-8_334_601_228_800).unwrap()), Mapped::None);
        assert_eq!(wall_time(&FixedOffset::east(-3_600).unwrap(), 0).map(|time| time.date().to_string()).as_deref(), Some("1969-12-31"));
        let system = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
        assert!((Timestamp::now().unix_millis() - system).abs() < 5_000);
    }

    /// Runs `local_time_in_the_zone_named_by_tz` again in a child process for each zone, with `TZ` set, so the
    /// OS lookup sees that zone.
    #[cfg(unix)]
    #[test]
    fn local_time_follows_daylight_saving_in_new_york_and_berlin() {
        for zone in ["America/New_York", "Europe/Berlin"] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "util::civil_time::tests::local_time_in_the_zone_named_by_tz", "--ignored", "--test-threads=1"])
                .env("TZ", zone)
                .env("FILEID_CIVIL_TIME_ZONE", zone)
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && log.contains("1 passed"), "{zone}: {log}{}", String::from_utf8_lossy(&output.stderr));
        }
    }

    #[test]
    #[ignore = "run by local_time_follows_daylight_saving_in_new_york_and_berlin with TZ set"]
    fn local_time_in_the_zone_named_by_tz() {
        type Walls = [(i64, &'static str); 18];
        type Mappings = [((i32, u32, u32, u32, u32), Mapped); 13];
        const NEW_YORK: (Walls, Mappings) = (
            [
                (1772953200, "2026-03-08 03:00:00"),
                (1772956799, "2026-03-08 03:59:59"),
                (1772956800, "2026-03-08 04:00:00"),
                (1793512799, "2026-11-01 01:59:59"),
                (1793512800, "2026-11-01 01:00:00"),
                (1793516399, "2026-11-01 01:59:59"),
                (1793516400, "2026-11-01 02:00:00"),
                (1774746000, "2026-03-28 21:00:00"),
                (1774745999, "2026-03-28 20:59:59"),
                (1792976400, "2026-10-25 21:00:00"),
                (1792976399, "2026-10-25 20:59:59"),
                (1767225599, "2025-12-31 18:59:59"),
                (1767225600, "2025-12-31 19:00:00"),
                (-1, "1969-12-31 18:59:59"),
                (0, "1969-12-31 19:00:00"),
                (1609459200, "2020-12-31 19:00:00"),
                (-2208988800, "1899-12-31 19:00:00"),
                (4102444800, "2099-12-31 19:00:00"),
            ],
            [
                ((2026, 3, 8, 2, 30), Mapped::None),
                ((2026, 3, 8, 1, 59), Mapped::Single(1772953140)),
                ((2026, 3, 8, 3, 0), Mapped::Single(1772953200)),
                ((2026, 11, 1, 1, 30), Mapped::Ambiguous(1793511000, 1793514600)),
                ((2026, 11, 1, 0, 59), Mapped::Single(1793509140)),
                // chrono read the first second after the repeated hour as ambiguous too; 02:00 happens once, in EST.
                ((2026, 11, 1, 2, 0), Mapped::Single(1793516400)),
                ((2026, 3, 29, 2, 30), Mapped::Single(1774765800)),
                ((2026, 3, 29, 3, 0), Mapped::Single(1774767600)),
                ((2026, 10, 25, 2, 30), Mapped::Single(1792909800)),
                ((2026, 10, 25, 3, 0), Mapped::Single(1792911600)),
                ((2026, 10, 25, 1, 59), Mapped::Single(1792907940)),
                ((2008, 3, 10, 0, 0), Mapped::Single(1205121600)),
                ((1969, 7, 20, 20, 17), Mapped::Single(-14168580)),
            ],
        );
        const BERLIN: (Walls, Mappings) = (
            [
                (1772953200, "2026-03-08 08:00:00"),
                (1772956799, "2026-03-08 08:59:59"),
                (1772956800, "2026-03-08 09:00:00"),
                (1793512799, "2026-11-01 06:59:59"),
                (1793512800, "2026-11-01 07:00:00"),
                (1793516399, "2026-11-01 07:59:59"),
                (1793516400, "2026-11-01 08:00:00"),
                (1774746000, "2026-03-29 03:00:00"),
                (1774745999, "2026-03-29 01:59:59"),
                (1792976400, "2026-10-26 02:00:00"),
                (1792976399, "2026-10-26 01:59:59"),
                (1767225599, "2026-01-01 00:59:59"),
                (1767225600, "2026-01-01 01:00:00"),
                (-1, "1970-01-01 00:59:59"),
                (0, "1970-01-01 01:00:00"),
                (1609459200, "2021-01-01 01:00:00"),
                (-2208988800, "1900-01-01 01:00:00"),
                (4102444800, "2100-01-01 01:00:00"),
            ],
            [
                ((2026, 3, 8, 2, 30), Mapped::Single(1772933400)),
                ((2026, 3, 8, 1, 59), Mapped::Single(1772931540)),
                ((2026, 3, 8, 3, 0), Mapped::Single(1772935200)),
                ((2026, 11, 1, 1, 30), Mapped::Single(1793493000)),
                ((2026, 11, 1, 0, 59), Mapped::Single(1793491140)),
                ((2026, 11, 1, 2, 0), Mapped::Single(1793494800)),
                ((2026, 3, 29, 2, 30), Mapped::None),
                ((2026, 3, 29, 3, 0), Mapped::Single(1774746000)),
                ((2026, 10, 25, 2, 30), Mapped::Ambiguous(1792888200, 1792891800)),
                // chrono read the first second after the repeated hour as ambiguous too; 03:00 happens once, in CET.
                ((2026, 10, 25, 3, 0), Mapped::Single(1792893600)),
                ((2026, 10, 25, 1, 59), Mapped::Single(1792886340)),
                ((2008, 3, 10, 0, 0), Mapped::Single(1205103600)),
                ((1969, 7, 20, 20, 17), Mapped::Single(-14186580)),
            ],
        );
        let (walls, mappings) = match std::env::var("FILEID_CIVIL_TIME_ZONE").as_deref() {
            Ok("America/New_York") => NEW_YORK,
            Ok("Europe/Berlin") => BERLIN,
            _ => return,
        };
        for (unix, expected) in walls {
            let wall = wall_time(&Local, unix).unwrap();
            assert_eq!(format!("{} {:02}:{:02}:{:02}", wall.date(), wall.hour(), wall.minute(), wall.second()), expected, "{unix}");
        }
        for ((year, month, day, hour, minute), expected) in mappings {
            let wall = DateTime::new(Date::new(year, month, day).unwrap(), hour, minute, 0).unwrap();
            assert_eq!(unix_from_wall(&Local, wall), expected, "{wall:?}");
        }
        assert_eq!(Mapped::Ambiguous(1, 2).latest(), Some(2));
        assert_eq!((Mapped::Ambiguous(1, 2).single(), Mapped::None.latest()), (None, None));
    }
}
