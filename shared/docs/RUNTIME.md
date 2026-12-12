# Inference runtime — how the engine runs its models

The shared Rust engine (`fileid-engine`) runs every ONNX model it ships (CLIP image
and text, RAM++, YuNet, SFace, Face Mesh, BGE) on **fileid-nn**
(`shared/crates/fileid-nn`): FileID's own ONNX runtime, Apache-2.0, with no
dependencies, compiled into the engine binary. There is no runtime library to install,
locate, pin, sign or bundle, and it is the same runtime on Windows, macOS and Linux. No
ONNX Runtime and no tract ship in the engine, the CLI, the TUI, the GTK app or any
Windows package (tract survives only in `shared/bench/old`, which never ships).

| OS | Inference | Library to ship |
|---------|--------------------------------------------------|-----------------|
| macOS | fileid-nn, CPU (the app's own MLX adapters handle scan CLIP and RAM++) | none |
| Linux | fileid-nn, CPU | none |
| Windows | fileid-nn, CPU | none |

The **AI model weights** are separate (`fileid models download`, Settings → Local AI).
fileid-nn loads and runs those `.onnx` files directly.

## The runtime

- **Loading** reads the protobuf with bounds on every length, streams tensor data from
  the file in chunks (nothing is allocated beyond what the file holds), and refuses
  unsupported operators, external data and malformed graphs with an error, never a panic.
- **Compiling** infers dtypes, folds constants, drops no-op casts and fuses LayerNorm,
  GELU, MatMul/Gemm + bias (+ReLU), Conv + BatchNorm (+ReLU/PReLU) and the RAM++
  label-embedding sum. Each distinct input shape gets a plan (cached, 32 per model)
  with shapes resolved and a buffer layout: from each operator's in-place reuse and
  each value's last reader, every buffer a run takes gets a slot, shared by buffers
  that are never alive at once, so a session holds the peak live set instead of
  every size it was ever asked for.
- **Kernels**: packed GEMM with a scalar, NEON, AVX2+FMA (runtime-detected) and, on
  Apple silicon, an AMX micro-kernel; convolution through im2col or a direct depthwise
  path. Accumulation is f32.
- **f16 weights** (RAM++) stay half-precision in memory and are widened exactly into f32
  per GEMM block; activations are f32, so results match f32 execution.

## The seam

`platforms/windows/src/engine/src/models/inference.rs` is the one inference seam:
named tensors in, tensors out, loaded from a path. Every wrapper (`sface.rs`,
`yunet.rs`, `mobileclip.rs`, `clip_text.rs`, `bge_text.rs`, `ram_plus.rs`,
`face_mesh.rs`) loads through `inference::load_session`.

- A compiled model is shared by every session loaded from the same file with the
  same input contract; each session owns only its run state. A worker pool costs one
  copy of the weights.
- A wrapper states its input contract (element type, fixed or symbolic dimensions),
  checked against the model when it loads: a fixed batch of 1 for the face models, a
  symbolic batch for CLIP and RAM++, a symbolic sequence length for BGE.
- Preprocessing and decoding stay in the wrappers.

`models::runtime::inference_backend()` names the backend for logs and status: always
`fileid-nn-cpu`. The IPC `executionProvider` field carries the same string.

## Threads

Model runs share one process-wide worker pool sized by `inference::matmul_threads()`:
the performance cores (`hw.perflevel0.physicalcpu` on Apple silicon, the efficiency-class
split on hybrid Windows parts, physical cores elsewhere), capped at 16 and the CPUs the
process may use, or `FILEID_NN_THREADS` (the older `FILEID_TRACT_THREADS` is still read)
when set (`1` is single-threaded). It is set once before the first model loads, so every
entry point (engine, CLI, GTK app, tests) behaves the same. Sessions running at once each
publish their work in a slot of the pool and idle threads serve any of them, so a worker pool
of sessions shares the cores; `inference::single_threaded` keeps a caller's runs on its thread (the Mac face path,
which already fills the cores, and BGE whenever several of its sessions are alive: a pool of
single-threaded sessions embeds documents faster than the same sessions splitting each run
over the shared workers). Sessions loaded from one file share one copy of the weights; each
keeps only its own scratch buffers, a few MB for BGE. `FILEID_MODEL_POOL_SIZE` sets how many sessions each
pooled model gets (workers wait on a session's lock, so a pool of 1 serializes RAM++).
`FILEID_NN_NO_AMX=1` turns the AMX kernel off and `FILEID_NN_SCALAR=1` forces the scalar
kernels, for diagnosis; `FILEID_NN_PROFILE=1` prints per-operator timings.

## GPU

There is no GPU inference backend, on any platform. A GPU backend is a later, measured,
cross-platform decision: adding one on a single platform would make the platforms
differ. The llama.cpp runtimes (Describe Files, Chat) are separate and still use Vulkan
or CUDA when present.

## Parity guard

`shared/test-corpus/model-golden/*.json` holds golden outputs of the seven models for
fixed synthetic inputs, generated with ONNX Runtime 1.22.0 (CPU) before it was removed
(each file's `generator` says so): output shape, L2 norm, the first 16 values and 16
values spread across each output. The engine tests in `models/*/golden_tests` compare
against them when `FILEID_TEST_MODELS_DIR` points at a models folder in the engine
layout (`sface/`, `yunet/`, `mobileclip/`, `clip_text/`, `bge_text/`, `face_mesh/`,
`ram_plus/`); without it they print a skip line and pass, so a release must run them
with the models present:

```sh
FILEID_TEST_MODELS_DIR=<models dir> cargo test --lib golden_tests -- --nocapture
```

`FILEID_GOLDEN_WRITE=1` creates a golden that does not exist yet. Overwriting one also
needs `FILEID_GOLDEN_REBASE=1`, and the file then records that fileid-nn rebased it:
a rebased golden no longer checks fileid-nn against an independent runtime. Do that only
for a deliberate model or runtime change, and review the diff.
