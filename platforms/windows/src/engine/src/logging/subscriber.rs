//! The `tracing` subscriber: one filter in front of a few outputs, each with its own format and maximum level. An
//! event is formatted once per output into a reused per-thread buffer and handed to the output's writer as one line.
//! Spans are not tracked; no code here or in the dependencies opens one.

use std::cell::RefCell;
use std::fmt;
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata};

use super::filter::Filter;
use super::{json_lines, text};

/// Where formatted lines go. A failed write is dropped; logging never stops the caller.
pub trait LineWriter: Send + Sync + 'static {
    fn write_line(&self, line: &[u8]);
}

impl<F: Fn(&[u8]) + Send + Sync + 'static> LineWriter for F {
    fn write_line(&self, line: &[u8]) {
        self(line);
    }
}

pub struct Stdout;

impl LineWriter for Stdout {
    fn write_line(&self, line: &[u8]) {
        let _ = std::io::stdout().write_all(line);
    }
}

pub struct Stderr;

impl LineWriter for Stderr {
    fn write_line(&self, line: &[u8]) {
        let _ = std::io::stderr().write_all(line);
    }
}

/// A field visitor keyed by name, so an event and a bridged `log` record feed the formats the same way. Anything not
/// overridden is recorded through its `Debug` form, as `tracing::field::Visit` does.
pub(crate) trait Fields {
    fn debug(&mut self, name: &str, value: &dyn fmt::Debug);

    fn str(&mut self, name: &str, value: &str) {
        self.debug(name, &value);
    }

    fn i64(&mut self, name: &str, value: i64) {
        self.debug(name, &value);
    }

    fn u64(&mut self, name: &str, value: u64) {
        self.debug(name, &value);
    }

    fn bool(&mut self, name: &str, value: bool) {
        self.debug(name, &value);
    }

    fn f64(&mut self, name: &str, value: f64) {
        self.debug(name, &value);
    }

    fn error(&mut self, name: &str, value: &(dyn std::error::Error + 'static)) {
        self.debug(name, &format_args!("{value}"));
    }
}

struct ByName<'a>(&'a mut dyn Fields);

impl Visit for ByName<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0.debug(field.name(), value);
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.str(field.name(), value);
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.i64(field.name(), value);
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.u64(field.name(), value);
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.bool(field.name(), value);
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.f64(field.name(), value);
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.0.error(field.name(), value);
    }
}

enum Format {
    JsonLines,
    Text { target: bool },
}

struct Output {
    format: Format,
    max_level: LevelFilter,
    writer: Box<dyn LineWriter>,
}

pub struct Logger {
    filter: Filter,
    outputs: Vec<Output>,
    next_span: AtomicU64,
}

impl Logger {
    pub fn new(filter: Filter) -> Self {
        Self { filter, outputs: Vec::new(), next_span: AtomicU64::new(1) }
    }

    /// `{"timestamp","level","fields":{...},"target"}` per event.
    pub fn json_lines(mut self, writer: impl LineWriter) -> Self {
        self.outputs.push(Output { format: Format::JsonLines, max_level: LevelFilter::TRACE, writer: Box::new(writer) });
        self
    }

    /// `<timestamp> <LEVEL> [<target>: ]<message> <field>=<value>...` per event, for events at `max_level` or above.
    pub fn text(mut self, writer: impl LineWriter, max_level: LevelFilter, show_target: bool) -> Self {
        self.outputs.push(Output { format: Format::Text { target: show_target }, max_level, writer: Box::new(writer) });
        self
    }

    pub fn max_level(&self) -> LevelFilter {
        let widest = self.outputs.iter().map(|output| output.max_level).max().unwrap_or(LevelFilter::OFF);
        self.filter.max_level().min(widest)
    }

    fn accepts(&self, target: &str, level: Level, has_field: &dyn Fn(&str) -> bool) -> bool {
        self.outputs.iter().any(|output| output.max_level >= level) && self.filter.enabled(target, level, has_field)
    }

    pub(crate) fn accepts_record(&self, target: &str, level: Level, field_names: &[&str]) -> bool {
        self.accepts(target, level, &|name| field_names.contains(&name))
    }

    pub(crate) fn emit(&self, level: Level, target: &str, record: &dyn Fn(&mut dyn Fields)) {
        thread_local! {
            static BUFFER: RefCell<String> = const { RefCell::new(String::new()) };
        }
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        BUFFER.with(|buffer| match buffer.try_borrow_mut() {
            Ok(mut buffer) => self.write_all(&mut buffer, since_epoch, level, target, record),
            Err(_) => self.write_all(&mut String::new(), since_epoch, level, target, record),
        });
    }

    fn write_all(&self, buffer: &mut String, since_epoch: Duration, level: Level, target: &str, record: &dyn Fn(&mut dyn Fields)) {
        for output in self.outputs.iter().filter(|output| output.max_level >= level) {
            buffer.clear();
            let formatted = match output.format {
                Format::JsonLines => json_lines::write_line(buffer, since_epoch, level, target, record),
                Format::Text { target: shown } => text::write_line(buffer, since_epoch, level, shown.then_some(target), record),
            };
            if formatted.is_ok() {
                output.writer.write_line(buffer.as_bytes());
            }
        }
        buffer.clear();
    }
}

impl tracing::Subscriber for Logger {
    fn register_callsite(&self, metadata: &'static Metadata<'static>) -> Interest {
        if self.enabled(metadata) { Interest::always() } else { Interest::never() }
    }

    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event() && self.accepts(metadata.target(), *metadata.level(), &|name| metadata.fields().field(name).is_some())
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(self.max_level())
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(self.next_span.fetch_add(1, Ordering::Relaxed))
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let metadata = event.metadata();
        self.emit(*metadata.level(), metadata.target(), &|fields| event.record(&mut ByName(fields)));
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}
