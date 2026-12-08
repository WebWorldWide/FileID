use bench_util::{args, cpu_seconds, load_average, peak_rss_bytes, quantile, record};
use std::hint::black_box;
use std::io::Cursor;
use std::time::Instant;

fn checksum(bytes: &[u8]) -> u64 {
    bytes.chunks(8).fold(0xcbf29ce484222325u64, |h, c| {
        let mut w = [0u8; 8];
        w[..c.len()].copy_from_slice(c);
        (h ^ u64::from_le_bytes(w)).wrapping_mul(0x100000001b3).rotate_left(23)
    })
}

#[cfg(feature = "jpeg-jd")]
fn scaled(bytes: &[u8], eighths: usize) -> (Vec<u8>, u32, u32) {
    let mut d = jpeg_decoder::Decoder::new(Cursor::new(bytes));
    d.read_info().unwrap();
    let info = d.info().unwrap();
    let req = |len: u16| ((u32::from(len) * eighths as u32).div_ceil(8)) as u16;
    d.scale(req(info.width), req(info.height)).unwrap();
    let pixels = d.decode().unwrap();
    let out = d.info().unwrap();
    (pixels, u32::from(out.width), u32::from(out.height))
}

#[cfg(feature = "jpeg-zune")]
fn full(bytes: &[u8]) -> (Vec<u8>, u32, u32) {
    let rgb = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .unwrap()
        .into_rgb8();
    let (w, h) = rgb.dimensions();
    (rgb.into_raw(), w, h)
}

fn main() {
    let a = args();
    let (mode, eighths, reps, path): (&str, usize, usize, &str) =
        (&a[0], a[1].parse().unwrap(), a[2].parse().unwrap(), &a[3]);
    let run = |bytes: &[u8]| -> (Vec<u8>, u32, u32) {
        #[cfg(all(feature = "jpeg-jd", feature = "jpeg-zune"))]
        return if mode == "zune" {
            full(bytes)
        } else {
            scaled(bytes, eighths)
        };
        #[cfg(all(feature = "jpeg-jd", not(feature = "jpeg-zune")))]
        return scaled(bytes, eighths);
        #[cfg(all(feature = "jpeg-zune", not(feature = "jpeg-jd")))]
        return full(bytes);
    };
    let bytes = std::fs::read(path).unwrap();
    let (first, w, h) = run(&bytes);
    let sum = checksum(&first);
    drop(first);
    let load = load_average();
    let mut times = Vec::new();
    let cpu_start = cpu_seconds();
    for _ in 0..reps {
        let start = Instant::now();
        black_box(run(black_box(&bytes)));
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let name = if cfg!(not(feature = "jpeg-jd")) || mode == "zune" {
        "zune-jpeg"
    } else {
        "jpeg-decoder"
    };
    record!("impl" => name, "file" => path, "scale" => eighths, "out_w" => w, "out_h" => h, "checksum" => sum.to_string(),
        "cpu_ms_per_decode" => (cpu_seconds() - cpu_start) * 1e3 / reps as f64, "ms_median" => quantile(&times, 0.5), "ms_min" => quantile(&times, 0.0), "runs" => times.len(), "input_bytes" => bytes.len(),
        "peak_rss" => peak_rss_bytes(), "load_start" => load, "load_end" => load_average());
}
