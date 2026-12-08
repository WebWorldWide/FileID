use bench_util::{args, cpu_seconds, load_average, peak_rss_bytes, quantile, record};
use fileid_image::{decode, Filter, Limits};
use std::hint::black_box;
use std::time::Instant;

fn checksum(bytes: &[u8]) -> u64 {
    bytes.chunks(8).fold(0xcbf29ce484222325u64, |h, c| {
        let mut w = [0u8; 8];
        w[..c.len()].copy_from_slice(c);
        (h ^ u64::from_le_bytes(w))
            .wrapping_mul(0x100000001b3)
            .rotate_left(23)
    })
}

fn run_once(bytes: &[u8], mode: &str, limits: &Limits) -> (u32, u32, u64) {
    let img = decode(bytes, limits).unwrap();
    let img = match mode {
        "triangle" => img.resize_to_fit(512, 512, Filter::Triangle),
        "lanczos" => img.resize_to_fit(512, 512, Filter::Lanczos3),
        _ => img,
    };
    let (w, h) = img.dimensions();
    let sum = checksum(img.data());
    (w, h, sum)
}

fn main() {
    let a = args();
    let (mode, reps, path): (&str, usize, &str) = (&a[0], a[1].parse().unwrap(), &a[2]);
    let bytes = std::fs::read(path).unwrap();
    let limits = Limits::default();
    let (w, h, sum) = run_once(&bytes, mode, &limits);
    let load = load_average();
    let mut times = Vec::new();
    let cpu_start = cpu_seconds();
    for _ in 0..reps {
        let start = Instant::now();
        black_box(run_once(black_box(&bytes), mode, &limits));
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    record!(
        "impl" => "fileid-image",
        "file" => path,
        "mode" => mode,
        "out_w" => w,
        "out_h" => h,
        "checksum" => sum.to_string(),
        "cpu_ms_per_op" => (cpu_seconds() - cpu_start) * 1e3 / reps as f64,
        "ms_median" => quantile(&times, 0.5),
        "ms_min" => quantile(&times, 0.0),
        "runs" => times.len(),
        "input_bytes" => bytes.len(),
        "peak_rss" => peak_rss_bytes(),
        "load_start" => load,
        "load_end" => load_average()
    );
}
