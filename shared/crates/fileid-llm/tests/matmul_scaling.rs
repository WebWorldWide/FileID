// SPDX-License-Identifier: Apache-2.0
//! Single-token Q8_0 product throughput against thread count. Run with
//! `cargo test --release --test matmul_scaling -- --ignored --nocapture`.

use std::time::Instant;

use fileid_llm::gguf::GgmlType;
use fileid_llm::kernel::{Input, Isa, Pool, QMatrix};
use fileid_llm::quant::activation::QuantizedActivation;

#[test]
#[ignore = "timing only"]
fn single_token_products_scale_with_threads() {
    let (rows, cols) = (131072usize, 2048usize);
    let mut x = 0x1234_5678u64;
    let data: Vec<u8> = (0..rows * (cols / 32) * 34)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        })
        .collect();
    let matrix = QMatrix::new(GgmlType::Q8_0, rows, cols, data).unwrap();
    let activation: Vec<f32> = (0..cols).map(|i| (i as f32 * 0.01).sin()).collect();
    let mut q = QuantizedActivation::default();
    q.quantize(&activation);
    let input = Input {
        x: &activation,
        q: &q,
    };
    let bytes = (rows * (cols / 32) * 34) as f64;
    let mut out = vec![0f32; rows];
    for threads in [1usize, 2, 3, 4, 5, 6, 8] {
        let pool = Pool::new(threads);
        let mut best = f64::MAX;
        for _ in 0..12 {
            let started = Instant::now();
            matrix.matmul(&[input], &mut out, &pool, Isa::detect());
            best = best.min(started.elapsed().as_secs_f64());
        }
        println!(
            "threads {threads}: best {:.2} ms, {:.1} GB/s",
            best * 1e3,
            bytes / best / 1e9
        );
    }
}

#[test]
#[ignore = "timing only"]
fn layer_sized_products_streamed_in_turn_scale_with_threads() {
    let shape = std::env::var("SHAPE").unwrap_or_default();
    let (rows, cols, count) = match shape.as_str() {
        "down" => (2048usize, 6144usize, 28usize),
        "wo" => (2048, 2048, 28),
        "kv" => (1024, 2048, 28),
        _ => (6144, 2048, 28),
    };
    let mut x = 0x9876_5432u64;
    let mut random = |len: usize| -> Vec<u8> {
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 32) as u8
            })
            .collect()
    };
    let matrices: Vec<QMatrix> = (0..count)
        .map(|_| QMatrix::new(GgmlType::Q8_0, rows, cols, random(rows * (cols / 32) * 34)).unwrap())
        .collect();
    let activation: Vec<f32> = (0..cols).map(|i| (i as f32 * 0.01).sin()).collect();
    let mut q = QuantizedActivation::default();
    q.quantize(&activation);
    let input = Input {
        x: &activation,
        q: &q,
    };
    let bytes = (rows * (cols / 32) * 34 * count) as f64;
    let mut out = vec![0f32; rows];
    for threads in [1usize, 2, 3, 4, 6, 8] {
        let pool = Pool::new(threads);
        let mut best = f64::MAX;
        for _ in 0..8 {
            let started = Instant::now();
            let gap: u64 = std::env::var("GAP_US")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let mut gaps = 0.0;
            for m in &matrices {
                m.matmul(&[input], &mut out, &pool, Isa::detect());
                if gap > 0 {
                    let from = Instant::now();
                    while from.elapsed().as_micros() < u128::from(gap) {
                        std::hint::spin_loop();
                    }
                    gaps += from.elapsed().as_secs_f64();
                }
            }
            best = best.min(started.elapsed().as_secs_f64() - gaps);
        }
        println!(
            "threads {threads}: {:.2} ms per pass, {:.1} GB/s",
            best * 1e3,
            bytes / best / 1e9
        );
    }
}

#[test]
#[ignore = "timing only; needs FILEID_LLM_GGUF"]
fn real_gate_matrices_streamed_in_turn() {
    use std::io::BufReader;
    let Ok(path) = std::env::var("FILEID_LLM_GGUF") else {
        return;
    };
    let file = std::fs::File::open(&path).unwrap();
    let len = file.metadata().unwrap().len();
    let gguf = fileid_llm::gguf::Gguf::read(BufReader::new(file), len).unwrap();
    let mut source = BufReader::new(std::fs::File::open(&path).unwrap());
    let mut matrices = Vec::new();
    for layer in 0..28 {
        let name = format!("blk.{layer}.ffn_gate.weight");
        let info = gguf.tensor(&name).unwrap();
        let data = gguf.read_tensor(&mut source, info).unwrap();
        matrices.push(
            QMatrix::new(
                info.dtype,
                info.dims[1] as usize,
                info.dims[0] as usize,
                data,
            )
            .unwrap(),
        );
    }
    let cols = matrices[0].cols;
    let activation: Vec<f32> = (0..cols).map(|i| (i as f32 * 0.01).sin()).collect();
    let mut q = QuantizedActivation::default();
    q.quantize(&activation);
    let input = Input {
        x: &activation,
        q: &q,
    };
    let bytes = (matrices[0].byte_len() * matrices.len()) as f64;
    let mut out = vec![0f32; matrices[0].rows];
    for threads in [1usize, 4, 8] {
        let pool = Pool::new(threads);
        let mut best = f64::MAX;
        for _ in 0..8 {
            let started = Instant::now();
            for m in &matrices {
                m.matmul(&[input], &mut out, &pool, Isa::detect());
            }
            best = best.min(started.elapsed().as_secs_f64());
        }
        println!(
            "threads {threads}: {:.2} ms per pass, {:.1} GB/s",
            best * 1e3,
            bytes / best / 1e9
        );
    }
}

#[test]
#[ignore = "timing only"]
fn four_thread_rate_across_fresh_pools() {
    let (rows, cols, count) = (6144usize, 2048usize, 28usize);
    let mut x = 0x1357_9bdfu64;
    let mut random = |len: usize| -> Vec<u8> {
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 32) as u8
            })
            .collect()
    };
    let matrices: Vec<QMatrix> = (0..count)
        .map(|_| QMatrix::new(GgmlType::Q8_0, rows, cols, random(rows * (cols / 32) * 34)).unwrap())
        .collect();
    let activation: Vec<f32> = (0..cols).map(|i| (i as f32 * 0.01).sin()).collect();
    let mut q = QuantizedActivation::default();
    q.quantize(&activation);
    let input = Input {
        x: &activation,
        q: &q,
    };
    let bytes = (rows * (cols / 32) * 34 * count) as f64;
    let mut out = vec![0f32; rows];
    let threads: usize = std::env::var("THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4);
    let mut rates = Vec::new();
    for _ in 0..16 {
        let pool = Pool::new(threads);
        let mut best = f64::MAX;
        for _ in 0..6 {
            let started = Instant::now();
            for m in &matrices {
                m.matmul(&[input], &mut out, &pool, Isa::detect());
            }
            best = best.min(started.elapsed().as_secs_f64());
        }
        rates.push((bytes / best / 1e9).round());
    }
    println!("{threads} threads, GB/s per fresh pool: {rates:?}");
}
