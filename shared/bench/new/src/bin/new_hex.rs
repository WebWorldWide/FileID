#[allow(dead_code)]
#[path = "../../../../../platforms/windows/src/engine/src/util/hex.rs"]
mod hex;

use bench_util::{load_average, quantile, record};
use std::hint::black_box;
use std::time::Instant;

fn main() {
    let digest: Vec<u8> = (0..32u8).map(|i| i.wrapping_mul(37).wrapping_add(11)).collect();
    let megabyte: Vec<u8> = (0..1 << 20).map(|i: u32| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    let digest_text = hex::encode(&digest);
    let megabyte_text = hex::encode(&megabyte);
    let load = load_average();
    for (name, bytes, text, repeats) in [("digest32", &digest, &digest_text, 200_000usize), ("buffer1mib", &megabyte, &megabyte_text, 40)] {
        let mut encode = Vec::new();
        let mut decode = Vec::new();
        for _ in 0..11 {
            let start = Instant::now();
            for _ in 0..repeats {
                black_box(hex::encode(black_box(bytes)));
            }
            encode.push((bytes.len() * repeats) as f64 / start.elapsed().as_secs_f64() / 1e6);
            let start = Instant::now();
            for _ in 0..repeats {
                black_box(hex::decode(black_box(text)).unwrap());
            }
            decode.push((bytes.len() * repeats) as f64 / start.elapsed().as_secs_f64() / 1e6);
        }
        record!("impl" => "in-house", "case" => name, "encode_mb_s" => quantile(&encode, 0.5), "decode_mb_s" => quantile(&decode, 0.5),
            "runs" => encode.len(), "load_start" => load, "load_end" => load_average());
    }
}
