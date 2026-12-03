use bench_util::{load_average, quantile, record};
use chrono::{DateTime, FixedOffset, Local, NaiveDateTime, SecondsFormat, TimeZone, Utc};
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
    record!("impl" => "chrono", "case" => name, "mops_s" => quantile(&rates, 0.5), "runs" => rates.len(), "load_start" => load, "load_end" => load_average());
}

fn main() {
    let load = load_average();
    let instants = instants();
    let utc = |seconds: i64, nanos: u32| DateTime::<Utc>::from_timestamp(seconds, nanos).unwrap();
    let stamps: Vec<String> = instants.iter().map(|&(seconds, nanos)| utc(seconds, nanos).to_rfc3339_opts(SecondsFormat::AutoSi, true)).collect();
    let exif: Vec<String> = instants.iter().map(|&(seconds, _)| utc(seconds, 0).format("%Y:%m:%d %H:%M:%S").to_string()).collect();
    let central = FixedOffset::west_opt(5 * 3600).unwrap();
    let naive = |text: &str| NaiveDateTime::parse_from_str(text, "%Y:%m:%d %H:%M:%S").ok();
    measure("rfc3339_format", 200, || instants.iter().map(|&(seconds, nanos)| black_box(utc(seconds, nanos).to_rfc3339_opts(SecondsFormat::AutoSi, true)).len()).count(), load);
    measure("rfc3339_parse", 200, || stamps.iter().filter_map(|text| DateTime::parse_from_rfc3339(black_box(text)).ok()).count(), load);
    measure("local_date", 50, || instants.iter().filter_map(|&(seconds, _)| Local.timestamp_opt(black_box(seconds), 0).single().map(|time| time.format("%Y-%m-%d").to_string())).count(), load);
    measure("exif_local", 50, || exif.iter().filter_map(|text| Local.from_local_datetime(&naive(black_box(text))?).latest().map(|time| time.timestamp())).count(), load);
    measure("exif_offset", 200, || exif.iter().filter_map(|text| central.from_local_datetime(&naive(black_box(text))?).single().map(|time| time.timestamp())).count(), load);
}
