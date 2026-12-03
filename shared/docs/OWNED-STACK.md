# Owned stack: dependency plan and speed plan

Living plan for the owner's two standing asks:
1. Replace third-party code with FileID's own wherever ours is measured faster and smaller.
2. Make the in-house runtimes faster than the best outside ones. vLLM and TensorFold are the named bars, taken as inspiration, not as code.

Rationale lives in `DECISIONS.md` (2026-12-01, 2026-12-02 and 2026-12-03 entries). History lives in `STATE.md`. This file is the plan.

## Rules

- **What stays third party:**
  - OS frameworks and their bindings: Apple frameworks, the `windows` crate, `libc`, GTK4/libadwaita;
  - model runtimes, until ours beat them: llama.cpp, MLX and tract;
  - vetted crypto and TLS: `ring`, `rustls` and `blake3`;
  - SQLite: `rusqlite`, bundled;
  - toolchains.
- **What a replacement must show:** it beats the crate it replaces on speed and stripped size. That means `shared/bench`, medians of 7 runs, sides alternating, every run started at a one-minute load average under 6. It must also match the old behaviour exactly, pinned by golden or differential tests captured from the old crate before the switch.
- **Licensing and safety:** commercially clean (Apache-2.0 project; MIT/Apache/BSD inputs only); no telemetry; no new dependency without a `DECISIONS.md` entry.

## Done

| Replaced | By | Measured | Where |
|---|---|---|---|
| reqwest | `fileid-http` | see `STATE.md` 2026-12-02 | engine, CLI, TUI, GTK |
| instant-distance | `fileid-ann` | build 1.10x slower at 100k x 512 (open) | engine |
| kamadak-exif | `fileid-meta` | differential tests; bench pending | engine |
| symphonia | `fileid-audio` | differential tests; bench pending | engine |
| zip | `fileid-zip` | see `STATE.md` | engine |
| jpeg-decoder / zune-jpeg (scaled decode) | `fileid-jpeg` | see `STATE.md` | engine |
| uuid, hex, sha2, sysinfo | `util::*` | hex 1.3x to 3.2x; memory probes 1.3x to 41x | engine |
| walkdir | `util::walk::entries`, CLI `Files` | 1.02x (200k tree) to 1.52x | engine, CLI |
| base64 | `util::base64` | encode 1.27x to 1.59x, decode 1.03x to 1.11x | engine, `fileid-http` |
| async-channel | `util::mpmc`, GTK `channel.rs` | 1.43x to 2.04x | engine, GTK |
| tracing-subscriber, tracing-log, tracing-attributes | `logging::Logger` | golden byte-for-byte; bench queued | engine, CLI, TUI, GTK |
| pdfium-render + `pdfium.dll` (~15 MB per Windows arch) | `fileid-pdf` text; OS page rendering (PDFKit, `Windows.Data.Pdf`) | Windows render tests run only on Windows CI | engine, packaging |
| FFmpeg codecs for MP3, Opus, Vorbis, VP8, VP9 key frames, MJPEG | `fileid-video` | differential tests against ffmpeg | engine |

Unique normal-closure crates (`cargo tree -e normal --prefix none | sort -u | wc -l`):

| | engine | CLI | TUI | GTK |
|---|---|---|---|---|
| `agent/modernize` | 387 | 396 | 434 | 442 |
| `agent/integrate` (PR #388) | 235 | 236 | 279 | 293 |
| `agent/integrate-3`, current | about 195 | 123 | 169 | 177 |

The `integrate-3` engine figure is the sum of two separately measured lanes, 210 to 203 (logging) and 210 to 202 (pdfium). Re-measure it after the remaining merges.

## In flight (lanes on 2026-12-03)

- `owned-chrono`: chrono (about 14 crates) is replaced by an in-house civil-time module that uses the OS for local offsets. Golden tests pin chrono's outputs.

## Next, in order

1. **`image`, the largest remaining closure (about 39 crates).** We already own JPEG (`fileid-jpeg`) and inflate (`fileid-zip`). Still needed:
   - a PNG decoder (on our inflate);
   - GIF (LZW) and BMP, both small;
   - WebP lossless and lossy (VP8 intra is already in `fileid-video`);
   - TIFF baseline;
   - a resize kernel (`fileid-llm` already has the Pillow-exact resampler).

   Differential tests against image-rs on a corpus, fuzz tests, and the bench pair before switching.
2. **`rayon`** (rayon-core, crossbeam-deque, crossbeam-epoch, crossbeam-utils, either). `util::work_queue` and `fileid-llm`'s `Pool` already exist. Needs a bench on the hashing and capture-date pools.
3. **`parking_lot`.** Replace it with `std::sync` where std's futex-based locks measure the same or better.
4. **`tracing` facade** (tracing-core, once_cell, pin-project-lite). Our logger now owns the subscriber side; a small macro facade could own the rest.
5. **`serde_json`** (indexmap, hashbrown, itoa, ryu, memchr). This is the IPC hot path, so speed matters. Only after a bench of IPC encode and decode against the generated DTOs.
6. **Swift side:** GRDB and swift-transformers. Plan separately; SQLite via the system library is an option on the Mac.
7. **Not planned:** `tokio` (async runtime; replace only with a measured reason), `anyhow` (1 crate), and everything under Rules.

## Speed plan for `fileid-llm` (vLLM / TensorFold inspiration)

Research: `~/FileIDDev/briefs/i4/FASTER.md` and `~/FileIDDev/briefs/i4/TENSORFOLD.md` (dev notes, not in the repo). Decision: `DECISIONS.md` 2026-12-03.

Workload: thousands of images described one by one, each with the same instruction text, then one image, then 60 to 120 generated tokens.

| # | Item | Expected gain | Status |
|---|---|---|---|
| 1 | Per-stage benchmark harness (encode, prefill, decode, files/s) | measurement | partly in `describe` JSON |
| 2 | Vision encoders on the CPU (tiled attention) | Gemma 3 vision 75 s to 16-18 s per image, 0.5-0.9x llama.cpp's time, bit-identical | done (`llm7-gemma-speed`) |
| 3 | Vision encoders on Vulkan | 2-4x per image on the RTX 2060 (estimate) | lane `llm7-vulkan-vision` |
| 4 | Vulkan cooperative-matrix GEMM for the tower and prefill | prefill 3-8x on GPU (estimate) | next |
| 5 | Batched decode across files, batch-invariant (each stream equals its solo run) | 1.6-2.5x per image on GPU (estimate) | lane `llm7-throughput` |
| 6 | Instruction KV-prefix reuse, bit-identical | 2-8% per image (estimate) | lane `llm7-throughput` |
| 7 | Overlap the next image's encode with the current decode | hides encode on GPU | next |
| 8 | Metal backend; the Mac keeps MLX until it beats MLX on this workload | n/a | later |
| 9 | Greedy-exact speculative decoding (prompt lookup) | kept only if 10% or more | optional in `llm7-throughput` |
| 10 | Vulkan: one command buffer per token, argmax on the GPU (no 600 KB logits readback per token) | 5-15% of decode (estimate) | next, after `llm7-vulkan-vision` |
| 11 | Skip the last layer's attention output and MLP for prompt rows nothing reads | about 3% of prefill, bit-exact | next |

Head-to-head on the M1 Pro, 2026-12-03 (`~/FileIDDev/briefs/i4/TENSORFOLD.md`). Indicative only: load 15-142, medians of 7, prefill/decode tok/s.

| Side | Model | Prefill | Decode |
|---|---|---|---|
| TensorFold 1.3.8 (Metal) | Qwen3.5-2B MLX 4-bit | 588 | 44.7 |
| MLX | same files | 866 | 99.1 |
| llama.cpp b12774 Metal | Qwen3.5-2B Q4_K_M | 1,066 | 74.4 |
| llama.cpp b12774 Metal | Qwen3-VL-2B Q4_K_M | 1,114 | 88.1 |
| llama.cpp b12774 CPU, 4 threads | Qwen3-VL-2B Q4_K_M | 42 | 12.7 |
| fileid-llm CPU, 4 threads | Qwen3-VL-2B Q4_K_M | 57 | 4.3 (spread 1.7-17.2) |

What the table shows:
- On an M1, TensorFold runs at about 0.5-0.7x of MLX and llama.cpp Metal; its speed claims rest on M5 tensor units.
- It reads no GGUF and runs no Qwen3-VL, and its vision path needs M5, so there is no same-model image comparison.
- On the Mac, the bar to beat is MLX and llama.cpp Metal, which only a Metal backend (item 8) can reach.
- The CPU rows overlap under this load and must be re-run quiet: `bash ~/FileIDDev/scratch/tensorfold/bench.sh`.

Gate for `own-llm` on by default (`~/FileIDDev/briefs/runtimes/LLM-SCOPE.md`), per in-scope model:
- greedy agreement with llama.cpp b12774 on the 10 test images;
- speed at or above llama.cpp CPU, and Vulkan on the RTX 2060, at load under 6;
- conformance with no llama-server on disk.

Agreement and indicative speed come from lane `llm7-agree`. The head-to-head with TensorFold on the M1 Pro comes from lane `tensorfold-bench`.

## Owner-only checks

- Timing on the RTX 2060 (Vulkan) against llama.cpp's Vulkan build.
- Windows runtime of the `Windows.Data.Pdf` page renderer (hosted Windows CI runs its tests).
- No PDF text fallback on Windows for files `fileid-pdf` declines (over 64 MiB, encrypted, unmapped fonts). Extending `fileid-pdf` closes this gap.
