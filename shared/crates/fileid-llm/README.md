# fileid-llm

FileID's own transformer runtime in pure Rust with no third-party dependencies: GGUF reader and writer, kernels for F32, F16, BF16, Q4_0, Q4_1, Q5_0, Q5_1, Q8_0, Q4_K, Q5_K and Q6_K (portable, AArch64 `sdot`, x86-64 AVX2 and VNNI), a persistent thread pool, a byte-level BPE tokenizer, and a Qwen3 decoder with an f16 KV cache. It lives outside every workspace. The engine links it only with its off-by-default `own-llm` feature, to serve Qwen3-VL describe and text chat in-process on the CPU; llama-server serves everything else.

Everything here is written from public format descriptions and published algorithms and is Apache-2.0. No llama.cpp or MLX source is used or translated; they are only intended as black-box binaries for measurement. This is an engineering note, not a legal opinion on patents.

## Layout

| Path | Purpose |
| --- | --- |
| `src/gguf` | Bounds-checked GGUF v2/v3 reader, streaming writer |
| `src/quant` | f16, bf16, Q4_0, Q4_1, Q5_0, Q5_1, Q8_0, Q4_K, Q5_K, Q6_K block formats, int8 activation quantiser |
| `src/kernel` | Scalar oracle, NEON four-row kernels, row-parallel matmul, thread pool |
| `src/tokenizer` | Qwen pre-tokenizer, byte-level BPE, ChatML renderer |
| `src/model` | Config, weights, RoPE, RMSNorm, attention, decoder, synthetic test model |
| `src/convert` | `fileid-llm-convert`: MLX 4-bit safetensors to a text-only GGUF |
| `src/vulkan` | Vulkan compute backend: own bindings to the system loader, SPIR-V kernels (Q8_0, Q4_K, Q6_K products, norm, RoPE, attention, SwiGLU), GPU-resident layers and f16 KV cache; the vision towers (tiled F32/F16/Q8_0 products, layer and RMS norm, 2-D rotary, bidirectional attention, GELU/SiLU, pooling) |
| `src/vlm.rs`, `src/vision` | Qwen3-VL image description and text chat on a text GGUF plus its projector (the engine's `own-llm` feature calls this) |
| `src/batch.rs`, `src/model/batch.rs`, `src/model/prefix.rs` | Continuous batching of single-image descriptions and reuse of the prompt's opening run across requests |
| `examples/fileid-llm` | Command line tool: `fileid-llm gen \| logits \| bench \| describe \| describe-batch \| embed-image` |
| `examples/fileid-llm-convert.rs` | MLX 4-bit safetensors to GGUF |
| `examples/fileid-llm-gpubench` | Metal Q8_0 matvec prototype (`--features gpu-experimental`, macOS) |
| `bench/` | 20-prompt set, gate driver, logit comparison, reference BPE |
| `tools/` | Unicode table generator |

`unsafe` appears in three places only, each with a SAFETY note: the NEON kernels, the thread pool's lifetime erasure, and its disjoint-slice splitter.

## Use

```
cargo build --release --examples
target/release/examples/fileid-llm-convert <mlx-model-dir> model-q8_0.gguf q8_0     # or f16, q4_k
target/release/examples/fileid-llm gen --model model-q8_0.gguf --prompt "The capital of France is" --threads 6
target/release/examples/fileid-llm bench --model model-q8_0.gguf --threads 4 --prompt-tokens 512 --gen-tokens 128
FILEID_LLM_GGUF=model-q8_0.gguf cargo test --release      # adds real-weight gates
python3 -I bench/ref_bpe.py tokenizer.json tests/golden    # regenerate tokenizer goldens
```

The q4_k conversion requantises already 4-bit weights, so it is valid for speed and kernel tests but not for quality comparison. The token embedding table stays Q8_0 in that file.

## Quantisation formats

Dequantisation of every format is bit-identical to ggml's reference. `bench/ggml_quant_dump.c` writes random blocks, ggml's dequantised floats and its row products from a llama.cpp build; `FILEID_LLM_GGML_DUMP=<dir> cargo test --release --test ggml_reference` compares them.

Weights are regrouped four rows at a time at load. Q4_0 and Q5_0 become eight-bit centred weights in the Q8_0 layout (exact), Q4_1 and Q5_1 keep unsigned weights with a per-block minimum, and Q5_K and Q6_K store one byte per weight, so the four-bit and five-bit formats take 1.3 to 1.9 times their file size in memory. Q4_K, Q5_K and Q6_K products follow the accumulation order of llama.cpp's repacked AArch64 kernels, including the Q6_K difference between its four-token and single-token kernels (the last `n % 4` tokens of a batch use the single-token form). BF16 weights are multiplied with f32 activations; llama.cpp rounds the activations to bf16 first, so BF16 products can differ from it by up to about 1e-2 relative.

## Comparing with llama.cpp number for number

On AArch64 with native half-precision arithmetic, `describe`, `embed-image`, `logits` and `Vlm` follow the arithmetic of llama.cpp's CPU kernels by default (rounding, accumulation order, half-precision flash attention for small batches, the tiled kernel for long ones, the portable Q8_0 order for projector weights). Against a b9254 ARM build without Accelerate, with the same 4 threads, this reproduces image embeddings byte for byte and 80-token greedy text on all ten test screenshots, and the 19-prompt Q8_0 logits with zero difference. The half-precision steps use native `fmla`/`fadd`/`fmul`, and the f32 tile kernel scores four queries per key load; both are tested bit for bit against the portable evaluations. `--fast-attention` selects the f32 attention path instead (Q8_0 logits then differ by up to about 1.0 and greedy text is identical on 2 of the 10 screenshots); `--llama-attention` forces the llama arithmetic on a CPU without native half arithmetic, where it is emulated in software. Other CPUs default to the fast path, since the half-precision steps are specific to llama.cpp's AArch64 kernels. Output still differs from a llama.cpp build that uses Accelerate or Metal, and from a different llama.cpp version. `bench/llama_lm_dump.cpp` and `bench/llama_clip_dump_hook.txt` are the dev-only harness pieces used to dump the reference's layer outputs; `fileid-llm describe --trace-dir DIR` writes ours in the same file naming.

## Prefix cache and batched decoding

Each description starts with the same run of tokens (chat template head and instruction text) when the image comes after the text. `Model::start_with_prefix` keeps that run's keys and values and, when the next request opens with exactly the same tokens, copies them instead of computing them; only an exact match of the whole run is reused, since splitting a run changes the attention kernel and the Q6_K accumulation of the later part. On a Vulkan device the reused run is the start of the device cache, dropped whenever the cache restarts. `Runtime::admit` encodes and prefills a request and adds it to a `Batch`; `Runtime::step` feeds one token to every sequence with each weight matrix read once (`QMatrix::matmul_group_alone`), and each row's logits are bit for bit those of decoding that sequence alone, so greedy text is unchanged by either feature (`src/model/batch_tests.rs`; `tests/batch_real.rs` on real weights with `FILEID_LLM_VLM_GGUF`, `FILEID_LLM_VLM_MMPROJ`, `FILEID_LLM_VLM_IMAGES`). On a Vulkan device `admit` completes each request by itself. `fileid-llm describe-batch --images a.ppm,b.ppm,... --batch N` (or `--sequential`, `--no-prefix-cache`) prints per-phase totals and files per second.

## Vulkan backend

`fileid-llm gen|logits|describe ... --vulkan` (or `Model::load_vulkan`, `VlmOptions { vulkan: true, .. }`) runs the language model on a Vulkan device. The library opens `libvulkan.so.1` / `vulkan-1.dll` at run time (`FILEID_VULKAN_LIB` names another library, for example MoltenVK on a Mac; `FILEID_VULKAN_SOFTWARE=1` lets the CLI accept a CPU implementation such as lavapipe) and links nothing.

The same option runs the vision tower on the device: Qwen3-VL (with the deepstack taps), Qwen2.5-VL (windowed attention), Pixtral/Mistral 3 and Gemma 3's SigLIP. Weights are uploaded once at load (F32, F16 and Q8_0 as stored, other types widened to F32), activations stay on the device between layers, and each layer is one submission. The host still gathers patches and builds the rotary tables, position embeddings and attention windows. With `vulkan: true` a `Vlm` keeps whichever half the device cannot run (a missing limit or layout) on the CPU and fails only when neither half fits; Gemma's language model always stays on the CPU, so `GemmaVlm::load_with(.., vulkan: true)` fails when the SigLIP tower cannot run and the caller falls back. The GPU tower keeps activations in single precision: it matches the CPU's exact mode (`VisionEncoder::load_with(.., exact: true)`) to a cosine of 1 - 1e-6, and differs from the default CPU tower, which rounds activations to int8 before Q8_0 products as llama.cpp does, by that rounding.

Shaders live in `src/vulkan/shaders/*.comp`; the compiled SPIR-V is checked in under `shaders/spv` with its digest in `shaders/DIGESTS`. Rebuild with `GLSLANG=/path/to/glslangValidator python3 tools/build_shaders.py` (glslang 16.7.0 produced the checked-in files; `--check` reproduces them, `--digests` only verifies the digest file). Weights are repacked on upload into word-aligned arrays (Q8_0 into int8 words plus half scales, Q6_K into 208-byte blocks plus half `d`), large matrices are split into row ranges that fit one storage buffer, and activations are quantised on the GPU with the same arithmetic as the CPU path.

Tests: `cargo test --release --lib vulkan::` needs a device (set `FILEID_REQUIRE_VULKAN=1` to make a missing one a failure; CI uses lavapipe). `FILEID_LLM_GGUF=model.gguf cargo test --release --test vulkan_real` compares against the CPU path on real weights.
