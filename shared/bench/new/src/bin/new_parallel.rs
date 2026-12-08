#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/util/parallel.rs"]
mod parallel;

const IMPL: &str = "in-house";

fn par_map<R: Send>(n: usize, f: impl Fn(usize) -> R + Sync) -> Vec<R> {
    parallel::map("bench-par", n, parallel::available_threads(), f)
}

use bench_util::{Rng, load_average, quantile, record};
use std::hint::black_box;
use std::time::Instant;

const ITEMS: usize = 100_000;
const RUNS: usize = 7;
const DIMENSION: usize = 128;
const POOL: usize = 4096;
const NEIGHBOURS: usize = 16;

fn small(i: usize) -> u64 {
    let mut z = (i as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The restructure kNN shape: dot products against other vectors, keep the best few.
fn medium(vectors: &[f32], i: usize) -> Vec<(u32, f32)> {
    let own = &vectors[(i % POOL) * DIMENSION..][..DIMENSION];
    let mut hits: Vec<(u32, f32)> = (0..64)
        .map(|step| {
            let j = (i * 7 + step * 61) % POOL;
            let other = &vectors[j * DIMENSION..][..DIMENSION];
            (j as u32, own.iter().zip(other).map(|(a, b)| a * b).sum::<f32>())
        })
        .collect();
    hits.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    hits.truncate(NEIGHBOURS);
    hits
}

fn main() {
    let mut rng = Rng(7);
    let vectors: Vec<f32> = (0..POOL * DIMENSION).map(|_| rng.gauss()).collect();
    let small_expected: Vec<u64> = (0..ITEMS).map(small).collect();
    let medium_expected: Vec<Vec<(u32, f32)>> = (0..ITEMS).map(|i| medium(&vectors, i)).collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    for case in ["small", "medium"] {
        let load = load_average();
        let mut rates = Vec::new();
        for _ in 0..RUNS {
            let start = Instant::now();
            if case == "small" {
                let out = par_map(ITEMS, |i| small(black_box(i)));
                rates.push(ITEMS as f64 / start.elapsed().as_secs_f64());
                assert!(out == small_expected);
            } else {
                let out = par_map(ITEMS, |i| medium(&vectors, black_box(i)));
                rates.push(ITEMS as f64 / start.elapsed().as_secs_f64());
                assert!(out == medium_expected);
            }
        }
        record!("impl" => IMPL, "case" => case, "items" => ITEMS, "threads" => threads, "items_per_s" => quantile(&rates, 0.5),
            "runs" => RUNS, "load_start" => load, "load_end" => load_average());
    }
}
