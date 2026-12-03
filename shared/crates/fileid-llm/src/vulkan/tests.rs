// SPDX-License-Identifier: Apache-2.0
use std::sync::Arc;

use super::device::{Buffer, Context, Kind};
use super::kernels::Kernels;
use super::matrix::{Act, Format, Matrix};
use crate::gguf::GgmlType;
use crate::quant::activation::QuantizedActivation;
use crate::quant::f16::f32_to_f16;
use crate::quant::{self, q4_k};
use crate::rng::Rng;

/// Opens a device, or reports why the test is skipped. `FILEID_REQUIRE_VULKAN=1` (set in CI,
/// where lavapipe is installed) turns a missing device into a failure.
fn device() -> Option<Arc<Context>> {
    match Context::open(true) {
        Ok(ctx) => Some(ctx),
        Err(e) => {
            assert!(
                std::env::var_os("FILEID_REQUIRE_VULKAN").is_none(),
                "Vulkan is required here: {e}"
            );
            eprintln!("skipped: {e}");
            None
        }
    }
}

fn f32_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn read_f32(ctx: &Arc<Context>, buffer: &Buffer, count: usize) -> Vec<f32> {
    let mut bytes = vec![0u8; count * 4];
    ctx.download(buffer, 0, &mut bytes).unwrap();
    bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

fn random_weights(format: Format, rows: usize, cols: usize, rng: &mut Rng) -> Vec<u8> {
    match format {
        Format::Q8_0 | Format::Q4K => {
            let dtype = if format == Format::Q8_0 {
                GgmlType::Q8_0
            } else {
                GgmlType::Q4K
            };
            let mut data = Vec::new();
            for _ in 0..rows {
                let row: Vec<f32> = (0..cols).map(|_| rng.next_normal()).collect();
                quant::quantize_row(dtype, &row, &mut data).unwrap();
            }
            data
        }
        Format::Q6K => {
            let mut data = Vec::new();
            for _ in 0..rows * cols / 256 {
                let mut block: Vec<u8> = (0..192)
                    .map(|_| (rng.next_normal() * 90.0) as i64 as u8)
                    .collect();
                block.extend((0..16).map(|_| (rng.next_normal() * 12.0) as i8 as u8));
                block.extend_from_slice(
                    &f32_to_f16(0.004 + 0.002 * rng.next_normal().abs()).to_le_bytes(),
                );
                data.extend(block);
            }
            data
        }
    }
}

fn dtype_of(format: Format) -> GgmlType {
    match format {
        Format::Q8_0 => GgmlType::Q8_0,
        Format::Q4K => GgmlType::Q4K,
        Format::Q6K => GgmlType::Q6K,
    }
}

/// Reference product in f64: dequantised weights against the dequantised CPU activation form.
fn reference(format: Format, rows: usize, cols: usize, data: &[u8], x: &[f32]) -> Vec<f64> {
    let row_bytes = dtype_of(format).row_bytes(cols).unwrap();
    let tokens = x.len() / cols;
    let mut weights = vec![0f32; cols];
    let mut out = vec![0f64; tokens * rows];
    let acts: Vec<Vec<f32>> = x
        .chunks_exact(cols)
        .map(|row| {
            let mut act = QuantizedActivation::default();
            act.quantize(row);
            if format == Format::Q8_0 {
                act.qs
                    .iter()
                    .enumerate()
                    .map(|(i, q)| f32::from(*q) * act.scales[i / 32])
                    .collect()
            } else {
                act.k
                    .qs
                    .iter()
                    .enumerate()
                    .map(|(i, q)| f32::from(*q) * act.k.scales[i / 256])
                    .collect()
            }
        })
        .collect();
    for r in 0..rows {
        quant::dequantize_row(
            dtype_of(format),
            &data[r * row_bytes..(r + 1) * row_bytes],
            &mut weights,
        )
        .unwrap();
        for (t, a) in acts.iter().enumerate() {
            out[t * rows + r] = weights
                .iter()
                .zip(a)
                .map(|(w, a)| f64::from(*w) * f64::from(*a))
                .sum();
        }
    }
    out
}

fn gpu_product(
    ctx: &Arc<Context>,
    format: Format,
    (rows, cols): (usize, usize),
    data: &[u8],
    x: &[f32],
) -> Vec<f32> {
    let tokens = x.len() / cols;
    let kernels = Kernels::new(ctx).unwrap();
    let act = Act::new(ctx, tokens, cols).unwrap();
    let out = Buffer::new(ctx, tokens * rows * 4, Kind::Device).unwrap();
    let xbuf = Buffer::new(ctx, x.len() * 4, Kind::Device).unwrap();
    ctx.upload(&xbuf, 0, &f32_bytes(x)).unwrap();
    let matrix = Matrix::new(ctx, dtype_of(format), (rows, cols), data, (&act, &out)).unwrap();
    let qa = ctx.bindings(&[&xbuf, &act.qa, &act.sa]).unwrap();
    let qb = ctx.bindings(&[&xbuf, &act.qb, &act.sb, &act.sums]).unwrap();
    ctx.run(|r| {
        if format == Format::Q8_0 {
            let groups = tokens * cols / 32;
            r.dispatch(
                &kernels.quant_a,
                qa,
                &[groups as u32],
                [groups.div_ceil(64) as u32, 1, 1],
            );
        } else {
            let blocks = tokens * cols / 256;
            r.dispatch(
                &kernels.quant_b,
                qb,
                &[blocks as u32],
                [blocks.div_ceil(64) as u32, 1, 1],
            );
        }
        r.barrier();
        let (pipeline, tile) = kernels.product(format).select(tokens);
        for part in &matrix.parts {
            r.dispatch(
                pipeline,
                part.set,
                &[
                    part.rows as u32,
                    cols as u32,
                    tokens as u32,
                    rows as u32,
                    part.first_row as u32,
                    0,
                ],
                [
                    part.rows.div_ceil(tile[0] as usize) as u32,
                    tokens.div_ceil(tile[1] as usize) as u32,
                    1,
                ],
            );
        }
        Ok(())
    })
    .unwrap();
    read_f32(ctx, &out, tokens * rows)
}

fn check_product(format: Format, rows: usize, cols: usize, tokens: usize) {
    let Some(ctx) = device() else { return };
    let mut rng = Rng::new(7 + rows as u64);
    let data = random_weights(format, rows, cols, &mut rng);
    let x: Vec<f32> = (0..tokens * cols)
        .map(|_| rng.next_normal() * 1.5)
        .collect();
    let want = reference(format, rows, cols, &data, &x);
    let got = gpu_product(&ctx, format, (rows, cols), &data, &x);
    let scale = want.iter().fold(0f64, |m, v| m.max(v.abs()));
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        assert!(
            (f64::from(*g) - w).abs() <= 2e-5 * scale + 1e-6,
            "{format:?} {rows}x{cols} tokens {tokens} element {i}: gpu {g} want {w}"
        );
    }
}

#[test]
fn q8_0_products_match_the_reference_for_decode_and_batches() {
    for tokens in [1, 3, 8, 11] {
        check_product(Format::Q8_0, 37, 256, tokens);
    }
}

#[test]
fn q4_k_products_match_the_reference_for_decode_and_batches() {
    for tokens in [1, 2, 9] {
        check_product(Format::Q4K, 21, 512, tokens);
    }
}

#[test]
fn q6_k_products_match_the_reference_for_decode_and_batches() {
    for tokens in [1, 2, 9] {
        check_product(Format::Q6K, 21, 512, tokens);
    }
}

#[test]
fn products_over_a_wide_shared_dimension_split_across_all_invocations() {
    check_product(Format::Q8_0, 6, 4096, 2);
    check_product(Format::Q4K, 6, 4096, 1);
    check_product(Format::Q6K, 6, 4096, 1);
}

/// Scales may differ in the last place: GPU division is not required to round correctly.
fn assert_scales_close(got: &[f32], want: &[f32], form: &str, row: usize) {
    for (g, w) in got.iter().zip(want) {
        assert!(
            (g - w).abs() <= w.abs() * 4e-7,
            "scale {form} row {row}: {g} vs {w}"
        );
    }
}

#[test]
fn activation_integers_are_identical_to_the_cpu_forms() {
    let Some(ctx) = device() else { return };
    let kernels = Kernels::new(&ctx).unwrap();
    let mut rng = Rng::new(99);
    let (tokens, width) = (5, 512);
    let mut x: Vec<f32> = (0..tokens * width)
        .map(|_| rng.next_normal() * 3.0)
        .collect();
    x[0..8].copy_from_slice(&[0.5, 1.5, 2.5, -0.5, -1.5, -2.5, 127.0, 1e-9]);
    x[width..2 * width].fill(0.0);
    let act = Act::new(&ctx, tokens, width).unwrap();
    let xbuf = Buffer::new(&ctx, x.len() * 4, Kind::Device).unwrap();
    ctx.upload(&xbuf, 0, &f32_bytes(&x)).unwrap();
    let qa = ctx.bindings(&[&xbuf, &act.qa, &act.sa]).unwrap();
    let qb = ctx.bindings(&[&xbuf, &act.qb, &act.sb, &act.sums]).unwrap();
    ctx.run(|r| {
        let groups = tokens * width / 32;
        r.dispatch(
            &kernels.quant_a,
            qa,
            &[groups as u32],
            [groups.div_ceil(64) as u32, 1, 1],
        );
        let blocks = tokens * width / 256;
        r.dispatch(
            &kernels.quant_b,
            qb,
            &[blocks as u32],
            [blocks.div_ceil(64) as u32, 1, 1],
        );
        Ok(())
    })
    .unwrap();
    let mut qa_bytes = vec![0u8; tokens * width];
    ctx.download(&act.qa, 0, &mut qa_bytes).unwrap();
    let mut qb_bytes = vec![0u8; tokens * width];
    ctx.download(&act.qb, 0, &mut qb_bytes).unwrap();
    let scales_a = read_f32(&ctx, &act.sa, tokens * width / 32);
    let scales_b = read_f32(&ctx, &act.sb, tokens * width / 256);
    let mut sums = vec![0u8; tokens * width / 32 * 4];
    ctx.download(&act.sums, 0, &mut sums).unwrap();
    for (t, row) in x.chunks_exact(width).enumerate() {
        let mut cpu = QuantizedActivation::default();
        cpu.quantize(row);
        let a: Vec<i8> = qa_bytes[t * width..(t + 1) * width]
            .iter()
            .map(|b| *b as i8)
            .collect();
        assert_eq!(a, cpu.qs, "form A row {t}");
        assert_scales_close(
            &scales_a[t * width / 32..(t + 1) * width / 32],
            &cpu.scales,
            "A",
            t,
        );
        let b: Vec<i8> = qb_bytes[t * width..(t + 1) * width]
            .iter()
            .map(|b| *b as i8)
            .collect();
        assert_eq!(b, cpu.k.qs, "form B row {t}");
        assert_scales_close(
            &scales_b[t * width / 256..(t + 1) * width / 256],
            &cpu.k.scales,
            "B",
            t,
        );
        for (g, want) in cpu.k.sums.iter().enumerate() {
            let at = (t * width / 32 + g) * 4;
            assert_eq!(
                i32::from_le_bytes(sums[at..at + 4].try_into().unwrap()),
                *want
            );
        }
    }
}

#[test]
fn q4_k_scale_unpacking_in_the_shader_matches_the_crate() {
    let sc = [1u8, 63, 2, 33, 45, 17, 60, 9];
    let mins = [5u8, 0, 62, 31, 12, 63, 7, 40];
    let (a, b) = q4_k::unpack_scales(&q4_k::pack_scales(&sc, &mins));
    assert_eq!((a, b), (sc, mins));
}

#[test]
fn a_context_reports_a_device() {
    let Some(ctx) = device() else { return };
    let info = ctx.info();
    eprintln!(
        "{} (type {}, vendor {:#x}, max storage range {})",
        info.name, info.device_type, info.vendor_id, info.max_storage_buffer_range
    );
    assert!(!info.name.is_empty());
    assert!(info.max_storage_buffer_range >= 1 << 27);
    assert!(info.max_compute_invocations >= 128);
}

#[test]
fn buffers_round_trip_through_staging_in_pieces_larger_than_the_staging_buffer() {
    let Some(ctx) = device() else { return };
    let n = (40 << 20) + 12;
    let data: Vec<u8> = (0..n).map(|i| (i * 31 % 251) as u8).collect();
    let buffer = Buffer::new(&ctx, n, Kind::Device).unwrap();
    ctx.upload(&buffer, 0, &data).unwrap();
    let mut back = vec![0u8; n];
    ctx.download(&buffer, 0, &mut back).unwrap();
    assert!(back == data);
}

fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(block[4 * i..4 * i + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

#[test]
fn checked_in_spirv_matches_the_recorded_digests() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/vulkan/shaders");
    let digests = std::fs::read_to_string(dir.join("DIGESTS")).unwrap();
    let mut seen = 0;
    for line in digests.lines() {
        let parts: Vec<&str> = line.split(' ').collect();
        let (name, spv_digest, source_digest) = (parts[0], parts[1], parts[3]);
        let stem = name.trim_end_matches(".spv");
        let spv = std::fs::read(dir.join("spv").join(name)).unwrap();
        assert_eq!(
            &spv[..4],
            &0x0723_0203u32.to_le_bytes(),
            "{name} is not SPIR-V"
        );
        assert_eq!(sha256(&spv), spv_digest, "{name}");
        let source = std::fs::read(dir.join(format!("{stem}.comp"))).unwrap();
        assert_eq!(
            sha256(&source),
            source_digest,
            "{stem}.comp changed without rebuilding the SPIR-V"
        );
        seen += 1;
    }
    assert_eq!(
        seen,
        std::fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|x| x == "comp")
            })
            .count()
    );
}

#[test]
fn sha256_matches_a_known_vector() {
    assert_eq!(
        sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn rms_norm_matches_the_cpu_to_float_precision() {
    let Some(ctx) = device() else { return };
    let kernels = Kernels::new(&ctx).unwrap();
    let mut rng = Rng::new(5);
    let (rows, n) = (4, 2048);
    let x: Vec<f32> = (0..rows * n).map(|_| rng.next_normal() * 3.0).collect();
    let w: Vec<f32> = (0..n).map(|_| 1.0 + rng.next_normal() * 0.1).collect();
    let xb = Buffer::new(&ctx, x.len() * 4, Kind::Device).unwrap();
    let wb = Buffer::new(&ctx, n * 4, Kind::Device).unwrap();
    let yb = Buffer::new(&ctx, x.len() * 4, Kind::Device).unwrap();
    ctx.upload(&xb, 0, &f32_bytes(&x)).unwrap();
    ctx.upload(&wb, 0, &f32_bytes(&w)).unwrap();
    let set = ctx.bindings(&[&xb, &wb, &yb]).unwrap();
    ctx.run(|r| {
        r.dispatch(
            &kernels.rmsnorm,
            set,
            &[n as u32, 1e-6f32.to_bits(), 0, 0],
            [rows as u32, 1, 1],
        );
        Ok(())
    })
    .unwrap();
    let got = read_f32(&ctx, &yb, x.len());
    let mut worst = 0f32;
    for (row, out) in x.chunks_exact(n).zip(got.chunks_exact(n)) {
        let mut want = vec![0f32; n];
        crate::model::rms_norm_for_tests(row, &w, 1e-6, &mut want);
        for (a, b) in want.iter().zip(out) {
            worst = worst.max((a - b).abs() / a.abs().max(1e-3));
        }
    }
    eprintln!("rms norm worst relative difference {worst:.2e}");
    assert!(worst < 5e-6, "{worst}");
}

fn half_bits(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| f32_to_f16(*v).to_le_bytes())
        .collect()
}

fn half_value(bits: &[u8], index: usize) -> f64 {
    f64::from(crate::quant::f16::f16_to_f32(u16::from_le_bytes([
        bits[2 * index],
        bits[2 * index + 1],
    ])))
}

fn push_u32(values: &[u32]) -> Vec<u32> {
    values.to_vec()
}

#[test]
fn attention_matches_a_float64_reference_across_cache_tiles_and_grouped_heads() {
    let Some(ctx) = device() else { return };
    let kernels = Kernels::new(&ctx).unwrap();
    let mut rng = Rng::new(31);
    let (n_heads, n_kv, hd, max_ctx) = (6usize, 2usize, 128usize, 512usize);
    for (start, tokens) in [(0usize, 1usize), (0, 7), (200, 5), (300, 1), (128, 3)] {
        let total = start + tokens;
        let keys: Vec<f32> = (0..n_kv * max_ctx * hd)
            .map(|_| rng.next_normal())
            .collect();
        let values: Vec<f32> = (0..n_kv * max_ctx * hd)
            .map(|_| rng.next_normal())
            .collect();
        let q: Vec<f32> = (0..tokens * n_heads * hd)
            .map(|_| rng.next_normal())
            .collect();
        let (kb, vb) = (half_bits(&keys), half_bits(&values));
        let kbuf = Buffer::new(&ctx, kb.len(), Kind::Device).unwrap();
        let vbuf = Buffer::new(&ctx, vb.len(), Kind::Device).unwrap();
        ctx.upload(&kbuf, 0, &kb).unwrap();
        ctx.upload(&vbuf, 0, &vb).unwrap();
        let qbuf = Buffer::new(&ctx, q.len() * 4, Kind::Device).unwrap();
        ctx.upload(&qbuf, 0, &f32_bytes(&q)).unwrap();
        let obuf = Buffer::new(&ctx, q.len() * 4, Kind::Device).unwrap();
        let set = ctx.bindings(&[&qbuf, &kbuf, &vbuf, &obuf]).unwrap();
        let scale = 1.0f32 / (hd as f32).sqrt();
        ctx.run(|r| {
            r.dispatch(
                &kernels.attention,
                set,
                &push_u32(&[
                    n_heads as u32,
                    n_kv as u32,
                    hd as u32,
                    start as u32,
                    max_ctx as u32,
                    scale.to_bits(),
                ]),
                [n_heads as u32, tokens as u32, 1],
            );
            Ok(())
        })
        .unwrap();
        let got = read_f32(&ctx, &obuf, q.len());
        let mut worst = 0f64;
        for t in 0..tokens {
            for h in 0..n_heads {
                let kvh = h / (n_heads / n_kv);
                let ctx_len = start + t + 1;
                let qv = &q[(t * n_heads + h) * hd..][..hd];
                let scores: Vec<f64> = (0..ctx_len)
                    .map(|p| {
                        (0..hd)
                            .map(|d| {
                                f64::from(qv[d]) * half_value(&kb, (kvh * max_ctx + p) * hd + d)
                            })
                            .sum::<f64>()
                            * f64::from(scale)
                    })
                    .collect();
                let m = scores.iter().fold(f64::MIN, |a, b| a.max(*b));
                let exps: Vec<f64> = scores.iter().map(|s| (s - m).exp()).collect();
                let sum: f64 = exps.iter().sum();
                for d in 0..hd {
                    let want: f64 = (0..ctx_len)
                        .map(|p| exps[p] / sum * half_value(&vb, (kvh * max_ctx + p) * hd + d))
                        .sum();
                    let have = f64::from(got[(t * n_heads + h) * hd + d]);
                    worst = worst.max((want - have).abs());
                }
            }
        }
        eprintln!(
            "attention start {start} tokens {tokens} total {total}: worst abs error {worst:.2e}"
        );
        assert!(worst < 2e-5, "start {start} tokens {tokens}: {worst}");
    }
}

#[test]
fn norm_rope_and_cache_write_match_a_float64_reference() {
    let Some(ctx) = device() else { return };
    let kernels = Kernels::new(&ctx).unwrap();
    let mut rng = Rng::new(77);
    let (n_heads, n_kv, hd, max_ctx, start, tokens) =
        (4usize, 2usize, 128usize, 64usize, 5usize, 3usize);
    let q: Vec<f32> = (0..tokens * n_heads * hd)
        .map(|_| rng.next_normal() * 2.0)
        .collect();
    let k: Vec<f32> = (0..tokens * n_kv * hd)
        .map(|_| rng.next_normal() * 2.0)
        .collect();
    let v: Vec<f32> = (0..tokens * n_kv * hd).map(|_| rng.next_normal()).collect();
    let norms: Vec<f32> = (0..2 * hd).map(|_| 1.0 + rng.next_normal() * 0.2).collect();
    let pairs = hd / 2;
    let mut rot = Vec::new();
    let mut angles = Vec::new();
    for t in 0..tokens {
        let row: Vec<f32> = (0..pairs)
            .map(|j| (t as f32 + 1.0) * 0.37 * (j as f32 + 1.0).recip())
            .collect();
        rot.extend(row.iter().map(|a| a.cos()));
        rot.extend(row.iter().map(|a| a.sin()));
        angles.push(row);
    }
    let make = |data: &[f32]| {
        let b = Buffer::new(&ctx, data.len() * 4, Kind::Device).unwrap();
        ctx.upload(&b, 0, &f32_bytes(data)).unwrap();
        b
    };
    let (qb, kb, vb, nb, rb) = (make(&q), make(&k), make(&v), make(&norms), make(&rot));
    let cache_bytes = n_kv * max_ctx * hd * 2;
    let kc = Buffer::new(&ctx, cache_bytes, Kind::Device).unwrap();
    let vc = Buffer::new(&ctx, cache_bytes, Kind::Device).unwrap();
    let set = ctx.bindings(&[&qb, &kb, &vb, &nb, &rb, &kc, &vc]).unwrap();
    ctx.run(|r| {
        r.dispatch(
            &kernels.qk_norm_rope,
            set,
            &[
                n_heads as u32,
                n_kv as u32,
                hd as u32,
                start as u32,
                max_ctx as u32,
                1e-6f32.to_bits(),
            ],
            [(n_heads + 2 * n_kv) as u32, tokens as u32, 1],
        );
        Ok(())
    })
    .unwrap();
    let got_q = read_f32(&ctx, &qb, q.len());
    let mut got_k = vec![0u8; cache_bytes];
    ctx.download(&kc, 0, &mut got_k).unwrap();
    let mut got_v = vec![0u8; cache_bytes];
    ctx.download(&vc, 0, &mut got_v).unwrap();
    let process = |row: &[f32], weights: &[f32], t: usize| -> Vec<f64> {
        let mean = row.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / hd as f64;
        let scale = 1.0 / (mean + 1e-6).sqrt();
        let y: Vec<f64> = row
            .iter()
            .zip(weights)
            .map(|(x, w)| f64::from(*x) * scale * f64::from(*w))
            .collect();
        let mut out = y.clone();
        for j in 0..pairs {
            let (c, s) = (f64::from(angles[t][j]).cos(), f64::from(angles[t][j]).sin());
            out[j] = y[j] * c - y[j + pairs] * s;
            out[j + pairs] = y[j] * s + y[j + pairs] * c;
        }
        out
    };
    let mut worst_q = 0f64;
    let mut worst_k = 0f64;
    let mut worst_v = 0f64;
    for t in 0..tokens {
        for h in 0..n_heads {
            let want = process(&q[(t * n_heads + h) * hd..][..hd], &norms[..hd], t);
            for d in 0..hd {
                worst_q =
                    worst_q.max((want[d] - f64::from(got_q[(t * n_heads + h) * hd + d])).abs());
            }
        }
        for h in 0..n_kv {
            let want = process(&k[(t * n_kv + h) * hd..][..hd], &norms[hd..], t);
            for d in 0..hd {
                let have = half_value(&got_k, (h * max_ctx + start + t) * hd + d);
                worst_k = worst_k.max((want[d] - have).abs() / want[d].abs().max(1.0));
                let want_v = f64::from(v[(t * n_kv + h) * hd + d]);
                let have_v = half_value(&got_v, (h * max_ctx + start + t) * hd + d);
                worst_v = worst_v.max((want_v - have_v).abs() / want_v.abs().max(1.0));
            }
        }
    }
    eprintln!("norm+rope worst: q {worst_q:.2e} k(f16) {worst_k:.2e} v(f16) {worst_v:.2e}");
    assert!(worst_q < 5e-5, "{worst_q}");
    assert!(worst_k < 1e-3 && worst_v < 1e-3, "{worst_k} {worst_v}");
}

#[test]
fn swiglu_and_add_match_the_formulas() {
    let Some(ctx) = device() else { return };
    let kernels = Kernels::new(&ctx).unwrap();
    let mut rng = Rng::new(3);
    let n = 1000;
    let gate: Vec<f32> = (0..n).map(|_| rng.next_normal() * 3.0).collect();
    let up: Vec<f32> = (0..n).map(|_| rng.next_normal()).collect();
    let extra: Vec<f32> = (0..n + 10).map(|_| rng.next_normal()).collect();
    let (gb, ub) = (
        Buffer::new(&ctx, n * 4, Kind::Device).unwrap(),
        Buffer::new(&ctx, n * 4, Kind::Device).unwrap(),
    );
    ctx.upload(&gb, 0, &f32_bytes(&gate)).unwrap();
    ctx.upload(&ub, 0, &f32_bytes(&up)).unwrap();
    let out = Buffer::new(&ctx, n * 4, Kind::Device).unwrap();
    let eb = Buffer::new(&ctx, (n + 10) * 4, Kind::Device).unwrap();
    ctx.upload(&eb, 0, &f32_bytes(&extra)).unwrap();
    let xb = Buffer::new(&ctx, n * 4, Kind::Device).unwrap();
    ctx.upload(&xb, 0, &f32_bytes(&gate)).unwrap();
    let s1 = ctx.bindings(&[&gb, &ub, &out]).unwrap();
    let s2 = ctx.bindings(&[&xb, &eb]).unwrap();
    ctx.run(|r| {
        r.dispatch(
            &kernels.swiglu,
            s1,
            &[n as u32],
            [n.div_ceil(256) as u32, 1, 1],
        );
        r.dispatch(
            &kernels.add,
            s2,
            &[n as u32, 10],
            [n.div_ceil(256) as u32, 1, 1],
        );
        Ok(())
    })
    .unwrap();
    for (i, v) in read_f32(&ctx, &out, n).iter().enumerate() {
        let g = f64::from(gate[i]);
        let want = g / (1.0 + (-g).exp()) * f64::from(up[i]);
        assert!(
            (f64::from(*v) - want).abs() <= want.abs() * 2e-6 + 1e-7,
            "swiglu {i}"
        );
    }
    for (i, v) in read_f32(&ctx, &xb, n).iter().enumerate() {
        assert_eq!(*v, gate[i] + extra[10 + i]);
    }
}
