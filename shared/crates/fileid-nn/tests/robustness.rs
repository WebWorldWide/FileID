//! A small hand-encoded model, then truncated and mutated copies of it: every malformed file must be refused with an
//! error (or load as some other valid model), never panic or allocate without bound.

use std::sync::Arc;

use fileid_nn::{Model, Session, Tensor};

fn varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn field_varint(number: u32, v: u64, out: &mut Vec<u8>) {
    varint(u64::from(number) << 3, out);
    varint(v, out);
}

fn field_bytes(number: u32, bytes: &[u8], out: &mut Vec<u8>) {
    varint((u64::from(number) << 3) | 2, out);
    varint(bytes.len() as u64, out);
    out.extend_from_slice(bytes);
}

fn value_info(name: &str, dims: &[u64]) -> Vec<u8> {
    let mut shape = Vec::new();
    for d in dims {
        let mut dim = Vec::new();
        field_varint(1, *d, &mut dim);
        field_bytes(1, &dim, &mut shape);
    }
    let mut tensor = Vec::new();
    field_varint(1, 1, &mut tensor);
    field_bytes(2, &shape, &mut tensor);
    let mut ty = Vec::new();
    field_bytes(1, &tensor, &mut ty);
    let mut out = Vec::new();
    field_bytes(1, name.as_bytes(), &mut out);
    field_bytes(2, &ty, &mut out);
    out
}

fn node(op: &str, inputs: &[&str], outputs: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for i in inputs {
        field_bytes(1, i.as_bytes(), &mut out);
    }
    for o in outputs {
        field_bytes(2, o.as_bytes(), &mut out);
    }
    field_bytes(4, op.as_bytes(), &mut out);
    out
}

/// `y = Relu(x · W + b)` with x `[2, 4]`, W `[4, 3]` (f16), b `[3]`.
fn model() -> (Vec<u8>, Vec<f32>, Vec<f32>) {
    let w: Vec<f32> = (0..12).map(|i| (i as f32 - 5.5) * 0.25).collect();
    let b = vec![0.5f32, -1.0, 0.25];
    let half = |v: f32| -> u16 {
        let bits = v.to_bits();
        let sign = ((bits >> 16) & 0x8000) as u16;
        if v == 0.0 {
            return sign;
        }
        let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
        sign | ((exp as u16) << 10) | ((bits >> 13) & 0x3ff) as u16
    };
    let mut wt = Vec::new();
    field_varint(1, 4, &mut wt);
    field_varint(1, 3, &mut wt);
    field_varint(2, 10, &mut wt);
    field_bytes(8, b"W", &mut wt);
    field_bytes(
        9,
        &w.iter().flat_map(|v| half(*v).to_le_bytes()).collect::<Vec<u8>>(),
        &mut wt,
    );
    let mut bt = Vec::new();
    field_varint(1, 3, &mut bt);
    field_varint(2, 1, &mut bt);
    field_bytes(8, b"b", &mut bt);
    field_bytes(9, &b.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>(), &mut bt);
    let mut graph = Vec::new();
    field_bytes(1, &node("MatMul", &["x", "W"], &["xw"]), &mut graph);
    field_bytes(1, &node("Add", &["xw", "b"], &["s"]), &mut graph);
    field_bytes(1, &node("Relu", &["s"], &["y"]), &mut graph);
    field_bytes(5, &wt, &mut graph);
    field_bytes(5, &bt, &mut graph);
    field_bytes(11, &value_info("x", &[2, 4]), &mut graph);
    field_bytes(12, &value_info("y", &[2, 3]), &mut graph);
    let mut opset = Vec::new();
    field_varint(2, 17, &mut opset);
    let mut model = Vec::new();
    field_varint(1, 8, &mut model);
    field_bytes(7, &graph, &mut model);
    field_bytes(8, &opset, &mut model);
    (model, w, b)
}

fn input() -> Tensor {
    Tensor::f32(vec![2, 4], (0..8).map(|i| i as f32 * 0.5 - 1.0).collect())
}

/// Loads `bytes` and, if that works, runs it; panics surface as test failures.
fn exercise(bytes: &[u8]) {
    if let Ok(model) = Model::from_bytes(bytes) {
        let _ = Session::new(Arc::new(model)).run(vec![input()]);
    }
}

#[test]
fn the_hand_encoded_model_computes_its_layer() {
    let (bytes, w, b) = model();
    let model = Arc::new(Model::from_bytes(&bytes).unwrap());
    assert_eq!(model.inputs()[0].name, "x");
    assert_eq!(model.outputs()[0].dims, [Some(2), Some(3)]);
    let x = input();
    let out = Session::new(model).run(vec![x.clone()]).unwrap();
    let x = x.as_f32().unwrap();
    for i in 0..2 {
        for j in 0..3 {
            let s: f32 = (0..4).map(|p| x[i * 4 + p] * w[p * 3 + j]).sum::<f32>() + b[j];
            assert!((out[0].as_f32().unwrap()[i * 3 + j] - s.max(0.0)).abs() < 1e-6);
        }
    }
}

/// `y = Gemm(MatMul(x, W1) + c, W2ᵀ)` with weights large enough (W1 f32 `[512, 600]`, W2 f16
/// `[1024, 600]`) that the file loader packs them straight from disk, plus a large constant `c`
/// read by an elementwise operator.
fn large_model() -> Vec<u8> {
    let tensor = |name: &[u8], dims: &[u64], data_type: u64, raw: Vec<u8>| {
        let mut t = Vec::new();
        for d in dims {
            field_varint(1, *d, &mut t);
        }
        field_varint(2, data_type, &mut t);
        field_bytes(8, name, &mut t);
        field_bytes(9, &raw, &mut t);
        t
    };
    let w1: Vec<u8> = (0..512 * 600)
        .flat_map(|i| ((i % 613) as f32 * 0.003 - 0.9).to_le_bytes())
        .collect();
    let w2: Vec<u8> = (0..1024 * 600)
        .flat_map(|i| (0x3000u16 + (i % 2048) as u16).to_le_bytes())
        .collect();
    let c: Vec<u8> = (0..2 * 600 * 256)
        .flat_map(|i| ((i % 97) as f32 * 0.01).to_le_bytes())
        .collect();
    let mut gemm = node("Gemm", &["s", "W2"], &["y"]);
    let mut attr = Vec::new();
    field_bytes(1, b"transB", &mut attr);
    field_varint(3, 1, &mut attr);
    field_varint(20, 2, &mut attr);
    field_bytes(5, &attr, &mut gemm);
    let mut graph = Vec::new();
    field_bytes(1, &node("MatMul", &["x", "W1"], &["xw"]), &mut graph);
    let mut reduce = node("ReduceSum", &["c"], &["cs"]);
    let mut axes = Vec::new();
    field_bytes(1, b"axes", &mut axes);
    field_varint(8, 2, &mut axes);
    field_varint(20, 7, &mut axes);
    field_bytes(5, &axes, &mut reduce);
    let mut keepdims = Vec::new();
    field_bytes(1, b"keepdims", &mut keepdims);
    field_varint(3, 0, &mut keepdims);
    field_varint(20, 2, &mut keepdims);
    field_bytes(5, &keepdims, &mut reduce);
    field_bytes(1, &reduce, &mut graph);
    field_bytes(1, &node("Add", &["xw", "cs"], &["s"]), &mut graph);
    field_bytes(1, &gemm, &mut graph);
    field_bytes(5, &tensor(b"W1", &[512, 600], 1, w1), &mut graph);
    field_bytes(5, &tensor(b"W2", &[1024, 600], 10, w2), &mut graph);
    field_bytes(5, &tensor(b"c", &[2, 600, 256], 1, c), &mut graph);
    field_bytes(11, &value_info("x", &[2, 512]), &mut graph);
    field_bytes(12, &value_info("y", &[2, 1024]), &mut graph);
    let mut opset = Vec::new();
    field_varint(2, 11, &mut opset);
    let mut model = Vec::new();
    field_varint(1, 8, &mut model);
    field_bytes(7, &graph, &mut model);
    field_bytes(8, &opset, &mut model);
    model
}

#[test]
fn weights_packed_from_the_file_equal_weights_parsed_in_memory() {
    let bytes = large_model();
    let path = std::env::temp_dir().join(format!("fileid-nn-large-{}.onnx", std::process::id()));
    std::fs::write(&path, &bytes).unwrap();
    let x = Tensor::f32(vec![2, 512], (0..1024).map(|i| (i % 29) as f32 * 0.1 - 1.4).collect());
    let from_file = Session::new(Arc::new(Model::load(&path).unwrap()))
        .run(vec![x.clone()])
        .unwrap();
    let from_bytes = Session::new(Arc::new(Model::from_bytes(&bytes).unwrap()))
        .run(vec![x])
        .unwrap();
    assert_eq!(from_file[0].shape, [2, 1024]);
    let bits = |t: &Tensor| t.as_f32().unwrap().iter().map(|v| v.to_bits()).collect::<Vec<u32>>();
    assert_eq!(bits(&from_file[0]), bits(&from_bytes[0]));
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn the_file_loader_reads_what_the_byte_loader_reads() {
    let (bytes, ..) = model();
    let path = std::env::temp_dir().join(format!("fileid-nn-robustness-{}.onnx", std::process::id()));
    std::fs::write(&path, &bytes).unwrap();
    let from_file = Session::new(Arc::new(Model::load(&path).unwrap()))
        .run(vec![input()])
        .unwrap();
    let from_bytes = Session::new(Arc::new(Model::from_bytes(&bytes).unwrap()))
        .run(vec![input()])
        .unwrap();
    assert_eq!(from_file[0], from_bytes[0]);
    for cut in [1, bytes.len() / 3, bytes.len() / 2, bytes.len() - 1] {
        std::fs::write(&path, &bytes[..cut]).unwrap();
        assert!(Model::load(&path).is_err(), "a file cut at {cut} bytes loaded");
    }
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn every_truncation_is_refused_without_panicking() {
    let (bytes, ..) = model();
    for cut in 0..bytes.len() {
        exercise(&bytes[..cut]);
    }
}

#[test]
fn mutated_models_never_panic() {
    let (bytes, ..) = model();
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..20_000 {
        let mut copy = bytes.clone();
        for _ in 0..1 + next() % 4 {
            let at = (next() as usize) % copy.len();
            copy[at] = match next() % 3 {
                0 => next() as u8,
                1 => 0xff,
                _ => copy[at] ^ (1 << (next() % 8)),
            };
        }
        exercise(&copy);
    }
}

#[test]
fn huge_declared_sizes_are_errors_not_allocations() {
    let mut tensor = Vec::new();
    for _ in 0..4 {
        field_varint(1, 1 << 20, &mut tensor);
    }
    field_varint(2, 1, &mut tensor);
    let mut graph = Vec::new();
    field_bytes(5, &tensor, &mut graph);
    let mut model = Vec::new();
    field_bytes(7, &graph, &mut model);
    assert!(Model::from_bytes(&model).is_err());
    let mut long = Vec::new();
    varint((7 << 3) | 2, &mut long);
    varint(u64::MAX >> 1, &mut long);
    assert!(Model::from_bytes(&long).is_err());
}
