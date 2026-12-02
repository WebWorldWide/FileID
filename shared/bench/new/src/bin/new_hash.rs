use bench_util::{load_average, quantile, record};
#[path = "../../../../../platforms/windows/src/engine/src/util/sha256.rs"]
mod sha256;
use sha256::Sha256;
use std::hint::black_box;
use std::time::Instant;

fn main() {
    let load = load_average();
    for (name, size, repeats, chunk) in [("1mib", 1usize << 20, 200usize, 1usize << 20), ("1mib-64k-chunks", 1 << 20, 200, 65536), ("1gib", 1 << 30, 1, 1 << 20)] {
        let data: Vec<u8> = (0..size).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        let mut rates = Vec::new();
        for _ in 0..11 {
            let start = Instant::now();
            for _ in 0..repeats {
                let mut hasher = Sha256::new();
                for piece in black_box(&data).chunks(chunk) {
                    hasher.update(piece);
                }
                black_box(hasher.finalize());
            }
            rates.push((size * repeats) as f64 / start.elapsed().as_secs_f64() / 1e6);
        }
        record!("impl" => "in-house", "case" => name, "mb_s" => quantile(&rates, 0.5), "runs" => rates.len(), "load_start" => load, "load_end" => load_average());
    }
}
