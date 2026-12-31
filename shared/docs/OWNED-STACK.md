# Owned stack: dependency plan and speed plan

Living plan for the owner's two standing asks:
1. Replace third-party code with FileID's own wherever ours is measured faster and smaller.
2. Make the in-house runtimes faster than the best outside ones. vLLM and TensorFold are the named bars, taken as inspiration, not as code.

Rationale lives in `DECISIONS.md` (2026-12-01, 2026-12-02 and 2026-12-03 entries). History lives in `STATE.md`. This file is the plan.

## Rules

- **What stays third party:**
  - OS frameworks and their bindings: Apple frameworks, the `windows` crate, `libc`, GTK4/libadwaita;
  - model runtimes, until ours beat them: llama.cpp and MLX (tract left on 2026-12-08 for `fileid-nn`);
  - vetted crypto and TLS: `ring` and `rustls`. The OS trust-store loader (`rustls-native-certs`) is no longer kept: model downloads trust only the pinned roots, so nothing reads the OS store;
  - SQLite itself: the vendored amalgamation behind `fileid-sqlite`;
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
| `tracing`, `tracing-core`, subscriber crates | `fileid-log` + `logging::Logger` | golden byte-for-byte; 8-thread burst 2.66x producer / 14x end-to-end | engine, CLI, TUI, GTK |
| `image` | `fileid-image` | differential + fuzz + paired bench (JPEG 1.27x, TIFF triangle 2.17x, stripped 587K vs 1.5M) | engine |
| `chrono`, `parking_lot`, `rayon` (parallel) | `util::civil_time`, `std::sync` / `util::work_queue` | golden tests + full engine suite | engine |
| `clap` | `args.rs` | 55 unit + 24 smoke tests; `fileid` stripped 6.44 MB (-19.2% w/ fat LTO) | CLI |
| `GRDB.swift` | `SQLiteReadDB` (`import SQLite3`) | 455 AppTests + release + App Store build | Mac app |
| pdfium-render + `pdfium.dll` (~15 MB per Windows arch) | `fileid-pdf` text; OS page rendering (PDFKit, `Windows.Data.Pdf`) | Windows render tests run only on Windows CI | engine, packaging |
| FFmpeg codecs for MP3, Opus, Vorbis, VP8, VP9 key frames, MJPEG | `fileid-video` | differential tests against ffmpeg | engine |
| anyhow | `util::error` | golden output byte for byte; stripped engine 49,568 B smaller; context `{:#}` 233 vs 243 ns | engine, CLI, TUI, GTK |
| swift-transformers (+ 7 transitive pins) | `FileIDTokenizer` | goldens over 26 tokenizer.json and 41 chat templates byte for byte | Mac app |
| tokio, tokio-rustls, mio, socket2 | `fileid-rt`; `fileid-http` on std sockets + `rustls::StreamOwned` | identical behaviour (conformance 127/127, 162/162); engine stripped 38.37 → 37.33 MB; speed medians pending | engine, CLI, TUI, GTK |
| tract, ndarray, log | `fileid-nn` | faster on every model (e.g. RAM++ 698 → 361 ms, face mesh 12.3 → 2.49 ms), lower RSS (RAM++ 4.2 → 2.2 GB), engine stripped 38.4 → 17.35 MB, build 608 → 324 s; face mesh bit-exact with ORT 1.22 | engine |
| ratatui, crossterm | `platforms/tui/src/term` | 34 screens x 6 sizes golden; frame 699 → 358 µs; −182 KB stripped; build −21% | TUI |
| serde, serde_derive, serde_json (+ ryu, itoa) | `fileid-json` (macro_rules, no proc macros; Żmij float port) | byte-identical wire goldens (224 commands, 212 events, 655 malformed, 199 stored files); f32 all 2^32 + 243M f64/f32 patterns identical; events encode 1.83x, decode 1.18x; engine stripped 16.31 → 15.96 MB | engine, CLI, TUI, GTK |
| rusqlite, libsqlite3-sys (+ hashlink, fallible-iterator, pkg-config, vcpkg, …) | `fileid-sqlite` over vendored SQLite 3.54.1 (same amalgamation and flags) | parity battery byte-identical; Adlon scan DB identical (70,434 rows); execute 2.14x, point read 1.91x; engine −33 KB; resolved crates engine 85 → 71 | engine, CLI, TUI, GTK |
| Microsoft.Data.Sqlite + 3 SQLitePCLRaw managed DLLs | `FileID.Sqlite` (LibraryImport over the same e_sqlite3) | x64 R2R 663,552 → 86,016 B; point lookup 4.1 → 1.9 µs; 63.8 → 1.9 MB allocated per semantic search | Windows app |
| SQLitePCLRaw.lib.e_sqlite3 (prebuilt SQLite 3.53.3 DLL) | `e_sqlite3.dll` built by `FileID.Sqlite.Native.targets` from the vendored SQLite 3.54.1 with the engine's flags | x64 1,978,880 → 1,821,184 B, arm64 1,814,528 → 1,656,320 B; app x64 and arm64, Store MSIX CI green; version and flags test | Windows app |
| blake3 (+ arrayvec, constant_time_eq, cpufeatures, rustversion) | `util::blake3` (NEON 4- and 8-way, SSE4.1, AVX2) | official vectors + SIMD-vs-portable property; 1.02x to 1.92x faster, 4 KiB even (1.00x); bulk 1.50x; engine stripped −128 B; x86 kernels compiled only, run first in CI | engine, CLI, TUI, GTK |
| webpki-roots (120 bundled Mozilla roots, CDLA-Permissive-2.0) | nothing: `TrustRoots::system()` is the OS store alone; the llama-server loopback client trusts no roots | engine stripped −50,016 B; unknown-issuer verify 1.66x, store build 1.01x to 1.05x; loopback client 133 ms → 0.4 µs; 16 KB vs 118 KB heap | engine, CLI, TUI, GTK |
| rustls-native-certs (+ schannel, windows-sys 0.61 / openssl-probe / security-framework, core-foundation, bitflags and their -sys crates) | nothing: the `FILEID_DISABLE_TLS_PINNING` hatch and `TrustRoots::system()` are gone; downloads trust only the pinned roots, a client given no roots trusts none | linked third-party crates 22 → 19 Windows, 13 → 11 Linux, 17 → 11 macOS, GTK 47 → 45; notices 119 → 109 | engine, CLI, TUI, GTK |
| Microsoft.Graphics.Win2D (`Microsoft.Graphics.Canvas.dll` + `.Interop.dll`) | `IridescentBorder` on `Microsoft.UI.Composition`: eight sprite shapes with expression-animated linear-gradient stops sampling the sweep | x64 publish −4,400,184 B, 2 DLLs; the per-frame UI-thread redraw is gone (frame cost not benchmarked); ring geometry unit-tested; before/after screenshots | Windows app |
| WebView2 DLLs (`Microsoft.Web.WebView2.Core.dll`, `.Core.Projection.dll`, `WebView2Loader.dll`), unused, shipped through WindowsAppSDK | nothing: `FileID.App.csproj` leaves them out of build and publish output; bundle, Store and MSI packaging refuse them | x64 publish −2,340,512 B, 3 DLLs (publish folder 236 → 231 files, 175,780,811 → 169,034,282 B with Win2D); Debug and published app start and open every page | Windows app |

| `fileid-http` (GTK binary only) | gated behind `http` feature; GTK calls `util::model_memory::required_install_free_bytes` | linked third-party crates 45 → 39 (`rustls`, `rustls-webpki`, `rustls-pki-types`, `once_cell`, `subtle`, `zeroize` dropped from `fileid-linux`); engine lockfile deduplicated against CLI/TUI/GTK (`109 → 101` notices) | GTK |

Unique normal-closure crates (`cargo tree -e normal --prefix none | awk '{print $1}' | sort -u | wc -l`):

| | engine | CLI | TUI | GTK |
|---|---|---|---|---|
| `agent/modernize` | 387 | 396 | 434 | 442 |
| `agent/integrate` (PR #388) | 235 | 236 | 279 | 293 |
| `agent/integrate-3` | 133 | 60 | 106 | 101 |
| `agent/integrate-5` (PR #394) | 54 | 52 | 52 | 94 |
| `agent/integrate-6` | 44 | 42 | 42 | 89 |
| `agent/integrate-7`, current (resolved crates, `cargo tree`) | 71 resolved | 69 resolved | 69 resolved | 126 resolved |

Third-party crates linked into the binary (`cargo tree -e normal,no-proc-macro --target <triple>`, local `fileid-*` crates left out): engine, CLI and TUI 11 on macOS, 11 on Linux, 19 on Windows; GTK app 39 on Linux (after `agent/drop-tls-hatch`: 17→11 macOS, 13→11 Linux, 22→19 Windows, GTK 47→45).

The Mac app dropped `GRDB.swift` and then swift-transformers, leaving 4 Swift packages in `platforms/apple/Package.resolved` (mlx-swift, mlx-swift-lm, and swift-numerics and swift-syntax through them). `THIRD_PARTY_NOTICES.txt` lists 101 Rust crates (109 after `agent/drop-tls-hatch`, 119 after `agent/deps-next`, 211 after `agent/integrate-5`, 363 before it).

## Completed & Remaining

- Completed in `agent/integrate-3`: `owned-chrono`, `owned-sync`, `fileid-image`, `fileid-log`, `clap` removal + fat LTO in CLI/TUI, and `GRDB.swift` -> native `SQLite3` (`SQLiteReadDB`).
- Completed in `agent/integrate-4`: `fileid-zip::inflate` fast-literal/table optimization (`+8.2%` text, `+4.1%` whole inflate), SWAR `add4`/`avg4` in `fileid-image::png::unfilter` (`-4.2%` PNG decode), `fileid-ann` `Scratch::found` and build vector reuse (`-7%` to `-19%` on 10kx512 queries), and GTK `ReadOnlyGate`.
- Completed in `agent/integrate-5`: anyhow, swift-transformers, tokio, tract/ndarray/log, ratatui/crossterm and Microsoft.Data.Sqlite replaced; fileid-nn parity pass; fused RAM++ Metal kernels (+14.5%, bit-identical); pooled BGE sessions in the Mac scan; a race in `util::parallel` fixed.
- Completed in `agent/integrate-6`: serde, serde_derive and serde_json replaced by `fileid-json`; no shipped binary compiles serde (it stays in the Linux lockfile as an unused optional dependency of `toml`; the engine lockfile has had none since `agent/proptest`).
- Completed in `agent/criterion`: the `criterion` bench dev-dependency replaced by `benches/harness` (engine lockfile 147 → 117 crates, bench binaries 5.6x smaller, same timings).
- Completed in `agent/own-e-sqlite3`: the Windows app's prebuilt `SQLitePCLRaw.lib.e_sqlite3` replaced by an `e_sqlite3.dll` compiled from the same vendored SQLite as the engine; the app and engine now ship one SQLite version.
- Completed in `agent/proptest`: the `proptest` test dev-dependency replaced by the test-only `util::prop` (engine lockfile 117 → 72 crates; serde, rand, regex-syntax and the wasip2/wit-bindgen chain are gone; same case counts and test times). Failures are no longer shrunk.
- Completed in `agent/integrate-7`: rusqlite replaced by `fileid-sqlite`; SQLite 3.54.1 is vendored (public domain), so a SQLite upgrade means replacing `sqlite3.c`/`sqlite3.h` and re-running the parity battery.
- Completed in `agent/own-blake3`: the `blake3` crate replaced by `util::blake3` (byte-identical; arrayvec, constant_time_eq, cpufeatures and rustversion left every lockfile with it).
- Completed in `agent/deps-next`: `webpki-roots` removed. Every crate still linked into the engine, CLI and TUI is now kept by rule (rustls/ring closure, the OS trust-store loader, libc, windows-rs); inventory in `~/FileIDDev/briefs/i6/deps-inventory.md`.
- Completed in `agent/drop-tls-hatch`: the `FILEID_DISABLE_TLS_PINNING` escape hatch and `TrustRoots::system()` removed, and with them `rustls-native-certs` and the platform crates only it brought (6 on macOS, 2 on Linux, 3 on Windows).
- Completed in `agent/drop-linux-http`: `fileid-http` gated behind the `http` Cargo feature on `fileid-engine` (`default` and `ml` enable it; `cli` and `tui` opt in; `fileid-linux` drops `fileid-http`, `rustls`, `rustls-webpki`, `rustls-pki-types`, `once_cell`, `subtle`, and `zeroize`: linked third-party crates `45 → 39`), and 8 older duplicate crate versions in `engine/Cargo.lock` aligned to `cli`/`tui`/`linux` (`109 → 101` notices).
- Remaining: speed medians for fileid-rt against tokio; `mlx-swift-lm` (owner decision, weeks). Kept by rule: `ring`, `rustls`, OS bindings, MLX, llama.cpp.

## Speed plan for `fileid-llm` (vLLM / TensorFold inspiration)

### Windows x64 local comparison, 31 December 2026

[The standalone comparison](../scripts/compare_windows_vlm.py) runs the two release executables in alternating order on ten 224 × 224 synthetic shapes. It supplies identical RGB pixels as PPM and PNG, a single prompt, four CPU threads, a 16-token ceiling, greedy generation and the same Qwen3-VL 2B Q4_K_M GGUF and projector. The owned executable reported the RTX 5080 for both model stages. Both executables returned all ten correct answers, identical after removing output delimiters and trimming whitespace. Median launch-to-exit times were 2.643 seconds for FileID and 3.143 for llama.cpp. A fresh process still benefits from OS caching.

The engine benchmark exercises five questions, five full descriptions and two structured multi-image prompts. All four rows scored 5/5 questions and 2/2 valid structured responses. These were separate runs with background builds active. The two-word cold-start test measures a different workload from resident caption throughput.

| Runtime | Qwen3-VL Q4 | Seconds per image | Generated tokens/s |
| --- | --- | ---: | ---: |
| FileID in process | 2B | 1.17 | 114.7 |
| llama.cpp b12774 | 2B | 0.10 | 357.5 |
| FileID in process | 4B | 1.45 | 74.9 |
| llama.cpp b12774 | 4B | 0.17 | 191.3 |

The [offline Windows edition](WINDOWS_OFFLINE.md) can use the in-process engine without an external model runner. Qwen3-VL 2B Q8 also passed the single-photo conformance case with neither llama-server nor llama-mtmd-cli in the test deployment. The regular build keeps its existing default. Repeat with seven alternating low-load trials, real captions and memory sampling before making any speed or quality claim. Prioritize the prefill and image encoding paths, then test whether queuing independent images improves sustained throughput while preserving each single-image answer.

### Earlier planning and measurements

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
| 8 | Metal backend; the Mac keeps MLX until it beats MLX on this workload | `llm7-metal` merged behind `--features metal` | merged |
| 9 | Greedy-exact speculative decoding (prompt lookup) | kept only if 10% or more | optional in `llm7-throughput` |
| 10 | Vulkan: one command buffer per token, argmax on the GPU (no 600 KB logits readback per token) | 5-15% of decode (estimate) | next, after `llm7-vulkan-vision` |
| 11 | Skip the last layer's attention output and MLP for prompt rows nothing reads | skips last-layer Q/attn/wo/MLP on non-final prompt rows (or all rows without logits/traces), tested exact | done (`decoder.rs`) |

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
