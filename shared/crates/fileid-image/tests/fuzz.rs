use fileid_image::{Image, Layout, Limits, decode, encode_bmp, encode_jpeg, encode_png, encode_tiff, info};
use image::{DynamicImage, ImageFormat, codecs::gif::GifEncoder};
use std::io::Cursor;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

fn corpus() -> Vec<Vec<u8>> {
    let img = Image::from_fn(24, 18, Layout::Rgba, |x, y| {
        [(x * 9) as u8, (y * 13) as u8, ((x ^ y) * 7) as u8, 200]
    });
    let mut seeds = vec![
        encode_png(&img),
        encode_jpeg(&img, 75).unwrap(),
        encode_tiff(&img).unwrap(),
        encode_bmp(&img),
    ];
    let dyn_img = DynamicImage::ImageRgba8(image::RgbaImage::from_raw(24, 18, img.data().to_vec()).unwrap());
    let mut webp = Vec::new();
    dyn_img
        .write_to(&mut Cursor::new(&mut webp), ImageFormat::WebP)
        .unwrap();
    seeds.push(webp);
    let mut gif = Vec::new();
    GifEncoder::new(&mut gif)
        .encode_frame(image::Frame::new(dyn_img.to_rgba8()))
        .unwrap();
    seeds.push(gif);
    seeds
}

#[test]
fn limits_reject_oversized_headers_before_allocating() {
    let tight = Limits {
        max_width: 16,
        max_height: 16,
        max_pixels: 200,
        max_alloc: 1024,
    };
    for bytes in corpus() {
        assert!(decode(&bytes, &tight).is_err());
    }
}

#[test]
fn mutation_fuzz_never_panics() {
    let seeds = corpus();
    for seed in &seeds {
        for cut in 0..seed.len().min(96) {
            let _ = info(&seed[..cut]);
            let _ = decode(&seed[..cut], &Limits::default());
        }
    }
    let iterations: usize = std::env::var("FUZZ_ITERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) { 10_000 } else { 100_000 });
    let bounded = Limits {
        max_width: 4096,
        max_height: 4096,
        max_pixels: 1_000_000,
        max_alloc: 8 * 1024 * 1024,
    };
    let mut rng = Rng(0xDEAD_BEEF_CAFE_BABE);
    for i in 0..iterations {
        let base = &seeds[i % seeds.len()];
        let mut buf = base.clone();
        let mutations = 1 + (rng.next() as usize % 6);
        for _ in 0..mutations {
            if buf.is_empty() {
                break;
            }
            match rng.next() % 4 {
                0 => {
                    let at = rng.next() as usize % buf.len();
                    buf[at] = (rng.next() & 0xFF) as u8;
                }
                1 => {
                    let at = rng.next() as usize % buf.len();
                    buf[at] ^= (rng.next() & 0xFF) as u8;
                }
                2 if buf.len() > 4 => {
                    let new_len = rng.next() as usize % buf.len();
                    buf.truncate(new_len);
                }
                _ => {
                    let at = rng.next() as usize % buf.len();
                    if at + 4 <= buf.len() {
                        let extreme = [0x00, 0xFF, 0x7F, 0x80][rng.next() as usize % 4];
                        buf[at..at + 4].fill(extreme);
                    }
                }
            }
        }
        let _ = info(&buf);
        let _ = decode(&buf, &bounded);
    }
}
