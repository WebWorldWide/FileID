//! `compute_dhash` and `resize_rgb_nearest` on fixed synthetic buffers: pure CPU functions run for every image during
//! scan, so a regression hits throughput linearly. `cargo bench -p fileid-engine --bench tagging_hashes`.

mod harness;

use fileid_engine::pipeline::decode::{compute_dhash, resize_rgb_nearest};
use std::hint::black_box;

fn synthetic_rgb(size: usize) -> Vec<u8> {
    // Deterministic gradient so runs compare across machines (we bench the hash, not the RNG).
    let mut buf = Vec::with_capacity(size * size * 3);
    for y in 0..size {
        for x in 0..size {
            buf.push((x as u8).wrapping_mul(7).wrapping_add(y as u8));
            buf.push((y as u8).wrapping_mul(13).wrapping_add(x as u8));
            buf.push(((x ^ y) as u8).wrapping_mul(17));
        }
    }
    buf
}

fn main() {
    let bench = harness::Bench::from_args();
    for size in [64usize, 128, 256, 512] {
        let rgb = synthetic_rgb(size);
        bench.run(&format!("dhash/{size}x{size}"), 100, || {
            compute_dhash(black_box(&rgb), black_box(size), black_box(size))
        });
    }
    let rgb = synthetic_rgb(256);
    bench.run("resize_rgb_nearest/256x256_to_9x8", 100, || {
        resize_rgb_nearest(black_box(&rgb), 256, 256, 9, 8)
    });
}
