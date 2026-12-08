//! One JSON object per event: `{"timestamp","level","fields":{"message",...},"target"}`.
//!
//! The line is written straight into the caller's buffer, so an event costs no intermediate allocation.

use std::fmt::{self, Write as _};
use std::time::Duration;

use fileid_log::Level;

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
    let (year, month, day) = crate::util::civil_time::civil_from_days(days);
    write!(
        out,
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:06}Z",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        since_epoch.subsec_micros()
    )
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use crate::logging::{Filter, Logger};
    use fileid_log::level_filters::LevelFilter;

    fn captured() -> (Arc<Mutex<Vec<u8>>>, Logger) {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let sink = bytes.clone();
        let logger = Logger::new(Filter::with_default(LevelFilter::TRACE)).json_lines(move |line: &[u8]| sink.lock().unwrap().extend_from_slice(line));
        (bytes, logger)
    }

    fn logged(emit: impl FnOnce()) -> Vec<fileid_json::Value> {
        let (bytes, logger) = captured();
        fileid_log::subscriber::with_default(logger, emit);
        let text = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
        text.lines().map(|line| fileid_json::from_str(line).unwrap()).collect()
    }

    #[test]
    fn an_event_is_one_json_line_with_level_target_message_and_typed_fields() {
        let lines = logged(|| {
            fileid_log::warn!(count = 3_u64, ratio = 0.5, done = true, name = "a\"b", delta = -2_i64, "scan finished");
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
            fileid_log::error!(path = ?std::path::Path::new("/a/b"), shown = %7, error = &error as &dyn std::error::Error, "write failed");
        });
        assert_eq!(lines[0]["fields"]["path"], "\"/a/b\"");
        assert_eq!(lines[0]["fields"]["shown"], "7");
        assert_eq!(lines[0]["fields"]["error"], "disk gone");
    }

    #[test]
    fn newlines_in_a_message_stay_inside_one_line() {
        let lines = logged(|| fileid_log::info!("first\nsecond"));
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["fields"]["message"], "first\nsecond");
    }

    #[test]
    fn control_characters_and_non_finite_numbers_stay_valid_json() {
        let lines = logged(|| fileid_log::info!(text = "tab\there \u{1} \u{1f} \\ é", ratio = f64::NAN, big = 1e21, whole = 1.0, "bell \u{7}"));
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
                fileid_log::info!(text = text.as_str(), "m");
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
        fileid_log::subscriber::with_default(logger, || fileid_log::info!(a = 1_u64, "m"));
        let text = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
        assert!(text.starts_with("{\"timestamp\":\""));
        assert!(text.contains("\",\"level\":\"INFO\",\"fields\":{"));
        assert!(text.ends_with(&format!("}},\"target\":\"{}\"}}\n", module_path!())));
        let stamp = &text[14..text.find("\",\"level").unwrap()];
        assert_eq!(stamp.len(), 27);
        assert!(crate::util::civil_time::Timestamp::parse_rfc3339(stamp).is_some());
    }
}
