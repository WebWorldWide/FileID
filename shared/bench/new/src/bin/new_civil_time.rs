#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/util/civil_time.rs"]
mod civil_time;

use bench_util::{load_average, quantile, record};
use civil_time::{DateTime, FixedOffset, Local, Timestamp};
use std::hint::black_box;
use std::time::Instant;

const COUNT: usize = 4096;

fn instants() -> Vec<(i64, u32)> {
    (0..COUNT as u64).map(|i| (946_684_800 + (i.wrapping_mul(2_654_435_761) % 1_000_000_000) as i64, (i * 7919 % 1_000_000) as u32 * 1000)).collect()
}

fn measure(name: &str, repeats: usize, mut work: impl FnMut() -> usize, load: f64) {
    let mut rates = Vec::new();
    for _ in 0..11 {
        let start = Instant::now();
        let mut done = 0;
        for _ in 0..repeats {
            done += black_box(work());
        }
        rates.push(done as f64 / start.elapsed().as_secs_f64() / 1e6);
    }
    record!("impl" => "in-house", "case" => name, "mops_s" => quantile(&rates, 0.5), "runs" => rates.len(), "load_start" => load, "load_end" => load_average());
}

fn main() {
    let load = load_average();
    let instants = instants();
    let stamps: Vec<String> = instants.iter().map(|&(seconds, nanos)| Timestamp::from_unix(seconds, nanos).unwrap().to_string()).collect();
    let exif: Vec<String> = instants
        .iter()
        .map(|&(seconds, _)| {
            let wall = DateTime::from_unix(seconds).unwrap();
            let date = wall.date();
            format!("{}:{:02}:{:02} {:02}:{:02}:{:02}", date.year(), date.month(), date.day(), wall.hour(), wall.minute(), wall.second())
        })
        .collect();
    let central = FixedOffset::west(5 * 3600).unwrap();
    measure("rfc3339_format", 200, || instants.iter().map(|&(seconds, nanos)| black_box(Timestamp::from_unix(seconds, nanos).unwrap().to_string()).len()).count(), load);
    measure("rfc3339_parse", 200, || stamps.iter().filter_map(|text| Timestamp::parse_rfc3339(black_box(text))).count(), load);
    measure("local_date", 50, || instants.iter().filter_map(|&(seconds, _)| civil_time::wall_time(&Local, black_box(seconds)).map(|wall| wall.date().to_string())).count(), load);
    measure("exif_local", 50, || exif.iter().filter_map(|text| civil_time::unix_from_wall(&Local, DateTime::parse_exif(black_box(text))?).latest()).count(), load);
    measure("exif_offset", 200, || exif.iter().filter_map(|text| civil_time::unix_from_wall(&central, DateTime::parse_exif(black_box(text))?).single()).count(), load);
}
