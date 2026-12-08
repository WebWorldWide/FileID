#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/logging/filter.rs"]
mod filter;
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
#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/logging/subscriber.rs"]
mod subscriber;
#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/logging/text.rs"]
mod text;

use bench_util::logbench;
use fileid_log::level_filters::LevelFilter;
use std::path::Path;

fn main() {
    let args = bench_util::args();
    let dir = Path::new(&args[0]);
    let (threads, per_thread): (usize, usize) = (args[1].parse().unwrap(), args[2].parse().unwrap());
    let rate: u64 = args.get(3).map_or(0, |v| v.parse().unwrap());
    std::fs::create_dir_all(dir).unwrap();
    let load = bench_util::load_average();
    let writer = rolling::DailyLog::open(dir, "engine.jsonl", 14).unwrap();
    let logger = subscriber::Logger::new(filter::Filter::with_default(LevelFilter::INFO)).json_lines(writer);
    fileid_log::subscriber::set_global_default(logger).unwrap();
    let path = "/Users/example/Pictures/2024/holiday/IMG_20240612_153012.heic".to_owned();
    let outcome = logbench::drive(dir, threads, per_thread, rate, move |thread, sequence| {
        fileid_log::info!(thread = thread as u64, seq = sequence as u64, path = path.as_str(), size = 48_213u64, "scanned file");
    });
    logbench::report(rate, "in-house", threads, &outcome, load);
}
