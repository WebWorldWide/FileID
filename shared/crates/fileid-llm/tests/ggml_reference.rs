// SPDX-License-Identifier: Apache-2.0
//! Compares dequantisation and row products with llama.cpp's own ggml library. Runs only when
//! FILEID_LLM_GGML_DUMP names a directory written by `bench/ggml_quant_dump.c`.

use std::path::PathBuf;

use fileid_llm::gguf::GgmlType;
use fileid_llm::kernel::{Input, Isa, Pool, QMatrix};
use fileid_llm::quant::activation::QuantizedActivation;
use fileid_llm::quant::dequantize_row;

const TYPES: [(&str, GgmlType); 8] = [
    ("q4_0", GgmlType::Q4_0),
    ("q4_1", GgmlType::Q4_1),
    ("q5_0", GgmlType::Q5_0),
    ("q5_1", GgmlType::Q5_1),
    ("q4_K", GgmlType::Q4K),
    ("q5_K", GgmlType::Q5K),
    ("q6_K", GgmlType::Q6K),
    ("bf16", GgmlType::BF16),
];

const ROWS: usize = 8;

fn dump_dir() -> Option<PathBuf> {
    std::env::var_os("FILEID_LLM_GGML_DUMP").map(PathBuf::from)
}

fn read(dir: &std::path::Path, name: &str, ext: &str) -> Vec<u8> {
    std::fs::read(dir.join(format!("{name}.{ext}"))).unwrap()
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

#[test]
fn dequantisation_is_bit_identical_to_ggml() {
    let Some(dir) = dump_dir() else { return };
    for (name, dtype) in TYPES {
        let blocks = read(&dir, name, "blocks");
        let want = floats(&read(&dir, name, "f32"));
        let mut got = vec![0f32; want.len()];
        dequantize_row(dtype, &blocks, &mut got).unwrap();
        let wrong: Vec<usize> = (0..want.len())
            .filter(|i| want[*i].to_bits() != got[*i].to_bits())
            .collect();
        assert!(
            wrong.is_empty(),
            "{name}: {} of {} values differ, first at {} ({} vs {})",
            wrong.len(),
            want.len(),
            wrong.first().copied().unwrap_or(0),
            got[wrong.first().copied().unwrap_or(0)],
            want[wrong.first().copied().unwrap_or(0)]
        );
    }
}

#[test]
fn row_products_match_ggml_vec_dot() {
    let Some(dir) = dump_dir() else { return };
    let pool = Pool::new(1);
    for (name, dtype) in TYPES {
        let rows = read(&dir, name, "rows");
        let act = floats(&read(&dir, name, "act"));
        let want = floats(&read(&dir, name, "dot"));
        let m = QMatrix::new(dtype, ROWS, act.len(), rows).unwrap();
        let mut q = QuantizedActivation::default();
        q.quantize(&act);
        let input = Input { x: &act, q: &q };
        let mut got = vec![0f32; ROWS];
        m.matmul(&[input], &mut got, &pool, Isa::detect());
        let exact = got
            .iter()
            .zip(&want)
            .filter(|(g, w)| g.to_bits() == w.to_bits())
            .count();
        let worst = got
            .iter()
            .zip(&want)
            .map(|(g, w)| (g - w).abs() / w.abs().max(1e-3))
            .fold(0f32, f32::max);
        eprintln!(
            "{name}: {exact}/{ROWS} products bit-identical, worst relative difference {worst:e}"
        );
        let limit = if dtype == GgmlType::BF16 { 2e-2 } else { 2e-5 };
        assert!(worst < limit, "{name}: {got:?} vs {want:?}");
    }
}
