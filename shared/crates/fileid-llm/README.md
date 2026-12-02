# fileid-llm

FileID's own transformer runtime in pure Rust with no third-party dependencies: GGUF reader and writer, Q8_0 / Q4_K / F16 kernels (portable and AArch64 `sdot`), a persistent thread pool, a byte-level BPE tokenizer, and a Qwen3 decoder with an f16 KV cache. It lives outside every workspace. The engine links it only with its off-by-default `own-llm` feature, to serve Qwen3-VL describe and text chat in-process on the CPU; llama-server serves everything else.

Everything here is written from public format descriptions and published algorithms and is Apache-2.0. No llama.cpp or MLX source is used or translated; they are only intended as black-box binaries for measurement. This is an engineering note, not a legal opinion on patents.

## Layout

| Path | Purpose |
| --- | --- |
| `src/gguf` | Bounds-checked GGUF v2/v3 reader, streaming writer |
| `src/quant` | f16, Q8_0, Q4_K block formats, int8 activation quantiser |
| `src/kernel` | Scalar oracle, NEON four-row kernels, row-parallel matmul, thread pool |
| `src/tokenizer` | Qwen pre-tokenizer, byte-level BPE, ChatML renderer |
| `src/model` | Config, weights, RoPE, RMSNorm, attention, decoder, synthetic test model |
| `src/convert` | `fileid-llm-convert`: MLX 4-bit safetensors to a text-only GGUF |
| `src/vlm.rs`, `src/vision` | Qwen3-VL image description and text chat on a text GGUF plus its projector (the engine's `own-llm` feature calls this) |
| `examples/fileid-llm` | Command line tool: `fileid-llm gen \| logits \| bench \| describe \| embed-image` |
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

## Comparing with llama.cpp number for number

`describe`, `embed-image` and `logits` take `--llama-attention`, which makes the vision tower and the language model follow the arithmetic of llama.cpp's CPU kernels (rounding, accumulation order, half-precision flash attention for small batches, the tiled kernel for long ones, the portable Q8_0 order for projector weights). Against a b9254 ARM build without Accelerate, with the same 4 threads, it reproduces image embeddings byte for byte and 80-token greedy text on all ten test screenshots. It is slow and meant for validation; the default path keeps the fast f32 attention. `bench/llama_lm_dump.cpp` and `bench/llama_clip_dump_hook.txt` are the dev-only harness pieces used to dump the reference's layer outputs; `fileid-llm describe --trace-dir DIR` writes ours in the same file naming.
