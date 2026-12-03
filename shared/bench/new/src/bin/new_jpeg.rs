use bench_util::{args, cpu_seconds, load_average, peak_rss_bytes, quantile, record};
use fileid_jpeg::{Limits, Scale, decode};
use std::hint::black_box;
use std::time::Instant;

fn checksum(bytes: &[u8]) -> u64 {
    bytes.chunks(8).fold(0xcbf29ce484222325u64, |h, c| {
        let mut w = [0u8; 8];
        w[..c.len()].copy_from_slice(c);
        (h ^ u64::from_le_bytes(w)).wrapping_mul(0x100000001b3).rotate_left(23)
    })
}

fn main() {
    let a = args();
    let (eighths, reps, path): (usize, usize, &str) = (a[0].parse().unwrap(), a[1].parse().unwrap(), &a[2]);
    let scale = match eighths {
        1 => Scale::Eighth,
        2 => Scale::Quarter,
        4 => Scale::Half,
        _ => Scale::Full,
    };
    let bytes = std::fs::read(path).unwrap();
    let limits = Limits::default();
    let first = decode(&bytes, scale, &limits).unwrap();
    let (w, h, sum) = (first.width, first.height, checksum(&first.pixels));
    drop(first);
    let load = load_average();
    let mut times = Vec::new();
    let cpu_start = cpu_seconds();
    for _ in 0..reps {
        let start = Instant::now();
        black_box(decode(black_box(&bytes), scale, &limits).unwrap());
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    record!("impl" => "fileid-jpeg", "file" => path, "scale" => eighths, "out_w" => w, "out_h" => h, "checksum" => sum.to_string(),
        "cpu_ms_per_decode" => (cpu_seconds() - cpu_start) * 1e3 / reps as f64, "ms_median" => quantile(&times, 0.5), "ms_min" => quantile(&times, 0.0), "runs" => times.len(), "input_bytes" => bytes.len(),
        "peak_rss" => peak_rss_bytes(), "load_start" => load, "load_end" => load_average());
}
