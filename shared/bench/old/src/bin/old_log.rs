use bench_util::logbench;
use std::path::Path;
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

fn main() {
    let args = bench_util::args();
    let dir = Path::new(&args[0]);
    let (threads, per_thread): (usize, usize) = (args[1].parse().unwrap(), args[2].parse().unwrap());
    let rate: u64 = args.get(3).map_or(0, |v| v.parse().unwrap());
    std::fs::create_dir_all(dir).unwrap();
    let load = bench_util::load_average();
    let appender = tracing_appender::rolling::RollingFileAppender::builder()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("engine.jsonl")
        .max_log_files(14)
        .build(dir)
        .unwrap();
    let (writer, _guard) = tracing_appender::non_blocking(appender);
    tracing_subscriber::registry()
        .with(EnvFilter::new("info"))
        .with(fmt::layer().json().with_writer(writer).with_target(true).with_current_span(false))
        .init();
    let path = "/Users/example/Pictures/2024/holiday/IMG_20240612_153012.heic".to_owned();
    let outcome = logbench::drive(dir, threads, per_thread, rate, move |thread, sequence| {
        tracing::info!(thread = thread as u64, seq = sequence as u64, path = path.as_str(), size = 48_213u64, "scanned file");
    });
    logbench::report(rate, "tracing-appender", threads, &outcome, load);
}
