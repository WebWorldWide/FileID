#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/util/civil_time.rs"]
mod civil_time;
mod util {
    pub(crate) use super::civil_time;
}
#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/logging/json_lines.rs"]
mod json_lines;
#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/logging/rolling.rs"]
mod rolling;

use bench_util::logbench;
use std::path::Path;
use tracing_subscriber::{filter::{LevelFilter, Targets}, fmt, prelude::*};

fn main() {
    let args = bench_util::args();
    let dir = Path::new(&args[0]);
    let (threads, per_thread): (usize, usize) = (args[1].parse().unwrap(), args[2].parse().unwrap());
    let rate: u64 = args.get(3).map_or(0, |v| v.parse().unwrap());
    std::fs::create_dir_all(dir).unwrap();
    let load = bench_util::load_average();
    let writer = rolling::DailyLog::open(dir, "engine.jsonl", 14).unwrap();
    tracing_subscriber::registry()
        .with(Targets::new().with_default(LevelFilter::INFO))
        .with(fmt::layer().event_format(json_lines::JsonLines).with_writer(writer))
        .init();
    let path = "/Users/example/Pictures/2024/holiday/IMG_20240612_153012.heic".to_owned();
    let outcome = logbench::drive(dir, threads, per_thread, rate, move |thread, sequence| {
        tracing::info!(thread = thread as u64, seq = sequence as u64, path = path.as_str(), size = 48_213u64, "scanned file");
    });
    logbench::report(rate, "in-house", threads, &outcome, load);
}
