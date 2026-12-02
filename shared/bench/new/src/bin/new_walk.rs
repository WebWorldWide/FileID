#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/util/walk.rs"]
mod walk;

use bench_util::{load_average, peak_rss_bytes, quantile, record};
use std::path::Path;
use std::time::Instant;
use walk::{Child, Walk, WalkItem};

fn run(root: &Path, threads: usize, stat: bool) -> (u64, u64) {
    let hook = move |dir: &Path, children: &mut Vec<Child<u64>>| {
        if stat {
            for child in children.iter_mut().filter(|c| !c.file_type.is_dir()) {
                child.state = std::fs::symlink_metadata(dir.join(&child.name)).map_or(0, |m| m.len());
            }
        }
    };
    let (mut files, mut bytes) = (0, 0);
    for item in Walk::new(root, threads, hook) {
        if let WalkItem::File(size) = item {
            files += 1;
            bytes += size;
        }
    }
    (files, bytes)
}

fn main() {
    let args = bench_util::args();
    let root = Path::new(&args[0]);
    let (stat, threads, repeats) = (args[1] == "stat", args[2].parse().unwrap(), args[3].parse::<usize>().unwrap());
    let load = load_average();
    let mut rates = Vec::new();
    let mut first = 0.0;
    let mut count = 0;
    for run_index in 0..repeats {
        let start = Instant::now();
        let (files, _) = run(root, threads, stat);
        let rate = files as f64 / start.elapsed().as_secs_f64();
        if run_index == 0 {
            first = rate;
        }
        count = files;
        rates.push(rate);
    }
    record!("impl" => "in-house", "mode" => args[1].as_str(), "threads" => threads, "files" => count, "first_files_s" => first,
        "median_files_s" => quantile(&rates, 0.5), "runs" => repeats, "peak_rss_bytes" => peak_rss_bytes(),
        "load_start" => load, "load_end" => load_average());
}
