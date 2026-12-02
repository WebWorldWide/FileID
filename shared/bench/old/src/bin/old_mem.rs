use bench_util::{load_average, quantile, record};
use std::hint::black_box;
use std::time::Instant;
use sysinfo::{Pid, ProcessesToUpdate, System};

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
    let pid = Pid::from_u32(std::process::id());
    let load = load_average();
    let fresh = |read: fn(&mut System, Pid) -> u64| move || {
        let mut system = System::new().unwrap();
        black_box(read(&mut system, black_box(pid)));
    };
    let total_fresh = per_call_ns(2_000, fresh(|s, _| { s.refresh_memory(); s.total_memory() }));
    let available_fresh = per_call_ns(2_000, fresh(|s, _| { s.refresh_memory(); s.available_memory() }));
    let rss_fresh = per_call_ns(2_000, fresh(|s, pid| {
        s.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
        s.process(pid).map_or(0, |p| p.memory())
    }));
    let mut system = System::new().unwrap();
    let total_reused = per_call_ns(2_000, || {
        system.refresh_memory();
        black_box(system.total_memory());
    });
    let available_reused = per_call_ns(2_000, || {
        system.refresh_memory();
        black_box(system.available_memory());
    });
    let rss_reused = per_call_ns(2_000, || {
        system.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
        black_box(system.process(pid).map_or(0, |p| p.memory()));
    });
    system.refresh_memory();
    system.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    record!("impl" => "sysinfo", "total_ns" => total_reused, "available_ns" => available_reused, "process_rss_ns" => rss_reused,
        "total_fresh_ns" => total_fresh, "available_fresh_ns" => available_fresh, "process_rss_fresh_ns" => rss_fresh,
        "total_value" => system.total_memory(), "available_value" => system.available_memory(),
        "rss_value" => system.process(pid).map_or(0, |p| p.memory()), "load_start" => load, "load_end" => load_average());
}
