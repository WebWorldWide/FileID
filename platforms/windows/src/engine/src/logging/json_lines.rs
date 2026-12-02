//! One JSON object per event: `{"timestamp","level","fields":{"message",...},"target"}`.

use std::fmt;

use serde_json::{Map, Value};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_log::NormalizeEvent;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

pub(crate) struct JsonLines;

impl<S, N> FormatEvent<S, N> for JsonLines
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(&self, _: &FmtContext<'_, S, N>, mut writer: Writer<'_>, event: &Event<'_>) -> fmt::Result {
        let mut fields = FieldMap::default();
        event.record(&mut fields);
        let normalized = event.normalized_metadata();
        let metadata = normalized.as_ref().unwrap_or_else(|| event.metadata());
        let mut line = Map::new();
        line.insert("timestamp".into(), chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true).into());
        line.insert("level".into(), metadata.level().as_str().into());
        line.insert("fields".into(), Value::Object(fields.0));
        line.insert("target".into(), metadata.target().into());
        writeln!(writer, "{}", Value::Object(line))
    }
}

#[derive(Default)]
struct FieldMap(Map<String, Value>);

impl Visit for FieldMap {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0.insert(field.name().into(), format!("{value:?}").into());
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name().into(), value.into());
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.0.insert(field.name().into(), value.to_string().into());
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::fmt::MakeWriter;

    use super::JsonLines;

    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl MakeWriter<'_> for Captured {
        type Writer = Captured;

        fn make_writer(&self) -> Captured {
            self.clone()
        }
    }

    fn logged(emit: impl FnOnce()) -> Vec<serde_json::Value> {
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt().event_format(JsonLines).with_writer(captured.clone()).finish();
        tracing::subscriber::with_default(subscriber, emit);
        let text = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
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
    fn a_log_crate_record_keeps_its_own_target_and_message() {
        use tracing_log::log;
        let lines = logged(|| {
            let record = log::Record::builder()
                .args(format_args!("from a dependency"))
                .level(log::Level::Warn)
                .target("tract_core::ops")
                .build();
            tracing_log::format_trace(&record).unwrap();
        });
        assert_eq!(lines[0]["target"], "tract_core::ops");
        assert_eq!(lines[0]["level"], "WARN");
        assert_eq!(lines[0]["fields"]["message"], "from a dependency");
    }

    #[test]
    fn newlines_in_a_message_stay_inside_one_line() {
        let lines = logged(|| tracing::info!("first\nsecond"));
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["fields"]["message"], "first\nsecond");
    }
}
