//! Minimal bench timer shared by the `benches/*.rs` targets. `cargo bench` passes `--bench` and an optional name
//! filter; without `--bench` (`cargo test --benches`) each case runs once as a smoke test.

use std::hint::black_box;
use std::time::{Duration, Instant};

const WARM_UP: Duration = Duration::from_millis(300);
const MEASURE: Duration = Duration::from_secs(3);

pub struct Bench {
    measure: bool,
    filter: Option<String>,
}

impl Bench {
    pub fn from_args() -> Self {
        let mut measure = false;
        let mut filter = None;
        for arg in std::env::args().skip(1) {
            match arg.as_str() {
                "--bench" => measure = true,
                a if a.starts_with('-') => {}
                a => filter = Some(a.to_owned()),
            }
        }
        Self { measure, filter }
    }

    /// Times `f` over `samples` samples and prints the median and range per call.
    pub fn run<T>(&self, name: &str, samples: usize, mut f: impl FnMut() -> T) {
        if self.filter.as_deref().is_some_and(|w| !name.contains(w)) {
            return;
        }
        if !self.measure {
            black_box(f());
            println!("{name}: ok");
            return;
        }
        let mut calls = 0u64;
        let start = Instant::now();
        while start.elapsed() < WARM_UP || calls == 0 {
            black_box(call(&mut f));
            calls += 1;
        }
        let per_call = start.elapsed().as_secs_f64() / calls as f64;
        let samples = samples.max(2);
        let per_sample = ((MEASURE.as_secs_f64() / samples as f64 / per_call) as u64).max(1);
        let mut ns: Vec<f64> = (0..samples)
            .map(|_| {
                let t = Instant::now();
                for _ in 0..per_sample {
                    black_box(call(&mut f));
                }
                t.elapsed().as_nanos() as f64 / per_sample as f64
            })
            .collect();
        ns.sort_by(f64::total_cmp);
        let median = ns[ns.len() / 2];
        println!(
            "{name:<40} {}  [{} .. {}]  ({samples}x{per_sample})",
            show(median),
            show(ns[0]),
            show(ns[ns.len() - 1])
        );
    }
}

/// Kept out of line so the optimiser treats each call as the app does; inlined into the timing loop, LLVM can
/// drop work the app pays for (a `Vec` allocated and freed per call), under-reporting `compute_dhash` by ~40%.
#[inline(never)]
fn call<T>(f: &mut impl FnMut() -> T) -> T {
    f()
}

fn show(ns: f64) -> String {
    match ns {
        n if n < 1e3 => format!("{n:.1} ns"),
        n if n < 1e6 => format!("{:.2} µs", n / 1e3),
        n if n < 1e9 => format!("{:.2} ms", n / 1e6),
        n => format!("{:.2} s", n / 1e9),
    }
}
