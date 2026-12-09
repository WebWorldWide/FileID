//! Shared by `old_nn` (tract) and `new_nn` (fileid-nn): the model table, deterministic inputs shaped like each engine
//! wrapper's, and the measurement loop, so both sides run the same work and report the same fields.

use std::time::Instant;

use crate::{load_average, peak_rss_bytes, quantile};

pub enum Input {
    F32(Vec<usize>, Vec<f32>),
    I64(Vec<usize>, Vec<i64>),
}

/// Engine-relative model path for each benchmarked graph.
pub const MODELS: [(&str, &str); 8] = [
    ("yunet", "yunet/face_detection_yunet_2023mar.onnx"),
    ("sface", "sface/face_recognition_sface_2021dec.onnx"),
    ("face_mesh", "face_mesh/face_landmarks.onnx"),
    ("clip_image", "mobileclip/mobileclip_s2_image.onnx"),
    ("clip_text", "clip_text/clip_text.onnx"),
    ("bge", "bge_text/bge_small.onnx"),
    ("ram_plus", "ram_plus/ram_plus.onnx"),
    ("bge_doc", "bge_text/bge_small.onnx"),
];

fn pattern(width: usize, height: usize, seed: usize) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            for channel in 0..3usize {
                let blocks = (x / 8 * 37) ^ (y / 8 * 59) ^ (seed * 101);
                rgb.push(((blocks + channel * 71 + (x + y) / 2) % 256) as u8);
            }
        }
    }
    rgb
}

fn planar(width: usize, seed: usize, scale: f32, offset: f32) -> Input {
    let rgb = pattern(width, width, seed);
    let mut out = vec![0f32; 3 * width * width];
    for p in 0..width * width {
        for c in 0..3 {
            out[c * width * width + p] = f32::from(rgb[p * 3 + c]) * scale + offset;
        }
    }
    Input::F32(vec![1, 3, width, width], out)
}

/// The inputs of image or text number `seed` for `model`, preprocessed the way its engine wrapper does.
pub fn inputs(model: &str, seed: usize) -> Vec<Input> {
    match model {
        "yunet" => vec![planar(640, seed, 1.0, 0.0)],
        "sface" => vec![planar(112, seed, 1.0, 0.0)],
        "clip_image" => vec![planar(
            224,
            seed,
            1.0 / 255.0 / 0.268_629_54,
            -0.481_454_66 / 0.268_629_54,
        )],
        "ram_plus" => vec![planar(384, seed, 1.0 / 255.0 / 0.224, -0.485 / 0.224)],
        "face_mesh" => {
            let rgb = pattern(256, 256, seed);
            vec![Input::F32(
                vec![1, 256, 256, 3],
                rgb.iter().map(|v| f32::from(*v) / 255.0).collect(),
            )]
        }
        "clip_text" => {
            let mut ids = vec![0i64; 77];
            let words = 5 + seed % 9;
            ids[0] = 49406;
            for i in 1..=words {
                ids[i] = 320 + ((seed * 7919 + i * 104_729) % 40_000) as i64;
            }
            ids[words + 1] = 49407;
            vec![Input::I64(vec![1, 77], ids)]
        }
        "bge" | "bge_doc" => {
            // Documents: the scan embeds the first 4,000 characters, which the 256-token cap truncates for most.
            let len = if model == "bge" {
                12 + seed % 20
            } else if seed % 2 == 0 {
                256
            } else {
                8 + (seed * 97) % 248
            };
            let ids: Vec<i64> = (0..len)
                .map(|i| {
                    if i == 0 {
                        101
                    } else if i == len - 1 {
                        102
                    } else {
                        1000 + ((seed * 31 + i * 37) % 20_000) as i64
                    }
                })
                .collect();
            vec![
                Input::I64(vec![1, len], ids),
                Input::I64(vec![1, len], vec![1; len]),
                Input::I64(vec![1, len], vec![0; len]),
            ]
        }
        other => panic!("unknown model {other}"),
    }
}

/// One side of the comparison: compile a model for the inputs' shapes, then run sessions of it.
pub trait Runtime: Sync {
    type Model: Sync;
    type Session;
    fn load(&self, path: &str, inputs: &[Input]) -> Self::Model;
    fn session(&self, model: &Self::Model) -> Self::Session;
    fn run(&self, session: &mut Self::Session, inputs: &[Input]) -> Vec<Vec<f32>>;
}

/// With `NN_SESSIONS=n`: `n` sessions of one loaded model embed `runs` inputs between them, each on its own thread
/// taking the next input as it finishes, the way the scan's session pool serves documents.
fn sessions_main<R: Runtime>(name: &str, runtime: &R, sessions: usize) {
    let args = crate::args();
    let model = args[0].as_str();
    let path = format!(
        "{}/{}",
        args[1],
        MODELS.iter().find(|(m, _)| *m == model).expect("model").1
    );
    let runs: usize = args[2].parse().unwrap();
    let threads: usize = args[3].parse().unwrap();
    let load_start = load_average();
    let inputs: Vec<Vec<Input>> = (0..runs).map(|seed| inputs(model, seed)).collect();
    let started = Instant::now();
    let compiled = runtime.load(&path, &inputs[0]);
    let load_ms = started.elapsed().as_secs_f64() * 1e3;
    let rss_loaded = peak_rss_bytes();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let started = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..sessions {
            let (compiled, inputs, next) = (&compiled, &inputs, &next);
            scope.spawn(move || {
                let mut session = runtime.session(compiled);
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(input) = inputs.get(i) else { break };
                    runtime.run(&mut session, input);
                }
            });
        }
    });
    let elapsed = started.elapsed().as_secs_f64();
    crate::record!(
        "impl" => name,
        "model" => model,
        "sessions" => sessions,
        "threads" => threads,
        "load_ms" => load_ms,
        "docs" => runs,
        "docs_per_s" => runs as f64 / elapsed,
        "rss_after_load_mb" => rss_loaded as f64 / 1048576.0,
        "peak_rss_mb" => peak_rss_bytes() as f64 / 1048576.0,
        "load_start" => load_start,
        "load_end" => load_average(),
    );
}

/// Input `i` of every run, back to back, in `<prefix>.<i>.bin`, for running the same inputs through another runtime.
/// Variable-length inputs (BGE) are not dumped: their runs differ in shape.
fn dump_inputs(prefix: &str, inputs: &[Vec<Input>]) {
    for i in 0..inputs[0].len() {
        let mut bytes = Vec::new();
        let mut shape = None;
        for run in inputs {
            let (s, data) = match &run[i] {
                Input::F32(s, d) => (s, d.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()),
                Input::I64(s, d) => (s, d.iter().flat_map(|v| v.to_le_bytes()).collect()),
            };
            if shape.get_or_insert(s.clone()) != s {
                return;
            }
            bytes.extend(data);
        }
        std::fs::write(format!("{prefix}.{i}.bin"), bytes).unwrap();
    }
}

/// `<model> <models dir> <runs> <threads> [dump file]`: load time, latency over `runs` inputs, throughput of four
/// concurrent sessions, peak RSS; the outputs of every input go to the dump file for an accuracy comparison.
pub fn main<R: Runtime>(name: &str, runtime: &R) {
    if let Some(sessions) = std::env::var("NN_SESSIONS").ok().and_then(|n| n.parse().ok()) {
        return sessions_main(name, runtime, sessions);
    }
    let args = crate::args();
    let model = args[0].as_str();
    let path = format!(
        "{}/{}",
        args[1],
        MODELS.iter().find(|(m, _)| *m == model).expect("model").1
    );
    let runs: usize = args[2].parse().unwrap();
    let threads: usize = args[3].parse().unwrap();
    let load_start = load_average();
    let inputs: Vec<Vec<Input>> = (0..runs).map(|seed| inputs(model, seed)).collect();
    if let Ok(prefix) = std::env::var("NN_DUMP_INPUTS") {
        dump_inputs(&prefix, &inputs);
    }
    let started = Instant::now();
    let compiled = runtime.load(&path, &inputs[0]);
    let load_ms = started.elapsed().as_secs_f64() * 1e3;
    let rss_loaded = peak_rss_bytes();
    let mut session = runtime.session(&compiled);
    let first = Instant::now();
    let mut outputs = vec![runtime.run(&mut session, &inputs[0])];
    let first_ms = first.elapsed().as_secs_f64() * 1e3;
    let mut times = Vec::with_capacity(runs);
    for input in &inputs[1..] {
        let started = Instant::now();
        outputs.push(runtime.run(&mut session, input));
        times.push(started.elapsed().as_secs_f64() * 1e3);
    }
    let sessions = 4;
    let per = (runs / 2).max(2);
    let started = Instant::now();
    std::thread::scope(|scope| {
        for s in 0..sessions {
            let (compiled, inputs) = (&compiled, &inputs);
            scope.spawn(move || {
                let mut session = runtime.session(compiled);
                for i in 0..per {
                    runtime.run(&mut session, &inputs[(s + i) % inputs.len()]);
                }
            });
        }
    });
    let throughput = (sessions * per) as f64 / started.elapsed().as_secs_f64();
    if let Some(dump) = args.get(4) {
        let mut bytes = Vec::new();
        for out in outputs.iter().flatten() {
            bytes.extend((out.len() as u64).to_le_bytes());
            bytes.extend(out.iter().flat_map(|v| v.to_le_bytes()));
        }
        std::fs::write(dump, bytes).unwrap();
    }
    crate::record!(
        "impl" => name,
        "model" => model,
        "threads" => threads,
        "load_ms" => load_ms,
        "first_ms" => first_ms,
        "median_ms" => quantile(&times, 0.5),
        "min_ms" => quantile(&times, 0.0),
        "runs" => times.len(),
        "images_per_s_4_sessions" => throughput,
        "rss_after_load_mb" => rss_loaded as f64 / 1048576.0,
        "peak_rss_mb" => peak_rss_bytes() as f64 / 1048576.0,
        "load_start" => load_start,
        "load_end" => load_average(),
    );
}
