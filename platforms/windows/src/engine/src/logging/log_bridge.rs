//! Forwards `log` records from dependencies (tract, pdfium-render) to the current `Logger`, keeping the record's own
//! level and target and the `log.*` fields `tracing-log` used to add.

use tracing::Level;
use tracing::level_filters::LevelFilter;

use super::subscriber::Logger;

const FIELDS: [&str; 5] = ["message", "log.target", "log.module_path", "log.file", "log.line"];

struct Bridge;

static BRIDGE: Bridge = Bridge;

pub(super) fn install(max_level: LevelFilter) {
    if log::set_logger(&BRIDGE).is_ok() {
        log::set_max_level(match max_level.into_level() {
            None => log::LevelFilter::Off,
            Some(Level::ERROR) => log::LevelFilter::Error,
            Some(Level::WARN) => log::LevelFilter::Warn,
            Some(Level::INFO) => log::LevelFilter::Info,
            Some(Level::DEBUG) => log::LevelFilter::Debug,
            Some(_) => log::LevelFilter::Trace,
        });
    }
}

fn level(level: log::Level) -> Level {
    match level {
        log::Level::Error => Level::ERROR,
        log::Level::Warn => Level::WARN,
        log::Level::Info => Level::INFO,
        log::Level::Debug => Level::DEBUG,
        log::Level::Trace => Level::TRACE,
    }
}

impl log::Log for Bridge {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        tracing::dispatcher::get_default(|dispatch| {
            dispatch.downcast_ref::<Logger>().is_some_and(|logger| logger.accepts_record(metadata.target(), level(metadata.level()), &FIELDS))
        })
    }

    fn log(&self, record: &log::Record<'_>) {
        forward(record);
    }

    fn flush(&self) {}
}

pub(super) fn forward(record: &log::Record<'_>) {
    tracing::dispatcher::get_default(|dispatch| {
        let Some(logger) = dispatch.downcast_ref::<Logger>() else { return };
        let level = level(record.level());
        if !logger.accepts_record(record.target(), level, &FIELDS) {
            return;
        }
        logger.emit(level, record.target(), &|fields| {
            fields.debug("message", record.args());
            fields.str("log.target", record.target());
            if let Some(module) = record.module_path() {
                fields.str("log.module_path", module);
            }
            if let Some(file) = record.file() {
                fields.str("log.file", file);
            }
            if let Some(line) = record.line() {
                fields.u64("log.line", u64::from(line));
            }
        });
    });
}
