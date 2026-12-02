//! The producer side of the logging benchmark, shared so both implementations are driven identically.

use std::path::Path;
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

pub struct Outcome {
    pub emitted: u64,
    pub producer_seconds: f64,
    pub drain_seconds: f64,
    pub persisted: u64,
    pub latencies_ns: Vec<f64>,
    pub cpu_seconds: f64,
}

/// Runs `threads` producers that each call `emit(thread, sequence)` `per_thread` times, then waits for the log files
/// in `dir` to stop growing. A `rate_per_thread` above zero paces each producer to that many events per second.
pub fn drive(dir: &Path, threads: usize, per_thread: usize, rate_per_thread: u64, emit: impl Fn(usize, usize) + Send + Sync + 'static) -> Outcome {
    let emit = Arc::new(emit);
    let barrier = Arc::new(Barrier::new(threads + 1));
    let cpu_start = crate::cpu_seconds();
    let handles: Vec<_> = (0..threads)
        .map(|thread| {
            let (emit, barrier) = (emit.clone(), barrier.clone());
            std::thread::spawn(move || {
                let mut latencies = Vec::with_capacity(per_thread);
                barrier.wait();
                let begin = Instant::now();
                for sequence in 0..per_thread {
                    if rate_per_thread > 0 {
                        let due = Duration::from_secs_f64(sequence as f64 / rate_per_thread as f64);
                        while begin.elapsed() < due {
                            std::hint::spin_loop();
                        }
                    }
                    let start = Instant::now();
                    emit(thread, sequence);
                    latencies.push(start.elapsed().as_nanos() as f64);
                }
                latencies
            })
        })
        .collect();
    barrier.wait();
    let start = Instant::now();
    let mut latencies_ns = Vec::new();
    for handle in handles {
        latencies_ns.extend(handle.join().unwrap());
    }
    let producer_seconds = start.elapsed().as_secs_f64();
    let mut size = log_bytes(dir);
    let mut last_growth = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(2));
        let now = log_bytes(dir);
        if now != size {
            size = now;
            last_growth = Instant::now();
        } else if last_growth.elapsed() > Duration::from_millis(400) {
            break;
        }
    }
    Outcome {
        emitted: (threads * per_thread) as u64,
        producer_seconds,
        drain_seconds: last_growth.duration_since(start).as_secs_f64(),
        persisted: log_lines(dir),
        latencies_ns,
        cpu_seconds: crate::cpu_seconds() - cpu_start,
    }
}

fn log_files(dir: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir).map(|entries| entries.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

fn log_bytes(dir: &Path) -> u64 {
    log_files(dir).iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum()
}

fn log_lines(dir: &Path) -> u64 {
    use std::io::Read;
    let mut buffer = vec![0u8; 1 << 20];
    let mut lines = 0;
    for path in log_files(dir) {
        let Ok(mut file) = std::fs::File::open(path) else { continue };
        while let Ok(read) = file.read(&mut buffer) {
            if read == 0 {
                break;
            }
            lines += buffer[..read].iter().filter(|&&b| b == b'\n').count() as u64;
        }
    }
    lines
}

pub fn report(rate_per_thread: u64, implementation: &str, threads: usize, outcome: &Outcome, load_start: f64) {
    let l = &outcome.latencies_ns;
    crate::record!("impl" => implementation, "producers" => threads, "rate_per_thread" => rate_per_thread, "emitted" => outcome.emitted, "persisted" => outcome.persisted,
        "dropped_pct" => 100.0 * (1.0 - outcome.persisted as f64 / outcome.emitted as f64),
        "producer_events_s" => outcome.emitted as f64 / outcome.producer_seconds,
        "end_to_end_events_s" => outcome.persisted as f64 / outcome.drain_seconds,
        "latency_p50_ns" => crate::quantile(l, 0.5), "latency_p99_ns" => crate::quantile(l, 0.99), "latency_p999_ns" => crate::quantile(l, 0.999),
        "cpu_s" => outcome.cpu_seconds, "peak_rss_bytes" => crate::peak_rss_bytes(), "load_start" => load_start, "load_end" => crate::load_average());
}
