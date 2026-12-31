# FileID — Windows platform

## Current Windows dev machine (2026-10-05)

- Windows 11 Pro, build 26300; AMD Ryzen 9 9900X (12 cores / 24 logical processors); 64 GiB RAM.
- GPUs: NVIDIA GeForce RTX 5080 (driver 617.14, compute capability 12.0) and AMD Radeon(TM) Graphics.
- No FileID CUDA/cuDNN execution-provider files were found in the checked local runtime directories. GPU detection alone is not CUDA-path verification; do not accept NVIDIA/cuDNN terms or download vendor runtimes on the owner's behalf.
- Treat the RTX 2060 throughput notes and the `G:\TrueNAS` corpus path below as historical until re-measured or confirmed on this machine. Record current driver/provider, corpus path, and benchmark result when running `build/iterate.ps1`.

Windows 10/11 (x64 + ARM64 / Snapdragon WoA) build of FileID. macOS is the 1:1 feature and visual target, not a claim that every new feature is already mirrored.

## Portable feature status (2026-10-10)

The local reviewed parity slice adds reachable WinUI Search & Moments, chapter corrections/Undo, catalog-index jobs, File Tools and evidence Chat. Shared Rust supports keyword/semantic/hybrid and seed similarity through persisted verified-model HNSW graphs; confirmed People/event/time chat retrieval uses stored evidence, not portable model generation. Tools Undo is enabled after integrated no-clobber/restart ownership and cross-device recovery fixtures. Unsupported conversions remain explicit; timeline/speech/chapter generation, portable loaded-model chat, isolated cancellable video/conversion workers and complete resource accounting are unfinished.

Parent solution build, 502 app tests, 49 IPC tests, format verification, strict engine Clippy/fmt/tests and disposable portable probes pass. Native WinUI interaction, Store startup, models/GPU, ARM64 and representative-library performance remain separate gates. Use `python shared/scripts/check_portable_parity.py --engine <built-engine>` only for temporary synthetic fixtures; see `shared/docs/NEXT_VERSION.md`.

Covers `platforms/windows/`. For the macOS reference see `platforms/apple/CLAUDE.md`; for cross-platform contracts + principles see the root `CLAUDE.md` and `shared/`.

## Stack

- **Engine** — Rust (`fileid-engine`), single release `.exe` (LTO). Newline-delimited JSON over stdio; owns the SQLite WAL DB, scan pipeline, and ML inference (fileid-nn on every platform; llama.cpp for the VLMs).
- **App** — WinUI 3 (Windows App SDK 1.6+, .NET 10, C# 14/XAML), unpackaged desktop. Self-contained `dotnet publish` — users don't install .NET.
- **Distribution** — WiX v4 → `FileID-x64.msi` / `FileID-arm64.msi`, wrapped in a Burn bundle (`FileIDSetup.exe`); Authenticode-signed. The reserved Store product uses the separate x64 MSIX path in `build/publish-store.ps1`; see `shared/docs/WINDOWS_STORE.md` for identity and release gates.

## Layout

```
platforms/windows/
├── FileID.sln
├── src/
│   ├── FileID.App/        # WinUI 3 desktop app (C# + XAML)
│   ├── FileID.Theme/      # GlassCard, LavaLamp, Sankey, motion primitives
│   ├── FileID.IpcSchema/  # C# DTOs mirroring shared/ipc-schema/ipc.schema.json
│   ├── FileID.Sqlite/     # the app's SQLite binding; builds e_sqlite3.dll from the engine's vendored amalgamation
│   └── engine/            # Rust crate
│       └── src/
│           ├── main.rs        # stdio loop + parent-PID watchdog + WAL checkpoint
│           ├── ipc/           # IpcCommand / IpcEvent + newline-JSON sink
│           ├── db/            # fileid-sqlite (bundled SQLite + FTS5); append-only migrations shared by every platform
│           ├── pipeline/      # discovery, tagging, dbwriter, face/identity clustering,
│           │                  #   deep_analyze, restructure (+ restructure_semantic = butler)
│           ├── models/        # inference seam (fileid-nn), RAM++, CLIP ViT-B/32 + text, YuNet + SFace, llama.cpp
│           └── shell/         # IFileOperation, Windows.Media.Ocr, IThumbnailProvider, …
├── installer/    # WiX v4 MSI + Burn bundle
├── build/        # build-all.ps1, publish-bundle.ps1, iterate.ps1 (+ scan_assertions.py)
└── Tests/        # xUnit: FileID.App.Tests, FileID.IpcSchema.Tests, FileID.Sqlite.Tests
```

## Build

```powershell
# Dev build + run (from repo root). Use Windows PowerShell 5.1 or pwsh 7.
.\platforms\windows\build\build-all.ps1                 # incremental engine + app
.\platforms\windows\build\build-all.ps1 -Clean -Run      # clean rebuild then launch
.\platforms\windows\build\build-all.ps1 -WipeDbOnly      # fresh scan, keep models
.\platforms\windows\build\publish-bundle.ps1 -SkipSign   # release MSIs + FileIDSetup.exe
```

Windows builds use the default features: every ONNX model runs on fileid-nn (CPU), the same as macOS and Linux; no ONNX Runtime, DirectML or pdfium DLL ships; the packaging scripts and the MSI refuse `pdfium.dll`.

The `ml` feature (on by default) is the engine process: the command handlers, the IPC server, the scan session, the catalog index, the fileid-nn model wrappers (`bge_text`, `clip_text`, `mobileclip`, `ram_plus`, `face_mesh`, `sface`, `yunet`) and the tagging pipeline. `FileIDEngine` requires it. The CLI, the TUI and the GTK app depend on the library with `default-features = false`, so they link the database, IPC types, paths, shell adapters, model registry and downloader but not fileid-nn. Code a front-end calls must not live in an `ml` module: image decoding and EXIF are in `pipeline/decode.rs`, the scan result types in `pipeline/tagged.rs`, library-root bookkeeping in `scan_roots.rs`, model weight paths in `models/weights.rs`.

Self-verify headlessly (this is the dev-env loop): from `src/engine`, `cargo clippy --all-targets -- -D warnings` + `cargo test`; for the app, `dotnet build` / `dotnet test` / `dotnet format --verify-no-changes` on `FileID.sln`. Current dev hardware: AMD Ryzen 9 9900X (12 cores / 24 threads), 64 GB RAM, GeForce RTX 5080 (16 GB VRAM, driver 617.14), Windows 11 Pro build 26300. The former `G:\TrueNAS` corpus is not mounted; pass an available representative copy explicitly with `build\iterate.ps1 -Corpus <path>`. Earlier RTX 2060 / DirectML results are historical, not a baseline for this machine; the engine has no CUDA or DirectML path now.

## Current status

Engine and app cover all six tabs. The existing commercial-clean model stack was previously verified on RTX 2060; current RTX 5080 validation and optional Qwen3-VL inference remain open without installed weights:
- **Tagging:** RAM++ (Swin-L @384, 4585-tag ONNX) primary, per-class thresholds + generic-tag suppress-list; CLIP zero-shot scene tags are the fallback.
- **Search:** CLIP ViT-B/32 (512-d image + text).
- **Faces:** YuNet detect + SFace embed (128-d) + 5-point alignment; density clustering.
- **Deep Analyze (opt-in):** llama.cpp VLMs — Qwen2.5-VL 7B (unchanged default) / Gemma 3 / Mistral-Small-3.2, plus optional pinned official Qwen3-VL 4B and 8B GGUF + mmproj bundles (Apache-2.0). Select and install them on the Deep Analyze tab; they are not auto-recommended.
- Inference is fileid-nn CPU on every platform; there is no execution-provider picker. Windows.Media.Ocr; Windows.Data.Pdf (Deep Analyze page images; `fileid-pdf` reads PDF text); Media Foundation. Parent-PID watchdog; WAL checkpoint; local-only logs (`fileid-log`).

In progress / not done: butler restructure P2–P4 (VLM group naming, confidence tiers, Sankey upgrade — see `shared/docs/RESTRUCTURE.md`); Authenticode EV signing; per-vendor (AMD/Intel/Snapdragon NPU) on-hardware verification.

## Conventions — Rust engine

- **Edition 2024, MSRV 1.100** (toolchain pinned in `rust-toolchain.toml`, both Windows targets).
- **No new dependencies without asking.** Locked set in `Cargo.toml`; new crates need a `DECISIONS.md` justification.
- **No telemetry.** `engine/src/downloader.rs` permits only user-triggered Hugging Face model downloads. The Vulkan llama.cpp runtime for the description model ships in every x64 and ARM64 package (Store, MSI, setup bundle; the ARM64 one is the upstream win-vulkan-arm64 archive pinned in fetch-store-runtimes.ps1); FileID does not fetch vendor runtime archives. The engine's own models run on fileid-nn (CPU); there is no ONNX Runtime or DirectML path.
- **Path redaction.** `redact_path_for_log(path)` before any `fileid_log` event that includes a user path.
- **Default to no comments** — only a non-obvious *why* (workaround, invariant, perf pitfall).
- **Sync mirrors for cancellation.** Hot loops check `AtomicBool::load(Relaxed)` instead of `await`-ing the coordinator (no per-file actor hop).
- **Single-writer DB.** The engine owns the only writer connection; reads fan out via fresh read-only connections.
- **Migrations are append-only**. The shared engine tracks schema versions in the legacy `grdb_migrations` table name (GRDB itself is not a dependency); this keeps older catalogs readable. Never edit a committed migration; add `vN+1`.

## Conventions — WinUI 3 app

- **Locked NuGet set** in `Directory.Packages.props`: Windows App SDK and Windows SDK BuildTools ship (Win2D left on 2026-12-10, and the WebView2 DLLs Windows App SDK brings in are kept out of every package); xUnit, the test SDK and WiX are build/test only. New packages need a `DECISIONS.md` justification. SQLite is not a package: `src/FileID.Sqlite/FileID.Sqlite.Native.targets` compiles `e_sqlite3.dll` with MSVC (x64 and ARM64) from `shared/crates/fileid-sqlite/sqlite3` with that crate's `build.rs` flags, so building the app needs the Visual Studio C++ tools for the target architecture, as the engine does.
- **Native desktop app.** MSI/dev builds are unpackaged. Store builds wrap the same WinUI app and engine in MSIX using `store/AppxManifest.xml` and `FileIDStoreBuild=true`; Store framework dependencies replace the unpackaged bootstrapper. Self-contained .NET publish.
- **Forced dark mode** (`RequestedTheme = Dark` + `DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)`). **Mica window backdrop** (`MicaController`, falling back to `DesktopAcrylicController` when Mica is unsupported); GlassCard surfaces render a XAML `AcrylicBrush` in their template — real DWM materials, not a fake.
- **Springs via `SpringScalarNaturalMotionAnimation`** — map SwiftUI `.spring(response:dampingFraction:)` 1:1 (`Period = response`, `DampingRatio = dampingFraction`).
- **Custom rendering**: LavaLampBackground via `Microsoft.UI.Composition`, the Restructure Sankey via pure-XAML `Path`/Bézier geometry, IridescentBorder via Composition gradient-stroked shapes whose stops follow a sweep; pause when occluded. **No third-party UI libraries** beyond Windows App SDK.
- **Every `EngineClient.PropertyChanged` handler is wrapped in `DebugLog.SafeRun`** and logs an `[ENGINE-SUB:ClassName] {PropertyName}` line after its filter. The handler nominally runs on the UI thread (because `Apply()` is dispatched there), but treat that as untrusted: post XAML writes through `DispatcherQueue.TryEnqueue` and never construct `DispatcherObject`-derived types (BitmapImage, SolidColorBrush, …) on a thread you didn't capture. A naked handler that touches a DispatcherObject is a native fast-fail in waiting (V15.2 ThumbnailService, V15.2.1 ModelSlot, V15.4 SidebarQueueList — three bugs of the same shape). The SafeRun wrap + `[APPLY:N] enter/exit` tracing in `EngineClient.Apply` are the diagnostic pair that surfaces the next variant — **do not strip them**.
- **Cache UI-thread-affined resources at ctor time**, not per event (`SidebarPipelineProgress` once allocated four `SolidColorBrush` per `LastProgress` at 10 Hz — cache in fields instead).
- **Never imperatively mutate a XAML parent's `Children` mid-event-burst.** Own a stable container created once and mutate only its `Children`; rebuilding a sibling per event races the layout pass and fast-fails the renderer (V15.4 `SidebarQueueList`).

## Working principles

- `cargo check`/`build` passing is not proof of correctness — self-verify with clippy + tests headlessly, then confirm the runtime/GPU path on real Windows hardware (and ARM64 hardware for arm64).
- Land on a branch, then merge to `main` and confirm both GitHub workflows are green.
- Keep `STATE.md` (newest on top) + `NEXT.md` current; append non-obvious calls to `DECISIONS.md`.
- The Windows app is a port, not a reinterpretation — preserve LavaLampBackground, the gold `#FFCC00` palette, and the springs-everywhere motion.
