use bench_util::{args, cpu_seconds, load_average, peak_rss_bytes, quantile, record};
use image::imageops::FilterType;
use image::{ImageFormat, Rgba, RgbaImage};
use std::hint::black_box;
use std::path::Path;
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

fn prepare(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let large = RgbaImage::from_fn(1920, 1080, |x, y| {
        let v = ((x.wrapping_mul(2654435761) ^ y.wrapping_mul(2246822519)) >> 24) as u8;
        Rgba([
            ((x * 255 / 1920) as u8).saturating_add(v / 8),
            ((y * 255 / 1080) as u8).saturating_add(v / 8),
            (((x + y) % 256) as u8),
            255,
        ])
    });
    let small = RgbaImage::from_fn(512, 512, |x, y| {
        Rgba([
            ((x * 3) % 256) as u8,
            ((y * 5) % 256) as u8,
            ((x ^ y) % 256) as u8,
            255,
        ])
    });
    let dyn_large = image::DynamicImage::ImageRgba8(large);
    let dyn_rgb = image::DynamicImage::ImageRgb8(dyn_large.to_rgb8());
    dyn_rgb
        .save_with_format(dir.join("photo.jpg"), ImageFormat::Jpeg)
        .unwrap();
    dyn_large
        .save_with_format(dir.join("photo.png"), ImageFormat::Png)
        .unwrap();
    dyn_large
        .save_with_format(dir.join("photo.webp"), ImageFormat::WebP)
        .unwrap();
    dyn_large
        .save_with_format(dir.join("photo.tif"), ImageFormat::Tiff)
        .unwrap();
    dyn_large
        .save_with_format(dir.join("photo.bmp"), ImageFormat::Bmp)
        .unwrap();
    image::DynamicImage::ImageRgba8(small)
        .save_with_format(dir.join("icon.gif"), ImageFormat::Gif)
        .unwrap();
}

fn run_once(bytes: &[u8], mode: &str) -> (u32, u32, u64) {
    let img = image::load_from_memory(bytes).unwrap();
    let img = match mode {
        "triangle" => img.resize(512, 512, FilterType::Triangle),
        "lanczos" => img.resize(512, 512, FilterType::Lanczos3),
        _ => img,
    };
    let (w, h) = (img.width(), img.height());
    let sum = checksum(img.as_bytes());
    (w, h, sum)
}

fn main() {
    let a = args();
    if a.first().map(String::as_str) == Some("prepare") {
        prepare(Path::new(&a[1]));
        return;
    }
    let (mode, reps, path): (&str, usize, &str) = (&a[0], a[1].parse().unwrap(), &a[2]);
    let bytes = std::fs::read(path).unwrap();
    let (w, h, sum) = run_once(&bytes, mode);
    let load = load_average();
    let mut times = Vec::new();
    let cpu_start = cpu_seconds();
    for _ in 0..reps {
        let start = Instant::now();
        black_box(run_once(black_box(&bytes), mode));
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    record!(
        "impl" => "image-rs",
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
