// SPDX-License-Identifier: Apache-2.0
//! The vision kernels against float64 references, and whole GPU towers against the CPU towers on
//! miniature random-weight projectors of every family.

use std::io::Cursor;
use std::sync::Arc;

use super::device::{Buffer, Context, Kind};
use super::kernels::VisionKernels;
use super::matrix::{Format, repack};
use super::vision::GEMM_TILE;
use crate::gguf::{GgmlType, Gguf};
use crate::quant::{self, f16::f16_to_f32, f16::f32_to_f16};
use crate::rng::Rng;
use crate::vision::synthetic::{
    synthetic_mmproj, synthetic_pixtral_mmproj, synthetic_qwen25_mmproj, synthetic_siglip_mmproj,
};
use crate::vision::{
    ImageEmbeddings, ImageLimits, RgbImage, SiglipEncoder, VisionEncoder, preprocess,
};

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

fn bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn upload(ctx: &Arc<Context>, data: &[u8]) -> Buffer {
    let buffer = Buffer::new(ctx, data.len().max(16), Kind::Device).unwrap();
    if !data.is_empty() {
        ctx.upload(&buffer, 0, data).unwrap();
    }
    buffer
}

fn download(ctx: &Arc<Context>, buffer: &Buffer, count: usize) -> Vec<f32> {
    let mut raw = vec![0u8; count * 4];
    ctx.download(buffer, 0, &mut raw).unwrap();
    raw.chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

fn normals(rng: &mut Rng, n: usize, scale: f32) -> Vec<f32> {
    (0..n).map(|_| rng.next_normal() * scale).collect()
}

fn check_gemm(
    ctx: &Arc<Context>,
    kernels: &VisionKernels,
    dtype: GgmlType,
    (rows, cols): (usize, usize),
) {
    let mut rng = Rng::new(rows as u64 * 31 + cols as u64);
    let tokens = 75;
    let (stride, base) = (rows + 3, 2);
    let values = normals(&mut rng, rows * cols, 1.0);
    let mut file = Vec::new();
    for row in values.chunks_exact(cols) {
        quant::quantize_row(dtype, row, &mut file).unwrap();
    }
    let row_bytes = dtype.row_bytes(cols).unwrap();
    let mut weights = vec![0f32; rows * cols];
    for (src, dst) in file
        .chunks_exact(row_bytes)
        .zip(weights.chunks_exact_mut(cols))
    {
        quant::dequantize_row(dtype, src, dst).unwrap();
    }
    let (mut main, aux) = match dtype {
        GgmlType::Q8_0 => repack(Format::Q8_0, cols, rows, &file),
        _ => (file, Vec::new()),
    };
    main.resize(main.len().next_multiple_of(4), 0);
    let x = normals(&mut rng, tokens * cols, 1.5);
    let bias = normals(&mut rng, rows, 0.3);
    let start = normals(&mut rng, tokens * stride, 1.0);
    let (wb, ab, xb, bb) = (
        upload(ctx, &main),
        upload(ctx, &aux),
        upload(ctx, &bytes(&x)),
        upload(ctx, &bytes(&bias)),
    );
    let yb = upload(ctx, &bytes(&start));
    let set = ctx.bindings(&[&wb, &ab, &xb, &yb, &bb]).unwrap();
    let pipeline = match dtype {
        GgmlType::F32 => &kernels.gemm_f32,
        GgmlType::F16 => &kernels.gemm_f16,
        _ => &kernels.gemm_q8_0,
    };
    ctx.run(|r| {
        r.dispatch(
            pipeline,
            set,
            &[
                rows as u32,
                cols as u32,
                tokens as u32,
                stride as u32,
                base as u32,
                3,
                0,
            ],
            [
                rows.div_ceil(GEMM_TILE) as u32,
                tokens.div_ceil(GEMM_TILE) as u32,
                1,
            ],
        );
        Ok(())
    })
    .unwrap();
    let got = download(ctx, &yb, tokens * stride);
    let mut worst = 0f64;
    for t in 0..tokens {
        for (i, g) in got[t * stride..(t + 1) * stride].iter().enumerate() {
            let want = if (base..base + rows).contains(&i) {
                let row = i - base;
                let dot: f64 = (0..cols)
                    .map(|k| f64::from(weights[row * cols + k]) * f64::from(x[t * cols + k]))
                    .sum();
                dot + f64::from(bias[row]) + f64::from(start[t * stride + i])
            } else {
                f64::from(start[t * stride + i])
            };
            worst = worst.max((f64::from(*g) - want).abs() / (cols as f64).sqrt());
        }
    }
    eprintln!("gemm {dtype:?} {rows}x{cols}: worst scaled error {worst:.2e}");
    // f32 accumulation; the summation order depends on the driver's workgroup split, so leave room for rounding.
    assert!(worst < 4e-6, "{dtype:?}: {worst}");
}

#[test]
fn vision_products_match_a_float64_reference_for_every_weight_format() {
    let Some(ctx) = device() else { return };
    let kernels = VisionKernels::new(&ctx).unwrap();
    check_gemm(&ctx, &kernels, GgmlType::F32, (70, 37));
    check_gemm(&ctx, &kernels, GgmlType::F16, (67, 37));
    check_gemm(&ctx, &kernels, GgmlType::Q8_0, (130, 96));
}

#[test]
fn bidirectional_attention_matches_a_float64_reference_with_and_without_windows() {
    let Some(ctx) = device() else { return };
    let kernels = VisionKernels::new(&ctx).unwrap();
    let mut rng = Rng::new(8);
    for (n, heads, hd, windowed) in [
        (100usize, 3usize, 36usize, false),
        (77, 2, 128, true),
        (64, 4, 80, true),
    ] {
        let width = heads * hd;
        let stride = 3 * width;
        let qkv = normals(&mut rng, n * stride, 1.0);
        let mut spans = Vec::with_capacity(2 * n);
        let mut start = 0;
        while start < n {
            let end = (start + 1 + (rng.next_u64() % 40) as usize).min(n);
            for _ in start..end {
                spans.extend([start as u32, end as u32]);
            }
            start = end;
        }
        if !windowed {
            spans.clear();
            spans.extend(std::iter::repeat_n([0u32, n as u32], n).flatten());
        }
        let qb = upload(&ctx, &bytes(&qkv));
        let ob = upload(&ctx, &vec![0u8; n * width * 4]);
        let span_bytes: Vec<u8> = spans.iter().flat_map(|v| v.to_le_bytes()).collect();
        let sb = upload(&ctx, &span_bytes);
        let set = ctx.bindings(&[&qb, &ob, &sb]).unwrap();
        let scale = 1.0f32 / (hd as f32).sqrt();
        ctx.run(|r| {
            r.dispatch(
                &kernels.attention,
                set,
                &[
                    n as u32,
                    hd as u32,
                    stride as u32,
                    0,
                    width as u32,
                    2 * width as u32,
                    width as u32,
                    scale.to_bits(),
                    u32::from(windowed),
                ],
                [n.div_ceil(32) as u32, heads as u32, 1],
            );
            Ok(())
        })
        .unwrap();
        let got = download(&ctx, &ob, n * width);
        let mut worst = 0f64;
        for t in 0..n {
            let (lo, hi) = (spans[2 * t] as usize, spans[2 * t + 1] as usize);
            for h in 0..heads {
                let q = &qkv[t * stride + h * hd..][..hd];
                let scores: Vec<f64> = (lo..hi)
                    .map(|p| {
                        let k = &qkv[p * stride + width + h * hd..][..hd];
                        q.iter()
                            .zip(k)
                            .map(|(a, b)| f64::from(*a) * f64::from(*b))
                            .sum::<f64>()
                            * f64::from(scale)
                    })
                    .collect();
                let m = scores.iter().fold(f64::MIN, |a, b| a.max(*b));
                let e: Vec<f64> = scores.iter().map(|s| (s - m).exp()).collect();
                let sum: f64 = e.iter().sum();
                for d in 0..hd {
                    let want: f64 = (lo..hi)
                        .zip(&e)
                        .map(|(p, w)| w / sum * f64::from(qkv[p * stride + 2 * width + h * hd + d]))
                        .sum();
                    let have = f64::from(got[t * width + h * hd + d]);
                    worst = worst.max((want - have).abs());
                }
            }
        }
        eprintln!("attention n {n} heads {heads} hd {hd} windowed {windowed}: worst {worst:.2e}");
        assert!(worst < 2e-5, "{worst}");
    }
}

#[test]
fn norms_rotary_activations_and_pooling_match_the_formulas() {
    let Some(ctx) = device() else { return };
    let kernels = VisionKernels::new(&ctx).unwrap();
    let mut rng = Rng::new(21);
    let (rows, width) = (5usize, 300usize);
    let x: Vec<f32> = normals(&mut rng, rows * width, 2.0)
        .iter()
        .map(|v| v + 0.7)
        .collect();
    let w = normals(&mut rng, width, 0.2)
        .iter()
        .map(|v| v + 1.0)
        .collect::<Vec<_>>();
    let b = normals(&mut rng, width, 0.1);
    let (xb, wb, bb) = (
        upload(&ctx, &bytes(&x)),
        upload(&ctx, &bytes(&w)),
        upload(&ctx, &bytes(&b)),
    );
    let yb = upload(&ctx, &vec![0u8; x.len() * 4]);
    let ln = ctx.bindings(&[&xb, &wb, &bb, &yb]).unwrap();

    let gelu_in: Vec<f32> = (0..2000).map(|i| (i as f32 - 1000.0) * 0.013).collect();
    let up = normals(&mut rng, 2000, 1.0);
    let gb = upload(&ctx, &bytes(&gelu_in));
    let sb = upload(&ctx, &bytes(&gelu_in));
    let ub = upload(&ctx, &bytes(&up));
    let gelu = ctx.bindings(&[&gb]).unwrap();
    let silu = ctx.bindings(&[&sb, &ub]).unwrap();

    let (grid, k, pw) = (6usize, 3usize, 40usize);
    let patches = normals(&mut rng, grid * grid * pw, 1.0);
    let pb = upload(&ctx, &bytes(&patches));
    let pooled_b = upload(&ctx, &vec![0u8; (grid / k).pow(2) * pw * 4]);
    let pool = ctx.bindings(&[&pb, &pooled_b]).unwrap();

    let (tokens, heads, hd) = (3usize, 2usize, 8usize);
    let qkv = normals(&mut rng, tokens * 3 * heads * hd, 1.0);
    let angles = normals(&mut rng, tokens * hd / 2, 2.0);
    let mut rot: Vec<f32> = angles.iter().map(|a| a.cos()).collect();
    rot.extend(angles.iter().map(|a| a.sin()));
    let (rb, ob) = (
        upload(&ctx, &bytes(&rot)),
        [upload(&ctx, &bytes(&qkv)), upload(&ctx, &bytes(&qkv))],
    );
    let ropes = [
        ctx.bindings(&[&ob[0], &rb]).unwrap(),
        ctx.bindings(&[&ob[1], &rb]).unwrap(),
    ];
    ctx.run(|r| {
        r.dispatch(
            &kernels.layernorm,
            ln,
            &[width as u32, 1e-5f32.to_bits()],
            [rows as u32, 1, 1],
        );
        r.dispatch(&kernels.act, gelu, &[1000, 0], [4, 2, 1]);
        r.dispatch(&kernels.act, silu, &[1000, 1], [4, 2, 1]);
        r.dispatch(
            &kernels.pool,
            pool,
            &[pw as u32, grid as u32, k as u32],
            [1, (grid / k).pow(2) as u32, 1],
        );
        for (adjacent, set) in ropes.iter().enumerate() {
            r.dispatch(
                &kernels.rope,
                *set,
                &[
                    tokens as u32,
                    heads as u32,
                    hd as u32,
                    (3 * heads * hd) as u32,
                    0,
                    (heads * hd) as u32,
                    adjacent as u32,
                ],
                [1, tokens as u32, 1],
            );
        }
        Ok(())
    })
    .unwrap();

    let got = download(&ctx, &yb, x.len());
    let pool_cpu = crate::kernel::Pool::new(1);
    let want = crate::vision::math::layer_norm_rows(&pool_cpu, &x, width, &w, &b, 1e-5);
    let worst = got
        .iter()
        .zip(&want)
        .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(worst < 2e-5, "layer norm {worst}");

    let table = crate::vision::math::gelu_table();
    for (i, g) in download(&ctx, &gb, 2000).iter().enumerate() {
        let want = crate::vision::math::gelu_with(table, gelu_in[i]);
        let ulp = f16_to_f32(f32_to_f16(want.abs()) + 1) - want.abs();
        let tiny = g.abs().max(want.abs()) < 1e-6;
        assert!(
            (g - want).abs() <= ulp || tiny,
            "gelu({}) {g} vs {want}",
            gelu_in[i]
        );
    }
    for (i, s) in download(&ctx, &sb, 2000).iter().enumerate() {
        let v = f64::from(gelu_in[i]);
        let want = v / (1.0 + (-v).exp()) * f64::from(up[i]);
        assert!(
            (f64::from(*s) - want).abs() < 1e-5 * want.abs().max(1.0),
            "silu {i}"
        );
    }
    let pooled = download(&ctx, &pooled_b, (grid / k).pow(2) * pw);
    for (o, chunk) in pooled.chunks_exact(pw).enumerate() {
        let (oy, ox) = (o / (grid / k), o % (grid / k));
        for (d, v) in chunk.iter().enumerate() {
            let mut sum = 0f32;
            for ky in 0..k {
                for kx in 0..k {
                    sum += patches[((oy * k + ky) * grid + ox * k + kx) * pw + d];
                }
            }
            assert!((v - sum / (k * k) as f32).abs() < 1e-6);
        }
    }
    let pairs = hd / 2;
    for (adjacent, buffer) in ob.iter().enumerate() {
        let got = download(&ctx, buffer, qkv.len());
        for t in 0..tokens {
            for part in 0..3 {
                for h in 0..heads {
                    let at = t * 3 * heads * hd + part * heads * hd + h * hd;
                    for j in 0..pairs {
                        let (a, b) = if adjacent == 1 {
                            (at + 2 * j, at + 2 * j + 1)
                        } else {
                            (at + j, at + j + pairs)
                        };
                        let (c, s) = (rot[t * pairs + j], rot[(tokens + t) * pairs + j]);
                        let (want_a, want_b) = if part == 2 {
                            (qkv[a], qkv[b])
                        } else {
                            (qkv[a] * c - qkv[b] * s, qkv[a] * s + qkv[b] * c)
                        };
                        assert!((got[a] - want_a).abs() < 1e-5 && (got[b] - want_b).abs() < 1e-5);
                    }
                }
            }
        }
    }
}

fn picture(width: usize, height: usize, seed: u64) -> RgbImage {
    let mut rng = Rng::new(seed);
    let data = (0..width * height * 3)
        .map(|_| (rng.next_u64() & 0xff) as u8)
        .collect();
    RgbImage::new(width, height, data).unwrap()
}

/// Cosine similarity and largest absolute difference relative to the largest magnitude.
fn agreement(cpu: &[f32], gpu: &[f32]) -> (f64, f64) {
    assert_eq!(cpu.len(), gpu.len());
    let (mut dot, mut a, mut b, mut worst, mut scale) = (0f64, 0f64, 0f64, 0f64, 0f64);
    for (x, y) in cpu.iter().zip(gpu) {
        let (x, y) = (f64::from(*x), f64::from(*y));
        dot += x * y;
        a += x * x;
        b += y * y;
        worst = worst.max((x - y).abs());
        scale = scale.max(x.abs());
    }
    (dot / (a.sqrt() * b.sqrt()), worst / scale)
}

/// Smallest cosine and largest relative difference allowed against a CPU tower. The CPU rounds
/// activations to int8 before Q8_0 products and to half precision before SigLIP's, the GPU keeps
/// them in single precision, so those comparisons are looser than the exact ones.
#[derive(Clone, Copy)]
struct Bound(f64, f64);

const EXACT: Bound = Bound(0.999_999, 1e-3);
const INT8_ACTIVATIONS: Bound = Bound(0.9999, 3e-2);
const HALF_ACTIVATIONS: Bound = Bound(0.999_99, 5e-3);

fn compare(family: &str, cpu: &ImageEmbeddings, gpu: &ImageEmbeddings, bound: Bound) {
    assert_eq!(
        (cpu.grid_w, cpu.grid_h, cpu.width),
        (gpu.grid_w, gpu.grid_h, gpu.width)
    );
    assert_eq!(cpu.deepstack.len(), gpu.deepstack.len());
    let (cos, worst) = agreement(&cpu.interleaved(), &gpu.interleaved());
    eprintln!(
        "{family}: {} tokens, cosine {cos:.7}, max relative difference {worst:.2e}",
        cpu.tokens()
    );
    assert!(
        cos > bound.0 && worst < bound.1,
        "{family}: cosine {cos}, max {worst}"
    );
}

fn qwen_family(family: &str, file: &[u8], sizes: &[(usize, usize)], bound: Bound) {
    let Some(ctx) = device() else { return };
    let gguf = Gguf::read(file, file.len() as u64).unwrap();
    let cpu = VisionEncoder::load(&gguf, &mut Cursor::new(file), 2, None).unwrap();
    let exact = (cpu.config().projector == crate::vision::Projector::Qwen3)
        .then(|| VisionEncoder::load_with(&gguf, &mut Cursor::new(file), 2, None, true).unwrap());
    let gpu = VisionEncoder::load_vulkan(&gguf, &mut Cursor::new(file), ctx, 2).unwrap();
    assert!(gpu.vulkan_device().is_some() && cpu.vulkan_device().is_none());
    let limits = ImageLimits::default().for_projector(cpu.config().projector);
    for (i, (w, h)) in sizes.iter().enumerate() {
        let prepared = preprocess(&picture(*w, *h, i as u64 + 1), cpu.config(), limits).unwrap();
        let got = gpu.encode(&prepared).unwrap();
        compare(family, &cpu.encode(&prepared).unwrap(), &got, bound);
        if let Some(exact) = &exact {
            compare(
                &format!("{family} exact"),
                &exact.encode(&prepared).unwrap(),
                &got,
                EXACT,
            );
        }
    }
}

#[test]
fn the_qwen3_vl_tower_on_the_gpu_tracks_the_cpu() {
    qwen_family(
        "qwen3",
        &synthetic_mmproj(3).unwrap(),
        &[(30, 20), (64, 48), (100, 36)],
        INT8_ACTIVATIONS,
    );
}

#[test]
fn the_qwen25_vl_tower_with_windows_on_the_gpu_tracks_the_cpu() {
    qwen_family(
        "qwen2.5",
        &synthetic_qwen25_mmproj(5).unwrap(),
        &[(64, 48), (90, 70), (32, 32)],
        INT8_ACTIVATIONS,
    );
}

#[test]
fn the_pixtral_tower_on_the_gpu_tracks_the_cpu() {
    qwen_family(
        "pixtral",
        &synthetic_pixtral_mmproj(6).unwrap(),
        &[(64, 48), (40, 72)],
        EXACT,
    );
}

#[test]
fn the_siglip_tower_on_the_gpu_tracks_the_cpu() {
    let Some(ctx) = device() else { return };
    let file = synthetic_siglip_mmproj(7).unwrap();
    let gguf = Gguf::read(file.as_slice(), file.len() as u64).unwrap();
    let cpu = SiglipEncoder::load(&gguf, &mut Cursor::new(&file), 2, None).unwrap();
    let gpu = SiglipEncoder::load_vulkan(&gguf, &mut Cursor::new(&file), ctx, 2).unwrap();
    assert!(gpu.vulkan_device().is_some());
    for seed in 1..3 {
        let prepared = cpu.preprocess(&picture(50, 37, seed));
        let want = cpu.encode(&prepared).unwrap();
        let got = gpu.encode(&prepared).unwrap();
        let width = crate::vision::synthetic::PROJECTION;
        let as_embeddings = |main: Vec<f32>| ImageEmbeddings {
            grid_w: 4,
            grid_h: 4,
            width,
            main,
            deepstack: Vec::new(),
        };
        compare(
            "siglip",
            &as_embeddings(want),
            &as_embeddings(got),
            HALF_ACTIVATIONS,
        );
    }
}

#[test]
fn a_larger_image_after_a_smaller_one_regrows_the_work_buffers() {
    let Some(ctx) = device() else { return };
    let file = synthetic_mmproj(9).unwrap();
    let gguf = Gguf::read(file.as_slice(), file.len() as u64).unwrap();
    let exact = VisionEncoder::load_with(&gguf, &mut Cursor::new(&file), 2, None, true).unwrap();
    let gpu = VisionEncoder::load_vulkan(&gguf, &mut Cursor::new(&file), ctx, 2).unwrap();
    let limits = ImageLimits::default();
    for (w, h) in [(32, 32), (400, 300), (64, 64), (400, 300)] {
        let prepared = preprocess(&picture(w, h, 4), exact.config(), limits).unwrap();
        let (want, got) = (
            exact.encode(&prepared).unwrap(),
            gpu.encode(&prepared).unwrap(),
        );
        compare("qwen3 regrow", &want, &got, EXACT);
    }
}

/// Times one Q8_0 product the size of a Qwen3-VL-2B feed-forward layer on 2304 patches.
/// `cargo test --release --lib vision_product_throughput -- --ignored --nocapture`.
#[test]
#[ignore]
fn vision_product_throughput() {
    let Some(ctx) = device() else { return };
    let kernels = VisionKernels::new(&ctx).unwrap();
    let (rows, cols, tokens) = (4096usize, 1024usize, 2304usize);
    let mut rng = Rng::new(1);
    let values = normals(&mut rng, rows * cols, 1.0);
    let mut file = Vec::new();
    for row in values.chunks_exact(cols) {
        quant::quantize_row(GgmlType::Q8_0, row, &mut file).unwrap();
    }
    let (main, aux) = repack(Format::Q8_0, cols, rows, &file);
    let (wb, ab) = (upload(&ctx, &main), upload(&ctx, &aux));
    let xb = upload(&ctx, &bytes(&normals(&mut rng, tokens * cols, 1.0)));
    let yb = upload(&ctx, &vec![0u8; tokens * rows * 4]);
    let set = ctx.bindings(&[&wb, &ab, &xb, &yb, &xb]).unwrap();
    for round in 0..4 {
        let started = std::time::Instant::now();
        ctx.run(|r| {
            for _ in 0..10 {
                r.dispatch(
                    &kernels.gemm_q8_0,
                    set,
                    &[
                        rows as u32,
                        cols as u32,
                        tokens as u32,
                        rows as u32,
                        0,
                        0,
                        0,
                    ],
                    [
                        rows.div_ceil(GEMM_TILE) as u32,
                        tokens.div_ceil(GEMM_TILE) as u32,
                        1,
                    ],
                );
                r.barrier();
            }
            Ok(())
        })
        .unwrap();
        let seconds = started.elapsed().as_secs_f64() / 10.0;
        let flops = 2.0 * (rows * cols * tokens) as f64 / seconds;
        eprintln!(
            "round {round}: {:.2} ms, {:.2} TFLOP/s",
            seconds * 1e3,
            flops / 1e12
        );
    }
}

/// Times bidirectional attention over 3000 tokens with 16 heads of 64, as in a Pixtral layer.
#[test]
#[ignore]
fn vision_attention_throughput() {
    let Some(ctx) = device() else { return };
    let kernels = VisionKernels::new(&ctx).unwrap();
    let (n, heads, hd) = (3000usize, 16usize, 64usize);
    let width = heads * hd;
    let mut rng = Rng::new(2);
    let qb = upload(&ctx, &bytes(&normals(&mut rng, n * 3 * width, 1.0)));
    let ob = upload(&ctx, &vec![0u8; n * width * 4]);
    let set = ctx.bindings(&[&qb, &ob, &qb]).unwrap();
    for round in 0..3 {
        let started = std::time::Instant::now();
        ctx.run(|r| {
            for _ in 0..5 {
                r.dispatch(
                    &kernels.attention,
                    set,
                    &[
                        n as u32,
                        hd as u32,
                        (3 * width) as u32,
                        0,
                        width as u32,
                        (2 * width) as u32,
                        width as u32,
                        0.125f32.to_bits(),
                        0,
                    ],
                    [n.div_ceil(32) as u32, heads as u32, 1],
                );
                r.barrier();
            }
            Ok(())
        })
        .unwrap();
        let seconds = started.elapsed().as_secs_f64() / 5.0;
        let flops = 4.0 * (n * n * width) as f64 / seconds;
        eprintln!(
            "round {round}: {:.2} ms, {:.2} TFLOP/s",
            seconds * 1e3,
            flops / 1e12
        );
    }
}
