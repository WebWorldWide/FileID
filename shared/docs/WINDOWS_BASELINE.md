# FileID Windows desktop baseline and port scope

## Baseline on 31 December 2026

The clean worktree started at `095129ca13d02a10f1c17d184081d6abbabcfe4c`. The older Windows hardware branch was already an ancestor. The unmerged Windows and GTK binding replacements and the held generation-runtime switch need their own evidence before adoption.

Windows 11 Pro build 26300, Ryzen 9 9900X, 64 GB installed, RTX 5080 16 GB, NVIDIA 621.47. Rust MSVC x64 with repository channel 1.100 (Cargo 1.100.1), .NET SDK 10.0.405 and Python 3.14. Catalog migrations end at v42. The catalog snapshot test matched the checkout.

| Check | Result |
| --- | --- |
| `python -B design-preview/production/test_track.py` | 4 passed |
| `platforms/windows/build/build-all.ps1 -RunTests` | Clean debug solution, zero warnings or errors. Engine 2,254 passed, 31 ignored including fixture and optional runtime cases. IPC 71 passed. |
| `dotnet format FileID.sln --verify-no-changes --no-restore` | Passed |
| SQLite and WinUI tests | 34 and 1,115 passed respectively. Use the x64 win-x64 RID and the runtime asset staging in windows-app.yml before VSTest. Plain VSTest lacked CoreUtilities. This machine needs `dotnet msbuild` for SDK 10. |
| CLI and TUI | `cargo test --locked` in each directory. CLI 89 passed, TUI 131 passed and one ignored. |
| Stripped x64 release outputs | Engine 19,713,536 bytes, CLI 6,293,504 bytes, TUI 5,244,928 bytes. Use `cargo build --locked --release` with shared/scripts/remap-paths.ps1 and an explicit x86_64-pc-windows-msvc target for the engine. |

The Windows release engine scanned one read-only camera folder into a disposable catalog on a separate volume. The catalog accounted for 1,642 entries with 815 catalogued and 827 hidden. The model-free scan took 5.75 seconds. The engine shut down cleanly, SQLite quick_check returned ok and the before/after relative paths, sizes, file IDs and last-write times matched. This was a metadata comparison. The run did not measure tagging throughput or prove byte identity.

## Native scope

The owner's request covers implementation and local testing. Distribution and signing remain separate. The WinUI starting point was captured on screen at 1469 × 923 in a disposable first-run profile. Welcome offered three model downloads and Later. After Later, the custom title bar showed location, search, activity, Chat and Settings. The 232-unit sidebar grouped Browse, Analyze and Act above the scan card. The empty Library described face grouping as automatic. Neither the header nor the welcome sheet showed the striped app mark. Preserve the native window controls, drag regions, prompts, keyboard bindings and scan state through the port.

| Facelift destination | Existing V3 route and required change |
| --- | --- |
| Library and preview | Keep the library grid, location switcher, filters, focus and search scope. User media stays unmodified. |
| Favorites | New scoped view over persistent catalog identity. Add a migration after v42 and versioned IPC before exposing this route. Cover rescan, rename, rollback, conflict, duplicate copies and undo. |
| People, Search & Moments | Preserve private opt-in, corrections, playback, chapters and offline states. |
| Scan, Analyze, Deep Analyze | Keep live scanning and tagging concurrent. Show opt-in descriptions via the existing Describe Files route. Preserve cancellation and resume. |
| Chat and Best Takes | Keep linked evidence, scoped answers, media-specific comparisons, multiple picks and reversible decisions. |
| Duplicates, Organize Folders, File Tools | Retain previews, destination checks, collision handling and explicit confirmation. Test destructive flows only on disposable copies. |
| Settings | Keep model eligibility, license consent and offline controls. Put the single backdrop's Full, Calm and Off controls here. |

Follow [the native contract](DESIGN_V3_PORT.md) for existing behavior and [the design language](DESIGN_LANGUAGE.md) for visual changes. Use WinUI, SwiftUI and GTK native controls. Keep task labels visible, provide accessible names and focus, and respect high contrast, reduced motion and 200% text. Keep the preview's review controls, sample images and demo data out of packages. No changes to originals, automatic model downloads or face enrollment are implied by a scan.

The Windows x64 baseline does not certify macOS, Linux, ARM64, mixed-DPI behavior, accessibility, installed-package behavior, signing, sustained load or model quality. These need separate evidence.


## Local x64 verification after implementation

The x64 unpackaged build runs with its bundled Vulkan runtime. A separate unsigned Store upload passed MakeAppx, the package verifier and the binary privacy check. FileID application DLLs now use mapped checkout paths in release builds. The package carries neither PDBs nor test media. Both directory and package privacy scans checked 274 binaries. The Windows App Runtime emitted an informational TraceLogging provider note. This is a static check, separate from a monitored offline run.

| Check | Observed result |
| --- | --- |
| Rust MSVC x64 | 2,260 passed, 31 ignored. Strict Clippy passed with all targets and warnings as errors. The repository disables Rust formatting in its rustfmt configuration. |
| Windows desktop | 1,117 WinUI tests passed, including icon frame parity and model availability. The IPC and SQLite suites passed 71 and 34 tests respectively. The solution passed dotnet format verification. |
| Contracts | Eight IPC generator tests, six tracker tests and six dependency inventory tests passed. Generated Rust DTOs and C# and Swift mirror fields matched the schema. The runtime egress source check passed. |
| Release conformance | 100 passed, zero failures, five known Windows Recycle Bin exclusions, 60 skipped. The scratch GGUF case ran Qwen3-VL 2B Q8 and stored a nonempty description. Set FILEID_CONFORMANCE_GGUF to a parent containing the catalog ID directory with its model and projector, then run shared/scripts/conformance.py against the release engine. |
| Local media | The repeated model-free scan took 5.97 seconds with the same 815 catalogued files and 827 hidden. File metadata matched again. Two separate repository images showed thumbnails and tags in the native library using installed models. |
| Model IPC | Cancelled a Qwen3-VL 4B benchmark on its first progress event. A new request returned 13 progress events and completed with the correct ID, using bundled runtime discovery. |
| Appearance | All 17 PNG frames in the 16–256 px ICO match the corresponding unplated Store tiles. The executable and title bar show the striped icon. Eleven SVG marks, two font families and their OFL notices are in the package. |
| Package | Unsigned FileID 0.1.2.0 x64 MSIX SHA-256 `a97d53f175b1bb669a4cc371fd8994557743443ac3b895d9cf1266990a3488e4`. The engine and ICO in the archive match the local deployment byte for byte. |

For the full local measurements see the [Model lab](../../design-preview/production.html#models). The synthetic vision benchmark observed 6.8 generated tokens per second on Qwen3-VL 4B before correcting the adapter selection and 191.3 afterward. A repeat through native IPC measured 194.7. These readings are individual runs. Mistral Small 24B completed at 3.8 tokens per second. Granite Vision 3.3 completed after the context change but scored zero on both probes and valid JSON. Treat results as a compatibility screen. Check accuracy and structured output before selecting a model.

The local package is unsigned. Keep installation, upgrades, ARM64 generation, interactive accessibility, one-hour sustained load, macOS, Linux and final release review open in the [production dashboard](../../design-preview/production.html).

## Portable Windows evaluation

The [offline build](WINDOWS_OFFLINE.md) includes the in-process engine, app-local runtimes and 11 pinned model files totalling 4,999,585,742 bytes. The local unsigned ZIP built with the VP8 correction at `0c597539f` is 5,123,965,760 bytes. Its SHA-256 is `ecce38d924e32907ca0a0314853f8324a20bc464bf78f18c6f7e7896ac5cd640`. All 536 entries passed ZIP verification. The archive and weights are local evaluation artifacts.

On this Windows host the staged app ran with a fresh catalog, without model or runtime overrides and without a bundled llama.cpp server. Two fixture images produced ten tags and two CLIP embeddings. SQLite quick_check passed. Model sizes and timestamps stayed unchanged. The packaged engine then wrote a nonempty Qwen3-VL 4B description to that catalog. The proxy pointed to an unused local port. A packet capture and clean disconnected Windows machine test remain open.

The updated Windows engine suite with `own-llm` passed 2,261 library tests with 30 ignored. Strict all-target Clippy passed. WinUI passed 1,118 tests. Three offline model staging tests passed. The static privacy check passed on 274 binaries. See the [runtime measurements](OWNED-STACK.md) for cold and warm performance.

## WSL verification

On Ubuntu 24.04.5 x86_64 under WSL 2, the `59f89e04d` snapshot produced stripped GTK, engine, CLI and TUI release binaries. Path-remapped builds passed the strict binary privacy check, including the copies staged on the secondary volume. All four components passed strict Clippy. The later engine changes through `51264adb0` also passed strict Clippy with and without `own-llm`.

| Check | Result |
| --- | --- |
| Shared engine | 2,297 library tests passed, 28 ignored. Release conformance passed 105, failed zero and skipped 60, including optional model and Mac-hosted cases. |
| GTK | 365 tests passed, 17 ignored. A separate Xvfb run passed 11 display tests. |
| CLI and TUI | 91 and 131 tests passed respectively. One TUI test was ignored. |
| In-process inference | The release CPU example identified a red circle with Qwen3-VL 2B Q4. The library's debug and release test suites passed. |
| Packaging | Flatpak source inventory and two generator tests passed. Shell syntax checks passed. Flatpak, AppImage, Nix and AUR package builds still need their toolchains. |

WSL and Xvfb do not cover native Wayland portals, aarch64, GPU driver behavior or installation on a clean desktop. The GTK application requires host libraries. Its Deep Analyze view displays saved descriptions.

The separate `6f406545a` Linux build with `FILEID_LINUX_OWN_LLM=1` passed the strict release privacy checks and launched both GTK and FileIDEngine under Xvfb. Running conformance from the staged copy with the Qwen3-VL 2B Q8 pair produced 106 passes, zero failures and 59 skips. The engine generated and stored a photo description without a bundled llama.cpp runtime.

### Shared media tests

WSL exercise of the standalone video crate exposed differences in FFprobe 6.1 packet reporting and the Opus test encoder. The MP4, HEVC transport stream and Opus cases passed using Windows FFmpeg/FFprobe 9.0.2 reference tools with the Rust tests running in WSL. Use release mode for the decoder deadline checks and separate fixture directories for concurrent runs. VP9 passed both pixel tests and all three mutation tests.

The VP8 inter-frame test reproduced a transform width mismatch with both reference versions. Restoring signed 16-bit intermediate lanes fixed the 60 generated inter streams. The corrected video crate passed 103 library tests on both hosts, six VP8 integration tests on WSL and four on Windows. WSL strict all-target Clippy passed. The previously staged Linux binaries predate this correction.

## Expanded Windows compatibility build on 31 December 2026

The unsigned x64 compatibility ZIP from engine revision `856012324` is 5,171,717,946 bytes. Its SHA-256 is `488986f79f4895a89b35c887431e1fe9da47cc72c4cd49e61ffc1a44c0f7b1ba`. It includes the app-local Windows dependencies, the optional llama.cpp runtime and 11 verified starter files. The earlier in-process edition remains separate. The privacy check passed on 325 staged binaries. All 17 32-bit icon frames from 16 through 256 pixels were present in FileID.exe.

With model and executable overrides cleared, the staged engine scanned two fixture images, wrote 12 tags and two CLIP embeddings and stored one requested Qwen3-VL description. SQLite quick_check passed and fixture names, sizes, file IDs and timestamps remained unchanged. This was a local profile with external HTTP proxies directed to an unused loopback port. A disconnected clean-machine test is still open.

The rebuilt engine passed 100 conformance cases on Windows with five known Recycle Bin exclusions and 60 skips. The Ubuntu 24.04 WSL in-process build passed 106 with 59 skips. Both runs included a real GGUF description. Rust IPC generation and C# and Swift field checks matched the schema. The Windows network policy gate passed. Of 30 policy test cases, 29 ran successfully on Windows and the symlink case passed under WSL because this Windows session lacks symlink creation privileges.

Windows detected no dedicated NPU on this host. The DXCore unit test covers attribute selection. Actual NPU inference still needs a compatible device, backend and execution traces.
