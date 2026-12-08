// SPDX-License-Identifier: Apache-2.0
//! Each Metal kernel against the crate's CPU code or a float64 reference, the batch-size
//! invariance of the decode path, and a small random model against the CPU path. Every test
//! returns early (and says so) when the machine has no Apple GPU.

use std::io::Cursor;
use std::sync::OnceLock;

use super::device::{Buffer, Commands, Device};
use super::kernels::{AttnShape, Format, Kernels, Matrix, RopeShape};
use crate::gguf::{GgmlType, Gguf, MetaValue, TensorDesc, write_gguf};
use crate::model::{Model, ModelOptions, Rope, rms_norm, text_position};
use crate::quant;
use crate::quant::f16::{f16_to_f32, f32_to_f16};
use crate::rng::Rng;
use crate::sampler::argmax;

struct Gpu {
    device: Device,
    kernels: Kernels,
}

fn gpu() -> Option<&'static Gpu> {
    static GPU: OnceLock<Option<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| match Device::new() {
        Ok(device) => {
            let kernels = Kernels::new(&device).expect("the Metal kernels compile");
            Some(Gpu { device, kernels })
        }
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    })
    .as_ref()
}

fn floats(g: &Gpu, values: &[f32]) -> Buffer {
    let b = g.device.buffer(values.len() * 4).unwrap();
    b.write_f32(0, values);
    b
}

fn run(g: &Gpu, record: impl FnOnce(&mut Commands<'_>, &Kernels)) {
    let mut c = g.device.commands(false);
    record(&mut c, &g.kernels);
    c.finish().unwrap();
}

fn normals(rng: &mut Rng, n: usize, scale: f32) -> Vec<f32> {
    (0..n).map(|_| rng.next_normal() * scale).collect()
}

/// A random matrix in `format` and its dequantised values.
fn random_matrix(
    g: &Gpu,
    format: Format,
    rows: usize,
    cols: usize,
    seed: u64,
) -> (Matrix, Vec<f32>) {
    let mut rng = Rng::new(seed);
    let values = normals(&mut rng, rows * cols, 0.05);
    let mut bytes = Vec::new();
    for row in values.chunks_exact(cols) {
        quant::quantize_row(format.dtype(), row, &mut bytes).unwrap();
    }
    let m = Matrix::new(&g.device, format, (rows, cols)).unwrap();
    m.buffer.write(0, &bytes);
    let mut dequantized = vec![0f32; rows * cols];
    for (row, out) in bytes
        .chunks_exact(m.row_bytes())
        .zip(dequantized.chunks_exact_mut(cols))
    {
        quant::dequantize_row(format.dtype(), row, out).unwrap();
    }
    (m, dequantized)
}

fn reference_product(w: &[f32], x: &[f32], rows: usize, cols: usize) -> Vec<f64> {
    x.chunks_exact(cols)
        .flat_map(|xr| {
            w.chunks_exact(cols).map(move |wr| {
                wr.iter()
                    .zip(xr)
                    .map(|(a, b)| f64::from(*a) * f64::from(*b))
                    .sum::<f64>()
            })
        })
        .take(rows * (x.len() / cols))
        .collect()
}

fn worst_relative(got: &[f32], want: &[f64]) -> f64 {
    let scale = want.iter().fold(1e-12f64, |m, v| m.max(v.abs()));
    got.iter()
        .zip(want)
        .fold(0f64, |m, (g, w)| m.max((f64::from(*g) - w).abs()))
        / scale
}

const FORMATS: [Format; 3] = [Format::Q8_0, Format::Q4K, Format::Q6K];

#[test]
fn products_match_a_float64_reference_for_every_format_and_row_count() {
    let Some(g) = gpu() else { return };
    for (fi, format) in FORMATS.into_iter().enumerate() {
        for (rows, cols) in [(100, 512), (192, 768)] {
            let (m, w) = random_matrix(g, format, rows, cols, 10 + fi as u64);
            for tokens in [1, 2, 3, 4, 5, 8, 9, 16, 17, 40, 64] {
                let mut rng = Rng::new(tokens as u64);
                let x = normals(&mut rng, tokens * cols, 1.0);
                let start = normals(&mut rng, tokens * rows, 1.0);
                for accumulate in [false, true] {
                    let (xb, yb) = (floats(g, &x), floats(g, &start));
                    run(g, |c, k| {
                        k.matmul(c, &m, (&xb, 0), (&yb, 0), tokens, (cols, rows), accumulate)
                    });
                    let mut want = reference_product(&w, &x, rows, cols);
                    if accumulate {
                        want.iter_mut()
                            .zip(&start)
                            .for_each(|(w, s)| *w += f64::from(*s));
                    }
                    let err = worst_relative(yb.f32s(0, tokens * rows), &want);
                    let gemm = tokens > 16 && rows % 64 == 0;
                    let bound = if gemm { 3e-3 } else { 2e-6 };
                    assert!(
                        err < bound,
                        "{format:?} {rows}x{cols} tokens {tokens} accumulate {accumulate}: {err:e}"
                    );
                }
            }
        }
    }
}

#[test]
fn decode_products_do_not_depend_on_how_many_rows_share_the_call() {
    let Some(g) = gpu() else { return };
    for (fi, format) in FORMATS.into_iter().enumerate() {
        let (rows, cols) = (136, 512);
        let (m, _) = random_matrix(g, format, rows, cols, 30 + fi as u64);
        let (up, _) = random_matrix(g, format, rows, cols, 40 + fi as u64);
        let mut rng = Rng::new(5);
        let x = floats(g, &normals(&mut rng, 16 * cols, 1.0));
        let solo: Vec<(Vec<u32>, Vec<u32>)> = (0..16)
            .map(|r| {
                let (y, h) = (
                    g.device.buffer(rows * 4).unwrap(),
                    g.device.buffer(rows * 4).unwrap(),
                );
                run(g, |c, k| {
                    k.matmul(c, &m, (&x, r * cols * 4), (&y, 0), 1, (cols, rows), false);
                    k.glu(c, (&m, &up), (&x, r * cols * 4), (&h, 0), 1, (cols, rows));
                });
                let bits = |b: &Buffer| b.f32s(0, rows).iter().map(|v| v.to_bits()).collect();
                (bits(&y), bits(&h))
            })
            .collect();
        for batch in 1..=16 {
            let y = g.device.buffer(batch * rows * 4).unwrap();
            let h = g.device.buffer(batch * rows * 4).unwrap();
            run(g, |c, k| {
                k.matmul(c, &m, (&x, 0), (&y, 0), batch, (cols, rows), false);
                k.glu(c, (&m, &up), (&x, 0), (&h, 0), batch, (cols, rows));
            });
            for (r, (want_y, want_h)) in solo.iter().enumerate().take(batch) {
                let got_y: Vec<u32> = y
                    .f32s(r * rows * 4, rows)
                    .iter()
                    .map(|v| v.to_bits())
                    .collect();
                let got_h: Vec<u32> = h
                    .f32s(r * rows * 4, rows)
                    .iter()
                    .map(|v| v.to_bits())
                    .collect();
                assert_eq!(&got_y, want_y, "{format:?} product row {r} of {batch}");
                assert_eq!(&got_h, want_h, "{format:?} gated row {r} of {batch}");
            }
        }
    }
}

#[test]
fn fused_gate_equals_the_two_products_then_swiglu_bit_for_bit() {
    let Some(g) = gpu() else { return };
    for (fi, format) in FORMATS.into_iter().enumerate() {
        let (rows, cols) = (264, 512);
        let (gate, _) = random_matrix(g, format, rows, cols, 50 + fi as u64);
        let (up, _) = random_matrix(g, format, rows, cols, 60 + fi as u64);
        let mut rng = Rng::new(6);
        for tokens in [1, 3, 11] {
            let x = floats(g, &normals(&mut rng, tokens * cols, 1.0));
            let n = tokens * rows;
            let [gb, ub, split, fused] = [0; 4].map(|_| g.device.buffer(n * 4).unwrap());
            run(g, |c, k| {
                k.matmul(c, &gate, (&x, 0), (&gb, 0), tokens, (cols, rows), false);
                k.matmul(c, &up, (&x, 0), (&ub, 0), tokens, (cols, rows), false);
                k.swiglu(c, (&gb, 0), (&ub, 0), (&split, 0), n);
                k.glu(c, (&gate, &up), (&x, 0), (&fused, 0), tokens, (cols, rows));
            });
            let bits = |b: &Buffer| b.f32s(0, n).iter().map(|v| v.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&split), bits(&fused), "{format:?} tokens {tokens}");
            let (gv, uv) = (gb.f32s(0, n), ub.f32s(0, n));
            for (i, got) in split.f32s(0, n).iter().enumerate() {
                let (a, b) = (f64::from(gv[i]), f64::from(uv[i]));
                let want = a / (1.0 + (-a).exp()) * b;
                assert!((f64::from(*got) - want).abs() <= 1e-6 * (1.0 + want.abs()));
            }
        }
    }
}

#[test]
fn rms_norm_matches_the_cpu() {
    let Some(g) = gpu() else { return };
    let mut rng = Rng::new(8);
    let (width, rows) = (2048, 5);
    let x = normals(&mut rng, width * rows, 3.0);
    let weight: Vec<f32> = (0..width).map(|_| 1.0 + rng.next_normal() * 0.1).collect();
    let (xb, wb, out) = (
        floats(g, &x),
        floats(g, &weight),
        g.device.buffer(width * rows * 4).unwrap(),
    );
    run(g, |c, k| {
        k.rms_norm(c, (&xb, 0), (&wb, 0), (&out, 0), (width, 1e-6), (0, rows))
    });
    let last = g.device.buffer(width * 4).unwrap();
    run(g, |c, k| {
        k.rms_norm(
            c,
            (&xb, 0),
            (&wb, 0),
            (&last, 0),
            (width, 1e-6),
            (rows - 1, 1),
        )
    });
    let mut want = vec![0f32; width];
    for r in 0..rows {
        rms_norm(&x[r * width..(r + 1) * width], &weight, 1e-6, &mut want);
        let got = out.f32s(r * width * 4, width);
        for (a, b) in got.iter().zip(&want) {
            assert!(
                (a - b).abs() <= 2e-6 * (1.0 + b.abs()),
                "row {r}: {a} vs {b}"
            );
        }
    }
    assert_eq!(last.f32s(0, width), out.f32s((rows - 1) * width * 4, width));
}

#[test]
fn head_norm_rotation_and_cache_write_match_the_cpu() {
    let Some(g) = gpu() else { return };
    let (heads, kv_heads, dim, tokens, start, capacity) = (4, 2, 128, 3, 7, 64);
    let mut rng = Rng::new(9);
    let q = normals(&mut rng, tokens * heads * dim, 2.0);
    let k = normals(&mut rng, tokens * kv_heads * dim, 2.0);
    let v = normals(&mut rng, tokens * kv_heads * dim, 2.0);
    let norms: Vec<f32> = (0..2 * dim)
        .map(|_| 1.0 + rng.next_normal() * 0.1)
        .collect();
    let rope = Rope::new(dim, 5.0e6);
    let sections = [24, 20, 20, 0];
    let angles: Vec<(Vec<f32>, Vec<f32>)> = (0..tokens)
        .map(|t| rope.angles_interleaved([start as u32 + t as u32, 3 + t as u32, 9, 0], sections))
        .collect();
    let rot: Vec<f32> = angles
        .iter()
        .flat_map(|(c, s)| c.iter().chain(s).copied())
        .collect();
    let (qb, kb, vb) = (floats(g, &q), floats(g, &k), floats(g, &v));
    let (nb, rb) = (floats(g, &norms), floats(g, &rot));
    let cache_bytes = kv_heads * capacity * dim * 2;
    let (keys, values) = (
        g.device.buffer(cache_bytes).unwrap(),
        g.device.buffer(cache_bytes).unwrap(),
    );
    run(g, |c, kern| {
        kern.qk_norm_rope(
            c,
            ((&qb, 0), (&kb, 0), (&vb, 0)),
            ((&nb, 0), (&rb, 0)),
            ((&keys, 0), (&values, 0)),
            RopeShape {
                n_heads: heads,
                n_kv_heads: kv_heads,
                head_dim: dim,
                start,
                tokens,
                capacity,
                eps: 1e-6,
                adjacent: false,
            },
        )
    });
    let oracle = |x: &[f32], w: &[f32], t: usize| {
        let mut n = vec![0f32; dim];
        rms_norm(x, w, 1e-6, &mut n);
        rope.apply(&mut n, &angles[t].0, &angles[t].1);
        n
    };
    let half_at = |b: &Buffer, i: usize| {
        f16_to_f32(u16::from_le_bytes([b.bytes()[2 * i], b.bytes()[2 * i + 1]]))
    };
    for t in 0..tokens {
        for h in 0..heads {
            let at = (t * heads + h) * dim;
            let want = oracle(&q[at..at + dim], &norms[..dim], t);
            for (a, b) in qb.f32s(at * 4, dim).iter().zip(&want) {
                assert!(
                    (a - b).abs() <= 1e-5 * (1.0 + b.abs()),
                    "q t{t} h{h}: {a} vs {b}"
                );
            }
        }
        for h in 0..kv_heads {
            let at = (t * kv_heads + h) * dim;
            let want = oracle(&k[at..at + dim], &norms[dim..], t);
            let slot = (h * capacity + start + t) * dim;
            for d in 0..dim {
                let rounded = f16_to_f32(f32_to_f16(want[d]));
                assert!((half_at(&keys, slot + d) - rounded).abs() <= 2e-3 * (1.0 + rounded.abs()));
                assert_eq!(
                    half_at(&values, slot + d),
                    f16_to_f32(f32_to_f16(v[at + d]))
                );
            }
        }
    }
}

struct AttnCase {
    heads: usize,
    kv_heads: usize,
    start: usize,
    tokens: usize,
    bidirectional: bool,
}

const DIM: usize = 128;
const CAPACITY: usize = 1024;

fn attention_inputs(
    g: &Gpu,
    case: &AttnCase,
    seed: u64,
) -> (Vec<f32>, Vec<u16>, Vec<u16>, Buffer, Buffer, Buffer) {
    let mut rng = Rng::new(seed);
    let positions = case.start + case.tokens;
    let q = normals(
        &mut rng,
        case.tokens.next_multiple_of(32) * case.heads * DIM,
        0.3,
    );
    let mut keys = vec![0u16; case.kv_heads * CAPACITY * DIM];
    let mut values = vec![0u16; keys.len()];
    for h in 0..case.kv_heads {
        for p in 0..positions {
            for d in 0..DIM {
                let i = (h * CAPACITY + p) * DIM + d;
                keys[i] = f32_to_f16(rng.next_normal());
                values[i] = f32_to_f16(rng.next_normal());
            }
        }
    }
    let half_buffer = |v: &[u16]| {
        let bytes: Vec<u8> = v.iter().flat_map(|h| h.to_le_bytes()).collect();
        g.device.buffer_with(&bytes).unwrap()
    };
    let (kb, vb) = (half_buffer(&keys), half_buffer(&values));
    let qb = floats(g, &q);
    (q, keys, values, qb, kb, vb)
}

fn reference_attention(case: &AttnCase, q: &[f32], keys: &[u16], values: &[u16]) -> Vec<f64> {
    let group = case.heads / case.kv_heads;
    let scale = 1.0 / (DIM as f64).sqrt();
    let mut out = vec![0f64; case.tokens * case.heads * DIM];
    for t in 0..case.tokens {
        let end = if case.bidirectional {
            case.start + case.tokens
        } else {
            case.start + t + 1
        };
        for h in 0..case.heads {
            let kvh = h / group;
            let qr = &q[(t * case.heads + h) * DIM..][..DIM];
            let scores: Vec<f64> = (0..end)
                .map(|p| {
                    let kr = &keys[(kvh * CAPACITY + p) * DIM..][..DIM];
                    qr.iter()
                        .zip(kr)
                        .map(|(a, b)| f64::from(*a) * f64::from(f16_to_f32(*b)))
                        .sum::<f64>()
                        * scale
                })
                .collect();
            let max = scores.iter().fold(f64::NEG_INFINITY, |m, v| m.max(*v));
            let weights: Vec<f64> = scores.iter().map(|s| (s - max).exp()).collect();
            let total: f64 = weights.iter().sum();
            for d in 0..DIM {
                out[(t * case.heads + h) * DIM + d] = (0..end)
                    .map(|p| {
                        weights[p] * f64::from(f16_to_f32(values[(kvh * CAPACITY + p) * DIM + d]))
                    })
                    .sum::<f64>()
                    / total;
            }
        }
    }
    out
}

fn shape(case: &AttnCase) -> AttnShape {
    AttnShape {
        n_heads: case.heads,
        n_kv_heads: case.kv_heads,
        head_dim: DIM,
        start: case.start,
        tokens: case.tokens,
        capacity: CAPACITY,
        bidirectional: case.bidirectional,
    }
}

fn partial_buffer(g: &Gpu, heads: usize) -> Buffer {
    g.device
        .buffer(16 * heads * (CAPACITY / 128) * (DIM + 2) * 4)
        .unwrap()
}

#[test]
fn attention_matches_a_float64_reference_for_decode_and_prompt_chunks() {
    let Some(g) = gpu() else { return };
    let cases = [
        (4, 2, 0, 1, false),
        (4, 2, 300, 1, false),
        (16, 8, 5, 16, false),
        (4, 1, 127, 3, false),
        (4, 2, 0, 40, false),
        (16, 8, 200, 70, false),
        (4, 2, 10, 8, true),
        (4, 2, 10, 50, true),
        (2, 2, 0, 33, false),
    ];
    for (i, (heads, kv_heads, start, tokens, bidirectional)) in cases.into_iter().enumerate() {
        let case = AttnCase {
            heads,
            kv_heads,
            start,
            tokens,
            bidirectional,
        };
        let (q, keys, values, qb, kb, vb) = attention_inputs(g, &case, 70 + i as u64);
        let partial = partial_buffer(g, heads);
        let out = g.device.buffer(tokens * heads * DIM * 4).unwrap();
        run(g, |c, k| {
            k.attention(
                c,
                (&qb, 0),
                ((&kb, 0), (&vb, 0)),
                ((&partial, 0), (&out, 0)),
                shape(&case),
            )
        });
        let want = reference_attention(&case, &q, &keys, &values);
        let err = worst_relative(out.f32s(0, want.len()), &want);
        assert!(
            err < 2e-5,
            "case {i} (start {start}, tokens {tokens}): {err:e}"
        );
    }
}

#[test]
fn decode_attention_does_not_depend_on_how_many_rows_share_the_call() {
    let Some(g) = gpu() else { return };
    let case = AttnCase {
        heads: 16,
        kv_heads: 8,
        start: 250,
        tokens: 16,
        bidirectional: false,
    };
    let (_, _, _, qb, kb, vb) = attention_inputs(g, &case, 90);
    let partial = partial_buffer(g, case.heads);
    let width = case.heads * DIM;
    let solo: Vec<Vec<u32>> = (0..16)
        .map(|r| {
            let out = g.device.buffer(width * 4).unwrap();
            let one = AttnCase {
                start: case.start + r,
                tokens: 1,
                ..case
            };
            run(g, |c, k| {
                k.attention(
                    c,
                    (&qb, r * width * 4),
                    ((&kb, 0), (&vb, 0)),
                    ((&partial, 0), (&out, 0)),
                    shape(&one),
                )
            });
            out.f32s(0, width).iter().map(|v| v.to_bits()).collect()
        })
        .collect();
    for batch in 1..=16 {
        let out = g.device.buffer(batch * width * 4).unwrap();
        let some = AttnCase {
            tokens: batch,
            ..case
        };
        run(g, |c, k| {
            k.attention(
                c,
                (&qb, 0),
                ((&kb, 0), (&vb, 0)),
                ((&partial, 0), (&out, 0)),
                shape(&some),
            )
        });
        for (r, want) in solo.iter().enumerate().take(batch) {
            let got: Vec<u32> = out
                .f32s(r * width * 4, width)
                .iter()
                .map(|v| v.to_bits())
                .collect();
            assert_eq!(&got, want, "row {r} of {batch}");
        }
    }
}

#[test]
fn argmax_picks_the_lowest_index_among_equal_maxima_like_the_cpu() {
    let Some(g) = gpu() else { return };
    let mut rng = Rng::new(11);
    for n in [1, 7, 1000, 151_936] {
        let mut x = normals(&mut rng, n, 3.0);
        if n > 10 {
            let top = x.iter().fold(f32::MIN, |m, v| m.max(*v)) + 1.0;
            x[n - 3] = top;
            x[n / 2] = top;
        }
        let (xb, out) = (floats(g, &x), g.device.buffer(8).unwrap());
        run(g, |c, k| k.argmax(c, (&xb, 0), (&out, 0), n));
        let got = u32::from_le_bytes(out.bytes()[..4].try_into().unwrap());
        assert_eq!(got, argmax(&x), "n {n}");
    }
}

#[test]
fn deepstack_add_and_trace_copy_move_the_right_floats() {
    let Some(g) = gpu() else { return };
    let mut rng = Rng::new(12);
    let x = normals(&mut rng, 300, 1.0);
    let extra = normals(&mut rng, 900, 1.0);
    let (xb, eb, copy) = (
        floats(g, &x),
        floats(g, &extra),
        g.device.buffer(400 * 4).unwrap(),
    );
    run(g, |c, k| {
        k.add_into(c, (&xb, 0), (&eb, 0), 300, 600);
        c.barrier();
        k.copy_floats(c, (&xb, 40), (&copy, 400), 100);
    });
    for i in 0..300 {
        assert_eq!(xb.f32s(0, 300)[i], x[i] + extra[600 + i]);
    }
    assert_eq!(copy.f32s(400, 100), xb.f32s(40, 100));
}

/// A two-layer Qwen3 (`qwen3`) or Qwen3-VL (`qwen3vl`) GGUF with random weights and the
/// 2B model's head width of 128.
fn tiny_model(arch: &str, dtype: GgmlType, seed: u64) -> Vec<u8> {
    const HIDDEN: usize = 256;
    const FFN: usize = 512;
    const VOCAB: usize = 300;
    let int = |key: &str, v: u32| (format!("{arch}.{key}"), MetaValue::U32(v));
    let mut metadata = vec![
        (
            "general.architecture".to_string(),
            MetaValue::Str(arch.into()),
        ),
        int("block_count", 2),
        int("embedding_length", HIDDEN as u32),
        int("attention.head_count", 2),
        int("attention.head_count_kv", 1),
        int("attention.key_length", 128),
        int("feed_forward_length", FFN as u32),
        int("context_length", 512),
        (format!("{arch}.rope.freq_base"), MetaValue::F32(5.0e6)),
        (
            format!("{arch}.attention.layer_norm_rms_epsilon"),
            MetaValue::F32(1e-6),
        ),
    ];
    if arch == "qwen3vl" {
        metadata.push((
            format!("{arch}.rope.dimension_sections"),
            MetaValue::Array([24, 20, 20, 0].map(MetaValue::I32).to_vec()),
        ));
        metadata.push(int("n_deepstack_layers", 1));
    }
    let side = if dtype == GgmlType::Q4K {
        GgmlType::Q6K
    } else {
        dtype
    };
    let mut specs: Vec<(String, Vec<u64>, GgmlType, f32)> = vec![
        (
            "token_embd.weight".into(),
            vec![HIDDEN as u64, VOCAB as u64],
            side,
            0.5,
        ),
        (
            "output_norm.weight".into(),
            vec![HIDDEN as u64],
            GgmlType::F32,
            0.0,
        ),
    ];
    for i in 0..2 {
        let matrix = |name: &str, cols: usize, rows: usize, ty: GgmlType| {
            (
                format!("blk.{i}.{name}.weight"),
                vec![cols as u64, rows as u64],
                ty,
                0.04,
            )
        };
        let norm = |name: &str, n: usize| {
            (
                format!("blk.{i}.{name}.weight"),
                vec![n as u64],
                GgmlType::F32,
                0.0,
            )
        };
        specs.push(norm("attn_norm", HIDDEN));
        specs.push(matrix("attn_q", HIDDEN, 256, dtype));
        specs.push(matrix("attn_k", HIDDEN, 128, dtype));
        specs.push(matrix("attn_v", HIDDEN, 128, side));
        specs.push(matrix("attn_output", 256, HIDDEN, dtype));
        specs.push(norm("attn_q_norm", 128));
        specs.push(norm("attn_k_norm", 128));
        specs.push(norm("ffn_norm", HIDDEN));
        specs.push(matrix("ffn_gate", HIDDEN, FFN, dtype));
        specs.push(matrix("ffn_up", HIDDEN, FFN, dtype));
        specs.push(matrix("ffn_down", FFN, HIDDEN, side));
    }
    let descs: Vec<TensorDesc> = specs
        .iter()
        .map(|(name, dims, ty, _)| TensorDesc {
            name: name.clone(),
            dims: dims.clone(),
            dtype: *ty,
        })
        .collect();
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    write_gguf(&mut out, &metadata, &descs, |i| {
        let (_, dims, ty, scale) = &specs[i];
        let n = dims.iter().product::<u64>() as usize;
        let values: Vec<f32> = if *scale == 0.0 {
            (0..n).map(|_| 1.0 + 0.1 * rng.next_normal()).collect()
        } else {
            normals(&mut rng, n, *scale)
        };
        let mut bytes = Vec::new();
        for row in values.chunks_exact(dims[0] as usize) {
            quant::quantize_row(*ty, row, &mut bytes)?;
        }
        Ok(bytes)
    })
    .unwrap();
    out
}

fn load(bytes: &[u8], metal: bool) -> Model {
    let gguf = Gguf::read(Cursor::new(bytes), bytes.len() as u64).unwrap();
    let options = ModelOptions {
        threads: 2,
        max_ctx: 512,
        isa: None,
    };
    let mut source = Cursor::new(bytes);
    if metal {
        Model::load_metal(&gguf, &mut source, options).unwrap()
    } else {
        Model::load(&gguf, &mut source, options).unwrap()
    }
}

fn relative(a: &[f32], b: &[f32]) -> f32 {
    let scale = b.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    a.iter().zip(b).fold(0f32, |m, (x, y)| m.max((x - y).abs())) / scale
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn a_small_model_on_metal_tracks_the_cpu_through_prefill_and_decode() {
    if gpu().is_none() {
        return;
    }
    for dtype in [GgmlType::Q8_0, GgmlType::Q4K] {
        let bytes = tiny_model("qwen3", dtype, 3);
        let (mut cpu, mut gpu) = (load(&bytes, false), load(&bytes, true));
        let prompt: Vec<u32> = (0..45).map(|i| (i * 37 + 11) % 300).collect();
        let want = cpu.forward(&prompt).unwrap().to_vec();
        let got = gpu.forward(&prompt).unwrap().to_vec();
        let diff = relative(&got, &want);
        assert!(diff < 0.05, "{dtype:?} prefill logits differ by {diff}");
        for step in 0..8u32 {
            let want = cpu.forward(&[step + 40]).unwrap().to_vec();
            let got = gpu.forward(&[step + 40]).unwrap().to_vec();
            let diff = relative(&got, &want);
            assert!(
                diff < 0.05,
                "{dtype:?} decode step {step} differs by {diff}"
            );
        }
    }
}

#[test]
fn the_device_pick_equals_the_argmax_of_the_logits() {
    if gpu().is_none() {
        return;
    }
    let bytes = tiny_model("qwen3", GgmlType::Q8_0, 4);
    let (mut a, mut b) = (load(&bytes, true), load(&bytes, true));
    let prompt = [1u32, 2, 3, 4, 5];
    a.forward(&prompt).unwrap();
    b.forward(&prompt).unwrap();
    let mut next = 7;
    for _ in 0..6 {
        let pick = a.forward_greedy(&[next]).unwrap();
        assert_eq!(pick, argmax(b.forward(&[next]).unwrap()));
        next = pick;
    }
}

#[test]
fn a_token_gets_the_same_logits_alone_or_inside_a_batch_of_up_to_sixteen() {
    if gpu().is_none() {
        return;
    }
    for dtype in [GgmlType::Q8_0, GgmlType::Q4K] {
        let bytes = tiny_model("qwen3", dtype, 5);
        let tokens: Vec<u32> = (0..16).map(|i| (i * 53 + 7) % 300).collect();
        let mut stepped = load(&bytes, true);
        let solo: Vec<Vec<u32>> = tokens
            .iter()
            .map(|t| bits(stepped.forward(&[*t]).unwrap()))
            .collect();
        for split in [1usize, 3, 7, 16] {
            let mut batched = load(&bytes, true);
            let mut fed = 0;
            for piece in tokens.chunks(split) {
                let logits = bits(batched.forward(piece).unwrap());
                fed += piece.len();
                assert_eq!(
                    logits,
                    solo[fed - 1],
                    "{dtype:?} batches of {split}, token {fed}"
                );
            }
        }
    }
}

#[test]
fn image_rows_with_multi_axis_positions_and_deepstack_track_the_cpu() {
    if gpu().is_none() {
        return;
    }
    let bytes = tiny_model("qwen3vl", GgmlType::Q8_0, 6);
    let (mut cpu, mut gpu) = (load(&bytes, false), load(&bytes, true));
    let head = [3u32, 9, 27];
    let mut rng = Rng::new(13);
    let (gw, gh) = (6usize, 4usize);
    let rows = gw * gh;
    let image = normals(&mut rng, rows * 256, 0.5);
    let extra = normals(&mut rng, rows * 256, 0.1);
    let positions: Vec<[u32; 4]> = (0..rows)
        .map(|i| [3, 3 + (i / gw) as u32, 3 + (i % gw) as u32, 0])
        .collect();
    let tail = [40u32, 41];
    let mut logits = Vec::new();
    for model in [&mut cpu, &mut gpu] {
        model.forward(&head).unwrap();
        model
            .forward_embeddings(&image, &positions, &[&extra], 3 + gw, false)
            .unwrap();
        let rows = model.embed_tokens(&tail).unwrap();
        let at: Vec<[u32; 4]> = (0..tail.len()).map(|i| text_position(9 + i)).collect();
        logits.push(
            model
                .forward_embeddings(&rows, &at, &[], 11, true)
                .unwrap()
                .unwrap()
                .to_vec(),
        );
    }
    let diff = relative(&logits[1], &logits[0]);
    assert!(diff < 0.05, "logits differ by {diff}");
}
