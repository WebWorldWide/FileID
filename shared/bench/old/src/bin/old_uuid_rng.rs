//! Not the uuid crate, which is not in the offline registry cache: the operating-system random call that uuid 1.29.3
//! resolved to in the engine's last lockfile with it (getrandom 0.4.2, `getentropy` on macOS), plus the version and
//! variant bits, timed the same way as `uuid_cases.rs` times `v4`.

use bench_util::{load_average, quantile, record};
use std::hint::black_box;
use std::time::Instant;

const COUNT: usize = 200_000;
const BATCHES: usize = 11;

fn v4() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("getrandom");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn main() {
    let load = load_average();
    let work = || {
        (0..COUNT)
            .map(|_| v4())
            .fold(0usize, |acc, id| acc ^ usize::from(black_box(id)[0]))
    };
    black_box(work());
    let mut times = Vec::with_capacity(BATCHES);
    for _ in 0..BATCHES {
        let start = Instant::now();
        black_box(work());
        times.push(start.elapsed().as_secs_f64() * 1e9 / COUNT as f64);
    }
    record!("impl" => "getrandom-0.4.2-proxy", "case" => "v4", "ns_per_op" => quantile(&times, 0.5), "ops" => COUNT,
        "runs" => BATCHES, "load_start" => load, "load_end" => load_average());
}
