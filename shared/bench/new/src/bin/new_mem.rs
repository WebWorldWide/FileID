#[allow(dead_code)]
mod platform {
    include!(concat!(env!("OUT_DIR"), "/mem.rs"));
}

use bench_util::{load_average, quantile, record};
use std::hint::black_box;
use std::time::Instant;

fn per_call_ns(calls: usize, mut work: impl FnMut()) -> f64 {
    let mut samples = Vec::new();
    for _ in 0..11 {
        let start = Instant::now();
        for _ in 0..calls {
            work();
        }
        samples.push(start.elapsed().as_secs_f64() * 1e9 / calls as f64);
    }
    quantile(&samples, 0.5)
}

fn main() {
    let pid = std::process::id();
    let load = load_average();
    let total = per_call_ns(20_000, || {
        black_box(platform::mem::total_bytes());
    });
    let available = per_call_ns(20_000, || {
        black_box(platform::mem::available_bytes());
    });
    let resident = per_call_ns(20_000, || {
        black_box(platform::mem::resident_bytes(black_box(pid)));
    });
    record!("impl" => "in-house", "total_ns" => total, "available_ns" => available, "process_rss_ns" => resident,
        "total_value" => platform::mem::total_bytes().unwrap_or(0), "available_value" => platform::mem::available_bytes().unwrap_or(0),
        "rss_value" => platform::mem::resident_bytes(pid).unwrap_or(0), "load_start" => load, "load_end" => load_average());
}
