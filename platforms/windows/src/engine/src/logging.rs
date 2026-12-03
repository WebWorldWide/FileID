//! Tracing subscriber + panic hook; both must be installed before any log call site fires.

use anyhow::{Context, Result};
use tracing::level_filters::LevelFilter;

mod filter;
#[cfg(test)]
mod golden_tests;
mod json_lines;
#[cfg(any(feature = "ml", feature = "pdf-analyze"))]
mod log_bridge;
mod rolling;
mod subscriber;
mod text;

pub use filter::Filter;
pub use subscriber::{LineWriter, Logger, Stderr, Stdout};

use crate::paths;

/// Daily rolling JSON file in `%LOCALAPPDATA%/FileID/logs/` plus a stderr output for warnings and errors. Local-only;
/// PII redaction happens at call sites. A log that can't be written (full disk, read-only or missing folder) never
/// stops the engine: it keeps running with the stderr output alone.
pub(crate) fn init() -> Result<()> {
    let mut logger = Logger::new(log_filter(std::env::var("FILEID_LOG").ok().as_deref()));
    match open_log_writer() {
        Ok(file_writer) => logger = logger.json_lines(file_writer),
        Err(error) => note_stderr(format_args!("FileIDEngine: no log file ({error:#}); logging to stderr only")),
    }
    install(logger.text(Stderr, LevelFilter::WARN, true)).context("installing the logger")
}

/// Makes `logger` the process-wide subscriber and, when a dependency logs through the `log` crate, routes those records
/// to it as well.
pub fn install(logger: Logger) -> Result<(), tracing::subscriber::SetGlobalDefaultError> {
    #[cfg(any(feature = "ml", feature = "pdf-analyze"))]
    let max_level = logger.max_level();
    tracing::subscriber::set_global_default(logger)?;
    #[cfg(any(feature = "ml", feature = "pdf-analyze"))]
    log_bridge::install(max_level);
    Ok(())
}

/// Parses a `target=level,...` list (a bare level sets the default); a missing or unparsable spec means `info`.
pub fn log_filter(spec: Option<&str>) -> Filter {
    spec.and_then(Filter::parse).unwrap_or_else(|| Filter::with_default(LevelFilter::INFO))
}

const LOG_DAYS_KEPT: usize = 14;

fn open_log_writer() -> Result<rolling::DailyLog> {
    open_log_writer_in(&paths::logs_dir().context("resolving logs dir")?)
}

fn open_log_writer_in(logs_dir: &std::path::Path) -> Result<rolling::DailyLog> {
    crate::util::read_only::require_writable(logs_dir)?;
    std::fs::create_dir_all(logs_dir).context("creating logs dir")?;
    rolling::DailyLog::open(logs_dir, "engine.jsonl", LOG_DAYS_KEPT).context("opening the log file")
}

/// Writes one line to stderr and ignores a failure. `eprintln!` panics when stderr is closed or its disk is full, and
/// a note about the log must never take the engine down.
pub(crate) fn note_stderr(message: std::fmt::Arguments<'_>) {
    use std::io::Write as _;
    let _ = writeln!(std::io::stderr(), "{message}");
}

/// Without it a panic crashes the engine silently (the C# app sees a broken pipe with no traceable cause); unwinding is
/// unchanged, it just logs file:line + backtrace first.
pub(crate) fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "(unknown location)".to_string());
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".to_string());
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(
            location = %location,
            message = %message,
            backtrace = %backtrace,
            "engine panic"
        );
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_filter_reads_a_default_level_and_per_target_levels() {
        use tracing::Level;
        let filter = log_filter(Some("warn,fileid_engine::scan=debug"));
        assert!(filter.would_enable("other", &Level::WARN));
        assert!(!filter.would_enable("other", &Level::INFO));
        assert!(filter.would_enable("fileid_engine::scan::walk", &Level::DEBUG));
        assert!(!filter.would_enable("fileid_engine::scan::walk", &Level::TRACE));
    }

    #[test]
    fn a_missing_or_malformed_log_filter_means_info() {
        use tracing::Level;
        for spec in [None, Some("fileid=verbose"), Some("a=b=c")] {
            let filter = log_filter(spec);
            assert!(filter.would_enable("any", &Level::INFO), "{spec:?}");
            assert!(!filter.would_enable("any", &Level::DEBUG), "{spec:?}");
        }
    }

    #[test]
    fn a_log_folder_that_cannot_be_created_is_an_error_not_a_panic() {
        let dir = std::env::temp_dir().join(format!("fileid-log-blocked-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let blocker = dir.join("not-a-folder");
        std::fs::write(&blocker, b"file").unwrap();
        assert!(open_log_writer_in(&blocker.join("logs")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_daily_logs_are_pruned_to_the_retention_window() {
        let dir = std::env::temp_dir().join(format!("fileid-log-prune-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for day in 1..=20 {
            std::fs::write(dir.join(format!("engine.jsonl.2020-01-{day:02}")), b"x").unwrap();
        }
        std::fs::write(dir.join("engine-stderr.log"), b"keep").unwrap();
        assert!(open_log_writer_in(&dir).is_ok());
        let names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        let daily = names.iter().filter(|name| name.starts_with("engine.jsonl")).count();
        assert!(daily <= LOG_DAYS_KEPT, "{daily} daily logs remain: {names:?}");
        assert!(names.contains(&"engine-stderr.log".to_owned()));
        assert!(names.contains(&"engine.jsonl.2020-01-20".to_owned()));
        assert!(!names.contains(&"engine.jsonl.2020-01-01".to_owned()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_writable_log_folder_opens() {
        let dir = std::env::temp_dir().join(format!("fileid-log-open-{}", crate::util::uuid::Uuid::new_v4()));
        assert!(open_log_writer_in(&dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Re-runs this test in a child whose stderr is a pipe nobody reads: `eprintln!` panics there, `note_stderr` does not.
    #[cfg(unix)]
    #[test]
    fn a_closed_stderr_never_takes_the_process_down() {
        use std::process::{Command, Stdio};
        const HELPER: &str = "FILEID_TEST_CLOSED_STDERR_HELPER";
        if let Some(mode) = std::env::var_os(HELPER) {
            std::thread::sleep(std::time::Duration::from_millis(400));
            if mode == "eprintln" {
                eprintln!("noted");
            } else {
                note_stderr(format_args!("noted"));
            }
            return;
        }
        let run = |mode: &str| {
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "logging::tests::a_closed_stderr_never_takes_the_process_down", "--nocapture"])
                .env(HELPER, mode)
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            drop(child.stderr.take());
            child.wait().unwrap()
        };
        assert!(!run("eprintln").success(), "control: eprintln! on a closed stderr panics");
        assert!(run("note").success(), "note_stderr ignores the failed write");
    }
}
