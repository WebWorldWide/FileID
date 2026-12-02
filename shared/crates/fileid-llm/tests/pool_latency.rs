// SPDX-License-Identifier: Apache-2.0
//! Dispatch latency of the worker pool. Run with
//! `cargo test --release --test pool_latency -- --ignored --nocapture`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use fileid_llm::kernel::Pool;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

#[test]
#[ignore = "timing only"]
fn dispatching_empty_chunks_costs_a_few_microseconds() {
    for threads in [1usize, 2, 4, 8] {
        let pool = Pool::new(threads);
        let sink = AtomicU64::new(0);
        for chunks in [2usize, threads, 64] {
            let samples: Vec<f64> = (0..15)
                .map(|_| {
                    let started = Instant::now();
                    for _ in 0..2000 {
                        pool.run(chunks, &|i| {
                            sink.fetch_add(i as u64, Ordering::Relaxed);
                        });
                    }
                    started.elapsed().as_secs_f64() / 2000.0 * 1e6
                })
                .collect();
            println!(
                "threads {threads} chunks {chunks}: median {:.2} us per run",
                median(samples)
            );
        }
    }
}

#[test]
#[ignore = "timing only"]
fn busy_chunks_split_across_threads() {
    fn burn(micros: u64) {
        let until = Instant::now() + std::time::Duration::from_micros(micros);
        while Instant::now() < until {
            std::hint::spin_loop();
        }
    }
    for threads in [1usize, 2, 3, 4, 8] {
        let pool = Pool::new(threads);
        let mut best = f64::MAX;
        for _ in 0..20 {
            let started = Instant::now();
            pool.run(32, &|_| burn(200));
            best = best.min(started.elapsed().as_secs_f64() * 1e3);
        }
        println!(
            "threads {threads}: 32 chunks of 200 us took {best:.2} ms (ideal {:.2})",
            32.0 * 0.2 / threads as f64
        );
    }
}
