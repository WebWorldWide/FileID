//! The in-house `fileid-log` subscriber: one filter in front of a few outputs, each with its own format and maximum
//! level. An event is formatted once per output into a reused per-thread buffer and handed to the output's writer as
//! one line. Spans are not tracked.

use std::any::Any;
use std::cell::RefCell;
use std::io::Write as _;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) use fileid_log::Fields;
use fileid_log::{Level, LevelFilter};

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
}

impl Logger {
    pub fn new(filter: Filter) -> Self {
        Self { filter, outputs: Vec::new() }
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

impl fileid_log::Subscriber for Logger {
    fn max_level(&self) -> LevelFilter {
        Logger::max_level(self)
    }

    fn accepts(&self, target: &str, level: Level, field_names: &[&str]) -> bool {
        self.accepts_record(target, level, field_names)
    }

    fn emit(&self, level: Level, target: &str, record: &dyn Fn(&mut dyn Fields)) {
        Logger::emit(self, level, target, record);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
