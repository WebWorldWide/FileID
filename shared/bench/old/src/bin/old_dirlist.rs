use bench_util::{load_average, quantile, record};
use std::path::Path;
use std::time::Instant;

fn main() {
    let args = bench_util::args();
    let (root, depth, reps) = (Path::new(&args[0]), args[1].parse::<usize>().unwrap(), args[2].parse::<usize>().unwrap());
    let load = load_average();
    let (mut seconds, mut count) = (Vec::new(), 0);
    for _ in 0..reps {
        let start = Instant::now();
        let entries: Vec<_> = walkdir::WalkDir::new(root).max_depth(depth).into_iter().filter_map(Result::ok).map(|e| (e.path().to_path_buf(), e.file_type())).collect();
        count = entries.iter().filter(|(_, kind)| kind.is_file()).count();
        seconds.push(start.elapsed().as_secs_f64());
    }
    record!("impl" => "walkdir", "median_s" => quantile(&seconds, 0.5), "files" => count, "runs" => reps, "load_start" => load, "load_end" => load_average());
}
