#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/util/sync.rs"]
mod sync;

use sync::{Mutex, RwLock};

const IMPL: &str = "in-house";

use bench_util::{load_average, quantile, record};
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

const RUNS: usize = 7;

fn uncontended() -> f64 {
    let lock = Mutex::new(0u64);
    let ops = 20_000_000u64;
    let start = Instant::now();
    for _ in 0..ops {
        *black_box(&lock).lock() += 1;
    }
    assert_eq!(lock.into_inner(), ops);
    start.elapsed().as_nanos() as f64 / ops as f64
}

fn contended(threads: u64) -> f64 {
    let lock = Arc::new(Mutex::new(0u64));
    let per_thread = 4_000_000 / threads;
    let start = Instant::now();
    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let lock = Arc::clone(&lock);
            std::thread::spawn(move || {
                for _ in 0..per_thread {
                    *lock.lock() += 1;
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    let elapsed = start.elapsed().as_secs_f64();
    assert_eq!(*lock.lock(), per_thread * threads);
    (per_thread * threads) as f64 / elapsed
}

fn read_heavy() -> (f64, f64) {
    let lock = Arc::new(RwLock::new(vec![0u64; 16]));
    let (readers, reads, writes) = (8u64, 2_000_000u64, 20_000u64);
    let start = Instant::now();
    let workers: Vec<_> = (0..readers)
        .map(|_| {
            let lock = Arc::clone(&lock);
            std::thread::spawn(move || {
                let mut sum = 0u64;
                for _ in 0..reads {
                    sum = sum.wrapping_add(lock.read()[3]);
                }
                black_box(sum);
            })
        })
        .collect();
    let writer = {
        let lock = Arc::clone(&lock);
        std::thread::spawn(move || {
            for _ in 0..writes {
                lock.write()[3] += 1;
            }
        })
    };
    for worker in workers {
        worker.join().unwrap();
    }
    let read_elapsed = start.elapsed().as_secs_f64();
    writer.join().unwrap();
    let elapsed = start.elapsed().as_secs_f64();
    assert_eq!(lock.read()[3], writes);
    ((readers * reads) as f64 / read_elapsed, writes as f64 / elapsed)
}

fn main() {
    let load = load_average();
    let ns: Vec<f64> = (0..RUNS).map(|_| uncontended()).collect();
    record!("impl" => IMPL, "case" => "uncontended", "ns_per_op" => quantile(&ns, 0.5), "runs" => RUNS, "load_start" => load, "load_end" => load_average());
    for threads in [2u64, 4, 8] {
        let load = load_average();
        let rates: Vec<f64> = (0..RUNS).map(|_| contended(threads)).collect();
        record!("impl" => IMPL, "case" => format!("contended-{threads}"), "ops_per_s" => quantile(&rates, 0.5), "runs" => RUNS,
            "load_start" => load, "load_end" => load_average());
    }
    let load = load_average();
    let (reads, writes): (Vec<f64>, Vec<f64>) = (0..RUNS).map(|_| read_heavy()).unzip();
    record!("impl" => IMPL, "case" => "rwlock-8r-1w", "reads_per_s" => quantile(&reads, 0.5), "writes_per_s" => quantile(&writes, 0.5),
        "runs" => RUNS, "load_start" => load, "load_end" => load_average());
}
