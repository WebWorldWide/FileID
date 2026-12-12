# fileid-nn

FileID's own ONNX runtime in pure Rust with no third-party dependencies. It runs the seven models the engine ships (the CLIP image and text towers, BGE-small, RAM++, YuNet, SFace and the face mesh) on the CPU, the same on macOS, Windows and Linux. It replaced tract (`tract-onnx` 0.23.11) and `ndarray` in the engine; see DECISIONS 2026-12-08.

Everything here is written from the ONNX operator specification and published algorithms and is Apache-2.0. The Apple AMX micro-kernel follows the instruction encoding used by the MIT/Apache-2.0 `apple_amx_mmm_f32_32x32` kernel in tract-linalg.

## Layout

| Path | Purpose |
| --- | --- |
| `src/proto.rs`, `src/onnx.rs` | Bounds-checked protobuf reader; `ModelProto` parser that streams tensor data from the file in 1 MiB chunks and never allocates past what the file holds |
| `src/tensor.rs` | f32, i64 and bool tensors; f16 weights kept as half-precision storage and widened exactly |
| `src/graph.rs` | Dtype inference, constant folding, pruning, no-op cast removal, fusions (LayerNorm, GELU and QuickGELU, MatMul/Gemm + bias + ReLU, Conv + BatchNorm + ReLU/PReLU, BatchNorm as affine, Mul + ReduceSum as a weighted sum) |
| `src/plan.rs` | Per-input-shape plans: resolved shapes, last-use buffer release, in-place reuse, per-operator profiling |
| `src/arena.rs` | Buffer layout per plan: lifetime intervals of the buffers a run takes, placed into shared slots the session keeps |
| `src/ops` | Operators: elementwise and broadcast, layout, reductions, normalization, softmax, convolution (im2col, pointwise, depthwise), pooling, resize, pad |
| `src/gemm` | Packed GEMM with fused bias and activation epilogues; scalar (4x8), NEON (8x12), AVX2+FMA (6x16, runtime-detected) and Apple AMX (32x32) micro-kernels, AMX for operands of 32 rows or more and NEON below |
| `src/pool.rs` | Persistent worker pool shared by every session: concurrent sessions publish their work in slots of their own and idle threads serve any of them |
| `tests/robustness.rs` | Hand-encoded model, every truncation, 20,000 random mutations and huge declared sizes: errors, never panics |
| `examples/dump.rs` | Prints a model's operators, attributes and initializer types |

Operators: Identity, Dropout, Relu, Sigmoid, Erf, Exp, Sqrt, Neg, Tanh, Reciprocal, Add, Sub, Mul, Div, Pow, Equal, Less, Greater, Where, Cast, PRelu, BatchNormalization, MatMul, Gemm, Conv, MaxPool, GlobalAveragePool, Resize (nearest, asymmetric, floor), Pad (constant), LayerNormalization, Softmax, ReduceMean, ReduceSum, ReduceL2, ArgMax, Transpose, Reshape, Flatten, Squeeze, Unsqueeze, Concat, Slice, Gather, Expand, Shape, ConstantOfShape, Range, Constant. Anything else, a non-default domain or external tensor data is refused at load with an error.

`unsafe` appears only in the GEMM micro-kernels (NEON, AVX2, AMX inline assembly, and the raw-pointer packing they read) and in the thread pool's lifetime erasure and disjoint-slice splitter, each with a SAFETY note.

## Use

```rust
let model = std::sync::Arc::new(fileid_nn::Model::load("model.onnx")?);
let mut session = fileid_nn::Session::new(model.clone());
let outputs = session.run(vec![fileid_nn::Tensor::f32(vec![1, 3, 224, 224], pixels)])?;
```

`set_threads(n)` sizes the pool once per process; `single_threaded(|| ...)` keeps a caller's runs on its own thread. `FILEID_NN_PROFILE=1` prints per-operator timings and weight sizes, `FILEID_NN_NO_AMX=1` turns the AMX kernel off, `FILEID_NN_SCALAR=1` forces the scalar kernels.

```
cargo test --release                                  # unit, kernel and robustness tests
cargo run --release --example dump -- model.onnx      # inspect a model
```

The engine's `models/*/golden_tests` (against ONNX Runtime 1.22.0 goldens) and its ignored `nn_parity_tests` (against outputs recorded from tract on real photos) cover the real models; both need `FILEID_TEST_MODELS_DIR`.
