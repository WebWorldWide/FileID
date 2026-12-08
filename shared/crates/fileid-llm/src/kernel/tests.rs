// SPDX-License-Identifier: Apache-2.0
use super::*;
use crate::gguf::GgmlType;
use crate::quant::activation::QuantizedActivation;
use crate::rng::Rng;

const QUANTS: [GgmlType; 8] = [
    GgmlType::Q8_0,
    GgmlType::Q4_0,
    GgmlType::Q4_1,
    GgmlType::Q5_0,
    GgmlType::Q5_1,
    GgmlType::Q4K,
    GgmlType::Q5K,
    GgmlType::Q6K,
];

fn unit(dtype: GgmlType) -> usize {
    dtype.block_layout().unwrap().0
}

fn random(rng: &mut Rng, n: usize, scale: f32) -> Vec<f32> {
    (0..n).map(|_| rng.next_normal() * scale).collect()
}

fn reference(m: &QMatrix, x: &[f32]) -> Vec<f32> {
    let mut row = vec![0f32; m.cols];
    (0..m.rows)
        .map(|r| {
            m.dequantize_row(r, &mut row).unwrap();
            row.iter()
                .zip(x)
                .map(|(a, b)| f64::from(*a) * f64::from(*b))
                .sum::<f64>() as f32
        })
        .collect()
}

fn run(m: &QMatrix, xs: &[Vec<f32>], pool: &Pool, isa: Isa) -> Vec<f32> {
    let acts: Vec<QuantizedActivation> = xs
        .iter()
        .map(|x| {
            let mut a = QuantizedActivation::default();
            a.quantize(x);
            a
        })
        .collect();
    let inputs: Vec<Input> = xs.iter().zip(&acts).map(|(x, q)| Input { x, q }).collect();
    let mut out = vec![0f32; xs.len() * m.rows];
    m.matmul(&inputs, &mut out, pool, isa);
    out
}

#[test]
fn scalar_kernels_match_a_dequantised_f64_oracle() {
    let mut rng = Rng::new(31);
    let pool = Pool::new(1);
    for (dtype, cols, tolerance) in [
        (GgmlType::Q8_0, 96, 0.02),
        (GgmlType::Q4_0, 96, 0.02),
        (GgmlType::Q4_1, 96, 0.02),
        (GgmlType::Q5_0, 96, 0.02),
        (GgmlType::Q5_1, 96, 0.02),
        (GgmlType::Q4K, 512, 0.02),
        (GgmlType::Q5K, 512, 0.02),
        (GgmlType::Q6K, 512, 0.02),
        (GgmlType::F16, 64, 0.001),
        (GgmlType::BF16, 64, 0.01),
        (GgmlType::F32, 32, 0.0001),
    ] {
        for rows in [1, 3, 17] {
            let m =
                QMatrix::from_f32(dtype, rows, cols, &random(&mut rng, rows * cols, 0.1)).unwrap();
            let x = random(&mut rng, cols, 1.0);
            let got = run(&m, std::slice::from_ref(&x), &pool, Isa::Scalar);
            let want = reference(&m, &x);
            let magnitude: f32 = x.iter().map(|v| v.abs()).sum::<f32>() * 0.1;
            for (g, w) in got.iter().zip(&want) {
                assert!(
                    (g - w).abs() <= tolerance * magnitude,
                    "{dtype:?} {rows}x{cols}: {g} vs {w}"
                );
            }
        }
    }
}

#[test]
fn vector_kernels_equal_scalar_bit_for_bit_on_ten_thousand_blocks() {
    let mut rng = Rng::new(32);
    let pool = Pool::new(1);
    for dtype in QUANTS {
        let cols = if unit(dtype) == 32 { 32 * 40 } else { 256 * 10 };
        let rows = 10_000 / (cols / unit(dtype)) + 3;
        let m = QMatrix::from_f32(dtype, rows, cols, &random(&mut rng, rows * cols, 0.3)).unwrap();
        let xs: Vec<Vec<f32>> = (0..13).map(|_| random(&mut rng, cols, 2.0)).collect();
        let scalar = bits(&run(&m, &xs, &pool, Isa::Scalar));
        for isa in Isa::available() {
            assert_eq!(scalar, bits(&run(&m, &xs, &pool, isa)), "{dtype:?} {isa:?}");
        }
    }
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

fn raw_bytes(
    dtype: GgmlType,
    rows: usize,
    cols: usize,
    rng: &mut Rng,
    weight: Option<u8>,
) -> Vec<u8> {
    use crate::quant::f16::f32_to_f16;
    let (elems, block_bytes) = dtype.block_layout().unwrap();
    let scale_at: &[usize] = match dtype {
        GgmlType::Q4_1 | GgmlType::Q5_1 | GgmlType::Q4K | GgmlType::Q5K => &[0, 2],
        GgmlType::Q6K => &[208],
        _ => &[0],
    };
    let mut data = Vec::new();
    for _ in 0..rows * cols / elems {
        let mut block: Vec<u8> = (0..block_bytes)
            .map(|_| weight.unwrap_or_else(|| (rng.next_normal() * 90.0) as i8 as u8))
            .collect();
        for at in scale_at {
            block[*at..*at + 2]
                .copy_from_slice(&f32_to_f16(rng.next_normal() * 0.02).to_le_bytes());
        }
        data.extend_from_slice(&block);
    }
    data
}

fn raw_matrix(
    dtype: GgmlType,
    rows: usize,
    cols: usize,
    rng: &mut Rng,
    weight: Option<u8>,
) -> QMatrix {
    QMatrix::new(dtype, rows, cols, raw_bytes(dtype, rows, cols, rng, weight)).unwrap()
}

#[test]
fn vector_kernels_equal_scalar_on_ragged_shapes() {
    let mut rng = Rng::new(43);
    let pool = Pool::new(1);
    for dtype in QUANTS {
        for blocks in [1, 2, 3, 5] {
            let cols = blocks * unit(dtype);
            for rows in [1, 2, 3, 4, 5, 7, 9] {
                let m = raw_matrix(dtype, rows, cols, &mut rng, None);
                for tokens in 1..=9 {
                    let xs: Vec<Vec<f32>> =
                        (0..tokens).map(|_| random(&mut rng, cols, 1.5)).collect();
                    let scalar = bits(&run(&m, &xs, &pool, Isa::Scalar));
                    for isa in Isa::available() {
                        assert_eq!(
                            scalar,
                            bits(&run(&m, &xs, &pool, isa)),
                            "{dtype:?} {rows}x{cols} {tokens} tokens {isa:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn vector_kernels_equal_scalar_on_extreme_weights_and_activations() {
    let mut rng = Rng::new(42);
    let pool = Pool::new(1);
    let extremes = [
        vec![127.0f32; 512],
        vec![-127.0; 512],
        (0..512)
            .map(|i| if i % 2 == 0 { 127.0 } else { -127.0 })
            .collect(),
        (0..512)
            .map(|i| if i % 7 == 0 { 300.0 } else { 0.01 })
            .collect(),
    ];
    for dtype in QUANTS {
        for weight in [Some(0x80), Some(0x7f), Some(0xff), Some(0x00), None] {
            for rows in [1, 6, 9] {
                let m = raw_matrix(dtype, rows, 512, &mut rng, weight);
                let scalar = bits(&run(&m, &extremes, &pool, Isa::Scalar));
                for isa in Isa::available() {
                    assert_eq!(
                        scalar,
                        bits(&run(&m, &extremes, &pool, isa)),
                        "{dtype:?} weight {weight:?} {rows} rows {isa:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn results_do_not_depend_on_thread_count() {
    let mut rng = Rng::new(33);
    let m = QMatrix::from_f32(GgmlType::Q8_0, 101, 64, &random(&mut rng, 101 * 64, 0.2)).unwrap();
    let xs: Vec<Vec<f32>> = (0..5).map(|_| random(&mut rng, 64, 1.0)).collect();
    let isa = Isa::detect();
    let single = run(&m, &xs, &Pool::new(1), isa);
    for threads in [2, 3, 8, 13] {
        assert_eq!(
            run(&m, &xs, &Pool::new(threads), isa),
            single,
            "{threads} threads"
        );
    }
}

#[test]
fn batched_product_equals_one_vector_at_a_time() {
    let mut rng = Rng::new(34);
    let m = QMatrix::from_f32(GgmlType::Q4K, 37, 256, &random(&mut rng, 37 * 256, 0.2)).unwrap();
    let xs: Vec<Vec<f32>> = (0..4).map(|_| random(&mut rng, 256, 1.0)).collect();
    let pool = Pool::new(3);
    let batched = run(&m, &xs, &pool, Isa::detect());
    for (t, x) in xs.iter().enumerate() {
        let single = run(&m, std::slice::from_ref(x), &pool, Isa::detect());
        assert_eq!(&batched[t * 37..(t + 1) * 37], &single[..]);
    }
}

#[test]
fn constructor_rejects_bad_shapes() {
    assert!(QMatrix::new(GgmlType::Q8_0, 2, 32, vec![0; 10]).is_err());
    assert!(QMatrix::new(GgmlType::Q4K, 1, 128, vec![0; 144]).is_err());
    assert!(QMatrix::new(GgmlType::Other(7), 1, 32, vec![]).is_err());
    assert!(QMatrix::new(GgmlType::Q8_0, 4, 0, vec![]).is_err());
    assert!(QMatrix::new(GgmlType::Q4K, 0, 256, vec![]).is_err());
}

#[test]
fn f32_dot_matches_naive_sum_including_the_tail() {
    let mut rng = Rng::new(35);
    for len in [0, 1, 7, 8, 9, 100] {
        let a = random(&mut rng, len, 1.0);
        let b = random(&mut rng, len, 1.0);
        let naive: f64 = a
            .iter()
            .zip(&b)
            .map(|(x, y)| f64::from(*x) * f64::from(*y))
            .sum();
        assert!((f64::from(dot_scalar::dot_f32(&a, &b)) - naive).abs() < 1e-4);
    }
}

#[test]
fn every_token_count_and_ragged_row_count_gives_the_single_vector_result() {
    let mut rng = Rng::new(37);
    let pool = Pool::new(3);
    for (dtype, cols) in QUANTS.map(|d| (d, if unit(d) == 32 { 96 } else { 512 })) {
        for rows in [1, 4, 5, 11, 18] {
            let m =
                QMatrix::from_f32(dtype, rows, cols, &random(&mut rng, rows * cols, 0.3)).unwrap();
            let xs: Vec<Vec<f32>> = (0..13).map(|_| random(&mut rng, cols, 1.5)).collect();
            for isa in [Isa::Scalar, Isa::detect()] {
                let batched = run(&m, &xs, &pool, isa);
                for (t, x) in xs.iter().enumerate() {
                    let trailing = t >= xs.len() - xs.len() % 4;
                    let alone = if dtype == GgmlType::Q6K && !trailing {
                        vec![x.clone(); 4]
                    } else {
                        vec![x.clone()]
                    };
                    let single = run(&m, &alone, &pool, Isa::Scalar)[..rows].to_vec();
                    assert_eq!(
                        &batched[t * rows..(t + 1) * rows],
                        &single[..],
                        "{dtype:?} {rows} rows, token {t}, {isa:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn repacked_rows_dequantise_exactly_like_the_file_layout() {
    let mut rng = Rng::new(38);
    for (dtype, cols) in QUANTS.map(|d| (d, if unit(d) == 32 { 64 } else { 256 })) {
        let rows = 7;
        let values = random(&mut rng, rows * cols, 0.5);
        let mut file = Vec::new();
        for row in values.chunks_exact(cols) {
            crate::quant::quantize_row(dtype, row, &mut file).unwrap();
        }
        let m = QMatrix::new(dtype, rows, cols, file.clone()).unwrap();
        assert_eq!(m.byte_len(), file.len());
        let row_bytes = file.len() / rows;
        for r in 0..rows {
            let mut want = vec![0f32; cols];
            crate::quant::dequantize_row(
                dtype,
                &file[r * row_bytes..(r + 1) * row_bytes],
                &mut want,
            )
            .unwrap();
            let mut got = vec![0f32; cols];
            m.dequantize_row(r, &mut got).unwrap();
            assert_eq!(got, want, "{dtype:?} row {r}");
        }
    }
}

#[test]
fn repacking_random_file_bytes_and_rebuilding_returns_them_exactly() {
    let mut rng = Rng::new(44);
    for dtype in QUANTS {
        for rows in [1, 3, 4, 5, 9] {
            let cols = unit(dtype) * 3;
            let data = raw_bytes(dtype, rows, cols, &mut rng, None);
            let m = QMatrix::new(dtype, rows, cols, data.clone()).unwrap();
            assert_eq!(m.file_bytes(), data, "{dtype:?} {rows} rows");
        }
    }
}

#[test]
fn f16_cache_reads_match_the_scalar_versions_bit_for_bit() {
    use crate::quant::f16::f32_to_f16;
    let mut rng = Rng::new(39);
    for len in [0, 1, 3, 4, 7, 8, 9, 16, 31, 64, 129] {
        let a = random(&mut rng, len, 2.0);
        let b: Vec<u16> = random(&mut rng, len, 3.0)
            .iter()
            .map(|v| f32_to_f16(*v))
            .collect();
        let seed = random(&mut rng, len, 1.0);
        let mut want = seed.clone();
        axpy_f16(Isa::Scalar, 0.37, &b, &mut want);
        for isa in Isa::available() {
            assert_eq!(
                dot_f32_f16(isa, &a, &b).to_bits(),
                dot_f32_f16(Isa::Scalar, &a, &b).to_bits(),
                "dot, length {len}, {isa:?}"
            );
            let mut got = seed.clone();
            axpy_f16(isa, 0.37, &b, &mut got);
            assert_eq!(bits(&got), bits(&want), "axpy, length {len}, {isa:?}");
        }
    }
}

#[test]
fn a_grouped_product_equals_the_separate_products() {
    let mut rng = Rng::new(40);
    let pool = Pool::new(5);
    let isa = Isa::detect();
    let shapes = [
        (GgmlType::Q8_0, 37),
        (GgmlType::Q8_0, 128),
        (GgmlType::Q4K, 9),
    ];
    let mats: Vec<QMatrix> = shapes
        .iter()
        .map(|(dtype, rows)| {
            let cols = if *dtype == GgmlType::Q4K { 256 } else { 64 };
            QMatrix::from_f32(*dtype, *rows, cols, &random(&mut rng, rows * cols, 0.3)).unwrap()
        })
        .collect();
    for (cols, subset) in [(64, [0usize, 1]), (256, [2, 2])] {
        let xs: Vec<Vec<f32>> = (0..6).map(|_| random(&mut rng, cols, 1.0)).collect();
        let acts: Vec<QuantizedActivation> = xs
            .iter()
            .map(|x| {
                let mut a = QuantizedActivation::default();
                a.quantize(x);
                a
            })
            .collect();
        let inputs: Vec<Input> = xs.iter().zip(&acts).map(|(x, q)| Input { x, q }).collect();
        let group: Vec<&QMatrix> = subset.iter().map(|i| &mats[*i]).collect();
        let mut outs: Vec<Vec<f32>> = group.iter().map(|m| vec![0f32; 6 * m.rows]).collect();
        let mut slices: Vec<&mut [f32]> = outs.iter_mut().map(Vec::as_mut_slice).collect();
        QMatrix::matmul_group(&group, &mut slices, &inputs, &pool, isa);
        for (m, got) in group.iter().zip(&outs) {
            let mut want = vec![0f32; 6 * m.rows];
            m.matmul(&inputs, &mut want, &pool, isa);
            assert_eq!(got, &want);
        }
    }
}

#[test]
fn quantised_products_equal_an_f64_product_of_the_quantised_operands() {
    let mut rng = Rng::new(41);
    let pool = Pool::new(2);
    for dtype in QUANTS {
        let cols = 2048;
        let rows = 13;
        let m = QMatrix::from_f32(dtype, rows, cols, &random(&mut rng, rows * cols, 0.1)).unwrap();
        let xs: Vec<Vec<f32>> = (0..9).map(|_| random(&mut rng, cols, 1.0)).collect();
        let mut row = vec![0f32; cols];
        for isa in [Isa::Scalar, Isa::detect()] {
            let got = run(&m, &xs, &pool, isa);
            for (t, x) in xs.iter().enumerate() {
                let mut act = QuantizedActivation::default();
                act.quantize(x);
                for r in 0..rows {
                    m.dequantize_row(r, &mut row).unwrap();
                    let want: f64 = row
                        .iter()
                        .enumerate()
                        .map(|(i, w)| {
                            let (scale, q) = if m.reads_super_activation() {
                                (act.k.scales[i / 256], act.k.qs[i])
                            } else {
                                (act.scales[i / 32], act.qs[i])
                            };
                            f64::from(*w) * f64::from(scale) * f64::from(q)
                        })
                        .sum();
                    let magnitude: f64 = row
                        .iter()
                        .zip(x)
                        .map(|(w, v)| f64::from(w.abs()) * f64::from(v.abs()))
                        .sum();
                    let diff = (f64::from(got[t * rows + r]) - want).abs();
                    let tolerance = if matches!(dtype, GgmlType::Q4_1 | GgmlType::Q5_1) {
                        2e-3
                    } else {
                        1e-6
                    };
                    assert!(
                        diff <= magnitude * tolerance,
                        "{dtype:?} {isa:?} token {t} row {r}: {} vs {want}",
                        got[t * rows + r]
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "timing probe: cargo test --release kernel::tests::probe -- --ignored --nocapture"]
fn probe_matmul_throughput() {
    let mut rng = Rng::new(36);
    let pool = Pool::new(1);
    println!("available instruction sets: {:?}", Isa::available());
    for (isa, (dtype, cols)) in Isa::available()
        .into_iter()
        .flat_map(|isa| [(GgmlType::Q8_0, 2048), (GgmlType::Q4K, 2048)].map(|shape| (isa, shape)))
    {
        let rows = 2048;
        let m = QMatrix::from_f32(dtype, rows, cols, &random(&mut rng, rows * cols, 0.1)).unwrap();
        for tokens in [1usize, 4, 128] {
            let xs: Vec<Vec<f32>> = (0..tokens).map(|_| random(&mut rng, cols, 1.0)).collect();
            let acts: Vec<QuantizedActivation> = xs
                .iter()
                .map(|x| {
                    let mut a = QuantizedActivation::default();
                    a.quantize(x);
                    a
                })
                .collect();
            let inputs: Vec<Input> = xs.iter().zip(&acts).map(|(x, q)| Input { x, q }).collect();
            let mut out = vec![0f32; tokens * rows];
            let mut best = f64::MAX;
            for _ in 0..25 {
                let start = std::time::Instant::now();
                m.matmul(&inputs, &mut out, &pool, isa);
                best = best.min(start.elapsed().as_secs_f64());
            }
            let macs = (rows * cols * tokens) as f64;
            println!(
                "{isa:?} {dtype:?} tokens {tokens:3}: best {:.3} ms, {:.1} GMAC/s",
                best * 1e3,
                macs / best / 1e9
            );
        }
    }
}
