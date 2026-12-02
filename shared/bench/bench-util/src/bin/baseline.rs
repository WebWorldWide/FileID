//! The scaffolding every benchmark binary shares, with no component under test, so a binary's size above this one is
//! the component's contribution.

use bench_util::{load_average, peak_rss_bytes, quantile, record};
use std::time::Instant;

fn main() {
    let start = Instant::now();
    let samples: Vec<f64> = bench_util::args().iter().filter_map(|a| a.parse().ok()).collect();
    record!("impl" => "baseline", "median" => quantile(&samples, 0.5), "seconds" => start.elapsed().as_secs_f64(),
        "peak_rss_bytes" => peak_rss_bytes(), "load_end" => load_average());
}
