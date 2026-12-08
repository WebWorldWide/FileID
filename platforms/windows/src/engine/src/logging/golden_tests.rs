//! Lines captured from `tracing-subscriber` 0.3.23 (the `fmt` layer with ANSI off, and the engine's `JsonLines`
//! format on it) and `tracing-log` 0.2.0 before they were replaced, with each timestamp cut out and the test module's
//! target written as `golden`. The in-house subscriber must reproduce them byte for byte.

use std::sync::{Arc, Mutex};

use fileid_log::Level;
use fileid_log::level_filters::LevelFilter;

use super::{Filter, Logger, log_filter};

#[derive(Debug)]
struct Outer(std::io::Error);

impl std::fmt::Display for Outer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("outer \u{1b}failed")
    }
}

impl std::error::Error for Outer {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

fn emit() {
    fileid_log::trace!("trace level");
    fileid_log::debug!("debug level");
    fileid_log::info!("info level");
    fileid_log::warn!("warn level");
    fileid_log::error!("error level");
    fileid_log::warn!(count = 3_u64, ratio = 0.5, done = true, name = "a\"b", delta = -2_i64, "scan finished");
    let error = std::io::Error::other("disk gone");
    fileid_log::error!(path = ?std::path::Path::new("/a/b"), shown = %7, error = &error as &dyn std::error::Error, "write failed");
    let outer = Outer(std::io::Error::other("inner \"cause\""));
    fileid_log::error!(error = &outer as &dyn std::error::Error, "chain");
    fileid_log::info!("first\nsecond");
    fileid_log::info!(text = "tab\there \u{1} \u{1f} \\ é \u{1b}[31m \u{85} \u{7f}", ratio = f64::NAN, inf = f64::INFINITY, big = 1e21, whole = 1.0, small = 1e-7, "bell \u{7} esc \u{1b}[0m c1 \u{9b} del \u{7f}");
    fileid_log::info!(r#type = "raw", "raw ident");
    fileid_log::info!(a = 1_u64, b = "two");
    fileid_log::info!(message = "explicit message str", extra = 1_i64);
    fileid_log::info!(message = ?"debug message", extra = 2_i64);
    fileid_log::info!(target: "custom::target", "custom target");
    fileid_log::info!(file.path = "x/y", "dotted");
    fileid_log::info!(big = u128::MAX, neg = i128::MIN, "wide ints");
    fileid_log::info!(s = ?"q\"uote\n", opt = ?Some(3), "debug values");
    fileid_log::info!(empty = "", "");
    fileid_log::warn!("formatted {} {:?}", 42, "x\u{1b}");
    fileid_log::info!(late = 1_u64, "message then {}", "args");
    #[cfg(feature = "ml")]
    {
        use super::log_bridge::forward;
        forward(
            &log::Record::builder()
                .args(format_args!("from a dependency \u{1b}"))
                .level(log::Level::Warn)
                .target("tract_core::ops")
                .module_path_static(Some("tract_core::ops::mod"))
                .file_static(Some("src/ops/mod.rs"))
                .line(Some(42))
                .build(),
        );
        forward(&log::Record::builder().args(format_args!("bare record")).level(log::Level::Info).target("pdfium_render").build());
        forward(&log::Record::builder().args(format_args!("debug record")).level(log::Level::Debug).target("tract_linalg").build());
        forward(&log::Record::builder().args(format_args!("error record")).level(log::Level::Error).target("tract_core").build());
    }
}

/// The last `log_lines` lines come from bridged `log` records, which only exist when the bridge is built.
fn expected(lines: &[&str], log_lines: usize) -> Vec<String> {
    let kept = if cfg!(feature = "ml") { lines.len() } else { lines.len() - log_lines };
    lines[..kept].iter().map(|line| (*line).to_owned()).collect()
}

fn capture(logger: impl FnOnce(Box<dyn Fn(&[u8]) + Send + Sync>) -> Logger) -> String {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let sink = bytes.clone();
    let logger = logger(Box::new(move |line: &[u8]| sink.lock().unwrap().extend_from_slice(line)));
    fileid_log::subscriber::with_default(logger, emit);
    String::from_utf8(bytes.lock().unwrap().clone()).unwrap()
}

fn without_timestamps(text: &str, json: bool) -> Vec<String> {
    text.lines()
        .map(|line| {
            let line = if json {
                format!("{}{}", &line[..14], &line[14 + 27..])
            } else if line.len() > 27 && line.as_bytes()[4] == b'-' && line.as_bytes()[26] == b'Z' {
                line[27..].to_owned()
            } else {
                format!("<cont>{line}")
            };
            line.replace(module_path!(), "golden")
        })
        .collect()
}

#[test]
fn json_lines_match_the_captured_tracing_subscriber_output() {
    let text = capture(|sink| Logger::new(Filter::with_default(LevelFilter::TRACE)).json_lines(sink));
    for line in text.lines() {
        let stamp = &line[14..14 + 27];
        assert!(stamp.ends_with('Z') && crate::util::civil_time::Timestamp::parse_rfc3339(stamp).is_some(), "{line}");
    }
    assert_eq!(without_timestamps(&text, true), expected(JSON, 4));
}

#[test]
fn text_lines_match_the_captured_tracing_subscriber_output() {
    let text = capture(|sink| Logger::new(Filter::with_default(LevelFilter::TRACE)).text(sink, LevelFilter::TRACE, true));
    assert_eq!(without_timestamps(&text, false), expected(TEXT, 4));
    let bare = capture(|sink| Logger::new(Filter::with_default(LevelFilter::TRACE)).text(sink, LevelFilter::TRACE, false));
    assert_eq!(without_timestamps(&bare, false), expected(BARE, 4));
}

#[test]
fn the_engine_stderr_output_keeps_warnings_and_errors_the_filter_lets_through() {
    let text = capture(|sink| Logger::new(Filter::with_default(LevelFilter::INFO)).text(sink, LevelFilter::WARN, true));
    assert_eq!(without_timestamps(&text, false), expected(STDERR, 2));
}

#[test]
fn filter_specs_decide_like_tracing_subscriber_targets() {
    let targets = ["", "other", "fileid_engine", "fileid_engine::scan", "fileid_engine::scan::walk", "fileid_engineX", "tract_core", "x"];
    let levels = [Level::ERROR, Level::WARN, Level::INFO, Level::DEBUG, Level::TRACE];
    for (spec, parses, max, rows) in FILTERS {
        assert_eq!(Filter::parse(spec).is_some(), *parses, "{spec:?}");
        let filter = log_filter(Some(spec));
        assert_eq!(filter.max_level(), *max, "{spec:?}");
        for (target, row) in targets.iter().zip(rows) {
            let decided: String = levels.iter().map(|level| if filter.would_enable(target, level) { '1' } else { '0' }).collect();
            assert_eq!(&decided, row, "{spec:?} {target:?}");
        }
    }
}

#[test]
fn a_directive_that_names_fields_applies_only_to_events_carrying_them() {
    let lines = {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let sink = bytes.clone();
        let spec = format!("info,{}[{{a}}]=debug", module_path!());
        let logger = Logger::new(log_filter(Some(&spec))).text(move |line: &[u8]| sink.lock().unwrap().extend_from_slice(line), LevelFilter::TRACE, false);
        fileid_log::subscriber::with_default(logger, || {
            fileid_log::debug!(a = 1_u64, "kept");
            fileid_log::debug!(b = 1_u64, "dropped");
            fileid_log::trace!(a = 1_u64, "too verbose");
        });
        String::from_utf8(bytes.lock().unwrap().clone()).unwrap()
    };
    assert_eq!(without_timestamps(&lines, false), [" DEBUG kept a=1"]);
}

const FILTERS: &[(&str, bool, LevelFilter, [&str; 8])] = &[
    ("", true, LevelFilter::ERROR, ["10000", "10000", "10000", "10000", "10000", "10000", "10000", "10000"]),
    ("info", true, LevelFilter::INFO, ["11100", "11100", "11100", "11100", "11100", "11100", "11100", "11100"]),
    ("INFO", true, LevelFilter::INFO, ["11100", "11100", "11100", "11100", "11100", "11100", "11100", "11100"]),
    ("warn,fileid_engine::scan=debug", true, LevelFilter::DEBUG, ["11000", "11000", "11000", "11110", "11110", "11000", "11000", "11000"]),
    ("fileid=verbose", false, LevelFilter::INFO, ["11100", "11100", "11100", "11100", "11100", "11100", "11100", "11100"]),
    ("a=b=c", false, LevelFilter::INFO, ["11100", "11100", "11100", "11100", "11100", "11100", "11100", "11100"]),
    ("info,", true, LevelFilter::INFO, ["10000", "10000", "10000", "10000", "10000", "10000", "10000", "10000"]),
    (",", true, LevelFilter::ERROR, ["10000", "10000", "10000", "10000", "10000", "10000", "10000", "10000"]),
    ("trace,fileid_engine=off", true, LevelFilter::TRACE, ["11111", "11111", "00000", "00000", "00000", "00000", "11111", "11111"]),
    ("fileid_engine", true, LevelFilter::TRACE, ["00000", "00000", "11111", "11111", "11111", "11111", "00000", "00000"]),
    ("fileid_engine::scan", true, LevelFilter::TRACE, ["00000", "00000", "00000", "11111", "11111", "00000", "00000", "00000"]),
    ("3", true, LevelFilter::INFO, ["11100", "11100", "11100", "11100", "11100", "11100", "11100", "11100"]),
    ("0", true, LevelFilter::OFF, ["00000", "00000", "00000", "00000", "00000", "00000", "00000", "00000"]),
    ("9", true, LevelFilter::TRACE, ["00000", "00000", "00000", "00000", "00000", "00000", "00000", "00000"]),
    ("=debug", true, LevelFilter::DEBUG, ["11110", "11110", "11110", "11110", "11110", "11110", "11110", "11110"]),
    ("fileid_engine::scan=trace,fileid_engine=warn,error", true, LevelFilter::TRACE, ["10000", "10000", "11000", "11111", "11111", "11000", "10000", "10000"]),
    ("x[{a}]=trace", true, LevelFilter::TRACE, ["00000", "00000", "00000", "00000", "00000", "00000", "00000", "00000"]),
    ("x[{a=trace", false, LevelFilter::INFO, ["11100", "11100", "11100", "11100", "11100", "11100", "11100", "11100"]),
    ("info,warn", true, LevelFilter::INFO, ["11000", "11000", "11000", "11000", "11000", "11000", "11000", "11000"]),
    ("off", true, LevelFilter::OFF, ["00000", "00000", "00000", "00000", "00000", "00000", "00000", "00000"]),
    (" info", true, LevelFilter::TRACE, ["00000", "00000", "00000", "00000", "00000", "00000", "00000", "00000"]),
    ("fileid_engine=info,fileid_engine=debug", true, LevelFilter::DEBUG, ["00000", "00000", "11110", "11110", "11110", "11110", "00000", "00000"]),
    ("fileid_engine[{a}]=debug,info", true, LevelFilter::DEBUG, ["11100", "11100", "11100", "11100", "11100", "11100", "11100", "11100"]),
];

const JSON: &[&str] = &[
    "{\"timestamp\":\"\",\"level\":\"TRACE\",\"fields\":{\"message\":\"trace level\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"DEBUG\",\"fields\":{\"message\":\"debug level\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"info level\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"WARN\",\"fields\":{\"message\":\"warn level\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"ERROR\",\"fields\":{\"message\":\"error level\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"WARN\",\"fields\":{\"message\":\"scan finished\",\"count\":3,\"ratio\":0.5,\"done\":true,\"name\":\"a\\\"b\",\"delta\":-2},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"ERROR\",\"fields\":{\"message\":\"write failed\",\"path\":\"\\\"/a/b\\\"\",\"shown\":\"7\",\"error\":\"disk gone\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"ERROR\",\"fields\":{\"message\":\"chain\",\"error\":\"outer \\u001bfailed\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"first\\nsecond\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"bell \\u0007 esc \\u001b[0m c1 \u{9b} del \u{7f}\",\"text\":\"tab\\there \\u0001 \\u001f \\\\ é \\u001b[31m \u{85} \u{7f}\",\"ratio\":null,\"inf\":null,\"big\":1e21,\"whole\":1.0,\"small\":1e-7},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"raw ident\",\"type\":\"raw\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"a\":1,\"b\":\"two\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"explicit message str\",\"extra\":1},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"\\\"debug message\\\"\",\"extra\":2},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"custom target\"},\"target\":\"custom::target\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"dotted\",\"file.path\":\"x/y\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"wide ints\",\"big\":\"340282366920938463463374607431768211455\",\"neg\":\"-170141183460469231731687303715884105728\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"debug values\",\"s\":\"\\\"q\\\\\\\"uote\\\\n\\\"\",\"opt\":\"Some(3)\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"\",\"empty\":\"\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"WARN\",\"fields\":{\"message\":\"formatted 42 \\\"x\\\\u{1b}\\\"\"},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"message then args\",\"late\":1},\"target\":\"golden\"}",
    "{\"timestamp\":\"\",\"level\":\"WARN\",\"fields\":{\"message\":\"from a dependency \\u001b\",\"log.target\":\"tract_core::ops\",\"log.module_path\":\"tract_core::ops::mod\",\"log.file\":\"src/ops/mod.rs\",\"log.line\":42},\"target\":\"tract_core::ops\"}",
    "{\"timestamp\":\"\",\"level\":\"INFO\",\"fields\":{\"message\":\"bare record\",\"log.target\":\"pdfium_render\"},\"target\":\"pdfium_render\"}",
    "{\"timestamp\":\"\",\"level\":\"DEBUG\",\"fields\":{\"message\":\"debug record\",\"log.target\":\"tract_linalg\"},\"target\":\"tract_linalg\"}",
    "{\"timestamp\":\"\",\"level\":\"ERROR\",\"fields\":{\"message\":\"error record\",\"log.target\":\"tract_core\"},\"target\":\"tract_core\"}",
];

const TEXT: &[&str] = &[
    " TRACE golden: trace level",
    " DEBUG golden: debug level",
    "  INFO golden: info level",
    "  WARN golden: warn level",
    " ERROR golden: error level",
    "  WARN golden: scan finished count=3 ratio=0.5 done=true name=\"a\\\"b\" delta=-2",
    " ERROR golden: write failed path=\"/a/b\" shown=7 error=disk gone",
    " ERROR golden: chain error=outer \\x1bfailed error.sources=[inner \"cause\"]",
    "  INFO golden: first",
    "<cont>second",
    "  INFO golden: bell \\x07 esc \\x1b[0m c1 \\u{9b} del \\x7f text=\"tab\\there \\u{1} \\u{1f} \\\\ é \\u{1b}[31m \\u{85} \\u{7f}\" ratio=NaN inf=inf big=1e21 whole=1.0 small=1e-7",
    "  INFO golden: raw ident type=\"raw\"",
    "  INFO golden: a=1 b=\"two\"",
    "  INFO golden: explicit message str extra=1",
    "  INFO golden: \"debug message\" extra=2",
    "  INFO custom::target: custom target",
    "  INFO golden: dotted file.path=\"x/y\"",
    "  INFO golden: wide ints big=340282366920938463463374607431768211455 neg=-170141183460469231731687303715884105728",
    "  INFO golden: debug values s=\"q\\\"uote\\n\" opt=Some(3)",
    "  INFO golden:  empty=\"\"",
    "  WARN golden: formatted 42 \"x\\u{1b}\"",
    "  INFO golden: message then args late=1",
    "  WARN tract_core::ops: from a dependency \\x1b",
    "  INFO pdfium_render: bare record",
    " DEBUG tract_linalg: debug record",
    " ERROR tract_core: error record",
];

const BARE: &[&str] = &[
    " TRACE trace level",
    " DEBUG debug level",
    "  INFO info level",
    "  WARN warn level",
    " ERROR error level",
    "  WARN scan finished count=3 ratio=0.5 done=true name=\"a\\\"b\" delta=-2",
    " ERROR write failed path=\"/a/b\" shown=7 error=disk gone",
    " ERROR chain error=outer \\x1bfailed error.sources=[inner \"cause\"]",
    "  INFO first",
    "<cont>second",
    "  INFO bell \\x07 esc \\x1b[0m c1 \\u{9b} del \\x7f text=\"tab\\there \\u{1} \\u{1f} \\\\ é \\u{1b}[31m \\u{85} \\u{7f}\" ratio=NaN inf=inf big=1e21 whole=1.0 small=1e-7",
    "  INFO raw ident type=\"raw\"",
    "  INFO a=1 b=\"two\"",
    "  INFO explicit message str extra=1",
    "  INFO \"debug message\" extra=2",
    "  INFO custom target",
    "  INFO dotted file.path=\"x/y\"",
    "  INFO wide ints big=340282366920938463463374607431768211455 neg=-170141183460469231731687303715884105728",
    "  INFO debug values s=\"q\\\"uote\\n\" opt=Some(3)",
    "  INFO  empty=\"\"",
    "  WARN formatted 42 \"x\\u{1b}\"",
    "  INFO message then args late=1",
    "  WARN from a dependency \\x1b",
    "  INFO bare record",
    " DEBUG debug record",
    " ERROR error record",
];

const STDERR: &[&str] = &[
    "  WARN golden: warn level",
    " ERROR golden: error level",
    "  WARN golden: scan finished count=3 ratio=0.5 done=true name=\"a\\\"b\" delta=-2",
    " ERROR golden: write failed path=\"/a/b\" shown=7 error=disk gone",
    " ERROR golden: chain error=outer \\x1bfailed error.sources=[inner \"cause\"]",
    "  WARN golden: formatted 42 \"x\\u{1b}\"",
    "  WARN tract_core::ops: from a dependency \\x1b",
    " ERROR tract_core: error record",
];
