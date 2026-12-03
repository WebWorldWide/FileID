#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/util/base64.rs"]
mod base64;

use bench_util::{load_average, quantile, record};
use std::hint::black_box;
use std::time::Instant;

fn main() {
    let load = load_average();
    for (name, size, repeats) in [("digest32", 32usize, 200_000usize), ("thumb64k", 64 << 10, 2_000), ("buffer1mib", 1 << 20, 100)] {
        let bytes: Vec<u8> = (0..size as u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        let text = base64::encode(&bytes);
        let (mut encode, mut decode) = (Vec::new(), Vec::new());
        for _ in 0..11 {
            let start = Instant::now();
            for _ in 0..repeats {
                black_box(base64::encode(black_box(&bytes)));
            }
            encode.push((size * repeats) as f64 / start.elapsed().as_secs_f64() / 1e6);
            let start = Instant::now();
            for _ in 0..repeats {
                black_box(base64::decode(black_box(&text)).unwrap());
            }
            decode.push((size * repeats) as f64 / start.elapsed().as_secs_f64() / 1e6);
        }
        record!("impl" => "in-house", "case" => name, "encode_mb_s" => quantile(&encode, 0.5), "decode_mb_s" => quantile(&decode, 0.5),
            "runs" => encode.len(), "load_start" => load, "load_end" => load_average());
    }
}
