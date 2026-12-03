// SPDX-License-Identifier: Apache-2.0
//! Metal Q8_0 matvec against an f64 scalar reference on synthetic matrices, including shapes
//! that exercise the ragged tails (rows not a multiple of 8, blocks per row not a multiple of 8).
#![cfg(all(feature = "gpu-experimental", target_os = "macos"))]

#[path = "../examples/fileid-llm-gpubench/metal.rs"]
#[allow(dead_code)]
mod metal;

use fileid_llm::rng::Rng;
use metal::{Device, Dispatch};

const SRC: &str = include_str!("../examples/fileid-llm-gpubench/shaders/q8_matvec.metal");

fn run_case(dev: &Device, rows: usize, nb: usize, seed: u64) {
    let mut rng = Rng::new(seed);
    let mut scales = Vec::new();
    let mut qs = Vec::new();
    let mut native = Vec::new();
    let mut want_w = vec![0f64; rows * nb * 32];
    for b in 0..rows * nb {
        let d = 0.001 + (b % 17) as f32 * 0.0007;
        let half_bits = f32_to_f16(d);
        let dq = f16_to_f32(half_bits);
        scales.extend_from_slice(&half_bits.to_le_bytes());
        native.extend_from_slice(&half_bits.to_le_bytes());
        for i in 0..32 {
            let q = ((rng.next_normal() * 40.0).clamp(-128.0, 127.0)) as i8;
            qs.push(q as u8);
            native.push(q as u8);
            want_w[b * 32 + i] = f64::from(dq) * f64::from(q);
        }
    }
    let x: Vec<f32> = (0..nb * 32).map(|_| rng.next_normal()).collect();
    let want: Vec<f64> = (0..rows)
        .map(|r| {
            (0..nb * 32)
                .map(|k| want_w[r * nb * 32 + k] * f64::from(x[k]))
                .sum()
        })
        .collect();
    let xb: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
    let xbuf = dev.buffer_from(&xb).unwrap();
    let ybuf = dev.buffer(rows * 4).unwrap();
    for (name, split) in [("q8_matvec_split", true), ("q8_matvec_native", false)] {
        let pipe = dev.pipeline(SRC, name).unwrap();
        let sbuf = dev
            .buffer_from(if split { &scales } else { &native })
            .unwrap();
        let qbuf = dev.buffer_from(&qs).unwrap();
        let mut buffers = vec![(0usize, &sbuf)];
        if split {
            buffers.push((1, &qbuf));
        }
        buffers.push((2, &xbuf));
        buffers.push((3, &ybuf));
        dev.run(
            &[Dispatch {
                pipeline: &pipe,
                buffers,
                args: [rows as u32, nb as u32],
                args_slot: 4,
                groups: rows.div_ceil(8),
                threads_per_group: 64,
            }],
            1,
        )
        .unwrap();
        let got = ybuf.read_f32(rows);
        let scale = want.iter().fold(0f64, |m, v| m.max(v.abs())).max(1e-9);
        for (r, (g, w)) in got.iter().zip(&want).enumerate() {
            assert!(
                (f64::from(*g) - w).abs() / scale < 1e-5,
                "{name} rows={rows} nb={nb} row {r}: got {g}, want {w}"
            );
        }
    }
}

fn f32_to_f16(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32 - 127 + 15;
    let man = (b >> 13) & 0x3ff;
    if exp <= 0 {
        return sign;
    }
    sign | ((exp as u16) << 10) | man as u16
}

fn f16_to_f32(h: u16) -> f32 {
    let sign = u32::from(h & 0x8000) << 16;
    let exp = u32::from((h >> 10) & 0x1f);
    let man = u32::from(h & 0x3ff);
    if exp == 0 {
        return f32::from_bits(sign);
    }
    f32::from_bits(sign | ((exp + 127 - 15) << 23) | (man << 13))
}

#[test]
fn matches_f64_reference_on_ragged_shapes() {
    let Ok(dev) = Device::new() else {
        eprintln!("no Metal device; skipping");
        return;
    };
    for (i, (rows, nb)) in [(1, 1), (3, 5), (8, 8), (13, 9), (17, 64), (130, 3)]
        .into_iter()
        .enumerate()
    {
        run_case(&dev, rows, nb, 100 + i as u64);
    }
}

#[test]
fn rejects_oversized_threadgroup() {
    let Ok(dev) = Device::new() else {
        return;
    };
    let pipe = dev.pipeline(SRC, "q8_matvec_native").unwrap();
    let b = dev.buffer(64).unwrap();
    let err = dev
        .run(
            &[Dispatch {
                pipeline: &pipe,
                buffers: vec![(0, &b)],
                args: [0, 0],
                args_slot: 4,
                groups: 1,
                threads_per_group: pipe.max_threads + 1,
            }],
            1,
        )
        .unwrap_err();
    assert!(err.contains("threads per group"));
}
