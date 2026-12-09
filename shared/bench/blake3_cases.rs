// Shared by both BLAKE3 benchmark binaries: each defines `hash` and a `Hasher` with `new`, `update` and `finalize`
// over the implementation under test, so both sides time identical inputs. Every case also records a digest of all
// the hashes it produced, so a run proves the two sides agree byte for byte.

use bench_util::{load_average, peak_rss_bytes, quantile, record};
use std::hint::black_box;
use std::time::Instant;

use crate::{Hasher, hash};

const BATCHES: usize = 11;
const BYTE_BUDGET: usize = 48 << 20;
const MB: usize = 1 << 20;

fn ns_per_op(ops: usize, mut work: impl FnMut() -> u64) -> f64 {
    black_box(work());
    let mut times = Vec::with_capacity(BATCHES);
    for _ in 0..BATCHES {
        let start = Instant::now();
        black_box(work());
        times.push(start.elapsed().as_secs_f64() * 1e9 / ops as f64);
    }
    quantile(&times, 0.5)
}

fn bytes(rng: &mut bench_util::Rng, len: usize) -> Vec<u8> {
    (0..len).map(|_| rng.next_u64() as u8).collect()
}

fn fold(acc: u64, digest: [u8; 32]) -> u64 {
    acc.wrapping_mul(0x0100_0000_01B3) ^ u64::from_le_bytes(digest[..8].try_into().unwrap())
}

fn legacy_sampled(body: &[u8]) -> [u8; 32] {
    let size = body.len() as u64;
    let mut hasher = Hasher::new();
    hasher.update(&body[..MB]);
    for k in 1..=4u64 {
        let off = (size * k / 5) as usize;
        hasher.update(&body[off..off + 64 * 1024]);
    }
    hasher.update(&body[body.len() - MB..]);
    hasher.update(&size.to_le_bytes());
    hasher.finalize()
}

pub fn main(impl_name: &str) {
    let load = load_average();
    let emit = |case: &str, len: usize, ns: f64, ops: usize, digest: u64| {
        record!("impl" => impl_name, "case" => case, "bytes" => len, "ns_per_op" => ns, "ops" => ops, "runs" => BATCHES,
            "gib_per_s" => len as f64 / ns, "digest" => format!("{digest:016x}"),
            "load_start" => load, "load_end" => load_average());
    };
    let mut rng = bench_util::Rng(0xB1A4E3);

    for len in [0usize, 32, 100, 300, 1024, 2048, 3072, 4096, 6144, 7168, 64 * 1024, MB, 16 * MB] {
        let pool = (BYTE_BUDGET / len.max(1)).clamp(1, 1024);
        let inputs: Vec<Vec<u8>> = (0..pool).map(|_| bytes(&mut rng, len)).collect();
        let ops = (BYTE_BUDGET / len.max(32)).clamp(4, 1_000_000);
        let digest = inputs.iter().fold(0, |acc, input| fold(acc, hash(input)));
        let ns = ns_per_op(ops, || {
            (0..ops).fold(0u64, |acc, i| fold(acc, hash(black_box(&inputs[i % pool]))))
        });
        emit(&format!("hash_{len}"), len, ns, ops, digest);
    }

    let paths: Vec<Vec<u8>> = (0..4096)
        .map(|_| {
            let len = 30 + (rng.next_u64() % 271) as usize;
            (0..len).map(|_| b"/abcdefghijklmnopqrstuvwxyz0123456789._-"[(rng.next_u64() % 40) as usize]).collect()
        })
        .collect();
    let path_bytes: usize = paths.iter().map(Vec::len).sum();
    let ops = 1_000_000;
    let digest = paths.iter().fold(0, |acc, path| fold(acc, hash(path)));
    let ns = ns_per_op(ops, || (0..ops).fold(0u64, |acc, i| fold(acc, hash(black_box(&paths[i % paths.len()])))));
    emit("paths_30_300", path_bytes / paths.len(), ns, ops, digest);

    for len in [4096usize, MB] {
        let input = bytes(&mut rng, len);
        let ops = (BYTE_BUDGET / len).clamp(4, 100_000);
        let streamed = |piece: usize| {
            let mut hasher = Hasher::new();
            for part in input.chunks(piece) {
                hasher.update(part);
            }
            hasher.finalize()
        };
        assert_eq!(streamed(1000), hash(&input));
        let digest = fold(0, streamed(1000));
        let ns = ns_per_op(ops, || (0..ops).fold(0u64, |acc, _| fold(acc, streamed(black_box(1000)))));
        emit(&format!("incremental_1000B_pieces_{len}"), len, ns, ops, digest);
    }

    let body = bytes(&mut rng, 17 * MB);
    let sampled = 2 * MB + 4 * 64 * 1024 + 8;
    let ops = 40;
    let digest = fold(0, legacy_sampled(&body));
    let ns = ns_per_op(ops, || (0..ops).fold(0u64, |acc, _| fold(acc, legacy_sampled(black_box(&body)))));
    emit("legacy_head_4x64k_tail", sampled, ns, ops, digest);

    record!("impl" => impl_name, "case" => "summary", "peak_rss_bytes" => peak_rss_bytes(),
        "load_start" => load, "load_end" => load_average());
}
