// SPDX-License-Identifier: Apache-2.0
//! Lab benchmark: Q8_0 matvec on Metal for the Qwen3-2B decode-step shapes (feature gpu-experimental).
//! Usage: fileid-llm-gpubench <q8_0.gguf> [reps=5] [steps-per-command-buffer=4] [cpu-threads=8]

#[cfg(all(feature = "gpu-experimental", target_os = "macos"))]
fn main() -> Result<(), String> {
    bench::run()
}

#[cfg(not(all(feature = "gpu-experimental", target_os = "macos")))]
fn main() {
    eprintln!("needs --features gpu-experimental on macOS");
}

#[cfg(all(feature = "gpu-experimental", target_os = "macos"))]
#[allow(dead_code)]
mod metal;

#[cfg(all(feature = "gpu-experimental", target_os = "macos"))]
mod bench {
    use crate::metal::{Buffer, Device, Dispatch, Pipeline};
    use fileid_llm::gguf::{GgmlType, Gguf};
    use fileid_llm::kernel::{Input, Isa, Pool, QMatrix};
    use fileid_llm::quant::activation::QuantizedActivation;
    use fileid_llm::quant::{dequantize_row, q8_0};
    use fileid_llm::rng::Rng;
    use std::fs::File;
    use std::time::Instant;

    const SRC: &str = include_str!("shaders/q8_matvec.metal");
    const NR: usize = 4;
    const NSG: usize = 2;

    struct Mat {
        name: String,
        rows: usize,
        cols: usize,
        data: Vec<u8>,
    }

    fn median(v: &mut [f64]) -> f64 {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    }

    fn load_load() -> String {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "vm.loadavg"])
            .output();
        out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    }

    fn split(m: &Mat) -> (Vec<u8>, Vec<u8>) {
        let blocks = m.data.len() / q8_0::BLOCK_BYTES;
        let mut scales = Vec::with_capacity(blocks * 2);
        let mut qs = Vec::with_capacity(blocks * 32);
        for b in m.data.chunks_exact(q8_0::BLOCK_BYTES) {
            scales.extend_from_slice(&b[..2]);
            qs.extend_from_slice(&b[2..]);
        }
        (scales, qs)
    }

    fn cpu_reference(m: &Mat, x: &[f32]) -> Vec<f32> {
        let row_bytes = m.cols / 32 * q8_0::BLOCK_BYTES;
        let mut row = vec![0f32; m.cols];
        (0..m.rows)
            .map(|r| {
                dequantize_row(
                    GgmlType::Q8_0,
                    &m.data[r * row_bytes..(r + 1) * row_bytes],
                    &mut row,
                )
                .unwrap();
                row.iter()
                    .zip(x)
                    .map(|(a, b)| f64::from(*a) * f64::from(*b))
                    .sum::<f64>() as f32
            })
            .collect()
    }

    pub fn run() -> Result<(), String> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let path = args
            .first()
            .ok_or("usage: fileid-llm-gpubench <q8_0.gguf> [reps] [steps] [threads]")?;
        let reps: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
        let steps: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4);
        let threads: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(8);

        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        let gguf = Gguf::read(
            std::io::BufReader::new(File::open(path).map_err(|e| e.to_string())?),
            len,
        )
        .map_err(|e| e.to_string())?;
        let n_layers = gguf
            .meta("qwen3.block_count")
            .and_then(|v| v.as_u64())
            .ok_or("no block_count")? as usize;
        if n_layers > gguf.tensors.len() {
            return Err(format!(
                "block_count {n_layers} exceeds the {} tensors in the file",
                gguf.tensors.len()
            ));
        }
        let mut names: Vec<String> = Vec::new();
        for i in 0..n_layers {
            for part in [
                "attn_q",
                "attn_k",
                "attn_v",
                "attn_output",
                "ffn_gate",
                "ffn_up",
                "ffn_down",
            ] {
                names.push(format!("blk.{i}.{part}.weight"));
            }
        }
        names.push(
            if gguf.tensor("output.weight").is_some() {
                "output.weight"
            } else {
                "token_embd.weight"
            }
            .into(),
        );
        let mut mats = Vec::new();
        for name in names {
            let info = gguf.tensor(&name).ok_or(format!("missing {name}"))?;
            if info.dtype != GgmlType::Q8_0 {
                return Err(format!("{name} is not Q8_0"));
            }
            let &[cols, rows] = info.dims.as_slice() else {
                return Err(format!("{name} is not a 2-D tensor"));
            };
            let (cols, rows) = (
                usize::try_from(cols).map_err(|_| "cols too large")?,
                usize::try_from(rows).map_err(|_| "rows too large")?,
            );
            let row_bytes = (cols / 32)
                .checked_mul(q8_0::BLOCK_BYTES)
                .filter(|_| cols.is_multiple_of(32) && cols > 0)
                .ok_or(format!(
                    "{name}: columns {cols} are not a positive multiple of 32"
                ))?;
            // The kernels index weights with 32-bit offsets.
            if rows == 0
                || rows
                    .checked_mul(row_bytes)
                    .is_none_or(|n| n > u32::MAX as usize)
            {
                return Err(format!(
                    "{name}: {rows} rows do not fit 32-bit kernel offsets"
                ));
            }
            let data = gguf
                .read_tensor(&mut file, info)
                .map_err(|e| e.to_string())?;
            if data.len() != rows * row_bytes {
                return Err(format!("{name}: tensor bytes do not match rows x cols"));
            }
            mats.push(Mat {
                name,
                rows,
                cols,
                data,
            });
        }
        let bytes: usize = mats.iter().map(|m| m.data.len()).sum();
        println!(
            "model {path}: {} matvecs per decode step, {:.3} GB of weights",
            mats.len(),
            bytes as f64 / 1e9
        );

        let dev = Device::new()?;
        println!(
            "device {}; load average at start {}",
            dev.name(),
            load_load()
        );
        let max_cols = mats.iter().map(|m| m.cols).max().unwrap();
        let max_rows = mats.iter().map(|m| m.rows).max().unwrap();
        let mut rng = Rng::new(7);
        let x: Vec<f32> = (0..max_cols).map(|_| rng.next_normal()).collect();
        // SAFETY: f32 has no padding or invalid bit patterns; the slice covers exactly x's bytes.
        let xbuf = dev.buffer_from(unsafe {
            std::slice::from_raw_parts(x.as_ptr().cast::<u8>(), x.len() * 4)
        })?;
        let ybuf = dev.buffer(max_rows * 4)?;
        let split_p = dev.pipeline(SRC, "q8_matvec_split")?;
        let native_p = dev.pipeline(SRC, "q8_matvec_native")?;
        println!(
            "max threads per group: split {}, native {}",
            split_p.max_threads, native_p.max_threads
        );

        let groups = |rows: usize| rows.div_ceil(NR * NSG);
        let check_idx = [0usize, 4, 6, mats.len() - 1];
        for variant in ["split", "native"] {
            let mut bufs: Vec<(Buffer, Option<Buffer>)> = Vec::new();
            for m in &mats {
                if variant == "split" {
                    let (s, q) = split(m);
                    bufs.push((dev.buffer_from(&s)?, Some(dev.buffer_from(&q)?)));
                } else {
                    bufs.push((dev.buffer_from(&m.data)?, None));
                }
            }
            let pipe: &Pipeline = if variant == "split" {
                &split_p
            } else {
                &native_p
            };
            let dispatch = |i: usize| -> Dispatch<'_> {
                let m = &mats[i];
                let mut b = vec![(0usize, &bufs[i].0)];
                if let Some(q) = &bufs[i].1 {
                    b.push((1, q));
                }
                b.push((2, &xbuf));
                b.push((3, &ybuf));
                Dispatch {
                    pipeline: pipe,
                    buffers: b,
                    args: [m.rows as u32, (m.cols / 32) as u32],
                    args_slot: 4,
                    groups: groups(m.rows),
                    threads_per_group: 32 * NSG,
                }
            };

            for &i in &check_idx {
                dev.run(&[dispatch(i)], 1)?;
                let got = ybuf.read_f32(mats[i].rows);
                let want = cpu_reference(&mats[i], &x[..mats[i].cols]);
                let scale = want.iter().fold(0f32, |m, v| m.max(v.abs()));
                let err = got
                    .iter()
                    .zip(&want)
                    .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
                if err / scale > 1e-5 {
                    return Err(format!(
                        "[{variant}] {} differs from the f64 reference: abs {err:.2e}, rel {:.1e}",
                        mats[i].name,
                        err / scale
                    ));
                }
                println!(
                    "  [{variant}] correctness {} {}x{}: max abs err {:.2e} (max |y| {:.2}, rel {:.1e})",
                    mats[i].name,
                    mats[i].rows,
                    mats[i].cols,
                    err,
                    scale,
                    err / scale
                );
            }

            let seq: Vec<Dispatch> = (0..mats.len()).map(dispatch).collect();
            dev.run(&seq, 1)?;
            let (mut wall, mut gpu) = (Vec::new(), Vec::new());
            for _ in 0..reps {
                let t = dev.run(&seq, steps)?;
                wall.push(t.wall_s / steps as f64 * 1e3);
                gpu.push(t.gpu_s / steps as f64 * 1e3);
            }
            let (w, g) = (median(&mut wall), median(&mut gpu));
            println!(
                "[{variant}] full decode-step matvecs: wall median {w:.2} ms, gpu median {g:.2} ms ({:.0} GB/s on gpu time; load {})",
                bytes as f64 / (g / 1e3) / 1e9,
                load_load()
            );

            let shapes = [
                ("q 2048x2048", 0usize),
                ("k 1024x2048", 1),
                ("gate 6144x2048", 4),
                ("down 2048x6144", 6),
                ("head 151936x2048", mats.len() - 1),
            ];
            for (label, i) in shapes {
                let one = [dispatch(i)];
                dev.run(&one, 10)?;
                let t = dev.run(&one, 100)?;
                let per = t.gpu_s / 100.0;
                println!(
                    "  [{variant}] hot loop {label}: {:.1} us each, {:.0} GB/s (hot: weights re-read from cache for small shapes)",
                    per * 1e6,
                    mats[i].data.len() as f64 / per / 1e9
                );
            }
        }
        drop((split_p, native_p));

        let pool = Pool::new(threads);
        let isa = Isa::detect();
        let mut q_hidden = QuantizedActivation::default();
        let mut q_ffn = QuantizedActivation::default();
        q_hidden.quantize(&x[..2048]);
        q_ffn.quantize(&x[..6144]);
        let qms: Vec<QMatrix> = mats
            .into_iter()
            .map(|m| {
                QMatrix::new(GgmlType::Q8_0, m.rows, m.cols, m.data).map_err(|e| e.to_string())
            })
            .collect::<Result<_, _>>()?;
        let mut out = vec![0f32; max_rows];
        let mut cpu = Vec::new();
        for rep in 0..=reps {
            let t = Instant::now();
            for m in &qms {
                let q = if m.cols == 2048 { &q_hidden } else { &q_ffn };
                let input = Input { x: &x[..m.cols], q };
                m.matmul(&[input], &mut out[..m.rows], &pool, isa);
            }
            if rep > 0 {
                cpu.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
        println!(
            "[cpu fileid-llm NEON, {threads} threads] full decode-step matvecs: wall median {:.2} ms (load {})",
            median(&mut cpu),
            load_load()
        );
        Ok(())
    }
}
