//! One JSON object per event: `{"timestamp","level","fields":{"message",...},"target"}`.
//!
//! The line is written straight into the caller's buffer, so an event costs no intermediate allocation.

use std::fmt::{self, Write as _};
use std::time::Duration;

use tracing::Level;

use super::subscriber::Fields;

pub(crate) fn write_line(out: &mut String, since_epoch: Duration, level: Level, target: &str, record: &dyn Fn(&mut dyn Fields)) -> fmt::Result {
    out.write_str("{\"timestamp\":\"")?;
    write_timestamp(out, since_epoch)?;
    write!(out, "\",\"level\":\"{}\",\"fields\":{{", level.as_str())?;
    let mut fields = FieldWriter { out, first: true, result: Ok(()) };
    record(&mut fields);
    fields.result?;
    out.write_str("},\"target\":")?;
    write_string(out, target)?;
    out.write_str("}\n")
}

struct FieldWriter<'a> {
    out: &'a mut String,
    first: bool,
    result: fmt::Result,
}

impl FieldWriter<'_> {
    fn key(&mut self, name: &str) -> fmt::Result {
        if !self.first {
            self.out.write_char(',')?;
        }
        self.first = false;
        write_string(self.out, name)?;
        self.out.write_char(':')
    }

    fn put(&mut self, name: &str, value: impl FnOnce(&mut String) -> fmt::Result) {
        if self.result.is_ok() {
            self.result = self.key(name).and_then(|()| value(self.out));
        }
    }
}

impl Fields for FieldWriter<'_> {
    fn debug(&mut self, name: &str, value: &dyn fmt::Debug) {
        self.put(name, |out| {
            out.write_char('"')?;
            write!(Escaped(out), "{value:?}")?;
            out.write_char('"')
        });
    }

    fn str(&mut self, name: &str, value: &str) {
        self.put(name, |out| write_string(out, value));
    }

    fn i64(&mut self, name: &str, value: i64) {
        self.put(name, |out| write!(out, "{value}"));
    }

    fn u64(&mut self, name: &str, value: u64) {
        self.put(name, |out| write!(out, "{value}"));
    }

    fn bool(&mut self, name: &str, value: bool) {
        self.put(name, |out| write!(out, "{value}"));
    }

    fn f64(&mut self, name: &str, value: f64) {
        self.put(name, |out| if value.is_finite() { write!(out, "{value:?}") } else { out.write_str("null") });
    }

    fn error(&mut self, name: &str, value: &(dyn std::error::Error + 'static)) {
        self.put(name, |out| {
            out.write_char('"')?;
            write!(Escaped(out), "{value}")?;
            out.write_char('"')
        });
    }
}

fn write_string(out: &mut String, text: &str) -> fmt::Result {
    out.write_char('"')?;
    Escaped(out).write_str(text)?;
    out.write_char('"')
}

/// Escapes what JSON requires (quote, backslash, control characters) and passes everything else through.
struct Escaped<'a>(&'a mut String);

impl fmt::Write for Escaped<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut clean_from = 0;
        for (at, byte) in text.bytes().enumerate() {
            let replacement = match byte {
                b'"' => "\\\"",
                b'\\' => "\\\\",
                b'\n' => "\\n",
                b'\r' => "\\r",
                b'\t' => "\\t",
                0x08 => "\\b",
                0x0c => "\\f",
                0..0x20 => {
                    self.0.write_str(&text[clean_from..at])?;
                    clean_from = at + 1;
                    write!(self.0, "\\u{byte:04x}")?;
                    continue;
                }
                _ => continue,
            };
            self.0.write_str(&text[clean_from..at])?;
            clean_from = at + 1;
            self.0.write_str(replacement)?;
        }
        self.0.write_str(&text[clean_from..])
    }
}

/// RFC 3339 in UTC with microseconds, for example `2024-06-12T15:30:12.123456Z`.
pub(super) fn write_timestamp(out: &mut String, since_epoch: Duration) -> fmt::Result {
    let (days, seconds) = ((since_epoch.as_secs() / 86_400) as i64, since_epoch.as_secs() % 86_400);
    let (year, month, day) = civil_from_days(days);
    write!(
        out,
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:06}Z",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        since_epoch.subsec_micros()
    )
}

/// Proleptic Gregorian date for a count of days since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use crate::logging::{Filter, Logger};
    use tracing::level_filters::LevelFilter;

    fn captured() -> (Arc<Mutex<Vec<u8>>>, Logger) {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let sink = bytes.clone();
        let logger = Logger::new(Filter::with_default(LevelFilter::TRACE)).json_lines(move |line: &[u8]| sink.lock().unwrap().extend_from_slice(line));
        (bytes, logger)
    }

    fn logged(emit: impl FnOnce()) -> Vec<serde_json::Value> {
        let (bytes, logger) = captured();
        tracing::subscriber::with_default(logger, emit);
        let text = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
        text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    #[test]
    fn an_event_is_one_json_line_with_level_target_message_and_typed_fields() {
        let lines = logged(|| {
            tracing::warn!(count = 3_u64, ratio = 0.5, done = true, name = "a\"b", delta = -2_i64, "scan finished");
        });
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert_eq!(line["level"], "WARN");
        assert_eq!(line["target"], module_path!());
        assert_eq!(line["fields"]["message"], "scan finished");
        assert_eq!(line["fields"]["count"], 3);
        assert_eq!(line["fields"]["ratio"], 0.5);
        assert_eq!(line["fields"]["done"], true);
        assert_eq!(line["fields"]["name"], "a\"b");
        assert_eq!(line["fields"]["delta"], -2);
        assert!(line["timestamp"].as_str().is_some_and(|t| t.ends_with('Z') && t.contains('T')));
    }

    #[test]
    fn debug_and_display_fields_are_recorded_as_strings() {
        let lines = logged(|| {
            let error = std::io::Error::other("disk gone");
            tracing::error!(path = ?std::path::Path::new("/a/b"), shown = %7, error = &error as &dyn std::error::Error, "write failed");
        });
        assert_eq!(lines[0]["fields"]["path"], "\"/a/b\"");
        assert_eq!(lines[0]["fields"]["shown"], "7");
        assert_eq!(lines[0]["fields"]["error"], "disk gone");
    }

    #[test]
    fn newlines_in_a_message_stay_inside_one_line() {
        let lines = logged(|| tracing::info!("first\nsecond"));
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["fields"]["message"], "first\nsecond");
    }

    #[test]
    fn control_characters_and_non_finite_numbers_stay_valid_json() {
        let lines = logged(|| tracing::info!(text = "tab\there \u{1} \u{1f} \\ é", ratio = f64::NAN, big = 1e21, whole = 1.0, "bell \u{7}"));
        assert_eq!(lines[0]["fields"]["text"], "tab\there \u{1} \u{1f} \\ é");
        assert!(lines[0]["fields"]["ratio"].is_null());
        assert_eq!(lines[0]["fields"]["big"], 1e21);
        assert_eq!(lines[0]["fields"]["whole"], 1.0);
        assert_eq!(lines[0]["fields"]["message"], "bell \u{7}");
    }

    #[test]
    fn random_text_round_trips_through_a_json_parser() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let texts: Vec<String> = (0..3000)
            .map(|_| {
                (0..next() % 40)
                    .map(|_| match next() % 4 {
                        0 => char::from_u32((next() % 0x80) as u32).unwrap(),
                        1 => ['"', '\\', '\n', '\r', '\t', '\u{8}', '\u{c}', '\u{7f}', '\u{2028}', '/'][(next() % 10) as usize],
                        2 => char::from_u32((next() % 0x20) as u32).unwrap(),
                        _ => char::from_u32((next() % 0x11_0000) as u32).unwrap_or('\u{fffd}'),
                    })
                    .collect()
            })
            .collect();
        let lines = logged(|| {
            for text in &texts {
                tracing::info!(text = text.as_str(), "m");
            }
        });
        assert_eq!(lines.len(), texts.len());
        for (line, text) in lines.iter().zip(&texts) {
            assert_eq!(line["fields"]["text"], text.as_str());
        }
    }

    #[test]
    fn a_line_has_keys_in_a_fixed_order_and_a_microsecond_timestamp() {
        let (bytes, logger) = captured();
        tracing::subscriber::with_default(logger, || tracing::info!(a = 1_u64, "m"));
        let text = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
        assert!(text.starts_with("{\"timestamp\":\""));
        assert!(text.contains("\",\"level\":\"INFO\",\"fields\":{"));
        assert!(text.ends_with(&format!("}},\"target\":\"{}\"}}\n", module_path!())));
        let stamp = &text[14..text.find("\",\"level").unwrap()];
        assert_eq!(stamp.len(), 27);
        assert!(chrono::DateTime::parse_from_rfc3339(stamp).is_ok());
    }

    #[test]
    fn civil_dates_match_chrono_across_centuries() {
        use chrono::Datelike;
        for days in (-800_000..2_000_000).step_by(997).chain([0, 19_000, 11_016, 11_017, 18_321]) {
            let expected = chrono::NaiveDate::from_num_days_from_ce_opt(days as i32 + 719_163).unwrap();
            assert_eq!(super::civil_from_days(days), (i64::from(expected.year()), expected.month(), expected.day()), "day {days}");
        }
    }
}
