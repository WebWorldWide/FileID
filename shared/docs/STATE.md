# FileID — State

## 2026-12-31 — Windows Chat and Best Takes

The [offline Windows preview](WINDOWS_OFFLINE.md) `c670b2124` puts suggested questions beside the Chat input and shows matching files under each answer. Best Takes shows up to 12 recent photos and videos in the selected library scope. Open Groups for automatic and saved comparisons. The editor accepts 2 to 100 shots. Photo cards open still images. Goal scoring requires videos.

The Windows suite passed 1,144 tests. At 200% display scaling, an isolated 30-photo catalog returned 30 Chat matches, preserved both selected shots when reopening a saved group and produced an Organize Folders preview on cold start. No moves were applied. The 590-file ZIP passed CRC verification. Its SHA-256 is `b2518b007747f321589186c5d20719669a810fb269753a36a7df64f2aea4325d`. This preview is unsigned. Mixed displays, additional scaling levels, high contrast and Narrator still need verification.

## 2026-12-31 — Windows library, file types and desktop checks

The Windows x64 [offline preview](WINDOWS_OFFLINE.md) `50ebc0011` puts the page title and search in the window bar. The navigation rail keeps its toggle in place. Settings is one continuous page with Ctrl+F filtering. Chat keeps the composer in view. Search & Moments and Best Takes share a recent-media picker. The [local dashboard](../../design-preview/production.html) shows estimated time remaining for visual analysis and the latest update for each active task.

The Windows library can filter 3D models and CAD, game files, archives and other catalog entries. Unknown and extensionless files retain the metadata and duplicate-hash fallback. Labels use the file extension. When no preview is available an icon shows the type. Only OBJ has built-in rendered-shape analysis. Existing scan exclusions still apply. An incremental scan updates older generic entries with the new model classifications.

The Windows suite passed 1,143 tests. Disposable catalogs covered 30 photos and 14 mixed assets. WinUI checks at 200% scaling included sidebar collapse and expansion, scrolling to the bottom of Settings, GPU filtering, image preview, a Best Takes draft and game and model filters. Packaging checks covered 325 binaries and 11 bundled model files. The 590-file offline ZIP passed CRC verification. Its SHA-256 is `567ac077fd960bffbabc14b55024c9a29abf796bfa4255269a0fe1ad1082f402`. This unsigned preview includes the compatibility runtime. Narrator, high contrast, mixed monitors and other device classes still need review.

Ubuntu 24.04 under WSL passed 2,305 engine tests with 29 ignored, 366 GTK tests and 17 isolated Xvfb checks. GTK build, formatting and Clippy checks passed. The [mixed asset scan](../scripts/test_asset_scan.py) verified duplicate hashes and incremental classification on Windows and Linux. GTK and SwiftUI gained model filtering and game labels. The Apple changes still need a macOS build and native verification.

A full visual pass now requires a nonblank caption when resuming. A short controlled test favored Inkling on one more item than Qwen, but a separate 36-file run produced 29 Inkling captions and 36 Qwen captions. Completion measures coverage. Content accuracy still needs independent labels. The Inkling retry recovered one more caption before the test stopped to avoid competing with active analysis.

## 2026-12-31 — Portable file and tag storage

The [new database](../crates/fileid-store/README.md) runs independently with zero external Rust packages. The CLI exports a checked projection from one read transaction and can search it offline. Windows and Ubuntu in WSL produced identical bytes from a frozen catalog. Tests covered stale updates, competing writers, corruption and exact tag results. The desktop catalog still uses SQLite.

## 2026-12-31 — Embedded model engine

The [offline build](WINDOWS_OFFLINE.md) now offers an explicit `embedded-llm-only` feature. It runs supported model families through FileID, including forced CPU sessions, and disallows external model executables. The package check rejects mixed runtime stages. Removing the compatibility bundle drops 54 files totaling 99,854,899 uncompressed bytes from the tested Windows x64 stage. A generated-image test with CPU mode forced saved a nonempty Qwen3-VL 4B description without a rename proposal on Windows and Ubuntu in WSL. The model-server suite passed 57 Windows and 59 Linux tests with six helper processes excluded on each platform. This checks basic inference and does not establish model quality, speed parity or full desktop acceptance.

An offline Cargo graph inspection of the embedded engine found 19 external normal dependencies on Windows x64 and 11 on Linux x64, excluding procedural macros. The counts cover the Rust dependency graph only. SQLite, OS facilities, desktop frameworks and weights have separate origins. The [standalone intent classifier](FILEID_MODEL.md) uses the standard library alone and scored 29/50 on both platforms. The trained adapter scored 41/50. Neither replaces the existing search path.

## 2026-12-31 — Local training pilot and drive protection

The [FileID text pilot](FILEID_MODEL.md) trains and replays a low-rank adapter using generated questions. The larger experiment scored 123/192 on held-out names but only 31/96 on unrelated templates, behind the unmodified model at 33/96. An independent search intent pilot scored 41/50 compared with 26/50 for the base. It remains separate from the app and the model default. The production dashboard shows aggregate scan coverage and pilot results when present. The shared catalog now has 320 candidates, including the pinned Inkling 2 Mini GGUF and projector. Inkling returned 22 blanks in 24 attempts with a 64-token limit. At 512 tokens with minimum reasoning requested it achieved 24/24 exact answers. Under those extended settings Qwen2.5-VL 7B scored 23/24, Granite Vision 5 4B scored 20/24 and Qwen3-VL 4B scored 15/24 by answer accuracy. These generated image checks cannot establish real-world caption quality.

The long vision test has its own dashboard ranking. For the pinned Inkling variant, the persistent llama.cpp server requests at least 512 tokens on ordinary completions and keeps the single-token probe unchanged. Other models keep their existing budgets. The scan overview distinguishes provisional file types from verified dimensions and reports unknown files separately.

A blank caption after the combined visual request and the fallback now fails before persistence. This keeps the previous result intact and lets a later run retry a new file instead of incorrectly skipping it. Existing completion markers are unchanged.

The Windows engine now honors the protected volume name as well as volume flags. An isolated catalog reported all four test roots read-only. The updated in-process WSL and Windows release binaries passed the binary privacy scan.

## 2026-12-31 — Model coverage and accuracy

The [model lab](../../design-preview/production.html#models) now includes 319 shared catalog entries and 214 Apple entries, with overlap. Eight new GGUF candidates have pinned builds. The lab separates CPU file questions from a second, stricter vision test. Windows checks for a dedicated NPU through DXCore. Presence does not demonstrate inference support. The [FileID model pilot](FILEID_MODEL.md) records the training and evaluation work still needed before a default can change.

## 2026-12-31 — Offline x64 evaluation and WSL validation

The latest local portable build includes the VP8 transform correction and passed repeat scan and description checks. The [dependency inventory](DEPENDENCY-INVENTORY.md) now includes an offline budget for 34 lockfiles. Repository policy checks the budget and offline packaging tests, and release workflows record Windows and Flatpak artifact sizes in their job summaries.

The [portable Windows build](WINDOWS_OFFLINE.md) includes app-local runtimes, a verified starter and FileID's in-process model engine. Fresh-profile scan, tagging, embeddings and a stored Qwen3-VL description succeeded. The [test record](WINDOWS_BASELINE.md) includes the unsigned ZIP checksum and the Ubuntu WSL engine, GTK, CLI and TUI results. The Linux builder now accepts [an opt-in in-process engine](../../platforms/linux/README.md#in-process-model-evaluation). Both platforms still need distribution acceptance.

## 2026-12-31 — Windows x64 local acceptance and model lab

[Windows receipts](WINDOWS_BASELINE.md) cover the native striped icon, shared navigation assets, runtime and hybrid GPU fixes, model fit display, split GGUF handling, scratch scans and unsigned x64 package. The local dashboard now reads engine installation status and displays the latest recorded test for installed variants. See the [dependency inventory](DEPENDENCY-INVENTORY.md) for target graphs and the distinction between resolution and shipped binaries. Windows release conformance passed 100 cases including a real GGUF description, with five known exclusions and 60 skips. Distribution and cross-platform acceptance are still open.

## 2026-12-31 — Browser facelift, production tracker and Windows handoff

[Resume on Windows](../../design-preview/WINDOWS_HANDOFF.md). The [design language](DESIGN_LANGUAGE.md), browser previews and [production plan](../../design-preview/production.html) are based on the main tree at `f1b24adc7`. The 58-task plan starts pending with three evidence-backed entries. FileID's existing GGUF vision benchmark can consume eligible installed models through the local bridge. No real benchmark results were seeded. Native code, build scripts and release artifacts are unchanged.

## 2026-12-14 — Wave 2 polish, size & decode streaming: embedded catalog deflate (−478.8 KB `FileIDEngine`), >50 MP & hash-only BMP/TIFF/GIF/WebP/PNG streaming, large-library restructure & PDF inflate speedups, WinUI catalog badge (`agent/wave2-perf-size-polish`)

- **Binary size & zero new dependencies (`build.rs`, `models/`, `commands/`).** Compressed embedded `shared/models/catalog.json` (`model-catalog` feature) and macOS `model-catalog.json` into `OUT_DIR` at compile time via a pure-Rust `build.rs` sharing `fileid_image::deflate` and inflated lazily at runtime with `fileid_zip::inflate`, deduplicated cold `sort_by`/helper monomorphizations across `commands/{catalog_names,catalog_take_suggestions,chat_facts,chat_intent,face_clustering,face_queues,face_review}.rs`, and kept `Cargo.lock` untouched (`101` third-party Rust crates, `4` Swift packages).
  - Stripped release sizes (`aarch64-apple-darwin`, `stat -f "%z"`): `FileIDEngine` `13,372,352 → 12,893,584 B` (**−478,768 B / −3.58%**), `fileid` `4,867,936 B`, `fileid-tui` `4,239,184 B`.
- **Hash-only & >50 MP streaming image decode (`fileid-image`, `pipeline/decode.rs`).** Added `decode_samples` / `decode_samples_as` streaming & bounded sample decoders across BMP (incl. RLE4/RLE8), TIFF (incl. LZW, 16-bit & predictor), GIF (incl. interlaced & subcanvas), WebP (VP8, VP8L lossless, ALPH, and animated ANMF first frame), oriented PNGs (skipping full-frame allocs when hash-only), and JPEG `decode_samples`, raising `pipeline/decode.rs` non-RAW streaming preview support up to `MAX_STREAM_SOURCE_PIXELS` (`128 MP`).
- **Large-library restructure, scan paths, BGE checkout & PDF inflate (`fileid-engine`, `fileid-pdf`).**
  - `read/restructure.rs` guards face subqueries with `CASE WHEN f.has_faces = 1` (`PLAN_FILES_FAST_SQL` / `PLAN_FILES_NO_FACES_SQL`); `restructure_feedback.rs` aggregates weights in a single transaction with bulk preload; `restructure_plan.rs` batches `folder_tiers` writes in a transaction; `restructure_respect.rs` removes per-row path component `Vec`/`String` allocations.
  - `pipeline/discovery.rs` uses stack extension case folding and `Cow<str>` UNC trimming; `scan_session.rs` batches `soft_hide_missing_rows` temp inserts (`as_chunks::<500>`); `tagging.rs`/`tagging_mac.rs` pass `worker_idx` to `models::checkout` across BGE sessions; `fileid-pdf::filters::inflate` adds a 2-level Huffman lookup table and `u64` bit-buffer refill.
- **WinUI polish & `fileid-video` clippy (`FileID.App`, `fileid-video`).** Extracted `SidebarBadgePolicy` and wired `SidebarTabList.xaml.cs` to fall back to `ReadStore.CatalogedFileCountAsync` across relaunches when `LastScanProcessedFiles` is `0` (resetting `LastScanProcessedFiles = 0` in `EngineClient.Commands.ResetForWipe`); narrowed `AppSettings.AllowedEpOverrides` to `["auto", "cpu"]` with sanitization tests in `AppSettingsTests.cs` (`dotnet` is not installed on this Mac, left for Windows CI verification); fixed 4 pre-existing `clippy::needless-range-loop` lints in `fileid-video/src/audio/{flac.rs,vorbis/decoder.rs}`.
- **Measured Wave 1 (`cargo-agy-wave`) vs Wave 2 local benchmarks (`/Volumes/Adlon` physically disconnected during Wave 2, so Adlon DB copies + synthetic multi-format corpus used):**
  - **166-file multi-format corpus** (`120` 16-page FlateDecode PDFs + `46` 3200×2400/1200×900 BMP, LZW TIFF, GIF, VP8L WebP, PNG, oriented PNG; 3 interleaved pairs): median peak footprint **`393.7 → 168.3 MB`** (**−57.3%**), user CPU **`3.570s → 2.650s`** (**−25.8%**), wall **`0.770s → 0.680s`**, with **100% exact `files` (`166`) and `doc_text` (`120`) parity**.
  - **53.2 MP RLE8 BMP (`7600 × 7000`):** Wave 1 refused (`failedFiles=1`, `phash=NULL`), Wave 2 hashed cleanly (`processedFiles=1, failedFiles=0`, `0.087s`, `54.2 MB` footprint).
  - **20,000-file synthetic restructure plan (`4,850` faces):** `1.100s → 1.060s`, **100% JSON parity (`3,000,752` bytes)**; Adlon DB copies `camera.db` (`search 2024`: `8.8 → 8.3 ms`) and `shared_docs.db` (`search report`: `21.3 → 21.5 ms`) kept **100% JSON parity**.
- **Digest-locked file** (refreshed in `check_runtime_egress.py`; no network/process change): `EngineClient.Commands.cs` (`LastScanProcessedFiles = 0;` in `ResetForWipe`).
- **Checks.** `cargo fmt --check` across all 7 manifests; `cargo clippy -- -D warnings` across all 8 targets (`fileid-image`, `fileid-pdf`, `fileid-video`, `engine --all-targets`, `engine --no-default-features --lib`, `cli`, `tui`, `linux`); tests passed across `fileid-image` (`26 + 7 + 2`, `1` ignored), `fileid-pdf --release` (`210 + 75`), `fileid-video --release --all-targets`, `engine --all-targets` (`2,286 + 4 + 2`, `31` ignored), `cli` (`67 + 27`), `tui` (`128 + 2`, `1` ignored), `linux` (`365`, `17` ignored); `test_check_runtime_egress.py` (`30`), `check_runtime_egress.py --known-blockers`, `gen_third_party_notices.py --check` (`101 crates, 4 Swift packages`), and `generate-cargo-sources.py --check` all passed.

## 2026-12-12 — Adlon read-only benchmark wave: 121× faster MKV scans, 40–74% lower scan memory, −1.53 MiB binaries, CLI ExFAT/read-only safety, Swift dead-code cleanup (`agent/adlon-perf-size-wave`)

- **MKV header-only probing (`fileid-video`, `media_native::probe`, `shell/mod.rs`).** `media_native::probe` previously called `mkv_copy::probe` (`streams::scan`), walking every cluster of multi-GB `.mkv` movies just to read duration and dimensions, and `shell/mod.rs` invoked `analysis_probe` even when no external/system video frame decoder was available. Added `fileid_video::demux::matroska::probe_headers` (and `Stop::Headers` on `fileid_video::probe`) to stop at the first `Cluster` while collecting duration, dimensions, rotation, and audio presence (falling back to `mkv_copy::probe` only when `Duration` is absent), and guarded `analysis_probe` + `frame_rgb` on `ffmpeg_runtime_available() || media_frames_available()`.
- **Decode, RAW, PDF & Office speed/memory.** `decode_raw_preview_at_least` now routes `< 4096 px` RAW JPEG previews through `decode_jpeg_rgb` (enabling `PHASH_ONLY` / `decode_jpeg_phash` and in-place oriented decode, with a 4 MiB hash-only reservation); `fileid-jpeg::stream_sampled` skips AC scatter on discarded MCU strips via `decode_block::<1>`; PDFs `<= 16 MiB` reuse pre-read bytes via `own_pdf::text_from_bytes` / `doc_extract::extract_owned`; `doc_extract::read_member_bounded` avoids cloning valid UTF-8 XML; `fileid-pdf` adds `Parser::new_content` (no `maybe_reference()` lookahead), zero-alloc `CMap::push_unicode`, and ASCII fast paths in `bidi`, `text`, and `normalize`.
- **Scan, SQLite & CLI ExFAT/read-only safety.** Bumped `open_writer` prepared-statement cache `32 → 64`; added zero-syscall `platform::file_ref_from_metadata` (used by Discovery, ZeroByte, and CLI scan) and zero-alloc ASCII noise checks; bounded `exact_file_sha256` buffer to `expected_size.clamp(4 KiB, 1 MiB)`; fixed CLI `fileid scan` ExFAT/remount metadata matching (`1e-6` tolerance, no derived-data wipe on inode shift), split `mark_seen` to avoid trigram FTS5 churn on unchanged files, and populated `name_sort`; fixed `fileid dedupe --apply --dry-run` on read-only drives to exit `0` with `applyRefused`; wired CLI `fileid search` through `files_search_fts` trigram prefiltering.
- **Binary size & warnings.** Gated `models::catalog` (`550,753 B` minified JSON) behind `model-catalog` (`default`, `ml`, and `fileid-linux` enable it; `APP_HOSTED` skips GGUF lookups), added Apple Silicon compact-unwind `.cargo/config.toml` for CLI and TUI, deduplicated cold sorts/maps in the restructure planner and TUI, boxed generic async DB wrappers in `commands/`, removed 5 unused `windows` crate features, and fixed 3 Rust feature warnings (`PDF_PAGE_EDGE`, `own_llm`, duplicate `ml` attr).
  - Stripped release sizes (`aarch64-apple-darwin`, `stat -f "%z"`): `fileid-tui` `4,982,192 → 4,222,608 B` (**−759,584 B / −15.25%**, `727 KB` under the `4,950,232 B` pre-data-safety bar); `fileid` `5,577,808 → 4,801,760 B` (**−776,048 B / −13.91%**); `FileIDEngine` `13,438,448 → 13,372,352 B` (**−66,096 B**; **−759,520 B** vs repo-root build without compact unwind).
- **Dead Swift code & docs.** Deleted zero-caller `CLIPTokenizer.swift`, `CLIPTokenizerTests.swift`, `FloatBlob.swift`, and `FloatBlobTests.swift`; updated `check_runtime_egress.py`, `test_check_runtime_egress.py`, `SECURITY.md`, and pruned completed/duplicate items in `NEXT.md`.
- **Measured read-only on `/Volumes/Adlon` (isolated DB/HOME, pre/post `stat` diff 0 changes on every folder; 100% exact `files` + `doc_text` parity vs `3888a1b9c` across all 15,136 cataloged files and 3,307 docs):**
  - `File Cabinet/Media` (`3,670` files incl. `642` MKVs): **`1,121.325s → 9.227s`** (`121.5×` faster; sys `241.54s → 2.36s`), peak footprint **`1,207.9 → 308.5 MB`** (`−74.5%`).
  - `Camera` (`4,832` cataloged files, quiet paired run at load 11.1): wall `30.932s → 30.129s`, user `150.81s → 140.78s`, sys `8.02s → 7.50s`, peak footprint **`775.8 → 355.4 MB`** (`−54.2%`). CLI `search 2024` `8.6 → 6.7 ms`; `dedupe --apply --dry-run --json` `exit 1 → exit 0` (`applyRefused`).
  - `File Cabinet/Myron` (`306` PDFs + 4 media): peak footprint **`385.8 → 158.1 MB`** (`−59.0%`), sys `0.57s → 0.34s`.
  - `File Cabinet/Shared Documents & Resources` (`5,156` files, `3,267` docs): peak footprint **`227.3 → 191.3 MB`** (`−15.8%`).
  - `File Cabinet/Kyle` (`1,168` mixed files): user `26.75s → 23.81s`, peak footprint **`142.4 → 125.7 MB`** (`−11.7%`).
- **Digest-locked files** (refreshed in `check_runtime_egress.py`; no URL, socket, HTTP client or process launch added): `platform.rs` (`file_ref_from_metadata`), `util/content_hash.rs` (clamped read buffer), `shell/mod.rs` (skip `analysis_probe` without frame decoder); deleted `CLIPTokenizer.swift` entry.
- **Checks.** Engine clippy (`--all-targets`, `--no-default-features`, `http`, `ml`, `own-llm`, `apple-adapters`, `-D warnings`) and full tests (`2,282 + 4 + 2` passed); `fileid-jpeg` (`23`), `fileid-pdf` (`274`), `fileid-video` release tests; CLI (`67 + 27`), TUI (`128 + 2`, `1` ignored), Linux GTK (`365`, `17` ignored) clippy & tests; Swift `SharedTests` (`124`) + `AppCLIPTextSessionTests` (`1`); `check_current_docs.py`, `check_runtime_egress.py --known-blockers`, `test_check_runtime_egress.py` (`30`), `gen_third_party_notices.py --check` (`101 crates, 4 Swift packages`), and `generate-cargo-sources.py --check` all passed.

## 2026-12-11 — GTK GUI binary drops unused TLS/HTTP crates (45 → 39); lockfiles aligned (109 → 101) (`agent/drop-linux-http`)

- **`http` feature on `fileid-engine`.** `fileid-http` is now optional behind the `http` feature (`default` and `ml` enable it; `platforms/cli` and `platforms/tui` opt into `features = ["http"]` so CLI model installs and TUI `D` downloads are unchanged). `downloader`, `models::vlm_server`, `models::own_llm`, `models::resident_service`, HTTP benchmark entrypoints, and `text_reading::read_text_with_model` are gated on `cfg(feature = "http")` (with `util::model_memory::required_install_free_bytes` providing the install-headroom check without linking `fileid-http`). `platforms/linux/src/app` builds `fileid-engine` with `default-features = false` (and its `[dev-dependencies]` now also sets `default-features = false, features = ["ml"]`).
- **Linked third-party crates (`fileid-linux`).** `cargo tree --manifest-path platforms/linux/Cargo.toml -e normal,no-proc-macro --prefix none --locked` (excluding local `fileid-*` crates) drops from **45 → 39**: `fileid-http`, `rustls`, `rustls-webpki`, `rustls-pki-types`, `once_cell`, `subtle`, and `zeroize` are no longer linked into the GTK GUI binary. No digest-locked file was modified (`downloader.rs` and `shell/mod.rs` untouched).
- **Lockfile alignment (`engine/Cargo.lock`).** Updated the 8 older duplicate versions in `platforms/windows/src/engine/Cargo.lock` to match `cli`/`tui`/`linux` (`cc` `1.2.61 → 1.4.2`, `find-msvc-tools` `0.1.9 → 0.1.10`, `shlex` `1.3.0 → 2.0.1`, `rustls-pki-types` `1.14.1 → 1.15.1`, `zeroize` `1.8.2 → 1.9.0`, `proc-macro2` `1.0.106 → 1.0.107`, `quote` `1.0.45 → 1.0.47`, `syn` `2.0.117 → 2.0.119`) and refreshed `shared/licenses/rust-crates.json` + `THIRD_PARTY_NOTICES.txt` (**109 → 101** Rust crates, 4 Swift packages).
- **Checks.** Engine `--no-default-features --lib` clippy `-D warnings`, `--no-default-features --features http --lib`, `--all-targets` clippy `-D warnings`, and `util::model_memory` tests (`4 passed`); CLI clippy and tests (`62 + 27` passed); TUI clippy and tests (`128 + 2` passed, `1` ignored); Linux GTK `--all-targets` clippy and tests (`365` passed, `17` ignored); `gen_third_party_notices.py --check` (`101 crates, 4 Swift packages`), `check_runtime_egress.py --known-blockers`, and `packaging/flatpak/generate-cargo-sources.py --check` all passed.

## 2026-12-11 — File Tools photo export memory bounded at 1.5 GB; Swift bulk-wait test (`agent/export-swift`)

- **Limit.** A photo export now stays under 1.5 GB of footprint, engine plus HEIC worker. The caps that hold it are checked at preview, in plain words, instead of failing at export with "image exceeds a limit": JPEG/PNG over 100 MP or over 65,536 px a side ("Photos over 100 megapixels are too large…"); a PNG or progressive JPEG whose decoder buffers would pass 512 MiB ("This photo is too large for File Tools to open…"; a 90 MP RGB PNG passed preview and then failed); a HEIC over the platform decoder's cap (128 MP macOS, 50 MP Windows/Linux), which used to fail at export as "couldn't read this photo".
- **Less memory, same bytes.** `fileid-image` writes PNG and TIFF to the output file as they are encoded (the compressed stream goes out in 1 MiB IDAT chunks; TIFF no longer copies the frame), and `check_limits` runs a decoder's size checks from the header. A JPEG export of an opaque photo skips the RGBA copy. Every output in the runs below is byte-identical to the old engine's.
- **Measured** (`exportmem.py` in scratch: fresh engine per export over IPC, peak `phys_footprint` from `proc_pid_rusage`, workers polled every 5 ms; synthetic gradient and incompressible-noise images; max edge 8,192). Engine peak MB, old → new:

  | Export | Old | New |
  |---|---|---|
  | 67 MP noise PNG → PNG | 1,571 | 1,097 |
  | 88 MP noise PNG → PNG / TIFF / JPEG | 1,432 / 1,535 / 1,093 | 1,280 / 1,022 / 836 |
  | 100 MP noise JPEG → PNG / TIFF / JPEG | 1,291 / 1,117 / 903 | 864 / 861 / 648 |
  | 100 MP JPEG → JPEG / PNG | 633 / 961 | 463 / 803 |
  | 48 MP HEIC → PNG (worker 590) | 855 (sum 869) | 540 (sum 626) |
  | 128 MP HEIC → JPEG (4,096 px; worker 226) | 93 | 51 |
  | 30,000×4,000 HEIC (worker 104); 60,000×1,600 JPEG | 63; 335 | 54; 329 |
  | 99 MP (30,000×3,300) PNG | fails at export: "image exceeds a limit: image allocation" | refused at preview |

  128 MP and 30,000×4,000 JPEG/PNG were already refused (over 100 MP). HEICs over 50 MP export at 4,096 px.
- **Speed** (6 alternating pairs, load 3–12, median s old → new): 12 MP JPEG→2,048 0.183 → 0.174; 24 MP→4,096 0.417 → 0.386; 48 MP JPEG→8,192 0.837 → 0.708; 24 MP→PNG 4,096 2.099 → 2.103 (3 of 6 faster); 12 MP HEIC 0.449 → 0.426; 48 MP HEIC→8,192 1.038 → 0.904.
- **Swift.** The whole `platforms/apple` package builds (`swift build`, 110 s; SwiftPM fetched its pinned packages from its local cache) and `swift test` passes: 726 tests in 186 suites. New `BulkResultDecodeFailureTests`: a waiter ends at once on `command_decode_failed` with its own `commandID`, and keeps waiting through another id's, an id-less one and a different error kind, then takes its result. With the `failBulkResultWaiters` line removed the first test fails (63 s, its 60 s timeout). `EngineClient.swift` unchanged.
- **Digest-locked files** (refreshed in `check_runtime_egress.py`; only constants made visible, no URL, socket, HTTP client or process launch): `shell/mod.rs` (`heic::MAX_SOURCE_PIXELS` made `pub(crate)` on macOS, added on Linux), `shell/heic.rs` (Windows cap lifted to a module constant).
- **Checks.** Engine fmt, clippy (plain, `apple-adapters`, `x86_64-apple-darwin`, CI flags), `cargo test --all-targets` (2,276 passed); `fileid-image` fmt, clippy (host, `x86_64-apple-darwin`, `x86_64-pc-windows-msvc`), tests; Swift build and test; AGENT_RULES gates; privacy scan of the stripped engine. Windows `heic.rs` is checked by reading only.

## 2026-12-11 — Reused inodes no longer move one file's row to another; forced rescans claim moves; Windows CLI/TUI clippy (`agent/data-safety-2`)

- **Linux CI failure** (`scan_identity_tests::a_copy_whose_original_was_deleted_is_the_moved_file`, run 48868111301). ext4 and tmpfs give a deleted file's inode to the next new file. The test copies `photo-i` and then deletes it, so the copy of `photo-(i+1)` can get `photo-i`'s inode. The heal lookup ranked file-id matches first (size checked, content not), so that copy took `photo-i`'s row; `photo-i`'s own copy then found the row gone and became new. APFS never reuses inode numbers, so macOS passed. The test asserts what the product should promise; the lookup was wrong. A file-id match now counts only when the stored and current digests agree or one is unknown (a heal-only file has none); otherwise it is a reused id and never matches. The same rule keeps an unrelated new file that lands on a deleted file's inode from inheriting its tags. New writer test `a_reused_file_id_never_gives_one_files_row_to_another` simulates the reuse (fails without the fix). The other identity tests delete nothing, so they free no inode.
- **Forced rescans.** `rescan=true` now loads the move index as well, with healing off: every file is still analysed, but each moved row is claimed by the file that moved, so a copy cannot take a renamed original's row. Every identity test runs twice (`incremental::` and `forced::`); without the change `forced::` copy+rename and copy+move fail.
- **Windows clippy** (run 48874434180, "Clippy — CLI"; log confirmed: `unused_mut` at `restructure.rs:45` and unused `super::*` at `:576`). The CLI and TUI plan folders set a mode only on Unix; the binding allows `unused_mut` elsewhere and the CLI's Unix-only test module is gated as a whole. The TUI had the same `unused_mut` (its Windows clippy step had not run yet). Every `cfg(unix)`/`cfg(windows)` site added on `agent/data-safety` was re-read: the engine's stored-plan share mode, `face_align` constants and the Unix-only test blocks are used on both sides.
- **Cost.** Release engines, 3,000-file catalog, 250 changes, load 18–28. Incremental rescan, 12 alternating pairs: median wall 0.258 → 0.252 s, user 0.341 → 0.346 s. Forced rescan, 10 pairs: 1.889 → 1.895 s, user 2.245 → 2.232 s. Both a tie. Stripped (remap config, Apple Silicon): engine 13,483,568 → 13,483,568 B (`__text` +896 B within page padding), CLI 5,623,136 → 5,623,136 B.
- **Checks.** Engine clippy plain, `apple-adapters`, `x86_64-apple-darwin` (CI flags); `cargo test --all-targets` (2,276 + 4 + 2 passed); identity and writer-hold tests 20× clean; CLI (62 + 27) and TUI (128 + 2) fmt, clippy (host and x86_64), tests; AGENT_RULES gates; privacy scan of the stripped engine and CLI. Windows targets cannot be cross-checked here (ring and SQLite need the MSVC headers). No digest-locked file changed.

## 2026-12-11 — CLI back under its size before the shared planner; TUI and engine smaller too (`agent/cli-size`)

- **Sizes** (stripped release, remap config, Apple Silicon, all built here). CLI: 5,628,632 B before `agent/data-safety`, 6,075,368 B after, 5,612,696 B now. TUI: 4,950,232 → 5,446,920 → 5,017,248 B (still 67 KB over its pre-data-safety size; the planner it now links is 312 KB of code). Engine: 13,539,216 → 13,473,136 B.
- **Scan client.** `client::drive_scan` decodes only the six events a scan conversation acts on (`ScanEvent`) and skips the rest; `ScanCommand` writes `startScan` and `runFaceClustering` exactly as `IpcCommand` does. The CLI and TUI no longer link the decoder and encoder for every IPC message. Tests check both against the full codec. GTK still uses `read_frames` with `IpcEvent`.
- **One sort per element type.** Cold planner lists (semantic prototypes, time segments, vocabulary, distinctive terms, respect-stage lists, identity groups), duplicate-group members and the CLI/TUI duplicate and search lists use the engine's `util::sort` (now `pub`): one compiled stable sort instead of one per closure. Hot sorts stay on `std`. Nearest-neighbour hits, whose indices are unique, use `sort_unstable_by` (same order). The CLI no longer re-sorts plan categories the planner already returns largest first.
- **Duplicate scan.** `exact_groups`/`group_exact_duplicates_until` take `&dyn Fn() -> bool` for cancel and `hash_in_pool` takes `&dyn Fn` for the hasher, so each is compiled once.
- **Not taken.** Asking the engine over IPC `planRestructure`: the CLI starts the engine only for `scan --models`, so this would add a process launch, make `restructure` and the TUI preview need the engine binary, and the engine's plan-spool cleanup would delete the app's saved plan.
- **Proof.** A `ditto` copy of six organized Adlon folders, 12 loose downloads and 3 root files (289 files), scanned by the branch engine: branch engine, head engine, branch CLI and head CLI give the same 15 moves (normalized dumps byte-identical). A 20,000-file synthetic catalog: the same 8,871 moves from all four.
- **Speed.** `fileid restructure --json` on the 20,000-file catalog, 7 alternating pairs, load 1.7: median 1.193 s head, 1.184 s branch. On the Adlon copy, 6 pairs: 0.0356 → 0.0350 s.
- **Digest-locked files** (refreshed in `check_runtime_egress.py`; no URL, socket, HTTP client or process launch added): `client.rs` (scan event and command types), `util/content_hash.rs` (`&dyn` cancel and hasher, shared sort).
- **Checks.** Engine fmt, clippy plain, `apple-adapters`, `x86_64-apple-darwin` and `--no-default-features` (lib; CI flags), `cargo test --all-targets` (2,266 + 4 + 2 passed); CLI (61 + 27) and TUI tests, fmt and clippy (host and x86_64); GTK `cargo check --all-targets`; all AGENT_RULES gates, `test_check_runtime_egress.py`, privacy scan of the stripped engine, CLI and TUI. `--no-default-features --all-targets` fails in `ml`-only tests and examples, none in files changed here. No `cfg`-gated code changed.
## 2026-12-11 — Preview-less RAW rows get their own message (coordinator)

The follow-up `agent/formats-errors` left for after #442: a scan row for a RAW that `decode` refuses with `NoRawPreview` (sensor data only, and no system decoder developed it) now stores `NO_RAW_PREVIEW_MESSAGE` instead of the generic "couldn't read this image". It reaches Windows and Linux, since macOS develops these through ImageIO. New test `a_raw_without_a_preview_is_not_called_unreadable`; the stored-message wording test now covers the new message.

## 2026-12-11 — Flaky resident-size test waits for the exec'd child (coordinator)

On main after #441, Linux CI failed `platform::mem::tests::another_process_reports_its_own_resident_size` with `resident 331239424`. The test reads `/proc/<pid>/statm` once right after spawning `sleep`, and the child can still report the parent's pages at that moment. It now polls for up to 5 s until the child reports under 256 MB, then asserts as before. Test-only change. `platform.rs`'s digest was refreshed in `check_runtime_egress.py`: the existing `sleep` spawn is unchanged, and no URL, socket, HTTP client or process launch was added.

## 2026-12-11 — CLI and TUI plan Organize Folders through the app's planner; a copy can no longer take a renamed file's row (`agent/data-safety`)

- **CLI/TUI respect stage.** The whole `planRestructure` handler body moved to `pipeline::restructure_plan::plan_restructure` (synchronous, `PlanFailure` per outcome); the IPC handler, `fileid restructure` and the TUI preview all call it, so all three get the semantic passes, rule cascade, feedback boost, respect stage, folder tiers and the large-library planner. To reach it without the `ml` feature, `naming_context`, `normalized` and the face-space helpers (`face_align::{processing, current_model, sface_weights_path}`) left `ml`-only modules. The CLI keeps a private 0700 plan folder per run, applies the full stored plan, prints each move's tier, and refuses `--apply` on a read-only root before planning. The TUI computes the plan after load ("Computing the plan…"), shows the first 3,000 moves and the real total. Unused `PLAN_FILES_BY_PATH_SQL` removed.
- **Proof (Adlon).** A `ditto` copy of three `Camera/<event>` folders and three `File Cabinet/<person>/<year>` folders plus 12 files in `Downloads/` and 3 loose files at the root (319 files), scanned by the release engine. Engine `planRestructure` over IPC: 15 moves (36 anchor folders kept, 2 junk). Branch CLI on a copy of the same catalog: 15 moves; normalized dumps (id, source, destination, category, confidence, reason, tier) byte-identical (SHA-256 `f56ab660b595c1a2…` both). Base CLI on the same catalog: 249 moves (179 from `File Cabinet`, 55 from `Camera`). Every messy file is still planned. New smoke test `named_folders_stay_put_and_messy_ones_are_planned` (fails on base: 6 moves for 3) and TUI test `restructure_preview_leaves_named_folders_alone`.
- **Copy plus rename.** Discovery's `MoveIndex` now claims each moved row for one path (`claimant`); the writer drops heal candidates claimed by another path, and while the walk is still running holds a file whose only heal is a content-hash match on a row that has a `file_ref` (64 MiB budget, then the old heal-at-once), so the renamed original gets its row first and the copy becomes a new file. Case-only renames on a case-insensitive volume count as gone (`case_alias_is_gone`, which checks the folder listing for the old spelling). New `commands::scan_identity_tests` (48 files each, scan, change, one rescan): copy+rename, copy+move to another folder, copy+delete (a move), hard link, hard link+rename, case-only rename via a temp name and direct. Five of the seven fail on base on every run (copy+rename, copy+move, link+rename, both case-only); all pass 3/3 on the branch. Two writer tests drive the hold directly.
- **Left.** A forced rescan (`rescan=true`) loads no `MoveIndex`, so it has no claims (unchanged). A cancelled scan drops held files; the next scan picks them up.
- **Cost.** Release engines, 3,000-file catalog, incremental rescan after 100 renames, 50 copy+renames, 50 edits and 50 new files: 24 alternating pairs, load 3.8–11.8. Pairs 1–8 median wall 0.241 → 0.244 s, user 0.353 → 0.360 s; pairs 9–24 0.245 → 0.244 s, user 0.356 → 0.356 s: a tie. Stripped (remap config, Apple Silicon): engine 13,566,160 → 13,533,024 B; CLI 5,639,072 → 6,085,824 B (+447 KB, all planner code the CLI now runs: semantic passes 112 KB, respect 56 KB, plan store 50 KB, rules 37 KB, identity clustering 26 KB, naming context 23 KB of text).
- **Checks.** Engine clippy plain, `apple-adapters`, `x86_64-apple-darwin` (CI flags) and `--no-default-features`; `cargo test --all-targets` (2,256 + 4 + 2 passed); CLI (61 + 27) and TUI (128 + 2) fmt, clippy (host and x86_64) and tests; all AGENT_RULES gates, `test_check_runtime_egress.py`, privacy scan of the stripped engine and CLI. `cfg(windows)` code read-checked: the stored-plan share mode is now a local constant, so the new module needs no egress entry. **Digest refreshed:** `commands/restructure.rs` (code moved out, no URL, socket, HTTP client or process launch added).

## 2026-12-11 — Dynamic offline check on macOS: no network attempt in any flow (`agent/offline-check`)

- **What.** New `shared/scripts/check_offline_capture.py` (stdlib, macOS only). It runs the release engine, `fileid` and `fileid-tui` under `sandbox-exec` with every network-outbound and network-bind denied and tagged per run and phase for the unified log. A connection over IP or to the DNS resolver also sends SIGKILL, because the kernel drops reports (see `DECISIONS.md`). An HTTP(S) proxy recorder on 127.0.0.1 names every HTTP destination and forwards nothing. Controls before and after the flows (curl denied and logged, curl killed, curl recorded through the proxy, the engine's own download without the proxy killed) fail the run with exit 2 if the profile is not enforced. How to run it: `PRIVACY.md` "Offline check (macOS)".
- **Result** (release builds of `07958b28d` with the remap config; 311 files copied from Adlon with `ditto --norsrc --noextattr --noacl`, plus 40 clones in a loose folder for Organize; scratch copies of every fileid-nn model; load 7–34):
  - Shared engine + CLI + TUI: 58 of 58 steps, PASS. Cold scan with models 351 files in 63 s, 13 people from 257 faces, semantic and similar search, People rename/merge/revert, Cleanup, Moments (refused: no GStreamer), Deep Analyze and Chat (no VLM/LLM: refused or rule-based), 20 renames there and back, File Tools JPEG export/undo and remux, Organize 40 moves applied and undone, Settings-style commands, wipe; CLI scan, `scan --models`, search, similar, info, people, dedupe, restructure plan and `--apply`; TUI every tab, search and a folder-browser scan (351 files). No process killed, no denial, no recorder hit outside the install phase.
  - App-hosted `fileidd` (`--features apple-adapters`, `FileIDAppleKit` release, stripped, ad-hoc signed in a minimal bundle): 38 of 38 engine steps, PASS (cold scan 160 s with Vision and the Apple decoders, 19 people).
  - Installs into an empty models folder (`fileid models download mobileclip_s2`, `prewarmModel`, TUI `D` then `y`): every attempt went to `huggingface.co:443` (18 from the plain run, 6 from `fileidd`); the recorder's 403 ends each after its retries (21 s).
  - `--log-only` run of the plain build (processes kept alive, every logged attempt listed): 58 of 58 steps, PASS, no flow denial; the control engine's DNS lookup without the proxy was logged under its run-unique name, so the log path works too.
- **Found while building it, not a product issue.** On this macOS the sandbox's unix-socket rules fire on `link()` and `rename()` into a matching folder (the call still succeeds): a tripwire on every unix-socket rule killed the engine in the File Tools export (stage file, hard link). The tripwire now covers IP sockets and the DNS resolver's socket only; the export makes no IP or DNS attempt with either profile.
- **Not covered.** The SwiftUI app process; Deep Analyze and Chat with an installed VLM or LLM (no GGUF or MLX weights on this Mac); `trashFiles` (real Trash is off limits; the release build has no test Trash root); Windows and Linux. Not wired into CI (see `NEXT.md`).
- **Checks.** AGENT_RULES gates pass (`check_runtime_egress`, `check_current_docs`, `gen_ipc_dtos --check`, `check_catalog_schema`, `check_model_license_policy`, `gen_model_manifest --check`, `check_workflow_action_pins`, `check_bootstrap_supply_chain`; `check_binary_privacy` clean on the stripped engine, CLI, TUI, `fileidd` and `libFileIDAppleKit.dylib`). No product code, no digest-locked file and no dependency changed.

## 2026-12-11 — Unit tests can no longer delete models outside the temp dir (coordinator)

`agent/order-2` found that `face_grouping::tests::removal_deletes_model_files_in_both_layouts` deletes the face models wherever `paths::models_dir()` points. That emptied its scratch model copy while `FILEID_MODELS_DIR` was set for scans. The default path was never at risk, because in `cfg(test)` builds `paths::root()` and the default models folder are a per-process temp dir. In `cfg(test)` builds, `models_dir()` now honours `FILEID_MODELS_DIR` only under `std::env::temp_dir()`; release and app builds are unchanged. New test `unit_tests_ignore_a_models_override_outside_the_temp_dir`. Proof: the removal test, run with the override pointed at a canary folder in the session scratchpad (outside `$TMPDIR`), left the folder untouched. The owner's Models folder was last modified 2026-12-07.
## 2026-12-11 — Smoke test of today's main: a scan that never finished, fixed; CLI search misses accented names, fixed (`agent/e2e-main`)

- **What ran.** Release engine and `fileid` CLI (remap config), base `68d95ccb9`, later merged with `e084c9dac` (#436). Scratch copy of 1,834 Adlon files (`ditto --norsrc --noextattr --noacl`, 9.6 GB: 567 JPEG, 257 HEIC, 291 PNG incl. 16-bit, palette and 2 interlaced, 78 ARW, 5 DNG, 9 TIFF, 90 videos in 7 containers, 99 PDF, 160 Office files, 21 zips, 53 audio files, odd names) plus 69 files made on the copy: 14 synthetic PNGs (1/4/8/16-bit, grey, palette, RGB(A), plain and Adam7), 20 corrupt or truncated files (JPEG, HEIC, PNG, ARW, DNG, MP4, MOV, PDF, zip, docx, MP3, zero-byte, random bytes, a 60,000² PNG header), 12 odd names (emoji, Arabic, Japanese, NFD, leading dash, trailing space, quotes, `%`/`#`, 200-char, newline, RTL override), a 12-level deep folder and 17 exact copies. Scans with no models and with every fileid-nn model (YuNet, SFace, Face Mesh, CLIP, CLIP text, RAM++, BGE).
- **Bug fixed: a scan with RAM++ on the CPU could hang forever at the end.** `PredecodeBudget::acquire` clamped a request to the capacity once, before waiting. A decoder waiting for a whole-budget reservation (an image of unknown format, or a header over the budget) when the first worker loaded RAM++ and lowered the read-ahead from 768 to 512 MB (`d69c1294e`, in #429) kept asking for 768 MB, so the last files never decoded and `scanComplete` never came. Found on the 1,903-file copy (1,873 done, engine idle at 0% CPU, two decoders parked in `acquire`). Minimal repro: 30 camera JPEGs over 8 MB plus 6 files of random bytes named `.png`, with models: 3 of 3 runs on main stop at 31 of 36 files; with the fix 3 of 3 finish in about 10 s. The request is now clamped on every pass. Regression test `a_whole_budget_request_waiting_when_the_capacity_drops_is_admitted_at_the_new_capacity` fails without the fix. Stripped engine 13,566,128 → 13,566,128 B (`__text` unchanged).
- **Bug fixed: `fileid search Café` missed `Café` stored decomposed** (and the reverse). The filename fallback compared the raw query with `lower(path_text)`; it now compares the NFC query with `path_search`, as the TUI does. Stripped CLI 5,639,088 → 5,639,088 B (`__text` +192 B).
- **Passed.**
  - Scans: no-model cold scan 1,875 catalogued in 18.4 s, peak 871 MB; unchanged rescan 0.1 s; rescan after 15 adds, 8 edits, 3 date changes, 8 deletes, 9 renames/moves and a folder rename: catalog equals the disk (deleted rows soft-hidden as designed), integrity and foreign keys clean. Models scan: catalog (files, tags, CLIP vectors, face prints, document text) identical to the pre-#429 engine's; Adam7 PNGs hash like their plain twins; models and no-model phashes equal. #436 (16-bit PNG) gave identical catalogs on the 291 PNGs with and without models.
  - Full models scan of the 1,875 files, one back-to-back pair at load 6–28 (`phys_footprint` incl. HEIC workers): pre-#429 engine 395.7 s, peak 4,831 MB; today's main with the fix 372.8 s, peak 4,138 MB. CLI `scan --models` (engine spawn, then clustering), `people`, `search --similar`, `info`, `dedupe` and `models list` work.
  - Flows over IPC: keyword, tag, semantic (CLIP text), similar-image and chat search (`useModel: false`); People (38 persons from 847 faces, rename, merge, revert merge, review queue); look-alikes (44 groups), auto take groups, take-grouping job, scores, goal ranking; proposed names with RAW+JPEG companions, `renameFiles` there and back (a newline is refused as a new name); Restructure plan/apply/undo on a 442-file messy copy (434 moves; bytes, names, dates and catalog restored exactly, no empty folders left), and CLI `restructure --apply` undone by the engine, also exact; File Tools JPEG/PNG photo export, MP4/MOV/MKV/M4V remux and AAC audio with undo, clean refusals for proxy (no GStreamer), non-AAC audio and truncated videos; Deep Analyze and Chat with an uninstalled VLM refuse cleanly; Moments refuses cleanly without GStreamer.
  - Model installs with the network denied (`sandbox-exec`): `prewarmModel` for a VLM, CLIP and the face models fails after 21 s with `model_download_failed` and leaves no files; face models are refused before the note is accepted; `cancelPrewarm` stops in 3 s; CLI `models download` exits 1 after 21 s.
  - Cancel at 5 s stops in 0.2 s and the next scan finishes the rest; SIGKILL at 60 s of a models scan (232 rows written), restart in under 1 s, the resumed scan ends with the clean scan's counts and a clean `integrity_check`; no HEIC worker left behind. Two engines on one catalog: 33 searches and health checks during a full rescan, no error, no `database is locked`.
  - Conformance: plain 127 pass, 38 skip (app-hosted or VLM cases), also on the merged binary; app-hosted `test-trash-root` build 162 pass, 3 skip (need Qwen3-VL). `scan_assertions.py` GREEN after face clustering. `check_catalog_index_jobs.py` passes.
- **Found, not fixed** (in `NEXT.md`): CLI `restructure` ignores the respect stage (1,875 moves where the app plans none); a rename plus a copy before a rescan gives the original's row to the copy; HEIC panoramas over 50 MP and CFA-only DNGs fail as unreadable; File Tools' error for HEIC/ARW/DNG photo export; `command_decode_failed` carries no `commandID`. None is a regression: the pre-#429 engine behaves the same.
- **Checks.** Engine fmt, clippy (plain, `apple-adapters`, `x86_64-apple-darwin`; CI flags), `cargo test --all-targets` (2,240 + 4 + 2 passed); CLI fmt, clippy (also x86_64), tests (63 + 26); TUI fmt and clippy; gates (`check_runtime_egress`, `check_current_docs`, `gen_ipc_dtos --check`, `check_catalog_schema`, `check_model_license_policy`, `gen_model_manifest --check`, `check_workflow_action_pins`, `check_bootstrap_supply_chain`, `check_binary_privacy` on the stripped engine and CLI). No digest-locked file changed.
## 2026-12-11 — Large HEIC panoramas, preview-less DNGs, File Tools photo export, undecodable-command errors (`agent/formats-errors`)

- **HEIC panoramas over 50 MP** (an iPhone panorama, 16,000 px wide) were unreadable. The macOS ImageIO worker (`shell/mod.rs`) now decodes a HEIC up to 128 MP: above the old 50 MP limit it asks ImageIO for a 4,096 px long-edge thumbnail, and hash-only scans still get the 9×8 grid from that frame. Below 50 MP the request is unchanged, so existing hashes are identical. Over 128 MP is still refused (decompression bomb cap).
- **DNGs with no preview** were unreadable. The failing files hold only a 16-bit CFA mosaic in lossless-JPEG tiles plus a small semantic-mask SubIFD; there is no embedded JPEG at any size, so no cheap in-house path exists. On macOS a RAW that neither its preview nor the full decoders read is developed by ImageIO in the worker, through `CGImageSourceCreateImageAtIndex` at the largest 1/2–1/8 subsample that keeps a 1,024 px long edge, turned upright by EXIF orientation. Worker peak for a 12 MP DNG: 1.93 GB with a plain thumbnail request → 0.70 GB. Elsewhere such a file fails with the typed `NoRawPreview` error; a RAW with only a small (< 1,024 px) preview now decodes that preview instead of failing.
- **File Tools photo export** accepts HEIC and camera RAW. It decodes through the scanner's path (a RAW's built-in preview, scaled no lower than the export edge); unreadable photos and preview-less RAWs get plain-language messages instead of "Unknown image format".
- **Undecodable commands.** IPC schema 1.34.0: `EngineError.commandID` carries the top-level `id` of a line the engine could not decode (`command_decode_failed`). A `catalogRequest` also gets its own `error` `catalogResponse`; a `toolRequest` keeps its `ToolResponse`. Swift and WinUI bulk-result waiters fail on that error instead of timing out; CLI/TUI already stop on any error event; the GTK app has no timed waits.
- **Measured** (Apple Silicon, no models). The five failing scratch copies: 3 of 5 failed before, 5 of 5 decode now with camera and EXIF dates; content hashes unchanged. 299 mixed files that already worked, 28 ABBA pairs, load 4–24: catalog dumps identical; wall 2.75 → 2.81 s median (new faster in 11, one tie: noise-level), engine+worker CPU 4.60 → 4.58 s (lower in 14), peak 775.5 → 776.5 MB (lower in 11). HEIC worker alone on 40 HEICs, 6 pairs: frame and grid CPU equal. Stripped engine 13,555,688 → 13,572,296 B (+16,608).
- **Digest-locked files** (refreshed in `check_runtime_egress.py`; none adds a URL, socket, HTTP client or process launch): `shell/mod.rs` (ImageIO options and orientation drawing in the existing worker), `server.rs` (decode-failure reply), `EngineClient.swift`, `EngineClient.Commands.cs` (waiter failure), GTK `engine_client.rs` (test literals gained `command_id: None`).
- **Unbuilt here.** The Swift app target and the WinUI app (`EngineClient.swift`, `EngineClient.Commands.cs`); `FileIDShared` builds and the C# schema tests pass (71).
- **Checks.** Engine fmt, clippy (plain, `apple-adapters`, `x86_64-apple-darwin`, CI flags), `cargo test --all-targets` (2,247 passed); CLI/TUI fmt, clippy, tests; GTK `cargo check --all-targets` and engine-client tests; IPC DTO drift, runtime egress, current docs, catalog schema, model license and manifest, action pins, bootstrap supply chain, app command coverage.

## 2026-12-11 — Cleanup pass 3: cleanup-2's leftovers removed, nothing else changed (`agent/cleanup-3`)

- **Removed.**
  - fileid-rt `process.rs`: `Command::as_std`, `as_std_mut`, `env_clear` (no caller in the engine, CLI, TUI, GTK app, `shared/bench` or any shared crate).
  - `real_data_validation.py`: the `--ort-dylib-path` option, the `onnxruntime.dll` pick-up beside the engine and the summary's `ortDylibPath`/`ortInsideIsolatedRuntime` fields. The engine never reads `ORT_DYLIB_PATH`; the harness still strips an inherited one. Nothing passed the option.
  - Engine `util::read_only::require_writable_under` (test-only). Its test was the only coverage of `resolved()`'s dangling-symlink refusal; the new test calls `resolved()` directly (missing tails, a link to an existing folder, dangling file and directory links) and the production path through `require_source_mutation`.
  - fileid-llm accessors with no caller anywhere: `Batch::kv_bytes`, `Sequence::kv_bytes`, `Model::kv_bytes`, `Model::vulkan_resident_bytes`, `Backend::resident_bytes`, `GpuModel::head_format`/`resident_bytes` (Vulkan), `MetalModel::device_name`/`resident_bytes`, Metal `Device::name` (and the field and its `name` message), Metal `Buffer::len`, `TiledKv::len/is_empty`, `prefix_cache_enabled`, `DeviceInfo::is_cpu`, `SiglipConfig::tokens`, then `KvCache::bytes` (its test now checks the buffers' lengths).
  - fileid-video: `Cursor::position/rest`, `BoundedReader::read_u32_be_at` (its tests use `read_array_at`), opus `Decoder::channels`, vorbis `Decoder::reset`, `MatroskaFile::track`, VP8 predict `above`.
- **Comments.** `iterate.sh` no longer names the gitignored `iterate_truenas.sh`; `CLIPTokenizer.swift` names the manifest entries the CLIP vocab comes from instead of the deleted `fetch_clip_vocab.sh`.
- **Kept, with reason.**
  - `gpuExecutionProviderOverride` is live, not dead: the engine's `models::runtime::user_forced_cpu()` reads it from `app-settings.json`, and the WinUI "CPU only" choice moves Describe Files and Chat (llama.cpp and the in-process VLM) to the CPU. It was never in the IPC schema or the Swift app; GTK only preserves it as an unknown key (its test uses it as the example). Nothing removed. The WinUI allow-list still accepts the old provider names on purpose so saved files round-trip.
  - Metal `gpu_seconds` (removing it means removing the command-buffer timing it reads); `KvCache::is_empty`, `Sequence::is_empty` and `BoundedReader::is_empty` (clippy's `len_without_is_empty`); test-used items (`Pcm::frames`, mp3 `decode_packet`, VP8 `Decoder::decode`, the Matroska muxer, `vulkan_device`); `NEW_4X4` (names the fourth VP8 split mode).
  - No agent branch has commits on fileid-llm or fileid-video beyond `agent/integrate-16`. The `llm6-gemma3` worktree has 9-day-old uncommitted edits in `vision/image.rs` and `vision/siglip.rs`; they do not touch `SiglipConfig::tokens`.
- **Digest-locked files** (refreshed; each change only deletes code or edits a comment, adding no URL, socket, HTTP client or process launch): `shared/crates/fileid-rt/src/process.rs` and `CLIPTokenizer.swift` in `check_runtime_egress.py`; `platforms/apple/scripts/iterate.sh` in `check_bootstrap_supply_chain.py` and its test.
- **Size.** Stripped release `FileIDEngine` (remap config, Apple Silicon) 13,539,184 → 13,539,184 B: none of the removed code was linked.
- **Checks.** Engine fmt, clippy (plain and `apple-adapters`, CI flags), `cargo test --all-targets` (2,245 passed), `cargo check --features own-llm` (one unused-import warning in `models/own_llm.rs`, already on the base); CLI and TUI fmt, clippy, build; GTK app `cargo check --all-targets`; fileid-rt, fileid-llm (plain and `metal`) and fileid-video fmt, clippy `-D warnings` and tests; fileid-image check; `swift build --target FileIDShared`; `real_data_validation.py --help`; `test_check_runtime_egress` and `test_check_bootstrap_supply_chain`; all AGENT_RULES gates plus `check_release_licence_scope.py` and `check_app_command_coverage.py`; privacy scan of the stripped engine. Two fileid-video tests (`vp8_inter`, `vp8_pixels`) hit the reader's wall-clock deadline in debug builds at load 28–36; they fail the same way on the base and pass in release.
## 2026-12-11 — People and Organize Folders no longer depend on scan finish order (`agent/order-2`)
- **Cause.** File and face ids follow the order a scan finishes files. Face clustering read faces by id, pass 2 moves centroids face by face, and representative, merge and person-numbering ties fell to the lower id. The Organize planner read files by id, and its greedy clustering, folder numbering and "name (2).jpg" suffixes follow input order.
- **People.** `run_portable` sorts faces by (path, box, id) and runs every grouping stage on each face's rank in that order, then restores real ids before writing; `face_clustering_mac` sorts its rows and snapshots the same way and orders protected-partition members by dense index. A person whose representative is gone gets the best face, then path, box, id (`person_counts::REPRESENTATIVE_FALLBACK`, shared by the scan writer, the mac path and revert-merge). `GROUPING_RULES` is `grouping-rules-3`, so libraries regroup once.
- **Organize.** The engine loads plan files by id and sorts them by path bytes in memory (`into_path_order`); the large-library spool outputs by source path; the respect stage orders loose files by path. The CLI (streams chunks) and TUI (caps rows) read `PLAN_FILES_BY_PATH_SQL`.
- **Proof.** Unit tests feed the same faces or files with ids forward, reversed and 8 seeded shuffles (portable and mac face grouping, in-memory and large-library plans) and require identical output; all four fail on base. Ten scans of a 450-file Adlon copy (492 faces, 9 people) at decode threads 1–16 and default: base gave 10 different people dumps (6 person-id layouts, 2 representatives, 10 centroid sets) and 10 different plans; branch gave one of each. Membership and moves (ignoring suffixes) equal base. People eval: identical scores (B3F1 0.540, merges queue 5/14). Naming every person on a base-built catalog and regrouping with the branch kept all 9 ids and face sets.
- **Cost.** Alternating pairs on synthetic catalogs built from the scan: 45,000 files / 49,200 faces, 10 pairs, load 2.8–3.4: clustering 3,925 → 3,828 ms, plan 803 → 778 ms (lower 10/10 and 8/10); 18,000 files, 12 pairs, load 3.4–5.4: 893 → 871 ms and 323.5 → 320.8 ms. Stripped engine 13,566,128 → 13,566,176 B.
- **Checks.** Engine fmt, clippy (plain, `apple-adapters`, `x86_64-apple-darwin`; CI flags), `cargo test --all-targets` (2,252 passed); CLI and TUI fmt, clippy (host and x86_64), tests; AGENT_RULES gates. Digests refreshed: `commands/restructure.rs` (path-order call, spool ORDER BY, test module) and `commands/trash.rs` (test schema only); no URL, socket, HTTP client or process launch added.

## 2026-12-11 — Related-take grouping no longer depends on scan finish order (`agent/take-order`)
- **Cause.** `take_grouping` read files `ORDER BY f.id`, kept the lowest id per content hash and sorted each capture session by time then id; `cluster` is greedy and anchors each group on its first member. File ids follow the order files finish scanning, so files with one capture time (RAW+JPEG pairs, folders copied without EXIF, duplicate copies) changed order between scans, and with it anchors, members and stored similarity.
- **Change.** Sessions sort by capture time, then path, then id (paths are unique, so id never decides); the content dedup keeps the earliest, then first-by-path copy. Same bug fixed where it was cheap: `catalog_take_suggestions` (Find related tries) and `catalog_take_auto` (auto take groups: query order, kept copy, shot primary and shot order) break ties on path; the Cleanup duplicate keeper breaks its last tie on path; look-alike anchors break count ties on the hash value instead of the smallest id. Face clustering and Organize Folders have the same dependence and are left in `NEXT.md`.
- **Proof.** New unit test inserts 12 files (tied times, a duplicate pair, same-name files from two cameras, RAW+JPEG) with ids in forward, reversed and 8 seeded-shuffle orders and requires identical proposals and shot primaries; it fails on base. Look-alike anchors and the duplicate keeper have their own id-swap tests.
- **Scans** (447-file copy of Adlon folders: the 289-file mixed set plus 140 burst JPEGs and 18 ARWs of a baseball game; CLIP only; scratch model copies; `FILEID_DECODE_THREADS` 1–16 and default, load 5–67): base gave 2 different `take_proposals` dumps in 13 scans (4 and 9; the RAW+JPEG burst's similarity 0.9695 or 0.9709 by which file anchored); branch gave 1 dump in 12 scans. Against base: 28 groups and 194 files against 27 and 193. Two differences, both order artifacts: the burst group's similarity is always 0.9709 (the JPEG anchors), and a folder of 24 files with one shared timestamp now anchors on the first path, so its 8-file group became 7 + 2 files.
- **Cost.** Full regroup of a 75,200-file synthetic catalog (the scan's catalog copied 200 times), 15 alternating reps each, load 4–9: median 2,410 ms base, 2,359 ms branch. Stripped engine 13,555,688 B both (`__text` −384 B).
- **Checks.** Engine fmt, clippy (plain and `apple-adapters`, CI flags), `cargo test --all-targets`; AGENT_RULES gates. No digest-locked file touched.

## 2026-12-11 — Cleanup pass: dead public API removed, stale doc references fixed, nothing else changed (`agent/cleanup-2`)

- **How dead code was found.** A scratch copy of the engine with every `pub` item made `pub(crate)` (entry points kept), checked on macOS plain and `apple-adapters`, lib and `cfg(test)`; each flagged item was then searched for in the CLI, TUI, GTK app, `shared/bench`, the engine's tests, benches and examples, and under Windows/Linux `cfg`s. The shared crates had the same treatment, downgrading only items no other file names.
- **Removed.** Engine: `TwinRegistry::len/is_empty`, `util::sync::Condvar::notify_one`, the never-read `Trained.validation`, an orphaned blake3 comment in `Cargo.toml`. fileid-rt: 16 unused tokio-shaped methods (`into_std`, `shutdown_background`, `blocking_lock`, watch/mpsc `same_channel`, `max_capacity`, `num_permits`, `is_elapsed`, `Interval::period`, …). fileid-sqlite: `flush_prepared_statement_cache`, `get_unwrap`, `get_ref_unwrap`, `as_*_or_null`. fileid-json: `to_writer_pretty`, `Value::is_boolean/is_array/as_null`. fileid-nn: `onnx::parse_model_file`. fileid-zip tests: an unused-import workaround.
- **Docs.** Current docs that still said ONNX models run on tract (SHIP, TEST, PRIVACY, ARCHITECTURE, LICENSES, the Windows CLAUDE.md, the IPC README), that rusqlite stays third party (OWNED-STACK), or that pointed at deleted Swift engine sources (ARCHITECTURE, CHAT, RESTRUCTURE, BUGS) or a nonexistent `shell/trash_linux.rs` (Linux CLAUDE.md) now match the tree. Log entries were not touched.
- **Checked and kept.** No tracked sync-conflict copies or OS junk: the three `* 1.svg`/`* 2.svg` files in `FileID.icon` are Icon Composer layers named in `icon.json`. Scripts with no reference outside the logs (`audit_onhw.ps1`, `perf_bench.ps1`, `enable-crash-dumps.ps1`, the `stage-real-data-sandbox.ps1` harness, `e2e/crash_safety.py`, `test_benchmark_catalog_search.py`) still match the engine and are kept as on-hardware or manual harnesses. Every `[features]` entry and dev-dependency is used.
- **Left on purpose.** `util::read_only::require_writable_under` is test-only since 44bd80fd4, but its test is the only coverage of the dangling-symlink refusal in `resolved()`. Test-only helpers (`Tagger::new`, `identity_clustering::cluster`, `would_enable`, …) stay. fileid-llm and fileid-video unused accessors stay (active lanes). Digest-locked files were not edited (fileid-rt `process.rs` has three unused methods; `iterate.sh` and `CLIPTokenizer.swift` comments name scripts that are not in the repo). `real_data_validation.py` still carries an `--ort-dylib-path` option and the WinUI/GTK settings a `gpuExecutionProviderOverride` key; neither app builds here.
- **Size.** Stripped release `FileIDEngine` (remap config, Apple Silicon) 13,566,112 → 13,566,112 B: the removed code was never linked.
- **Checks.** Engine fmt, clippy (plain and `apple-adapters`, CI flags), `cargo test --all-targets` (2,238 passed); CLI and TUI fmt, clippy, build; fileid-rt, fileid-sqlite, fileid-json, fileid-nn, fileid-zip fmt, clippy `-D warnings` and tests; all AGENT_RULES gates plus `check_release_licence_scope.py`, `check_app_command_coverage.py`, `gen_third_party_notices.py --check`; privacy scan of the stripped engine.
## 2026-12-11 — PNG full decode faster than before hash-only-more for every type; 16-bit −13% instructions, palette −73% (`agent/png16`)

- **Follow-up against main (`a74947eee`, which contains hash-only-more).** The branch was rebased onto main. Frames had used the whole inflate buffer, which left the RGBA8 group decode peak 15 MB above main. 8-bit frames now go back to main's layout: each whole row is appended to an exactly sized frame and unfiltered there.
  - Engine scan **with models** of a scratch copy of Adlon `Family Media/Photos/2023/Screenshots` (203 RGBA8 PNGs). `scan3.py` `phys_footprint` peak; 6 alternating rounds; load 26–87; medians:

    | engine | peak MB | wall s | user s | sys s |
    |---|---:|---:|---:|---:|
    | main | 2,669 | 125.4 | 509.6 | 10.5 |
    | branch, frames in the inflate buffer | 2,687 | 128.5 | 512.5 | 12.0 |
    | branch, frames copied out (shipped) | 2,706 | 122.6 | 509.0 | 11.4 |

    These differences are noise. The peak of a single engine ranged over 300 MB (main 2,634–2,945), from model arenas and timing. No variant beats main on all four, and none is reliably worse.
  - The decode harness on the same files and on the Adlon groups settles it (5 alternating rounds, load 40–69, medians; main / in-buffer / copied out):

    | | main | in buffer | copied out |
    |---|---:|---:|---:|
    | 979 RGBA8: instructions / cycles | 30.61G / 13.76G | 27.81G / 11.94G | 27.42G / 11.89G |
    | — peak | 467.8 MB | 482.9 | 468.0 |
    | 305 RGB8: instructions / cycles | 14.48G / 5.74G | 14.52G / 5.70G | 14.45G / 5.71G |
    | — peak | 478.6 MB | 476.8 | 479.2 |
    | 203 scan files ×3: instructions / cycles / peak | 15.21G / 6.48G / 139.9 MB | 13.96G / 5.79G / 137.7 | 13.54G / 5.81G / 138.6 |

    RGB8 peaks move ±2 MB between rounds. Frames are byte-identical for all three on the 1,284 group files, the 203 scan files and the 796 synthetic files. The sampled hash-only path is unchanged. Stripped engine: 13,539,176 B (main 13,539,184).

- **Cause.** The 16-bit regression was not the row copy. `unfilter`'s generic Sub/Average/Paeth loops (bpp 1, 2, 6, 8) compiled to scalar code with a bounds check per byte, and the exact code depended on where LTO inlined it. The new call site made bpp 6 and 8 worse than in the old build. Measured by phase on one 16-bit RGB file (30 decodes): unfilter alone took 2.46G of 4.32G instructions.
- **Changes** (`shared/crates/fileid-image/src/png.rs`, `shared/crates/fileid-zip/src/{lib,inflate}.rs`).
  - One generic `by_pixel::<N>` for N = 1, 2, 3, 4, 6, 8 replaces the per-bpp code and the SWAR helpers. Each byte is stored as it is made, which gave the fewest instructions for every N.
  - `fileid_zip::inflate_with` replaces `inflate_to`. The sink may rewrite output the decoder no longer reads and says how much it still needs. Rows are unfiltered in place in the inflate buffer, so there is no copy into a row buffer. Sliding images hold the 32 KiB window plus two rows. Frames (8-bit grey/RGB(A), not interlaced) were first unfiltered in one whole-stream buffer. The follow-up above returned them to main's copy-out layout.
  - `Inflater::run` is `#[inline(never)]`. Inlined into `inflate_with` and its sink, decoding ran 14% more instructions. Whole-buffer `inflate` also gains (1.32 → 1.20G on one stream). Archive reads are unchanged: `run` was already out of line there.
  - 8-bit palette rows expand by whole pixels. The old per-pixel copy of variable length was a `memcpy` call per pixel.
- **Measured** (M1 Pro; release harness with fat LTO over Adlon copies; 5 alternating rounds, load 3.2–10.4; medians; old = `0bdc4fed2`, base = `f5d6eaccc`):

  | | old | base | branch |
  |---|---:|---:|---:|
  | 117 16-bit PNGs: instructions / cycles | 14.89G / 5.84G | 14.23G / 5.78G | 12.98G / 5.47G |
  | — wall / user / peak | 1.86 s / 1.79 s / 150 MB | 1.85 / 1.79 / 129 | 1.74 / 1.68 / 128 |
  | 305 8-bit RGB: instructions / cycles / wall | 15.47G / 5.61G / 1.77 s | 14.46G / 5.57G / 1.79 | 14.51G / 5.57G / 1.77 |
  | 979 8-bit RGBA: instructions / cycles / wall | 32.56G / 13.52G / 4.23 s | 30.46G / 13.30G / 4.16 | 27.74G / 11.61G / 3.62 |
  | 13 palette ×5: instructions / cycles / wall | 2.38G / 0.62G / 0.19 s | 2.39G / 0.62G / 0.19 | 0.64G / 0.15G / 0.04 |
  | 2 interlaced ×50: instructions / cycles | 1.37G / 0.37G | 0.84G / 0.25G | 0.82G / 0.24G |

  - The branch has fewer instructions and cycles than old in 5 of 5 rounds for every group and for each of 16 synthetic 640×480 types (grey 1/4/8/16-bit, grey+alpha 8/16, 16-bit RGB with tRNS, palette 4/8-bit, Adam7 RGB/RGBA/grey/palette; 20 decodes each): −5% (8-bit grey with tRNS) to −60% (palette with tRNS).
  - Per file (1,300 frame-path files, one decode in a fresh process): peak equal to old, within one or two 16 KiB pages (base was +304 KB median, from its 288 KiB window). Group peaks follow malloc's cache: 8-bit RGB 473.7 vs 473.6 MB, RGBA 480.6 vs 480.6 (base 477.2 and 465.6).
  - Hash-only sampled path, base → branch: 16-bit 12.81 → 11.55G instructions, RGBA 30.43 → 26.10G, RGB 14.30 → 13.92G. Cycles and wall are lower in 5/5 rounds, and peak is equal.
  - Stripped engine 13,539,192 → 13,539,184 B (`__text` +896 B, inside the page).
- **Same results.** New frames are byte-identical to the old decoder on all 1,461 Adlon PNG copies (45 non-PNGs are refused alike) and 796 synthetic files covering every colour type, bit depth, tRNS and Adam7. 15,300 mutated files give the same frame or the same error as old. Sampled outputs are identical to base's for all of them.
- **Checks.** fileid-image and fileid-zip tests (release and debug), clippy, fmt; engine clippy (plain, `apple-adapters`), fmt, `cargo test --all-targets` (2,245 passed, 31 ignored); release gates; privacy scan of the stripped engine.

## 2026-12-11 — PNG and HEIC in hash-only scans: phone-folder peak −58%, wall −29% (`agent/hash-only-more`)

- **Changes.**
  - `fileid_zip::inflate_to` inflates through a 288 KiB window and hands each piece of output to a callback.
  - `fileid_image::decode_png_samples` streams the PNG two rows at a time and keeps only the requested pixels. It accepts and refuses exactly what `decode` does, with the same errors.
  - `png::decode` streams too, through the same row loop. Rows of 8-bit grey/RGB(A) images that are not interlaced are unfiltered in place in the frame, so the inflated stream is never held whole.
  - HEIC on macOS: the worker takes a grid request (bit 31 of the path length) and replies with the 72 sampled pixels. ImageIO draws each sampled row into a one-row context, cleared to zeros first, because a drawing blends with what is underneath. That blending showed up as a different hash on one alpha HEIC until rows were cleared.
  - `decode_image_phash_with` now returns a hash and an empty frame for an upright PNG and, on macOS, a HEIC.
  - `shell::ocr::READS_PIXELS` is false on macOS and Linux, where `recognize` is a stub. `ocr_gate` no longer forces whole-frame decodes of screenshots there.
- **Measured** (M1 Pro; isolated scans of Adlon copies, no models; alternating pairs; `phys_footprint` peak includes HEIC workers):

  | | base (main 0bdc4fed2) | branch |
  |---|---:|---:|
  | phone folder (765 files: 477 HEIC, 230 PNG), 7 pairs (load 2.6–12.7): peak, median | 1,898 MB | 802 MB (lower 7/7) |
  | — engine-only peak, median | 876 MB | 232 MB (lower 7/7) |
  | — wall, median | 57.06 s | 40.67 s (lower 7/7) |
  | — user CPU, median | 3.31 s | 2.47 s (lower 6/7; +0.21 s in one, worse) |
  | — system CPU, median | 5.63 s | 1.02 s (lower 7/7) |
  | ARW folder (723 files), 7 pairs (load 3.7–12.7): peak, median | 162 MB | 162 MB (lower 3/7, higher 4/7 by 3–26 MB) |
  | — wall / user / system, median | 3.01 / 26.94 / 0.76 s | 2.98 / 26.93 / 0.77 s (noise both ways) |
  | Engine, stripped | 14,167,256 B | 14,167,256 B (`__text` +1,984 B, inside the page slack) |

  The ARW folder decodes only JPEGs, which this branch does not touch.
- **Full PNG decode** (no scan path without models uses it now). Measured with an old/new harness, 3 runs each:
  - 230 phone PNGs: wall and user equal; instructions 16.55G against 16.57–16.60G.
  - 13 palette PNGs: wall and user equal; instructions +0.6%.
  - 117 16-bit PNGs: wall 1.90 s for both. Peak is 116 MB against 147 MB, but instructions are +3.4% (16.76G against 16.21G) and user CPU is +0.01 s (worse). The cost is the copy from the inflate window into the row, which the whole-buffer inflate avoided.
- **Same results.**
  - All 1,461 Adlon PNGs and 313 synthetic variants (interlaced, palette, 1–16-bit grey, tRNS, 16-bit alpha): new frames are equal to the old decoder's, and the samples are equal to the frame's pixels.
  - Fuzzing (about 11,000 mutated files): every file is accepted or refused alike, with the same error. The exception is a broken signature, which the engine never sends to the PNG decoder.
  - All 3,456 Adlon HEICs: the worker's grid is equal to its frame's pixels at the grid.
  - Catalog dumps are identical for the phone folder, all PNGs, all HEICs (3,452 hashes) and every benchmark scan.
- **Not done.** RAW preview reads already reserve a power-of-two size class and touch only the preview's length. Sizing them exactly would leave blocks of every size in malloc's large cache, which is what `read_head` avoids. A per-worker buffer would hold the same 8 MiB a worker and save only the zero-fill. Neither lowers the peak, and there was no `__TEXT` room for the code.
## 2026-12-11 — Scan with models: a worker frees its frame once the faces are done, peak footprint −167 MB, outputs identical (`agent/model-frames`)

- **Where the frames were** (scratch build counting frame bytes per stage every 50 ms, plain engine, 289-file Adlon copy, every fileid-nn model, load about 60). At the scan's eight highest footprint samples the read-ahead budget held 472–507 MB of frames. Of those, 4–6 workers held 81–121 MB past the face stage, waiting for the CLIP batch or a RAM++ session; 2–4 workers held 36–81 MB waiting for the face stage; the other 300–350 MB was queued or being decoded. Only the faces need the whole frame after the decoder: YuNet's 640 input, and the SFace crops, which are cut at the detected landmarks. CLIP (224) and RAM++ (384) read it only to resize, and the inline OCR reads it only on Windows (`shell::ocr` returns empty text elsewhere).
- **Change** (`pipeline/tagging.rs`, `models/ram_plus.rs`). Right after the face stage a worker cuts the CLIP 224 input and RAM++'s 384 input (`RamPlusTagger::checked_input`; the ImageNet normalization, `tensor_of_input`, still runs just before the RAM++ permit) and drops the frame, except on Windows for an image whose OCR may still run. The predecode reservation is kept until the file is done, so the decoders are admitted exactly as before.
- **Measured** (M1 Pro, `phys_footprint` from `time -l`, alternating pairs, base `origin/main` f7b27aa47):

  | 18 pairs, load 4–18 | base | branch |
  |---|---:|---:|
  | Peak footprint, median | 3,647 MB | 3,481 MB (lower 17/18) |
  | Peak incl. HEIC workers, median | 3,991 MB | 3,826 MB (lower 16/18) |
  | Wall, median | 65.1 s | 64.8 s (lower 13/18) |
  | User CPU, median | 542.2 s | 541.4 s (lower 10/18) |
  | System CPU, median | 8.4 s | 8.3 s (lower 10/18) |
  | Instructions retired, median | 2,182.6 G | 2,182.1 G (lower 12/18) |
  | Engine, stripped | 13,555,696 B | 13,555,688 B (−8 B) |

  Under load 17–117 (16 more pairs while other agents ran) the peak was again lower (3,481 → 3,269 MB, 13/16), but user CPU was higher in 10 of 16 (median 539.0 → 546.0 s) and wall higher by median (121.4 → 127.7 s, though lower in 10/16). Instructions were not recorded in those runs; at load 4–18 they are equal or lower, so the difference is read as contention noise, not more work.
- **Same results.** Catalog dumps (every table, ids mapped to paths, vectors hashed) of all 84 scans are identical outside `take_proposals`. `take_proposals` differed in 1 of 34 base scans and 5 of 34 branch scans (14–16 groups over the same 97 files): take grouping clusters greedily in file-id order, and file ids follow the order files finish, so it varies with timing (`NEXT.md`).
- **Measured and dropped.** (b) Also releasing the frame's reservation and lowering the CPU-RAM++ read-ahead to 384 MB (8 pairs, load 14–117): peak −268 MB, wall lower 5/8, but user CPU higher in 6/8. (c) Cutting RAM++'s input before the face wait instead of after it (8 pairs, load 4–16): peak lower in only 5/8, user CPU higher in 6/8.
- **Checks.** Engine fmt; clippy plain and `--features apple-adapters` with the CI flags; `cargo test --all-targets` (2,238 + 4 + 2 passed, 29 ignored); all nine AGENT_RULES gates (privacy scan on the stripped engine with `--allow-build-paths`, built without the remap). No digest-locked file changed.
- **Not traced:** the Mac app's `fileidd` (Apple adapters: frames are CGImages in `tagging_mac.rs`), and Windows, where an image keeps its frame for the OCR.

## 2026-12-11 — Engine binary 628 KB smaller from shared async and blocking scaffolding, no measured slowdown (`agent/size-audit-2`)

- **Where the code was.** Unstripped release `FileIDEngine` (same build as shipped: engine directory, `remap-paths.sh` config), `nm -n` gaps, v0 names demangled with `c++filt`, grouped by function with generic arguments stripped. The largest duplicated families: `fileid-rt`'s per-future `TaskCell::run`/`cancel`/`abort`/waker code (64 copies, about 1.5 KB of scheduler each around the inlined poll) and `store` per output type (67); `spawn_blocking`'s job closure per closure type (151 shims, catch_unwind and context entry each); the gate-and-panic wrapper around every mutation (22 copies) and guarded handler (12); `ScanSession::run` and `analyze_file_scoped` compiled twice each (about 40 KB a copy); the whole `CommandPayload` encoder (38 KB) kept alive by one retry line. Details in `DECISIONS.md`.
- **Changes** (stripped bytes, system `strip`, default features, Apple Silicon, each on top of the one before):

  | Change | Stripped engine | Δ |
  |---|---:|---:|
  | base (`origin/main` 0bdc4fed2) | 14,167,248 | |
  | `fileid-rt` tasks generic over their output only (boxed `dyn Future`); blocking jobs share one runner | 13,968,928 | −198,320 |
  | one `ScanSession::run` (shared no-op phase callback) and one deep-analyze path (`dyn FnMut` token callback) | 13,869,728 | −99,200 |
  | mutations and guarded handlers share one compiled wrapper; the timed-out-files retry builds its line as a tree, so no `CommandPayload` encoder | 13,704,480 | −165,248 |
  | blocking closures boxed once, jobs generic over their output only | 13,605,168 | −99,312 |
  | one restructure apply loop (`dyn Iterator`), one `download_simple` (`dyn FnMut` progress), dispatcher preludes compiled once | 13,539,184 | −65,984 |
  | **total** | **13,539,184** | **−628,064 (−4.4%)** |

  `__text` 10,993,656 → 10,447,160 B, `__gcc_except_tab` 446,772 → 386,676 B, drop glue 643 → 579 KB.
- **Speed** (M1 Pro, load 3.7–6.7 from other agents, base vs branch, alternating):
  - Isolated scan of 281 Adlon files copied to scratch (JPEG, HEIC, PNG, ARW, PDF, Office, audio, video; no models), 10 pairs: wall 2.82 vs 2.76 s (branch faster in 8/10), user CPU 4.08 vs 4.08 s (≤ in 8/10), system 0.45 vs 0.45 s (≤ in 6/10), peak RSS 567 vs 570 MB median (≤ in 6/10; ranges 546–636 vs 540–592 MB, within noise).
  - Startup to `ready`, 15 runs each in both orders: 23.5/23.5 ms vs 23.5/23.6 ms median.
  - IPC round trips on the scanned catalog, 40 engine runs × 60 rounds each, per-run medians: `healthCheck` 0.028 vs 0.028 ms (≤ in 23/40), `listRoots` 0.381 vs 0.384 ms (≤ in 22/40), catalog `search` 3.661 vs 3.642 ms (≤ in 31/40), `applyTags` (a gated mutation) 0.219 vs 0.216 ms (≤ in 26/40).
- **Same results.** Catalog dumps of all 20 scans are byte-identical.
- **Not taken.** `opt-level = "s"` for `rustls` and `rustls-webpki`: −82 KB, but a loopback HTTPS download through `fileid-http` was 2–5% slower (2,151–2,208 vs 2,257–2,274 MiB/s, 3 pairs).
- **Checks.** Engine clippy (plain, `apple-adapters`), fmt, `cargo test --all-targets` (2,238 passed; one source-contract test follows the deep-analyze guard into the boxed arm); `fileid-rt` and `fileid-http` tests and clippy; CLI and TUI build, clippy and fmt; release gates; privacy scan of the stripped engine; conformance against the stripped engine (127 pass, 38 skip). Reviewed digests refreshed for `server.rs`, `downloader.rs` and `restructure_apply.rs` (no URL, socket, HTTP client or process launch added).

## 2026-12-11 — fileid-nn plans each shape's buffers: scan peak footprint −7%, RAM++ session −118 MB, outputs identical (`agent/nn-arena`)

- **Changes** (`shared/crates/fileid-nn`: new `src/arena.rs`; `ops/mod.rs`, `ops/nn.rs`, `plan.rs`, `gemm/mod.rs`, `graph.rs`, `lib.rs`).
  - **Buffer layout per plan.** When a plan is built, `Op::buffers` says where each step's output buffer comes from. That gives every buffer a lifetime interval, and `Layout::plan` packs the intervals longest first into slots shared by buffers never alive at once. A buffer takes the free slot let go of most recently.
  - **Session buffers.** A session keeps one buffer per slot and reuses it without clearing. The free list is gone. A run that leaves the layout makes its plan allocate from then on; no model did.
  - **Scratch.** The packing scratch of `Linear` and `Conv` is one buffer per session, and `gemm_a_in` packs `A` in 32 MB bands of rows.
  - **Slots over 1 MiB are allocated one float past 2 MiB on macOS.** This fixed a BGE slowdown at 4×64 and 8 threads (see below).
  - **Smaller code.** The profile report and `report_weights` use lists, not BTreeMap/HashMap.
- **Scan** (plain engine, 289-file Adlon copy, every fileid-nn model; 12 alternating pairs, load 1.7–15; base `286306d31`):

  | | base | branch |
  |---|---:|---:|
  | Peak footprint, median | 4,315 MB | 4,033 MB (lower 12/12) |
  | Wall, median | 63.2 s | 63.4 s (lower 6/12) |
  | User CPU, median | 541.1 s | 540.5 s (lower 9/12) |
  | System CPU, median | 7.7 s | 7.5 s (lower 6/12) |

  Wall and system CPU are even (each lower in 6 of 12 pairs).

  An earlier 5-pair run of the branch before the 2 MiB rule (load 10–16) gave peak 4,411 → 4,196 MB, wall 72.8 → 68.6 s, user 554.2 → 551.7 s, system 9.9 → 8.8 s.
- **Per model** (probe on fixed inputs, 3 alternating rounds, load 2–4, phys_footprint peak):
  - RAM++: 1,184–1,188 → 1,065–1,071 MB, latency equal (T=1 1,055 → 1,048 ms; T=8 326 → 327 ms; 6 more rounds at T=8: 325.3 → 325.0 ms).
  - MobileCLIP ×4: 382 → 370–372 MB.
  - Latency is equal or lower for BGE, CLIP text, face mesh, SFace and YuNet at 1 and 8 threads.
  - MobileCLIP ×4 at 8 threads: the branch probe measured +0.6% (35.1 → 35.3 ms). A second build of the same logic measured 34.8 ms against base 34.9 in the same session, so this is build layout, not the change.
- **BGE 4×64 at 8 threads, settled.** It runs in one of two modes per process, about 15 or 17 ms. Base is in the slow mode too in some processes (6 of 20). Before the fix the branch was slow in 15 of 20 (load 2.6–4.5). In the slow mode the attention scores' in-place `Div` and `Add` ran 4–8× slower. The cause was their 1.5 MB slot being a block in libmalloc's medium regions: at exactly 2 MiB the slot was still slow in 3 of 4 processes, one float more was fast in 4 of 4. Padding slots, sharing them less, or changing the slot choice made no difference below that line. With the fix, 12 alternating rounds (load 2.7–5.0) gave 15.05 → 14.35 ms, faster in 11 of 12, user CPU 7.37 → 7.06 s.
- **Same results.** Every model's outputs are bit-identical to base (BGE, CLIP text, face mesh, MobileCLIP ×1/×4, RAM++, SFace, YuNet). Checked at 1 and 8 threads, with AMX, `FILEID_NN_NO_AMX=1` and `FILEID_NN_SCALAR=1`. Catalog dumps: every model-derived table is identical in all scans. One scan in the 28 of this session differed only in `take_proposals` (14 groups against 15, same 218 files); it is the after-scan take-grouping job, which reads no fileid-nn output directly.
- **Checks.** fileid-nn: 32 + 6 tests pass (release, debug, `FILEID_NN_SCALAR=1`), fmt clean. Clippy with the CI flags reports the same 8 float_cmp hits as base. Engine `cargo test --all-targets` passes (2,237 + 4 + 2; 28 ignored). Engine fmt and clippy pass, plain and `--features apple-adapters`. All nine AGENT_RULES gates pass. Stripped engine 14,150,744 → 14,150,720 B (−24 B).
- **Measured and kept as before.** One RAM++ session: peak −390 MB, but wall +21%, user CPU +5.5%, system +46%. RAM++'s label table is already f16 (the 2026-12-10 entry below said f32; corrected).
## 2026-12-11 — JPEG decoding in scans: hash-only decodes with no models, peak −68%; resizes stop copying frames (`agent/jpeg-buffers`)

- **Where the memory went.** A `MallocStackLogging` snapshot was taken at the peak of the 723-file ARW scan without models (440 MB). It held 9 frame-class blocks of 32 MiB + 16 KiB (302 MB of half-scale previews) and 8 preview-read blocks of 8 MiB (67 MB). Without models, only the perceptual hash reads a frame, and it reads 72 pixels. With models, CLIP and RAM++ each copied the whole frame before resizing it, and the resize kept a full f32 vertical pass.
- **Changes.**
  - `fileid_jpeg::decode_samples` decodes the pixels at given columns and rows of the turned frame with no frame buffer. MCU rows that no sample reads are entropy-decoded only. Row skipping makes the sampled decode 5–17% faster.
  - Once a worker's models read no frames, the engine's predecode asks for the hash only, for files `fileid_jpeg` decodes and `ocr_gate` would not OCR.
  - `fileid_image::resize_pixels` resizes borrowed pixels one row at a time. CLIP and RAM++ inputs use it.
  - The frame decode is unchanged: 117.70G instructions against 117.63–117.83G on the 336-file harness.
- **Measured** (M1 Pro; isolated scans of Adlon copies; `phys_footprint` peak; alternating pairs):

  | | base (`agent/integrate-11` 286306d31) | branch |
  |---|---:|---:|
  | ARW, no models, 8 pairs (load 4–20): peak, median | 489 MB | 155 MB (lower 8/8) |
  | — wall, median | 3.60 s | 2.98 s (lower 7/8; +0.60 s in one) |
  | — user CPU, median | 31.74 s | 26.91 s (lower 8/8) |
  | — system CPU, median | 0.89 s | 0.80 s (lower 8/8) |
  | 289 mixed photos, models, 5 pairs (load 11–28): engine peak, median | 4,176 MB | 3,899 MB (lower 5/5) |
  | — peak incl. HEIC workers, median | 4,455 MB | 4,204 MB (lower 5/5) |
  | — wall, median | 75.7 s | 77.1 s (lower 3/5; +1.6 s and +0.8 s in two, worse) |
  | — user CPU, median | 551.0 s | 548.5 s (lower 3/5; +1.0 s and +1.8 s in two, worse) |
  | — system CPU, median | 10.4 s | 9.9 s (lower 4/5; +0.1 s in one) |
  | Engine, stripped | 14,150,744 B | 14,167,248 B (+16,504 B, worse) |

  With models, the hash-only path does not apply, so only the resize change acts. The mixed-corpus wall and CPU differences are within the noise of a machine at load 11–28. The same resize work, measured alone (8 resizes of 2–12 MP to 224 and 384), took 69–72 ms at 182 MB peak before and 57–60 ms at 106 MB after, with identical output.
- **Same results.**
  - Frames from 336 real JPEGs (progressive included, all scales and orientations) hash-identical to base.
  - 13,400 sample grids equal to the frame's pixels.
  - 1,276 Adlon files: hash-only and whole-frame hashes equal (1,232 hash-only, 44 whole frame).
  - Catalog dumps identical in every scan: 16 ARW and 10 mixed.
- **Stripped size.** The growth is one 16 KiB `__TEXT` page (`__text` +13,056 B), nearly all of it the sampled decode and its engine plumbing. Base had 5,982 B of page slack.
- **Not done:** the frames themselves while models run, the 8 MiB preview reads, and hash-only decoding of HEIC and PNG.
## 2026-12-11 — fileid-http: a finished read-ahead body returns its connection before reporting the end

Main's Linux CI failed `sequential_requests_share_one_connection` (2 connections for 4 requests) after `agent/http-stream` merged. The read-ahead thread recorded the end of a body and woke the caller before it put the connection back in the pool, so a request sent at once could find the pool empty and dial again. On macOS a 2-byte body arrives with the head and never starts the read-ahead thread, which is why it passed there. The thread now disarms the abort, returns the connection and only then reports the end. New test `sequential_read_ahead_bodies_share_one_connection` (32 sequential 1 MiB bodies, one connection): under load it failed 21 of 300 runs on the old code and 0 of 300 with the fix. fileid-http 71 tests pass; gates pass; no digest-locked file changed.

## 2026-12-10 — Scan with models: peak footprint −15%, wall −4%, CPU −3% (`agent/model-footprint`)

- **Where the GB went** (plain engine, isolated scan of a 289-file Adlon copy with every fileid-nn model installed; `heap`/`malloc_history` with MallocStackLogging 45 s in, 4.0 GB footprint). Weights are loaded once per model and shared by every session (`inference.rs` compiled-model cache), not copied per worker and not widened: RAM++ keeps its f16 weights half (627 MB packed + a 228 MB f16 label table), MobileCLIP 341 MB, CLIP text 152 MB + 96 MB of constants, BGE 54 MB. The rest: per-thread GEMM packing scratch grown to the largest product and kept by every pool thread (552 MB in 20 blocks), decoded frames waiting for RAM++ (the 768 MB read-ahead was always full), JPEG decoder buffers (477 MB, `fileid-jpeg`, not touched), HEIC worker replies (209 MB), and about 1.1 GB of freed blocks in malloc's large cache, mostly fileid-nn: every RAM++ run allocated and freed 680 blocks (2.2 GB), and loading a model held each weight unpacked next to its panels.
- **Changes.** `fileid-nn`: an operator's owned inputs it did not reuse go back to the session's buffer pool (RAM++ per run: 680 → 3 large allocations, outputs identical); `Slice` no longer clones its data input to compute bounds; a `Linear` product packs its activations into a session buffer instead of a per-thread one; weights of 1 MiB or more are left on disk at parse and packed a 256 Ki-element block at a time straight from the file. Load footprint (single model, `MallocLargeCache` on): RAM++ 1,222 → 920 MB, MobileCLIP 642 → 361, CLIP text 363 → 249; load time 0.19–0.41 → 0.07–0.28 s. Engine: once RAM++ runs on fileid-nn the scan's read-ahead budget drops from 768 to 512 MB.
- **Measured** (M1 Pro, 5 alternating pairs, load 2–13; engine `phys_footprint` peak from `time -l`, tree = engine plus HEIC workers sampled every 50 ms):

  | | base (`agent/integrate-11` 8cf2a155) | branch |
  |---|---:|---:|
  | Peak footprint, median | 4,928 MB | 4,181 MB (lower 5/5) |
  | Peak footprint incl. workers, median | 5,150 MB | 4,465 MB (lower 5/5) |
  | Wall, median | 67.8 s | 64.8 s (lower 5/5) |
  | User CPU, median | 562.1 s | 545.2 s (lower 5/5) |
  | System CPU, median | 11.9 s | 8.1 s (lower 5/5) |
  | Engine, stripped | 14,150,664 B | 14,150,712 B (+48 B, worse) |

  The fileid-nn changes alone (4 pairs, load 12–21): peak 4.71–5.17 → 4.50–4.60 GB, user CPU −8 to −22 s, wall lower in 3 of 4 (+1.1 s in one). Read-ahead sweep on top (2–3 runs each): 768 MB 4.58–4.72 GB / 64.5–70.0 s, 512 MB 3.90–4.06 GB / 64.2–64.3 s, 384 MB 3.50–3.91 GB but 0.3–1.3 s slower, 192 MB 3.4 GB and 4–6 s slower.
- **Same results.** Every model's outputs are bit-identical to base on fixed inputs (MobileCLIP, CLIP text, SFace, YuNet, face mesh, RAM++; 3 runs each). Catalog dumps (every table, ids mapped to paths, vectors hashed): all 18 branch scans identical; base itself gave 3 variants in 13 scans (take proposals), and every branch scan matches the common one.
- **Stripped size.** +48 B, all in `LC_FUNCTION_STARTS` (the new streaming and recycling functions); `__TEXT` grew 7 KB inside its page padding.
- **The app's `fileidd`** (code read, not run): with the Mac adapters, CLIP and RAM++ run on MLX and faces on Vision, so fileid-nn loads only BGE and CLIP text and keeps the 768 MB read-ahead; it gets the smaller CLIP text load. Not traced here.

## 2026-12-10 — TLS pinning escape hatch removed (`agent/drop-tls-hatch`)

- `FILEID_DISABLE_TLS_PINNING` and `fileid-http`'s `TrustRoots::system()` are gone; model downloads trust only the 11 pinned roots, and a client given no roots trusts none (fail closed). Owner decision; `ring` and `rustls` stay.
- `rustls-native-certs` left every product, taking schannel and windows-sys 0.61 (Windows), openssl-probe (Linux), and security-framework, core-foundation and bitflags (macOS). Linked third-party crates for engine, CLI and TUI: 22 → 19 on Windows, 13 → 11 on Linux, 17 → 11 on macOS; GTK 47 → 45. Lockfiles 49 → 40 packages; notices 119 → 109 crates.
- `downloader.rs` digest refreshed in `check_runtime_egress.py`. Windows and WSL gates green (engine 2,201 / 2,237 tests); macOS checked through `cargo tree` only; no live handshake against Hugging Face.

## 2026-12-10 — Win2D and WebView2 out of the Windows app; NuGet lock files enforced in CI (`agent/no-win2d`)

- **Win2D removed.** IridescentBorder is now Microsoft.UI.Composition: eight gradient-stroked shapes (four runs, four quarter arcs) whose stops follow a true sweep of gold → delight → ai → info, turned by one compositor animation every 14 s; pauses while hidden; static gold under Reduce Motion. The old Win2D version drew concentric radial bands, not a sweep; no page uses the control yet. LavaLampBackground was already on Composition and is unchanged.
- **WebView2 DLLs left out.** Two targets in `FileID.App.csproj` keep `Microsoft.Web.WebView2.Core(.Projection).dll` and `WebView2Loader.dll` out of build and publish; the bundle, Store and MSI packaging refuse them and `Microsoft.Graphics.Canvas*`, as they refuse pdfium. x64 self-contained publish: 236 → 231 files, −6.74 MB. The Debug and published app start and open every page with no WebView2 errors.
- **NuGet lock files were never enforced in CI.** `RestoreLockedMode` was conditioned on `ContinuousIntegrationBuild` before that property was set. Fixed; the app, theme, IpcSchema and Sqlite now declare `win-x64;win-arm64` so their lock files hold both sections. Every CI and packaging restore replayed locked with `GITHUB_ACTIONS=true` (x64 and arm64), including a real self-contained ReadyToRun publish, which failed NU1004 before.
- CI mirror: IPC 70, SQLite 34, App 1,099, format clean. Not tested: ARM64 on hardware, MSI/MSIX builds, a live Reduce Motion toggle.

## 2026-12-10 — Windows and Linux apps seen on screen; integration of the hardware pass (`agent/integration`)

First run of WinUI on the Windows dev PC since 2026-11-12 (Ryzen 9 9900X, Windows 11 26300, 180 % scale; .NET SDK 10.0.116 and VS 2022 Build Tools MSBuild 17.14, as in CI) and of GTK under WSL2 Ubuntu 24.04 with Xvfb and DejaVu Sans. Synthetic corpus only (`gen-corpus.ps1`, 5,000 files), isolated state roots, no models installed or downloaded.

- **Measured** (`iterate.ps1 -Corpus <synthetic 5K>`, no models): all assertions pass, 1,414–2,359 files/s, peak RSS 49–58 MB, 0 failed files; all 500 PDFs, 250 TXT and 250 DOCX yield text. The app scanned the same corpus in under 3 s; the engine exited with the app.
- **Fixed, found on this hardware:**
  - PDF pages rendered at the display scale (1843 px for 1024 on a 180 % monitor; `Windows.Data.Pdf` sizes are DIPs). The render now learns the scale from its first page and resamples to the exact size (`shell/pdf_page.rs`).
  - `core.autocrlf` rewrote PDFs, JPEGs, encrypted fixtures and shader digests on checkout (`.gitattributes`); fileid-pdf back to 278/278 on Windows.
  - `fileid-zip` `enclosed_name()` let `a/C:/x` escape the root on Windows (`PathBuf::push` with a drive prefix); a colon past the start is now refused there. The engine's own extractor already refused it.
  - fileid-llm's benchmark CLI did not build on Windows (`getrusage`).
  - The WinUI dev engine lookup climbed a fixed five folders and missed the `win-x64` output folder ("FileID couldn't find its engine binary").
  - A folder left "running" by a killed engine stayed "running" in Settings, the CLI and the TUI; `open_writer` now marks it failed, with its orphaned scan session (the CLI's own sweep to "cancelled" was dropped).
  - `gen-corpus.ps1` crashed in pwsh 7 and wrote PDFs with no font resource and wrong xref offsets.
- **WinUI parity** (`agent/winui-people-parity`): People resolves the Mac's four states (`PeopleContent`/`PeopleHeaderText`); the face-grouping opt-in card never showed, because it reported its state before the page subscribed. The sidebar strip follows `PipelineBlock.swift` ("4 of 4 steps finished" instead of "Scan complete" beside "Step 3 of 5 · Faces"). The app no longer jumps to People or Library when a scan or description run ends (the Mac shows a toast). Chat scan-first ported (`agent/winui-chat-scan-first`).
- **GTK visual pass** (`agent/gtk-visual-pass`): Settings fits beside the sidebar at 800 wide with DejaVu Sans; the window no longer grows past the screen (title bar search 200–360 px, ellipsized activity and step lines, pages scroll sideways in their own area); one focus ring instead of one per ancestor; Organize Folders follows the first scanned folder; even step and count rows; grouped thousands. Five new Xvfb tests in `linux.yml`. "Left out" line on Linux (`agent/recent-scans-left-out`).
- **TUI and CLI** (`agent/tui-cli-polish`): `D` asks before a download, naming the models, size and huggingface.co; the TUI exits with 2 when output is redirected; Alt+letter no longer acts as the letter; UTF-16 and BOM text files decode in the engine and CLI; plus the first round (`\\?\` roots, help and exit codes, drives view, hidden files, quoted paths, error causes, match count).
- **Gates on the merged tree:** Windows engine clippy clean, 2,200 lib tests; CLI 60 + 23; TUI 128 + 2; WinUI IPC 70, SQLite 34, App 1,094, `dotnet format` clean; WSL engine 2,236, CLI 62 + 23, TUI 128 + 2, GTK 365 and 11/11 Xvfb; egress gate exit 0. Shared crates on Windows: pdf 278, zip 25, llm 268, rt 28, http 68, nn 33, image 20, jpeg 17; video 2 failures need ffmpeg fixtures.
- **Reviewed-file changes, owner-approved, digests refreshed in `check_runtime_egress.py`:** WinUI Settings shows the "Left out" line; the TUI accepts characters the Windows console delivers on the Alt key-up (emoji, Alt+Numpad); the no-op `WorkflowAutoTabRouter` is gone from `App.xaml.cs`; the WinUI scan card reads "Scan complete · N files ready to browse" when a scanned library is reopened and "Finishing up · Saving what FileID found" after the files are read, as `PipelineBlock.swift` does; the HEIC doc comment says `sips` matches for 8-bit files only; GTK model rows say "1 file".
- **Not seen:** any model path on Windows, the MSI or setup bundle installed, ARM64, real photo libraries, native Linux desktops.
## 2026-12-10 — Shipped binaries no longer carry the builder's home folder or checkout path (`agent/build-paths`)

- **Problem.** Rust panic locations for crates outside the workspace and the Cargo registry (`/Users/<user>/…/shared/crates/…`, `~/.cargo/registry/src/…`) and MLX's C++ `__FILE__` strings named the builder's user and folders: 213 strings in the stripped engine and in `fileidd`, 26 in `libFileIDAppleKit.dylib`, some in the CLI and TUI.
- **Fix.** `shared/scripts/remap-paths.sh` (sourced by bash) and `remap-paths.ps1` (dot-sourced by PowerShell) build a `cargo --config` value adding `--remap-path-prefix` for home → `~`, rustup → `rustup`, Cargo home → `cargo`, `CARGO_TARGET_DIR` → `target` and the checkout → `fileid`. It is joined with `.cargo/config.toml`'s rustflags, so the Apple Silicon unwind flags and the Windows CPU flags stay in effect. Used by every release build: release.yml and tools-verify.yml (engine, CLI, TUI on all six runners), linux.yml and windows-engine.yml release builds, `assemble_app.sh` (also `-ffile-prefix-map` for MLX's C++, SwiftPM scratch → `swiftpm`), `scripts/build-tools.sh`, `platforms/linux/build/build.sh`, `build-appimage.sh`, `publish-bundle.ps1` (MSI engine), `build.ps1`, `build-all.ps1`, `iterate.ps1`. Panics read `fileid/shared/crates/…:L:C` or `cargo/registry/src/index.crates.io-…/ring-0.17.14/…`.
- **Gate.** `check_binary_privacy.py` now also fails on `/Users/<name>/`, `/home/runner/`, `<drive>:\Users\<name>\`, `.cargo/registry`, `.cargo/git`, `.rustup/toolchains` and this machine's home and checkout, in bytes or UTF-16; every existing scan of a shipped binary runs it. `--allow-build-paths` skips it for debug builds (linux.yml's debug GTK build, `build.sh PROFILE=debug`). 6 new tests. No hit in 800+ Microsoft runtime DLLs from the NuGet cache.
- **Verified here** (macOS, Rust 1.100): plain engine, CLI and TUI release builds, and a full `assemble_app.sh` bundle (`fileidd` with `apple-adapters`, the dylib and the app; SwiftPM offline under a no-network sandbox) all pass the gate with zero path strings; the same builds without the remap fail it. Stripped sizes: engine −16,512 B, CLI −16,512, `fileidd` −16,416, TUI and dylib unchanged (page rounding). Start to `ready` 77.4 vs 77.0 ms. Engine clippy (plain, apple-adapters), `cargo test --all-targets` and fmt clean.
- **Not run here:** `remap-paths.ps1` and the Linux and Windows workflow steps (no PowerShell or Linux box); their CI privacy scans prove them (`NEXT.md`).
- Digest locks refreshed: `assemble_app.sh`, `build-tools.sh`, `platforms/linux/build/build.sh`, `build-appimage.sh`; new `remap-paths.sh`.
## 2026-12-10 — fileid-http single stream re-timed; async body reads no longer hop threads per record (`agent/http-stream`)

- **Live re-measure first** (`shared/bench` `new_http` against `old_http`, reqwest 0.12; `clip-vit-base-patch32` `onnx/vision_model.onnx` at the pinned revision, 351,685,709 B, from the `us.aws.cdn.hf.co` URL; 22 alternating pairs, load 7–51): fileid-http 28.0 MiB/s median against 27.5 (5.4–33.4 against 11.0–34.0). It was ahead in 10 of 22 pairs: median pair −2.1%, mean +5.6%, inside the link's spread. CPU 3.93 against 4.47 s/GiB; RSS 9.3 against 10.7 MB.
- **Cause found on loopback.** The bench's `single` mode reads with the async `Response::chunk()`, which made one blocking-pool hop per call. Over TLS a call returns one record (at most 16 KiB): on the CDN, 29,301 socket reads for 352 MB, averaging 12 KiB. A `sample` of the loopback run showed the process mostly in `psynch_cvwait` and `semaphore_wait`, not in AES or `recvfrom`. The engine's downloader already streams through `chunk_blocking()` on one thread, so app model downloads were never on this path; only the VLM loopback client and the bench used it.
- **Fix** (`fileid-http/src/response.rs`). The first `chunk()` that needs the socket hands the body to one blocking-pool thread that reads up to 256 KiB ahead. Each `chunk()` returns everything that has arrived. A dropped `chunk()` future now loses nothing; dropping the response shuts the socket down; a fully read body still goes back to the pool. Two new tests cover these (69 tests in all).
- **Loopback, 1 GiB over TLS, 8 rounds, load 8–11:**

  | Single stream | before | now | reqwest |
  |---|---:|---:|---:|
  | async `chunk()`, MiB/s | 1,396 | 2,384 (2,246 in a second run) | 912 (902) |
  | CPU s/GiB | 0.67 | 0.48 | 1.22 |
  | peak RSS | 7.5 MB | 7.9 MB | 8.9 MB |
  | engine path (`chunk_blocking`, new `single_blocking` mode), MiB/s | 2,258 | 2,298 | — |

  Four ranges are unchanged: 3,852 against reqwest's 3,890 MiB/s, a tie as before (ahead in 4 of 8). CPU is 0.60 against 0.75 s/GiB and RSS 7.9 against 10.0 MB.
- **Paced loopback** (`bench-server` takes an optional MiB/s rate and sends 64 KiB bursts; 32 MiB/s, 128 MiB, 6 rounds): every client runs at the pace (31.96–31.99 MiB/s). CPU s/GiB: before 3.05, now 2.15, engine path 1.63, reqwest 3.60. RSS: 7.1 / 7.8 / 7.0 / 8.4 MB.
- **Live after the fix** (20 rotating rounds of three arms, `bge-small-en-v1.5` `onnx/model.onnx` at its pinned revision, 133 MB, load 8–24; the download budget did not allow 20 more rounds of the 352 MB file):
  - Async path: 28.3 against 27.6 MiB/s, ahead in 11 of 20, median pair +0.2%.
  - Engine path: 28.4 MiB/s, ahead in 9 of 20, median −0.15%, mean +1.6%.
  - CPU s/GiB: 3.69 (async) and 3.14 (engine) against 5.29.
  - RSS: 10.2 and 9.2 MB against 10.7.
- **Verdict.** On the home link both clients are bound by the connection, and no throughput gap survives 20 pairs in either direction. On the paced link and on loopback fileid-http is equal or ahead, with less CPU and memory. Stripped bench binary: 1,531,664 B (+8 B) against reqwest's 2,757,400.
- **Worse, with numbers.** Peak RSS on the async path rose 0.3–0.9 MB (the 256 KiB read-ahead and its thread). It stays below reqwest: 0.88x on loopback, 0.95x live. A 64 KiB read-ahead cost 11% loopback throughput (2,018 against 2,246 MiB/s) to save 0.24 MB, so 256 KiB stays.
- Gates: fileid-http fmt, clippy and tests (all features); engine fmt, clippy (plain and `apple-adapters`) and `cargo test --all-targets`; `check_runtime_egress.py` and its tests, and the other AGENT_RULES gates. No digest-locked file changed (`conn.rs` and `testing.rs` are untouched).

## 2026-12-10 — Turned JPEGs decode in x-tiles: 90° −17% instructions, 180° −21%, output bit-identical (`agent/jpeg-rotate`)

- **Change** (`shared/crates/fileid-jpeg/src/pipeline.rs`). EXIF-turned and mirrored JPEGs were converted a row at a time and each row placed pixel by pixel. Now each strip is upsampled and converted in tiles up to 384 pixels wide straight from the component rings, and NEON transposes 8×8 and 8×4 blocks into the turned frame. Mirrored rows are reversed 16 pixels at a time, FlipVertical rows go straight to their final row, and frames that tiles fill are no longer cleared first. A tile is never larger than the row buffer it replaces. Strips 1 or 2 rows high (eighth scale, some quarter scales) stay a row at a time, now with NEON lane stores. Upright code is unchanged, and `Pipeline` keeps its old size because a larger one shifted the decoder's hot loop (`DECISIONS.md`).
- **Same output.** 450 Adlon JPEG copies (4:2:0, 4:2:2, 4:4:4, grey, CMYK; orientations 2, 4, 5 and 7 synthesized): 14,400 decodes at full, 1/2, 1/4 and 1/8 scale in all 8 orientations hash identical to the base (the same 2 files fail in both). A new unit test compares every orientation, scale and 10 sampling layouts against the upright rows turned; mutating the tile overlap, the transpose lanes, the 8×4 tables, the reversal or the lane stores makes it fail.
- **Decode** (180 files, harness, 3 alternating runs, load 5–35; G instructions / G cycles, base → branch):

  | | upright | 90° (6) | 270° (8) | 180° (3) | mirror (2) | transpose (5) |
  |---|---|---|---|---|---|---|
  | engine scale | 45.1→44.8 / tie | 61.0→50.3 / 18.7–20.2→16.5–18.0 | 61.0→50.3 / 18.2→15.6–16.2 | 61.0→48.1 / 16.7→15.1 | 61.0→48.1 / 16.7→15.2 | 61.0→50.3 / 18.3→15.8–16.1 |
  | full | 53.9→53.7 / tie | 77.5→61.1 / 23.3–23.9→18.7–19.1 | | | | |
  | 1/2 | 34.9→34.6 / tie | 40.8→36.7 / 13.5→13.0 | | | | |
  | 1/4 | 89.4→89.4 / tie (33.75→33.80) | 93.8→90.4 / tie | | | | |
  | 1/8 | 55.7→55.7 / tie | 56.8→55.9 / tie | | | | |

- **Memory.** Peak heap per decode of the 12 largest files, every orientation and scale: never higher, up to 53 KB lower. phys_footprint of a 33 MP turned decode: lower at every scale. Scan peak footprint is a tie within noise (median 715.5 → 725 MB, lower in 9 of 18 pairs, spread 649–782 MB).
- **Scan** (isolated engine, no models, 450 copies chosen to be mostly turned, 18 alternating pairs, load 13–31): wall median 1.81 → 1.66 s (faster in 15 of 18), instructions 131.7 → 114.6 G, cycles 42.4 → 39.1 G (lower in 18 of 18), user CPU 14.3 → 13.2 s. Catalog rows identical in all 36 scans, apart from the per-run vector-state ids.
- **Size.** Decoder code +7.9 KB; the stripped engine is 16,544 bytes larger (14,349,112 → 14,365,656), because the text segment crosses one more 16 KB page. This is the one metric that is worse.
- **Tests.** fileid-jpeg release, debug and x86_64 (Rosetta); engine clippy (plain and `apple-adapters`), `cargo test --all-targets` and fmt; the repository gates.
## 2026-12-10 — In-house Unicode 17: full NFC and Swift's grapheme clusters, no new dependency (`agent/unicode`)

- **What.** New path crate `shared/crates/fileid-unicode` (no dependencies): NFC (canonical decomposition, ordering, composition, Hangul) and extended grapheme clusters (UAX #29 GB3–GB13 with InCB conjuncts), Unicode 17.0. The engine's `nfc_path_search` (the `path_search` column, planner filename tokens and so invented folder names) uses it instead of the 230 Latin pairs and now returns `Cow`; the reviewed-label check counts clusters and splits words by cluster, as Swift's `text.count` and `Character` split do. `name_sort` keys are unchanged.
- **How the data was derived.** NFC from Python 3.15's `unicodedata` (17.0.0); grapheme classes read off Swift 6.4.2's `String.count` by a checked-in probe, because `unicodedata` has no break properties. Swift departs from UAX #29 17.0 for Kirat Rai vowels and the 14 newer viramas; the tables follow Swift. Generator, probe, oracles and the verifier live in the crate's `tools/`.
- **Verified.** Grapheme counts equal Swift's on every scalar, 1.6 M constructed sequences, the GraphemeBreakTest cases and 189,804 Adlon names (as on disk and NFD); NFC equals Python's everywhere and Foundation's except three Foundation gaps (Hangul LV + trailing jamo, Tibetan U+0F73/75/81 ordering, Todhri), listed in DECISIONS.
- **Measured** (M1 Pro, load 8, 3 rounds): `nfc_path_search` 31 → 12 ns on ASCII paths, ~3.6 µs → ~157 ns on non-ASCII paths; the reviewed-label check is equal or faster on all three label sets (ASCII 173–176 → 168–169 ns, non-ASCII 305–312 → 292–312 ns, short 111–146 → 100–130 ns); `grapheme_count` is 16× faster than unicode-segmentation; stripped engine +17,328 B (+0.10%, worse; tables cut from 21,342 to 18,412 B, but 16 KB segment padding hides it: the full Unicode data).
- **Changed output.** 4 of 195,314 Adlon paths now compose (Greek Η + acute, `=` + long solidus → ≠). Engine tests (2,233), CLI tests, both clippy builds and 127 conformance cases pass. Rows written before keep their old `path_search` until rewritten.
## 2026-12-10 — Organize Folders plans in time linear in the file count, same plans (`agent/plan-scale`)

- **Where the time went.** On generated libraries (`make_synthetic_library.py`, paths moved under a real root) almost all planning time was the non-image pass's nearest-neighbour search: a 773-dimension dense dot product per scored pair, over every pair up to 10,000 files and about 3,000 candidates per file above. Two thirds of each vector was a tag block weighted 0, and the rest held about 15 nonzero entries.
- **Change** (`pipeline/restructure_semantic.rs`, `util/vector_math.rs`): pairs are scored over the candidate's nonzero entries with `dot_sparse`, which adds the same products into the same eight lanes in the same order as `dot`, so every similarity has the same bits (unit test against `dot`). The all-zero tag block is left out in whole lanes (a third less memory per vector, same bits). Up to 10,000 files the search scores only files sharing a token with the file, and falls back to every file when the 12th best of those does not beat the largest similarity time features alone can give (Cauchy-Schwarz bound): the lists equal the dense all-pairs lists (unit test). Above 10,000 files the candidate windows are unchanged.
- **Same plans.** Plan JSON identical move for move at 3,000, 10,000, 20,000, 50,000 and 100,000 files with the respect stage on and with `FILEID_RESTRUCTURE_RESPECT=0` (10 libraries × settings, plus all 30 benchmark runs); conformance `restructure-*` and `swift-written-restructure-apply`: 19 pass.
- **Measured** (release engine, 3 alternating pairs per size, load 10–15, Apple M1 Pro; wall = request to plan event, CPU and peak footprint = whole engine process):

  | Files | Wall before → after | CPU (user+sys) | Peak footprint |
  |---:|---:|---:|---:|
  | 3,000 | 0.203 → 0.159 s | 0.57 → 0.22 s | 30.6 → 25.6 MB |
  | 10,000 | 1.29 → 0.55 s | 6.65 → 1.17 s | 81.0 → 61.2 MB |
  | 20,000 | 2.09 → 1.10 s | 9.71 → 2.40 s | 148 → 115 MB |
  | 50,000 | 6.00 → 2.79 s | 29.6 → 5.8 s | 359 → 276 MB |
  | 100,000 | 15.1 → 5.7 s | 85.4 → 14.3 s | 599 → 456 MB |

  Better in every pair on wall, CPU and footprint. Wall per 1,000 files is now 0.053–0.057 s from 3,000 to 100,000 files (before: 0.068 at 3,000, 0.15 at 100,000). Stripped engine (`strip -x`) 14,359,520 → 14,359,520 B: `__text` grows 1,792 B and stays inside the segment's page padding.
- **Not covered.** The image and document passes (dense CLIP and BGE vectors, HNSW above 5,000 files) are unchanged and untimed here: the generated libraries have no embeddings. The Swift engine was not touched.
## 2026-12-10 — Engine binary 248 KB smaller from sort code, no measured slowdown (`agent/sort-bloat`)

- **Where the sort code was.** Unstripped release `FileIDEngine`, `nm` gaps, v0 names, callers from the disassembly: 823 KB of `core::slice::sort` in 159 instantiations (5–7 KB each), one per element type and comparator. Details in `DECISIONS.md`.
- **Changes** (stripped bytes, system `strip`, default features, Apple Silicon):

  | Build | Stripped engine | Δ | Sort code |
  |---|---:|---:|---:|
  | base (`agent/integrate-10` 2f5630e2) | 14,349,136 | | 823,456 |
  | 46 cold small-list sorts through one shared index sort (`util::sort`), small `BTreeMap`/`BTreeSet` collects replaced, clustering comparators named once and shared across generic callers | 14,134,168 | −214,968 | 601,728 |
  | insertion and counting sorts in `fileid-pdf`, `fileid-nn`, `fileid-video` | 14,101,096 | −33,072 | 570,380 |
  | digest-locked `bulk.rs`, `vlm.rs`, `restructure_apply.rs` left as they were | 14,101,104 | +8 | 573,792 |
  | **total** | **14,101,104** | **−248,032 (−1.7%)** | **−249,664** |

  Removed instantiations by group: engine cold sites 171 KB, clustering sharing 90 KB, shared crates 31 KB (293 KB gone, 45 KB of new shared ones).
- **Kept on std on purpose.** The shared sort is 1.1–2.8x slower than an inlined `sort_by` at 100k items and about 2x on 12-item lists, so every sort whose list grows with the library or runs per file stays as it was. A first pass that converted those too reached −331 KB and was reverted. `bulk.rs`, `vlm.rs` and `restructure_apply.rs` are digest-locked and were left untouched.
- **Speed.** Isolated scan of a 289-file Adlon copy (JPEG, HEIC, video, audio, PDF, Office; models on) plus 10 follow-up IPC commands, 9 alternating pairs in two sets at load 8–95 (other agents building): wall median 95.5 vs 90.4 s and 150.2 vs 123.7 s, user CPU 559.0 vs 558.0 s and 560.0 vs 551.5 s, peak footprint 4.15 vs 4.11 GB and 4.50 vs 4.37 GB (base vs branch). `face_clustering_5k`, 8 interleaved rounds with a control build whose clustering code is identical to base: medians 881.0 (base), 884.8 (control), 888.9 ms (branch), branch faster in 4 of 8; an earlier 4-round run at falling load showed the branch 4–10% slower, which the control did not support.
- **Same results.** Catalog dumps (ids mapped to paths, faces to path+box, persons to member sets): every table outside face detection and clustering is identical across all 8 scans of the second set. Face detection itself varies run to run in base too (3 distinct face sets in 4 base scans); whenever a branch scan matched a base scan's faces, its persons, members and merge suggestions matched too. Person centroids differ in the last float bits between base runs as well.
- **Checks.** Engine clippy (plain, `apple-adapters`), fmt, `cargo test --all-targets`; CLI and TUI build, clippy and fmt; `fileid-pdf`, `fileid-nn`, `fileid-video` tests and clippy; all release gates pass.

## 2026-12-10 — Engine binary 1.42 MB smaller, no measured slowdown (`agent/size-audit`)

- **Where the 15.77 MB goes** (stripped `FileIDEngine`, default features, Apple Silicon; `nm` symbol gaps plus a content scan of the constant sections; full list in `DECISIONS.md`): our engine code 4.18 MB, `core` generics 1.88 MB (832 KB of it ~900 sort instantiations, 642 KB drop glue), `fileid-rt` task bodies 0.90 MB, SQLite 0.87 MB, `__eh_frame` 0.78 MB, the pretty-printed `catalog.json` 0.65 MB, `fileid-video` 0.47 MB, landing pads 0.45 MB, zero-filled model warm-up frames 0.38 MB, the scene-label embeddings 0.34 MB.
- **Changes** (stripped bytes, each measured on top of the one before):

  | Change | Stripped engine | Δ |
  |---|---:|---:|
  | base (`agent/integrate-9` 625285e5) | 15,769,056 | |
  | warm-up frames allocated, not embedded (MobileCLIP, face mesh, SFace) | 15,389,280 | −379,776 |
  | `fileid_json::minified!` on the embedded model catalogs | 15,273,696 | −115,584 |
  | Adobe Glyph List packed into strings and `u16` offsets | 15,158,096 | −115,600 |
  | synchronous unwind tables on `aarch64-apple-darwin` (engine `.cargo/config.toml`) | 14,398,656 | −759,440 |
  | `fileid-audio` readers compiled once (dyn source) | 14,349,120 | −49,536 |
  | **total** | **14,349,120** | **−1,419,936 (−9.0%)** |

  The app's `fileidd` (`--features apple-adapters`, linked against a FileIDAppleKit build from 2026-12-09): 16,368,384 → 14,832,864 B (−1,535,520, −9.4%); it also embeds the MLX catalog, which minifies by 101 KB.
- **Speed.** Full isolated scan with models of a 228-file Adlon copy (JPEG, ARW, HEIC, MP4, audio, PDF, Office), 4 alternating pairs at load 4–18: wall median 43.15 vs 43.48 s (faster in 3 of 4), user CPU 320.6 vs 322.5 s (4 of 4), system 10.5 vs 11.4 s, peak RSS 3.79 vs 3.81 GB (2 of 4; run-to-run spread ±5%). An earlier 4-pair set at load 11–20 had user CPU +0.7% (1 of 4); single-threaded runs settle it: MobileCLIP inference 30.1 vs 30.2 ms (faster in 6 of 8 medians, 8 of 8 minima), baseline JPEG decode at 1/8 and 1/4 equal within 0.1%. Start to `ready` 23.6 vs 23.6 ms, idle RSS −80 KB. Catalog JSON parse 1.05x and the MLX catalog 1.09x faster minified; AGL lookups 1.27x faster; audio tags read from slices and files equal or faster (291 files).
- **Same results.** Catalog rows (3,787 lines over every table, file ids mapped to paths) identical in all 8 scans of the final pair set; the one difference ever seen is a failing HEIC's retry counter, which differs between two runs of the base binary too.
- **Dropped.** `SQLITE_OMIT_LOAD_EXTENSION` (−53,072 B: the extension API table pinned every `sqlite3_*` function) made `shared/bench`'s `path_lookup_optional` 3.9% slower in 6 of 6 pairs and `update_execute` 2.5% slower.
- **Unchanged on purpose.** `[profile.release]` already has opt-level 3, fat LTO, one codegen unit, stripped symbols and `panic = "unwind"` (needed by fileid-rt). The unwind change applies only to builds run from the engine directory on Apple Silicon (`assemble_app.sh`); `release.yml` builds from the repo root and `x86_64-apple-darwin` was not measured.
## 2026-12-10 — Large-image heads read 256 KiB first: system CPU −40%, peak footprint unchanged (`agent/exif-head`)
- **Change.** `pipeline::decode::read_image_head` (EXIF, JPEG reservation and HEIF reservation of every image over 16 MiB) reads 256 KiB and grows to the old 4 MiB window only when that prefix does not settle the answer: the strict EXIF parse fails, a JPEG's frame-header walk fails, or the file is HEIF/CR3 (`ftyp`). Both parsers fail on the first byte they need past the end, so a success on the prefix is the same result as on 4 MiB. Lenient RAW fallbacks (ORF, RW2, RAF, CR3), PSDs, PNGs and JPEGs without EXIF keep reading 4 MiB.
- **Same results.** Ignored test `an_image_head_read_in_part_matches_the_4_mib_window`: all 3,624 Adlon images over 16 MiB (1,721 ARW, 1,871 JPEG, DNG, TIFF, PNG, PSD; read in place, read-only) plus 4,020 other Adlon DNG/TIFF/HEIC/PNG/PSD/WebP files give identical EXIF fields, JPEG reservation and HEIF reservation; 3,625 of the large set stop at 256 KiB. No CR2, CR3, NEF, RAF, ORF or RW2 on Adlon; those take the proven path (TIFF) or the old 4 MiB read. Catalogs: 48 of 48 pairs identical on every `files` column and tag set.
- **Measured** (M1 Pro, scratch copies, no models, load 16–61):
| ARW folder (723 files), 34 alternating pairs | base | branch |
|---|---:|---:|
| Peak footprint median (mean diff) | 472.5 MB | 478.5 MB (−4.6 MB; lower in 19/34) |
| Time-averaged footprint, last 20 pairs | 440.3 MB | 435.0 MB (lower in 15/20) |
| Wall median | 6.10 s | 5.00 s (lower in 25/34, mean −0.42 s) |
| User CPU median | 32.88 s | 32.80 s (lower in 23/34) |
| System CPU median | 1.60 s | 0.95 s (lower in 34/34) |
| Engine, stripped | 15,769,048 B | 15,769,048 B |
On 63 mixed large images (PSD, PNG, TIFF, DNG, ARW from 8 folders, JPEGs; 14 pairs): peak footprint median 510 → 501.5 MB (lower 10/14), system CPU lower 12/14, wall and user CPU a tie (medians 2.90/2.89 s and 3.89/3.89 s).
- **Not reached.** Peak footprint did not move beyond run-to-run noise (±70 MB under this load): the freed 4 MiB head blocks were already shared with the 4 MiB preview-read class. What sets the peak is still frames and preview reads (`NEXT.md`).
## 2026-12-10 — JPEG colour conversion a third faster; plain-engine scan CPU −4% (`agent/jpeg-color`)

- **Where.** A profile of `fileid-jpeg` decoding 180 of 542 copied Adlon JPEGs at the engine's scales put colour conversion at 8.3% of decode time, chroma upsampling at 2.6% and zeroing each output row before converting into it at 2.2%. Huffman, IDCT and progressive coefficient work are the rest.
- **Colour kernel** (`src/color.rs`, NEON). The red and blue terms `(HALF + C × c) >> 20` equal `c + vqrdmulh(c, Q)` for every c in −128..127, so they run on eight 16-bit lanes instead of four 32-bit ones; luma is added with a widening add and both narrows are fused. Green has no such form (searched: no pair of 16-bit constants and shift up to 20, nor a combined operand, matches all 65,536 inputs) and stays in 32 bits. A 2,304-pixel row: 0.92 → 0.61 µs. A new test checks every (Y, Cb, Cr) triple against the scalar pixel; it also runs the SSE4.1 kernel, which was checked here under Rosetta. x86 keeps its existing kernel.
- **Upright rows go straight into the frame's spare capacity** (`src/pipeline.rs`); the converters write `MaybeUninit<u8>`, so nothing clears a row the conversion overwrites. Turned output is unchanged (see `DECISIONS.md`).
- **Measured** (M1 Pro; `/usr/bin/time -l` cycles and instructions are per process, so they hold under the load of 4–19 from other agents):

  | Decode of 180 files, 2 passes | base | candidate |
  |---|---:|---:|
  | Engine scales: instructions / cycles (3 pairs) | 78.4 G / 24.4–25.0 G | 74.7 G / 23.7–24.1 G (−4.5%) |
  | Full size | 95.8 G / 28.8 G | 89.6 G / 27.1 G (−6%) |
  | Quarter size (3 pairs) | 80.4 G / 28.8–29.0 G | 79.8 G / 28.5–28.7 G (−0.6 to −1.4%) |
  | Eighth size (3 pairs) | 45.8 G / 21.33–21.39 G | 45.7 G / 21.25–21.36 G (a tie) |
  | All turned 90°, engine scales (3 pairs) | 100.5 G / 30.4–31.2 G | 97.4 G / 29.6–30.2 G (−1 to −5%) |

  Engine scan of the 542 copies (plain release engine, no models, 20 alternating pairs): wall median 1.550 → 1.486 s (faster in 18 of 20), CPU 12.7 → 12.2 s (lower in 20 of 20), peak footprint median 703.5 → 707.5 MB within spreads of 671–757 and 655–762 (lower in 9 of 20; the decoder's allocations are the same sizes and count, and a single 33 MP decode peaks at the same values either way). Stripped engine 15,769,064 B both; `__text` 320 B smaller.
- **Same pixels.** 6,504 decodes (542 files × 12 scale and orientation cases, covering 4:2:0, 4:2:2, 4:4:0, 4:4:4, 4:1:1, grey, progressive, Adobe RGB, CMYK and YCCK) hash identically before and after; the corpus matches jpeg-decoder at every scale except one malformed file both versions reject. Catalog rows of all 52 engine scans are identical.
- **Not kept.** Placing turned output a strip at a time was 10% faster on turned decodes but held up to 16 converted rows (+0.35–0.7 MB peak on a 33 MP turned decode). Writing turned rows into an uncleared frame was 2–3% slower than clearing it first.
- Adlon stayed mounted read-only; copies were made with `cp -X`.

## 2026-12-10 — Scan buffers share malloc's cached blocks: footprint −29% on the ARW folder (`agent/scan-cache`)

- **How macOS malloc's large cache behaves** (probed on this Mac with a C program). Blocks over 2 MiB are "large". A freed one goes into a cache of 64 entries and stays dirty, so it counts in the footprint (no byte cap up to 1.5 GB). A request of `b` bytes reuses a cached block of size `e` only when `b ≤ e < 2b`; nothing else is evicted when a request misses.
- **What the ~300 MB of cache was.** The ≥ 512 KiB allocation trace (with return addresses, symbolised with `atos`) replayed through that model gives a peak of 589 MiB (live 294, cache 295 in 30 blocks) against 586–731 MB measured. At the peak the cache held decoder frames of many sizes (~190 MiB: 5 MiB MPF frames and 19–28 MiB half-scale frames; the folder's JPEGs decode to about 20 different frame sizes, 29 fresh frame blocks in all), RAW preview buffers of 8–18 MiB (~69 MiB), 3–7 MiB pre-reads of the JPEGs under 16 MiB (~42 MiB) and 4 MiB heads (16 MiB). The JPEG half's leftovers were part of it, as the last entry guessed, but most of it was frames and reads of slightly different sizes: a request reuses only a cached block at least as large, so every larger size left new blocks behind.
- **Change.** `pipeline::decode::per_file_capacity` and `fileid_jpeg`'s frame allocation round every buffer over 2 MiB to a power of two plus one 16 KiB page, on macOS only. One block size per class makes all buffers of a class interchangeable, and the extra page lets a freed block serve a request of the class below (16 MiB + 16 KiB < 2 × (8 MiB + 16 KiB)). Applied to the decoder's output frame (also the grey-to-RGB copy), the whole-file pre-read of images up to 16 MiB, head reads and RAW/MPF preview range reads. Pages past the data are never touched, so they are not resident. Windows and Linux keep exact sizes (glibc would serve 32 MiB requests by `mmap` every time).
- **Measured** (M1 Pro, isolated state, no models, 10 alternating pairs, load 5–14 from other agents):

  | | base (`agent/jpeg-footprint`) | this branch |
  |---|---:|---:|
  | Peak footprint (`time -l`), range / median | 590–676 / 616 MB | 413–491 / 440 MB |
  | Peak RSS, median | 602 MB | 449 MB |
  | Wall, median | 4.95 s | 4.93 s (faster in 7 of 10 pairs) |
  | User CPU, median | 35.97 s | 35.86 s (lower in 7 of 10) |
  | System CPU, median | 1.90 s | 1.81 s (lower or equal in 10 of 10) |
  | Engine binary | 18,790,480 B | 18,790,480 B |

  Wall and user CPU are within run-to-run noise at this load; the worst single pair was +0.66 s wall. `MallocLargeCache=0` gives 268–277 MB with base, so about 170 MB of cache remains.
- **Same results.** All 723 catalog rows identical on every column in all 10 pairs (and in 6 earlier candidate runs).
- **What is left** (trace of this branch): the frame class keeps about 11 blocks (decoders each building a frame plus one in a worker; 6 live at the peak), and preview reads hold 8 and 16 MiB blocks. Reading the RAW preview into the tail of its frame block was estimated at only −35 MiB, because the preview's pages stay dirty in that block. Giving preview reads the frame's class modelled worse (554 against 424 MiB).
- Adlon stayed mounted read-only; the folder was copied to scratch and its stat manifest was identical before and after the copy.

## 2026-12-10 — 10-bit HEIC: the ImageIO worker is right, `sips` is not (`agent/heic10`)

- **Cause.** `sips -s format bmp` writes a 10-bit Display P3 HEIC's P3 values without converting them to sRGB (it does convert 8-bit ones). Its BMP equals the raw 10-bit samples rounded to 8 bits on every channel of the three 10-bit files on Adlon. The worker converts both depths; rendering intent, 16-bit or float intermediates, `CreateImageAtIndex` and CoreImage all give its pixels.
- **Accuracy** against an independent P3-to-sRGB reference (clipped): worker max 0.55 of a level, ΔE76 mean 0.23–0.27; `sips` up to 39–69 levels, ΔE76 mean 0.72–1.95, max 16.5. The worker is unchanged; `DECISIONS.md` has the detail.
- **Adlon** (read-only, ImageIO property scan): 3,455 readable HEICs, 3 of them 10-bit, all Display P3 with an ISO gain map (iPhone HDR): one in `File Cabinet/Adam/2025/Photos`, two in `File Cabinet/Adam/2026/Photos`. The other 3,452 are 8-bit. Five more `.heic` names are dangling links or a QuickTime file.
- **Test.** `tests/heic_worker.rs` `a_ten_bit_display_p3_heic_is_converted_to_srgb`: a 10-bit P3 HEIC written by `sips` from a 16-bit TIFF decodes within 2 levels of the analytic sRGB values. Drawing into a P3 context instead (what `sips` effectively does) fails it at `[128, 64, 191]` against `[137, 59, 198]`.
- **Time** (worker, 9 reps, load 11–13): 10-bit 3.6 MP files 102–111 ms; an 8-bit 12 MP phone HEIC 193–203 ms. No decode code changed.

## 2026-12-10 — fileid-audio: the AIFC-with-ID3 gap closed, every format faster again (`agent/aifc-id3`)

- **Cause.** Not the SSND walk (it already seeks past the sound data). Fixed costs on every call: the probe rebuilt its marker table (12 small allocations) and a 2 KiB Bloom filter each time; every ID3v2 frame was copied into its own `Vec` byte by byte; frame kinds were found by a linear search of 62 ids, twice per frame; Latin-1 text grew its `String` one character at a time; the first read copied and zero-filled a 64 KiB block.
- **Changes** (`shared/crates/fileid-audio`: `probe.rs`, `input.rs`, `id3v2.rs`, `riff.rs`). Static marker table and an exact 64 Ki-bit set of marker first-byte pairs, checked per window over the held block. ID3v2 frames and headers read straight from the held block. Frame kind is one `match`, done once. ASCII Latin-1 is copied in one go. ID3 tags in AIFF chunks append to the caller's list. The first read is one 4 KiB page, later ones 64 KiB, without zero-filling.
- **Measured** (M1 Pro, `shared/bench` `new_audio`/`old_audio`, 3 alternating reps, load 9 to 35 from other lanes; medians, µs per file):
  - The AIFC from memory (290 B, timed 2,000 times per pass): **0.41** against 1.56 before and symphonia 1.34 (1.05 to 1.38 across runs). Heap peak 496 B against 3,458 B and symphonia's 69,966 B. Through the file: 14.07 against 15.53 and symphonia 14.56.
  - Crate corpus (251 files) from memory 1.35 against 2.34 (symphonia 5.00); through the file 15.88 against 17.25 (symphonia 20.33). Every format faster than before in both modes.
  - 368 Adlon copies (200 MP3, 60 FLAC, 60 M4A, 48 WAV) through the file 30.5 against 36.1 (symphonia 46.4); WAV 12.6 against 15.9 (symphonia 12.9, which was ahead before). From memory 6.8 against 12.1 (symphonia 90.1).
  - AIFF/AIFC through the file (12 corpus files, 200 times each): 14.25 against 15.19 before; symphonia alone 14.21, a tie. Open and close are most of that time.
- **Same tags.** Byte-identical dumps before and after on the 251 corpus files and the 368 Adlon copies. A scratch differential test (old crate against new, from memory and through a reader that returns 7 bytes per read) gave 300,000 of 300,000 identical mutants, plus 300,000 random buffers seeded with marker prefixes. Release fuzz with 1,000,000 mutants passes.
- **Adlon.** Mounted read-only throughout; it holds no AIFF or AIFC file (`find -iname '*.aif*'` prints nothing), so the real-file check used MP3/FLAC/M4A/WAV copies, which use the changed ID3v2 and probe paths. Stat manifests differ only in the inode of 8 empty files: exFAT gives empty files no cluster, so fskit makes up a new inode for them on each lookup. Size, mtime and mode of all 190,125 entries are unchanged.
- Checks: fmt, clippy `-D warnings`, crate tests (debug and release), engine `audio_meta` tests.
## 2026-12-10 — Plain-engine JPEG scan 8% faster, 12% less CPU (`agent/scan-speed`)

- **Where the time went.** No-model scan of a 2,132-JPEG Adlon photo folder (2014; mostly 16 MP, 2.2 MB average, plus 495 Takeout JSON sidecars), copied to scratch, release engine on the M1 Pro. The scan is decode-bound: the ten decoder threads are 93% busy and the tagging workers idle. On-CPU time (`xctrace` Time Profiler): JPEG entropy decoding 72%, IDCT 9.5%, upsampling and colour 7.3%, EXIF rotation 5.0%, SHA-256 3.7%, file reads 1.4%, SQLite 0.5%; EXIF, dHash and the walk are under 0.1% each.
- **Entropy decoding.** `fileid-jpeg`'s `BitReader` lived on the stack: its cold paths (`fill_slow`, `Table::symbol_long`) borrowed it, so every AC coefficient loaded and stored the bit buffer and count through memory. The cold paths now take and return the reader by value (`symbol_long` takes the 16 peeked bits), and the hot loop keeps the buffer, count and position in registers. Decode-only benchmark on 266 of the photos: 7.83 → 7.29 s, user CPU 15.6 → 14.4 s; output hash identical.
- **Rotation.** `fileid-image`'s quarter turns copied one pixel at a time through `memmove` with a write pattern that touched a new cache line per pixel. They now walk bands of eight source rows with the channel count fixed at compile time; the two flipped quarter turns are one pass instead of two. A 2304×1728 RGB turn: 4.5 → 2.8 ms. Rotation drops from 5.0% to 1.3% of the scan's CPU.
- **Measured** (6 alternating pairs, main then candidate, load 7–18 from other agents):

  | Metric | main | candidate |
  |---|---:|---:|
  | Wall, s (median) | 8.98 (8.41–9.63) | 8.24 (7.29–8.59) |
  | Files/s (median) | 237 | 259 |
  | Engine CPU, s | 73.4–75.1 | 64.8–66.6 (−11.6% in every pair) |
  | Peak footprint, MB | 664–700 | 645–689 (lower in 5 of 6 pairs; +3 MB in one) |
  | Stripped engine, bytes | 18,790,592 | 18,790,560 |

  Catalog rows (every table but the per-run vector generation ids) are identical across all 12 runs. The Adlon stat manifest matched before and after the copy.
- **Not changed.** `pipeline/decode.rs` head reads, RAW code and `fileid-jpeg/src/pipeline.rs` (upsampling and colour output, 7–8% of the CPU) are owned by other branches.
## 2026-12-10 — `fileid-pdf` reads PDFs that open without a password; Windows and Linux keep partly unmapped text (`agent/pdf-fallback`)

- **Gap measured first.** All 2,401 `*.pdf` on Adlon (mounted read-only; stat manifest count identical before and after, 190,125 entries), copied to scratch; 104 are AppleDouble `._` stubs, leaving 2,297 PDFs. Declines on `main`, by the engine's own rules: no text layer 1,049, encrypted 153, more than 1 glyph in 20 unmapped 14, over 64 MiB 1, damaged 1. PDFKit finds no text in all 1,049, in 3 of the encrypted files, in the large file (a 223-page scan) and in the damaged one.
- **Encrypted (`fileid-pdf/src/crypt`).** The standard security handler for the empty user password, or the user password an empty owner password unlocks: RC4 40–128 bit and AES-128 (revisions 2–4), AES-256 (revisions 5 and 6, Algorithm 2.B). MD5, RC4, AES and SHA-256/384/512 are new in the crate, which has no dependencies (the engine's `util::sha256` wraps `ring`); they pass RFC 1321, RFC 6229, FIPS 197 (plus SP 800-38A CBC) and FIPS 180-4 vectors. Fixtures in `tests/encrypted`: Quartz and PDFKit files (RC4 40, RC4 128, AES-128, one with a user password), a Ghostscript revision 2 file, and AES-256 files from `tools/make_aes256_pdfs.py` (hashlib and OpenSSL); poppler reads all of them. On Adlon (115 RC4-40 R2, 2 RC4-40 R3, 26 RC4-128, 10 AES-128): 150 now give text, 1 has none (PDFKit neither), 2 need a password (PDFKit cannot open them either). Word agreement with PDFKit on the 150: median recall 0.996, mean 0.992, precision 0.994; the one low file (0.53) is PDFKit splitting words (`t he`, `rent al`).
- **Unmapped fonts.** The suggested fallbacks (standard encoding or Differences without ToUnicode, Identity-H with a TrueType `cmap`) already existed. All 14 files use fonts with no mapping data at all: Identity-H TrueType subsets without `cmap`, `post` or ToUnicode, CFF CID fonts without ToUnicode, Type3 fonts with private glyph names, and NUL padding. PDFKit drops the same glyphs: our text without them matches PDFKit's at recall ≥ 0.97 on 9 of the 14 (median 0.986). `own_pdf::text_without_fallback` (used by `doc_extract`: Windows, Linux and Deep Analyze) now keeps the text while at least half the glyphs map; the worst Adlon file has 35% unmapped. The Mac scan path keeps the strict gate, so PDFKit still reads those files there.
- **Over 64 MiB.** Unchanged: the only such file has no text, and reading it whole costs 103 MB RSS. Ranged reading stays open in `NEXT.md`.
- **Result (2,297 PDFs).**

  | | `main` | this branch |
  |---|---:|---:|
  | Text stored on Windows and Linux | 1,079 | 1,243 |
  | Read by `fileid-pdf` on the Mac (rest go to PDFKit) | 1,079 | 1,229 |
  | Declined: encrypted / unmapped / over 64 MiB / damaged / no text layer | 153 / 14 / 1 / 1 / 1,049 | 2 / 0 (Windows, Linux) / 1 / 1 / 1,050 |
  | Text of the 2,128 files `main` accepted or found empty | | byte-identical |
  | Those 2,128 files, 3 alternating runs, s (load 21 → 10) | 10.94, 11.05, 10.74 | 10.63, 10.41, 10.15 |
  | All 2,297 files, s (new also reads the 150 encrypted ones, 2.0 s) | 10.27, 9.82, 10.15 | 11.65, 11.89, 11.25 |
  | Peak RSS, all runs | 303–359 MB | 338–359 MB |
  | Stripped engine (`FileIDEngine`, release) | 18,782,912 B | 18,828,256 B (+44.3 KB, +0.24%) |

- **Checks.** `fileid-pdf`: 203 unit tests, the integration suites, fuzz (encrypted seeds added; 300,000 mutants clean), clippy with 1.100 and 1.99, fmt. Engine: `cargo test --lib` 2,218 passed, clippy plain and `--features apple-adapters`, fmt. Gates: runtime egress, bootstrap supply chain, model licence policy, model manifest, IPC DTOs, catalog schema, workflow pins, current docs.
## 2026-12-10 — Photo scans make fewer, steadier large allocations: footprint −12%, CPU lower (`agent/jpeg-footprint`)

- **Where the footprint went.** A tracing allocator on the 723-file Sony ARW folder (copied from Adlon to the internal SSD) logged every allocation ≥ 512 KiB. The JPEG decoder's output was *not* the cache problem: 721 frames reused just 13 blocks, the frames in flight at once (about 320 MB live at half scale). What filled malloc's large cache was head reads grown by doubling (`exif_from_head`: 3,185 reallocations up to 8 MiB for each 4 MiB head; `read_image_head` for the JPEG reservation: 1,275 more, reading the same 4 MiB again), RAW preview buffers of a different size per file (382), and 44 portrait frames copied by `apply_exif_orientation`.
- **Changes.**
  - Head reads (`read_head`/`extend_head` in `pipeline/decode.rs`) allocate once at their final size: EXIF head, JPEG reservation head, RAW head, MPF head, capture-time head.
  - A file too large to pre-read has its 4 MiB head read once in `predecode_one`; the EXIF fields, the scaled-JPEG reservation and the HEIF reservation all come from it, and it is dropped before the decode.
  - RAW preview buffers are reserved at the next power of two, so freed ones fit the next preview.
  - `fileid-jpeg` appends output rows instead of `vec![0; total]` (malloc no longer clears the frame first), and `decode_oriented` writes each pixel to its upright place, so a turned photo needs no second frame. The engine's scaled, full and MPF-preview JPEG paths use it; CMYK and fileid-image fallbacks still turn afterwards.
- **Measured** (M1 Pro, isolated state, no models, 3 alternating pairs, load 2.6–8.7):

  | | main | this branch |
  |---|---:|---:|
  | Peak footprint (`time -l`) | 791 / 815 / 826 MB | 708 / 721 / 689 MB |
  | Peak RSS | 821 / 845 / 857 MB | 736 / 748 / 716 MB |
  | Wall | 4.35 / 4.16 / 4.14 s | 4.02 / 4.05 / 4.02 s |
  | User CPU | 36.32 / 36.44 / 36.39 s | 36.13 / 35.99 / 35.97 s |
  | System CPU | 2.23 / 1.78 / 1.71 s | 1.16 / 1.15 / 1.16 s |
  | Engine binary | 18,790,432 B | 18,790,256 B |

  Earlier pairs during the work, at load up to 55, ranged 554–732 MB against 755–806 MB.
- **Same results.** All 723 catalog rows identical on every column (content hash, dHash, aesthetic, camera, capture time, GPS, failures) in all three pairs. A build that hashed every decoded frame gave identical width, height and pixels for all 721 frames against main. New test `fileid-jpeg/tests/orientation.rs` checks all 8 orientations at every scale against the upright decode turned the way `fileid_image::Image::oriented` does.
- **Not done, and why.** A smaller DCT scale per consumer would change catalog rows: the aesthetic score uses the decoded size, dHash samples the decoded frame, and faces need the 2048 px floor. A pooled frame buffer would add nothing: malloc already reuses the frame blocks. With `MallocLargeCache=0` main and this branch both peak at 307–340 MB, so about 380 MB is still cache, most likely blocks left from the JPEG half of the folder (5 MiB MPF frames, 14–20 MiB pre-reads) that the ARW half's 23 MiB frames cannot reuse.
- Adlon stayed mounted read-only; the folder's stat manifest was identical before and after.
## 2026-12-09 — Plain Mac engine decodes HEIC through pooled ImageIO workers, not `sips` (`agent/imageio-heic`)

- **The crash that held it back was ours.** The in-process ImageIO lead (`NEXT.md`) trapped on a truncated HEIC in `CFRelease(NULL)`. The cause was `Owned::new`'s `(!object.is_null()).then_some(Self(object))`: `then_some` builds its argument eagerly, so every NULL that ImageIO returned became an `Owned(NULL)` that was dropped at once. Swift never hit it. The new test `every_truncation_and_garbage_is_an_error_not_a_crash` decodes every prefix and every byte flip of a real HEIC, and it traps (SIGTRAP) if the eager form comes back. `SleepAssertion::begin` had the same shape (harmless there, because the adapter ignores id 0) and is lazy now.
- **Why not in process.** Fully in process, the folder scanned in 60–63 s, but the engine peaked at 4.7–5.1 GB RSS. ImageIO's freed buffers, about 26 MB each and of varying sizes, pile up in malloc's large-block cache. `malloc_zone_pressure_relief` frees 0 bytes of it, and neither an autorelease pool nor ImageIO's cache options change it. With `MallocLargeCache=0` the footprint stays at 7–58 MB, for 3% more time per decode.
- **What ships.** `shell::heic::decode` hands each file to a worker copy of the engine (`FileIDEngine --decode-heic`):
  - Each worker is started with `MallocLargeCache=0`, reads paths on stdin and returns the RGB frame on stdout.
  - Workers are kept for the next file, because a fresh process costs about 115 ms more per HEIC (345 against 229 ms), which is ImageIO's first-decode setup. Up to 16 stay idle; each exits after 30 s without work, and the engine stops reusing one after 25 s.
  - A decode is limited to 60 s. A worker that dies is replaced, so an ImageIO crash or hang stays out of the engine, as it did with `sips`.
  - ImageIO and CoreGraphics are opened with `dlopen` in the worker, so the engine links the same two frameworks as before.
  - The pixels are those `sips -s format bmp` wrote: the test `matches_sips_bmp_pixel_for_pixel` checks this, and the lead had matched 400 Adlon HEICs bit for bit.
  - The engine registers itself as the worker in `main`, in both the plain and the app-hosted (`apple-adapters`) build, and a worker ends with `_exit` because MLX's destructors crash on a normal exit. Any other host of the library (unit tests, the GTK app's thumbnails) decodes in process.
- **Measured** on `/Volumes/Adlon/File Cabinet/Adam/2024/Photos` (857 files, 719 HEIC; no models; M1 Pro, 16 GB; final binary, 3 alternating pairs, load 5–6):

  | | `sips` (main) | Workers |
  |---|---:|---:|
  | Wall | 106.7–109.3 s | 63.9–64.1 s (1.67x) |
  | Engine peak footprint | 821–915 MB | 543–623 MB |
  | Peak footprint, engine + children (summed, sampled every 0.1 s) | 1,583–1,668 MB | 1,522–1,581 MB |
  | CPU, engine + children | 198–199 s (`time`, includes the sampler) | 127–131 s (sampled) |
  | Catalog rows (path, size, kind, perceptual hash, content hash, dates, camera, failures) | 955 | identical |

  Summed RSS of the tree is higher with workers (6.6 GB against 1.5–1.8 GB), because each worker maps the HEVC decoder's shared memory and RSS counts it once per process. Footprint, which counts each page once, is lower.
- **Not better, with numbers.** The stripped engine is 26,240 bytes larger (18,816,560 against 18,790,320, +0.14%). Idle footprint is 6.75 against 6.45 MB (25 runs each). That shift is binary layout, not the change: main with only an unused 26 KB static added idles at 6.71 MB. Spawn-to-ready time is unchanged (22.4 against 22.2 ms median).
- **Tried and dropped.** A one-shot worker per file: 94 s (115 ms of ImageIO setup each time). Streaming RGB from the worker in slices: 68 s, and no lower peak. Drawing in strips: identical pixels, 1.5–3x slower, because CoreGraphics converts the whole image for every strip.
- **Independent review, fixed.**
  - The app's engine (`apple-adapters`) decoded in process: it now registers workers too.
  - Exited idle workers stayed as zombies until the next HEIC: a reaper thread now drops them, gone 35 s after a burst in a live check.
  - The decode used image 0, not `CGImageSourceGetPrimaryImageIndex`.
  - `tests/heic_worker.rs` did not build without the `ml` and `audio` features.
  - A transparent HEIC was drawn over black. It now keeps straight colour within rounding (`a_transparent_heic_matches_sips_bmp`: exact at full alpha, within 255/(2a)+1 below). Fully transparent pixels read black where `sips` kept the hidden colour.
  - Phone HEICs decode as premultiplied RGBA yet leave `kCGImagePropertyHasAlpha` out (all 719 here), so only files that set it take the straight-colour path.
  - The stripped binary is now 18,834,000 bytes (+43,680 against main, +0.23%).
  - Rows on the folder are still identical to main.
  - Timing is unchanged against the first version. Three alternating pairs at load 3–5 gave 64.3–64.5 s against 63.7–67.6 s wall and 126.7–127.7 against 126.6–127.2 s CPU. Engine peak footprint was 532–666 against 548–622 MB.
- **Egress pin.** `shell/mod.rs` is pinned by digest in `check_runtime_egress.py`. The owner approved refreshing it on 2026-12-10, after the review (it adds a child process that re-runs the engine's own path, and no network code).
- **Checks.**
  - The engine's `cargo test` passes: 2,219 library tests, plus three new worker tests in `tests/heic_worker.rs` that run the real binary (frame equal to in process, refusals, reuse after a refusal).
  - `clippy --all-targets -D warnings` is clean, also with `apple-adapters` for the library, and `fmt` is clean.
  - Adlon stayed mounted read-only. Stat manifests of the folder (1,230 entries) were identical before and after every pass.
## 2026-12-10 — Dependency inventory; `webpki-roots` removed (`agent/deps-next`)

- **Inventory** (`~/FileIDDev/briefs/i6/deps-inventory.md`): every third-party package in the shipped products. Linked into the engine, CLI and TUI: 18 crates on macOS, 14 on Linux, 23 on Windows; GTK app 48 on Linux; Mac app 4 Swift packages; Windows app 3 NuGet references (+ WebView2 transitively). All are kept by rule (rustls/ring closure, the OS trust-store loader, libc, windows-rs, gtk-rs, MLX, WindowsAppSDK/Win2D) except `webpki-roots`.
- **`webpki-roots` removed.** `fileid-http`'s `TrustRoots::system()` is now the OS store alone (the pinning escape hatch already said so); model downloads still trust only the 11 pinned roots. The llama-server loopback client now trusts no roots instead of reading the OS store at every VLM server start. Now 17 / 13 / 22 linked crates (GTK 47); notices 120 → 119 crates; the CDLA-Permissive-2.0 text is gone from them.
- **Measured** (M1 Pro, `shared/bench` `old_roots`/`new_roots`, medians of 7 alternating pairs, load 5–21): engine stripped 15,752,344 → 15,702,328 B (−50,016); unknown-issuer verify 2.22 → 1.34 µs (1.66x); trusted verify 1.02x; store and hatch config build 1.03x; loopback client config 132 ms → 0.41 µs; Rust heap of the hatch config 117,802 → 101,674 B, loopback 117,802 → 16,040 B. Peak RSS: no difference beyond run-to-run drift (hatch-only 12.01 vs 12.11 MB over 21 pairs; the old binary with and without the bundled roots 12.14 / 12.14 MB, new 12.12 MB). Detail in `DECISIONS.md`.
- **Checks:** engine tests 2216 passed; fileid-http 68 passed (new: system roots reject a private root); clippy plain and `apple-adapters`, fmt; CLI/TUI build; policy gates, `check_runtime_egress.py` (vlm_server.rs digest refreshed, loopback contract now includes the empty roots) and its tests; `check_binary_privacy.py` clean; notices and Flatpak sources regenerated and `--check`ed.

## 2026-12-09 — fileid-http timed on the live Hugging Face CDN (`agent/live-download`)

- **What.** `shared/bench` `new_http` (fileid-http as merged in #412) against `old_http` (reqwest 0.12, HTTP/1.1), downloading `Xenova/clip-vit-base-patch32` `onnx/vision_model.onnx` at its pinned revision (351,685,709 bytes, a file the app fetches) from the `us.aws.cdn.hf.co` URL the `resolve` link redirects to. Alternating order, M1 Pro on a home connection of about 280 Mbit/s, system trust roots.
- **Measured.**

  | Case | fileid-http | reqwest | |
  |---|---:|---:|---|
  | Single stream, MiB/s (8 runs each) | 27.3–36.1, median 34.7 | 33.2–38.2, median 35.3 | reqwest ahead in 6 of 8 pairs, 1 level; median pair gap −1.0 MiB/s |
  | Four ranges, MiB/s (3 runs each) | 26.4, 34.0, 33.5 | 30.7, 32.9, 34.2 | tie |
  | CPU s per GiB, single / four ranges | 4.23–4.71 / 4.46–4.87 | 5.66–5.68 / 4.89–5.59 | 0.77x / 0.88x |
  | Peak RSS, single / four ranges | 9.5 / 10.2 MB | 10.8 / 11.7 MB | 0.88x / 0.87x |

- Both clients are bound by the connection, about 35 MiB/s. fileid-http uses less CPU and memory, but its single-stream throughput is not shown to match: the pair gap (about 3%) is inside the link's run-to-run spread (26–38 MiB/s) yet leans one way in 6 of 8 pairs. Kept open in `NEXT.md`. On a real link both clients spend 7–10x the CPU per GiB that they do on loopback, because each socket read returns only what has arrived.

## 2026-12-09 — Mac app about 255 MB smaller: JIT-mode MLX Metal library, lean FileIDAppleKit (`agent/jit-metallib`)

- **`mlx.metallib`, 216 MB → 3.5 MB.** `ensure_mlx_metallib.sh` builds MLX with `-DMLX_METAL_JIT=ON`, matching how mlx-swift 0.33.0's C++ is compiled: MLX generates and compiles nearly every kernel at run time and needs only a few precompiled ones. The one-time build takes 12 s instead of 1–3 min. The cache key gains `metal-jit`, so an old full library is rebuilt rather than reused. `run.sh` and `release.sh` now run `ensure_mlx_metallib.sh` every time, as `testflight.sh` already did. Before, both reused any existing `.build/cache/mlx.metallib`, so a machine holding the old 216 MB cache would have kept shipping it. The cache-hit check now runs before the cmake and Xcode checks, so a cached build still needs neither. A rebuild of the JIT library is byte-identical.
- **`libFileIDAppleKit.dylib`, 52.0 MB → 24.3 MB.** `assemble_app.sh` links it exporting only `_fileid_*` (28,405 exported symbols → 51; fileidd binds 50) and strips it in release like fileidd (`strip -x`). Stripping alone gives 27.9 MB.
- **The `FileID` app binary, 26.2 MB → 9.7 MB.** `release.sh` stripped only its debug symbols (`strip -S`) and `testflight.sh` did not strip it at all; `assemble_app.sh` now strips it with `strip-release.sh` (`strip -x`) in release, like fileidd and the dylib. Imports, exports and fixups are identical (2,208, 4,248, 17,197). Xcode's default for an app target strips more than this.
- **`mlx-swift_Cmlx.bundle` (4.6 MB) left out.** MLX opens `mlx.metallib` beside the dylib first and never reads the bundle. The other SwiftPM resource bundles are now copied after the FileIDAppleKit build too, so a clean build ships the same set as an incremental one.
- **Measured** (M1 Pro, app layout with fileidd, RAM++ and CLIP on the GPU, 983 photos from Adlon `Photos/2008` mounted read-only; stat manifest identical before and after all scans):

  | Comparison | Post-scan pass, median of 3 | Main pass, median | Tag sets changed (same-build noise) | CLIP min cosine |
  |---|---:|---:|---:|---:|
  | Full 216 MB library vs JIT 3.5 MB | 114.86 s vs 115.05 s | 11.0 s vs 11.1 s | 0–3 (4) | 0.9999956 |
  | AppleKit unstripped vs stripped + export list | 102.59 s vs 102.66 s | 8.41 s vs 8.39 s (6 runs each) | 1–3 (2–3) | 0.9999956 |

  Both comparisons are ties within run-to-run noise, with 0 failed files and 93–98% GPU in every run. Idle fileidd with the lean dylib (5 runs each): physical footprint 5.6–5.9 MB vs 5.9–6.1 MB, ready in 15–35 ms vs 18–45 ms. `RamPlusKernelTests` (bit identity) pass against the JIT library. Under fresh bundle identifiers (cold OS caches, 2 runs each) the post-scan pass took 177.1 and 181.8 s with the full library and 175.6 and 182.8 s with the JIT one: also a tie. The extra minute is not Metal: process samples show `ANECompilerService` compiling Vision's accurate text recognizer, which the OS caches per app and which the catch-up waits up to 180 s for by design (`ready_wait`); in the warm runs it never appears. The bundle `assemble_app.sh` built end to end (74 MB before #413's icon and font savings and the app-binary strip; 53 MB with them, rebuilt on main after #413) scanned the same folder in 102.1 and 100.5 s warm with output within noise.
- **Release dry run** (`release.sh v0.0.0-rc1 --skip-notarize` from a clean `.build`): it built the JIT library, assembled, signed with Developer ID under the hardened runtime, passed `codesign --verify` and its Designated Requirement, and produced a signed **15.2 MB DMG**. The last shipped package (0.1.2) was 334 MB.
- **Tried and dropped:** shipping SwiftPM's own `default.metallib` from the Cmlx bundle instead of building one (no cmake step at all). It is compiled with fast math: the LayerNorm bit-identity test fails against it, and it changed 8–12 tag sets per scan against the full library (DECISIONS 2026-12-09).

## 2026-12-09 — WinUI pre-disables Move and Trash on read-only drives (`agent/winui-readonly`)

- `platforms/windows/src/FileID.App/ViewModels/ReadOnlyWritePolicy.cs` ports macOS `ReadOnlyGate` (and GTK's, 2026-12-08): built from the `listRoots` reply's `readOnly` field (no schema change), a case-insensitive prefix match on segment boundaries where the most specific location decides, as in `OfflineRoots`. It gives the reason only when there is at least one target and every target is read-only, with the engine's and macOS's sentence: “Adlon” is a read-only drive. FileID can show and search these files but can’t change them. `AppViewModel.ApplyRoots` keeps the current policy; Cleanup, Restructure and Best Takes refresh the locations when they open and after a scan.
- **Cleanup:** Move to Recycle Bin and each group's “Move this group's extra copies to Recycle Bin” are disabled when every chosen copy is read-only, with the reason as tooltip and help text. **Restructure:** Convert to real moves, Apply as shortcuts and the step strip's Move are disabled when the folder is on a read-only location (as macOS); the step text shows the reason and the apply bar the macOS note (“The N moves in this plan can’t run. You can look at the plan, but Move is off.”). **Best Takes:** the Trash button (and Return) is disabled when every try it would move is read-only. Controls are disabled, never hidden; the engine still refuses the write itself.
- Tests: `ReadOnlyWritePolicyTests` (8: nothing gated without read-only locations, mixed or empty targets, segment boundaries, case, nested locations, display-name fallback, the move note, the Cleanup and Best Takes reasons). Native WinUI rendering of the disabled states still needs a look on Windows hardware.

## 2026-12-09 — App assets 2.4 MB smaller: 8-bit Mac icon, Archivo without width outlines (`agent/icns-8bit`)

- `platforms/apple/Resources/FileID.icns` (copied into every Mac bundle by `assemble_app.sh`) held its 1024 px entry (`ic10`) as a 16-bit-per-channel PNG, 3.0 MB, while every other size was already 8-bit. That entry is now 8-bit, rounded to the nearest level (largest channel difference 0.498/255), with its Display P3 `iCCP`, `cICP` and `eXIf` chunks kept and every other entry byte-identical. The icns went from 3,901,956 to 1,851,657 bytes (−53%); `iconutil` round-trips it and all ten sizes extract.
- `platforms/apple/FileID.icon` (the 19 MB, 3000 px Icon Composer source) is not shipped and was left alone.
- **Archivo, 658 KB → 270 KB (−59%) in the Mac, Windows and Linux apps.** Of the variable font's 516 KB `gvar` table, 387 KB were glyph variations along the width axis, which no app requests (SwiftUI, AppKit, XAML and the GTK CSS set weight only). The shipped copies drop every `gvar` tuple whose peak moves along `wdth`; every other table is byte-identical, so the axis is still declared and width requests are accepted but draw default-width outlines. At the default width the result is exact: CoreText outlines and advances of all 834 glyphs at weights 100, 250, 400, 500, 600, 700, 800 and 900 are identical to the original (6,672 comparisons, largest coordinate difference 0), and weight still varies (a test glyph's bounds widen from 43.6 to 46.9 at 64 pt). The website keeps the unmodified font. OFL 1.1 allows the change (the font has no Reserved Font Name); `shared/licenses/components.json` says so.

## 2026-12-09 — fileid-http no longer behind reqwest on parallel ranged downloads (`agent/http-tls-readbuf`)

- **Cause.** Each body read zero-filled a 64 KiB buffer (32 KiB for heads and chunked bodies), but over TLS rustls hands out at most one 16 KiB record per read, so three quarters of every fill was wasted. `Conn::read_into` and `Conn::fill` now cap the room they prepare at one record on TLS connections; plain HTTP is unchanged.
- **Measured** (M1 Pro, `shared/bench` `new_http` against `old_http` (reqwest 0.12 on tokio, HTTP/1.1) and the previous fileid-http, local `bench-server`, 1 GiB over TLS, alternating, load 2 to 4):

  | Case | before | now | reqwest | now vs reqwest |
  |---|---:|---:|---:|---:|
  | Single stream, MiB/s (median of 16) | 1,374–1,397 | 1,440–1,456 | 875–892 | 1.65x |
  | Four ranges, MiB/s (median) | 3,623–3,663 | 3,711–3,737 | 3,689–3,743 | 0.99–1.01x, ahead in 22 of 36 paired reps |
  | Four ranges, CPU s per GiB | 0.615–0.620 | 0.571–0.576 | 0.714–0.719 | 0.80x |
  | Four ranges, peak RSS | 8.8 MB | 8.0–8.2 MB | 10.0 MB | 0.81x |
  | Fresh / reused connection request, ms | 0.39–0.42 / 0.034–0.042 | 0.38–0.40 / 0.035–0.038 | 0.43–0.44 / 0.047–0.049 | 0.9x / 0.77x |

  The four-range throughput is a tie within run-to-run noise (about ±2%); every other measure is ahead of both reqwest and the previous code.
- **Tried and dropped:** a 64 KiB `BufReader` under rustls (rustls asks the socket for 4 KiB at a time). Four ranges +1.6%, but single stream −6% and CPU per GiB +8% from the extra copy, because rustls's buffer stays at a full record while records arrive back to back, so its reads are already large.
- Gates: `cargo fmt`, `clippy --all-targets -D warnings` and the 67 fileid-http tests pass; `conn.rs`'s reviewed egress digest refreshed (no network behaviour changed: same sockets, same reads, smaller buffers).

## 2026-12-09 — The `blake3` crate replaced by `util::blake3` (`agent/own-blake3`)

- `platforms/windows/src/engine/src/util/blake3.rs` implements BLAKE3 `hash` and an incremental `Hasher` (the reference tree algorithm, ported from the CC0 reference and the crate's own layout). Kernels: portable; NEON 4-way and two interleaved 4-way groups (8 inputs) on aarch64; SSE4.1 (single block and 4-way) and AVX2 8-way on x86_64, picked once by `is_x86_feature_detected!` and cached (AVX2 is chosen at compile time where `+avx2` is a target feature, as in the Windows x64 build). The four call sites (`content_hash`, `discovery`, `restructure_apply`, `dbwriter` test) switched; `blake3 = "1"` is gone.
- Identical output: the 25 official test vectors (0 to 102,400 bytes) one-shot and in 1,000-byte pieces on every available backend, a 300-case `util::prop` property (lengths 0 to 70,000, up to 6 random `update` splits, SIMD against portable), and a legacy sampled-recipe test. Every bench case's digest agreed with the crate.
- Speed (M1 Pro, `shared/bench` `old_blake3`/`new_blake3` against blake3 1.8.8, medians of 9 alternating runs, load 2 to 3.5; ns per call, old/new; "faster" counts the paired rounds ours won; every digest matched):

  | Case | crate | ours | old/new | faster |
  |---|---:|---:|---:|---:|
  | 0 B | 74.5 | 72.8 | 1.02 | 9/9 |
  | 32 B | 77.2 | 74.4 | 1.04 | 9/9 |
  | 100 B | 152.1 | 143.5 | 1.06 | 9/9 |
  | 300 B | 368.9 | 353.2 | 1.04 | 9/9 |
  | 1 KiB | 1,178.7 | 1,132.4 | 1.04 | 9/9 |
  | 2 KiB | 2,422.5 | 2,142.3 | 1.13 | 9/9 |
  | 3 KiB | 3,670.1 | 2,225.3 | 1.65 | 9/9 |
  | **4 KiB** | **2,300.0** | **2,297.2** | **1.00** | **8/9** |
  | 6 KiB | 4,799.3 | 3,070.3 | 1.56 | 9/9 |
  | 7 KiB | 6,043.9 | 3,143.4 | 1.92 | 9/9 |
  | 64 KiB | 35,552 | 23,883 | 1.49 | 9/9 |
  | 1 MiB | 567,897 | 379,812 | 1.50 | 9/9 |
  | 16 MiB | 9,084,281 | 6,065,271 | 1.50 | 9/9 |
  | 30 paths of 30 to 300 B | 236.6 | 230.5 | 1.03 | 9/9 |
  | 4 KiB in 1,000 B `update`s | 4,930.2 | 4,833.6 | 1.02 | 9/9 |
  | 1 MiB in 1,000 B `update`s | 1,273,583 | 1,247,094 | 1.02 | 9/9 |
  | legacy head 1 MiB + 4 × 64 KiB + tail 1 MiB | 1,276,910 | 850,697 | 1.50 | 9/9 |

- **Exactly 4 KiB is even** (1.001x, range 0.998 to 1.003). Four chunks fill one 4-way NEON pass. That pass was 2% slower until the message loads stopped bounds-checking each 16-byte row (one length check per block instead of 16), which also took bulk from 1.33x to 1.44x. The 8-input kernel's rolled round loop now permutes the message in place between rounds (constant indices, words kept in registers) instead of indexing a schedule row chosen at run time: bulk 1.44x to 1.50x, and 384 B less code. The rest of the gap to the crate's clang-compiled C is the rotate form LLVM picks from Rust intrinsics (`ushr`+`sli` for 12 and 7). Tried and dropped: inlining the message transpose (no change), shift-xor rotations (0.94).
- Size (aarch64 release, stripped, against `main` at ed36e0d0 built the same way): engine 19,016,016 → 19,015,632 B (−384 B). `__text` is +3,136 B: the 8-input NEON kernel (3.3 KB) that gives the bulk speed has no counterpart in the crate, and the four-lane and scalar kernels stay unrolled because rolled they lost 3% to 10% to the crate; the crates that left take more than that with them. A stripped Mach-O grows in 16 KB pages, so a few bytes can move the file size by a page either way.
- Lockfiles: arrayvec, blake3, constant_time_eq, cpufeatures and rustversion are gone from the engine (72 → 67 crates), CLI, TUI and GTK lockfiles (5 each); `cargo tree -i` finds none. Notices 127 → 120 crates; Flatpak sources regenerated (220 entries).
- Not verified here: the SSE4.1 and AVX2 kernels compile and pass clippy for `x86_64-pc-windows-msvc` (with and without `+avx2`) and `x86_64-apple-darwin`, but have not run: Rosetta hung on every x86_64 binary on this machine, so the x86 test vectors run first in CI. There is no AVX-512 kernel (the crate has one), so AVX-512 hosts likely hash bulk data slower than with the crate.
- Checks: fmt, clippy `-D warnings`, 2,212 lib tests, the policy scripts, Flatpak sources, notices, docs gate. The egress digests of `content_hash.rs` and `restructure_apply.rs` were refreshed after review: their only change is the hash call, no network change.
## 2026-12-09 — SQLite built without the features FileID never uses, and with memory statistics off (`agent/sqlite-trim`)

- `fileid-sqlite` (engine, CLI, TUI, GTK) and the Windows app's `e_sqlite3.dll` no longer compile in FTS3/4, R*Tree, dbstat, soundex, column metadata or extension loading. Nothing in the engine, the apps or their SQL uses any of them; full-text search is FTS5, which stays. `SQLITE_DEFAULT_MEMSTATUS=0` drops SQLite's global memory counters, which nothing reads, and the lock taken on every allocation to keep them.
- Size: engine release binary 19.02 → 18.79 MB (−225 KB); the SQLite bench binary 2.39 → 2.15 MB (−10%).
- Speed, `shared/bench` `new_sqlite`, 12 alternating rounds against the old flags, paired medians (M1 Pro): bulk insert +6.3% (12/12 rounds faster), insert +13.4% (12/12), open +6.7% (12/12), duplicate groups +5.9% (11/12), update +2.3%, point query +1.9%, prepared lookup +1.6%, path lookup +1.2%; library page −0.0% (6/12) and restructure scan −0.2% (4/12) are even within noise. Peak RSS +0.5% better.
- Tried and not kept: `SQLITE_OMIT_DEPRECATED`, `SQLITE_OMIT_SHARED_CACHE` and `SQLITE_USE_ALLOCA` on top: 18 KB smaller still, but the sorted reads (library page, restructure scan) were 2.3–2.5% slower in 10 of 12 rounds.
- The parity battery against rusqlite's golden output still matches on every line except the compile-option names removed on purpose (`tests/parity.rs` `DROPPED`). The Windows `FileID.Sqlite` test now also asserts the dropped features are absent.

## 2026-12-09 — Camera previews read without the whole file and decoded in parallel: Sony folder scans 8x faster (`agent/raw-ranged`)

- Large camera JPEGs (over the 16 MiB pre-read cap) were read whole even when the scan decodes only their MPF preview. `decode_jpeg_mpf_preview_in_part` reads 256 KiB; when every segment through the frame header lies inside it, it finds the MPF preview there (`mpf_preview::largest_preview_range`), reads only that and decodes it through the same checks (`decode_found_mpf_preview`). Anything else reads the whole file and decides as before. All 1,871 JPEGs over 16 MiB on Adlon: 1,815 decode the identical frame read in part, 56 read the whole file (ignored test `a_jpeg_preview_read_in_part_matches_the_whole_file`).
- 339-JPEG folder, 3 alternating runs: wall 1.73–1.81 s against 6.84–8.47 s; peak RSS 608–629 against 664–806 MB; system time 0.93–0.99 against 2.2 s. Whole 723-file folder: 6.05–6.89 s against 11.8–12.7 s (and 50.3–50.7 s before this branch); peak RSS 697–710 against 680–793 MB. All 723 rows match.
- Large RAWs decoded one at a time: the decode reservation probed the file as a JPEG, found the RAW container and charged the whole 768 MB budget, like HEIC before `agent/phone-scan`. `raw_preview_reservation_for` sizes it from the embedded preview's JPEG header instead (read through `raw_preview::largest_embedded_jpeg_header`: the head plus a 256 KiB prefix of the preview), exactly as a JPEG file of that size is charged. A preview under 1,024 px, or none, keeps the whole-budget reservation. On all 1,725 Adlon RAWs the reservation read in part equals the one from the whole file.
- Same 723-file ARW folder, 3 alternating runs each: wall 11.9–12.8 s against 34.6–34.8 s with the ranged read alone and 50.3–50.7 s before either change; peak RSS 683–820 MB against 647–767 MB (more decodes in flight, bounded by the decode budget) and 705–956 MB before; system time 3.2–3.6 s against 3.7–3.8 s and 7.5 s. All 723 rows match.
- A camera RAW over the 16 MiB pre-read cap was read whole (40–54 MB per Sony ARW on Adlon) only to find and decode its embedded JPEG preview. `decode_raw_preview_at_least` now reads a 256 KiB head (4 MiB when the IFD or box walk reaches past it), then only the preview's byte range (`raw_preview::largest_embedded_jpeg_ranged`). A candidate past the head is checked on a 256 KiB prefix before it is read whole, so the lossless sensor strip is never read to be rejected. If the walk still reaches past the head, or nothing is found, the whole-file read runs as before. The RAW thumbnail path (`shell::decode_upright`) takes the same route.
- Equivalence on all 1,725 RAWs on Adlon (1,721 ARW, 4 DNG; ignored test `a_raw_read_in_part_matches_the_whole_file`): 1,723 byte-identical previews and orientations, 2 with no preview either way, 0 that needed the whole-file fallback. Bytes read 10.1 GB against 81.6 GB (−88%).
- Scan of the 723-file ARW folder (382 ARW over 16 MiB, 339 JPEG; isolated state, alternating, 3 runs each, M1 Pro): wall 34.8–34.9 s against 50.3–50.7 s (−31%); system time 4.1 against 7.5 s; peak RSS 640–651 against 705–956 MB; peak footprint 630–726 against 719–968 MB. The 723 rows match on content hash, capture time, camera and perceptual hash.
- Tried and not kept: a global allocator that maps blocks ≥ 2 MiB from the OS. Footprint on the ARW folder fell to 184 MB (from 690–790 MB) but wall time rose 2%: 3.3 M minor faults against 0.54 M. With a reuse cache whose free pages are marked `MADV_FREE_REUSABLE`, faults came back to baseline but the `madvise` calls cost the same 1–2 s of system time. See `DECISIONS.md`.
- Adlon stayed mounted read-only; stat manifests of `Camera/` (all RAWs) and the scan folder were identical before and after.

## 2026-12-09 — Old-against-new benchmarks for fileid-meta, fileid-audio and util::uuid, and the gaps closed (`agent/slow-paths`)

- `shared/bench` gains `old_meta`/`new_meta`, `old_audio`/`new_audio` and `old_uuid`/`new_uuid` (kamadak-exif 0.6.2, symphonia 0.5.5 behind the engine's frozen `container_guard`, uuid 1.29.3), bench-only. Full report: `~/FileIDDev/briefs/i5/bench-rest.md`; Adlon stayed read-only (stat manifests of 16,663 files identical before and after every pass).
- On Adlon: fileid-meta 8.0x faster per image (1.89 against 15.17 µs, 14,647 images, 0 output differences), heap peak per read 12 KB against 4.2 MB; fileid-audio 3.8x faster through the file (36.6 against 139.0 µs, 2,016 files; 2,014 identical, the other 2 are voice memos the old guard refused and now get tags), peak RSS 116.8 against 232.7 MB.
- Gaps found and closed here (medians, alternating runs):
  - `util::uuid`: parse 125 → 5.0 ns (uuid 5.4), invalid text 124 → 4.0 ns (uuid 65), hyphenated format 189 → 8.6 ns (uuid 8.6), simple 179 → 6.3 ns (uuid 6.3), `new_v4().to_string()` 1,242 → 1,012 ns (uuid 1,010). Digits decode and encode with branch-free arithmetic the compiler vectorises; a differential test checks every single-byte substitution against the digit-by-digit definition.
  - fileid-audio Ogg: `.ogg` 28.4 → 9.1 µs (old path 17.2), `.oga` 23.3 → 6.9 (9.5), Opus 6.2 → 3.1 (5.6). The page CRC folds eight bytes per step from a static slice-by-8 table, and the segment table is one read.
  - fileid-meta JPEG on the 5,237-file mix: 6.54 → 1.85 per JPEG (kamadak 6.34), from finding the next 0xFF eight bytes at a time.
  - fileid-audio CAF: 1.01 → 0.98 µs (old path 1.01), from matching keys without a lower-cased copy.
- Left worse: one 290-byte AIFC with an ID3 chunk after `SSND`, 1.83 against 1.06 µs, because it now reads that tag (symphonia returned none). Scan RSS from malloc's large cache is a NEXT item.

## 2026-12-09 — Phone-photo folder scanned 8x faster on the plain engine: HEIC no longer decodes one at a time (`agent/phone-scan`)

- **Cause.** The plain engine (no `apple-adapters`) scanned `/Volumes/Adlon/File Cabinet/Adam/2024/Photos` (857 files, 719 HEIC) in about 1,000 s. Every HEIC took the whole 768 MB decode budget (`unwrap_or_else(|| budget.capacity())`: no header probe knew a HEIC's size), so the decoder pool decoded one HEIC at a time. Each decode on the Mac was `sips` writing a full-size PNG (0.8 to 1.7 s, two thirds of it PNG compression) and `fileid-image` decoding it. The engine log showed one HEIC finishing every 1 to 1.7 s. No models were installed in that run, so this is decode alone.
- **Fix.** `heif_decode_reservation_for` reads the largest `ispe` from the HEIF `meta` box (pre-read bytes, or a 4 MiB head) and reserves 12 bytes per pixel: 146 MB for 12 MP, 294 MB for 24 MP, so 5 or 2 decode at once. All 719 HEICs on the folder parse. The plain Mac engine's `sips` writes BMP instead of PNG. That is faster, and the frame is now upright and sRGB. The PNG had kept the rotation as `eXIf` and P3 as an ICC profile, neither applied, so portrait photos reached every model sideways (a 4032x3024 frame for a 3024x4032 photo). The BMP is pixel-identical to the PNG after `sips --matchTo sRGB` and a 90-degree turn.
- **Measured** (M1 Pro, medians of 3, alternating, load 3 to 10). On a 91-file subset copied to the internal SSD (60 HEIC, 20 JPEG, 10 PNG, 1 WebP; 10 decoders): base 88.4 s, reservation only 32.1 s, BMP only 23.6 s, both 9.0 s (9.8x). Engine peak RSS about 520 → 780 MB, because HEICs now decode in parallel. Full folder on Adlon (8 decoders, removable): 120.3 s, 7.1 files/s, against 983 to 1,044 s in the bench lane's 10 runs (8.3x). Load 6.1 → 10.0 during the run.
- **The 2 failures** are `Chicago/2024-03-28_Chicago_002.jpg` and `Pics/2024-03-28_Pics_641.jpg`. Each starts with a 1,549-byte Google "Error 401" HTML page followed by a JPEG, so neither is a valid image and `sips` cannot read them either. They fail the same way before and after ("unknown image format"). This is not a bug.
- **Who hits it.** The reservation applied on Windows (WIC), Linux (`heif-dec`) and the plain Mac engine that the CLI and TUI spawn. The Mac app's engine (`apple-adapters`) decodes through ImageIO and never took this path. The BMP change is Mac-plain only. Windows and Linux HEIC throughput is still unmeasured.
- Checks: fmt, clippy `-D warnings`, 2,204 lib tests, egress gate (the `shell/mod.rs` digest was refreshed after review: no network change) and docs gate. Adlon was mounted read-only throughout; the folder's stat manifest (1,241 entries) was the same before and after.

## 2026-12-09 — Windows app builds its own `e_sqlite3.dll` (`agent/own-e-sqlite3`)

- `platforms/windows/src/FileID.Sqlite/FileID.Sqlite.Native.targets` compiles `e_sqlite3.dll` with MSVC from the vendored SQLite 3.54.1 in `shared/crates/fileid-sqlite` during the normal MSBuild build (x64 and arm64, `/O2 /Gy /Gw /MT /guard:cf /Brepro`, `/CETCOMPAT` on x64, the engine's `-D` flags plus `SQLITE_API=__declspec(dllexport)`). `SQLitePCLRaw.lib.e_sqlite3` (a prebuilt SQLite 3.53.3) is gone; the app and the engine now ship one SQLite version.
- Measured: DLL x64 1,978,880 → 1,821,184 B (−8.0%), arm64 1,814,528 → 1,656,320 B (−8.7%). Hosted CI jobs 8:38 (x64) and 4:31 (arm64), inside the 8:32–11:03 and 4:21–4:54 of the five previous runs; the Debug step grows by 12–28 s because SQLite compiles once per job.
- Checks: app x64 and arm64 (build, publish, `FileID.Sqlite.Tests` with a new version-and-flags test, App and IPC tests, smoke) and the Store MSIX pass; `windows-app.yml` now checks the published DLL's presence, machine type and version, and `publish-store.ps1` requires it in the MSIX.
- Differences from the package's build: the engine's flags, so double-quoted string literals are accepted (the package had `DQS=0`); no geopoly, session, preupdate hook, snapshot or math functions (the app's SQL uses none); DBSTAT, STAT4, SOUNDEX, API_ARMOR and LOAD_EXTENSION compiled in, with extension loading still off at run time. A developer building the app now needs the VS C++ tools for the target architecture, which the engine already needed. The MSI is built only in release runs and was not exercised here.

## 2026-12-09 — proptest replaced by an in-tree property-test helper (`agent/proptest`)

- `platforms/windows/src/engine/src/util/prop.rs` (202 lines, 50 of them its own tests; compiled only for tests) replaces the `proptest` dev-dependency in the 15 property tests in `ipc`, `pipeline::dbwriter`, `pipeline::face_clustering`, `util::hmac`, `util::path_safety` and `util::zip`. It has a splitmix64 generator, integer, byte, `Vec`, alphabet-string and non-control-character generators, and `check(name, cases, generate, property)`.
- Every property still runs 256 cases with the same lengths and character classes. Strings draw a third of their characters from the class's punctuation, and non-control text draws a fifth from characters that break escaping (`"`, `\`, U+2028, U+FEFF, U+202E, 🕴), close to proptest's own bias. The four saved proptest counterexamples now run as explicit cases, and `proptest-regressions/` is gone.
- Failures are not shrunk any more. A failure prints the test, case number, seed and full input, and `FILEID_PROP_SEED=<seed>` replays that input as case 0.
- Engine lockfile 117 → 72 crates (proptest, rand, rand_core, rand_xorshift, regex-syntax, getrandom 0.4, wasip2/wasip3, the wit-bindgen and wasm-encoder chain, serde and serde_json among them); notices 166 → 127 crates. No serde is left in the engine lockfile.
- Measured on the same machine (load 4–12): a clean `cargo test --lib --no-run` 120.3, 119.6, 119.4 s → 117.6, 117.0 s, compiling 52 → 41 crates; an incremental rebuild after touching `lib.rs` 4.99 → 4.80 and 5.02 s (best of 3 per set, within noise); the test binary 60.2 → 58.6 MB. The 15 properties take 4.28 → 4.24 s run serially and 3.34–3.39 s → 3.36–3.38 s in parallel (best of 5); `row_count_equals_distinct_paths` is 3.33 s of that on both.
- `cargo test --lib`: 2,206 passed (2,202 before, plus 4 tests of the helper), 25 ignored.

## 2026-12-09 — `compute_dhash` without the temporary image (`agent/dhash-stack`)

- `compute_dhash` samples the 9x8 grid straight from the source rows (same `f32` index math as `resize_rgb_nearest`) instead of allocating a 216-byte `Vec` per call. 260 → 100 ns per hash at every size (2.6x, alternating runs, load 6). A new test checks it bit for bit against the resize-then-compare definition on 210 sizes from 1x1 to 4032x3024, with random pixels and trailing bytes.

## 2026-12-09 — criterion replaced by an in-tree bench timer (`agent/criterion`)

- `platforms/windows/src/engine/benches/harness/mod.rs` (about 80 lines) replaces the `criterion` dev-dependency for the two engine benches. `cargo bench` measures (300 ms warm-up, about 3 s of samples, median and range per call); `cargo test --benches` runs each case once.
- The timer calls the measured closure out of line. Inlined into the timing loop, LLVM removed the per-call `Vec` allocation in `compute_dhash` and reported 160 ns where criterion, a plain loop and the app all pay 260 ns.
- Measured against criterion on the same machine: `dhash/256x256` 260.0 vs 263.3 ns, `resize_rgb_nearest` 122.5 vs 121.1 ns, 5K-face clustering 772–811 vs 780–830 ms (alternating runs, same within noise). Bench binaries 2.53 MB → 0.45 MB and 2.65 MB → 0.59 MB; rebuilding the bench targets 19 s → 8 s; a full bench run 48 s → 12 s and 14 s → 9 s. A clean build of everything is 389 vs 395 s (load 8–16), dominated by the engine's fat LTO.
- Engine lockfile 147 → 117 crates; notices 196 → 166 crates. serde stays in the engine lockfile only under proptest → rand → getrandom 0.4's wasm-only `wit-bindgen` path, which no FileID target compiles.
- `gen_third_party_notices.py --refresh` now drops crates that no lockfile lists and writes the committed two-space format (it never pruned, and rewrote the whole file with one-space indent); `--check` fails on a crate in no lockfile.

## 2026-12-08 — integrate-7: rusqlite replaced by fileid-sqlite (`agent/integrate-7`)

- `shared/crates/fileid-sqlite` binds the subset of the SQLite API FileID uses. Every unsafe block documents its invariant. It vendors the SQLite 3.54.1 amalgamation, byte-identical to libsqlite3-sys 0.40.0's with the same `-D` flags (the object disassembles identically), compiled with `cc`. This also drops pkg-config, vcpkg, rsqlite-vfs and sqlite-wasm-rs. The vendored C is about 10 MB in the repo.
- A first cut put every statement in the implicit cache, making one-shot statements 23 to 64% slower. Statements now enter the cache only on their second run.
- Measured (medians, load under 6): execute insert 2.14x, point read 1.91x, update 1.94x, optional path lookup 1.58x faster; Adlon scan 4,171 → 4,202 files/s; stripped engine −33 KB; resolved crates engine 85 → 71, CLI and TUI 83 → 69, GTK 136 → 126; notices 210 → 196 crates.
- Worse, all under 2% and consistent with code layout (a sort that runs no binding code moved +2% on identical SQLite code): sorted page +0.3%, duplicate grouping +0.5%, whole-process engine launch +1.3/+1.9/−1.8% across three sets, scan peak RSS +0.7% (−2.1% in the previous set).
- Correctness: the 454-line parity battery is byte-identical to the rusqlite golden; databases open in either build; the Adlon scan DB is identical row for row (70,434 rows, 24 FTS queries); CLI output and IPC errors are unchanged; engine 2199/2236 tests and conformance 127/127 + 162/162 pass. Adlon was read-only (6,058-entry stat manifests unchanged).

## 2026-12-08 — integrate-6: serde and serde_json replaced by fileid-json (`agent/integrate-6`)

- `fileid-json` (zero dependencies, no unsafe): a `Value` with sorted-key objects, a strict RFC 8259 parser (no panics, depth limit 127, no input-sized allocations), a writer byte-identical to serde_json, and `object!` / `string_enum!` / `tagged_union!` macros in place of serde derive. `gen_ipc_dtos.py` emits the macros.
- Wire goldens recorded with serde first (`shared/test-corpus/json-wire`): 224 commands, 212 events, 655 malformed commands, 199 stored files. Two recorded differences: five 17-digit floats now re-encode exactly as sent (serde was 1 ULP off), and 19 malformed commands that send a struct as an array get "invalid type: sequence" instead of "invalid length".
- Floats use a safe-Rust port of Żmij (MIT, the algorithm serde_json 1.0.157 uses): zero differences over all 2^32 f32, 100M random f64 and f32, and 42.9M edge f64 patterns. f64 1.00 to 1.25x and f32 1.11 to 2.47x faster than serde_json.
- Measured (medians of 7, load under 6): typed events encode 1.83x and decode 1.18x faster, commands decode 1.08x faster, a 50k-move restructure plan writes 1.57x faster; stripped engine 16.31 → 15.96 MB, CLI 6.25 → 6.00, TUI 5.57 → 5.33, GTK 7.80 → 7.52 MB.
- Unique normal-closure crates: engine 54 → 44, CLI 52 → 42, TUI 52 → 42, GTK 94 → 89. The only thing worse: commands parsed into a `Value` use 30 KB more peak memory (of 73.5 MB, 0.04%).
- Tests: engine 2199 (default) and 2236 (`apple-adapters,test-trash-root`), CLI 79, TUI 120, GTK 359; conformance 127/127 plain and 162/162 hosted.

## 2026-12-08 — integrate-5: tokio, tract, ratatui, Microsoft.Data.Sqlite, anyhow and swift-transformers replaced; RAM++ +14.5%; five bugs fixed (`agent/integrate-5`, PR #394)

- **Replaced (every lane captured goldens or differential outputs from the old dependency before switching):**
  - anyhow → `util::error` (same error text byte for byte).
  - swift-transformers → `FileIDTokenizer` (Swift pins 12 → 4).
  - tokio → `fileid-rt`; `fileid-http` on std sockets and `rustls::StreamOwned`. Conformance 127/127 plain and 162/162 app-hosted; speed medians against tokio still to collect (`NEXT.md`).
  - tract, ndarray and log → `fileid-nn`, a dependency-free ONNX runtime. Faster than tract on all seven models, lower peak RSS (RAM++ 4.2 → 2.2 GB), face mesh bit-exact with ONNX Runtime 1.22.
  - ratatui and crossterm → `platforms/tui/src/term` (34 screens x 6 sizes unchanged; frame 699 → 358 µs).
  - Microsoft.Data.Sqlite → `FileID.Sqlite` over the same e_sqlite3 (managed SQLite DLLs 663,552 → 86,016 B on x64).
- **Size and closure:** unique normal-closure crates engine 133 → 54, CLI 60 → 52, TUI 106 → 52, GTK 101 → 94; `THIRD_PARTY_NOTICES.txt` 363 → 211 Rust crates. Stripped engine 38.4 → 17.35 MB (owned-nn lane measurement).
- **Speed:**
  - RAM++ on MLX: fused window-attention and LayerNorm Metal kernels, 9.95 → 11.39 img/s at batch 8, logits bit-identical on 786 photos; a 983-photo Adlon folder scans in about 116 s (was about 128 s).
  - Mac documents pass: four BGE sessions sharing one weight copy, 47 → 68 files/s with identical embeddings (4 sessions 240 MB on fileid-nn vs 767 MB on tract).
- **Bugs fixed, each with a test that fails without the fix:**
  - `util::parallel`: a late worker could take a slot of the next job, hanging the caller or letting it return while the worker still wrote its stack (old pool: 5 hangs and 1 segfault in 6 runs).
  - Scan: a refused (empty or relative) root sent `scanComplete` while still holding the scan slot, so an immediate restart was refused as already running (found by Windows conformance).
  - Linux `run_output_bounded` dropped output already read when a child closed stdout before exiting.
  - `fileid-http`: the total request timeout did not bound connecting (a stalled TLS handshake with a 150 ms limit waited 30 s).
  - CI: `llm-vulkan.yml` never parsed (#392); the self-hosted Windows runner lost rustup (#393), which hid Windows engine results from 2026-12-02 to 2026-12-08.
- **Adlon:** every lane mounted `/Volumes/Adlon` read-only and checked stat manifests before and after; no change.
- **Not seen yet:** the AVX2 kernel, the TUI's Windows terminal code and fileid-rt's Windows child watcher run first on hosted x64 CI; nothing has run on Windows or Linux hardware.

## 2026-12-08 — integrate-4: inflate/PNG decode speedup, ANN scratch reuse, GTK ReadOnlyGate (`agent/integrate-4`)

- **`fileid-zip` (`inflate.rs`) & `fileid-image` (`png.rs`)**:
  - Raised `LIT_FAST_SIZE` (`1<<10` -> `1<<11`), `DIST_FAST_SIZE` (`1<<8` -> `1<<9`), tagged fast literal entries (`FAST_LIT_BIT`), batched up to 4 fast literals per loop via `refill_fast` without discarding the following peeked entry, and unrolled the first 16/8-byte `copy_match` step. Paired `shared/bench` medians (`load < 6`, 7 reps): `text_whole_mb_s` `1180.16 -> 1277.11 MB/s` (`+8.2%`), `text_stream_mb_s` `1177.78 -> 1270.16 MB/s` (`+7.8%`), `inflate_whole_mb_s` `1618.44 -> 1684.57 MB/s` (`+4.1%`), `docx_read_ops_s` `3446.00 -> 3571.06 ops/s` (`+3.6%`). (`1<<11` beat `1<<12` across the zip benchmarks.)
  - Added SWAR `add4`/`avg4` (`u32`) specializations for PNG Sub (`bpp=4`) and Avg (`bpp=3, 4`) unfiltering plus exhaustive tests. Paired `photo.png` medians: decode `30.79 -> 29.50 ms` (`-4.2%`), triangle `31.28 -> 29.91 ms` (`-4.4%`), lanczos `35.89 -> 34.60 ms` (`-3.6%`).
- **`fileid-ann` (`search.rs`, `lib.rs`) & `shared/bench/new`**:
  - Added `Scratch::found: Vec<u64>` reuse in `search_layer` and reused `query`, `nearest`, `chosen`, `candidates`, and `kept` buffers across nodes/layers in `Index::insert_all`, preserving determinism and recall. Wired `util/sha256.rs` + `dep:ring` into `shared/bench/new` so `--features ann` builds again.
  - Paired `ann-small` medians (`load <= 6.0`, 7 reps): build times improved across all 4 sizes (`1000x128`: `0.0261 -> 0.0258 s`, `1000x512`: `0.0584 -> 0.0572 s`, `10000x128`: `0.4792 -> 0.4668 s`, `10000x512`: `1.3789 -> 1.3743 s`), and `10000x512` query p50 improved `-7.3%` at `ef=32` (`66.7 -> 61.8 us`), `-18.9%` at `ef=64` (`113.9 -> 92.3 us`), `-7.1%` at `ef=100` (`149.9 -> 139.2 us`), and `-19.1%` at `ef=200` (`353.4 -> 285.9 us`).
- **GTK `ReadOnlyGate` (`platforms/linux/src/app/src/read_only_gate.rs`)**:
  - Ported prefix `ReadOnlyGate` with headless unit tests and wired Move/Trash control disabling + reason tooltips into Restructure, Cleanup, and Best Takes via `RootsList` (`359 passed; 0 failed; 12 ignored`, `engine_client.rs` untouched).
- **Adlon read-only CLI check**:
  - Rebuilt release `fileid` CLI and scanned `/Volumes/Adlon/Camera` (`4,832` files indexed in `459 ms`, `0` failed, `diff == 0` across `195,314` `stat` entries).

## 2026-12-07 — integrate-3, part 3: owned crates, GRDB & clap removed, fat LTO, prefill speedup, Adlon read-only acceptance (`agent/integrate-3`, PR #390)

- **Owned replacements & dependency cuts:**
  - Merged `owned-chrono`, `owned-sync` (`parking_lot` + `rayon` removed from `parallel.rs`), `fileid-image` (`image` removed across 32 engine files; PNG unfilter/compaction speedup + paired bench), `llm7-metal`, `llm7-agree`, `llm7-throughput`, `llm7-vulkan-vision`.
  - Replaced `tracing` / `tracing-core` across 88 Rust files with zero-dependency `#![forbid(unsafe_code)]` `shared/crates/fileid-log` (8-thread 400k burst benchmark: `9.35M vs 3.52M` producer events/s, `4.78M vs 0.34M` end-to-end events/s, `500 ns vs 1834 ns` p50).
  - Replaced `GRDB.swift` in `platforms/apple` with native `SQLite3` (`SQLiteReadDB.swift` + `SQLiteTestWriter.swift`; WAL 6-reader pool, `localizedStandardCompare` collation, `sqlite3_interrupt` cancellation). Resolved to `12` Swift packages (down from `13`), with all 3 Swift test suites passing (`SharedTests`: 131, `FileIDAppTests`: 455, `AppleKitTests`: 124) plus debug, release, and `-DFILEID_APP_STORE` builds.
  - Replaced `clap` in `platforms/cli` with a zero-dependency parser (`args.rs`) and enabled `lto = "fat"` + `codegen-units = 1` in `platforms/cli` and `platforms/tui`. Removed unused `0BSD` / `Unicode-DFS-2016` allowances in `deny.toml` and `preserve_order` on `serde_json` in the engine.
  - **Unique normal-closure crate counts:** `engine`: **133** (from 195), `cli`: **60** (from 123), `tui`: **106** (from 169), `linux`: **101** (from 177); `rust-crates.json`: **363** crates.
- **Stripped release binary sizes (`strip-release.sh` + `check_binary_privacy.py` clean):** `FileIDEngine` `38,540,144` bytes, `FileID` Mac binary `9,663,000` bytes, `fileid` CLI `6,439,872` bytes (down from `7,965,304` via fat LTO + removing `clap`, -19.2%), `fileid-tui` `5,894,208` bytes (down from `6,949,880` via fat LTO, -15.2%).
- **`fileid-llm` speed & Metal:** Skips last-layer Q/attention/`wo`/FFN work for non-final prompt rows (and all rows when logits/traces are not requested) in `decoder.rs`, tested against incremental single-token decode across `Q8_0` and `F16` (`--features metal` and default suites passing).
- **Adlon external drive read-only acceptance (`/Volumes/Adlon`, pre/post `stat` manifests verified `diff == 0`):**
  - Model-free `fileid` CLI release scan of `/Volumes/Adlon/Camera`: `4,832` files (`201 GB`) indexed in `467 ms` (`0.68 s` wall time, `11.8 MiB` peak footprint, `5.8 MiB` DB); `search` (`0.00 s`), `dedupe --exact` (`217` groups), `restructure --plan` (`4,832` moves).
  - Real `FileIDEngine` IPC acceptance across `/Volumes/Adlon/File Cabinet/Audio` (`323` files in `0.91 s`), `/Volumes/Adlon/File Cabinet/Shared Documents & Resources` (`5,156` files in `4.09 s`, `1,260` files/s), and `/Volumes/Adlon/Camera` (`4,832` files in `252.95 s` over USB RAW/video): **`10,311` files indexed, `0` failures**, `30,748` tags, `3,253` `doc_text` rows, `29.1 MiB` catalog DB, clean shutdown (`0.07 s`) + reopen, `rootsList` accurately flagging all 3 roots `readOnly = true`, and `conformance.py` (`127 pass, 0 fail, 38 skip` for host-adapter/trash-root/model-gated cases).

## 2026-12-03 — integrate-3, part 2: Gemma vision speed, own logger, pdfium removed, policy green, TensorFold head-to-head (`agent/integrate-3`, draft PR #390)

- **Merged:** `llm7-gemma-speed`, `owned-logging` and `owned-pdf-render`.
  - Gemma 3's vision tower uses tiled attention. It is about 4.5 times faster on the CPU, with bit-identical output.
  - `logging::Logger` replaces tracing-subscriber, tracing-log and tracing-attributes in the engine, CLI, TUI and GTK app. Golden tests pin the old output byte for byte. The GTK app also drops async-channel for its own `channel.rs`.
  - pdfium-render and the shipped `pdfium.dll` are gone. Windows draws PDF pages with `Windows.Data.Pdf`; the Mac keeps PDFKit. Regression: Windows has no PDF text fallback for files `fileid-pdf` declines (in `NEXT.md`).
- **Policy.** All 32 policy steps and the script tests pass. Two real fixes:
  - an audited refresh of the egress digests (`shell/mod.rs`, `shell/video.rs`, `commands/trash.rs`, `models/vlm_server.rs`, and the GTK `engine_client.rs` and `tabs/settings.rs`). No file gained network or process code.
  - the `fileid-llm` Vulkan loader joined the reviewed inventory: it opens the OS Vulkan loader by name, with no sockets or processes.
- **TensorFold head-to-head** on the M1 Pro (indicative; load 15 to 142). TensorFold 1.3.8 ran at about 0.5 to 0.7 times MLX and llama.cpp Metal. It cannot read GGUF or run Qwen3-VL. The table and the ideas taken are in `OWNED-STACK.md`.
- **Plan.** `shared/docs/OWNED-STACK.md` holds the dependency plan, the next steps and the LLM speed plan. Lanes running: chrono (done, merge pending), llama.cpp agreement, batched decode with prefix reuse (done, merge pending), vision towers on Vulkan, `image`, `rayon` and `parking_lot`, and a Metal backend.

## 2026-12-03 — integrate-3: LLM families, media decoders, JPEG and small crates in one branch (`agent/integrate-3`)

Lanes merged on top of `main` (PR #389): llm4-x86, llm4-speed, llm4-agree, media3-copy, media3-opus, media3-vorbis, llm6-quants, llm6-qwen25-pixtral, llm6-vulkan, llm6-gemma3, media4-mp3, media4-vp9, media4-vp8, p-jpeg, p-split and owned-small-2.

- **fileid-llm** loads Qwen3-VL, Qwen2.5-VL, Mistral with the Pixtral projector, and Gemma 3. It covers every quant type in scope (Q4_0, Q4_1, Q5_0, Q5_1, Q8_0, Q4_K, Q5_K, Q6_K, BF16, F16) and has an optional Vulkan backend that loads the OS loader at run time.
  - New: several images in one request (`describe_many`, `Runtime::describe_many`). On a two-image request the prompt token counts match llama-server b12774 exactly: Qwen3-VL 2B 982, Qwen2.5-VL 7B 1167, Mistral 1196, Gemma 3 4B 535. The text is the same in substance.
  - The engine's `own-llm` path serves every image of a request in process, and off the Mac tries Vulkan first (`FILEID_OWN_LLM_VULKAN=0` turns that off). `own-llm` stays off by default (gate in `~/FileIDDev/briefs/runtimes/LLM-SCOPE.md`).
- **Fixes made while merging.** The details are in `DECISIONS.md` 2026-12-03.
  - The Gemma projector loads the published mmproj.
  - VP9 key frames are wired into the engine.
  - MP3 in Matroska honours CodecDelay.
  - Speech windows are cut on ffmpeg's sample grid.
  - The merged `fileid-video` lanes build, lint and test together.
  - A stale Q6_K refusal is gone from the Vulkan path.
- **Media.** These now decode in process:
  - MP3 (files, Matroska, MP4);
  - Opus and Vorbis;
  - VP8 inter frames;
  - VP9 key frames;
  - Motion-JPEG.
  
  The p-jpeg lane brings `fileid-jpeg`. The p-split lane puts tract and ndarray behind the engine's `ml` feature, so the CLI, TUI and GTK app build without them.
- **Small crates.** walkdir, base64 and async-channel are replaced in the engine, CLI and `fileid-http`, each faster than the crate it replaced.
- **Gates (Mac).** Run with an isolated HOME, catalog and models:
  - Swift debug and release builds and `swift test`;
  - every shared crate: fmt, clippy with all features, release tests;
  - engine: fmt, clippy (plain, test-trash-root, apple-adapters, own-llm, no-ml), tests (plain, apple-adapters, own-llm), release and hosted builds, conformance (plain and hosted);
  - CLI, TUI, GTK: clippy and tests;
  - the policy scripts.
  
  Hosted CI is the proof for Windows and Linux.

## 2026-12-02 — Models-only, lane "ocr": no system tesseract (`agent/models-only-ocr`)

- **Removed** the Linux `tesseract` shell-out, the AUR optdepend and the docs that told users to install it.
- **Linux text reading** goes through the installed vision model in Deep Analyze (widened to screenshots and scans); scans carry no inline OCR. Settings has a "Text in images" card that says unavailable, with the reason, until a vision model is installed.
- **Tests:** generated-image tests, and an ignored model-gated test (`FILEID_OCR_VLM_MODEL`). **CI must prove:** the Linux engine and GTK app build, and the model-gated test on a machine with a model and llama-server.

## 2026-12-02 — Windows ARM64 gets the llama.cpp runtime (`agent/models-only-arm64`)

- Upstream publishes `llama-b12774-bin-win-vulkan-arm64.zip` (SHA-256 `f361ee4f...e9e53`, PE machine 0xAA64, no `llama-connect.exe`), so nothing is built in CI. `fetch-store-runtimes.ps1` takes `-Architecture x64|arm64` and pins both archives; `publish-bundle.ps1` stages and PE-checks it for win-arm64 (MSI and setup bundle); the MSI wixproj now requires `llama-server.exe` on both platforms; `publish-store.ps1` accepts `arm64` and `verify-store-package.ps1` checks the engine and llama-server PE machine against the manifest architecture.
- Not run here (no pwsh, no Windows): CI or a Windows host must prove an ARM64 `publish-bundle.ps1` run, `publish-store.ps1 -Architecture arm64`, and llama-server starting on ARM64 hardware.

## 2026-12-02 — Face grouping is opt-in (`agent/face-optin`)

Owner decision (option A): no commercially clean face model exists, so the face models leave the default install. Details and reasoning: `DECISIONS.md` 2026-12-02.

- **Contract.** IPC 1.32.0: `ModelCatalogItem.termsText` and `termsAccepted`, role `faces`, catalog actions `acceptFaceGrouping` and `removeFaceGrouping`. Rust DTOs regenerated; the C# and Swift mirrors updated, with C# schema tests.
- **Engine.** `models/face_grouping.rs` holds the note and the policy; `commands/face_grouping.rs` and `db/face_data.rs` record the acceptance and remove face grouping (models in both layouts, face rows, people, suggestions, crops, the face refresh job, the acceptance) in one transaction. Prewarm of any face model is refused until the note is accepted. Scans load and store faces only when face grouping is installed.
- **Apps.** One Face grouping card on the People page and in Settings (Mac SwiftUI, WinUI code-built control, GTK widget); Welcome no longer downloads faces; an install from before this change keeps working and asks Keep or Remove face data once on the next launch. CLI `models download` asks for the note, `--all` skips faces, the TUI no longer downloads them.
## 2026-12-02 — The owned stack lands on the integration branch (`agent/integrate`, PR #388)

Since 2026-12-01 the owner has asked for two things: every feature must work with only models downloaded, and FileID's own code should replace third-party code wherever it can be shown to be faster and smaller, while OS frameworks, model runtimes, vetted crypto and TLS, SQLite and the native UI toolkits stay. `agent/integrate` carries the merge of those lanes on top of `agent/modernize` (PR #374) and `agent/commercial-clean` (PR #375): `agent/own-pdf`, `agent/own-video`, `agent/runtime-gaps`, `agent/lean`, `agent/wave3` and `agent/owned-perf`. Each lane has its own entry below or a paragraph in `DECISIONS.md`; this entry is the map.

- **What is ours now.** `shared/crates/` holds six path crates, each with its own tests and fuzz tests and no runtime dependencies: `fileid-http` (HTTP/1.1 over rustls, replaces reqwest), `fileid-ann` (HNSW index, replaces instant-distance), `fileid-pdf` (PDF text, page count and metadata), `fileid-video` (video demuxers and royalty-free key-frame decoders), `fileid-audio` (audio tags, replaces symphonia) and `fileid-meta` (EXIF and a small XML tokenizer, replaces kamadak-exif and quick-xml). Inside the engine, small modules replaced jwalk (`util::walk`), sysinfo (`platform::mem`), tracing-appender and the JSON half of tracing-subscriber (`logging::rolling`, `logging::json_lines`), hex (`util::hex`) and uuid (`util::uuid`). `crossbeam-channel` went with std channels. `ARCHITECTURE.md` has one paragraph on each crate.
- **Unique normal-closure crates** (`cargo tree -e normal --prefix none | sort -u | wc -l`), `agent/modernize` to `agent/integrate`: engine 387 to 235, CLI 396 to 236, TUI 434 to 279, GTK app 442 to 293.
- **Faster and smaller, measured.** Harness `shared/bench` (dev only, not in CI), medians of 7 runs with the in-house and old binaries alternating, started only when the one-minute load average was under 6. In-house against the code it replaced: hex 1.3x to 3.2x faster at the same stripped size; memory probes 1.3x faster for totals and 41x faster for process size, binary 0.905; logging 1.8x to 2.4x more events a second, 0.36x to 0.54x the latency, binary 569,392 against 1,215,024 bytes (0.469); directory walk 1.00x to 1.04x the files a second (a tie on speed) at 0.62x to 0.67x the peak memory and a binary of 0.802; `fileid-ann` builds 7x to 25x faster on one thread and answers 1.1x to 2.6x faster, binary 0.731; `fileid-http` 2.37x faster on one stream at 0.38x the CPU a GiB, binary 0.628; `fileid-pdf` 2.1x faster than pdfium and 5.1x faster than PDFKit on 677 system PDFs, 0.130 of the size once libpdfium is counted; `fileid-video` probes in 0.016 to 0.8 ms against 33 to 38 ms for ffprobe. Honest limits: the walk is a tie on speed, `fileid-ann` builds 1.10x slower than instant-distance on all cores at 100,000 x 512 (the engine builds on one thread), the video crate decodes Motion-JPEG and VP8 but not H.264, and the first logging pass lost on speed before the optimisation pass fixed it. Not every record was taken under load 6; the report in `~/FileIDDev/briefs/owned/BENCH.md` gives the count per component.
- **Release binaries ship stripped.** rustc's own strip failed silently on the Mac toolchain (its `rust-objcopy` cannot find `libLLVM.dylib`), so binaries kept all their symbols. `shared/scripts/strip-release.sh` strips explicitly and `check_binary_stripped.py` fails a release that keeps symbols. Mac engine 55,302,016 to 40,866,616 bytes, CLI 45,952,488 to 30,393,824, TUI 43,578,968 to 28,501,088.
- **Models only.** The aim is that a user downloads models and nothing else. Windows: the x64 MSI and setup bundle now carry the pinned llama.cpp Vulkan runtime that the Store package already had; the CUDA path and `whisper-cli` are gone. Mac: `assemble_app.sh` fails without `mlx.metallib`, and Deep Analyze renders PDF pages through PDFKit (it used to look for a pdfium the app does not ship). Linux: the packages still carry no pdfium, so PDF page images fail per file with a plain message while PDF text now works through `fileid-pdf`; staging a pinned pdfium needs a networked download to record its digest (`NEXT.md`).
- **Commercially clean (PR #375).** The licence audit found the face models (SFace, YuNet) as the one real exposure, because of what they were trained on. A personal face adapter, off by default, learns only from the user's own confirmations (catalog v42). Every catalog model's recorded licence is checked offline in CI; FFmpeg and OpenH264 are barred from any release recipe; the CUDA redistribution path is deleted. `DECISIONS.md`, 2026-12-01.
- **Videos and PDFs.** On the Mac, mkv, avi and webm videos AVFoundation cannot open get a preview from `fileid-video` plus VideoToolbox (47 of 49 real videos have one, up from 45). The engine reads PDF text with `fileid-pdf` first and falls back to PDFKit or pdfium on any error, an encrypted file, a file over 64 MiB or text with no Unicode mapping.
- **Dependency updates.** pdfium-render 0.9, rusqlite 0.43, parking_lot 0.13, tract 0.23.11, the Cargo.lock refresh of 2026-12-01, and Dependabot grouped into one monthly minor-and-patch pull request and one major pull request per ecosystem. The engine is developed on Rust 1.100 and declares 1.98 as its minimum because Flathub's runtime still ships 1.98.
- **Gates.** Measured on `agent/lean` (the later merges did not change engine behaviour except as listed): engine tests 2,072 passed, 24 ignored; with `apple-adapters` 2,103; `agent/owned-perf` ran 2,078 after its own changes; CLI 79, TUI 106, GTK 344; conformance plain 126 pass and 37 skip, app-hosted 161 pass and 2 skip; Swift 117 tests in the lean pass; C# schema tests 71. The 2026-12-02 docs pass ran `check_current_docs.py` and every `policy.yml` script. The digests of every file the lanes changed were audited and refreshed.
- **Not on this branch yet.** Face grouping as an opt-in download with a note the user confirms (`agent/face-optin`, with its own docs edits, which this pass mirrors in `README.md`, `MODELS.md` and `PRIVACY.md`); the in-process MP4/MOV stream-copy runtime and the other FFmpeg-free media work (`agent/models-only-media`, `agent/mo-media`); the GPU backend for `fileid-llm`, which exists only as a Metal prototype in the lab (`GPU.md`: matvecs of a Qwen3-VL 2B Q8_0 decode step in 12.7 to 14.0 ms against 13.7 ms for MLX, at load 67 to 76, so indicative only); and every on-hardware check on Windows and Linux.
- **Not verified.** Nothing on Windows or Linux has run on a real machine (hosted CI only). `fileid-http` was tested against an in-process TLS server, not the live Hugging Face CDN. A signed and notarized Mac build does not exist yet.

## 2026-12-01 — Own video demuxers and key-frame decoders (`agent/own-video`)

- **New crate `shared/crates/fileid-video`** (no dependencies, no `unsafe`): MP4/MOV, Matroska/WebM, AVI and MPEG-TS demuxers, Motion-JPEG and bit-exact VP8 key-frame decoders, NAL re-packaging for platform decoders, and ASF/AVI/Matroska date readers. Fixtures for its ffmpeg comparison tests are generated on first use.
- **Mac preview for mkv, avi, webm.** When AVFoundation cannot open a video the engine demuxes it in process and decodes the key frame near 25 percent with VideoToolbox (H.264, HEVC) or in process (Motion-JPEG, VP8). Feature `own-video`, on by default. Of 49 real videos outside the Adlon drive, 45 had a preview before and 47 have one now, including the 184 MB Matroska that failed the lab's first round.
- **Windows and Linux.** Motion-JPEG and VP8 frames decode in process (Windows after Media Foundation fails, Linux before ffmpeg), and Linux reads the duration from the container header before trying ffprobe. These two edits compile only on their own platforms; hosted CI is the proof.
- **`util/video_container_dates.rs` deleted** (359 lines); the engine source diff is 280 lines added, 372 removed.

## 2026-12-01 — Wave 3, lane "tags": `fileid-audio` replaces symphonia (`agent/w3-tags`, from `agent/lean`)

The engine's audio tag reading now runs on our own `shared/crates/fileid-audio` instead of symphonia (details and the proof in `DECISIONS.md`). Engine unique crates 255 to 237; CLI 239, TUI 282 and GTK app 294 are unchanged because they build the engine without the `audio` feature. `container_guard.rs` (the pre-flight that kept symphonia from allocating what a header claimed) is deleted. Notices regenerated (473 to 458 crates), `deny.toml` and `LICENSES.md` no longer carry MPL-2.0.

- **Same output.** 227 of 227 corpus files agree with symphonia; 678,000 mutants agree on 677,993 and abort or stall symphonia on the other seven.
- **Not changed.** AIFF, CAF and Matroska carry no tags, as before (symphonia never mapped them).

## 2026-12-01 — Lean: a fully owned stack (`agent/lean`, from `agent/modernize`)

Six lanes merged with `--no-ff`: frontends, engine, platforms, http, hnsw and walk. None was rejected; each review found and fixed one defect first (the symphonia trim dropped AAC tags, the log formatter lost `log` record targets, `EventStream` removed equal subscriptions together, the HTTP parser needed one more bound, an HNSW fix, and a corrected claim about `num_cpus`). Nothing is pushed.

- **What went.** `reqwest` and its whole stack (hyper, h2, tower, url, idna, icu and about 60 more) became our `fileid-http`; `instant-distance` became `fileid-ann`; `jwalk`, `sysinfo`, `tracing-appender`, `hex`, `num_cpus` as a direct dependency, and the tracing-subscriber regex stack are replaced by small in-house code; `symphonia`, `clap`, `ratatui`, `tokio` and `rusqlite` features are trimmed; `audio` and `pdf-analyze` are engine features the CLI, TUI and GTK app build without. On the platforms side: `System.Reactive`, `Caching.Memory`, `coverlet.collector`, three dead WiX/CsWinRT pins, the Win2D app reference, CommonCrypto, `dtolnay/rust-toolchain` and `setup-msbuild`. Reasons and risks: `DECISIONS.md` (three paragraphs dated today).
- **Unique normal-closure crates** (`cargo tree -e normal --prefix none | sort -u | wc -l`), `agent/modernize` to `agent/lean`: engine 387 to 255, CLI 396 to 239, TUI 434 to 282, GTK app 442 to 294. Release binaries on this Mac (strip still fails on this toolchain, so both sides carry the same penalty; the baselines are the lanes' measurements): CLI 48,464,200 to 45,952,072 bytes, TUI 46,058,568 to 43,579,128, engine 57,406,336 to 54,281,056. The GTK app was not built here.
- **Gates (macOS, Rust 1.100).** fmt and clippy `-D warnings` clean for the engine (plain, `test-trash-root`, `apple-adapters`), CLI, TUI and GTK app. Tests: engine 2,072 passed (24 ignored), engine with `apple-adapters` 2,103, CLI 79, TUI 106, GTK 344, 0 failed. Conformance: plain 126 pass, 37 skip; app-hosted 161 pass, 2 skip, 0 fail. Swift debug and release builds and `swift test` (117 tests) pass; `FileID.IpcSchema.Tests` 71 pass. `gen_third_party_notices.py --check` and the Flatpak `cargo-sources.json --check` pass (`rust-crates.json` pruned from 660 to 474 entries). Every `policy.yml` script passes except the digest-locked ones below.
- **Needs the coordinator.** Digest refreshes for `check_runtime_egress.py`: `downloader.rs`, `server.rs`, `vlm_server.rs`, `restructure_apply.rs`, `platform.rs`, `util/content_hash.rs`, `commands/bulk.rs`, `commands/prewarm.rs`, `FileIDVLMCore/DeepAnalyze.swift`, `EngineClient.cs` and `EngineClient.Commands.cs`; for `check_bootstrap_supply_chain.py`: `platforms/apple/scripts/assemble_app.sh` and `scripts/build-tools.sh`. Their tests (`test_check_runtime_egress.py`, `test_check_bootstrap_supply_chain.py`) fail only on those digests.
- **Rides on hosted CI.** All WinUI, WiX and Windows engine changes (`EventStream`, `ByteBudgetLruCache`, package pin removals, the vswhere step and rustup steps in the workflows, `platform::mem` on Windows), the Linux `/proc` code, and the GTK and Flatpak builds. `fileid-http` was tested against an in-process TLS server only, not the live Hugging Face CDN, and downloads now use HTTP/1.1.

## 2026-11-24 to 2026-11-26 — Rust-only Mac app, read-only drives, whole-drive scale, Windows/Linux drill (`agent/prod-integrate`, PR #345)

The owner mounted the 130k-file Adlon drive read-only and asked for a Mac app that runs only the shared Rust engine and holds up at that size. Work ran in waves of fixers with independent reviewers, tested in acceptance rounds 4 to 7 against the drive. Checklist with evidence: `MAC_PRODUCTION_CHECKLIST.md`. Reports: `~/FileIDDev/briefs/rustfinal/`.

- **One engine.** The Swift engine, its tests and the ONNX Runtime Swift package are deleted (`fa8460e6`). tract runs every model on every platform. `fileidd` is the only process that opens model files or runs inference (lsof/vmmap during scan, search, faces, chat and describe; `nm` of the app binary shows no inference symbols). CI builds no Swift engine; conformance runs plain Rust (109) and app-hosted Rust (137).
- **Read-only drives.** The engine detects a read-only volume by its flag (`MNT_RDONLY`, `ST_RDONLY`, `FILE_READ_ONLY_VOLUME`), not only by name. Every mutating command is refused up front with `location_read_only` and a plain sentence; a mixed batch and an Organize plan that touches the drive are refused whole. `LibraryRoot.readOnly` is in the IPC schema. The Mac shows a READ-ONLY badge and disables write controls with the reason; Chat cards refuse in plain words. WinUI and GTK show the badge and the engine's refusal; they do not pre-disable buttons. Proven on a real read-only exFAT image and by a metadata manifest of the drive diffed after every wave and round: 0 added, 0 removed, 0 changed.
- **Whole-drive scale (130,108 files catalogued; the rest are documented skips).** Exact duplicates: 1,608 groups, 45.1 GB, totals match SQL, listed within seconds; RAW+JPEG pairs and edited copies are never grouped; look-alike groups form around anchors so a chain of similar images is not one group. Library pages at 130k rows; End and Command-Down reach the last row on every sort. Face grouping at 89k faces takes about 62 s and resumes after a quit. Post-scan progress uses owed/done counts, so totals stay at the library size. Unchanged rescans are quiet (0.7 to 6.5 s). Catalog v40 records the capture-date check; v41 stores what each scan left out, shown in Settings under Recent scans.
- **Accuracy.** Capture dates: QuickTime creation date for video, epoch and FAT 1980 dates treated as no date, AVI clock times read in local zone, WMV/MKV dates. Chat: answers for folder counts, file-type counts, description counts, a named file’s location and unreadable reasons; follow-ups keep folder and year; it says plainly what it cannot answer. Faces: k-way split of large groups, suggested merges for one child split across groups, upright crops marked so older sideways crops show as outdated.
- **Windows and Linux drill.** A line-by-line review of GTK, WinUI, CLI, TUI, the engine’s Windows and Linux code and packaging confirmed 85 defects (80, then 5). All were fixed, each checked by a skeptic and a reviewer. Hosted CI builds and tests Windows x64/arm64 and Linux x64/arm64. Not run on a Windows PC or a Linux desktop.
- **Code cleanup.** Two passes removed about 3,350 lines of narrating comments, stale Swift-engine references and dead code across about 280 files. Behaviour unchanged (every gate; comment-only digest audit).
- **Acceptance rounds.** Round 4: 40 defects (3 major, 25 minor, 12 polish). Round 5: 50 (0 blocker, 3 major, 22 minor, 25 polish); of the round-4 defects 24 fixed, 12 partly, 3 not fixed, 1 not testable. Round 6: 30 (0 blocker, 2 major, 15 minor, 13 polish); of the round-5 defects 36 fixed, 9 partly, 5 not fixed. The two round-6 majors were the first-open post-scan rework (fixed by the capture-date marker) and look-alike children merged into large persons (mitigated; see limits). Round 7: 13 (0 blocker, 0 major, 5 minor, 8 polish); of the round-6 defects 21 fixed, 7 partly, 2 known limits. Every round-7 item was fixed in the final wave and re-verified on real data by an independent verifier.
- **Gates at `c66f38e2`.** Engine fmt and clippy (plain, `test-trash-root`, `apple-adapters`); cargo test 1,921 plain and 1,952 with `apple-adapters`; conformance 109/0 plain, 137/0 app-hosted; Swift 690 tests; GTK 342, CLI 63, TUI 100, WinUI contract 218, C# IpcSchema 71; every policy script, with audited digest refreshes. Hosted CI was green on all 8 workflows at `e19a3b92`; confirm on the final head.
- **Measured (M1 Pro, release bundle, whole drive).** Main scan pass 59 to 91 files/s. Post-scan RAM++ 7.4 to 8 files/s, bound by the GPU, about 2.7 h for the whole drive. Peak RSS: `fileidd` 4.5 to 5.4 GB, app 1.05 GB; catalog 851 MB. Relaunch to the file counter 0.67 to 1.0 s. Keyword search p50 50 to 56 ms, p95 137 to 354 ms at 130k rows; visual search p95 430 to 550 ms. Face grouping of 78k faces 62 s, peak 2.6 GB.
- **Known limits.** SFace cannot tell look-alike family members apart: of 20 random people, 6 were pure and 7 mostly pure, and some large persons still mix children; a stronger embedder is an owner decision (`NEXT.md`). Videos AVFoundation cannot decode (mkv, some avi/mpg/wmv) get no preview or visual embedding without the FFmpeg runtime. RAM++ speed has no quality-safe speedup. The scan is below the 140 files/s target on this hardware.
- **Not verified.** Clicking through sheets, hover, drag and drop, menus and shortcuts (agents cannot click without Accessibility permission). Any Windows or Linux hardware. Notarization, TestFlight and the signed Mac build.

## 2026-11-19 — Polish lane PC, copy and wording (`agent/pol-copy`)

- **One count helper per language.** Swift `Plural.noun(count, one, many)` (`app/Sources/FileID/Core/Plural.swift`) and Rust `util::display::count_noun` (re-exported by `chat_intent`, which now delegates its two private copies). Every "N files / faces / photos / people / takes / copies" in the Mac app and every engine sentence with a count goes through it, so "1 file" and "1,200 files" read the same everywhere. `CopyWordingTests` fails when a counted noun is built by hand.
- **Typographic punctuation in the Mac app.** Every apostrophe inside a user-facing literal is `’` and every quoted phrase uses “ ”; `CopyWordingTests` scans `app/Sources/FileID` for straight ones. Engine sentences written or edited in this lane use `’` too; older engine sentences are unchanged.
- **Internal words out of engine messages that reach the UI** (adapter, MLX, pinned repository, engine, recovery storage, published). Raw errors are logged, not shown: the export failure, the Finder tag write, the rename failure, the description-model reply.
- **Disk full is named.** `util::user_message::io_cause` maps io and SQLite errors to disk full, read-only or name too long. New error kinds `db_disk_full` (library cannot be created) and `scan_disk_full` (scan failed, or catch-up results could not be stored) carry their own title and sentence on Mac, Windows and Linux; export says which folder and how many files were exported; background job errors use the same sentence. No raw "os error" text in rename, tag or export messages.
- **Organize Folders, nothing to move:** "Your folders inside “<name>” are already well organized. FileID doesn’t rename the folder you chose." (Windows and Linux use "here" because they have no root name at that point.)
- Not changed: P2-11 (Cleanup vs Duplicates naming, left as an owner call), CLI/TUI text, older engine sentences with straight apostrophes.

## 2026-11-19 — Acceptance iteration 2, engine lane FE (`agent/fix2-engine`)

- **E1 (S3/D-01):** the one retry pass did run, but straight after the first pass and under the same load, so it failed again (CPU hogs plus the Vision timeout hook on 18 Adlon RAW/JPEG copies: iter-2 engine left 12, 9 and 1 of 18 failed at hooks 0.15 s, 0.25 s and 0.35 s). Timed-out files are now read again in up to three further rounds, each after a longer wait (3, 8, 15 s) and with half the workers of the round before (`scan_session::TIMEOUT_RETRY_ROUNDS`, `commands/scan.rs`); the same runs left 4, 1 and 0. Chat answers add "N files couldn't be read yet — they're not in these results" while failed rows exist (`chat_facts::unreadable_files_note`); the Cleanup header says the same from `store.unreadableFiles`.
- **E2:** a face-grouping pass the runtime cancelled reports `face_clustering_cancelled` ("will finish after the scan"), which the Mac app settles quietly. The cause of the cancellation was not found and could not be reproduced (a second scan queues behind the pass).
- **E3:** a JPEG that ends before its end-of-image marker is stored failed ("The image file is cut off…") on the Mac scan (`util/jpeg_complete.rs`); no false positives on 1049 real Adlon JPEGs.
- **E4:** the Mac-hosted engine accepts a hash-verified model copy in the Rust layout as well as the Swift layout (`paths::installed_model_file` works both ways).
- **E5:** a remembered face-grouping summary reports the people the People page shows now, not the count an older engine stored.
- **E6:** the Mac engine reports `apple` / `apple-metal (MLX), tract-cpu fallback` in its hardware info; a scan that lost the graphics chip emits `scan_slower_path`; reassigning a face away and back keeps the person's representative face. `deleteEvent` on an already-deleted event was not changed (the code answers "Event no longer available" every time; the one `ok` seen in iteration 2 was not reproduced).

## 2026-11-19 — Mac acceptance iteration 2: re-test and second fix round (`agent/prod-integrate`, PR #345)

Six tester lanes re-ran every Mac feature on the iteration-1 build (`7b436d10`): about 45 iteration-1 defects confirmed fixed, none regressed. Four fixer lanes took what was left; merged here.

- **Empty Library on launch (major, iteration-1 U1 not cured).** Root cause: after a clean quit the engine removes the catalog's `-wal`/`-shm`; the app's read-only reader then fails to open (SQLite error 14) until the engine has opened the catalog, and the Library grid's first listing returned nothing and was never repeated. The grid now reloads when the reader opens (`ReadStore.readerEpoch`). 26 consecutive cold launches of a 463-file catalog all showed the files (before: 3 of 8 empty).
- **Files that time out under load (major).** The iteration-1 retry ran straight after the first pass under the same load. Timed-out files now get up to three more rounds after 3, 8 and 15 s with half the workers each time; files still unread are named in Chat answers and the Cleanup header ("N files couldn't be read yet"). Forced-timeout runs under load: 12 and 9 of 18 left failed before, 4 and 1 after.
- **Chat.** "Open/Play the Nth one" and "open it" resolve against the previous answer; a turn that found nothing no longer seeds the next subject; follow-ups keep their folder and year; Chat summaries fall back to a smaller installed model and say so; the selection check uses the chat's model; cards show folder names, not paths; a no-op undo and off-topic questions get plain replies; scene captions produce chapters (0 → 10 on an 83 s clip). Search summaries count strong visual matches separately: "49 matches (8 strong visual), 11 weaker."
- **Engine.** Truncated JPEGs are stored as failed (no false positives on 1,049 Adlon JPEGs); model files are found in either folder layout; the person count is recomputed from the catalog; a grouping pass cancelled by a newer scan is not reported as a failure; the Mac engine reports its Metal path and warns when a scan falls back to the CPU.
- **Mac app.** Download buttons are off while the helper is down; the unused Swift downloader and TLS pinning code are deleted (the egress gate flags them if they return); Settings and Cleanup agree on reclaimable space; File Tools only picks files it can export; Describe offers to download a missing model.
- **Windows/Linux.** The model ladder ends with the vetted Qwen3-VL 2B GGUF so an 8 GB PC is offered a model that loads; llama.cpp Describe falls back through smaller installed models on a memory refusal. Not run on Windows or Linux hardware.
- **Verified on the merged tree (Mac):** engine fmt, clippy (plain and `test-trash-root`), lib tests 1599 and 1626, app-hosted conformance 132/0, plain conformance 102/0 (30 app-hosted skips), Linux app clippy and 329 tests, Swift 132 + 264 + 99 tests, all 27 policy scripts, 180 script tests. C# is checked by CI only.
- **Open:** thumbnails blank for 1–2 s after a scroll jump; Linux GTK picks its own default model instead of the engine's `recommendedID`; Windows/Linux treat the new `face_clustering_cancelled` as a failure; Mac Settings model rows check one folder layout only.

## 2026-11-19 — Mac acceptance iteration 1: real-data pass, 5 fixer lanes merged (`agent/prod-integrate`, PR #345)

Six tester lanes ran every Mac feature on the Rust engine against real folders (Eckerts, Adlon, a scanned 463-file library); about 60 defects, roughly 14 major, no data-safety issue. Five fixer lanes, each on its own branch with regression tests, were merged as `7a8cf9bd`.

- **Scan (S1–S8):** the post-scan pass no longer waits for the careful-text reader (Eckerts 86.6 s → 35–47 s; unchanged rescan 184 s → 2.8 s); timed-out files are read once more in the same scan; a permission-denied image says so; a second put-back of a finished batch is refused.
- **Chat (C1–C12):** follow-ups keep the new subject and resolve "it / those / the second one"; face and camera questions read the catalog; "find duplicates and trash them" proposes the Trash card; same-named folders are called out; Moments search is hybrid like Library and Chat. C10 not reproduced; C8 partly fixed ("undo" with nothing applied and the weather answer remain).
- **People and Cleanup (P1–P12):** person counts match the People page; merge undo restores pending suggestions; revert-merge reconciles representatives; "different people" clears the merge suggestion; a RAW and its rendered twin are one shot in look-alike groups; clearer Duplicates, preview and rename-collision copy. P5 and P12 not reproduced (guard tests).
- **Mac UI (U1–U15):** the Library counters retry when the WAL catalog is not yet open (the "No files yet" launch); factory reset keeps the description models; the engine installs models under Application Support like the app; many copy fixes.
- **Models (M1–M9):** one memory rule owned by the engine (`util/model_memory.rs`); `listModels` reports `fits`, `fitsNow`, `availableMemoryMB` and `recommendedID`; a load refused for memory falls back to the largest smaller installed model; the metallib lives only beside `libFileIDAppleKit.dylib`; the app has no downloader of its own.
- **Verified on the merged tree (Mac):** `cargo fmt`, `clippy -D warnings` (plain and `test-trash-root`), lib tests 1572 and 1598 (`test-trash-root`) passed, app-hosted conformance 132/0, plain conformance 102/0 (30 app-hosted-only skips), all 27 policy scripts, `unittest discover`. Swift, Windows, Linux, CLI and TUI are left to CI.
- **Not verified:** C# and GTK changes (C11 heading, M3 picker) were not built locally; Mac UI fixes were checked by self-capture and unit tests, not by interactive clicking; no VoiceOver pass.

## 2026-11-18 — tract replaces ONNX Runtime on every platform; Mac app is Rust-engine only; licence audit; UI polish (`agent/prod-integrate`, PR #345)

Microsoft's ONNX Runtime repositories started returning 404 on 2026-11-17; the owner chose one runtime for all three platforms. Briefs in `~/FileIDDev/briefs/prod-2026-11-17/`; decisions in `DECISIONS.md` (2026-11-18).

- **tract (pure Rust, `tract-onnx =0.23.10`) is the only inference runtime** for SFace, YuNet, Face Mesh, CLIP image and text, BGE and RAM++ in the shared engine, CLI, TUI and GTK app, on Windows, macOS and Linux (`models/inference.rs`). The Windows `ort-accel` path, the execution-provider picker, the CUDA/OpenVINO/QNN packs, the ORT and CUDA-pack builds and workflows, and the ORT/DirectML DLLs in the MSI, Store and bundle lists are gone; `executionProvider` reports `tract-cpu`. The WinUI app no longer offers a CUDA scan pack, an EP override list or a pre-scan CPU prompt. Eight goldens generated from ONNX Runtime 1.22.0 pin the output of every wrapper (they run as a release step with `FILEID_TEST_MODELS_DIR`).
- **Measured** (Eckerts folder, 171 files, M1 Pro, load average high so indicative): ONNX Runtime 259–281 s and 3.5–3.9 GB peak; tract with 8 matmul threads and 2 sessions 131–143 s and 6.2–6.4 GB. Parity: 244 faces both (box IoU ≥ 0.999997, embedding cosine ≥ 0.999998), CLIP cosine ≥ 0.99999999994, 168 of 171 identical tag sets, 17 persons both. Cost: +2.4 GB peak and, for Windows machines with an NVIDIA GPU, a large throughput drop (old CUDA 20–23 files/s, DirectML 6–7 files/s, tract on CPU about 1.3 files/s on the Mac corpus; DECISIONS). Review follow-ups: RAM++ is skipped under 11 GiB installed RAM (CLIP scene tags instead), matmul threads are capped at 16 and respect cgroups, a CI check that every golden names `onnxruntime` as its generator.
- **Mac app links no ONNX Runtime.** The Swift ORT bindings were vendored when the upstream package stopped resolving, then dropped from the app: only the retired Swift engine (a conformance peer, never shipped) links them, and CI asserts no ORT symbols in the app binaries.
- **Mac app runs only on the Rust engine (`fileidd`).** No Swift engine in the bundles, no engine choice or fallback; an engine that cannot start shows a designed card. The App Store variant bundles `fileidd` too.
- **Licence audit.** Every default dependency and weight is permissive; `shared/scripts/gen_third_party_notices.py` generates `THIRD_PARTY_NOTICES.txt` (gated by `--check` in `policy.yml`), `LICENSE` and the notices ship in every package, and the Mac Settings page has Acknowledgements (`LICENSES.md`).
- **UI polish.** Rounds of Mac UI work from a separate design review (23 items), covering spacing, borders, disabled-button style, empty-state centring, springs through `Theme.spring`, Settings, People, Best Takes, Library and the Chat drawer; one word ("helper") for the background process.
- **Chat answers** (both engines, corpus rows in `chat-intents.json`): one-file superlatives, folder contents, places, a capitalised unmatched name says people are not named yet, a trailing question mark is not part of the subject.
- **chrono** is unmaintained (RUSTSEC-2026-0543, no vulnerability): `deny.toml` ignores the advisory with a reason; moving off it needs a new dependency and the owner's approval (`NEXT.md`).
- Not verified here: the Windows build, MSI/Store scripts and WinUI edits (no Windows target on this Mac; hosted CI is the proof), Windows CPU throughput and memory on hardware.

## 2026-11-17 — Production push: real-drive torture test, both engines, and the fixes it found (`agent/prod-integrate`)

Multi-agent pass (briefs `~/FileIDDev/briefs/prod-2026-11-17/`). The owner's Adlon drive was remounted read-only and scanned by both engines (tester report `~/FileIDDev/scratch/prod-test/REPORT.md`, findings PT-1…PT-19). Whole `Camera` folder: 4,832 files, 0 failed, catalog integrity ok, equal to the files on disk; hashes, 38,498 tags, 4,586 CLIP vectors, 3,046 faces and 217 duplicate groups identical across engines (Rust 20.9 files/s, peak 2.5 GB; Swift 24.4 files/s, peak 2.2 GB; load ~13, indicative). Three independent reviews; the last said go.

- **Swift engine silently skipped whole folders on exFAT (PT-1, high).** `FileManager.enumerator` with `.fileSizeKey` prefetched fails with EINVAL on some exFAT directories; 37 folders (up to ~35,000 files) under `File Cabinet` were missing. Discovery no longer prefetches the size (one `stat` per file via `identity(of:)`), and a directory the enumerator fails on is listed again with `contentsOfDirectory` without repeating entries (paths normalised for `/private`). `Ryan/2012`: 193 → 292 files, equal to Rust. `ModelInstaller.diskSize` got the same fix.
- **Chat** (both engines, pinned in `shared/test-corpus/chat-intents.json`): "How many videos are in this library?" counts (47 on Camera) instead of searching for "this" (PT-8); people questions answer from face groups ("76 groups of people in 2,120 files, but none are named yet") instead of the `people` tag (PT-10); "which year/month has the most photos?" answers a count, day/week/hour say they can't rank yet (PT-11).
- **Trash put back keeps faces.** Both engines snapshot `face_prints` with the file and restore them, recounting people; a face whose person is gone comes back unassigned; a journal from before this re-detects faces at the next scan. Each restored item runs in its own savepoint. Cross-engine conformance both directions.
- **Put back after Start over (PT-9).** Each signed Trash journal item records its library root; a put back is allowed inside the catalog's roots or inside that signed root, nothing wider. Both engines.
- **Unchanged rescans are fast and quiet.** A careful text reader that stops answering is backed off (60 s doubling to 15 min, reset by an explicit rescan or a model install) instead of a 180 s wait on every scan (PT-6). The Swift engine no longer rewrites `scanned_at` on unchanged rows and sends `rescan_no_changes` (PT-15).
- **Hosted scan progress (PT-2):** one session id and one `discovering` phase per scan; 1 Hz progress during the catch-up; counters never go backwards (sent under the state lock).
- **Photo export cap 32 → 100 MP (PT-7):** the owner's 32.7 MP Sony photos were refused (Rust `tools.rs`; Swift had no cap).
- **Mac app:** Chat and Search & Moments say "Scan a folder to start chatting" / "Scan <folder>" with a gold button until a library exists, and open during a first scan on the files read so far (owner request; also GTK); every engine error kind has its own sidebar title and sentence (no generic "Something went wrong"), including "The folder move stopped" for a partly finished move and "Careful text reading paused" (`ocr_accurate_disabled`, new Swift notice); Organize Folders "Staying put" counts the planned folder; Larger-text layout fixes; File Tools wording.
- **Tests and CI:** engine tests not loading the owner's installed models; call-site tests for the person recounts; a policy test that every Trash conformance case carries the Windows Recycle Bin guard (now in `policy.yml`).
- Not merged: the 59-file Linux `cargo fmt` (no gate needs it; it broke two digest-locked sources).
- Gates on the integration head (`a3c3ec42` before docs): Rust engine 1,546 tests + 1,565 with apple-adapters, clippy plain/apple-adapters/test-trash-root clean; CLI 64, TUI 99, Linux 328; 165 policy unit tests; egress audit; conformance Swift+Rust peer 110/0, Rust plain 88/0, Rust app-hosted 115/0; Swift EngineTests 794, FileIDAppTests 217, AppleKitTests 42, SharedTests 200. Not run here: release/App Store/notarized bundles, binary privacy scan on release binaries, Windows.

## 2026-11-15 — #337 and #322 merged; two failures on `main` traced and fixed (PR #338); four follow-ups (`agent/next-pass`)

PR #337 (the 2026-11-14 production pass) was merged with all eight workflows green on its last commit (76f30d54), then Dependabot #322 (`actions/setup-dotnet` 6.1.0; the pinned commit is the v6.1.0 tag). Merged branches and worktrees are deleted; only `agent/selection-4b` (measured, not adopted) is left. The first runs on `main` then failed in two places, neither caused by the merges:

- **A Deep Analyze command sent right after the previous one finished could be refused as "already running"** (macOS workflow, app-hosted Rust conformance, case `app-hosted-refusals-without-models-match-the-swift-engine`: "Engine did not emit deepAnalyzeComplete"; the same tree had passed on the PR). The Rust engine cleared its one-at-a-time flag when the job's task returned, which is after `deepAnalyzeComplete` is written. A client that reads the event and answers at once (the harness, a script, a fast second click) could arrive first, get `deep_analyze_already_running` and no terminal event. The flag is now released just before the terminal event is queued (`Sink::releasing_before`, `DeepSlot` in `server.rs`); Organize Folders apply and undo had the same shape and get the same treatment on `restructureApplyResult`. The Swift engine had the same gap for Deep Analyze and now waits up to a second for the slot, as it already did for scans. Three dispatcher tests; the first fails with the release disabled. `server.rs` digest refreshed (no network or process code in the diff).
- **`Windows app (.NET)` has failed on every push to `main` since at least 2026-11-07.** Pushes to `main` build on the self-hosted runner (MSBuild 17.14); pull requests build on GitHub's (MSBuild 18), so every PR was green. The step that fails moved as earlier fixes landed; today it was the publish step's `msbuild -restore`, whose older NuGet looks for `System.Memory`, a package the SDK's restore prunes and the lock file therefore omits (`NU1101`). The workflow now restores for publish with `dotnet restore` (Release, so the ReadyToRun pack is fetched) and publishes with `-restore:false`. Not verified: this can only run on the self-hosted runner after it is on `main` (NEXT, group A).

- **Library search shows the same rows on all three apps** (`agent/next-pass`). When the engine's ranked list is shown, the Mac appends the name, tag and text matches the list lacks. GTK showed only the engine's rows and WinUI did the same; both now append them in the keyword order, without repeats and without a cap (`append_keyword_rows` in `tabs/library.rs`; `SearchStrengthPolicy.AppendKeywordRows`, used by `ClipSearchService`). On WinUI an engine list whose rows are all gone now shows the keyword rows instead of falling back to the app-side ranking. GTK 321 tests; WinUI policy tests 216 and contract tests 40 in scratch projects on the Mac. Neither combined list has been seen in a running app.

- **One modification-time number in both engines** (`agent/mtime-parity`). The Swift engine stored `Date.timeIntervalSince1970`; the plain Rust engine stored seconds plus nanoseconds; they differ in the last bit for about a quarter of timestamps. Reproduced on 60 files with a reviewed chapter each: a forced rescan by the other engine rewrote 16 times and marked 16 chapters stale, in both directions. Now the Swift engine reads the time from `stat` with the Rust arithmetic (`FileModificationTime`), the app-hosted Rust engine drops its Foundation rounding, both writers keep a stored time that is within a microsecond of the new one, and checks of a live file against a stored revision compare within a microsecond (`SourceRevisionMatch`, `util::same_source_revision`). After: 0 changed, 0 stale. An existing catalog is not re-analysed and its stored revision strings are never rewritten. Three conformance cases that need no model (two cross-engine, one seeded with the old Swift numbers); the plain Rust conformance step in `macos.yml` now gets the Swift engine as peer so the Rust-first case runs on CI. `VideoFrameWorker.swift` digest refreshed.
- **Reviewed names on the Rust engine** (`agent/naming-rust`). Organize Folders uses the reviewed name where one exists (`naming_context::apply_reviewed_names`; a plan asks only about files with a user-edited chapter or event, one query per chunk, because the loader reads the file from disk), and a file with a reviewed label is not asked for a name by the model (`AnalyzeMode::asked_of_model`), both as on the Swift engine. One shared conformance case, which fails on the old Rust code. `restructure.rs` and `deep_analyze.rs` digests refreshed. Not changed: `proposeNames` already matches Swift; grapheme counting needs a new crate.

- **Soak with the text reader warm** (`agent/soak-warm`, on `agent/next-pass-2`). Five rounds on the app-hosted Rust engine and three on the Swift engine, no failures at the end. One defect found and fixed in both engines: a file that was removed from its folder (hidden as no longer present) kept its owed careful read in the totals for good, because no pass visits a hidden row; `owed` now leaves hidden rows out. The soak's crash-repair check had reported 0 repaired where the same steps by hand repaired 20: the check was wrong, not the engine (see NEXT, soak findings). It now requires exactly the files with face rows and no crop to be repaired (12 of 12 in both variants).

- **A wrong `persons.file_count` corrects itself** (`agent/person-counts`, on `agent/next-pass-2`). The count is the number of files holding a face of the person that is not excluded, the same expression in both engines. Sites that changed what it counts without recounting: Trash, the Trash-journal repair at start and a rescan's face re-insert in both engines; the excluded-folder purge, CLI dedupe and CLI rescan on Rust. Each now recounts the people it touches, and a completed scan corrects any stored count that differs (`db/person_counts.rs`, `Storage/PersonCounts.swift`), which also repairs counts stored before 2026-11-14. No index or catalog change. The People lists do not depend on it: the Mac and GTK count live, WinUI does not read the column. One conformance case; `bulk.rs` digest refreshed.

- **Organize Folders plans are identical between the engines with the respect stage off** (`agent/respect-parity`). Found while explaining a plan that "never finished" (a harness that waited for a plan where the Rust engine had answered a missing root with an error). The Swift engine differed from the Rust engine and from `RESTRUCTURE.md` in three rules: it filed a photo of several people under the alphabetically first one (Rust files under a person only when every face is named and all are one person); once the semantic pass claimed any file in a folder that stays put, it let every other move out of that folder through (Rust exempts only the claimed files); and it accepted an all-digit folder that is not a year as a place to file into. Fixed in Swift; two conformance cases and a parity test suite. Plans for the 3,000- and 20,000-file generated libraries are now byte-identical in both settings (1,379 / 2,241 and 8,871 / 15,863 moves); default-setting plans did not change.
- **Windows engine jobs on PR #339** failed on one new test: it built a file time with single nanoseconds, which a Windows `SystemTime` (100 ns ticks) cannot hold. The table now pins the arithmetic on the duration and checks the trip through `SystemTime` only where it survives. Not an engine defect.

- **ONNX Runtime for the Mac bundle is in place** (Stage 10 step 1). The official `onnxruntime-osx-arm64-1.22.0.tgz` from Microsoft's GitHub release, archive `cab6dcbd…` and dylib `2b885992…` as pinned, installed to `~/FileIDDev/runtime-cache` with `install_onnxruntime_macos.sh`. It links only `/usr/lib` and `/System` libraries, and `check_binary_privacy.py --ort-runtime` is clean. A plain `strings` search for `DeviceId:` matches one device-description string, so NEXT's wording of that check was corrected.
- **`platforms/apple/CLAUDE.md`** said the app starts the Rust engine only after a `defaults write`; since Stage 10 a Developer ID build starts it first. Corrected.

- **Organize Folders on a folder that is not there** (`agent/missing-root`). The Swift engine returned an empty plan, which the app showed as nothing to organize; it now answers `plan_restructure_root` as the Rust engine does (not absolute, missing, or not a folder). GTK and WinUI show the Mac's sentence. On WinUI the Organize Folders tab did not treat that error as the end of a plan, so it would have stayed on "Computing plan…", and a plan asked from chat would have waited for its timeout; both fixed, compiled only by CI. One conformance case, failing on the old Swift engine. Apply and undo with a missing root already agreed between the engines.

- **The plain Rust engine stores the same tags as the Swift and Mac-hosted engines for files that are not images** (`agent/scan-tags`). It put a file-date `Year_*` tag on documents, PDFs, audio and other files and stored no kind tag (`Doc`, `PDF`, `Audio`, `3D Model`, `Other`); audio also got genre and year. Now as Swift. Not taken from the agent's branch: it also made a video count as analysed when no tagger ran, which would let a rescan without models replace a video's stored scene tags with just `Video`; the guard stays as it was. One conformance case, failing on the old plain Rust engine.

- **A signed release candidate of the current source exists** (Stage 10 step 2, dry run; `v0.2.0-rc1`, Developer ID, not notarized: the keychain has no notary profile). `release.sh --skip-notarize` ran to the end unchanged with the Rust engine and the pinned ONNX Runtime bundled; every signature, privacy and layout check passed (NEXT, Stage 10 step 2). In one isolated launch the app started `fileidd` and the engine mapped only the bundled runtime. **That launch rewrote the owner's real `~/Library/Preferences/com.fileid.app.plist`** (3,605 to 3,513 bytes; the keys present afterwards are the tab, chat draft and window-frame keys the app normally stores; no earlier copy exists to compare). macOS stores preferences by bundle identifier whatever HOME says. The agent stopped there, so the Swift-backend and fallback launches of the signed app were not made; they are covered on a scratch bundle with its own identifier, and the agent rules now forbid launching a bundle with the real identifier.

- **The Mac app seen running on the shared Rust engine, with ONNX Runtime, for the first time** (`agent/rust-walk`; Stage 10 steps 3 and 4 as far as a debug bundle with its own identifier goes). Same 482-file library on both engines (generated files plus 164 camera JPEGs copied read-only from Adlon). Two defects that only the Rust engine exposes, both fixed in the app with tests:
  - **A scan never ended in the app.** The Rust engine ends a scan with `phaseChanged(completed)` and no last progress snapshot; the app ignored that event and showed "Scanning, Finishing up 930 of 959" for good. The Swift engine sends a terminal snapshot, so nobody had seen it. `ScanProgress.settled(by:)` now ends the scan on the phase event.
  - **An engine that exits at once killed the app** (SIGPIPE on the first write to its closed pipe), which is exactly the case the fallback to the Swift engine exists for. The pipe now refuses SIGPIPE.
  - Proof on the Rust engine: `fileidd` started and Settings shows "Running: Shared engine"; the engine mapped only the bundled ONNX Runtime; 132 faces, all with vectors after Group faces, 10 people (the same on Swift); a search by meaning answered "2 good matches, 58 weaker."; tags 2,696, CLIP vectors 454, Best Takes proposals 56, text rows 28, identical on both engines; 480 files against 481 (Rust skips a zero-byte file by design).
  - Fallback seen both ways: `fileidd` missing, and `fileidd` exiting at once (demoted after two failed starts); Settings says why and the app runs on the Swift engine.
  - `EngineClient.swift` digest refreshed (the diff adds an `fcntl` on the engine's pipe and a phase handler; no network or process code). Captures are in `~/FileIDDev/scratch/rust-walk/captures` (private: they include real photos).

- **What the Mac-hosted Rust engine did worse than the Swift engine, fixed** (`agent/hosted-gaps`). Video keyframes, frame availability and the selection check's frames asked for an FFmpeg runtime that does not exist on the Mac; they now go through AVFoundation by the existing adapter (4 of 4 video tiles show thumbnails in the running app). The first search after a scan answered with keyword rows while the vector graph was built; a catalog of up to 50,000 vectors is now ranked at once by comparing every vector (28 ms at 454, 49 ms at 5,000, 86 ms at 20,000, at load 95–150), the graph still being built in the background (1.4 s, 16 s, 95 s). The "Moments 0%" pill was a stale job snapshot from a search reply; the app refreshes the job list each second while a job runs. No generic error card for a fall back to the Swift engine; the sidebar lights no area on Settings. `shell/mod.rs` digest refreshed (the Mac path calls the existing adapter; no network or process code).
- **The soak's kill, catch-up and crash-recovery checks run on the Swift engine** (`agent/soak-swift-steps`; driver only). 30 rounds, no failure; no defect found in either engine.

- **The Rust engine inside the App Sandbox, checked locally** (`agent/sandbox-local`; Stage 10 step 6 as far as it goes without TestFlight). Details and what is left are in NEXT, Stage 10 step 6. One engine defect fixed: without a bookmark, a folder the sandbox would not let the engine list was reported as an empty folder; the engine now refuses a root it may not list with `folder_access_denied` (`commands/folder_access.rs`). `assemble_app.sh` removes run-path entries that point outside the bundle and fails if one remains. A debug-only switch lifts the App Store engine gate for sandbox tests; release builds are unchanged. The test left `~/Library/Containers/com.fileid.app.sandboxlocal` behind (a 32 KB metadata file that macOS would not let the agent delete).
- **A crash in the app's test process, introduced and fixed the same day**: a new test called a helper whose closure checked for the main actor off the main thread. The three pure helpers are now `nonisolated`.

- **`Windows app (.NET)` is green on `main`** for the first time since at least 2026-11-07 (run on the #339 merge, x64 and arm64, on the self-hosted runner). Both fixes were the same: that runner's MSBuild 17.14 must not restore packages; the SDK restores, MSBuild builds.

- **Two failures on `main` after #340, neither from that PR.** The Windows engine job on the self-hosted runner failed 101 tests with "file already exists": seventeen test fixtures named a temp folder by process id and a counter and never removed it, the runner keeps its temp folder, and a process id came round again; they now clear a leftover first. The macOS job failed one model-install conformance case that passed on a rerun. On PR #341 the Swift engine refused an Organize Folders apply sent right after its plan (`restructure_busy`): it released its slot after its last event, the same shape as the Rust engine's Deep Analyze race; it now waits up to a second for the slot, as it does for scans and Deep Analyze (twelve runs of the restructure cases, no failure).

- **Engine timing, Stage 10 step 7: indicative only.** The machine never fell below load 2 with nothing of ours running, so no number counts under the rule. At load 2.7–12 with the engines alternated, the Mac-hosted Rust engine took 0.97–1.00 of the Swift engine's time on all five rows with equal outputs; its peak footprint during the scan was 1.23× (781 against 637 MB) and its resident size during clustering 1.10×; every other memory figure was within 1.04×. Numbers and what is left are in NEXT, Stage 10 step 7.

- **The Swift engine's retirement is planned in `SWIFT_ENGINE_RETIREMENT.md`** (`agent/swift-audit`): all 101 engine files mapped to their Rust or adapter equivalent, 30 behaviours compared by reading and by runs (8 the same, 6 different by design, 2 better on Rust, 10 gaps, 3 unknown), what the app, scripts, workflows and gates would lose, what shared Swift code stays, and seven removal steps. The gap that matters most: a scan of a root that exists but is empty (an unplugged drive's stub) hides every row under it on the Rust engine (41 of 41; hidden rows are deleted after 30 days), where the Swift engine keeps them. Two agents are closing the gaps.
- **Small parity leftovers** (`agent/parity-left`): the Rust engine sends a last progress snapshot with the terminal phase before a scan's terminal events, as the Swift engine does, so every client is right without special handling (one conformance case, failing on the old engine); the Swift engine's 1 Hz progress ticker runs at user-initiated priority (at background priority it sent nothing during an 8–9 s scan under load); GTK chat shows the missing-folder sentence. The `misc/a.wav` plan difference is not in the planners: both engines plan it the same on the same catalog, and differ only because the two scans number the files in a different order; making the non-image grouping independent of file ids would change default plans, so it is left (NEXT).
- **The scan's extra memory on the Rust engine is explained, not fixed** (NEXT, Stage 10 step 7): decoding ahead with ten decoder threads.

- **Mac app gaps from the retirement audit, closed** (`agent/gaps-app`): rows the Rust engine keeps for a removed file (30 days) or an empty file no longer count as Unreadable or in the library total (`ReadStore.notEngineHiddenSQL`, matching the engine's two exact messages); `rescan_no_changes` and `scan_already_running` are notices, not a "Something went wrong" card; twenty Rust error kinds that had no title have one, with GTK's and WinUI's wording; "Show scan log in Finder" and "Start over" work with either engine's log files. Not seen in the running app.
- **Second walk of the Mac app on the Rust engine** (`agent/rust-walk-2`): Best Takes, Describe Files, Chat, Search and Moments and Settings compared on both engines with a 2B vision model loaded. Two defects fixed: Best Takes scored videos through the missing FFmpeg runtime on the Mac-hosted engine ("Couldn't read this file", no pick; now AVFoundation frames, as the Swift engine); and on both engines the status pill stayed on "Downloading 99%" after a Describe run (the model-load bar never got a final value; it now ends when describing starts or finishes). Seen working on screen: the pill returning to Idle, no error card on fall back, no sidebar area lit on Settings, video tiles, a ranked first search. Not reached: a timeline's chapters (the sample job stayed paused on both engines), a File Tools preview, a chat answer about the library ("How many videos" answered "No videos matching" on both engines, which looks wrong on both). The Organize Folders badge read 21 on Rust and 18 on Swift, not explained.
- **A wrong fix of mine, caught before it left this machine.** The model-install conformance case failed twice on CI on the Swift engine. My first change suppressed the downloader's own "finished" progress event, which is the only one that case ever receives when the load of its placeholder model then fails: 29 of 40 local runs failed. The fix that stands writes the installed marker before the finished fraction is sent (40 of 40). The first measurement was also contaminated: other agents rebuild the engine binary in the shared build folder, so the coordinator now builds into its own.

- **An unplugged drive no longer hides the library on the Rust engine** (`agent/gaps-engine`; the audit's most serious gap). A scan root that is missing, not a folder, lists nothing, or (macOS) is a leftover `/Volumes/<name>` folder on the boot volume is not trusted: nothing under it is hidden, and the 30-day purge of hidden rows is skipped too. Port of the Swift engine's `ScanRootGuard.isReachable`, for every platform. With rows in the catalog the scan says "This folder looks disconnected or empty, so FileID kept your library as it was. Reconnect the drive and scan again." A folder a person really emptied keeps its rows as well, as on the Swift engine, until files return or the folder is removed from the library. One conformance case (all rows deleted on the old plain Rust engine; passes on all three builds).
- **Three more engine gaps from the audit, closed** (same branch): a relative or empty scan root is refused with `folder_access_denied`; the Rust engine writes `scan_sessions.last_file_index` as the Swift engine does, so Settings ▸ Recent scans shows a count; the Mac-hosted engine starts Group faces by itself after a scan that ran to the end, when faces have no person and the catalog changed (the Swift engine does; the Mac app has no trigger of its own; WinUI sends the command itself, so the other platforms are unchanged, and GTK still has only the button). Run with real faces: 100 HEIC photos, clustering started by itself and found 14 people; a rescan with nothing new started nothing; with no face model the engine sends the hint first, which the Mac sidebar now titles "Faces can't be grouped yet". `server.rs` digest refreshed (a struct that starts the existing face-clustering job; no network or process code).

- **Walk leftovers followed up** (`agent/walk-left`, 2026-11-17). Chat treated "this" in a counting question as the thing to search for ("No videos matching “this”."), on both engines; it is now a filler word in both parsers, with shared parser cases and two conformance steps. The paused timeline job was the engine being killed by macOS over a speech-recognition request made under the launching terminal's identity (a debug-launch artefact; NEXT). The Organize Folders badge difference (21 against 18) is mostly a planner difference on identical catalogs with the default setting, four moves, not located (NEXT). The File Tools capture hook selected nothing because a partial file name matches nothing; fixed in the debug hook, and the page is the same on both engines.

- **What the Swift engine wrote stays readable after it is gone** (`agent/swift-fixtures`, 2026-11-17). Of the 32 cross-engine conformance cases, 19 have the Swift engine write and the Rust engine read; 18 are captured as committed fixtures under `shared/test-corpus/swift-written` (a templated SQL dump of the catalog, the state files, a tiny generated tree; 1.3 MB in all, no path from the capture machine), with 24 cases in which the Rust engine alone opens them: catalogs, the Trash journal with and without the signed log, path moves, Organize Folders undo, people merges, face queues and reviews, chat history, takes, learned names, tool outputs, model install records. Catalogs at schema v20 (the v0.1.0 release), v21, v28 and v35 are built with the Swift migrator itself and migrate to v36 with rows intact. Every case passed on the first run; altered fixtures make them fail. Not preserved: the timeline case (needs an installed model). One fixture file, a 12-byte weights placeholder, was left out by `.gitignore` and would have failed on CI; found by the coordinator's gate run and added.

- **The Swift engine's tests are mapped to what proves the same thing on the Rust side** (`agent/test-map`, 2026-11-17; `SWIFT_ENGINE_TEST_MAP.md`). 793 tests in 119 suites: 484 pinned by a Rust unit test, 19 by a Rust test and a conformance case, 20 by a conformance case alone, 141 about Swift-only code or shared code that stays, 129 open gaps. Eight groups of data-safety gaps closed with Rust tests, each shown to fail when its guard is broken: a rescan keeps ids, named faces, tags and text when a stage did not run or the read failed; startup reconcile of a killed Trash batch; Trash batches de-duplicate, carry a reason and are journaled; export restart cleanup never follows a link; case-only path spellings follow the volume's rules (run on a case-sensitive disk image too); no routing to a folder outside the library; a wipe empties every table; face auto-merge guards. No invariant was found that the Rust engine does not hold. How far to trust it: the data-safety and chat/media areas cite the Rust test that was read; the scan and faces/search areas were matched more quickly and many of their "pinned" rows were not proved, so they need a second pass before the Swift tests are deleted.

- **Organize Folders plans are identical with the default setting on a real-shaped library** (`agent/plan-diff`, 2026-11-17). The four extra moves on the Rust engine came from clustering with the face settings (a mutual-neighbour gate) where the planner was calibrated for single linkage; fixed in the Rust planner, with a stable sort for equal capture times. Two conformance cases on a generated 32-file library with seeded embeddings (the Rust engine failed both before). This changes plans for people already on the Rust engine whose libraries have picture embeddings (DECISIONS).

- **Second pass over the test map, begun** (`agent/gaps-bc`, 2026-11-17). The 29 scan rows that had been matched by name were read: 12 confirmed, 13 corrected or narrowed, 4 were not pinned and are now gaps. Nine Rust tests close seven scan gaps and two face gaps (the discovery skip decision over size and modification time, a copy never taking over a failed or non-image twin, the writer committing every row across batches, the content hash reading both edges, the event sink flushing on close, the person cap), each shown to fail on a broken guard. The agent stopped there: most of the scan area and nearly all of the faces/search area still have to be re-read (NEXT). It found three Swift rules the Rust engine does not hold (NEXT). `content_hash.rs` digest refreshed (one test added).

- **Five loose ends** (`agent/loose-ends`, 2026-11-17). Organize Folders keeps Unicode spelling: the Swift engine's apply built paths through `URL` and FileManager, which decompose text, so a folder it invented reached the disk decomposed and catalog paths of composed folders were stored decomposed; the Rust planner split a decomposed name at its combining marks ("Code Sume"). Both planners now tokenize the composed form, and the Swift apply writes the plan's own text (`mkdir`, `renamex_np` with no overwrite, falling back to FileManager across volumes and, added in review, on volumes without exclusive rename). Conformance cases plan, apply, rescan and undo with exact names; the rescan step was added in review to prove the moved files stay the same rows on both engines. Catalog search finds a partial file name ("IMG_41") after whole-word matches, on both engines (the apps' own Library name queries already matched substrings). A rename sent mid-scan: Swift does it at once, Rust after the scan, both end consistent. The catalog index job lifecycle has a conformance case and the script runs on either engine.

- **Data-safety and chat/media test gaps closed** (`agent/gaps-a`, 2026-11-17). Eighteen Swift tests now have a Rust test that pins the same thing, each shown to fail on a broken guard: the Trash journal names the whole batch before the first file moves (needs a test-only hook in `bulk.rs`; digest refreshed after reading the diff: `#[cfg(test)]` only), a partial restore keeps the batch journaled, a scan cancelled part way and a scan with no database end with the right events, Organize Folders' reservation is exclusive, CLIP backfill, a timed-out file is retried, neighbour selection, folder homogeneity, pragmas, plan confidence counts; chat rank fusion and prompt order, chapter abstention, invalid frame times, photo export refusals. The map now counts 499 pinned by a Rust test, 27 by a Rust test plus more, 20 by conformance, 141 Swift-only or staying, 106 open (2 in data safety, 48 scan, 43 faces/search, 13 chat/media). One finding left as an ignored test: the Rust writer stores a failed row for a file deleted between discovery and analysis, where the Swift writer stores nothing.
- **`chrono` was declared unmaintained on 2026-11-17** and cargo-deny failed the Windows engine workflow on PR #344 for it. The one advisory is ignored with a reason (DECISIONS; NEXT group A has the owner's choice).

**Verified locally on the two fixes (`agent/main-ci-green`, merged as PR #338 with all eight workflows green):** Rust fmt, clippy plain and `apple-adapters`, 1,498 tests plain and 1,521 with `apple-adapters`; conformance 97 pass on the app-hosted Rust engine and 98 pass + 1 known on the Swift engine (builds without the test Trash root and with no models, so 20 and 18 cases skipped; CI runs those); the failing case 25 times in a row; Swift job-queue and Deep Analyze suites (52 tests); egress, action-pin and runner policy scripts.

**Verified locally with every follow-up merged (PR #339):** Rust fmt, clippy plain and `apple-adapters`, 1,510 tests plain and 1,533 with `apple-adapters`; Swift 1,192 tests; conformance with no failures on the Swift engine (104 pass + 1 known with the app-hosted Rust engine as peer, 101 + 1 with the plain one), the plain Rust engine (83) and the app-hosted Rust engine (103), all without the test Trash root and without models; GTK 321; all 22 policy steps. The rerun of the failed macOS job on #337's merge commit passed. On `main` after #338: every workflow green except `Windows app (.NET)` x64, which now passes publish and fails one step later (see NEXT, group A); arm64 passes.

## 2026-11-14 — Production pass: to-do list, six follow-ups landed, first look at the running Mac app, both engines soaked (`agent/production-pass`, PR #337; IPC 1.28.0, catalog v36)

Asked for a to-do list of everything left before production quality, then to complete it and soak the app with Sonnet agents. The list is NEXT "Production to-do (2026-11-14)". Twelve agent runs worked in separate worktrees; each branch was reviewed and merged here. What an agent session cannot do is unchanged: merge PRs (#331 and this one wait for the owner), sign or notarize, run Windows or a Linux desktop, click through the apps.

**Verified on the merged tree, locally** (before the scan-model and Swift-soak merges): all 22 policy steps; Swift release builds and 1,130 of 1,131 tests (the one failure was the scan-cancel test pointed at the sandboxed App Store engine; it passes against the normal engine); Rust engine fmt, clippy plain and `apple-adapters`, 1,427 tests plain and 1,450 with `apple-adapters`; conformance Swift 94 pass + 1 known, plain Rust 74, Mac-hosted Rust 97; CLI 62, TUI 99, GTK 301, C# schema 71. After those two merges: engine fmt, both clippy runs and 1,433 plain tests. WinUI is compiled and tested only by CI (green on this PR). Every engine and app run used a scratch home; the owner's FileID folders, preferences and model folders were checked unchanged after each agent.

- **Command id on bulk results (IPC 1.28.0, additive).** `BulkActionResult.commandID` carries the id of the command a result answers. Rust stamps it in one place (`Sink::for_command`, the dispatcher is re-scoped per command), so refusals and results from spawned tasks carry it too; Swift stamps at each bulk emit. GTK's merge ledger matches by id and falls back to the sentence only for a result without one. The Mac app and WinUI wait for a bulk result by the id of the command they sent (`BulkResultMatcher` in each), falling back to the action name for a result without one; only the matchers are unit-tested, the wiring is compiled. New conformance case on both engines.
- **Scan models are freed on the Mac-hosted engine.** `fileid_apple_scan_models_unload` (adapter ABI 2), a holder count in `scan_models.rs` so a running scan, the after-scan tagging pass and a timeline job keep the models, and the MLX description-model path now frees idle scan models first. Measured (release, 170 photos, real models, load 30–110): engine footprint after the idle period 1,304–1,316 MB before (3 runs), 206–891 MB after (8 runs); scan time unchanged at 37–40 s. Five of the eight runs stopped near 860–890 MB with about 655 MB of MLX arrays still live. That had two causes, both found with a standalone reproduction and fixed the same day: MLX keeps its compile cache per thread and a compiled function's cache entry is erased only on the thread that drops it, while `GPURequestBatcher` ran on a dispatch queue that hops threads, so RAM++'s weights often stayed in another thread's cache (active MLX memory 655, 1,311 … 6,553 MB over ten load/unload cycles); and `roll` inside a compiled graph leaked intermediate arrays in about a quarter of cycles. The batcher now runs on one dedicated thread per model, which drops the model itself, and RAM++ uses a slice and concatenate in place of `roll` (logits bit-identical; GPU parity tests against ONNX Runtime pass). Ten cycles: 0.0 MB left every time. Engine footprint after the idle period, four runs: 253, 230, 193, 208 MB. The Swift engine got the same idle release (`ScanModelResidency`: 120 s, held through a scan and its tagging pass, freed before a description model loads); unit-tested, not run live. CLIP's checksum is skipped when the file's size and date match its last passed check (warm load 195 → 0.13 ms; a cold reload after an unload is 58–60 ms).
- **First look at the running Mac app.** Debug builds can write pictures of their own window (`FILEID_SELF_SHOT_DIR`; nothing of it in release builds, checked with `strings`). All ten pages were captured with no folder, during a scan and after a scan of 65 generated files, with the Swift engine, in eight launches. Found and fixed: the sidebar and header file counts were only refreshed when a scan ended with Library open (one capture showed "0 files ready to browse" 10 s after a 65-file scan); button text wrapped in Search & Moments and Best Takes; "65 of 63 shown". Found, fixed in the engines: two byte-identical files were offered as "2 takes", one starred "Sharpest".
- **Second and third look at the Mac app** (317 generated files with bursts, duplicates, documents and Unicode names; 202 camera JPEGs copied from Adlon in a separate scratch catalog; every page at 1440x900, at the minimum size and at Larger text; Swift engine). On the real photos: 14 people groups, 26 possible Best Takes groups, no false duplicates. Found and fixed, each with a before and after capture:
  - A search with no good match filled the grid with look-alikes: the app showed a fixed label and ignored the engine's summary. It now shows the summary, and with no good match and no name, tag or text match it says "No matches for …" and offers the weaker ones behind a button.
  - Document tiles were blank white (the centred crop of a portrait page landed on empty paper): they show the top of the page; pages with no marks and files with no thumbnail get a glyph; screenshots show their top-left.
  - Large Best Takes previews never loaded for big photos (Quick Look refuses about 4,000 px; the request is clamped to 3,072); the filmstrip no longer outlines every take in gold.
  - A person card could show more photos than faces (the stored count includes excluded faces): counted live. Organize Folders' map counted its "+ N more" node as one folder. "Zero KB", a clipped filter placeholder and a button that did not scale at Larger text, and copy paths truncated inside the home folder.
  - App tests 182. Open leftovers in NEXT.
- **Cross-engine timeline failure: cause found and fixed.** The two conformance cases that hand a video timeline from one engine to the other failed 6 of 30 runs before the fix ("The source changed during analysis" on an untouched file). The Swift engine stores a file's modification time as `Date.timeIntervalSince1970`; the Rust engine, Python and the harness store seconds plus nanoseconds; the two differ in the last bit for 732 of 3,000 random timestamps (24%). A timeline's source revision is the size plus the exact bits of that time, and the Swift timeline compared revisions as strings. All six failing runs showed exactly that one-bit difference and all 24 passing runs had equal bits. The Swift timeline now accepts a revision with the same size and a time within a microsecond (`VideoFrameMetadata.sameSource`, seven comparison sites), which is the rule both scanners and the Rust timeline already used. Nothing stored changes. After the fix 30 of 30 runs passed. On the merged tree the full Swift suite (1,179 tests) and the Rust engine tests (1,492) pass. These cases need a model and never run on CI, which is how this stayed hidden.
- **Verified on the merged tree `42dd0a86`, locally, by an agent that changed nothing** (2026-11-15): conformance Rust 75 pass; Swift with the Rust peer 96 pass and 1 known; Mac-hosted Rust 99 pass; each twice with the same counts. Rust engine fmt and clippy clean plain and with the Apple adapters, 1,493 and 1,516 tests. CLI 62, TUI 99, GTK 319. Swift release builds of every product and the full suite, 1,177 tests, 0 failed. WinUI source-contract 40, policy classes 214, IPC schema 71, whitespace format clean, every changed `.cs`/`.xaml` has its BOM. All 22 policy steps. The owner's real catalog, models, Trash and preferences had the same modification times before and after. Not run locally: release packaging, `cargo deny`/`cargo audit`, the WinUI app build, Windows and Linux conformance (CI runs these). Found: the two cross-engine timeline cases, which need a model and so never run on CI, fail in about half of runs (in NEXT, being investigated); and `apple/vlm.rs` looked for models under `HOME` while `models/mlx.rs` uses the home CoreFoundation resolves, so a hosted engine given only a test home could read the real model folder. Both now use one rule (`models::mlx::cache_root`).
- **macOS CI, two failures from this branch, both fixed.** (1) A v36 test did not compile on CI's Xcode 26.6 (this Mac has 27.2): one `#expect` chaining several untyped row comparisons was more than the older compiler type-checks in its time limit; rewritten as typed values. (2) With its GitHub skip removed, the scan-cancel test failed on the runner after 150 s with no scan phase: the workflow sets `FILEID_TEST_ENGINE_PATH` to `.build/release/FileIDEngine`, which by then is the App Store sandbox variant and will not scan a temporary folder (the same thing a verification agent hit locally). The test now prefers `FILEID_TEST_SCAN_ENGINE_PATH`, which the workflow points at the plain debug engine. The other seven workflows were green on that push, including the first CI compile of the WinUI search change.
- **Mac app, round 4.** (1) The preview sheet's oversized Quick Look request did not exist: every request already goes through the 3,072 px clamp and photos are decoded with ImageIO (6,500 and 8,200 px JPEGs rendered). What did hang was an image ImageIO cannot decode: the sheet now falls back to Quick Look and then shows a photo glyph instead of a spinner. (2) The capture mode's scroll was moving a hidden kept-alive page; fixed, and the Organize Folders roll-up node was seen for the first time ("+ 3 more folders, 3 files"; 8 shown destinations plus 3 is the header's 11, and the files add up to 19). (3) A launch with no window after a forced quit was reproduced (8 launches in a row, capture mode off too): AppKit stopped in window restoration. The app now ignores macOS's saved window state; ten kill-and-relaunch cycles each showed a window. Where the stuck state lived was not found. (4) Found by reading the new preview-sheet capture: every button in the sheet drew the keyboard-focus ring at once, because the sheet takes focus for its arrow keys and the ring read "something above me is focused". The ring now follows the button's own focus (`DesignSystem.swift`); a capture check is running. Scratch bundle preferences land in the real `~/Library/Preferences` whatever HOME says; the agent deleted its own, one from an earlier agent (`com.fileid.app.selfshot.plist`) is still there.
- **Face clustering measured, nothing changed.** The Swift baseline on the labelled People set was reproduced exactly (pairwise precision / recall 0.646 / 0.515 tune, 0.725 / 0.459 held-out). An offline harness built from the engine's own clustering code matched the engine's log (45 cores, 281 singletons). Mutual-kNN at k = 32, which the shared Rust engine already ships, gives the same clusters as single linkage on this set; tighter mutual gates cut synthetic bridges only by losing recall; a density gate does not cut bridges. BUGS.md was out of date about the Rust engine and is corrected. One side effect: opening an old evaluation snapshot with sqlite3 rewrote its `-shm` side file in `~/FileIDDev/Eval` (the snapshot, photos and labels are unchanged).
- **Selection checks look at videos on the portable engine.** A selected video was always answered "unsure" on Windows, Linux, the CLI and the TUI. It now gets the same check as a photo on its middle frame (672 px bound, as the Swift engine), decoded through the existing vetted-FFmpeg extractor the timeline uses (`video_export::analysis_probe` and `frame_rgb`, unchanged, so the version gate, argument list, protocol whitelist, 20 s timeouts, size caps and kill-on-cancel all apply). No new process launch site. No runtime, a failed or timed-out decode, an audio-only or zero-length file: "unsure", as before. Six unit tests with the decoder injected; never run against a real FFmpeg or model (none of the vetted kind is installed on this Mac).
- **The vector fix confirmed on the hosted engine with real models** (release build at `ab5ed3d5`). Date change with the same bytes: 6 vectors before and after, rescans processed 3, 0, 0. Vectors already missing: the next scan restored 3, the one after processed 0. CLIP installed after a first scan: 0 vectors, then 6 after the restart scan, then 0 processed. Five soak rounds (16 min): "a rescan analyses nothing new" passed every round; unload floor 146–346 MB. Not confirmed: that the date-change rescan skips the decode (the counter is only logged per 100 files). The same run failed ten "nothing owed" checks because the driver holds the careful reader cold and v36 now records those reads as owed; the driver's check now counts tagging only unless run with `--warm-reader` (not rerun). Two crash-repair checks inside the soak saw 0 files healed while the same sequence by hand healed 20; unexplained, in NEXT.
- **Reviewed naming evidence is validated on the Rust engine (Describe Files).** A port of the Swift `CatalogNamingContext` (`pipeline/naming_context.rs`, 13 tests): the file must still have the size and date the catalog recorded, a reviewed chapter or event label must be user-edited, current and usable (one chapter wins, else one event, else none), people come only from faces with the selected model, processing version, matching revision and a normalised vector, and placeholder names are dropped. The evidence is loaded again inside the write transaction and any difference writes nothing. A reviewed label now names the file in place of the model's proposal; a file that changed since its scan fails with `deep_source_changed`, as on the Swift engine. The chat "merge people" counts and examples skip excluded faces in both engines. The other half of that NEXT item, crop-publication recovery at startup, rested on a wrong premise and was not built.
- **Document keyword tags were sentence fragments (both engines).** The keyword extractor split text into phrases only at stop words and ignored punctuation and line breaks, so a heading, a list and the next line became one tag ("receipts meeting notes quarterly budget review travel plans"); a unit test even pinned such a tag. Now punctuation, line breaks and one-letter tokens end a phrase, and a run of more than four words becomes single keywords, identically in `util/keywords.rs` and `DocumentKeywords.swift` (same output for txt, md, csv and docx). Meeting notes now give "weekly project meeting notes", "quarterly budget review", "conference room". The messy-folder finding from the same captures is by design (only generic names count as not the person's own) and was left alone.
- **Photos re-read on every scan after a date change (shared Rust engine), found by the hosted soak's confirmation run.** The catalog drops a file's vector when its size or date changes. A photo whose date changed with the same bytes (touched, copied back, re-synced) was recognised by its hash, so it was not decoded again, and nothing put the vector back: the photo then had no vector, was kept out of the skip set by the missing-vector gate, and was re-read on every later scan without ever being embedded, and was missing from visual search. The Swift engine already carried the vector. Three changes: the writer reads the row's own vector before the upsert (same path, same content hash) and restores it; a row without a vector no longer counts as "already analysed" when the scan can embed, so rows that lost their vector earlier, or were scanned before CLIP was installed, are analysed once and then stay skipped; and the missing-vector gates need something that can run CLIP (the Mac adapters or ONNX Runtime), not just the weights on disk. The confirmation run (6 rounds, 22 min) also showed the unload floor at 201–434 MB again, clean restarts after kills, the crash repair behaving as designed (20 files healed once, then 0 and 0; a cancelled first scan still healed on the next), and that the rename reply during a scan is held by the mutation gate until the scan ends, which is by design and was the round-12 "incident" (the driver's wait was shorter than the scan).
- **Swift scan queue, cancel test, person counts.** The nine unexplained `scan_already_queued` errors in the Swift soak had two causes, both reproduced: the soak driver gave up after 20 s and sent the next scan while a 22–37 s scan still ran, and a `startScan` whose path is a NUL byte made the Swift engine scan its own working folder (`URL(fileURLWithPath:)` resolves an empty or cut-off path against the working directory). The engine now refuses a scan root that is not absolute or contains NUL (`isUsableScanRoot`, `folder_access_denied`); the Rust engine already did. `ScanCancellationTests` waits on events instead of fixed times, uses 600 files, and passed 30 of 30 under 40 busy loops, so its skip on GitHub runners is removed. `persons.file_count` is recounted over non-excluded faces everywhere it is recounted, in both engines (nothing flips `excluded` after insert, so there was no single place to hook). The same driver wait explains the hosted soak's round-12 rename incident, pending that agent's own timestamps.
- **Search with no good match, GTK and WinUI.** Both now follow the Mac rule: with a good match the engine's list shows as before; with none, only name, tag and text matches stay, with "Show N weaker matches" behind a button; with neither, "No matches for …". GTK (`tabs/library.rs`, `decide_search`, six unit tests) was captured against a live engine with CLIP: nonsense query, keyword-only query, a good query and the reveal, before and after. WinUI (`SearchStrengthPolicy.Decide`, `ClipSearchService`, `LibraryViewModel`, one button in `LibraryView.xaml`) has 39 policy tests in a scratch project and is otherwise uncompiled until CI. For the GTK captures the agent loaded a copy of pip's ONNX Runtime 1.30.0, the build that contains Microsoft's uploader, with telemetry turned off and a scratch home; no uploader state folder was created in that home and the owner's own was untouched (last changed 29 August). The copy is deleted and the agent rules now forbid it.
- **Catalog v36.** The scan's failure memory (three failures with the same size, date and engine build, then skipped) moves out of `scan_catchup.stages = 4` into its own `scan_failures` table; the migration carries existing rows over. Only the Rust engine ever wrote it; the Swift engine now clears a file's row when it analyses the file. No index was added: `idx_files_file_ref` has existed since v8 and the heal lookup already uses indexes (0.020 ms per lookup on 200,000 rows; 118.6 ms with them dropped), so that NEXT item was wrong. Both engines migrate a v35 catalog to identical rows in all four writer/opener pairs. An older app refuses a library this build has opened.
- **Careful text reads are owed on the Mac-hosted Rust engine too.** The adapter's text and PDF replies say when the careful reader was not available (`carefulOwed`, additive JSON, no ABI change); the Rust scan records the Swift engine's stage bits and catches up in the scan's finishing phase under the same rules. Checked with real Vision on 12 rendered notes with the reader held cold: 12 owed after the cold scan, 0 after a warm rescan with corrected text, and the same when one engine scans cold and the other catches up, both ways. The PDF half was not run against real Vision.
- **Mac-hosted Rust engine soaked with real models** (release, `apple-adapters`, MLX CLIP and RAM++ confirmed in the log on every load; about 3,000 generated files plus 339 camera files copied from Adlon; 53 minutes, 14 rounds, 14 SIGKILLs across model load, tagging pass and after-scan pass; `soak.py --flavor hosted`). Rounds 1–11 held disk integrity, catalog-equals-disk, `integrity_check`, `foreign_key_check`, empty test Trash, no panic or lock lines. Footprint after the idle unload stayed between 172 and 449 MB over eight unload/reload cycles (the old 860–890 MB floor is gone); loaded footprint 1,436 → 1,586 MB over eleven rounds (quartile medians +1.7%); 64–65 descriptors, 33–35 threads. Every restart after a kill was clean. First scan with models on the real files: 3.4–6.9 files/s at load 24–30, about 8 tags per image, every image embedded. No ONNX Runtime on this Mac, so faces and the text half of hybrid search were off. **Not clean:** the run's summary was lost to a driver crash; round 12's "rename during a scan gets its reply" failed (the rename was applied; the driver saw no reply in 20 s during a 21 s scan; late or lost is open) and the driver's leftover name broke rounds 13–14; "a rescan analyses nothing new" failed every round. Two engine fixes came out of it: the crash self-heal reopened every face-bearing file on every scan for the rest of the process after an unclean shutdown (it now stops after one finished scan of the folder; a cancelled scan leaves it due), and documents were re-read on every scan when the BGE weights were installed with no ONNX Runtime to run them (the gate now needs both; believed to be the cause of the rescan failure, a confirmation run is going). The agent also disclosed that one `cargo test` ran with a scratch HOME and so fetched crates from crates.io into a scratch registry (deleted), and that it killed build processes by name.
- **Best Takes after scans.** The library-wide grouping job starts by itself after a scan that stored new or changed photos or videos, once nothing else heavy is running or queued, at the lowest priority and at most once per scan; it reads stored embeddings only (3,000 images: 22–100 ms in the Rust release build, about 1 s in a Swift debug build under load 60). Every take path now uses one identity for "the same file" (stored hash and size, up to 16 MB), so two different large videos with the same sampled hash stay two tries.
- **Best Takes.** Copies of one file (same stored hash and size, files up to 16 MB, lowest id kept) are one try in automatic groups; a chip such as "Sharpest" needs a rival that scores lower. Both engines, shared conformance case.
- **WinUI** Library shows the helper's search summary in place of the count (policy class with 22 tests; CI compiled it). The shimmer placeholder is a fixed band on purpose: its storyboard animated a gradient offset without `EnableDependentAnimation`, so it never ran.
- **GTK** records People merges, Best Takes Trash, Organize Folders moves, smart renames, Library bulk rename/tags and Chat cards in Recent changes, so Ctrl+Z covers them. Pages are built on first visit, with the newest event of each running job replayed to a page built late; Organize Folders stays built at startup (release builds, 8 alternating launches each: first frame median 630 → 453 ms, footprint 128 → 115 MB).
- **Soak** (`shared/scripts/e2e/soak.py`, `soak_library.py`, `soak_odd_audio.py`; about 3,000 generated files; each round scans, changes the disk, searches, trashes and restores, renames and undoes, plans/applies/undoes Organize Folders, cancels, pauses, overlaps commands, sends 21 malformed lines, and kills and restarts a second engine mid-scan).
  - Rust engine: 208 rounds in 50.5 min and 132 rounds in 30.1 min, no invariant failure (no file lost or altered, test Trash empty, catalog equals disk, integrity and foreign-key checks clean). Descriptors 60–61, threads about 50, footprint flat at steady library size (median 200 MB). Fuzzers at 50,000 IPC lines and 12,000 decoder inputs pass on the default seeds. Keyword search on 100,000 synthetic files: median 10.1–10.7 ms, p95 45–47 ms (load 22–39).
  - Swift engine: 57 rounds in 50.3 min, no invariant failure, no engine bug; descriptors 55–57, footprint median 132 MB with no growth; 25 malformed audio files handled.
  - Found and fixed: a WAV declaring sample rate 0 panicked the audio probe in the Rust engine and was retried every rescan (refused before the decoder); a malformed m4a (a nested box of size 0) panicked the audio library (refused; decoder fuzzer seeds 1–16 pass at 12,000 inputs); Organize Folders planning took 40–86 s just above 5,000 files on the soaked library. Cause: at 5,000 clustering switches to an HNSW graph, and the filename/tag vectors of the non-image pass tie exactly so often that every insert visits nearly every node (199.7M distance evaluations at 5,200 vectors); copies added identical vectors on top. Now that pass stays exact and identical vectors share one node: 42.5 s → 0.6 s at 5,049 files, 2.8–3.2 s at about 10,000. A 20-minute soak on the fixed build with 5,714 files: no invariant failure, plan step median 2.5 s at load 43.
  - Found, decided and built: hidden rows of files that are gone were never removed by the Rust engine (the Swift engine deletes them at once). They are now removed 30 days after they were hidden, at the end of a complete clean walk, 200 rows per transaction, with their tags, text, embeddings, faces and crop files; people are reconciled; nothing is removed after a cancelled or partial walk or when a timestamp lies in the future (DECISIONS). Ten unit tests. A 20-minute soak with the period set to 0 (105 rounds): hidden rows 0 throughout, catalog 3.9 → 7.9 MB against 14.4 MB in 30 minutes before; the growth that remains is in other tables and was not chased.
  - Checked, not a bug: corrupt images are retried three times and then skipped until they change; a forced rescan retries them.
  - Not soaked: anything with models installed (tagging, hybrid search, Describe Files), the Mac-hosted Rust engine, the apps.
- **Earlier the same day:** the interrupted 4B selection experiment was read and its count-and-framing question not adopted (held-out precision 0.478 → 0.364); SHIP and NEXT were brought up to date.
- **Digests refreshed:** `engine_client.rs` (GTK, `send_with_id`), `bulk.rs`, `trash.rs`, `server.rs` (command id), `apple/ffi.rs` (one declaration; the owner approved it after the session's permission check refused the agent's commit). None adds a URL, socket, HTTP client or process launch.

## 2026-11-14 — One branch for everything open: main, the main-CI fix and the WinUI audit merged in; merge-time breaks fixed; Chat merges confirm and undo on GTK and WinUI

`agent/engine-tagging-breakthroughs` (PR #331) now also holds origin/main (#334 leftovers, #336 GTK search strength), `agent/main-ci-fix` (#335) and `agent/winui-audit` (#332). PR #331 had stopped running CI because it conflicted with main. Local results on the Mac for the merged tree: Swift release builds (engine, app, AppleKit, test-Trash engine) and 1,115 tests; Rust engine fmt + clippy + 1,420 tests plain and clippy + 1,443 tests with `apple-adapters` (1.98); GTK app clippy + 292 tests; CLI 62 and TUI 99 tests; all 22 policy scripts; the three conformance suites as CI builds them (Swift 92 pass + 1 known, plain Rust 72, app-hosted Rust 95). **Nothing checked on screen; the WinUI app is compiled only by CI.**

- **Breaks the merges introduced, found by building locally:** main's GTK search-strength summary and Best Takes goal panel were written against the old per-listener event channel and did not compile against this branch's shared event queue (`tabs/library.rs` now waits with the queue's `deadline` guard, `tabs/takes.rs` passes the reply by value). Eight new WinUI C# files (four services, four tests) had no UTF-8 BOM, which the Windows workflow's charset step and `dotnet format` both reject.
- **Chat merges (GTK and WinUI).** Pressing Merge on a Chat card now asks first with the same confirmation People uses, and a finished merge offers "Undo merge", which undoes each merge from the engine's `person_merge` journal, newest first. No undo is offered after a partial failure or when the engine sent no operation id. GTK compiled and unit-tested; WinUI source-checked only.
- **Merge resolutions:** STATE.md and DECISIONS.md keep both sides. In `check_runtime_egress.py` each conflicting digest was taken from the side that changed the file (four WinUI files from `winui-audit`; `bulk.rs` and `prewarm.rs` from this branch); every one equals a digest that side had already audited.
- **Local checks for WinUI on the Mac:** 40 source-contract tests and 169 policy tests in scratch net10.0 projects, the BOM and URL-allowlist steps re-implemented in Python, and `dotnet format whitespace --folder` on a CRLF copy of the sources (it flags a missing BOM and bad indentation; verified with a broken copy).
- **Duplicate photos could stall a scan for 45 s (shared engine).** When the first copy of an image cannot share its analysis (no models installed, or it failed), the copies behind it claim the image in turn. Copies already with the workers could then all wait on a newer first copy that was still being decoded, leaving no worker to analyze it until the 45 s wait ran out. This is what the "known flake" `identical_images_all_complete_when_no_analysis_can_be_shared` was: 0.01 s normally, 1 failure in 25 runs under 60 busy processes. Now at most `workers - 1` workers wait on a twin at once and the last one analyzes its copy unshared (`TwinWaiters`); 500 runs under the same load pass, slowest 0.66 s. Also fixed from reading the code, not observed: a decoder claiming an image after a failed owner replaced the list of copies that owner had not yet handed over, which would have dropped those files from the scan.
- **WinUI startup log** passes the engine path and the auto-scan folder name through `PathRedactor`; `App.xaml.cs` digest refreshed (two redaction calls, nothing else).
- **CI round 1 on the merged head:** everything that had finished passed except one WinUI source-pin test (`ActionsRunOnlyFromTheirCardButtons`: the card's click line must call the runner itself). The merge confirmation now runs inside that handler. The scratch projects cannot compile that test file, so its check is reproduced in Python before pushing.
- **Not from these runs:** `~/Library/Application Support/Microsoft/DeveloperTools/.onnxruntime` changed at 09:23, before any engine ran, and is held open by the unrelated `headroom` proxy; FileID's own state folders and `~/Documents/huggingface` were untouched.

## 2026-11-13 — Convergence merged with the audit work; shared-engine fixes (catalog v35); GTK and WinUI fixes

One integration branch (`agent/engine-tagging-breakthroughs`, PR #331) now holds the four audit rounds, the convergence work from main (#327: the Mac app runs the shared Rust engine by default), and three new pieces of work. Local results on the Mac: Swift 1,110 tests, Rust engine clippy + 1,417 tests on 1.98, Linux app clippy + 288 tests, CLI 62 tests, all policy gates. **Nothing checked on screen; Windows and Linux builds are verified only by CI.**

- **Shared engine, database and search (catalog v35).** Indexes on the child tables' file and person columns (the invalidation trigger and deletes scanned whole tables). The integrity check runs after `ready`. The visual search index is a binary snapshot (the JSON one failed above roughly 80k images and left semantic search off); changes are kept in a small delta and the graph is rebuilt only past max(256, 10 %). Face clustering is skipped when its inputs are unchanged, writes only faces whose person changed, and keeps person ids stable on the portable path (a behaviour change). Lane-based dot products, a four-connection reader pool, cached take models, sampled duplicate hashing.
- **Shared engine, scan.** Cloud-only files are left out on macOS (`SF_DATALESS`) and counted in the notice; a known Windows placeholder is no longer rewritten every scan. Moved or renamed files re-bind without analysis. Identical-photo reuse now works on the Mac-hosted path, and a waiting copy is hashed only. A file that fails three times with the same size, date and engine build is skipped until one of them changes. Models load when the first file needs them, overlap the walk, and stay resident 120 s; a rescan with nothing to analyse loads nothing. Analysis runs on dedicated `fileid-tag-N` threads instead of runtime threads. After-scan tagging is ported with the same `scan_catchup` rows: **on by default on the Mac-hosted engine, off on Windows and Linux** (`FILEID_RAMPLUS_DEFERRED=1`).
- **GTK app.** Duplicates no longer re-hashes in the background; engine events are shared and never block on one listener; commands go through a writer thread; the lava lamp draws on the GPU at 20 fps and stops when it cannot be seen; on-disk thumbnail cache; Settings opens before the first folder; every People merge asks first; plain error text.
- **WinUI app (PR #332, compiled only by CI).** Cheap logging with redacted paths, shared thumbnails with three workers, helper-ranked search, merge undo through the engine journal, page-scoped Undo, Trash reasons, plain error titles.
- **What the Mac-hosted Rust engine still lacks against the Swift engine:** a "careful read owed" marker (the adapter's text read has no owed flag), so files scanned while the careful reader is cold are not caught up there.
- **Known flake:** `identical_images_all_complete_when_no_analysis_can_be_shared` failed once in ten-plus full runs under heavy machine load (a 20 s wait elapsed). Not reproduced since; watch it in CI.
- **Housekeeping:** 23 merged branches deleted; 27 sync-conflict "* 2.swift" copies (each identical to a committed revision) moved out of the repo to `~/FileIDDev/scratch/sync-copies`; the Rust 1.98 toolchain had vanished from the Mac and was reinstalled; scratch build folders were cleared after the disk filled.

## 2026-11-13 — After-scan tagging and careful-text catch-up (catalog v34), merge undo on every engine, pages kept alive, reuse across scans

Round 4 of the Mac audit. Swift 1,060 tests (three clean runs), Rust engine clippy + 1,290 tests on 1.98, Linux app clippy + 250 tests, CLI tests, IPC DTO, catalog schema and egress gates pass. **Still nothing checked on screen.**

- **Tagging no longer caps the Mac scan (catalog v34, `scan_catchup`).** With RAM++ installed the scan stores classifier tags and marks each image as owing tags; a "Tagging photos" pass inside the scan's finishing phase then runs RAM++ and rewrites the auto tags, and re-reads text where the new tags open the text gate. `FILEID_RAMPLUS_INLINE=1` restores the old behaviour. Measured on the M1 Pro (release engine, RAM++ through ONNX Runtime/CoreML because no Metal library sits beside the scratch engine, 61 photos): files listed after 16 s instead of 144 s; whole scan including tagging 72 s instead of 144 s; **tags, scores and text identical on all 61 files**. With the MLX GPU path the pass should be faster than the 1.1 files/s seen here; not measured.
- **Careful text reads are owed, not lost.** A file that needed a careful read while the reader was cold is marked; the reader warms when the main pass ends and a catch-up reads those files. Measured: with the reader enabled nothing stayed owed and one more photo of the 61 got text.
- **Behaviour to know:** `scanComplete` arrives after the catch-up, so a new scan waits for tagging or a Stop; an interrupted catch-up resumes on the next scan of that folder (not at launch); the Rust engine creates the v34 table but does not use it.
- **Merge undo on every engine.** The Rust engine writes the same `person_merge` journal and serves the same undo; conformance passes alone and cross-engine in both directions (Swift merges, Rust undoes, and the reverse). GTK's "Undo merge" uses it; WinUI still needs wiring. Rust Describe Files failures send a plain sentence; detail goes to the log.
- **Pages stay mounted across tab switches** (`Views/PageKeepAlive.swift`): up to four pages, hidden ones do no polling, reloads, playback or shortcuts and catch up on return. Organize Folders no longer re-plans on every visit.
- **Identical photos reused across scans (Mac engine).** A new file whose bytes match a finished row takes that row's analysis when the same models are loaded; a touched file keeps its rows. Measured: 150 HEICs scanned in 5.3 s; a second scan with 150 new copies and 20 touched originals took 1.5 s, all 150 copies identical to their originals and all originals unchanged.
- **Decode-ahead stage built and left off** (`FILEID_DECODE_AHEAD`, `ScanDecodeAhead.enabledByDefault`): 400 HEICs 12.8 / 12.7 / 12.8 s off, 12.6 / 12.6 / 12.6 s at depth 8 with identical rows. About 1 %, not worth the memory.
- **App leftovers:** no polling left in `CatalogWrites`; Chat rename uses the Name style; CLI wording; "Suggested name (before your name style)".
- One egress digest refreshed (`bulk.rs`, audited). Decode-ahead and pause tests made count-based so they hold on a busy machine.

## 2026-11-12 — Merge undo, Mac identical-photo reuse, download resume, cheaper lava lamp, plain wording on Windows and Linux (IPC 1.27.0)

Round 3 of the Mac audit. Builds pass; Swift 1,024 tests (193 shared, 137 app, 686 engine, 8 other), Rust engine clippy + 1,278 tests on 1.98, Linux app clippy, C# IPC tests 70/70, IPC DTO check, catalog schema check and the egress gate all pass. **Still nothing checked on screen.**

- **Undo for People merges (Mac engine + app).** `mergeClusters` writes a `person_merge` record into `catalog_operations` / `catalog_corrections` in the merge's transaction (no migration; catalog stays v33). Undo recreates the merged-in person under its old id, moves back the faces that still exist and still belong to the target, and restores names and verdicts. The app shows a 10 s Undo toast after any merge (Chat merges too) and an "Undo last merge" button in People for merges from the last 24 hours. Confirmations stay and now say it can be undone.
- **IPC 1.27.0 (additive):** `BulkActionItem.operationID` and `BulkActionItem.reason` (`changed` / `protected` / `missing` / `failed`); `undoFaceReview.operationID` accepts a merge id or `"lastPersonMerge"`; `listFaceReview` queue `"mergeUndo"`. Mirrored in Swift, Rust and C#. The Swift engine sets `reason` on Trash failures and the Mac app prefers it over matching words; the Rust engine sets `missing` / `changed` / `failed`. **The Rust engine has no merge undo yet.**
- **Identical photos analyzed once in the Mac engine** (`Pipeline/TwinReuse.swift`): hash first, a per-scan registry, later copies take the first copy's tags, faces, text and embedding with their own path, dates and Year tag. In-scan only (no seeding from earlier scans); `FILEID_TWIN_REUSE=0` turns it off. Tested end to end with real Vision on JPEG and HEIC; **speed on a real library is unmeasured**. HEIC files are read once; the MPF marker walk reads 64 KiB once.
- **Downloads resume across a relaunch** for hash-pinned files: finished pieces live in a `resume-…` staging folder with a manifest and lock, are length-checked on reuse, and the assembled file is still hashed in full. Stale folders are swept after 7 days. Not exercised against a real interrupted download.
- **Lava lamp:** wax drawn at a third of the window size and stretched back, 20 fps instead of 30; the Detail pane no longer blurs the lava under its 80 % fill. Needs the owner's eyes.
- **Small app items:** Best Takes waits on replies instead of polling; Chat shows "Put back" after a restart; the preview's one-file rename uses the Name style and confirms; Spotlight sends only rows whose content fingerprint changed (first pass re-sends all once); thumbnail replies decode off the main thread; Welcome routes errors by model id.
- **Windows and Linux wording:** the shared engine's user-facing errors and job titles now match the Mac's plain sentences (kinds unchanged; conformance-pinned strings kept; `emit_scope_failure` in `deep_analyze.rs` still forwards raw text because tests pin it).
- **Speech permission:** left with the helper. It only prompts during Describe Files and Find moments, which the user starts; macOS grants speech per process, so the app cannot ask on the helper's behalf.
- **Digests refreshed** after a diff audit (no host, session or process launch added): EngineClient.swift, StreamingDownload.swift, and Rust bulk.rs, prewarm.rs, restructure.rs, trash.rs, server.rs, deep_scope.rs. SpotlightIndexer reads its local record with `FileManager.contents(atPath:)`.
- **Measured on the M1 Pro (release Swift engine, isolated home, CLIP + faces installed, no RAM++; load average was above 150 from other work, so read the ratios, not the absolutes):**
  - Identical-photo reuse: 120 files (40 photos, three copies each) 5.6 / 5.9 s with `FILEID_TWIN_REUSE=0`, 3.5 / 3.3 s with reuse; all 120 rows (tags, faces, hash, embedding) identical between the two.
  - Vision classifier device (`FILEID_VISION_CLASSIFY_DEVICE`, new measurement switch), 499 photos, alternating runs: Neural Engine 17.8 / 16.0 s, GPU 19.5 / 16.7 s, CPU 28.1 s; tag Jaccard against the Neural Engine 0.991 (GPU) and 0.995 (CPU); faces and text counts unchanged. **Not adopted:** the GPU is no faster.
- A flaky app test (`ReadStorePresentationTests`, "database is locked") got a busy timeout on its writer; 12 clean runs.

## 2026-11-12 — Mac app audit fixes: destructive actions, models, plain language, app and scan waste

Five agents fixed the audit's open items on disjoint files; integrated on `agent/engine-tagging-breakthroughs`. Both products build; 980 Swift tests pass (181 shared, 128 app, 663 engine, 8 other); the egress gate passes. **Nothing was run on screen**: every behaviour is compile- and test-checked only.

- **People:** every merge path confirms and says it can't be undone (the helper can only undo merges made through the review queue); bulk merges show progress with Stop; move, tag and replace confirm; failed name saves are reported; match strength is words, not percentages.
- **Describe Files and models:** the page shows whether the model is downloaded and its size, asks before a download, shows real progress with Cancel and a failure card; Settings can download, cancel and remove a description model; "Download the essentials" covers only the four required models and Return can't start a download; friendly installer failures. New installs keep description models in `~/Library/Application Support/FileID/Models/huggingface`; an existing `~/Documents/huggingface/models` stays in use (no migration).
- **Renaming:** the three rename paths use one naming path (Name style honoured), always confirm, and share a 10-batch undo journal (`bulkRename.batches.v3`).
- **Library and shell:** plain crash and error text; ⌘K searches first; Find Similar failures are shown; tiles show real names; choosing a folder mid-scan asks; Library reloads at most every 5 s at the top during a scan and otherwise offers "New files · Show"; preview no longer loads the whole library; thumbnails get a 2 GB disk cap, cancellable renders and a 2048 bucket; Spotlight indexes incrementally; indeterminate bars stop when the window is hidden; dead sidebar views removed.
- **Duplicates, Organize Folders, Best Takes, File Tools, Chat:** copies show their folder; Trash undo is separate per page; digests are cached for the session with a 64 KiB prefilter; large plans need an extra confirmation or are disabled; the move result banner now appears and reports failures; ⌘⌫ (not Return) trashes takes; scores are words; codec terms are plain; Chat merge confirms and Chat follows the Describe Files model.
- **Swift engine:** plain error messages (kinds unchanged), `VLMDownloaderError` descriptions, downloads in ~32 MB pieces with 3 retries and in-process resume, "No internet connection" after 15 s, accurate purpose strings, engine version from the bundle. Scan waste: moved or renamed files re-bind without analysis, cloud-only files are left out and counted, files that can never get a CLIP row stop being retried, hash heal skips tiny files.
- **Reverted:** the engine's speech-permission change (it would have left speech off for new users with no app-side prompt).
- **Digests refreshed** under the owner's "fix all the open problems": EngineClient, ThumbnailService, CLIPModelInstaller, DocText, VLMDownloader, StreamingDownload. Diff audited: no host, session or process launch added.

## 2026-11-12 — Mac app critical audit: first fixes landed, most findings open

- **Audit:** four source reviews (first run and Library; People, Duplicates, Describe Files, Organize Folders, Best Takes, File Tools, Chat; Settings, models and errors; app performance) found about 250 issues. Nothing was checked on screen. The scan-engine performance review had not reported when this was written.
- **Fixed (builds; 128 app tests pass):** People has a Group faces button where the copy asks for it, and a dropped card asks before merging and reports failure honestly. Duplicates confirms the per-group Move to Trash and always keeps one file per group, look-alikes included. Settings opens before the first scan. Stop and Close folder stop only the scan. Start over says it erases the whole library. A stopped helper shows Restart, unknown notices get readable titles, a scan that could not be sent says so, the user's own cancel is not an error, and the stopped notice clears on recovery. Factory Reset removes FileID's Spotlight items; Settings has a Privacy card with a Spotlight switch (on by default).
- **Performance fixes:** face crops own their pixels (a cached crop used to pin its whole photo); the thumbnail gate serves the newest request first; `ReadStore` writes only counters that changed; Duplicates regroups look-alikes at most every 15 s during a scan and cancels on leaving.
- **Blocked on the owner:** `EngineClient.swift` and `ThumbnailService.swift` changed, so `check_runtime_egress.py` fails until their reviewed digests are refreshed. No network code was added. The PR for `agent/engine-tagging-breakthroughs` could not be opened from the agent session.

## 2026-11-12 — Shared engine: identical images analyzed once, camera JPEGs from their MPF preview, Mac tag rules ported, tag evaluation harness

- **Identical images share one analysis** (Rust engine, Windows and Linux; `pipeline/twin_reuse.rs`). The decoder already hashes a file before decoding; a byte-identical copy of an image analyzed earlier in the scan, or in an earlier scan, now skips decode, faces, CLIP, RAM++ and OCR, and the writer copies the twin row's tags, embedding, text and faces (crop files included). The copy keeps its own EXIF, year and camera chips. A copy whose twin is still in flight waits for it (FIFO keeps the twin's row ahead); a touched file keeps its own rows; a copy with no twin row is marked for retry. `FILEID_TWIN_REUSE=0` turns it off. Measured on the Mac (Rust engine, CPU, RAM++ installed): 40 camera photos plus two copies each, 380 s → 104 s, every copy's tags, faces, hash and embedding identical to its original.
- **Camera JPEGs decode from their MPF large preview** (`pipeline/mpf_preview.rs`, the Mac's `JPEGPreview` rules, DECISIONS 2026-11-10): full image at least a third larger than the 2048 px scan floor, file tagged sRGB, preview upright, same shape within 1 %, at least two thirds of the floor. 24 of the 40 Sony JPEGs above took the path (`mpf_previews` in `[STATS]`); `FILEID_JPEG_MPF_PREVIEW=0` disables it. Output parity against full decodes was measured on the Mac engine (tags Jaccard 0.97, CLIP cosine 0.997, faces 384 → 385); the Rust path was checked for identical results between copies and on a synthetic MPF file, not yet against the people labels.
- **Tag rules ported from the Mac** (`models/ram_plus.rs`): the colour / body-part / "person, play, game" suppress list, `refine_tags` (a one-word tag that ends another tag goes, goggles yields to sunglasses, one people word per image) and, in `tagging.rs`, no people words when face detection ran and found nobody. `FILEID_RAMPLUS_MAX_TAGS` and `FILEID_TAG_CAP` widen the caps for sweeps.
- **Tag evaluation harness** (`shared/scripts/eval/tag_eval.py`): scores stored tags against the 72 labelled subjects of the private search set (499 photos, tune / held-out by event), scans with an isolated engine home, and can re-select tags offline from a `--wide` catalog (every RAM++ candidate ≥ 0.3) to try rules without rescanning. RAM++ for the Rust engine on the Mac lives in `~/FileIDDev/Models-eval/ram_plus` (pinned manifest hashes verified) and the eval home in `~/FileIDDev/scratch/tag-eval/home`.
- **Measured** (held-out subjects, Rust engine, default selection): before P 0.826 / R 0.397 / F1 0.537 at 7.6 tags per photo; with the Mac rules P 0.789 / R 0.420 / F1 0.548 at 6.9. RAM++ sees 71 % of the labelled subjects at ≥ 0.3 but its per-class thresholds (mean 0.69, "baseball stadium" 0.87, "television" 0.9) keep recall at 0.40; see DECISIONS for the threshold cap and the CLIP agreement that were measured and not adopted.
- **Checks:** engine clippy (1.98, `-D warnings`) and tests pass on the Mac; a 61-photo default-mode scan matched the offline selection on 54 photos, and the 7 others are explained (two photos timed out in the wide run; a people word removed after the cap leaves 7 tags, as on the Mac; the MPF preview frame moved an eighth tag on two Sony photos); the live state folders were untouched by every run. The Windows GPU box still has to time both decode changes (`iterate.ps1`, with `FILEID_TWIN_REUSE=0` / `FILEID_JPEG_MPF_PREVIEW=0` as controls).

## 2026-11-13 — GTK Library shows the search strength summary (`agent/gtk-search-strength`)

- **GTK:** Library text searches of three or more characters now also ask the engine (embed the text, then a hybrid catalog search), like the Mac. The grid takes the engine's order (good matches first) and the count shows its summary, for example "3 good matches, 1 weaker.". With no embedding, no reply or no message, the keyword rows and file count stay.
- **Tests:** three unit tests in `tabs/library.rs` (singular, plural, zero weaker, zero good, no message, three-character rule). WinUI shows no summary yet.

## 2026-11-13 — Fix main CI on the self-hosted runners (`agent/main-ci-fix`)

- **Four main-only failures:** conformance prints UTF-8 now (a cp1252 console crashed on a non-ASCII failure message and hid the case); `restructure-shortcut-apply-and-undo` is skipped (`requiresSymlinks`) when the runner account cannot create symlinks (the likely Windows failure, to be confirmed by the next main run); the two `archive_names` zip tests build their archives in-process (no `zip` tool, also run on Windows); the identity test sets an explicit mtime after rewriting; the Windows app job installs the 10.0.1xx SDK band because the runner's VS 2022 MSBuild 17.14 rejects SDK 10.0.4xx.

## 2026-11-12 — Swift startup reconcile reads Rust's Trash log (`agent/left-trash-reconcile`)

- `TrashJournal.reconcile` now also walks the valid entries of `trash_log.json` (HMAC-checked with the shared key, never modified) and drops catalog rows of files provably in the Trash (original path gone, Trash entry found by recorded path or inode), the same rules as for its own journal. It no longer returns early when its own journal is empty. `RustTrashLog.verifiedBatches` is shared with `find`.
- Test `reconcileReadsTheRustLogAfterAKill` (Rust-format log, batch killed midway, forged entry, restart on the same catalog, test Trash folder only).
## 2026-11-12 — NEXT.md leftovers checked against the code (`agent/left-verify`, docs only)

- Ticked: the Stage 1 leftovers (merged the two duplicate lines; the app-hosted scan writes no `rust-align112-v1` faces), and the Convergence item (Stage 10 bundles the pinned official ORT 1.22.0 dylib).
- Narrowed: Stage 2 (the Swift test Trash root is done; the startup reconcile still reads only `trash-journal.json`) and Stage 6 (the `ffi.rs` digest and the SFace ORT 1.22 measurement are done; only the group-shot re-label remains).
- `check_current_docs.py` passes. No engine runs; no code changed.
## 2026-11-12 — One `model-benchmarks.json` format (`agent/left-benchmarks`)

- **Format:** the Swift engine's file is now the only one: a plain object keyed by model id, each entry a `ModelBenchmark` with its own `hardware`. The Rust engine reads and writes it on every platform (`models/benchmark.rs`); before, it kept `{"results": [{model, hardware, benchmark}]}` in the same file name, which the Swift engine could not read, so the hosted `listModels` showed none of the Mac app's results and the app showed none of Rust's.
- **Import:** a file in the earlier Rust format is rewritten in the shared format on first read; the original stays beside it as `model-benchmarks.json.rust-v1`. Like Swift, a save keeps only this machine's results.
- **Hardware string:** the Mac-hosted engine files results under the Swift engine's wording (`chip · N GB · N cores · macOS x.y`), so both engines match each other's entries. Other builds keep the tuning fingerprint. The MLX benchmark result is stored under that string.
- **Windows and Linux:** the apps never read the file; they get benchmarks from `listModels`. Nothing changes for them except the engine's file format (imported once).
- **Conformance:** `models-mac-benchmarks-shared-format` (both engines list identical `benchmark` fields from a pre-written file; another Mac's entry and an unrecorded model carry none) and `models-mac-benchmarks-rust-format-import` (Rust only). New `{hardware}` placeholder; tree file contents expand placeholders. No model loads.
## 2026-11-12 — Stage 3 leftovers: respect-off parity and streaming threshold (`agent/left-restructure`)

- **Which plan is right.** A labelled synthetic tree (44 well-placed files: four 8-file topic folders plus two identical-content twin folders of 6, and 6 strays) scores a plan by how many well-placed files it relocates. Swift before: 6 well-placed files relocated, and all 44 left unsettled for the rule cascade to re-propose; Rust: 0 and settled. Rust's stay-put guard and junk-prototype filter are right, so they were ported into Swift.
- **Swift changes** (`RestructureSemantic.swift`, `Restructure.swift`): stay-put guard, already-home and settled files skipped by the rule cascade and non-image pass, one new-folder-name registry across the image, document and non-image passes, junk folders excluded as image prototypes, tagless clusters named by month and year.
- **Tests:** four Swift unit tests mirror the Rust ones (stay-put, strays route, month naming, labelled tree); Rust gained `labelled_tree_moves_only_the_strays`; conformance case `restructure-semantic-passes-without-the-respect-stage` (`FILEID_RESTRUCTURE_RESPECT=0`) passes on both engines.
- **Streaming threshold:** Swift 50,000 to 150,000, matching Rust, with the same env override. Reason: the embedding map is capped per memory tier, so the semantic cost is bounded, and 50,000 sent real libraries to the cascade with no respect stage. Rust measured 16 s / 668 MB at 71,333 files (release); Swift at 71,000 synthetic files (debug build, load 30-50) took 199 s / 911 MB RSS, an upper bound, not a release number.
- **Streaming and the respect stage:** not added; the stage needs whole-library state (see CONVERGENCE Stage 3).
## 2026-11-12 — Stage 8 leftovers: timeline conformance case, MLX warm-up measured (`agent/left-timeline`)

- **Timeline conformance.** New `timeline.json` with two cross-engine cases (`timeline-cross-swift-then-rust`, `timeline-cross-rust-then-swift`). The harness (`conformance.py`) gained a case field `"model": {"repo": ...}`: it looks for the installed model under `$FILEID_CONFORMANCE_MODELS` or `~/Documents/huggingface` (read only), clones it with `cp -cR` into the case's scratch Hugging Face root, sets `FILEID_HF_CACHE_ROOT` for every engine it starts, and skips the case when the model is absent (CI has none; a real model is too large to ship and nothing may download one). A stub cannot work: MLX has to load real weights (the stub-install case `models-mac-mlx-verified-install-needs-no-download` already covers install verification). Each case: first engine prewarms, runs a quick timeline on the 19 KB synthetic clip, the other engine starts on the same catalog and enqueues it again. Pinned: the job completes, 2 scenes (0-2 s, 2-3 s) with Swift's `timeline-scene-v1/qwen3_vl_2b@<revision>` ids, and the scene rows (ids, times, captions) are identical after the second engine. Captions were word for word identical across engines in both orders. Both pass locally (Qwen3-VL 2B scratch copy).
- **Warm-up: not landed.** Tried a once-per-process 1-token test-card generation spawned beside the first video's frame decoding. 4 copied clips (V07, V09, V14, V23; 87 s of video), 2B scratch copy, release build, network denied, load 22-35, alternating runs. Without CLIP: quick 23.1-33.2 s with the warm-up vs 23.1-37.4 s without (4 baseline reps). With the CLIP tower: 15.1 s both ways in 5 of 6 runs (one first run with the warm-up 20.2 s at load 25). The warm-up itself costs 0.6-1.1 s. No cold first caption showed in either build (first-video caption 1.7-1.9 s), so there is nothing measurable to remove; the 5-6 s seen earlier did not reproduce. Code reverted.
## 2026-11-12 — BGE text CoreML EP A/B (`agent/left-bge`)

- BGE text, ORT 1.22.0 release, pinned model: Rust CoreML (Swift's config) is bit-identical to Swift but 6x slower than CPU (42 vs 6.5 ms mean); CPU vs Swift differs by 2.9e-5 max (cosine 0.9999996). BGE stays on CPU in the Rust engine. Numbers and reasoning in DECISIONS 2026-11-12 (BGE). `examples/coreml_ab.rs` has a `bge` mode. No engine code changed.

## 2026-11-12 — Stage 0 leftovers: CoreML EP A/B and `ready` timing (`agent/left-coreml`)

- CoreML EP vs CPU on ORT 1.22.0, release, scratch models: vectors match within 4.2e-7 (SFace) and 3.0e-7 (CLIP text). SFace CoreML is about 15% slower per call than CPU (kept on CoreML for Swift bit parity); CLIP text CoreML is 4-5x slower with 5-8 s session builds (stays CPU). BGE is not installed here, so it is untested. Load was 31-45 throughout.
- `ready`: Rust 45-49 ms cold / 33-35 ms warm, Swift 42-44 / 29-33 ms (10 runs each, load 23-24). Gate 0.1 s met.
- New `examples/coreml_ab.rs` in the engine crate (no engine code changed). Numbers and decisions in DECISIONS 2026-11-12.
## 2026-11-12 — Windows/Linux parity: Best Takes goal panel; "Faster text reading" not ported (`agent/parity-engine`)

- **Best Takes goal ranking** (agent): the shared engine already ranks (`commands/take_goal.rs`: numbered contact sheet of up to six shots through the resident description model; `goal_unavailable` only when no description model is installed or the catalog is missing), so the parity audit's "engine gap" was stale. The missing piece was the pages. GTK (`tabs/takes.rs`, rules in `takes_model.rs`) and WinUI (`TakesWorkbench.Goal.cs`, rules in `TakeReviewPolicy.cs`) now have the Mac's "Goal (optional)" panel under the filmstrip: text field, "Rank with AI", busy bar, the answer's summary, "Shows the goal" / "Closest to the goal" chips, and the top try becomes the kept pick when the quality pick was the only mark. Photos only. No model is needed by the tests: Rust `take_goal.rs` (stub reply orders best, met, rest) and conformance `goal without a model` (`goal_unavailable`) already cover the engine; new unit tests cover the page rules on both apps. Not run against a real vision model (none installed here).
- **Faster text reading (Latin scripts only): not ported.** See DECISIONS 2026-11-12. The engine's OCR has no automatic-language-detection tier to skip, so there is nothing to make faster and no toggle was added.
- **Needs a screen check:** the new panel on Windows and Linux (layout under the filmstrip, busy bar while ranking, chips after an answer).

## 2026-11-11 — Convergence Stage 10: Developer ID builds run the shared Rust engine by default (`agent/converge-10`)

- **App** (agent): `fileidd` is the default engine whenever it is bundled. The Swift engine stays bundled and selectable through Settings ▸ Advanced ▸ Engine, `engine.backend` or `FILEID_ENGINE_BACKEND`. The app falls back to Swift for the session when Rust is missing, fails the signing check, can't launch, exits twice before `ready` or uses up its respawn budget. App Store/TestFlight builds stay on Swift: one gate, `EngineBackendPolicy.isAppStoreBuild`, and `testflight.sh` never bundles `fileidd`. Details in CONVERGENCE "Stage 10 status".
- **Coverage gate:** `check_app_command_coverage.py` (policy CI) passes 86 of 86 commands and actions. The new cases fixed these Rust differences from Swift:
  - bookmarks: `grantFolderAccess` and `startScan.rootBookmark` were ignored;
  - stale mark-different anchors were accepted;
  - hosted Deep Analyze and benchmark refusals differed;
  - wording differed.
- **Packaging:** Developer ID builds bundle `fileidd` and the official ONNX Runtime 1.22.0 dylib. The archive and dylib SHA-256 are pinned, and the dylib's code matches Microsoft's Developer ID–signed NuGet copy; it passes `--ort-runtime`. No download URL was added to a reviewed script.
- **Measured** (release, Rust laid out as bundled, back to back, alternating, network denied, load 4–17): HEIC faces scan Swift 21.5–22.0 s vs Rust 22.1–23.4 s, clustering 23.1–23.4 s vs 22.7–23.1 s, SFace vectors bit-identical (1,272/1,272) on the bundled ORT 1.22 CoreML EP; Describe (Qwen3-VL 2B, 20 photos) 38.1–40.0 s vs 38.4–39.0 s after a 45.3 s cold first run; timeline quick on 6 clips 38.1/40.1 s on both, moments 208.5 vs 200.5 s with the same 87 chapters.
- **Conformance** (debug, M1 Pro, network denied, after the follow-up below): Swift test build 91 pass + 1 known (no shortcut mode) with the adapters build as peer; adapters build 89 pass, 0 known (the other 14 are Swift-led cross-engine cases, which pass in the Swift run); plain Rust 70 pass.
- **CI-only failures fixed** (each engine copied alone into the runner's /var temp folder): the Swift engine lost the MLX catalog without its resource bundle (both engines now compile the same `model-catalog.json` in); CoreGraphics on CI's macOS moved a fixed dHash by one bit (absolute hashes get a 4-bit tolerance, and new cross-engine cases keep the engines exact); output paths were expected in `/private/var` form while the Swift engine names them `/var/…` as Foundation standardizes them (Rust now does the same; `{std_path:}` placeholder).
- **Follow-up:** the Swift engine got a compile-time test Trash root (`-DFILEID_TEST_TRASH_ROOT`, conformance builds only), so both engines run the Trash round trip and no darwin divergence is left (new `cross-trash-swift-trashes-rust-puts-back`). The hosted Rust Deep Analyze now sends Swift's "Queued" and "Finding files to analyze…" lines.
- **Incident:** a probe sent `prewarmModel qwen3_vl_2b` to both engines in a scratch home, which started real Hugging Face downloads (about 80 MB) before shutdown; partials deleted, no live state touched. Later engine runs used `sandbox-exec` with network denied.

## 2026-11-11 — Convergence Stage 6: the shared engine runs the Mac face pipeline (`agent/converge-6`)

- **Rust engine, app-hosted build** (agent): face alignment and the landmark match ported bit for bit (`face-alignment.json`); FileIDAppleKit face and Best Takes adapters; `runFaceClustering` extracts pending faces in the Mac namespace first, like Swift (vectors, backoff, crops); the face refresh job runs on the same pipeline instead of reporting only; SFace runs in Rust ORT on the CoreML EP; Best Takes judges faces, eyes and people with Vision (and Face Mesh when installed). Details in CONVERGENCE "Stage 6 status".
- **Measured** (M1 Pro, release builds, isolated copies, pip ORT 1.30 with telemetry off and network denied). People set: from a fresh scan by each engine, the same 945 faces with bit-identical vectors and identical People metrics (held-out precision 0.725, recall 0.459; 52 persons). HEIC set (766 iPhone HEICs from 2019–2025, cloned to 1,532): clustering after an MLX CLIP scan was 1.5× Swift (40.8 / 43.9 s against 25.3 / 29.0 s) until the workers ran at Swift's user-initiated QoS and SFace got a second session; now Rust 22.7 / 22.7 / 25.1 s against Swift 23.7 / 25.2 / 28.2 s (3 alternating reps), scans 22.3–29.5 s against 21.4–30.8 s, vectors bit-identical. Best Takes on the 668-photo eye set: faces, boxes and eyes identical to Swift on all 1,300 faces after tiles were cropped from the decoder's own image; Rust 42–47 ms per photo against Swift's 60–75.
- **Checks:** see the branch report.
## 2026-11-11 — Stages 5, 7, 8 and 9 integrated on agent/converge-9

- **Prewarm of an MLX model on the hosted Rust engine** now follows the Swift engine: verify or download the repo and write its install records (Stage 9), then load through FileIDAppleKit (Stage 7). Before, Stage 7's load-only path replaced the install step, so a verified install got no `modelDownloadProgress` and a gated model no `model_license_not_accepted`. The Stage 7 load path's licence refusal uses Swift's kind `model_license_not_accepted` (was `model_license_required`, which the app never handled).
- **Conformance:** one `detect_engine` and one case key, `appHosted` (the 5 `hosted` cases in `models.json` converted). A case runs only when every engine it uses, the one under test and any it `requires`, is one the Mac app hosts. `requiresTestTrashRoot` and `$engine.rustHosted` are unchanged.
- **Windows CI (PR #323):** three `models::mlx` tests assert installs proven by the Swift identity record (device, inode, change time), which only Unix has; they now run on Unix only (MLX installs are Mac-only). Their panics held `TEST_ENV_LOCK`, so the five `paths` tests that lock it failed on the poisoned mutex; every user of the lock now tolerates poisoning.
- **Paths:** Stage 9's catalog include and source pins follow converge-8's move into `FileIDModelInfo`; the metallib check moves with `DeepAnalyze.swift` into `FileIDVLMCore` (`MLXKernels`). Digests refreshed: `FileIDVLMCore/DeepAnalyze.swift`, `commands/prewarm.rs` (no network change).

## 2026-11-11 — Swift engine: a missing mlx.metallib fails a model load with an error, not a process exit

- **Cause** (CI macOS, PR #323): CI copies `.build/release/FileIDEngine` alone into `$RUNNER_TEMP`, without `mlx-swift_Cmlx.bundle`, so MLX finds no metallib. `DeepAnalyze.performLoad` set `Memory.cacheLimit` before the download step, and MLX turns its "Failed to load the default metallib" exception into exit 255, so `prewarmModel` for an MLX kind killed the engine (`models-mac-mlx-verified-install-needs-no-download`, and the cross-engine MLX cases on the Swift side).
- **Fix:** `MLXKernels.available` (`FileIDVLMCore/MLXKernels.swift`, so the Swift engine and FileIDAppleKit share it: a Metal device plus a metallib in any place MLX's `load_default_library` searches, beside the image that contains MLX, its Resources, or the SwiftPM bundle). The load verifies or downloads the files, writes the install records as before, then throws `MLXKernelsUnavailable` before the first MLX call; prewarm reports `prewarm_failed` and the engine keeps running. The `clearCache` calls that can run with nothing loaded are skipped when MLX is unusable. `FileIDVLMCore/DeepAnalyze.swift` digest refreshed (no network change).
- **Checked:** the engine binary alone (resource bundles beside it, no Cmlx bundle) reproduced exit 255, then passed all 5 MLX model cases; full conformance in that layout and the normal one (see the PR).

## 2026-11-11 — Convergence Stage 8: video tools, timeline and Apple Speech under the Rust engine the Mac app hosts

- **Rust engine, `apple-adapters` build** (agent, `agent/converge-8`): trim/remux/audio/proxy/rotate and video export (fit/pad, follow people, stabilization, conventional upscale) run with AVFoundation through new FileIDAppleKit `Media*.swift` exports. They report available on darwin, with the Swift engine's rules, names, notes and wording. Timeline frames and the 0.5 s frame pool decode in worker processes: the engine re-runs its own binary with the Swift engine's worker flags. Apple Speech fills timeline transcripts with the Swift engine's coverage and passage rows, so either engine resumes the other's chunks. Plain Rust builds are unchanged (FFmpeg path).
- **Measured** (release, M1 Pro, 6 copied private clips totalling 234.7 s, back to back, load 11–21): frame pool Swift 14.8 vs Rust 14.9 s of video per second with identical manifests, peak 19–32 MB on both. Exports on a 33 s clip take the same time on both engines; fit, remux and exact trim outputs are byte-identical. Timeline eval and video quick/full s/s still need the VLM (Stage 7's lease).
- **Timeline** (Stage 7's MLX lease and Stage 5's MLX CLIP tower merged): the hosted build runs the Swift scene-pool timeline with Swift's version and coverage ids. On the 23-video private set (Qwen3-VL 2B scratch copy) its moments are identical to Swift's: recall 0.667/0.818 (tune/held-out), precision at IoU 0.344/0.489, all 282 chapters the same. With MLX CLIP on 6 clips, scenes (22/22) and moment chapters (99/99) are identical, and 20 of 22 captions match word for word (the other 2 differ because the engines number files in a different scan order). Time: quick +5%, moments +1–4% (about 1.1 s of video per second). Fixed: the timeline frames folder is per state root (any engine start used to wipe a running job's frames), and one malformed moment reply no longer fails the job.
- **Conformance:** new `video-tools.json` (8 cases: app-hosted capabilities and preview notes; video fit, stabilized video, remux, rotate, audio and trim across engines both ways) on a 19 KB synthetic clip; `$engine.rustHosted`; `media-tools` expects the AVFoundation runtime on the hosted build.
- Checks: see the branch report. Digest refreshes: `models/native_process.rs` (self re-exec with fixed worker flags) and `apple/ffi.rs` (Stage 8 declarations); no URL, socket, HTTP client or other program.

## 2026-11-11 — Convergence Stage 7: the shared engine on the Mac runs MLX vision models

- **What landed** (agent `converge-7`; details in `CONVERGENCE.md` "Stage 7 status"). With `apple-adapters`, the shared engine runs MLX work on the Swift engine's own code, through FileIDAppleKit: Deep Analyze, chat answers, selection checks, goal ranking, prewarm/park, benchmarks, transcription and timeline captions. That code moved into a new SwiftPM target `FileIDVLMCore` (`platforms/apple/shared/Sources/FileIDVLMCore`), which both the Swift engine and FileIDAppleKit link: no symlinks, no copies. Engine-only services come in through `VLMCoreHost` hooks. Model kinds, the MLX catalog and model paths moved into `FileIDModelInfo`, a Foundation-only target below FileIDShared. `apple::vlm::Resident` is the single Rust model lease, and `timeline::FrameModel` runs on it. The Mac-hosted engine names files by the Swift rule: two-word minimum, and a repeated name in one folder gets ` (2)`.
- **Measured, Qwen3-VL 4B, Describe Files on 60 copied photos** (release engines, load 4–24 from other agents): per photo Swift 2.07–3.34 s vs Rust 1.82–3.05 s across four paired runs; peak Swift 4.18–4.22 GB vs Rust 4.07–4.09 GB; parked Swift 150–154 MB vs Rust 123–144 MB, the same within noise. Tags were identical in every pair. Names were 59–60/60; the one miss (photo_53) also flips between Swift's own runs. Descriptions were 59/60 in three pairs and 60/60 in one. The miss is photo_45, a near-tie between two wordings: Rust gave "sandy beach" in 4 of 5 runs, Swift "shoreline" in 5 of 5, and the inputs are identical (no near-duplicate grouping and no transcription pass before it). Chat prompt-cache answers were identical within each engine.
- **Measured, selection checks, Qwen3-VL 2B** (new private held-out set: 60 photos, 16 questions): Swift and Rust gave identical yes/unsure answers on 16/16 in every run (debug and release). Precision 0.864, recall 0.884; the gate is now parity (DECISIONS). Release time 1,607 s Swift (load 21.9) vs 1,639 s Rust (load 6.3).
- **50 start/stop cycles** of the release Rust engine with 4B loaded: 0 unclean exits, median load 0.92 s.
- **MLX errors no longer abort an engine.** A Metal GPU timeout killed a hosted engine on 2026-11-11 (mlx-swift's default handler is `fatalError`). FileIDAppleKit now wraps each request in `withError`, and the Swift engine wraps each file, load, selection check, goal pass, chat answer and timeline window. An MLX error fails that piece of work: an "Inference failed" result, never stored. Tests (`MLXErrorScopeTests`) inject a broadcast error and run only when `mlx.metallib` sits beside the test binary; with it in place both pass (2026-11-11): the error is thrown, and the file's result is "Inference failed".
- **Incident, fixed:** on 2026-11-10 at 23:46:58 a `cargo test --features apple-adapters` run with the real HOME loaded the owner's Qwen3-VL 2B and rewrote its `.fileid-installed` and `-v2` verification markers (weights unchanged). Test builds now never fall back to `~/Documents/huggingface`. The real-model test and `selection_eval.py` refuse live roots, and the Swift BGE test reads only `FILEID_MODELS_DIR`.
- Checks: `cargo clippy --all-targets --features apple-adapters -D warnings` clean; `cargo test --features apple-adapters` 1,259 passed, 17 ignored, run with HOME, CFFIXED_USER_HOME, FILEID_HF_CACHE_ROOT and FILEID_MODELS_DIR all in scratch; the ignored real-model lease test passed on a scratch model copy; `swift test --filter AppleKitTests` 11/11 in a scratch HOME. Fixed along the way: the adapter's `status` no longer touches MLX when `mlx.metallib` is missing (it aborted the process), and the VLM test suite reopens the shared host after the C-interface suite's shutdown test closed it.
- Checks (scratch HOME, CFFIXED_USER_HOME, FILEID_HF_CACHE_ROOT and FILEID_MODELS_DIR; no GPU work): `cargo fmt --check`; `cargo clippy --all-targets -D warnings` with and without `apple-adapters`; `cargo test` 1,292 passed with `apple-adapters`, 1,270 without; `swift test` 182 + 128 + 665 + 24 passed (`MLXErrorScopeTests` skipped without a metallib); egress, bootstrap, binary-privacy checker tests; egress, bootstrap, model catalog, licence policy and IPC DTO gates.

## 2026-11-11 — Convergence Stage 5: the Mac-hosted Rust engine scans through the Apple adapters

- **Rust engine + FileIDAppleKit** (agent, `agent/converge-5`; owner decision 1 covers the FFI surface, no network code): with `apple-adapters`, the scan's per-file work goes through new C entry points in `src/apple/ffi.rs` (safe wrappers in `src/apple/scan.rs`). These cover ImageIO/HEIF decode with EXIF, AVFoundation keyframes, Vision's primary pass and both text tiers, PDF OCR, PDFKit/textutil document text, and MLX CLIP and RAM++ behind the Swift engine's GPU batchers. The code both engines run moved into a new SwiftPM target `FileIDImaging` (decoders, `JPEGPreview`, `BoundedImageDecode`, `HEIFDecoder`, `VisionWorker`, `TextReading`, `CarefulTextRead`, `TagAgreement`, `FaceQualityGate`, `Hardware`, `CLIPVisionMLX`, `RamPlusMLX`), which the Swift engine and FileIDAppleKit both depend on. There are no symlinks, so the supply-chain gate passes, and `Package.resolved` is unchanged. Engine hooks the shared code needs are passed in: the log route, the scan-busy check for the OCR warm-up, and RAM++ people words. The import lines added to `DeepAnalyze.swift` and `RamPlusService.swift` needed their reviewed digests refreshed. Rust keeps discovery, decoder threads, workers, admission and the DB writer. `pipeline/tagging_mac.rs` stores each kind as `Tagging.processFile` does. Faces are stored as Vision boxes without vectors, as the Swift scan stores them, so the Mac face pipeline fills them in its own namespace; this path never writes `rust-align112-v1`. `FILEID_APPLE_SCAN=0` falls back to the portable pipeline.
- **Fixes found on real files:** the dHash is taken after Vision and CLIP, as in Swift (a 9×8 first draw left CLIP a coarse JPEG decode). The Mac-hosted engine stores file times rounded as Foundation rounds them (`util::catalog_unix_seconds`). Plain `as_secs_f64` differed in the last bit on 64 of 300 files, and Swift compares mtimes exactly, so 26 Rust-scanned faces stayed "source changed" in Swift. On the Mac path Rust also leaves `catalog_revisions` to the Mac face pipeline.
- **Parity** (300 copied Adlon files: 100 HEIC, 80 JPEG, 40 ARW, 40 PNG, 25 PDF, 15 video; CLIP installed, RAM++ not): kind, dHash, EXIF camera/GPS/capture time, mtime, text flag, OCR text and source, document text, faces, tags and failures identical on 300/300; CLIP cosine min 0.999995 (n=275). The Rust-scanned catalog reopened in the Swift engine: roots listed, a rescan processed 0 files, and clustering gave 106 faces / 14 people / 0 deferred, the same as Swift's own catalog; integrity ok.
- **Speed** (M1 Pro, release builds, fresh catalog per run, alternating, load 10–12, reps 2–4): Swift 4.48–4.86 s (median 4.64), Rust 4.49–4.60 s (median 4.52); peak RSS Swift 2,570–2,786 MB, Rust 2,255–2,338 MB. Unchanged rescan: Swift 0.44–0.48 s, Rust 0.41 s.
- **Conformance:** new `scan-mac-adapters-store-what-the-swift-scan-stores` passes on both engines. Adapters build: 61 pass + trash known; Swift with the adapters build as peer: 69 pass + trash known. Checks: Rust 1,265 tests (`apple-adapters`, 1.98) + clippy on both feature sets + fmt; FileIDAppleKit 14 tests; egress gate (reviewed `apple/ffi.rs` digest refreshed) and its 29 tests, binary privacy, catalog schema, docs.
- **RAM++** (pinned `Web-World-Wide/ram-plus-onnx` @ `bafc7151`, downloaded from huggingface.co into the scratch models folder only, SHA-256 checked, deleted after): tag sets identical on 300/300 files (RAM++ added 1,610 tags on 260 files), max tag score difference 0.00055. Release scans with RAM++ and CLIP, alternating, load 11–32: Swift 29.3–31.5 s (median 30.8), Rust 30.5–31.6 s (median 31.0, 1.01×); peak RSS Swift 1,087–2,566 MB (median 2,132), Rust 1,423–2,788 MB (median 1,977). No code change needed.
- **After the FileIDImaging move:** the 300-file parity was rerun and is still identical, with CLIP min 0.999995. Conformance: adapters build 61 pass + trash known, Swift 69 pass + trash known. Swift suite: 979 tests across 4 runs pass (the 17 process-spawning video and cancellation checks pass with `FILEID_TEST_ENGINE_PATH` set, as CI sets it). Rust 1,265 tests and clippy pass. Every `shared/scripts` gate passes, including `check_bootstrap_supply_chain.py`; the egress and supply-chain gate tests (47) and binary privacy scans also pass. There are no tracked symlinks.
- **Open:** an app-launched scan has not been checked on screen yet (NEXT).
## 2026-11-10 — Convergence Stage 9: the Rust engine the Mac app hosts shares the app's models

- **Rust engine (`apple-adapters`) + Mac app** (agent `converge-9`): the hosted engine reads and installs models where the app keeps them. ONNX files keep the app's names and folders (`shared/test-corpus/mac-model-layout.json`); MLX repos live in the Swift engine's Hugging Face folder. New `models/mlx.rs` ports the app's MLX catalog (`model-catalog.json`, embedded in macOS builds), the favourites, the licence marker and the Swift verified-install records (`.fileid-verified-<revision>`, `-v2` identity record, `.fileid-installed`), so either engine accepts the other's install without a download. `listModels` from the hosted engine equals the Swift reply (219 items, field for field). `prewarmModel` for an MLX kind lists the pinned revision through the existing downloader (`fetch_repo_listing`, Hugging Face only) and verifies every file. Under the Rust engine the app's ONNX installers ask the engine (`prewarmModel`) instead of downloading. Windows, Linux, CLI and TUI are unchanged.
- **Measured** (debug, load 60–90): cloned installs of CLIP, SFace, Qwen3-VL 2B and 4B in a scratch home with network denied were all recognised (first check 3.1 s / 2.0 s for 2B / 4B while hashing, then 0.01 s); the Swift engine accepted the Rust-written identity record without re-hashing. A first Face Mesh install (4.9 MB, the one real download) reached only `huggingface.co` and `us.aws.cdn.hf.co`.
- **Tests:** 14 Rust `mlx` tests, a registry layout test (adapters build), 2 Swift interop tests on the shared fixture, 2 app installer tests, 5 conformance cases (3 hosted single-engine, 2 cross-engine in both orders; `conformance.py` gains `"hosted"` (since merged into `"appHosted"`), `prefix`/`contains` tolerances and `{state}`/`{root}` in case env). Digest refreshes: `downloader.rs`, `commands/prewarm.rs`, `CLIPModelInstaller.swift`.
## 2026-11-12 — WinUI parity: Appearance, Organize Folders granularity, Describe exclusions, move photos between people

- **What landed** (agent `parity-win`; WinUI only, nothing could be built or run on the Mac): Settings gets an **Appearance** card (Lava lamp Full/Off, Text size Small/Default/Large/Larger) and an **Organize Folders** card (Folder granularity Looser/Balanced/Tighter). Lava Off freezes the wax like the Mac's Off. Text size scales page text by the Mac's factors (0.9 / 1 / 1.15 / 1.3, half-point steps) through `TextScaler`, attached to the page host only, so the title bar and sidebar keep their size. Granularity is exported to the engine as `FILEID_RESTRUCTURE_GRANULARITY` when it starts (takes effect after a restart, as on the Mac). Describe Files gets a **Folders not to describe** card; the list is stored in `app-settings.json` and sent as `excludedFolders` with whole-library `deepAnalyzeAll` (never with a file selection). The person detail sheet gets **Select photos** and **Move to another person...**: tick face tiles, pick the person in a flyout, and each face goes through `reassignFace` with its result awaited.
- **Chat:** `backgroundMotion` and `chatSummaries` now run (stored as `LavaMode` and `ChatUseModel`, with Undo). `chatSummaries` only stores the preference; Windows Chat still answers from stored evidence until a local chat model ships.
- **Checks:** 37 source-contract tests pass in the scratch project; the policy and settings tests compile and pass there except one Windows-path test that needs Windows. Needs a Windows screen check: the two settings cards, text size at Larger (clipped fixed-width text), lava Off, the move flyout, and the exclusions picker. Digest refreshes (no URL, socket, client or process launch added): `MainWindow.xaml.cs`, `EngineClient.cs`, `EngineClient.Commands.cs`, `SettingsView.xaml.cs`.

## 2026-11-12 — Windows: CUDA pack built without telemetry (CI build pending)

- **New `build-ort-cuda-runtime.ps1` + `ort-cuda-runtime.yml`:** ONNX Runtime 1.22.0 (commit `f2174028`) with `--use_cuda`, CUDA 12.8.1 and cuDNN 9.8.0, built from source without `--use_telemetry` on `windows-2022`. Output is a flat pack (`onnxruntime.dll`, `onnxruntime_providers_shared.dll`, `onnxruntime_providers_cuda.dll`, the Attachment A NVIDIA DLLs, cuDNN runtime DLLs, `licenses/`) that the engine already finds under `Models\packs\cuda`; its telemetry check passes by construction. CI runs `check_binary_privacy.py` on the folder and `--ort-runtime` on the runtime, and `dumpbin` checks every import of the CUDA provider is in the pack or Windows.
- **Not wired yet:** no installer, Store or in-app download carries the pack (about 1 GB; egress is Hugging Face only). Needs an owner decision, see NEXT.
- **Needs an NVIDIA Windows PC:** EP bind, files/s against DirectML, a Blackwell (sm_120) run.

## 2026-11-12 — Windows: ONNX Runtime built from source without Microsoft telemetry (CI green)

- **CI builds ONNX Runtime 1.22.0 with DirectML** from Microsoft's source, without `--use_telemetry`, for x64 and arm64, on GitHub's `windows-2022` runners. A cold-cache build takes about 37–65 minutes per architecture; the build is cached by the build script's hash.
- **Privacy scan:** the scan found ORT's provider outside Microsoft's telemetry group.
- **Load check:** the `--ort-runtime` load check showed the runtime writes nothing.
- **Packages and tools:** the Windows Store package and the native tools jobs pass with the new DLLs.
- Open (NEXT): the Windows hardware checks (DirectML binding, files/s against the old DLL, Diagnostic Data Viewer, `System32\DirectML.dll`).

## 2026-11-10 — Windows ONNX Runtime built without telemetry; DirectML.dll found to report too

- **Found** (agent): every Microsoft-built Windows ORT 1.22.0 FileID used (DirectML NuGet x64/arm64, GitHub GPU zip) puts ORT's ETW provider in Microsoft's telemetry provider group, which Windows' diagnostic-data service collects. Microsoft's pipeline passes `--use_telemetry` and writes the private `TraceLoggingConfigPrivate.h`. Builds without it keep the same provider with an all-zero group: pyke's 1.22 Windows builds (static `.lib` only, DirectML included) and the Intel-built OpenVINO pack. `DirectML.dll` 1.15.4 (Microsoft.AI.DirectML, also inside pyke's archives) registers `Microsoft.Windows.AI.MachineLearning.Dml` in the same group; it is closed source.
- **Changed:** `build-ort-runtime.ps1` builds ORT 1.22.0 (DirectML + CPU, commit `f2174028`) from source without `--use_telemetry`, checks the build's `nuget.exe` and DirectML NuGet against SHA-256 pins, the PE machine, the version and the privacy gate. New reusable workflow `ort-runtime.yml` (`windows-2025`, cached per script revision, pinned actions, load check on x64) is called by `windows-store.yml`, `tools.yml` and `release.yml`, which download the artifact. `fetch-runtime-deps.ps1` drops the Microsoft ORT NuGet, refuses a telemetry ORT DLL, and gets back the `-Architecture` parameter and SHA-256 pins lost in `879985e5` (arm64 packaging was getting x64 DLLs). `build-all.ps1` passes the architecture.
- **Gate:** `check_binary_privacy.py` fails any binary whose ORT provider joins the telemetry group (checked against the real DLLs: NuGet and GPU zip fail; OpenVINO pack and pyke libs pass) and prints other group members as notes (DirectML.dll).
- **Engine:** a CUDA/OpenVINO pack whose `onnxruntime.dll` joins the group is treated as absent and never pinned (`runtime::pack_runtime_allowed`), so NVIDIA boxes with Microsoft's GPU zip stay on DirectML. `ORT_DISABLE_TELEMETRY=1` and telemetry-off environments were already in place.
- Checks (Mac): engine fmt, clippy (`-D warnings`) and 1,248 lib tests (2 new) pass; privacy-gate tests 15; workflow pin and permission gates, runtime egress (both modes) pass. Windows cross-check is not possible here (`ring` needs a Windows C toolchain). The source build and packaging changes are untested until Windows CI runs. Digest refreshes: `server.rs`, `models/runtime.rs` (no URL, socket, HTTP client or process launch added).
- Open (NEXT): first CI build, hardware check (DirectML bound, files/s vs the old DLL, Diagnostic Data Viewer), owner decision on DirectML.dll, a telemetry-free CUDA runtime.
## 2026-11-12 — GTK Settings parity (agent `parity-gtk-settings`)

- **Settings ▸ Appearance:** lava lamp Full/Off (`lavaMode`), Text size Small/Default/Large/Larger (`textSize`, scales page text only; the title bar and sidebar keep their size), and a live Reduce Motion note that follows `gtk-enable-animations` (the lamp already paused on it). Chat's `backgroundMotion` setting action now works, with Undo.
- **Organize Folders:** Looser/Balanced/Tighter (`restructureGranularity`); `engine_client.rs` passes `FILEID_RESTRUCTURE_GRANULARITY` at engine spawn when it is not Balanced.
- **Folders not to describe:** editor card on the existing `deepAnalyzeExcludedFolders` store (`deep_scope.rs` already sends `excludedFolders`).
- **Advanced:** engine status, Restart and Stop Engine, storage sizes (database, models, thumbnails, face crops, logs), recent scans, open logs folder, Factory Reset & Quit with confirmation (stops the engine, erases the data folder except the Models and runtime folders, then exits).
- **Photo tags (RAM++):** the shared engine registers `ram_plus` and uses it in tagging with no platform gate, so the card is added like the other model rows.
- Digest refreshes: GTK `engine_client.rs` and `tabs/settings.rs` (no URL, socket, HTTP client or process launch added). Not run on a Linux display: the layout, the text-size scaling and the logs launcher need a look on Linux.
## 2026-11-12 — Linux GTK parity: Cleanup tagging, Chat setting cards, sidebar queue and changes, scan notification, shortcuts

- **What changed** (agent `parity-gtk-shell`; GTK app only): Duplicates has a "Tag kept files" switch (`cleanupAutoTagKept`, default on). After a Trash move the copies that stay get the tag `duplicate-resolved` through `applyTags`, and the status line says how many. Chat cards for `changeSetting` now run `cleanupAutoTag` and `chatSummaries` (`chatUseModel`) with an Undo; `backgroundMotion` stays unavailable (no Linux switch). The sidebar shows the engine's job queue (`queueState`: running and waiting jobs, total time) and a "Recent changes" button with an undo count; the dialog lists this session's changes with Undo (Trash moves from Duplicates so far). A finished scan raises a local GIO notification ("Scan complete", "N files ready to browse.").
- **Shortcuts** added to Ctrl+1-9, Ctrl+,, Ctrl+K, Ctrl+Shift+K, Ctrl+O, Ctrl+R, F9: Alt+1-9 (Windows alias), Ctrl+F (Library search), Ctrl+Shift+S (sidebar), Ctrl+A (select all: Library, or extra copies in Duplicates), Delete (Duplicates: Move to Trash, with the confirmation dialog), Ctrl+Z (undo the newest session change). Ctrl+A, Delete and Ctrl+Z leave a focused text field alone. Library preview already opens with Enter. Not ported: Ctrl+Shift+M (the GTK lava lamp has no pause).
- **Checks:** clippy `-D warnings` clean, `cargo test` 228 pass (new tests for the change log, keeper mapping, shortcuts guard, notification text); egress gate passes after refreshing the `engine_client.rs` digest (one enum variant and match arm for `queueState`; no URL, socket, HTTP client or process launch). Not run on real Linux: notification delivery, dialog look, shortcut feel.
## 2026-11-12 — GTK Library bulk rename/tag, Find Similar, People move/undo/different (parity packages G, L, H, I)

- **Library** (agent `parity-gtk-lib-people`): "Rename selected" opens the Mac's "Suggested names" sheet for the chosen files (thumbnail, old name to new name, tick boxes, Select all / Clear, confirm at 50 or more, `_2`..`_99` bumps as `planRenames`) and sends `renameFiles` in chunks of 250. "Tag selected" opens the Mac's tag sheet and sends `applyTags` (add); the journal keeps only tags a file lacked, so "Undo last tags" sends `applyTags` remove for those. "Undo last rename" checks each file is still at its new path and its old name is free, then sends `renameFiles` back. Journals live in the state folder (`library-last-rename.json`, 7-day expiry as the Mac; `library-last-tags.json`). "Similar" in the Selected pane runs the Mac's call, a catalog `search` with `searchMode semantic` and the seed `fileID`, kept to the chosen location and kind, with the "Photos similar to" banner and Clear; typing exits it. `embedImageQuery` is the Windows path and is not used.
- **People:** the person detail view has "Select photos", then "Move to another person…" (picker with the Mac wording) sending one `reassignFace` per photo. Every merge is journalled (the source's face IDs are read first); "Undo merge" in the header sends `revertMerge` for the latest one (this session only, like Windows). Each merge suggestion has "Not the same person", which sends `markPersonsDifferent` with the engine's anchor faces and hides the row.
- Not done: undoing a merge does not bring back a name the source had (the engine restores an unnamed card); "Undo last rename" does not call `unlearnNames` (GTK renames here never `learnNames`). Needs a Linux screen check: the three new sheets, the pane button, the banner, the header Undo merge button. No digest-locked file changed; no IPC change.

## 2026-11-10 — Convergence Stage 3: Restructure under the Rust engine on the Mac

- **What landed** (agent `converge-3`; details in `CONVERGENCE.md` "Stage 3 status"): one restructure undo journal format for both engines (Swift writes the Rust header and source identity, reads both; Rust on macOS reads Swift's older headerless journals inside the requested root), so a run applied by one engine is undone by the other. A refused Rust apply or undo now ends with `restructureApplyResult` like Swift; the Mac app treats the Rust plan errors as terminal; feedback never upgrades Ask moves in either engine. Rust plan kNN computed once in parallel; journal entries use `F_BARRIERFSYNC` on macOS.
- **Measured** (release builds, scratch copies, load 21–108): Adlon/Camera stand-ins (6,031 files, original names, sizes, times, EXIF headers): both engines 0 moves, 30 folders kept, identical plans. Messy folder (42 Adlon JPEGs from three events): 42/42 into the three events in both engines, identical; Rust apply + undo restore every byte. Plan Swift 1.66–2.04 s, Rust 0.23–0.38 s (was 1.75–7.68 s). 3,000-move apply Swift 7.9–9.4 s, Rust 5.0–5.2 s (was 22–30 s).
- **Conformance:** 7 new restructure cases (cross-engine apply/undo both ways, unreadable and foreign journals, destination outside the root, shortcut mode with a Swift known divergence, a documents Downloads dump). Swift 74 pass + 2 known (trash, shortcut mode) with the Rust and with the adapters build as peer; plain Rust and adapters build 65 pass + 1 known (trash). After merging main: Rust 1,251 tests, strict Clippy for both feature sets; Swift 974 tests.
- Digest refreshes: `commands/restructure.rs`, `pipeline/restructure_apply.rs` (no network code). Adlon read only; live state and `~/Documents/huggingface` untouched.
## 2026-11-10 — Convergence Stage 4: catalog, search, names, takes and chat retrieval served by the Rust engine on the Mac

- **What changed** (agent `converge-4`; details in `CONVERGENCE.md` "Stage 4 status"): job controls refuse jobs the engine has no worker for, as Swift does (Rust used to pause or cancel any job); a clear error for a second take-feedback undo; interactive requests (catalog actions, chat, CLIP text) run at user-initiated QoS on macOS like the Swift engine's database pool; search reuses one read connection with cached statements; CLIP text on macOS uses ONNX Runtime's default thread pool, as Swift's encoder does. New conformance file `catalog.json` (2 cases: events, takes, chapters and their undo; job controls). New `shared/scripts/eval/search_eval.py`.
- **Keyword search, 100k synthetic files** (`benchmark_catalog_search.py`, release builds, 3 fresh engines × 100 warm requests, back to back, M1 Pro at load average 22–50 from other agents): p95 Swift 64.2 / 72.2 ms; Rust before 55.7 / 81.9 ms (one trial 129.7 ms); Rust after 50.8 / 53.5 ms, max 72 ms. In 4 interleaved 300-request rounds at load 48–101: Swift 60–74 ms, Rust before 50–132 ms, Rust after 46–52 ms. The old 238 ms was a tail effect of default-QoS threads under load, not slower SQL (medians were equal). Identical hits.
- **Chat bench** (`benchmark_chat.py`, 100k synthetic library, 125 sends): p95 Swift 50.3 / 56.6 ms, Rust 46.3 / 53.9 ms; all queries answered.
- **CLIP text:** Rust ORT and Swift embeddings equal on 159 prompts (cosine 1.0000000, max difference 6.2e-7). Per embed at load 70–100: before, Rust 96–386 ms vs Swift 87–126 ms; after, Rust 28–142 ms vs Swift 85–144 ms.
- **Search strength** (new labelled set; the 2026-11-08 one was deleted): 499 photo copies (the People set), 72 queries, 59 with matches and 13 absent, split by query hash (tune 23 + 7, held-out 36 + 6), labelled from contact sheets in four labelling passes. Hybrid as the Library sends it, tune / held-out: precision 0.44 / 0.775, recall 0.44 / 0.40, found 0.65 / 0.83, absent subjects answered "none" 7 of 7 / 2 of 6 (15 false-good photos, mostly "stage performance", "marching band", "american football"); semantic only: 0.49 / 0.75, 0.34 / 0.22, 0.57 / 0.64, 7 of 7 / 2 of 6. Swift and Rust return identical good-match lists and full orders for all 72 queries in both modes. Not comparable with the old set (365 photos, 70 queries, 0.79 / 0.54 / 10 of 11).
- Checks: conformance Swift 60 pass + 1 known; Rust plain and adapters 62 pass + 1 known (trash); cross-engine 10/10 Swift first with the adapters build as peer; cargo clippy (both feature sets), fmt, cargo test 1,252 plain / 1,254 adapters (after merging main); egress, docs, DTO, catalog, licence (with `--catalog` and `--mac-catalog`), manifest and action-pin gates pass. No Swift code changed. No digest-locked file changed.
- **Measured before the telemetry fix merged** (the ORT telemetry entry below): the Rust measurements used the pip 1.30 runtime (the only dylib on this Mac), whose uploader showed as a CFNetwork `NSURLConnectionLoader` thread in the engine. Engine runs had `HOME` in scratch; direct Python ORT timing runs used the real home and probably added to `~/Library/Application Support/Microsoft/DeveloperTools/.onnxruntime` (shm/wal modified 16:28 and 17:38; other agents ran too). After merging main, the macOS CLIP text session commits the telemetry-off ORT environment first, like every other session.

## 2026-11-10 — Face Mesh reads higher-resolution faces in both engines

- **Both engines** (agent, coordinator decision): faces are still found on the 1024 px analysis image, but the eyelid mesh now reads finer pixels, only for photos where a face of 24 px or more was found. Rust already holds the full decode, so it resizes only a square of 3× the face around each face to the 2048 px scale (4.9 ms median per face; resizing the whole 33 MP frame to 2048 costs 226–275 ms). The Mac can't decode a region, so it decodes once more: a camera JPEG's stored preview (Sony 1616 px), else 2048 px; the same decode is reused for small-face tiles. Threshold stays 0.175. Rust cache id `yunet-mesh-v1` → `yunet-mesh-v2`.
- **Measured** (private eye set, 1,211 faces, faces found at 1024 px). Closed-eye precision / recall, held-out (tune): mesh at 1024 px 0.45 / 0.84 (0.48 / 0.76); Rust face regions 0.62 / 0.77 (0.73 / 0.71), the same as on 2048 px images; Mac preview-or-2048 0.57 / 0.79 (0.72 / 0.68); Mac full 2048 decode 0.64 / 0.79 (0.73 / 0.71), not shipped. Vision eye contours at 1024 px: 0.48 / 0.47.
- **Cost** (Mac release engine, 80 copied original Sony photos all with faces, scoreTakes from an empty cache, 5 reps back to back, load 2.6–5.4): mesh at 1024 px 41.7 ms per photo (median), preview detail 49.4 ms (+18%), full 2048 detail 59.3 ms (+42%). Photos flagged eyes-closed: 31 → 30 of the 40 with a closed eye, 16 → 7 of the 40 with only open eyes.
- Checks: see the branch report.

## 2026-11-10 — Mac Best Takes judges eyes with Face Mesh when installed

- **Swift engine + app** (agent; one owner-approved download from huggingface.co): the Mac now runs MediaPipe Face Mesh V2 for eye openness, as the shared engine does. It is opt-in: a "Closed eyes in Best Takes" card in Settings installs the same pinned file (`face_mesh_landmarks`, `naklitechie/face-landmarks-onnx` @ `575c3381`, SHA-256 checked at download and at load) into `Models/face_mesh/`. `FaceMeshService` runs it through the linked onnxruntime (CPU by default; CoreML EP with `FILEID_FACE_EP=coreml`). Vision still finds the faces; its box and eye/nose centres stand in for YuNet's, and crop, two passes, eye ratio and the 0.175 threshold are the Rust steps. Without the model, Vision's eye contours stay in charge. Take-signal cache id `vision-landmarks-humans-v1` becomes `vision-mesh-humans-v1` once installed, so stored scores refresh once. No IPC or catalog schema change.
- **Parity:** new shared fixture `shared/test-corpus/face-mesh-geometry.json` (crop, refit, bilinear sampling, ratio) passes in both engines. On 1,170 real faces both judged, Mac and Rust ratios differ by 0.0013 median (p99 0.016) and give the same closed call on 1,157.
- **Measured** on a new private set (1,211 faces from 668 copied Adlon photos, 14 events; 537 open, 81 closed, 593 unsure; split by event). Same 2048 px images for all methods, threshold 0.175: held-out closed-eye precision/recall Vision 0.68 / 0.44, Mac mesh on Vision's faces 0.65 / 0.79, Rust mesh 0.62 / 0.77 (tune: 0.70 / 0.37, 0.74 / 0.68, 0.78 / 0.74). At the engine's own 1024 px analysis size both lose precision: held-out Vision 0.48 / 0.47, mesh 0.45 / 0.84. Isolated engine run, 80 photos: photos with a closed eye flagged 24 → 31 of 40; all-open photos flagged 12 → 15 of 40.
- **Time per face** (release, both passes, load 20–50 from other agents): Mac 12.7–15.1 ms median (p90 30–36), Rust 16.2–27.0 ms on the same faces back to back.
- Checks: Swift serial suite, Rust face_mesh tests, licence/manifest/egress/docs gates (see the branch report).
## 2026-11-10 — ONNX Runtime telemetry: the shared engine could queue and send Microsoft telemetry on Macs with a 1.29+ runtime; now off in both engines

- **Found** (agent): official ONNX Runtime builds from 1.29 (Aug 2026) carry Microsoft's 1DS uploader on macOS and Linux (`mobile.events.data.microsoft.com`). It starts with the first ORT environment, writes `~/Library/Application Support/Microsoft/DeveloperTools/.onnxruntime/{deviceid,onnxruntime.db}` (Linux: `~/.cache/...` or `$XDG_CACHE_HOME`) and uploads in the background. Events carry the process name, Mac model, OS version and a hashed device id. `DisableTelemetryEvents` arrives after the uploader, the device id and the first event already exist. Only `ORT_DISABLE_TELEMETRY=1` set before the first environment stops it.
- **Which builds have it:** pip `onnxruntime` 1.30.0 (in the `headroom-ai` pipx venv) yes. No uploader in: the Mac app's xcframework 1.24.2 (Package.resolved), Homebrew 1.31.1, and pyke's 1.22.0 builds that `ort` links on Linux and macOS. "telemetry flush" and "DeviceId:" are in every ORT build and are not markers.
- **FileID's part:** the Mac app and Swift engine never had the uploader. In isolated runs (scratch HOME, scan of 6 photos with CLIP + SFace, sandbox denying network) they created nothing and made no outbound attempt. The **Rust engine on macOS** loads whatever `ORT_DYLIB_PATH` names. `headroom wrap` sets that variable to its pip 1.30 dylib for every process it wraps, including agent sessions. There, every engine start, even with no models, created the folder and queued 3 events. A scan run logged 11 blocked outbound attempts. So pre-fix Rust engine, CLI and TUI runs on this Mac with the real HOME could add events to the owner's queue. The owner's folder dates from Aug 29, before the current headroom venv (Sep 21). Right now headroom's proxy (`headroom.cli proxy`) holds that db open with the pip dylib mapped. The queue itself was not opened.
- **Fix:** both engines set `ORT_DISABLE_TELEMETRY=1` first thing in `main`, before ORT loads: the Rust engine, the GTK app (chat runs CLIP/BGE in-process), the Swift engine and the Mac app. The Mac app also passes it to the engine it launches. Every ORT environment is created with telemetry events off: Rust `ort_runtime::commit_environment` before each session (the lazy `ort` default called `EnableTelemetryEvents`); Swift `ORTPrivacy.makeEnv`, which calls the C API through a new `FileIDORTC` C target. After the fix, the same runs against pip 1.30 create nothing and make no network attempt.
- **Gate:** `check_binary_privacy.py` rejects the uploader's endpoint and queue path in any scanned binary. It takes `--ort-runtime LIB` to load a runtime with FileID's settings (CI variables removed, network blocked on macOS) and fail on any file written to a scratch home. macOS CI also scans the linked xcframework. Tests: Rust `telemetry_is_disabled_before_ort_loads`, Swift `ORTPrivacyTests`, 4 new gate tests.
- **Not fixed, Windows:** the shipped `onnxruntime.dll` is Microsoft's DirectML NuGet 1.22.0, built with `--use_telemetry` (ETW TraceLogging into Windows diagnostics). In 1.22, a listening ETW session turns events back on after `DisableTelemetryEvents`, and the first event is written before the call. Needs a no-telemetry build (NEXT).
- Checks: Rust 1,246 tests + clippy/fmt (engine, CLI, TUI; GTK clippy); 953 serial Swift tests; privacy-gate tests 12; egress, docs, IPC, catalog, licence, manifest and action-pin gates pass. Digest refreshes: `server.rs`, `models/runtime.rs`, `RamPlusService.swift`, `EngineClient.swift` (no URL, socket, HTTP client or process launch added).
## 2026-11-10 — Mac: "Faster text reading (Latin scripts only)" setting, off by default

- **Swift engine + Mac app** (agent; M1 Pro shared with other agents, load 17–44, release engines, isolated catalogs, CLIP on GPU, RAM++ not installed): Settings ▸ Scanning ▸ "Faster text reading (Latin scripts only)" makes the scan's careful text reads use fixed Latin languages (en, fr, de, es, pt, it; Vision's Latin model also reads Cyrillic) instead of automatic language detection. Passed to the engine as `FILEID_CAREFUL_READ=latin` at spawn, like folder granularity (takes effect after reopening FileID). Off by default because non-Latin text is lost.
- **Measured** (private set in `~/FileIDDev/Eval/text`: 237 screenshots, 319 sign/document photos, 399 mixed camera JPEG/HEIC, 54 synthetic CJK/Cyrillic/Arabic images, 17 Adlon notes and signs; baseline = today's careful read): screenshots 17.4 → 22.9 files/s (+32%, 4 reps), signs 25.9 → 36.8 (+42%, 3 reps), mixed camera 53.7 → 53.8 (only 43 of 399 need a careful read). Words vs baseline 0.996 / 0.970 / 0.979, and the lost words are misreads (0–7 dictionary words lost per set, 3–13 gained); search hits for 13 words unchanged except one "months" (8 → 7). Non-Latin: synthetic Chinese/Japanese/Korean/Arabic lines 52/53 → 0/53, Cyrillic 15/15 both; the owner's Chinese sticky note and a Devanagari screen are lost.
- **Latin first with automatic fall back** (owner's first choice) was built and measured: a text-rectangle pass finds text no trusted Latin line covers, and only that region is re-read with detection. It kept the sticky note and 50/53 synthetic lines but lost the Devanagari screen and 3 Arabic lines, so it could not be the default; the fallback fired on 30–42% of careful reads and left +12% (screenshots) and +9% (signs), so it is not shipped as the setting either. See DECISIONS.md.
- Checks: 650 serial Swift tests (Swift Testing; plus the TextReading/CarefulTextRead suites with `FILEID_OCR_TESTS=1`); docs, IPC DTO, catalog schema, model licence, manifest and action-pin gates pass. **Egress gate fails until the `EngineClient.swift` digest is refreshed** (3-line env change; the agent's refresh was blocked by the permission classifier).
## 2026-11-10 — Convergence Stage 1: People under the Rust engine match the Swift engine on Swift-made catalogs

- **What landed** (agent `converge-1`; details in `CONVERGENCE.md` "Stage 1 status"): the face namespace is platform-provided (`face_refresh::processing()`; the app-hosted build keeps `macos-landmark-overlap-v3-orientation`); `runFaceClustering` on a macOS face space runs a port of the Swift pipeline (`commands/face_clustering_mac.rs`: Foundation file-time revisions, Swift calibration, stable person ids, non-destructive persistence, exact centroid auto-merge, Swift review holdout); face refresh is report-only under the app-hosted engine. `people_eval.py --scan-flavor` re-clusters another engine's stored scan; new `people_parity.py` compares every People table after user corrections.
- **Measured** (M1 Pro, release builds, Swift scan of the private People set, 943 faces; load 50–125): Rust plain and adapters builds identical to Swift (pairwise precision 0.654, recall 0.422, B-cubed F1 0.643; tune / held-out identical too; same 52 persons, centroids, 8 merge suggestions). Before: recall 0.222, F1 0.503, 61 persons. After Swift-made renames, a verdict, an Unknown and a merge, all eight People tables identical and 3 of 3 names kept; refresh backlog 0 in the Mac namespace. `runFaceClustering` Swift 1.96–2.39 s (1.76 s loading SFace) vs Rust 0.08–0.14 s.
- Checks: conformance people/face-review/face-queues/queries 29 pass on Swift, plain Rust and adapters build, cross-engine both orders, plus a new Rust-only Mac face-space case; full conformance Swift 68, plain Rust 61, adapters build 61 (each with only the known Trash divergence; 10/10 cross-engine with either Rust build as peer); cargo clippy (CI flags, both feature sets) and fmt clean; cargo test 1,259 plain, 1,261 adapters; gates pass. No Swift, schema, IPC or digest-locked file changed. Live state and `~/Documents/huggingface` untouched.
## 2026-11-10 — Convergence Stage 2 follow-up: rollback to the Swift engine is safe for Trash and renames

- **Swift reads Rust's Trash log** (agent `converge-2`): `restoreFromTrash` falls back to `RustTrashLog.find`, which takes the newest `trash_log.json` line for the batch whose HMAC verifies with the shared `log-hmac.key` (never writes the log or creates the key) and restores the file plus its `files`, `clip_embeddings`, `tags`, `take_quality` rows. New cross-engine case `cross-trash-rust-trashes-swift-puts-back` (Rust trashes into the test Trash root, Swift puts it back with its tag) runs only with `--test-trash-root`; it passes.
- **Rust rename write-ahead journal**: `commands/path_moves.rs` writes the Swift `path-moves.ndjson` intents (synced before each move, "done" after the catalog update) and repairs them at startup on every platform (inode-checked, row must still name the source). The old `rename_recover.ndjson` sidecar was written but never read; it stays as a hint for failed updates.
- **Measured** (debug, load 28–135 from other agents): crash harness `renames` ×5 (kill after 5 of 12 renames, restart, rename back, rescan) on the test-trash-root build 20/20, catalog following the files after every restart; `trash` 20/20 again. The harness's `rename` experiment also runs a photo-export half, which fails before any kill on this set: the Rust engine cannot decode one copied camera JPEG ("Illegal start bytes:5"; not a Stage 2 file); `renames` and `tools` now run separately. Conformance: Swift 68 + 1 known (also with the test-trash-root peer), plain Rust 60 + 1, adapters 60 + 1, test-trash-root 62 pass and 0 known.
- Checks: clippy (three feature sets) and fmt clean; cargo test 1,254 / 1,261; Swift serial 177 + 128 + 650 + 8 pass; gates pass; `bulk.rs` digest refreshed (file appends only; no URL, socket, HTTP client or process launch).

## 2026-11-10 — Convergence Stage 2: the app-hosted Rust engine moves files to the macOS Trash and puts them back

- **What landed** (agent `converge-2`; details in `CONVERGENCE.md` "Stage 2 status"): `src/shell/macos.rs` (Trash in place through `FileManager.trashItem` in FileIDAppleKit, identity checked before and after, restore by journaled path or inode; Finder tags that only add), new FFI exports `fileid_apple_trash_item`, `fileid_apple_tags_read`, `fileid_apple_tags_write` (no ABI bump: new symbols only). `trash_log.json` items carry `trashed_path` and a catalog snapshot (`files`, `clip_embeddings`, `tags`, `take_quality`), restored on every platform. `commands/journal_import.rs` imports the Swift `trash-journal.json` and repairs pending `path-moves.ndjson` intents; the Swift engine dual-writes each Trash batch to `trash_log.json` (`RustTrashLog.swift`). Test-only Trash root: cargo feature `test-trash-root`, `conformance.py --test-trash-root`, `crash_safety.py` `FILEID_CRASH_TRASH`; `assemble_app.sh` refuses such a binary.
- **Measured** (M1 Pro, debug builds, load 80–90 from other agents): conformance Swift 68 pass + 1 known, plain Rust 60 + 1 known, adapters build 60 + 1 known (Trash case not run without the test root), test-trash-root build 61 pass and 0 known (`files-trash-and-restore-round-trip` passes; the file landed in the case's Trash folder). Crash harness `trash` (4 kill delays on the duplicate pair plus a 30-file batch killed with 28 in the Trash) on the test-trash-root build: 20/20 in each of three runs.
- **Real Trash touched once:** one full conformance run of the non-test adapters build ran the Trash case against the real Trash with its scratch fixture (`trash me.txt`); the case's own restore step put it back byte for byte. The case is now `run: false` for Rust on macOS unless `--test-trash-root` is given.
- Checks: cargo clippy (plain, `apple-adapters`, `test-trash-root`) and fmt clean; cargo test 1,253 (plain) and 1,260 (adapters); Swift 177 + 128 + 649 + 8 (AppleKit) serial tests pass; cross-engine conformance with the test-trash-root build as peer 68 pass + 1 known; egress (digests refreshed for `shell/mod.rs`, `commands/trash.rs`, `commands/bulk.rs`, `server.rs`, `apple/ffi.rs`: no URL, socket, HTTP client or process launch added), docs, DTOs, catalog schema, model licence and manifest, action pins.

## 2026-11-10 — Private People and timeline eval sets rebuilt in ~/FileIDDev/Eval; MPF previews measured on People

- **Rebuilt** (agent; copies from the Adlon drive, read-only; nothing in the repo): People 499 photos in 48 events 2010–2026 with 1,227 labelled boxes (733 identity faces, 126 anonymous ids, 42 small faces, 468 `unsure`, 26 `nonface`; 16 ids in both halves). Timeline 23 videos in 16 events with 145 intervals (35 fast actions, 22 quiet spans) and 23 cuts (8 tune, 15 held-out). The scripts now default to `~/FileIDDev/Eval` (`FILEID_EVAL_ROOT`), run engines in an isolated home with model copies, check `~/Documents/huggingface` as well as the live state, and `people_eval.py --split` clusters one half alone. Not comparable with the 2026-11-07 set.
- **People after the MPF preview change** (Swift debug engines, main vs the same commit with the preview path off, two scans each, identical; tune / held-out): pairwise precision 0.646 / 0.725 both ways, recall 0.515 / 0.459 both ways; detection 0.915 / 0.882 → 0.915 / 0.887; small faces 1/22, 1/20 → 1/22, 3/20. 2026 camera-JPEG events: 82 → 84 of 94 faces detected. No loss.
- **Kept:** the same-photo cannot-link for collages (one collage in about 785 photos; its faces score 0.27, below different people in one photo at up to 0.63) and the review 0.55 / 0.05 / 0.40, merge 0.55 and split 0.45 thresholds (tune-half sweeps moved at most three faces; merge queue 1/4 tune, 0/1 held-out at 0.55).
- **Timeline baseline** (Swift debug, Qwen3-VL 2B copied into the scratch home, load average 40–94; tune / held-out): moment recall 0.667 / 0.818, precision at IoU 0.3 0.333 / 0.488, inside a labelled interval 0.889 / 0.845, in quiet spans 0.176 / 0.171; fast actions proposed 11/17 / 15/18; scene recall 0.456 / 0.470, precision 0.733 / 0.743; cut error median 3.07 / 0.65 s; 59 s per video.
- Gates: egress, docs, DTOs, catalog schema, model licence and manifest, action pins. No engine code changed; live state and `~/Documents/huggingface` untouched.
## 2026-11-10 — Convergence Stage 0: the Mac app can host the shared Rust engine (dogfood switch, off by default)

- **What landed** (agent `converge-0`; details in `CONVERGENCE.md` "Stage 0 status"): Cargo feature `apple-adapters` (the engine the app hosts as `Contents/MacOS/fileidd`), `src/apple/ffi.rs` (the only Apple C interface, ABI 1: IOPM sleep assertion, bookmark lease, shutdown) and the Swift `FileIDAppleKit` dynamic library with its hand-written header; events on fd 2 with library chatter in `logs/engine-stderr.log`; hard exit; the Swift engine's state root (`~/Library/Application Support/FileID` or beside `FILEID_DATABASE_PATH`); IOPM assertion during scans; ORT searched only in the bundle. The app starts `fileidd` only with `defaults write com.fileid.app engine.backend rust` (or `FILEID_ENGINE_BACKEND=rust`); default and App Store builds stay on the Swift engine. `assemble_app.sh` bundles it with `FILEID_WITH_RUST_ENGINE=1`; `release.sh` signs and checks it. IPC 1.26: `ready.engine` (`swift`|`rust`). The Rust engine on macOS now uses models the Mac app installed (flat file names, no sentinel, SHA-256 checked).
- **Measured** (M1 Pro, debug builds, load 36–54): `ready` 0.043–0.099 s warm vs Swift 0.13–0.15 s; conformance 60 pass + the known trash divergence for the adapters build (same as plain Rust), cross-engine 10/10 with it as peer; a Swift-scanned scratch catalog (66 tables) opened and closed under Rust with schema and rows unchanged.
- **Found:** Homebrew's ONNX Runtime 1.31.1 (which the Rust CLI/TUI load from `/opt/homebrew/lib` on Macs that have it) contains Microsoft's telemetry client: on first use it writes a device id and an event queue under `~/Library/Application Support/Microsoft/DeveloperTools/.onnxruntime`, even though the engine turns ORT telemetry off; `check_binary_privacy.py` does not flag it. The same strings are in the official `onnxruntime.xcframework` the Swift app and engine already ship (onnxruntime-swift-package-manager), so the shipped Mac app most likely created that folder (it dates from 2026-08-29). The owner's folder held 276 queued events from 02:34–02:35 today in its main file; with its write-ahead log applied the queue was empty at 07:21. Whether anything was uploaded was not measured (no network capture). The app-hosted engine no longer loads Homebrew's runtime and `assemble_app.sh` refuses to bundle one with that client. Also: ort-sys links a pkg-config ORT (Homebrew's) at build time when present, so Mac builds now set `LIBONNXRUNTIME_NO_PKG_CONFIG=1`.
- Checks: cargo clippy (both feature sets) and fmt clean; cargo test 1,248 (plain) and 1,250 (adapters); Swift 177 + 128 + 648 + 5 tests; egress (four reviewed digests, see DECISIONS), docs, DTO, catalog, license, manifest and workflow gates pass. Notarization and the on-screen dogfood run need the owner (NEXT.md).
## 2026-11-10 — Face Mesh eye model can be installed from Settings and the CLI

- **WinUI, GTK, CLI** (agent): the opt-in Face Mesh model (`face_mesh`, 4.9 MB, Apache-2.0) now has an install control. WinUI and GTK Settings show an "Eye check · optional" row ("Improves closed-eye detection in Best Takes") with the same download, progress, cancel and Ready states as the other models; the CLI lists it and installs it with `fileid models download face_mesh`. Downloads go through the engine's existing pinned prewarm path, so no IPC or engine change. It is not part of Install all and does not gate onboarding.
- WinUI: new `FaceMesh` slot in `ModelInstallerService`, sentinel probe for `face_mesh/face_landmarks.onnx`, Settings card. Digest-locked `SettingsView.xaml.cs` and GTK `tabs/settings.rs` refreshed (no network code added).
- Not checked on Windows hardware: the WinUI page only builds there.

## 2026-11-10 — Mac: camera JPEGs scan 2.8× faster from their built-in preview; the Neural Engine is now the limit

- **Swift engine** (agent; quiet M1 Pro, load 3–7, release engine, isolated catalogs, default models: CLIP on GPU, Vision, fast and careful text reads; RAM++ not installed): JPEG scans were limited by ImageIO's full-image decode (37.5/s for 25 MB Sony files at any thread count). The scan now decodes the full-frame preview the camera stores in the JPEG (Sony MPF 1616×1080) at 182/s, under the rule RAW previews already follow, with EXIF orientation and fallbacks to the full decode (non-sRGB, shape off by > 1%, other MPF types, parse failure). Face clustering, Best Takes, Deep Analyze and chat checks still decode the full image.
- **Measured:** 1,000 Sony A7 V JPEGs 37 → 104 files/s; 600 ARWs 86 → 88; 1,000 iPhone HEICs 58 → 58; 320 screenshots 20 → 21; all 2,920 together 43.8 → 59.3 files/s. Against the full decode: faces 384 → 385 (8 lost, 9 gained, all borderline 40–80 px faces checked by eye), tags Jaccard 0.97, CLIP cosine 0.997, dHash at most 7 bits apart, text recall vs a 4096 px reference 0.83 before and after. The private people eval set was not on the Mac (deleted again outside the session), so `people_eval.py` could not run.
- **Limit:** every photo type is now bound by the Neural Engine (about 5.5 ms per Vision pass, 59 ms per careful text read); 140 files/s allows 7.1 ms per file. Measured but not adopted because outputs change: careful reads on the GPU (+18–37%, 10–14% fewer words on signs); careful reads without automatic language detection (+18–55%, loses non-Latin text); skipping careful reads after an empty fast read (small saving, loses text).
- Checks: 950 serial Swift tests; conformance Swift 68 / Rust 60; gates pass.

## 2026-11-08 — Eye openness in the shared engine; Qwen3.5 0.8B measured and not adopted

- **Shared engine** (agent, owner-approved download): Best Takes judges eye openness from MediaPipe Face Mesh V2 (Apache-2.0, 4.9 MB ONNX pinned at `naklitechie/face-landmarks-onnx` @ `575c3381`; all 219 weight tensors checked identical to Google's official `face_landmarker.task`, and to a second independent conversion), used only when installed (`downloadModel face_mesh`; take-score cache id `yunet-mesh-v1`). On 825 newly labelled faces (private eval), held-out eyes-closed precision/recall 0.82 / 0.68 versus 0.76 / 0.31 for the Mac's Vision check; 9.6 ms per face. First crops came from labelled boxes, not YuNet (not installed here).
- **Qwen3.5 0.8B** (Apache-2.0) for tag/rename passes: blinded 120-photo comparison against Qwen3-VL 2B, 2B won 105, ties 11, 0.8B won 4; 0.8B was 2.6× faster and used 1 GB less but misread objects, dropped people and invented names. Not adopted; nothing added to the manifest or apps for it.
- Rust 1,245 tests, clippy/fmt; conformance Rust 60, Swift 68, 0 fail; licence, egress and manifest gates pass. Downloaded models are kept in `~/Library/Developer/FileIDModels-eval` (never the live model folders).
## 2026-11-08 — Owner-approved fixes in four digest-locked Mac files: fast VLM loads, free-space fallback, one frame sweep, 672 px selection checks

- **VLM loads** (`VLMDownloader.swift`): after one full hash, a `-v2` record beside the verified sentinel stores each weight file's size, device, inode, mtime and ctime; later loads skip the hash only on an exact match, anything else re-hashes and rewrites it. Old (v1) sentinels re-hash once, then upgrade (seen on the real model copies). `bench_model_load.py`, release builds, scratch model copies, load average 20–29, 4 rounds: Qwen3-VL 2B prewarm 1.65–1.71 s → 0.67–0.70 s warm (first round, with the one-time re-hash, 1.95 → 1.93 s); 4B 2.76–2.98 s → 0.64–0.67 s warm (2.92 → 2.74 s first round).
- **Free space** (`StreamingDownload.swift`): when "important usage" capacity reads 0 or nil, `volumeFreeBytes` uses the raw available capacity, so a download is refused only when that is also too small.
- **Timeline frames** (`VideoFrameWorker.swift`): the per-user temp-folder sweep runs once per engine process (startup recovery or first sample), not before every sample.
- **Selection checks** (`DeepAnalyze.swift`): `benchmarkPass` takes an image side; only the selection check passes 672 (same as Rust), model benchmarks and goal checks keep 448. Not re-measured; the earlier run found +2 of 25 matches for +44 % time on 4B.
- Owner decision recorded: the on-demand "Suggest merges" sheet stays beside the merge queue.
- **Checks:** Swift 946 serial (177 + 125 + 644), Rust 1,245 (1,242 lib + 3), conformance Swift 68 / Rust 60 (with peer engines), gates (egress with the four refreshed digests, its 29 tests, current docs, IPC DTOs). No URL, socket, HTTP client or process launch added. Live HF cache and FileID state untouched.
## 2026-11-08 — Plan for moving macOS onto the shared Rust engine

- `shared/docs/CONVERGENCE.md` (planning agent, read-only survey of both engines): per-subsystem inventory with parity and Apple-only dependencies, the adapter architecture (in-process Swift `FileIDAppleKit` behind one reviewed C interface; ONNX via `ort`'s CoreML EP; MLX stays in Swift; no new crates), and 11 stages with acceptance gates, rollback and estimates (about 25–38 engineer-weeks). Key finding: the app cannot route some commands to each engine at once (two SQLite writers), so the switch is whole-engine at spawn and "subsystem by subsystem" is the readiness order. Owner decisions listed before Stage 0.

## 2026-11-08 — Search tells good matches from look-alikes; Best Takes finds small faces in group shots

- **Search and Chat (both engines; no IPC change, no locked files):** text search ranks photos by how far their "a photo of <words>." CLIP score beats a generic-photo baseline (`shared/models/clip-search-baseline.json`); a margin ≥ 0.035 or keyword evidence (tags, OCR, descriptions) makes a good match. Replies say "3 good matches, 40 weaker." Chat leaves look-alikes out ("No photos clearly show “dog”…") unless asked for the closest. On a 70-query labelled set over the 365 people photos, held-out: precision 0.79, recall 0.54, absent subjects answered "none" 10 of 11 (no floor: 0.04 / 1.00 / 0 of 11). Rust's CLIP tokenizer now splits punctuation like the Mac's (vectors within 5e-7). A 90k-file library may still report a few "good" matches for an absent subject (3 false-good pairs of 4,015 on held-out).
- **Best Takes:** wide frames (≥ 2048 px) whose 1024 px pass finds no faces, a face under 40 px, or fewer faces than people get a 2×2 tile pass at 2048 px (`take-signals-v3`). Group-shot face recall 0.510 → 0.667, eyes-checkable faces 278 → 364, +13% time per photo. Rust tiling is covered by a shared fixture only (YuNet not installed here).
- **Checks:** Swift 915 serial, Rust 1,217 + clippy, CLI 62, TUI 99, GTK 209 + clippy, conformance Swift 63 / Rust 56, gates. Not checked on screen.

## 2026-11-08 — People review queues: gated faces to review, accept all, merges and splits, durable face refresh (catalog v33, IPC 1.25)

- **Both engines** (agent; no locked files): new faces that fail the quality gate go to review as uncertain suggestions once a face space has people, instead of Swift's attach stage (labelled set: 0 new faces assigned without review, was 11; recall 0.831 / 0.797 tune / held-out, was 0.775 / 0.719; precision unchanged). "Accept all" accepts a person's suggested faces in one undoable operation and skips photos that already have the person. Durable merge and split suggestion queues are rebuilt by each clustering run, with Merge / Not the same person / Dismiss and Split into two / Dismiss, all journaled and undoable. A model-separated face refresh backlog (pending / done / missing / offline / failed) runs as the `face-refresh` catalog job with pause/resume/cancel and comes back paused after a restart; the Rust engine has a refresh worker again.
- **All three apps:** Accept all suggested in the per-person list; Faces / Merges / Splits in the review sheet; a face-update row in the People header.
- **Measured:** merge suggestions are weak, 1 right of 8 at cosine 0.55 (lookalike children); each "Not the same person" stores a verdict that protects later clustering. No split suggestions at the defaults.
- **Checks:** Rust 1,232, GTK 221, CLI 62, TUI 99, C# IPC 70, WinUI logic 63 (scratch build), WinUI source contracts 37, Swift 929 serial; conformance Rust 58 / Swift 66, including the cross-engine queue round trip. Not checked on screen; WinUI not built (Mac host).

## 2026-11-08 — Exact selection answers: confirmed yeses; 2B checks when installed

- **Both engines** (agent; no locked files, no IPC change): every yes from the selection check is confirmed by a second question about the whole request and each part. Requests are split into parts by deterministic shared rules (`shared/test-corpus/chat-selection.json`). Small models are asked whether it is the photo's main subject; 4B and up whether it is clearly shown, counting numbers. A no rules the photo out; an unclear reply makes it "Not sure". Checks prefer an installed Qwen3-VL 2B (it measured better than 4B on held-out questions, in half the time), else the best installed vision model that fits free memory. Rust uses the same order with the catalog 2B GGUF, then 8B, then 4B (not yet run against a real GGUF).
- **Measured** (30 questions, 16 held-out, selections of 10/30/60 from baseball, orchard and campus copies): 2B precision 0.49/0.35/0.26 → 0.93/0.84/0.77 overall and 0.88/0.81/0.81 on held-out; recall 0.89–0.91 overall, 1.00 on held-out; 60 photos in 50 s. 4B with its question gets 0.84/0.76/0.69 in 94 s; it over-accepts counts ("two people walking") and framing ("close-up of …"). 672 px checks found +2 of 25 matches for +44% time; that needs a `DeepAnalyze.swift` digest refresh (owner decision).
- Checks: Swift 612 serial, Rust 1,207 plus clippy/fmt, conformance Rust 54 / Swift 52, gates.

## 2026-11-07 — Mac model catalog checks each entry's first base; REAP prunes removed

- `check_model_license_policy.py --mac-catalog` now also requires each Mac entry's first `bases` hop to hold the same model (no extra size, same variant words), using the generator's identity rule, which moved into the policy script so both catalogs share one definition. It flagged exactly three expert-pruned REAP builds, which were removed (218 → 215), matching the extended catalog's rejection of REAP prunes.
- Policy (14) and generator (21) tests, both catalog gates, Swift catalog tests and the egress/docs gates pass.

## 2026-11-07 — Ask Chat about selected photos (IPC 1.24)

- **All three apps and both engines** (agent; no locked files): select photos or videos in Library, Best Takes or Search & Moments (⌘/⇧-click on Mac, Ctrl/Shift on WinUI and GTK, plus Select all/Clear) and choose "Ask about N". Chat opens with a removable "12 selected photos" chip and answers only from those files (`ChatRequest.scopeFileIDs`, 1–2,000). Files are ranked by stored evidence (CLIP, tags/description/name words, named people), then the vision model checks each one (all of them up to 60, else the 60 best) with a strict yes/no/unsure question. Matches come first, then "Not sure", each with a reason (`CatalogHit.match`); the answer says honestly when none match. Answer tiles can be picked again to narrow the next question, opened, or saved as a Best Takes group. Without a model the ranked files are all "unsure" and the answer says nothing was checked.
- **Mac e2e** (Qwen3-VL 2B, isolated model copy, 14 questions over baseball bursts): recall 0.95; precision 0.42 / 0.30 / 0.27 at 10 / 30 / 60 photos, about 1.2 s per photo (60 photos: 74 s total, first match 12.6 s). Specific questions (swinging, flag, pink shirt, black-and-white, umpire) are clean; loose ones ("close-up portrait", "two people walking") produce most false positives. Not yet exact enough; a 4B run and criteria splitting are next.
- The Rust engine checks through the resident llama-server lease; not yet run against a real GGUF model. Earlier e2e runs before isolation rewrote the empty `.fileid-installed` marker in the owner's Qwen3-VL 2B folder (model files untouched).
- Checks: Rust 1,203, GTK 209, CLI 62, TUI 99, C# IPC 70, Swift 608 serial, conformance Rust 54 / Swift 52 including `chat-selection-answers-only-from-the-attached-files`.

## 2026-11-07 — Fast model loads; Chat grounded in dates and people; goal checks wake a model

- **Mac load speed** (agent; `shared/scripts/bench_model_load.py`, M1 Pro, release builds, load average 7–32 during runs):
  - Engine ready 6–13 s → 0.03 s: the temp-folder sweeps now run after ready.
  - CLIP text runs on the CPU and checks its weights while loading: first query 3.6–4.3 s → 0.3 s, peak 1.3 GB → 0.58 GB, and no more 222 compiled CoreML models left in `$TMPDIR` per launch (about 25 GB had piled up on this Mac). It is prewarmed after ready when ≥2 GB is free.
  - SFace and the ONNX CLIP image fallback cache their compiled CoreML program keyed by model hash, format, ORT and macOS version: SFace 1.9–2.3 s every time → 2.6 s once, then 0.33 s.
  - The MLX CLIP image path now checks its weights while it parses. Qwen3-VL 2B / 4B load 1.4–2.0 s / 2.1–3.0 s, time to first token 0.44–0.57 s / 1.05–1.25 s; most of the VLM load is a full re-hash in the digest-locked `VLMDownloader.swift` (skipping it measured 0.6 s / 0.7 s; owner decision).
- **Shared engine:** CLIP image and text check their weights while the session builds (about −0.2 s each).
- **Chat (both engines):** evidence lines carry the capture date and named people, so the model no longer denies the people it was shown; pronouns ("how many of them show Alex?", "what is he wearing?") narrow the last search; a season without a year filters its three months in any year ("winter photos of Drew" → 14). On 365 eval photos with Qwen3-VL 2B: evidence 0.02–0.09 s, first token 0.8–1.9 s, total 1.6–5.9 s; 34 questions give the same counts and filters in both engines.
- **Best Takes:** related tries finish in 0.5 s with 61 sensible proposals across 18 events; Keep all / Skip / Undo work. The Mac goal check now wakes the best installed vision model instead of answering "Load a description model" after launch (first check 7.5 s including the wake, then 2.5–3.0 s).
- Known: semantic search has no similarity floor (CLIP scores for non-matches overlap real matches on this data); wide group shots at 7008 px have faces too small to score at 1024 px.

## 2026-11-07 — Extended model catalog regenerated (323 → 309)

- **Generator** (agent, read-only Hugging Face metadata, no weights downloaded): a reviewed `UPSTREAM_OVERRIDES` table keeps every hand-corrected entry whose card still names the wrong base (mlx-community Qwen2.5 Instruct, gemma-3 -it MLX, olmOCR-2 MLX, PaddleOCR-VL-1.5 MLX, SmolLM v0.2, GLM-4-32B), all at their existing pins. Moved repos resolve through the API redirect; the gemma-3n `-lm` MLX build stays text. New rejections: fine-tunes named after their base (EVA, ReadyArt), REAP-pruned builds, and Dolphin 3.0 (denylist widened for both catalogs). Duplicate builds of one upstream collapse to one, with MLX preferring 4-bit (it had picked a 70 GB bf16 build).
- **Mac catalog:** still 218 entries; 27 now list their real release first in `bases` (Qwen2.5 Instruct/Coder, olmOCR, SmolVLM/SmolVLM2, Qwen3-30B-A3B-Instruct-2507).
- Licence policy (default, `--catalog`, `--mac-catalog`), generator/policy tests, egress, docs, Rust engine and Swift catalog tests pass.

## 2026-11-07 — Timeline moments: timestamp-labelled frames measured, kept opt-in

- **Both engines** (agent): the Mac moments request can put a `[t=12.50s]` label before each frame and ask for `start`/`end` in seconds (`FILEID_TIMELINE_FRAME_LABELS=1`; owner-approved `DeepAnalyze.swift` digest refresh, three request lines, no network code). Moment replies are now parsed tolerantly in Swift and Rust: seconds snap to the nearest frame, frame indexes still work, and a moment without a time covers its window. The Rust request is unchanged: its body is built in the digest-locked `vlm_server.rs`.
- Rebuilt labelled set (Swift, 2B; baseline → labelled; tune / held-out): moment recall 0.772→0.789 / 0.778→0.704; precision IoU 0.52→0.529 / 0.344→0.318; fast actions 10/22→12/22 / 8/12→7/12; moments narrower than 80% of their window 6%→21% / 8%→23%; about 9% more model time per call. It localizes but doesn't generalize, so the default stays the frame-index prompt.
- Checks: Swift 872/873 serial (the ScanCancellation `ready` timeout happens only with the debug engine under load; it passes with release engines from main and this branch), Rust 1,176 and clippy/fmt, egress/docs/DTO gates.

## 2026-11-07 — Private labelled eval sets rebuilt; new baselines

- **Rebuilt** (agent, owner-approved, copied read-only from the Adlon drive into `~/Library/Developer/FileIDEval`; nothing in the repo): People 365 photos across 18 events with 902 labelled boxes (615 identity faces, 103 anonymous ids, 67 small faces; 25 ids with ≥5 faces, 15 ids in both splits); timeline 18 videos with 104 intervals (34 fast actions, mostly sports; 19 cuts). Held-out has only one cut, so held-out cut numbers mean nothing.
- **People baseline** (Swift, tune / held-out): detection 0.836 / 0.796; pairwise precision 0.773 / 0.741, recall 0.495 / 0.555; B-cubed F1 0.675 / 0.682; small faces 5/33 / 1/34. 2026 events reach precision 0.95 / 0.96; 2010–15 events only 0.53 / 0.40, because children and babies merge across years (some may be true links the labels leave split).
- **Timeline baseline** (Swift, Qwen3-VL 2B, tune / held-out): moment recall 0.772 / 0.778, precision at IoU 0.3 0.52 / 0.344, fast actions 10/22 / 8/12, 24.5 s per video; candidates mode scene recall 0.298 / 0.333, activity-window recall 0.772 / 0.741.
- Not comparable with the 2026-11-06 numbers: new set, new labels.

## 2026-11-07 — Face review queue rebuilt as suggestions only (catalog v32, IPC 1.23)

- **Both engines** (agent; owner-approved digest refresh for `server.rs`, `client.rs`, `bulk.rs`, Mac `EngineClient.swift`, Linux `engine_client.rs`, each a few lines with no network code): new faces in a face space that already has people are kept out of the full clustering pass, compared with person centroids in the same model and processing space, and queued for review as suggested (cosine ≥0.55, margin ≥0.05), ambiguous or uncertain (0.40–0.55). Nothing is assigned unless `FILEID_FACE_REVIEW_AUTO_ASSIGN=1`. Unknown people, people already in the photo and rejected people never receive a face. Catalog v32 marks every existing face `baseline`, so an upgrade never queues the existing library. `listFaceReview`, `resolveFaceReview` (accept, not this person, ignore) and `undoFaceReview` are journaled as `face_review` operations; `reassignFace` now records a constraint and a correction.
- **All three apps:** People has "Review suggestions (N)" for everyone and a per-person list, each row with both face crops, the reason, Accept / Not this person / Ignore, and Undo.
- **Rebuilt labelled set** (Swift, `people_eval.py --incremental`, thresholds not retuned): top-suggestion precision 0.705 tune / 0.613 held-out, `suggested`-only 0.828 / 0.738, recall 0.775 / 0.719. No earlier face changed group. 11 new faces that failed the per-face quality gate were still attached by Swift's existing second stage (`attachHeldFaces`).
- Checks on the branch: Rust 1,191, GTK 205, CLI 62, TUI 99, C# IPC 70, Swift 889 serial; conformance Rust 53 / Swift 60 including the cross-engine face review round trip. Not checked on screen; WinUI not built (Mac host).

## 2026-11-07 — Linux packages ship a pinned llama.cpp llama-server

- **Linux runtime** (agent, reviewed from the archived `parity/completion-runtime` builder): llama.cpp b9254 (`e947228…`, archive SHA-256 `b45827df…`) and its no-outbound patch still verify. `platforms/linux/build/build-llama-runtime.sh` builds a CPU `llama-server` offline (shared ggml with all CPU variants so any x86-64 CPU runs it; OpenSSL, web UI, LLGuidance, RPC and OpenMP off; outbound HTTP patched out) and stages it with its licence, `THIRD-PARTY-NOTICES.txt` and `SHA256SUMS`. Flatpak installs it at `/app/lib/fileid/llama.cpp`; AppImage and dev builds use `RuntimeBundles/llama.cpp`.
- **Engine and GTK:** the engine also finds `../lib/fileid/llama.cpp` on non-Windows hosts (`llama_server_available()`); the GTK app enables Deep Analyze from engine discovery instead of `FLATPAK_ID`. The owner approved the `settings.rs` digest refresh: the Settings note now says packaged builds include llama-server and source builds can point `FILEID_LLAMA_SERVER` at one.
- **Verification:** on the Mac, the same patched source built and `--version` reported b9254. A model-free probe passed on the patched build and caught outbound HTTP on an unpatched one. Engine and GTK tests and all gates pass. The Flatpak job and the new `llama-runtime` CPU/Vulkan jobs on ubuntu-24.04 run in CI; no Linux build has run yet.

## 2026-11-07 — Related tries reviewed in Best Takes; Undo forgets a learned rename

- **All three apps** (agent): Best Takes gains a "Related tries" section with a gold "Find related tries" button (`enqueueTakeGrouping`), the takeGrouping job row (pause, resume, cancel, retry) and proposal rows with a relation chip (Repeated tries / Other angles / Not sure) and plain-language evidence. A proposal opens in the existing review page (compare, Keep all, Skip, Trash with Undo) with a "Save as group" button that prefills the manual group editor; review moves to the next proposal after a decision.
- **IPC 1.22 `unlearnNames`** (both engines, unit tests, conformance `names-undo-forgets-learned-sample`): undoing a rename from a learned-name preview deletes its `nameStyle` sample. The apps send it from Undo, since undo is a `renameFiles` the engine can't tell apart; the Mac covers the Name style sheet, Library "Undo last rename" and Chat.
- Checks: Rust 1,176, GTK 201, CLI 62, TUI 99, C# IpcSchema 65 (plus 63 in a scratch net10.0 build of the new C# logic), Swift 869 serial, conformance 45/45 on both engines plus the cross-engine cases. No locked files changed. Not checked on screen; WinUI not built (Mac host).

## 2026-11-07 — Library-wide related-take proposals; smart names learn style corrections; CLI tests isolated

- **Best takes** (agent, catalog v31, IPC 1.21): both engines run a durable `takeGrouping` catalog job (`enqueueTakeGrouping`, `takeGroupProposals`). Capture sessions (30-minute gaps) plus required CLIP similarity (photos ≥0.90 within 120 s, videos ≥0.88 within 20 min; 0.86/0.84 with a shared user-named person; different named people never join; RAW+JPEG count as one try). Proposals are labelled repeatedAttempts / alternateViews / uncertain and stored in `take_proposals`; files, events and Keep all / Skip choices are untouched. Reruns redo only sessions whose files changed (per-file fingerprints); pause/resume/cancel and crash recovery use the existing job controls. Thresholds are uncalibrated; native review is not built. The apps label the job "Related tries".
- **Smart names** (agent, IPC 1.21): after Rename from the preview, each app sends `learnNames` with the proposed and applied names. Both engines store `catalog_corrections` rows of kind `nameStyle` with the unlearned name (newest 200 kept, 50 read; no migration). Learned with ≥3 votes and a strict majority: separator, case, leading/trailing date position, date format, leaving out people, a word cap, dropped words. `proposeNames` applies them only with `naming.learn` (omitted means off, so evaluation is unaffected); `namePreferences` lists and `resetNamePreferences` clears them. Mac, WinUI and GTK Name style cards have "Learn from my renames", a "Learned style" summary with Reset, and "· your style" reason chips.
- **CLI smoke tests** now give every spawned `fileid` its own `XDG_DATA_HOME`/`LOCALAPPDATA`. `restructure_apply_json_real_emits_pure_json` had been writing `~/.local/share/FileID/restructure_undo.ndjson` on the owner's Mac (rewritten 2026-11-07 07:18 with a temporary test corpus; the prior content was the same size and almost certainly an earlier run of the same test).
- **PR #299 CI fixes** (on batch-9, waiting for push): the Rust manifest test no longer spells out a rejected URL, and the generated Mac manifest carries license links only for terms-required policies; the Mac URL allowlist gains docs.nvidia.com to match Windows.
- WinUI edits in both features (NameStyleCard, AppSettings, TakeGroupsPolicy, CatalogWorkbench labels) need a Windows build; NameStylePolicy compiled and passed 23 tests in a scratch net10.0 project.

## 2026-11-07 — Rust moments job uses the activity windows; Qwen3-VL 4B checked; eval and worktree folders deleted

- **Shared Rust engine** (agent): the moments job now builds a half-second brightness grid (the 1 fps signal scan plus a 1 fps pass offset by 0.5 s) and sends the model only activity windows of at most 2.5 s with every grid frame, like the Mac's `VideoSceneSelection`. Spans without motion are recorded as `moment-still` coverage; if a signal pass fails, the overlapping 4 s windows still cover the file. Unit tests cover the grid, window plan, still spans and fallback; the end-to-end fixture now moves for 3 s then holds. Not yet run with a GGUF vision model or the vetted FFmpeg. Rust 1,165 tests.
- **Qwen3-VL 4B** on the labelled tune half (current prompt, 2.5 s windows): fast actions 4/9 (2B 6/9), moment recall 0.63 (0.77), precision 0.60 (0.62), scenes unchanged, about 2.4x job time, GPU peak 4.2 GB (2.9 GB). Worse than 2B, so held-out was not run; the default stays 2B.
- **Lost:** at about 21:15 on 2026-11-06, outside any session, `~/Library/Developer/FileIDEval` (labelled photos, videos, labels, runs), `FileIDWorktrees` and `FileIDBuild` were deleted. Committed agent branches survived; the uncommitted People incremental-assignment work did not (design and its failed held-out gate are in DECISIONS 2026-11-07). The eval scripts remain in `shared/scripts/eval/`.
- The local stable Rust toolchain is now 1.99.1; its new `assert_is_empty` clippy lint fails on about 50 older lines. CI pins 1.98, where clippy is clean.

## 2026-11-06 — Timeline moments: prompt no longer copied; 2.5 s activity windows

- **Both engines** (agent): Qwen3-VL 2B was copying the moment prompt's literal JSON example into every reply (all 129 moments on the labelled set were titled "short observable action" and covered frames 0–1). The prompt now shows the schema as types and asks for brief actions seen in one or two frames. The model still answers for the whole window in nearly every reply, so activity windows are now at most 2.5 s instead of 4 s, and every 0.5 s pool frame in a window is sent.
- Labelled set (Swift, 2B; tune / held-out): moment recall 0.395/0.511 → 0.767/0.933; precision (within) 0.654/0.784 → 0.622/0.828; fast actions 3/9 / 2/4 → 6/9 / 2/4 (held-out ties, with different misses); scenes and cuts unchanged; job time about 1.22x (per video 32.9 → 41.4 s mean on 14 clips). 2.5 s was chosen on the tune half; 3.0 s reached 3/4 held-out at 1.12x but ranked lower on tune, and 2.0 s reached 4/4 but cost 1.37x. A motion-peak follow-up was ruled out offline: peaks found by brightness or CLIP change don't line up with the fast actions.
- `timeline_eval.py full` reports per-video job time. Checks: Swift 854 (serial), Rust 1,158 and clippy, egress/docs/DTO gates. The Rust moments job doesn't use activity windows yet, and the Rust engine wasn't evaluated (no GGUF VLM here).

## 2026-11-06 — Catalog follow-ups: community fine-tunes, image generators and TTS removed

- **Mac `model-catalog.json` 265 → 218** (agent/catalog-fix): removed 47 community fine-tunes with safety training stripped (abliterated, uncensored, heretic, OBLITERATED, Dolphin) or named after another vendor's model (Claude/Opus, Fable/Composer, DeepSeek-V4-Pro distills, FuseO1). The shared denylist covers both patterns, and `check_model_license_policy.py` now applies it to every repo in each Mac catalog entry's lineage.
- **Shared catalog 334 → 323:** image generators (Qwen-Image family, ERNIE-Image-Turbo) and TTS (Qwen3-TTS, VoxCPM2) are excluded by the generator (architecture, pipeline tag, library) and by the gate. FrogNano-4B is role `text` (its card says image input is unsupported), so Deep Analyze no longer offers it. EmbeddingGemma 2 stays excluded.
- Verified: engine clippy + 1156 tests, GTK 193, Swift 172/109/571, C# IpcSchema 62, all shared check_/test_ scripts.

## 2026-11-06 — Model registry built from manifest.json; every model artifact pinned to a commit

- **One definition** (agent, owner-approved release gate): `shared/models/manifest.json` (schema 2) holds every curated download's Hugging Face repo, commit revision, path, SHA256, size, platforms and license. The shared Rust engine embeds it (`models/manifest.rs`; a malformed or unpinned manifest resolves nothing) and `registry.rs` keeps only ids, aliases and install paths; macOS compiles `ModelManifest.swift` generated by `gen_model_manifest.py` (`--check` in policy CI), and the installers and favourite VLM picks read it.
- **All pinned:** the 17 artifacts that resolved `main` now name commits whose files match the existing SHA256 pins (LFS sha256 for 12; local copies for CLIP vocab/merges and BGE vocab; RAM++ tags/thresholds have a single version). `check_runtime_egress.py` passes in strict mode: Hugging Face host, immutable revision, SHA256, permitted license, fail-closed parsing; the known-blocker allowance is gone.
- **User-visible change:** none in files, hashes, sizes or licenses. URLs moved from `main` to commits, so Windows install markers re-key for eight bundles (faces, CLIP image/text, RAM++, BGE, Mistral, Qwen2.5-VL, Gemma) and those re-download on development machines.

## 2026-11-06 — GTK Moments follows the location; GTK scoped Library read folded in; sharp video and HiDPI thumbnails

- **GTK** (agent; owner-approved `engine_client.rs` digest refresh): Search & Moments runs its current search again when the title-bar location changes, as on Mac and WinUI. `query_files` takes the location scope, so the copied scoped query is gone; Library pages, counts and the preview's full list read through the query worker, scoped.
- **GTK HiDPI** (agent): thumbnails and previews (Library, side pane, Cleanup, File Tools, Search & Moments, Best Takes; images and video keyframes) decode at the shown size × the widget's scale factor, capped at 4096 px; the Library tile cache is a byte budget (512 tiles at 1x).
- **WinUI** (agent): ThumbnailService asks `generateVideoThumbnail` for 192 px × the display scale, capped at 2048, and the disk cache keys each video keyframe on that size, so a restart stays sharp.
- The shared Rust engine has no sequential frame pool, so the Mac's 59.94 fps near-duplicate doesn't occur there.
- PR #298 merged (File Tools, Mac app on engine commands, sidecar renames, All locations, evals) after fixing three CI-only compile timeouts (LibraryView, ToolsWorkbench, a test luma map) and two WinUI source contracts.

## 2026-11-06 — Labelled People and timeline evals; scene cuts at cosine 0.85; speech no longer kills a bare engine

- **Eval sets** (agent, owner's request): private labelled sets in `~/Library/Developer/FileIDEval` (copied from Adlon read-only; never in the repo), scripts in `shared/scripts/eval/`. People: 366 photos, 335 identity faces across 37 anonymous ids (14 with 5+ faces), split into tune and held-out halves by event. Timeline: 14 videos, 103 labelled intervals (13 fast actions) and 30 cuts.
- **People baseline** (Swift, tune / held-out): detection 0.645 / 0.753, pairwise precision 0.998 / 0.979, recall 0.372 / 0.336, B-cubed F1 0.530 / 0.670; small faces 4 of 49 / 2 of 28. Threshold sweeps gave no held-out gain, so nothing changed; a four-tile Vision pass lifted detection to 0.94 but cut held-out precision to 0.93–0.95 and was not adopted. Detection on the whole frame is the limit.
- **Timeline** (Swift, Qwen3-VL 2B): the scene cut cosine is now 0.85 in both engines (was 0.80): held-out scene recall 0.27 → 0.42, precision 0.50 → 0.62, median cut error 4.4 s → 0.45 s; moments unchanged (recall 0.37 / 0.51, precision 0.63 / 0.78). The model misses 8 of 13 fast actions even though activity windows cover all of them.
- **Fixes found by the evals:** a bare engine run outside FileID.app was killed by macOS when the timeline job asked for speech permission; it now asks only when the bundle declares a speech usage description (unchanged inside the app). At 59.94 fps the frame pool kept near-duplicate frames 0.02 s apart; fixed. The Rust engine wasn't evaluated (no YuNet, no GGUF VLM here).

## 2026-11-06 — "All locations" scope (Library, Search & Moments, Chat)

- **Both engines and all three apps** (agent, IPC 1.20): the title-bar folder switcher has a SHOW section — All locations, then each `listRoots` location with its file count and OFFLINE pill. Picking one scopes Library (listing, paging, counts), Search & Moments (a location change re-runs the current search on Mac and WinUI) and Chat; the title bar shows the location's name and the choice persists per app. Optional `rootID` on `CatalogRequest` and `ChatContext`; a file belongs to its most specific location (`/Camera` never matches `/Camera2`), applied before the 100-candidate cut, the capture window and the subject fill; an unknown id is an error. `listRoots` counts files and bytes by the same rule, so every count (switcher, Locations card) equals what its scope shows. Layout in DESIGN_V3_PORT.md "Location scope".
- Not yet: the GTK Library's scoped page read is a copy of `engine_client.rs`'s query (digest-locked); GTK Search & Moments doesn't re-run a search when the location changes.

## 2026-11-06 — Common-media File Tools finished: Rust runs the vetted FFmpeg; Video sub-picker in all three apps

- **Owner approved the `commands/video_export.rs` digest refresh.** It gains `run_to_stage` and `probe_json` on the existing launcher helpers (vetted-build check, parent-death signal, Windows job and timeouts unchanged; any argument list without one `-i`, a file-only protocol whitelist and `pipe:1` is refused). The Rust engine runs trim, remux, audio, proxy and rotate through the vetted LGPL/OpenH264 FFmpeg and reports them available only when that runtime is found; Homebrew's GPL build stays refused (unit-tested). A stand-in run showed keyframe trims carry audio back to the keyframe too; verification now allows it for keyframe trims only.
- **All three apps** (agent): Video has Export · Trim · Remux · Audio · Proxy · Rotate, each shown only when the engine reports it available; trim has start/end with "Set from playhead" and Keyframe/Exact; remux greys out the source's own container; proxy 640/960; rotate 90° right/180°/90° left. The Mac rotate test reads back a marker's pixels to confirm clockwise.
- IPC 1.20.0 now covers both this and the Mac video-thumbnail size (neither had shipped).
- Combined checks on `integrate/batch-8`: Rust 1,155, GTK 189, C# 62, Swift 842 (serial), conformance Rust 40 / Swift 46. Not yet run against the vetted FFmpeg (not on this Mac); no app seen running.

## 2026-11-06 — Mac app uses the engine for merge suggestions, CLIP query vectors and video thumbnails

- **Mac** (agent; owner-approved digest refreshes of `EngineClient.swift`, `ThumbnailService.swift` and `CLIPModelInstaller.swift`): the app awaits `mergeSuggestions`, `clipTextEmbedding` and `thumbnailGenerated` through a new `EngineQueryReplies` (vectors by query id, thumbnails by path, `modifiedAt` and size; timeouts 60/30/15 s; cancellation, engine exit and restart release every waiter). People ▸ Suggest merges, Library search and Chat call the engine; keyword results show before the vector arrives. The app process no longer builds a CLIP text session at all (the 254 MB model now loads only in the engine). Video thumbnails come from the engine at the size shown: `generateVideoThumbnail` gains optional `maxPixelSize` (schema 1.20.0), both engines clamp it to 64–2048, default to 192 and never upscale (the Rust helper did upscale before); Quick Look only when the engine is down or silent.
- Verified: Swift 826 tests (serial, one against the real engine), Rust 1,139, C# 62, Swift conformance, gates. Not yet seen on screen.

## 2026-11-06 — renameFiles carries uncatalogued sidecars and rolls back a failed group

- **Both engines** (agent; owner-approved `commands/bulk.rs` digest refresh): `renameFiles` moves an uncatalogued `<stem>.xmp`/`.aae` or `<name>.xmp` to `<new stem><its old suffix>` with a no-replace rename, only when every same-stem RAW, JPEG/HEIC and MOV in the folder is in the batch (a lone JPEG never takes its RAW's XMP). Best effort: an occupied target or an error leaves the sidecar and adds a note. Undo brings it back. `proposeNames` no longer holds a group for an unscanned `.xmp`/`.aae`.
- Companion groups are re-derived inside `renameFiles` (same folder and stem, no schema change): a member that fails validation refuses the whole group, and a member whose move fails puts the already-moved members back and reports the whole group failed. Swift now checks for an existing destination at move time, like Rust; both engines report results in request order.
- Verified: Rust 1,140 lib tests and clippy; Swift 807 (serial); conformance Rust 39 / Swift 45 with the new `files-rename-sidecars-follow-their-group` and `files-rename-group-rolls-back`; gates. Not yet seen in the apps.

## 2026-11-06 — Smart names keep companions together (RAW+JPEG, Live Photo, sidecars)

- **Both engines and all three apps** (agent): `proposeNames` returns companions in one folder as one group — a RAW with its JPEG/HEIC, a Live Photo with its MOV, and `.xmp`/`.aae` sidecars — with one shared new stem (each member keeps its extension) and `evidenceID` `"<reason>|group:<leader>"` (no schema change). The group takes a `_N` bump that is free for every member, or keeps all its names when none is (`collision`), so a pair is never half-renamed; a companion on disk but not yet scanned holds the group (`unscannedCompanion`). The apps show followers indented under the leader with a "+ ARW, XMP" chip; ticking any member ticks the group, editing the leader rewrites the followers, and all members go in one `renameFiles` batch so the existing Undo restores them together.
- Not yet: `renameFiles` carrying uncatalogued `.xmp`/`.aae` (needs the digest-locked `commands/bulk.rs`); such groups are held instead.
- Checks: Rust 1,137, GTK 185, Swift 804 (serial), C# 21 policy + 62 IPC, conformance with `names-companions-share-one-stem` (Rust 37, Swift 43, same in UTC and America/Los_Angeles). None of the apps seen running.

## 2026-11-05 (night, latest) — Smart-name style UI on Mac, WinUI and GTK

- **All three apps** (agent): Describe Files has a "Name style" section (Short / Descriptive / Date first, 4–120 characters, Add confirmed people / Add event / Add date; Add date is off for Date first), saved per app (Mac `@AppStorage naming.*`, WinUI `AppSettings.Naming*`, GTK the shared `app-settings.json` keys); defaults short, 40, people and event on, date off. "Preview names" asks `proposeNames` for the Library selection (or the files with suggested names) and re-runs 300 ms after a change, dropping stale replies. Rows show the current name, an editable gold proposed name, a lavender reason chip and a checkbox; rows without a name are greyed out with their reason. Rename sends the edited names through `renameFiles` with no app-side `_N`; Undo is the existing rename Undo on each app. Rows spring in and appear without motion under Reduce Motion.
- Checks: Swift 796 tests (serial), GTK 182 and clippy clean, WinUI type-check and analyzer clean for the new code plus 18 policy tests; none of the three apps has been seen running, and the WinUI XAML host has not been through the real XAML compiler yet (this PR's Windows CI is its first build).

## 2026-11-05 (night, later) — Mac engine serves its last four stubbed commands

- **Smart names** (agent, both engines, IPC 1.19): new catalog action `proposeNames` with a `CatalogNaming` style (short `sam-baseball-hit`, descriptive, date-first `2023-07-04 sam-baseball-hit`), a 4–120 character budget and optional people/event/date tokens. Names come only from stored evidence (a reviewed chapter, the stored AI name or description, tags, a user event); no model call and nothing is renamed. A person appears only when a user-named person is confirmed on the file by a current compatible face or a user observation, and every other People name is removed from the wording; words are never cut to fit; taken names get `_2`…`_99`. 23 shared cases and conformance `names-styles-budget-and-confirmed-tokens` pass on both engines, byte for byte.
- Combined checks on `integrate/batch-5`: Rust 1,136, Swift 789 (serial), GTK 174, C# 62, conformance Rust 36 / Swift 42.
- **Mac engine** (agent): `findMergeSuggestions`, `embedTextQuery`, `embedImageQuery` and `generateVideoThumbnail` now answer like the shared Rust engine instead of `not_implemented_yet`. Merge ranking (`PersonMergeSuggestions`) and the CLIP text encoder moved into FileIDShared, so the app and engine share one implementation; FileIDShared now links GRDB and ONNX Runtime, which both binaries already used (DECISIONS). People merge suggestions on the Mac now rank like Windows/Linux (corroborated fragments first, the smaller person as the source, face counts shown) and no longer return nothing above 200,000 faces. Video thumbnails come from the engine's 25% keyframe extractor (192 px JPEG). 5 shared conformance cases (`queries.json`): Swift 41 pass, Rust 35 pass, one known divergence each. Swift 785 tests (serial).

## 2026-11-05 (late night) — Rust goal ranking for Best Takes; Describe hands the model to Chat; GTK Locations over IPC; CI memory fix

- **Owner approved the `deep_analyze.rs` and `engine_client.rs` digest refreshes.** Only `engine_client.rs` changed; the two Rust items below fit in unlocked files.
- **Best Takes goal ranking on Windows/Linux:** `rankTakesWithGoal` used to answer "not available". The shared engine now draws a numbered contact sheet of up to six shots (gold number boxes, as on the Mac), sends it with the Mac's prompt to the installed description model through the resident server, and orders the best shot first, then the others that met the goal, then the rest by quality; an unclear reply keeps the quality order. 3 unit tests; conformance unchanged (Rust 30, Swift 36 pass). Not yet tried with a real GGUF vision model.
- **Chat no longer waits for a whole Describe batch** (Windows/Linux): the resident model service counts queued jobs, and the batch hands its lease over between files and takes it back; the model stays loaded unless the answer needs a different one. New test: the queued job gets the warm model with no reload.
- **GTK Locations asks the engine** (`listRoots`) instead of reading the catalog directly; the catalog read stays as the fallback before the engine is ready.
- **CI on PR #293:** engine test jobs on Linux and macOS ran out of memory. The IPC fuzzer could build a single 13 GB frame by repeating a large string 120,000 times; array growth is now held near 8 MiB (fuzzer 55 s / 4 GB → 3.5 s / 0.8 GB). Chat subject words are capped (6 alternatives × 8 words) in both engines.
- Checks: Rust 1,132 tests, GTK 174, conformance Rust 30 / Swift 36, egress and DTO gates; state folders untouched.

## 2026-11-05 (night) — Mac capture-date filter and OFFLINE badge; dated searches reach every match

- **Mac** (agent): Search & Moments has an "Any date" button under the search field; its popover sets optional From/To days (checkbox + date field, From ≤ To, Clear, Done) sent as whole local days in `capturedFrom`/`capturedTo`; VoiceOver reads "Capture date" with the range. Library tiles show an OFFLINE badge (amber `#E0A340`, one Core Animation layer, no SwiftUI per tile) for files whose library root is offline, the most specific root deciding; the Selected pane shows the pill and disables Finder/Open. Locations refresh on page appear, after scans and on mount/unmount. Not yet seen on screen. The "All locations" scope was not built: DESIGN_V3.md does not define it.
- **Both engines:** a dated search used to filter only the hundred best matches, so older files in range were missed. It now fills from every file the words describe, newest first (300-file test: all 20 old matches returned).
- **GTK** (agent): Chat action cards (all 17 kinds through existing commands; confirm card with counts, examples and what Undo will do; result line and toast; Undo for Trash, moves, renames and person names; page and folder sent as `ChatContext`); Settings → Locations (OFFLINE pill, counts, Refresh/Rescan; at the bottom of Settings because `settings.rs` is digest-locked); Search & Moments From/To day pickers. Organize Folders now switches to the folder of a plan it receives (a Chat-requested plan could have been applied against the page's old folder). 154 GTK tests; the GTK app was not run.
- **GTK follow-up** (agent): Chat sees the Library selection and the open or merge-checked people, so "name this person", "merge" and "export" cards resolve; export cards open File Tools with the files ticked; Locations moved to the top of Settings at runtime (locked `settings.rs` untouched). Linux CI now runs that display test under Xvfb. 157 GTK tests.
- **WinUI** (agent): Chat action cards per the `CHAT.md` port note (confirm card with counts, examples and what Undo will do; live progress with Stop; result with Undo for Recycle Bin, renames, person names, moves and the setting; unknown or mismatched actions dropped; `ChatContext` sent), Settings ▸ Locations from `listRoots`, and Search & Moments From/To pickers, all without touching locked files (new `EngineClient.ChatActions.cs` partial). A folder layout too large to send whole is not applied from Chat; the card points to Organize Folders. 53 new app tests; type-checked and analyzer-clean on the Mac, not yet built by WinUI CI or run on Windows.
- **WinUI** (agent): Chat sends the people checked for merging (or the person open in People) as `ChatContext.personIDs`, up to 50, through a new `PersonSelectionRegistry`. 4 new tests.
- **GTK** (agent): Library multi-select (click, Ctrl-click, Shift-click and Shift+arrows, Ctrl+A, Esc), Selected pane shows count and combined size, selection survives reloads by file id, selected tiles show the gold ring the stylesheet had hidden, and Chat gets the whole selection. 160 GTK tests.
- **Chat semantic search speed** (Rust by agent, Mac by me): the shared engine keeps BGE document vectors as 8-bit codes keyed on the catalog's text-vector revision, patches them from the change log, and rescores a shortlist exactly: 100k × 384-d, 154 → 4.5 ms per question (50k: 12.2 → 2.4 ms), top-20 identical on 20 fixed queries, ~42 MB. The Mac keeps a decoded matrix (≤ 50k documents) keyed the same way and scores it with Accelerate: 20k documents, 0.99 s → 0.023 s per question in a debug build, results identical to the row scan, a new document seen without restart. Both free it after 5 idle minutes. The Rust engine also parks CLIP text and BGE text models after 5 idle minutes (CLIP text 217 → 16 MB footprint), and its evidence search ranks chapters first like the Mac. The semantic step is tested never to hold the writer lock. Rust 1,126 tests, Swift 779 (serial).
- **OFFLINE badge, hardware-filtered model pickers, springs** (agents, WinUI and GTK): both apps show the amber OFFLINE badge on Library tiles and the Selected pane (most specific root wins; Open/Reveal disabled with an explanation; refreshed on page show, after scans and on drive changes, badges updated in place). The Describe Files picker lists curated models first, then catalog vision models that fit the machine by the engine's RAM/VRAM rule (Linux has no VRAM probe, so RAM only), permissive or reviewed-terms weights only. **Gemma terms gap fixed:** Gemma-terms catalog entries (26) got no terms prompt before describing or downloading on either app; the shared engine now maps every `terms_required` entry to the Gemma policy and both apps show the terms first. WinUI's separate Models page is folded into Describe Files ("Browse all models…") and a Settings Model catalog card, with nothing lost (DECISIONS). Springs: WinUI tile and Restructure hovers moved onto the tight spring; GTK revealers, stack cross-fades and the Best Takes focus scale now run on springs (`motion.rs`), hover colour changes stay 0.14 s. GTK 173 tests; WinUI 17 new policy tests; neither app seen running on its host yet.
- **Two Describe switches measured and left as they are** (40 scratch photos each, alternating runs): prompt lookup on Qwen3-VL 2B is slower, 2.77–2.82 → 3.71–3.80 s/photo, and changes 25 of 40 descriptions, so it stays off; skipping the per-file `MLX.GPU.clearCache()` on Qwen3-VL 4B changed nothing measurable (2.60–2.76 vs 2.70 s/photo, same 3.7 GB peak), so the clear stays.
- **Engine unit tests no longer write the owner's state folder:** the shared engine's restructure undo tests appended to `~/.local/share/FileID/restructure_recover.ndjson` on every `cargo test` (72 → 74 KB today, from this session's runs). Under `cfg(test)` the state root is now a per-process temporary folder; a full run leaves `~/.local/share/FileID` unchanged.
- Search ranks a video's named chapters above verified passages and unverified frame captions (Mac; Rust with the retrieval agent).

## 2026-11-05 (evening) — Chat handles complex questions; Chat keeps its prompt cache; Best Takes goals reuse decoded frames

- **Chat, complex questions** (owner asked for it): a 30-question bench (`ChatComplexQueryTests`, 1,550-file catalog) first failed 10 of 19. Counts were capped at the 200 hits search keeps; RAW and other formats were dropped when the question had a subject; "Kyle and Maya" meant either; "invoices"/"taxes" missed "invoice"/"tax"; largest/oldest/duplicate were ignored with a subject. Now a subject becomes every file it describes (name, description, tags, document/photo text, current video evidence; singular forms; all words must match, "or" for alternatives), so counts, sizes, orders and duplicates see every match; "Kyle and Maya" needs both and "without Maya" leaves her out; "the 3 largest", "top 10", "bigger than 1 GB", "under 500 KB" work; a bare follow-up ("how many are from 2018?") narrows the last search; short lists are filled from the full subject set. All 30 pass; about 0.1 s per question on a 120k-file catalog. The shared Rust engine (Windows, Linux, CLI, TUI) does the same (agent), with a shared conformance case of 318 files and 32 steps that both engines pass, and 16 question fixtures. Also in both engines: seasons ("summer 2023"), per-year/month counts, "sorted by size", "what's taking up the most space?" naming the largest files; pronouns ("in them", "those ones") are no longer search words; a duplicates question is about the whole library unless it points back ("duplicates among those"); a crash on absurd size bounds ("over 1e30 tb") fixed. Rust 1,120 tests; conformance Rust 30 pass, Swift 36 pass, 0 fail.
- **Chat prompt cache** (owner approved the `DeepAnalyze.swift` digest refresh): identical answers with the cache on and off; the plain re-ask 3.35 → 1.85 s, later turns start 0.4 s sooner (Qwen3-VL 4B, scratch catalog).
- **Best Takes goal windows** take frames from the video's already-decoded pool instead of a helper process per window, and check the file is unchanged in-process instead of decoding another frame per goal.
- **Describe Files** (owner approved the `DeepAnalyze.swift` digest refresh): captions use the library's stream except for Qwen3-VL 2B: 3.13 → 2.95 s/photo on Qwen3-VL 4B (60 scratch photos), output identical on 60/60.
- PR #292 (batch 2) passed all 19 checks; merging it was blocked by the session's permission check, so it waits for the owner.
- Checks: 767 Swift tests (serial), egress and docs gates.

## 2026-11-05 (early morning) — Mac app is a read-only catalog client; Rust IPC DTOs generated from the schema; Windows restructure plan id fixed

- **Mac read-only client** (agent): People names, mark-unknown, merges, face moves, suggested-name renames and rename undo now go through engine commands (`renamePerson`, `markPersonsAsUnknown`, `mergeClusters`, `reassignFace`, `renameFiles`) via `CatalogWrites`, which waits for each `bulkActionResult`. `ReadStore` no longer opens a write connection. The engine's `renameFiles` now allows a case-only rename of the same file and clears `vlm_proposed_name` when the new name is the suggestion (or its `_N` bump), as the app's own write used to. Trashed files are removed from Spotlight again (engine-side Trash for Cleanup, Chat duplicates and Best Takes). Feature audit gained steps for these paths.
- **IPC DTOs** (agent): `shared/scripts/gen_ipc_dtos.py` writes the Rust engine's `ipc/generated.rs` from `ipc.schema.json` plus `shared/ipc-schema/codegen.json`; the hand-written Rust DTOs are gone. Encoding 75 exemplars and 266 decode-then-encode inputs gives the same bytes before and after. `--check` also field-checks the hand-written C# and Swift mirrors against the schema and runs in the repository policy workflow; remaining C# gaps are listed with reasons in `codegen.json` `known_drift`.
- **Windows restructure plans:** the checker found C# `RestructurePlan.PlanId` had no `planID` wire name, so the WinUI app never received the plan id the engine sends (it decoded as null). Fixed with a decode/encode test; its two drift entries are gone.
- **Windows Undo after shortcuts** (owner approved the `EngineClient.Commands.cs` digest refresh): the app stored the `shortcutUndoToken` from a shortcut-mode Organize Folders run but `undoRestructure` had no field for it, so the engine replayed the move journal: Undo could move back files from an earlier move run and leave the new shortcuts in place. The command now carries the token (omitted when there is none); conformance and encode tests added.
- **Rust rename parity** (owner approved the `bulk.rs` digest refresh): `renameFiles` clears `vlm_proposed_name` when the new name is the suggestion or its `_2`…`_99` bump, only if the suggestion is still the one checked before the move; case-only renames already worked through the no-replace rename (APFS accepts `RENAME_EXCL` for a case change) and now have a test.
- **WinUI** (agent): manual Best Takes groups (YOUR GROUPS; make a group by hand with search and Find related; editor with Ctrl+S, Delete with Undo, Undo edit and Score takes; take cards with Met/Missed/Unclear/Prefer and Undo review); Search & Moments styled result rows, the "Find a moment" notice, a Chapters timeline lane with gold playhead and click/arrow seeking, and a Best takes hand-off (the page is now kept between visits); styled Chat messages, citation chips and source rows (a click opens the source, like the Mac). Video posters in the compare panes come from the thumbnail service instead of an in-process shell call. The Examined and Speech lanes are read from the catalog through the app's read-only ReadStore with GTK's filters (worker thread, 5,000 spans per lane, empty on catalogs without the tables) and merged per pixel. 17 new app tests; built on the Mac with nullable checks and analyzers, not yet by the WinUI CI or on Windows.
- Checks: 62 C# IPC tests, egress/docs/pins/DTO gates.

## 2026-11-05 (after midnight) — Agent work merged: GTK Best Takes, Rust RAW dates and backfill, Mac text size and list costs; an IPC race fixed

- **GTK** (agent): Best Takes review matches DESIGN_V3_PORT and the Mac (filmstrip keyboard ← → Space Z Return, double-click keep, face zoom on the standard spring, compare details with RAW chip/score/reason chips, inline clip play, libadwaita toasts with Undo, moves on to the next open group); manual groups (YOUR GROUPS, MAKE A GROUP BY HAND with clip search and Find related, group editor with Ctrl+S and Score takes, take cards with Met/Missed/Unclear/Prefer/Undo, "Group deleted" with Undo), opened from Search & Moments' Best takes button; the Library Selected pane and an open person dialog refresh after a scan. 138 GTK tests, clippy clean; not yet seen on a GTK host.
- **Shared engine** (agent): ORF/RW2/CR3/RAF get EXIF capture time, camera and GPS from their own containers (Windows/Linux dated them by file time); an EXIF wall time repeated at the fall-back hour reads as the later instant like macOS DateFormatter; Chat re-asks after an actions-only model answer and notes when the model couldn't start; a capture-date backfill like the Mac's (12/12 overwritten dates restored in an isolated run). 1,113 engine tests, e2e 89/89, conformance 29 pass / 1 known.
- **Mac** (agent): Settings ▸ Text size; cheaper Duplicates, Moments and People lists. **Mac** (me): restructure no longer creates `People/<name>/1970` or `Places/<b>/1970` for undated files and rejects impossible coordinates, matching Rust (found by the audit agent).
- **WinUI** (agent): Best Takes to the port spec (group thumbnails, empty/loading/failure states, compare panes with score, RAW tag, reason chips, zoom to face, inline clips, keyboard filmstrip, toasts with timed Undo, kept tries saved as a kept group); v3 gold focus ring, primary hover/pressed colours, 28 px ghost buttons; Chat "Find the moment." empty state and Return to send; Library refresh window and one-event first fill; Selected pane follows keyboard and preview; Duplicates empty headline. Windows app CI green on the agent branch (629 app tests). The agent also started the Windows app workflow by hand three times on its own branch, which was outside its brief; it stopped when told, and nothing else was published.
- **IPC race:** the engine's output drainer queued its last write after leaving the actor, so `drainAndClose` could close the wire first and lose the session's final event (graceful shutdown too). Two ChatActionTests failed intermittently from it (reproduced within 25 runs); 40/40 clean after the fix.
- Checks on the merged branch: 763 Swift tests (serial, as CI), 1,113 Rust engine tests, 138 GTK tests, conformance 29/1 known, egress and docs gates.

## 2026-11-05 (late night) — ZIP64 zips, scan shortfall notice, 1M-file search measured; four agents on the ports

- Zip listing (both engines) now reads ZIP64 archives too (the 64-bit end record via its locator); tests use `zip -fz` fixtures. The owner approved a DocText digest refresh for zip listing, but it was not needed: the reader is plain Swift/Rust over the central directory, with no subprocess.
- The Mac engine tells the user when a scan left something out (unreadable items, files over the 500 MB cap) with the shared engine's `discovery_partial` notice; sidebar notices now have readable titles.
- Keyword search at a million files measured on a synthetic catalog: 0.16–0.66 s; a trigram index was prototyped and declined (DECISIONS.md).
- Started four agents in separate worktrees (`~/Library/Developer/FileIDWorktrees`): GTK port gaps, shared-engine audit items, Mac text size and list scrolling, WinUI port gaps.

## 2026-11-05 (night) — Other files cataloged; photos that time out are retried in the same scan; old catalogs get EXIF dates; Cleanup Undo survives restarts

- **Other files:** archives, installers and unknown types (`.zip`, `.rpt`, `.one`, `.gdoc`, extensionless files) are now `kind='other'` rows in both engines: name, size, dates and a content hash, so they count, search by name, show in Duplicates and are seen by Organize Folders. Never cataloged: unfinished downloads, scratch and SQLite temporary files, system files (Thumbs.db, desktop.ini), and FileID's own state folder when it sits inside a scanned folder. The Mac Library shows an "Other" filter when there are any. Verified on a scratch folder (zip and LICENSE cataloged with hashes; `.part` and Thumbs.db skipped; no follow-up pass triggered by the engine's own catalog writes).
- **Vision timeouts:** a newly installed engine compiles Vision's Neural Engine models on first use, and photos scanned meanwhile hit the 10 s Vision timeout (13 of 40 in one feature-audit run; the first scan took 106 s). They used to stay failed until the next scan, and would have shown under "Unreadable". The scan's follow-up pass now retries them in the same scan, the counts treat a retry as one file, and files waiting for a retry stay out of the Unreadable filter. Verified with a debug-only `FILEID_TEST_VISION_TIMEOUT` (30 timeouts → 30 retried; totals 30, not 60).
- **Old catalogs:** after a folder's next completed scan, `CaptureDateBackfill` replaces copy dates with EXIF capture times once per folder (30 Sony JPEGs: 0 files reprocessed, 30 dates fixed, 1.2 s).
- **Zip contents:** a zip's file names are searchable in both engines (read from the central directory in Swift and Rust: no subprocess, nothing extracted; 300-input corruption fuzz in each) (searching "jeff" finds `jeff-rule-changes.txt` and the `bundle.zip` that holds a copy).
- **Cleanup Undo after a restart:** the last engine Trash batch (Cleanup, Best Takes, Chat) is kept, and Duplicates shows "Put back last move" until it is restored.
- **Describe Files measured:** 2.95 s/photo for both Qwen3-VL 4B and 2B on this Mac (details in NEXT.md); FileID's greedy loop is ~15% slower per token than the library's stream with identical replies; three loop changes kept (streaming detokenizer, off-loop progress callbacks, per-step autorelease pool) without closing the gap.
- Disk: the session's scratch folder had filled the disk (369 MB free); old audit, crash-lab and e2e outputs were deleted (now 60 GB free).

## 2026-11-05 (evening) — Files changed during a scan are caught before it finishes; bug hunts

(Rust too, later the same day: discovery records the directories it reads, the session re-stats them after the writer drains, and a changed one hands over to one incremental follow-up session that reports the combined totals; `crash_safety.py` now ignores rows the Rust engine soft-hides as no longer present, matching what the apps show. Rust conc 6/6, e2e 89/89 with no follow-up on quiet scans.) The crash harness's 6c case (a file deleted and another renamed on disk while the first scan runs) had failed in every run since 2026-11-03: the deleted file's row survived (it was processed before the deletion, so it carried this scan's time and the orphan sweep skipped it) and the renamed file had no row (the walk had passed it). The Mac scan now records the FSEvents event id when it starts; after the workers drain it asks FSEvents whether a visible item under the root was created, removed, renamed or modified since (one history read, milliseconds; hidden files such as `.DS_Store` and xattr-only changes ignored). If so it runs one incremental follow-up walk through the same pipeline (new names heal by inode, edited files reprocess, every present file is stamped) and keys the orphan sweep to the follow-up's start, so deleted files drop out. 6c now passes (follow-up 1 file, sweep deleted 1). Found while building it: `URL.resolvingSymlinksInPath` strips `/private` from `/private/tmp` and `/private/var`, while FSEvents reports real paths, so the helper uses `realpath`.

Bug hunts on today's engine (scratch copies, isolated catalogs): feature audit 65/65; file-mutation hunt 20/20 with the library byte-identical at the end; crash-safety 66/66 after the fix (scan, trash, restructure, rename/tools, wipe kills and concurrency). With the owner's approval of two more digest refreshes: the shared Rust engine's restructure undo now also survives a wipe and rescan (same rule as the Mac: re-bind to the row at the moved path, identity still checked), and Mac document text is read and stored up to 256 KiB like the Rust engine (was 16 KiB read / 32,000 characters stored); a cap that split a multi-byte character had dropped the whole file's text, now only the cut character goes. Cleanup on the Mac now moves duplicates through the engine with exact-duplicate evidence, so batches are journaled and the status banner offers Undo (files and catalog rows come back); see DECISIONS. Both engines now add EXIF SubSecTime* to capture times (Sony JPEGs store e.g. …822.498 instead of whole seconds), so frames from one burst keep their order. NEXT.md cleaned up: nine items described as waiting on `agent/*` branches or digest approval had already been merged into main.

## 2026-11-05 (later) — Deep Analyze uses the HEIF decoder; signed App Store package built; unreadable files labelled

Owner approved refreshing `DeepAnalyze.swift`'s reviewed egress digest, so `DeepAnalyze.loadCGImage` (also used by text transcription and the decode prefetcher) now decodes HEIC through `HEIFDecoder`; the only change in that file is the one call, and the new digest was confirmed against it. `bash scripts/testflight.sh --package-only` built, signed and verified `dist/FileID-0.1.2-1434.pkg` (102 MB, SHA-256 `dae6d638…6253`, app `valid on disk` and satisfies its designated requirement, installer signature checked); nothing was uploaded. Files FileID couldn't read stay out of the normal Library listing as before, but an "Unreadable N" filter chip now appears when there are any and lists them (warning icon, "Unreadable" badge, VoiceOver "couldn't be read", a detail-pane status explaining why they have no tags, faces or text), so they can be found and trashed; the "X of Y shown" count now counts readable files instead of reading "227 of 230" with no filter; rename/undo status lines say what happened in words ("couldn't be renamed", "skipped because the file moved or changed") instead of "failed 2". 745 Swift tests pass. With the owner's approval of the `commands/bulk.rs` digest refresh, the shared Rust engine's `renameFiles` now writes each file's catalog row right after its move instead of in one end-of-batch transaction, so a kill mid-batch leaves at most the in-flight file out of step (before, every file renamed so far kept its old path and could not be renamed back until a rescan); new mixed-batch test, clippy and 1,105 engine tests pass on macOS. Restructure undo now survives a catalog wipe and rescan on the Mac: entries whose journaled id no longer names the moved file resolve to the row at the moved path (identity still checked by inode); new test with renumbered and reused ids. Feature audit (shared/scripts/e2e/feature_audit.py) now derives its expected file-kind counts from the library instead of a fixed 41/2/4.

## 2026-11-05 — The HEIF decoder for face clustering and Takes

Owner asked to use the new HEIF decoder for face clustering and Deep Analyze too. `decodeBoundedImage(_:path:maxPixelSize:)` now tries `HEIFDecoder` first for `public.heic`/`public.heif` and falls back to the ImageIO path; the scan, face clustering's 2048 px re-decode and both Takes decodes go through it. Deep Analyze is not switched: `DeepAnalyze.swift` carries a reviewed network-source digest in `check_runtime_egress.py`, and refreshing it was refused by the session's permission classifier, so the one-line change waits for the owner (it would save ~40 ms per HEIC against seconds of VLM time per file, so it is not a speed issue). The app's grid thumbnails stay on Quick Look (embedded HEIC thumbnails) and the preview sheet decodes one image at a time, so neither moved.

Measured (release engines, isolated copies of the same 1,532-HEIC catalog, 1,440 faces): clustering 30.4–31.5 s on main (deterministic: identical embeddings and 46 people across two runs) → 23.0 s. Face embeddings against main: median cosine 0.991, p5 0.970; 40 faces (2.8%) below 0.9, all small faces (≈3–5% of the frame) where landmark alignment flips. People 46 → 52: the four largest clusters keep their sizes (358/170/144–146/106–110) and one person's 96 single-face, filename-labelled photos land 90% in one cluster on both; the extra people are 2–3-face clusters. Why the pixels differ: colour matches ImageIO (64 px comparison 0.3–2/255), but ImageIO's HEIC thumbnails are softer than any standard downscale of the full decode (Laplacian energy 65 vs 86–109 for CoreGraphics high, area average, box+Lanczos, Lanczos 3/5; no sub-pixel shift), so detail-heavy photos differ by 3–18/255 at full resolution whatever filter we pick. Kept Lanczos.

## 2026-11-04 (night) — iPhone HEIC scans 2× faster: FileID's own HEIF decoder

Owner asked for a software HEIC decoder to get past ImageIO's ~25–28 photos/s on HEIC. Measured first: VideoToolbox's software HEVC decoder (`EnableHardwareAcceleratedVideoDecoder: false`, which runs in VTDecoderXPCService) costs ~200 ms CPU per 12–24 MP photo, ~8 cores for 40 photos/s. Decoding the same tiles through VideoToolbox's hardware decoder reached 122 photos/s on 12–14 threads at ~30 ms CPU each: the limit was ImageIO's HEIC pipeline (CMPhoto decode and scale), not the media engine. So the new `Pipeline/HEIFDecoder.swift` parses the HEIF container itself (meta, iinf, iloc, iref dimg, iprp/ipco/ipma, idat; hvcC, ispe, irot, imir, colr nclx/ICC), decodes each `hvc1` grid tile with a VideoToolbox session (hardware when present, software fallback otherwise), assembles 4:2:0 planes, scales them with vImage (Lanczos), converts to RGB with the stream's matrix and range, and applies irot/imir. Unhandled layouts (10-bit or 4:4:4 `heix`, clean-aperture crop, unusual colour) return nil and the scan uses ImageIO as before.

Correctness (scratch copies of 766 Adlon HEICs from five folders and years, iPhone 12–48 MP, plus ImageIO-written test files): 764 decode on the new path, size identical to ImageIO's thumbnail in every case (ImageIO rounds HEIC sides to even numbers, matched), mean colour difference 0.55–0.64/255 (worst 2.2), orientation correct for every irot. Two 10-bit 4:4:4 files fall back. Fuzzing: 20,000 corrupted/truncated HEICs from 30 seeds, no crash. Memory: tile planes come from kernel pages in a capped pool (malloc kept ~420 MB of freed large blocks resident) and a 160 MB budget bounds full-resolution planes in flight.

Warm scans of 1,532 HEICs (clones of the 766): main 55.9–56.6 s (28/s steady) → 28.3–28.5 s (56/s steady); peak footprint 0.9 → 1.2–1.3 GB. Scan results against main: same files, dates, content hashes and failures; dHash differs by 1–3 bits on most photos (max 8, the near-duplicate threshold) because any change of resampler does that (ImageIO's own 1536 vs 2048-then-shrunk thumbnails differ the same way; CG, vImage and the VideoToolbox scaler were tried, none closer to ImageIO); faces 1,450 → 1,440 (±1 face on 9 of 766 photos, borderline-small faces); tags Jaccard 0.96; CLIP cosine mean 0.9986, min 0.970. Not changed: Face clustering, Deep Analyze and thumbnails still decode HEIC through ImageIO.

## 2026-11-04 (late) — Real-world scans: careful text reads were the bottleneck; now parallel (about 2× main)

Correction to the entry below: its numbers came from scans started right after engine launch, before the accurate-OCR warm-up finishes, so careful text reads were silently skipped. In normal use the warm-up finishes while the app sits idle, and careful reads then dominate photo scans: `VNRecognizeTextRequest` serialises accurate reads inside one process (9.5 images/s at any concurrency on the M1 Pro; three processes ran 35/s together). Vision's Swift `RecognizeTextRequest` (macOS 15, revision 3, same as before) runs them in parallel (25/s at four standalone, ~10/s inside a scan where it shares the Neural Engine with Vision's classify/face pass). The accurate tier now uses it, four in flight (6 and 8 measured no faster); the fast tier stays on `VNRecognizeTextRequest`, whose Swift counterpart read about an eighth of the words on screenshots.

Warm scans (warm-up finished first; release engines, isolated catalogs, APFS-clone libraries on the internal SSD):

| Library | main | after #283 | now |
|---|---|---|---|
| 900 Sony ARWs (sports, 14% need a careful read) | 25.4 s (36/s) | 24.2 s | 12.4–14.0 s (75–77/s) |
| 1,173 JPEGs, 24–33 MP (8% careful) | 32.3 s (40/s) | 20.3 s | 15.7–16.4 s (76–80/s) |
| 400 iPhone HEICs, 12–24 MP | 18.6 s (25/s) | — | 16.3 s (25/s) |

Results: faces, tags, dates, hashes, failures and CLIP embeddings match main (RAW identical; JPEG as in the entry below). Stored OCR text: same files have text and the same handwriting flags; dictionary words −5% on RAW sports scenes (720 vs 759), −1% on JPEGs, +0.4% share on 60 screenshots (42 of 60 identical). Careful reads are worth keeping: on the sports RAWs they recovered sign text ("Liberty Bank", "IBEW LOCAL 649", "Prairie Farms", a phone number) where the fast read had garbage.

Where each format stops on this Mac (measured, not tunable from our code): camera JPEG decode at 1536 px tops out at ~123 files/s in the hardware JPEG decoder (identical at 8–28 threads; 768 px would reach 178 but loses small faces); iPhone HEIC decode at ~25–28 files/s in the HEVC decoder (every ImageIO path tried, any output size; embedded previews are 320–576 px); text-bearing photos at ~10 careful reads/s of Neural Engine time; RAW previews cost ~19.5 ms CPU inside Apple's RAW plugin. Without text, RAW reaches ~130–150/s. Ruled out: more workers (14–32), Vision requests on the GPU (45–107 vs 177/s on the Neural Engine), a shared CLIP/dHash downscale (−3.4 ms but changes dHash by up to 8 bits against existing catalogs), ImageIO's undocumented hardware-off key (no gain and not public API). The 140 files/s goal is not reachable on an M1 Pro for these libraries; it is plausible only for text-free RAW/JPEG under ~20 MP.

## 2026-11-04 — Mac scan: one decode per photo, more photos in flight, no face-model preload (cold-start numbers; see the entry above)

Owner asked to improve scan speed. Measured on the M1 Pro with release engines and isolated catalogs, scanning scratch copies of Adlon photos on the internal SSD (alternating runs, warm cache): 391 JPEGs (mostly 24–33 MP) 10.6–10.7 s on main → 4.2–4.6 s; 59 Sony ARWs 2.7–3.0 s → 1.0–1.1 s. Steady JPEG rate ~44 → ~110 files/s; engine CPU for the JPEG scan 46 → 25 s; first file after ~3 s → under 1 s. Three causes, found by profiling (`sample`) and isolating each stage:
1. **Every camera JPEG was decoded twice.** `decodeBoundedImage` first probed for an embedded preview with a 2048 px limit; for JPEGs ImageIO answered by scaling the full image to 2048 px, which the code rejected before decoding again at 1536 px (73 vs 26 ms CPU per photo standalone; it also doubled page faults). The probe now runs only for camera RAW files, which do carry large previews.
2. **Only 8 of the 14 workers ran at once.** The resource scheduler gives background work `activeProcessorCount − 2` whole-core units and each scan file took one, but a scan file waits on the hardware JPEG decoder, the Neural Engine and the GPU about half the time, so the CPU sat ~50% idle. A scan file now reserves half a unit; interactive work still goes first.
3. **Every scan built the SFace face-embedding session before the first file (~2 s)**, although the scan only records face boxes. Face clustering loads it when it runs; `ArcFaceService.modelVersion` now reads the installed model's digest without loading it, so Deep Analyze and Restructure naming still see confirmed people right after launch.

Results unchanged: comparing main and new catalogs, faces (414 and 33), dates, content hashes, failures and CLIP embeddings match (cosine ≥ 0.9994), tags match within run-to-run noise; 4 of 400 JPEGs between 1536 and 2048 px without an EXIF thumbnail now decode to 1536 like other JPEGs (small aesthetic-score change, 1 dHash). Ruled out by measurement: 18–24 workers (no gain over 14), decoding at the native size of slightly larger JPEGs. Not measured: the Adlon USB drive itself (earlier finding: large JPEG folders are bound by the drive at ~14 files/s), the 140 files/s target on a quiet machine, Windows/Linux (this is the Swift engine only). Tests: 738 Swift tests pass, with new ones for half-core admission and JPEG decode sizes.

## 2026-11-04 — Mac scan throughput measured (release engine, 391 Adlon JPEGs, isolated catalog)

Cold scan 28.7 files/s, warm 34.3 files/s, first file after 3–5 s, peak engine RSS ~1.65 GB (M1 Pro, 8 P + 2 E cores). Per-batch profile: decode 147 ms of a 188 ms per-file median, Vision 35 ms, CLIP 18 ms. Worker utilization is pinned at 0.56 because `ResourceScheduler` grants background tagging `activeProcessorCount − 2` = 8 CPU slots out of 14 workers; that reserve keeps the UI responsive and is deliberate, so it was left alone. Ruled out by measurement (scratchpad decode benches, 280 photos): ImageIO already decodes these JPEGs at a reduced DCT scale (a power-of-two-aligned target gained 3%); direct `CreateImageAtIndex` with a subsample factor is faster single-threaded but serialises on the hardware decoder (42 files/s at 10 workers vs 113 for the thumbnail path). Halving the decode target to 768 px raised throughput to 43.7 files/s but costs face detection on small faces, so 1536 stays. Remaining lever if more speed is wanted: cut per-file CPU contention (decode time doubles from 72 ms standalone to 147 ms beside Vision/CLIP). The 140 files/s goal in CLAUDE.md is not met for 24 MP JPEGs on this Mac. (9 "failed" files in the bench were `._` AppleDouble files renamed by the copy step, not engine failures.)

## 2026-11-03 (night) — Rust 1.98, edition 2024 and all Dependabot bumps

Owner asked to merge the Dependabot PRs and use the newest language versions. Six green bumps were merged directly (blake3, serde_json in the CLI, libc in the CLI and TUI, tokio, uuid). The rest needed code changes and land together on `deps/dependabot-rollup`: Rust toolchain 1.90 → 1.98 (sysinfo 0.40 requires 1.95) and edition 2021 → 2024 for the engine, CLI, TUI and GTK app; rusqlite 0.31 → 0.41, sysinfo 0.30 → 0.40, sha2 0.11, base64 0.23, kamadak-exif 0.6, windows 0.58 → 0.62, xunit 2.9.3, coverlet 10.1 (NuGet lockfiles regenerated with the .NET 8 SDK). Local results: engine clippy `-D warnings` clean and 1,103 tests pass; CLI 62, TUI 99 and GTK app 122 tests pass; IPC schema tests 60/60 in locked restore. Windows-only code (`cfg(windows)`) cannot compile on the Mac; Windows CI found the windows 0.62 API breaks (BOOLEAN → bool, PROPVARIANT/PROPERTYKEY moved, WinRT `get` → `join`, `CreateCompatibleDC(Option)`) and platform-only let-chain lints, all fixed against the crate sources. Reviewed egress and bootstrap digests refreshed after checking every diff adds no network code. The Intel macOS native-tools job now gets 100 minutes (LTO release builds overran 60). The Windows app moves to .NET 10 LTS (C# 14) in a stacked PR (#278).

## 2026-11-03 (night) — Deep feature audit: 65 of 65 Swift checks, 89 of 89 Rust checks, 10 bugs fixed

New `shared/scripts/e2e/feature_audit.py` drives the Swift engine through every command the mutate script does not cover, on a scratch copy of Adlon photos, videos and documents (never the drive), and checks the catalog and the files after each step: scan, incremental rescan, add/change/delete, missing root, Locations, exclusions and purge, pause/resume/cancel, catalog tags, events, Best Takes, chapters, People (reassign, merge, undo merge, "different people"), Describe file/folder/cancel, File Tools video and chapters, model controls and Chat actions. First run 50/61; final run 65/65. Two Opus agents ran in parallel: a Rust engine end-to-end run (`rust_e2e.py`, 89/89 incl. 3 by-design macOS refusals) and a SIGKILL crash-safety hunt (`crash_safety.py`, both engines; no original bytes lost in any experiment).

Fixed:
1. **Any library reached through a symlinked path (`/tmp`, `/var`, a symlinked folder) was half-broken on the Mac.** The scan root, `library_roots`, skip set, orphan sweep and exclusion needles used the standardized path (`/tmp/...`) while the walk stores realpath children (`/private/tmp/...`), and a symlinked root enumerated no files at all. Effects: every rescan reprocessed everything, Locations showed nothing, excluded folders were never pruned, purge deleted 0 rows. `ScanRootGuard.canonicalPath` (realpath) now keys all of them.
2. **Photo dates were the file's copy date, not when the photo was taken** (both engines). `created_at` (Moments, date search, "Taken on", Restructure date folders) came from the filesystem birth time; EXIF was read only for camera and GPS. Both engines now read `DateTimeOriginal` (then `DateTimeDigitized`) with its `OffsetTime*`, else the machine zone, rejecting pre-1990, future and placeholder values; a rescan replaces the stored date only when it came from EXIF. Verified on Adlon JPEGs: stored dates equal EXIF to the second. Existing catalogs pick this up on the next rescan of changed files or a full rescan.
3. **File Tools refused every iPhone/camera video** ("Subtitle, metadata and auxiliary tracks…"): phones add timed-metadata (`mebx`) tracks to nearly every clip. Metadata and timecode tracks are now allowed; the export uses `metadataItemFilter = .forSharing()`, and the output was checked to carry no location, make, model or content identifier.
4. **`revertMerge` was unimplemented on the Mac** (Undo after merging people did nothing). Ported from the Rust `apply_revert_merge`, idempotent, with a test.
5. **Chat "rescan <folder>" became a text search** (both engines); it now proposes a rescan of that folder. Corpus cases added.
6–9. From the crash-safety agent: trash journal written only at the end of a batch (now per file, throttled to ~4 writes/s past the first 64 files so large batches stay linear); restore dropped its journal before moving files back and a retry was unsafe; File Tools Undo skipped an export published just before a kill; a retried restructure undo failed; a file deleted after discovery got a ghost catalog row; Rust `trashFiles` killed mid-batch left files under hidden `.fileid-trash-<uuid>` names (startup now puts identity-verified, signed claims back, never over an occupied path).
10. From the Rust agent: the macOS CLI/TUI marked every video failed when FileID's FFmpeg runtime was absent (now catalogued without a frame and backfilled later); Tools preview accepted photos that execute then refused (32 MP / embedded profile checks moved into preview).

11. Chat (both engines): "what formats do I have?" / "which file extensions are in my library" now answer with counts per extension (new `formats` measure) instead of a text search, and "how much space does my library use?" totals the whole library; "my", "library" and similar words no longer leak into the leftover search text (so "show my PNGs" no longer searched PNGs for "my").

Audit-script corrections (not engine bugs): on macOS the app writes Finder tags itself and the engine's `applyTags` records catalog tags; `generateVideoThumbnail` is answered with the in-app pointer by design. Egress digests refreshed for `VideoConversionWorker.swift` and `server.rs` (diffs checked: no network code). Gates: Swift 513 + 163 + 48 tests, Rust clippy `-D warnings` and 1,103 tests, egress, supply-chain and catalog-schema gates pass. Note: a shell-level `ORT_DYLIB_PATH` (here a pip ONNX Runtime) overrides the Rust engine's runtime on macOS; ORT telemetry is already disabled via `with_telemetry(false)`, but that build aborts at shutdown.

## 2026-11-03 (late) — End-to-end check of every file-changing feature (20 of 20 pass)

New `shared/scripts/e2e/mutate_files.py` (+ `drive.py`) scans a scratch copy of 32 Adlon photos with two planted byte-identical duplicates (never the drive itself) and checks the files on disk after each step: Chat's "move my duplicate files to the trash" proposes exactly the 2 copies and keeps the originals; Trash moves exactly those and Restore puts them back (library byte-identical by SHA-256); Restructure plans 16 moves, applies 6, undoes them, leaves no empty folders and the library is byte-identical again; Rename changes the name, refuses `../escape.jpg` ("Invalid filename") and renames back; File Tools previews, exports two resized JPEGs (533x800 for a 800 px limit) without touching the originals, lists them in history and undo moves them to internal recovery; final library identical to the start. Contract notes found along the way (not bugs): File Tools Export and Undo both need the preview's `operationID`, and Undo also needs the destination; "find duplicates" is answered as a question, the Trash action comes from "move duplicates to trash". Run it with `FILEID_E2E_DIR=<scratch> python3 shared/scripts/e2e/mutate_files.py` against a scratch library only: it moves files and puts them back.

## 2026-11-03 (late) — Chat: waking the model, plain-answer retry, overview questions

Reported by the owner: Chat "doesn't seem to work". Reproduced on the 11k-file Adlon catalog: with the model installed on disk but not loaded (the normal state after launch or an idle park), every Chat question with "Summarize with local AI" on returned only a file list plus "Load a local AI model for a written answer", because Chat required the model to be already resident. Fixes in the Mac engine: (1) Chat now loads the user's chosen model when it is installed (never downloads) and nothing else is running (no Describe or video job, so the resident model is never swapped mid-batch), telling the user "Waking Qwen3-VL 4B ... the first time takes a few seconds" (3-10 s measured); a failed wake says so; (2) when a model answers with only an `<actions>` block and no prose (seen with Qwen3-VL 4B on "which documents mention a schedule"), Chat asks again without the action instructions, so the user gets words instead of the bare match count (actions stay gated by the user's own words); (3) "how many of each file type", "break down my files by type", "what file types do I have" and "tell me about my Adlon library" now return the library overview in both engines instead of a text search for "each type" / "Adlon library" ("library of dogs" and "describe my photo collection" remain searches). Measured with Qwen3-VL 4B after the change: "which documents mention a schedule" gives a written answer naming five matching files, "tell me about my Adlon library" gives the 11,347-file overview, "do I have any photos of a car" answers with a count. Answer quality is the model's: the 2B model mostly restates the match count or pastes snippets; 4B is the recommended Chat model. Not yet: the Windows/Linux engines cannot run a chat model at all (the Rust engine's Chat is retrieval-only); wake is Mac-only.

## 2026-11-03 (late) — Photo Describe speed on Qwen3-VL 2B (perf agent, not merged)

On 20 Adlon JPEGs with the release engine, generation was ~68% of per-photo time (prompt ~27%: 142 prompt tokens incl. ~126 image tokens, ~380 ms). The sections reply on 2B ran 108 tokens per photo (5 sentences, despite the one-sentence rule), looped in 6 of 20 photos, left TAGS out in 6 (second image pass) and needed 7 filename retries. The one-line compact reply on 2B: 74 tokens, 3 sentences, no loops, tags on every photo, 3 retries. Three back-to-back pairs: 2.10 -> 1.42, 2.30 -> 1.48, 2.76 -> 1.56 s/file (load 170-240), and on the final binary at load 5-8: 1.93 -> 1.27, 2.00 -> 1.28, 1.97 -> 1.33 s/file. Compact is now the 2B default (`DeepAnalyze.replyFormat(model:)`); every other model keeps sections because Qwen3-VL 4B already writes one ~27-word sentence in sections form and breaks the compact line into labelled lines (descriptions of 12 words, one reply that was only a filename, 10 retries, 5 tag passes, no speed gain). `FILEID_VLM_FORMAT` still forces either format. Not adopted: 384 px images (12-17% faster but invented jersey text "Cubans", an action "holding a camera" and a brand); prompt-lookup decoding (3% of drafted tokens accepted, 2x slower); a lower caption cap (no reply came within 150 tokens of 320).

## 2026-11-03 (late) — Opus bug hunt, Swift engine: five fixes, plus the same wipe bug in the Rust engine

"Erase Everything" (`wipeLibrary`) never worked on the Mac for any library that had a CLIP embedding: `PRAGMA foreign_keys=OFF` ran inside the write transaction where SQLite ignores it, so deleting `catalog_vector_state` failed with FOREIGN KEY and nothing was wiped; after fixing that, `delete-all` on FTS tables that store their own content failed too; and the wipe emptied `catalog_vector_state`, which the vector triggers need. Reproduced on a copy of the 11,368-file Adlon catalog: the old engine replied `ok:false` with the FOREIGN KEY error and kept all rows; the fixed engine wiped 11,368 files and 7,936 embeddings. The lead found and fixed the same third flaw in the Rust engine (`db::wipe_all` succeeded but deleted the three `catalog_vector_state` rows, so a library re-scanned after a wipe on Windows/Linux would never record new embeddings): verified on a catalog copy (3 rows before, 0 after) and with a regression test that fails without the fix. Other fixes: Describe stripped every year from proposed names because `trustedYears` selected a column that does not exist (the error was swallowed); a Cancel sent with no model install running made the next install cancel itself, and two concurrent installs could not both be cancelled; cancelling a chat summary that ran between Describe files also stopped the user's whole Describe batch. UNVERIFIED and unchanged: Swift `wipeLibrary` does not cancel or wait for a running job (Rust does); cancelling Describe while a chat summary runs kills the chat answer and the closing `clearCancel()` can erase the Describe cancel; `DBWriter.insertOne`'s comment says one file's failure rolls back only that file but a throw drops the whole batch; `library_roots.last_status` stays `running` after a crash (nothing reads it).

## 2026-11-03 (late) — Opus bug hunt, Mac app and GTK app: seven fixes

Found by reading the code (nobody could see the UI): (1) if the Mac engine crashed mid-scan, the last progress stayed "tagging", so the sidebar showed Pause/Stop against an idle engine and hid "Scan again" and ⌘R; a running scan now settles to failed with its counters kept. (2) Chat folder-layout cards (suggest/apply/undo) waited forever when the engine answered with only an error or crashed; they now stop and show plain text. (3) File Tools stayed disabled until relaunch if the engine restarted during preview/export/undo/history; the session now releases requests sent under a dead engine. (4) Linux treated the busy reply `deep_analyze_already_running` as a finished run, so the sidebar showed Describe idle during a run; (5) Linux ended the Describe run's display on any error, including mid-run `vlm_server_payload_rejected`; (6) Linux ended a running Organize plan/apply on an error from an unrelated page and showed the internal error kind; (7) about a dozen Linux icon-only buttons had tooltips but no accessible name. New tests: Mac `EngineResetRecoveryTests` (5), Linux logic tests. Not verified with a screen reader or on screen. UNVERIFIED and unchanged: CatalogWorkbench's single `pendingID` drops an in-flight search when the automatic detail request fires; CatalogWorkbench/TakeWorkbench never clear `pendingID` after an engine reset; `TakeRequests.bulkResult` matches by action prefix, so a Cleanup trash finishing at the same time could be credited to Best Takes; Linux `EngineClient::send` writes on the GTK main thread with no timeout; Linux `drain_engine_stdout` reports Failed but never Exited on a read error, so the engine is not respawned; `ProcessingControl` is unused.

## 2026-11-03 (late) — Opus bug hunt, Rust engine: three Windows-path Chat bugs

Chat's folder handling in the shared Rust engine was copied from macOS and only understood `/`. On Windows (backslash paths) every folder question ("how many photos in Downloads", "largest files in C:\\Users\\a\\Downloads") found nothing, and the same filter scopes the Chat actions for duplicates-to-Trash, describe, export and rename; named folders ("organize my Trip folder") were never found; and a typed root like `D:\` was trimmed to `D:`, which Windows treats as "the current folder on drive D", so Chat answered "I couldn't find that folder". Each has a failing-first test (`folder_filters_match_windows_separators`, `named_folders_resolve_in_windows_catalogs`). Found by an Opus agent reading the code; nothing could be run on Windows here. Checked and found sound: HTML-to-text slicing, the Chat parser, FTS escaping, `format!` SQL (constants and bound values only), bounded reads, the accent table (all 230 entries against Python's `unicodedata`), near-duplicate grouping parity, cancel/active flags. UNVERIFIED and unchanged: undoing a deleted event re-inserts its file links without checking the files still exist, and `local_unix_seconds_to_year` clamps nanoseconds for negative fractional timestamps (year tag could be off within a second of New Year before 1970).

## 2026-11-03 (late) — Locations: first slice (IPC 1.18, Mac Settings card)

New read-only `listRoots` command and `rootsList` event (schema 1.18.0) in the schema, the Swift and Rust engines, and the Swift DTOs; each location reports id, path, display name, kind (internal/external/network), enabled, online, file count, total bytes, last scan time and status. "Online" means the folder exists and is not empty, so an unplugged drive's leftover mount folder reads offline while its catalog rows are kept. File counts use a half-open path range (`root/` to `root0`, `\` to `]` on Windows paths), so `/Camera` never counts `/Camera2` or `/Cameras`. macOS Settings gains a Locations card under Appearance: name, OFFLINE pill (warning amber `#E0A340`, as DESIGN_V3.md specifies), "N files · size · scanned X ago", path, and a Rescan button that reuses `startScan` and is disabled while offline. Tests: Rust 1090, Swift 163 + 43 + 490. Not yet done: C# DTOs for the two new messages, the Library OFFLINE tile badge, add/remove location commands, the sidebar Locations list and an "All locations" scope, the WinUI and GTK pages, and a screenshot check of the card (no screen access this session).

## 2026-11-03 (late) — Moments captioning speed (perf agent, reviewed and merged)

Generation was ~92% of per-scene time on the 940 s Adlon video (168 generated tokens per scene on average, only 129 prompt tokens, 31 ms per token); 15 of 80 scenes ran to the 320-token cap by repeating a sentence or digit run (about a third of total time). Changes: scene captions use a plain 2-3 sentence prompt (at most 60 words, 128-token cap, no filename/tags lines, no tag pass; `FILEID_VLM_SCENE_MAX_TOKENS`); the greedy decoder stops when a block of 16-128 tokens repeats back to back and cuts the reply at its last full sentence (`FILEID_VLM_LOOP_GUARD=0` disables); `analyzeSequence` now decodes greedily at temperature 0 with the loop guard and a stop when the JSON object closes, so moment output is deterministic. Agent measurements in four back-to-back pairs under extreme shared load: 6.9 -> 3.9, 15.6 -> 5.6 and 10.7 -> 4.3 s/scene (one pair invalid because of a load spike); generated tokens per scene 183 -> 105 (43% fewer), none at the cap.

**Independent check on a quiet machine (lead, load 4.5):** the same 940 s video took 254.9 s (49 scenes captioned, 5.2 s/scene) against the earlier 465.1 s (80 scenes, 5.8 s/scene, load 4.7). That is about 10% faster per scene, not 40%, and the totals are not comparable: the scene count changed from 80 to 49 because CLIP was installed between the two runs and scene selection uses image embeddings. Stored captions averaged 483 characters (107-639) against 649 (291-1610), and the job now completes (earlier it was interrupted by the speech-permission abort). The agent's 40% claim comes from back-to-back pairs on identical scenes under heavy load; a clean A/B on one catalog with one CLIP state is still outstanding.

**Quality trade-off (owner decision):** scene captions are shorter (~470 vs ~680 characters) and only 46% of the old captions' 5+ letter words recur, partly because the old ones contained digit-run junk. Less detail per frame means slightly lower full-text-search recall inside videos; clean screen titles and no more `"1000000..."` runs. The 2B model's quoted UI text stays only partly trustworthy. To restore the long form, pass `sceneCaption: false` in the pooled scene path. Not fixed: short-period loops such as "- 11 - 11 -" still run to the cap; the legacy non-pool `analyzeMoments` path still spawns a helper per 4 s window; photo Describe still uses the verbose sections prompt (the main cost behind 2.6-4.4 s per file); the moments prompt echoes its template into chapter titles; dropping the per-file `MLX.GPU.clearCache()` showed no gain (4.2 vs 4.3-4.6 s), so it stays.

## 2026-11-03 (late) — Rust engine performance (perf agent, reviewed and merged)

Dominant scan cost in the shared Rust engine was the decode memory budget, not CLIP: a JPEG over 16 MB is not pre-read, so it reserved the whole 768 MB predecode budget and decoded alone (the 33 MP Sony JPEGs here are 17-25 MB, so every one did; the scan used about 2 of 10 cores). A sequential JPEG that the DCT-scaled decoder shrinks now reserves 9 bytes per pixel of its reduced frame, read from the header (mmap, the same pattern the engine already uses for RAW previews and thumbnails). 150 JPEGs of 7008x4672 with full CLIP: base 101.8 / 118.1 / 77.1 s versus candidate 20.4 / 23.2 / 25.8 s in three back-to-back pairs under load 33-190 (3.0-5.8x in every pair); paths, content hashes, 750 tags and CLIP embeddings identical (min cosine 1.0). Peak RSS rises 0.8-1.1 GB to 1.8-2.0 GB because the budget is now actually used. CLIP is the new ceiling (batches average ~4 files, ~1.3 s per file): ONNX CPU thread tuning is the next lever, untested. Chat's BGE document similarity keeps a resident matrix (up to 50,000 rows, ~77 MB) invalidated by `PRAGMA data_version`; 30k x 384 synthetic: 54 ms scan versus 15 ms cached warm. Not exercised end to end because BGE is not installed here. Progressive JPEGs keep the old exclusive reservation; a scaled decode that falls back to a full decode can briefly exceed its reservation for that one file.

## 2026-11-03 (late) — Catalog performance at 120,000 files (perf agent, reviewed and merged)

Chat folder aggregation ("which folder has the most files", "what is in my library") went from 324 ms to 20 ms on a synthetic 120k-file catalog (catalog v30: expression index `catalog_files_dir`); Best Takes candidate discovery no longer scales quadratically (correlated `NOT EXISTS` on two unindexed tables became uncorrelated `NOT IN`; both columns are NOT NULL primary-key members, so results are identical): 108 s to 15.5 s on a debug engine, 0.85 s on release. On the real 11k-file Adlon catalog v30 applied on open and the folder answers take 9-17 ms. Folder labels that still collided after adding the parent ("Videos/Downloads" twice) now widen one folder at a time until unique. Not fixed (modest at 120k): "not described yet" 76 ms, duplicate extras 60 ms, common-word FTS 65 ms, ~0.6 s of Swift grouping in takes.

## 2026-11-03 (late) — Cold-start scan stall fixed (accurate-OCR warmup)

On a freshly launched engine the first scan could sit for 25-115 s before doing any work: the Vision accurate-OCR compile (`AccurateOCRWarmup`, started at engine launch "off the scan path") shares the Neural Engine with the scan's own model loads. Measured on the Adlon Audio folder (323 audio files, no Vision work at all): 115 s with the warmup, 3.2 s with `FILEID_OCR_WARMUP=0`. The warmup now starts after a 3 s idle delay and keeps waiting while a scan is queued or running (`startWhenIdle`); a scan that begins first keeps its fast OCR reads, as the original comment already promised. After the change: cold Audio scans 6.1 s and 2.9 s; the baseball folder (721 photos) 41 s at load average ~100 (was 138 s and 97 s), with identical stored text detection (168 files, 168 OCR rows). With the engine left idle the warmup still runs (262 s while the machine was saturated). `FILEID_OCR_WARMUP=0` stays as a debug switch. The scan-stall agent's other suggestions (parallel CLIP/ArcFace pre-warms, avoiding the second full read for the content hash) were not tested.

## 2026-11-03 (later) — Rerun with CLIP and SFace installed; UI token audit

CLIP ViT-B/32 (image + text + BPE) and SFace were installed from the pinned, sha256-verified manifest URLs into `~/Library/Application Support/FileID/Models` (about 650 MB, all permissive licences). Rescans of the Adlon folders: baseball 721 files in 97 s with 721 CLIP embeddings, 439 faces; Audio + Jeff 11,368 files in two registered locations with 7,936 CLIP embeddings, 4,537 faces and 66,101 tags.

Verified on that data: semantic and hybrid search with real CLIP text vectors return sensible photos ("a bell tower" -> DSC00519, "a silver SUV with its trunk open" -> DSC00491/493, which Describe independently captioned as SUV tailgate photos); seed similarity returns the neighbouring shots; Best Takes now groups by CLIP + capture time (38 groups, up to 34 shots, vs 63 pHash-only groups; the model-free fallback is still used when vectors are missing); face clustering found 21 people among 316 faces in 18 s; People rename, chat-by-name ("114 photos of Kyle"), merge (114 + 51 = 165) and mark-unknown all behave; duplicate detection answers "none" and a SHA-256 of the real same-size files confirms there are none.

Shared Rust engine on the same folder: all 721 files scanned (207 s while competing with the Swift scan) but no tags/CLIP/faces. Cause is layout, not a bug: the Rust engine expects `mobileclip/mobileclip_s2_image.onnx`, `sface/...`, `yunet/...` and `.sentinels/*.installed`, while the Mac app installs a flat layout. With symlinks into the engine layout, 8 test photos gave 8 CLIP embeddings and 40 tags. Faces on the Rust engine also need YuNet, which is not installed. macOS has no OCR in the Rust engine (Windows.Media.Ocr only).

UI: the debug app was assembled, signed ad hoc and launched on an isolated catalog copy; the app and its engine ran with the catalog open and no crash report, but macOS denied Accessibility to `osascript` and Screen Recording to `screencapture`, so no screen was seen or driven. Token audit across `Theme.swift`, `Theme.xaml` and `theme.rs`: the four brand colours, the spring constants (0.35-0.4 response, 0.78-0.8 damping) and the shared neutrals are present in all three; Windows also defines hover/pressed golds (`#FFD633`, `#E6B800`), lava-lamp gradients and a tag-chip gold (`#FFCD3C`) that macOS does not, all intentional and commented. Pixel identity between three native toolkits is not verifiable without screenshots from each host.

## 2026-11-03 — Adlon drive runs (isolated catalogs, read-only source) and what they found

Every run used a throwaway catalog via `FILEID_DATABASE_PATH`; the Adlon drive was only read. Catalog 1 = `Camera/Kyle Baseball Game 9-19-26` (721 files: 382 ARW + 339 JPG, 25 GB). Catalog 2 = `File Cabinet/Audio` + `File Cabinet/Jeff` (11,347 files, 75.9 GB, two registered roots). Scan speed: 721 files in 138 s (~5 files/s, RAW previews + Vision, no CLIP/RAM++ installed); 11,045 mixed files in 543 s (~20 files/s).

Found and fixed: Best Takes found 0 groups in 721 photos because grouping needed CLIP vectors, which this Mac does not have installed (now groups on capture time + pHash when vectors are missing: 63 groups, 24-shot burst scored in 3.3 s); `.wma` (123 files) and other audio/RAW/video formats the Rust engine knew were skipped by the Mac; Chat could not answer "what is in my library", "which folder has the most files" or "how many RAW photos" (now answered from totals/extension filters on both engines; same-named folders are told apart by parent); hybrid search without a vector returned an opaque error; a second chat send during a summary returned "catalog request is invalid"; a chat question during a Describe batch waited for the entire batch (65 s measured; now answered between files, 17 s).

Describe with Qwen3-VL 2B on 12 Adlon photos: 4.35 s/file steady (library decoder 2.6 s/file on 4 photos, likely a warm-cache effect, not a regression: the A/B is unmeasured on a quiet machine, load average 7-14 throughout). Descriptions read normally.

Moments (sampled mode, Qwen3-VL 2B) on a 940 s Adlon training video: 80 scenes captioned in 465 s (about 2x realtime under load average ~5), 80 time-stamped passages written, and keyword searches return `sampledFrame` hits carrying the second to seek to (e.g. 22 s, 69 s, 71 s). A common single word ("interface") returns 100 library-wide hits with no moment times because the 100-hit cap fills with documents first; a specific phrase surfaces the moments. A bare engine that finishes a timeline asks macOS for Speech Recognition permission and aborts (TCC) because it has no usage string; the app and engine Info.plists both carry `NSSpeechRecognitionUsageDescription`, so shipped builds are fine, and headless runs should set `FILEID_TIMELINE_SPEECH=0`. After that crash the orphaned job restarts as `paused`, as intended.

Not exercised and why: face clustering (SFace model not installed), CLIP/hybrid search, RAM++ tags (models not installed), Restructure apply, trash/restore, File Tools exports (all mutate the source; the drive is read-only by instruction). The Restructure plan call returned 0 moves for the baseball folder. Fresh scans print "Deep Analyze unavailable: mlx.metallib missing" until the metallib is copied beside the engine (done locally; `scripts/ensure_mlx_metallib.sh` built it in 4.4 min).

## 2026-11-03 — Convergence into one branch, merge fixes, first backlog items

All ten `agent/*` branches and `integrate/owner-review` were merged with `main` into `converge/all` (PR #274). Chat control and Best Takes both claimed catalog v27 / IPC 1.17; resolved as v27 = chat retrieval, v28 = take quality. Fixed after the merge: Swift type-checker timeouts (`ChatActions.valid`, `TakeScoring.Luma`) and a shadowed `plan()` in `ChatService`; stale migration/favorites counts in Rust and Swift tests (28 migrations, 9 favorites); `tokio` 1.54.1 to clear the cargo-deny `AsyncFd` advisory.

New: Mac orphan sweep is skipped when the scan root is missing, empty or an unmounted `/Volumes` mount point (`ScanRootGuard`); csv/tsv/log/markdown/text/json/yaml/yml/toml/xml are indexed as documents on both engines; the Mac size cap no longer drops large video/audio; Chat sends the last four turns to the model on both engines.

Later the same day: catalog v29 `library_roots` (scans register and stamp their root on both engines); `capturedFrom`/`capturedTo` search window (schema, Swift, Rust, C#, Linux request literal); Rust chat retrieval on a read-only connection; a queued chat summary no longer blocks Describe on macOS; clearer Chat wait/loading messages; macOS stores up to 32k characters of document text (BGE input unchanged); html/htm indexed on both engines; egress digests refreshed with the owner's go-ahead.

Linux: Best Takes page added to the GTK app (Analyze area, Ctrl+6, as on macOS): engine-suggested groups, model-free scoring, compare panes, filmstrip, keep/keep all/skip/move to Trash with Undo; review rules live in `tabs/takes_model.rs` (8 tests). The AI goal panel is omitted because the shared engine reports goal ranking as unavailable. Compiles, 120 app tests pass; not yet looked at on a real display. Windows: same page on branch `windows/best-takes` (PR #275), written without a .NET SDK, so CI is its first compile.

Verified: Rust engine 1076 tests; Swift suites 163 + 41 + 463 pass. Not verified: .NET build, Windows/Linux CI, on-device behavior. The runtime egress gate still lists changed reviewed digests (EngineClient.swift, RamPlusService.swift, DeepAnalyze.swift, linux engine_client.rs, DocText.swift, doc_extract.rs); none of the diffs adds a network call, but the digests need an owner-approved refresh.

## 2026-10-21 — Chat answers at 100k files and controls FileID (IPC v1.17, catalog v27)

Both engines now parse requests deterministically into proposed actions (17 kinds, each mapped to an existing command or page), answer counts/sizes/dates/folders/people/duplicates/"not described yet" from fixed SQL templates, and fuse lexical, CLIP (HNSW) and BGE evidence with the same RRF weights. Destructive kinds carry a fixed confirmation flag, enforced by both engines and the client; retrieved file text never reaches the parser, and model proposals must be backed by the user's own words. macOS renders action cards with counts, examples, the undo story, progress and Undo; Chat's trash reuses Cleanup's byte-verified path. Catalog v27 adds a tag vocabulary table and covering indexes.

Measured time to first evidence over IPC on a synthetic 100,000-file library (`make_synthetic_library.py` + `benchmark_chat.py`, release builds, 110 sends each, M1 Pro at load average ~20–30 from other work): Rust p50 45 ms / p95 132 ms / max 175 ms; Swift p50 59 ms / p95 147 ms / max 190 ms. The slowest family is whole-library duplicates and "not described yet" (p95 175/190 ms). The Rust engine before this change: p50 4.7 s / p95 15.5 s. Both engines give identical answers. Not measured: semantic lists with CLIP/BGE installed, a real library, the cards on screen.

Verified: Rust engine strict Clippy and 1,064 tests; CLI 62, TUI 99, GTK 112 tests; Swift 645 tests pass except the process-level scan-cancellation test, which fails the same way with an engine built before this work (and is disabled on CI); conformance 28 pass / 0 fail / 0 stale on each engine plus 6/6 cross-engine. C# DTOs were not built (no .NET on this Mac).

## 2026-10-21 — Best Takes without setup (agent/best-takes)

After a scan, Best Takes lists "Possible groups" by itself: photo bursts and repeated clips found from capture time, CLIP and pHash with looser "tries of the same shot" thresholds, a RAW and its JPEG counted as one try, ranked by size and recency. Each group opens on a side-by-side compare (the best try against the focused one, Z zooms to the face), a filmstrip with the recommendation starred, short reasons ("Sharpest face", "Eyes closed", "Motion blur", "Subject fills the frame"), Space to mark keep, and one primary action, "Keep the best, move the other N to Trash", with a confirmation and Undo. Keep all and Skip group are remembered. An optional goal ("Kyle gets a hit") ranks the whole group in one pass of the loaded description model on a numbered contact sheet. Manual groups with a goal still work.

Scores need no model: subject sharpness (sharpest cells, or the face), motion blur, exposure and clipping, faces visible, eyes closed, face or person at the edge, subject size and who is in the shot; clips add steadiness and the moment of most action. The shared Rust engine has the same grouping, scoring, reasons and choices (faces from YuNet when installed; eyes not judged yet). IPC 1.17; migration v28 (v27 left for the chat work). The macOS engine now journals Trash moves with a snapshot of each file's catalog rows and implements `restoreFromTrash`.

Measured on the owner's baseball shoot (300 files: 150 ARW + 150 JPG, scanned with an isolated database, release engine, machine load average 15–30 from other agents): suggested groups in 34–78 ms (24 groups, 125 tries); scoring every group 20–38 s cold (≈ 0.16–0.3 s per try), 0.23 s for all groups from the cache. Before: the manual "Find related" needed a search first and returned 62 overlapping groups (RAW and JPEG as separate members, up to 38 files spanning 20 minutes) with no photo scoring. Blinded check of 20 groups (contact sheets labelled by capture order, my pick and acceptable set written down before reading the engine's pick): the recommendation matched my first choice in 10/20 and was a try I'd accept in 17/20 (9/20 and 15/20 before person framing was added). Misses: one pitch burst (needs the pitch-release moment, i.e. a goal), one leadoff stance where I preferred the tighter frame, one walk-in where I preferred more players together.

Verified: Swift engine/app build; Swift suite 442 + 163 + 41 tests pass except the process-level scan-cancellation test, which fails the same way with the pre-change release engine on this loaded machine; Rust strict Clippy and 1,062 tests; Linux app strict Clippy; conformance 26 pass / 1 known / 6 skip on both engines, including the new `takes-score-sharp-try-and-reasons`. Not verified: the WinUI/C# DTO build (no dotnet here), the page on screen with keyboard and VoiceOver, video groups on real repeated clips (the corpus clips are different scenes and correctly form no group).

## 2026-10-20 — Audit fixes, every macOS page on v3, GTK and WinUI v3 shells

A four-way audit (macOS defects; shared-engine, GTK and WinUI parity) had every finding re-checked by a second reviewer trying to refute it; 57 of 62 held.

macOS: the NSCollectionView grid refreshes tiles whose rows or tags change under the same IDs (stale names and Reveal targets after undo/rename), opens a preview only when both clicks of a double-click land on the same tile (the Selected pane's reflow moved tiles between clicks), has its own keyboard cursor in select mode, shows smart names in gold with the text glyph, and resolves layer colours for Increase Contrast and the window's backing scale. Refreshes keep loaded pages (up to 3,000) instead of returning to 300. Restructure no longer strips the respect stage's own loose-event and format-correction moves (a new plan-level test: 5 DCIM photos into their dated event and 3 misfiled ARWs into RAWs all survive), and the library root is never an Anchor. Chat matches plural words to singular tags. Every remaining page is on v3: Search & Moments with Examined/Chapters/Speech tracks and a click-to-seek playhead, Chat with a Sources pane, Best Takes, File Tools, and Restructure's Preview · Review · Move step cells; all design-system controls take keyboard focus with a gold ring, have 28 pt targets and honour Reduce Motion. Benchmark peak memory is now decimal GB (the 2026-10-15 figures were GiB: 1.1 → 1.2 GB and 3.6 → 3.9 GB).

GTK: v3 shell (title bar, area sidebar with spring pill, scan card, page headers, corner scale, bundled fonts, high contrast) plus 16 audit fixes, including a respawn loop that never gave up, thumbnail work that starved visible tiles, a Selected pane, and decimal sizes. WinUI: v3 shell with the workbenches as pages, CI green. The measured layout for porting the pages is in `DESIGN_V3_PORT.md`.

Verified: Swift suite 619 tests (174 shared, 46 app, 399 engine); GTK strict Clippy, 95 tests; WinUI build, tests and format on CI. Not verified on screen: populated Moments/Takes/Tools/Restructure states, keyboard and VoiceOver by hand, the GTK and WinUI shells on their hosts.

## 2026-10-15 (evening) — Library at scale, Restructure that respects folders, in-app playback, cross-platform engine

Owner feedback drove this pass: scrolling was slow, the grid only ever showed the first 200 files, Restructure "sucks", videos opened in QuickTime, window buttons sat off-centre, and the engine and UI performance work had to reach Windows and Linux.

macOS:
- Library: pages the whole library as you scroll (verified 3,447 of 3,447 on Adlon); the grid is an NSCollectionView with reused cells, Core Animation text and one hover tracker. Flinging through every file: main thread 86% → 53% busy, memory 1.6 GB → 318 MB. Reads go through a pool of six read-only SQLite connections instead of one serial queue.
- Title bar: window buttons vertically centred in the 48 pt bar, search centred, Browse/Analyze/Act moved into the sidebar. Preview sheet rebuilt: sharp ImageIO decode (Quick Look queued behind thumbnails and gave 640 px), cleaner toolbar and info panel, videos and audio play in place with AVKit; Chat, Moments and Best Takes play in their own players.
- Restructure: a respect-your-organization stage. On Adlon/Camera the old plan moved 2,966 files (2,703 "sure") across events and formats into folders like "Dsc01548 Sunglasses"; now 0 moves, 28 folders kept. Planning took over 10 minutes (n² scalar kNN) and now takes ~19 s via one Accelerate matrix multiply.
- AI memory: idle models are parked after 5 minutes (3.1 GB → ~107 MB) and reload on next use; MLX buffer cache capped; benchmark measures real process footprint. Accessibility: spoken names for icon buttons, Increase Contrast, Reduce Transparency.
- Scan: CLIP and hashing overlap Vision; Vision warmed once; RAW previews used at native size. 382 warm Adlon RAWs: 55–56 files/s.

Shared Rust engine (Windows, Linux, CLI, TUI): the same Restructure stage (`restructure_respect.rs`) and embedded-preview RAW decoding (`raw_preview.rs`; real Sony ARW full 7008×4672 preview in 72–92 ms, previously undecodable on Linux). Linux GTK Library pages past its 1,000 cap, reloads in one splice and decodes thumbnails on a small pool instead of a thread per tile. Windows WinUI Library pages past 200 and keeps loaded pages through live-scan refreshes (CI-verified only; no .NET SDK on the Mac).

Verified: macOS Swift suite 609 tests pass; Rust engine strict Clippy clean, restructure and RAW tests pass (18 host-memory admission tests fail on this Mac depending on free memory, unchanged by this work); GTK Clippy clean, 54 tests pass; egress gate passes.

## 2026-10-15 — Rounder, calmer macOS shell; MLX benchmark; model gap research

Design follow-up from owner feedback (simpler like the old UI, rounder, more readable, faster motion; cosmic-studio as reference). Corners are back as a small continuous radius scale (4/6/8/10) on cards, buttons, chips, segmented bars, selection rings and toggles; strokes follow their clip radius. UI text is Archivo with tabular digits; mono stays for paths and filenames. The sidebar is one list grouped Browse / Analyze / Act with 32 pt rows and quiet badges, ending in a compact scan card (step indicator, collapsible counters). Springs are faster and better damped; the lava renders at 30 fps without a per-frame blur. Pages were checked by background window captures on the Adlon library: Cleanup's headline no longer reads "0.0 MB reclaimable", Settings cards share one header style, and the Library kind filter no longer uses mono.

macOS now implements `benchmarkModel`/`cancelBenchmark`: cold load, two greedy runs of fixed text, rename, image and colour-probe prompts, medians of MLX prefill/decode speed, seconds per image on a synthetic test card, peak MLX memory, JSON validity and a hardware fingerprint. Results persist per model for this Mac and come back through `listModels`; the model browser shows a "Speed on this Mac" panel with progress and Cancel, and list rows show decode speed once measured. Only installed models can be benchmarked and nothing is downloaded. Over real IPC an uninstalled model is rejected with a clear message. No MLX model is installed on this Mac, so a full measured run still needs the owner to install one.

Researched widely used local models missing from the catalog (MODELS.md): Granite-Docling, Florence-2 and SigLIP 2 are shortlisted; Kimi-VL, GLM-4.1V, Phi-4-multimodal, Pixtral and DeepSeek-OCR are candidates; Ovis2.5 and Molmo 2 are on hold; Moondream 3.x and LFM2-VL are excluded on license.

Library now follows the v3 selection model while keeping the old preview: a single click selects a tile and opens a 300 pt Selected pane (16:10 preview, name and folder, kind/captured/size/camera/people, caption, tags, Open preview, Similar, Finder, Open); a double-click or "Open preview" opens the full preview sheet as before. Tiles expose a default accessibility action and a named "Open preview" action. File sizes everywhere use Finder's decimal units (a tile said 87.2 MB while the pane said 91.4 MB for the same file). Model loading now checks free memory after the download instead of before, so a briefly busy Mac can still fetch a model and loads it once memory frees up.

First real MLX benchmarks on the 16 GB M1 Pro (owner approved the downloads). They exposed three engine-killing bugs, all fixed: FileID's Qwen3-VL weight adapter did not forward the per-token generation call, so every Qwen3-VL 4B/8B generation hit an upstream `fatalError` and took the engine down; the Idefics3 processor in the pinned mlx-swift-lm fixes 384 px tiles while SmolVLM 256M/500M need 512 px (those two entries are now filtered out of the Mac catalog); and Deep Analyze forced a 448 px image size on every model, which fixed-tile architectures cannot take (now skipped for Idefics3/SmolVLM). Free-memory admission counted only free+inactive pages (3.5 GB here while macOS reported 50% free) and refused even a 0.8B model; it now uses the kernel's availability level with the same safety floor, and checks memory after a download rather than before.

| Model | Load | Prefill | Decode | Per image | Peak | JSON | Probe |
|---|---|---|---|---|---|---|---|
| Qwen3.5 0.8B 4-bit | 3.1 s | 611 tok/s | 45 tok/s | 3.5 s | 1.1 GB | 100% | 100% |
| Qwen3-VL 4B 4-bit | 3.5 s | 145 tok/s | 24 tok/s | 4.4 s | 3.6 GB | 100% | 100% |

Performance: the scan decode now uses a RAW file's embedded full-size preview when it is at least two-thirds of the working size — 606 ms → 35–55 ms per Sony ARW on Adlon. Video moment analysis extracts the next window's frames while the model runs on the current one, and checks the source revision in-process instead of spawning a helper and decoding a frame per window.

CLIP image embeddings now run on the GPU. The pinned ONNX export is built from dynamic-shape primitives (Shape/Gather/Concat/Reshape), so the CoreML provider placed nothing on the ANE/GPU in any mode tried (default, static shapes, CPU+GPU, ML Program) and CLIP cost ~190 ms per image under scan load. `CLIPVisionMLX` reads the same weights straight out of the installed ONNX file (a small protobuf reader; the exporter's 73 anonymous MatMul weights are named through the graph by the bias each one feeds) and runs ViT-B/32 in MLX float16; `CLIPGPUBatcher` gathers concurrent scan requests into one batch. Parity against ONNX Runtime is above 0.999 cosine, so stored embeddings and text search stay valid. Per image: 40 ms CPU uncontended / 190 ms under load → 21 ms single / 3.2 ms in a batch of 16. ONNX Runtime remains the fallback (`FILEID_CLIP_BACKEND=onnx`, or no Metal library beside the engine).

End-to-end scan of 105 Sony ARW files on Adlon (warm cache, isolated database): previous engine 4.1 files/s and 1,090 MB peak → now 40–42 files/s and ~660 MB. The first scan after installing a new engine binary is slower while Metal compiles shaders.

Accessibility (Apple HIG): icon-only buttons now carry spoken names instead of SF Symbol names, text-secondary and hairline tokens resolve per appearance and strengthen under Increase Contrast, and the LavaLamp is replaced by a solid background under Reduce Transparency.

Test fix: the incremental-walk test seeded a placeholder CLIP model ID, so it failed on any Mac with CLIP installed; it now seeds the real ID. The media-worker tests need `FILEID_TEST_ENGINE_PATH`, as CI sets it. Verified: full Swift suite **597 tests** pass (174 shared, 46 app, 377 engine, including eight new benchmark tests).

## 2026-10-15 — Prototype v3 redesign on macOS, website refresh, Adlon run

The claude.ai/design project "FileID Prototype v3" (three areas) is now the design contract, recorded in [DESIGN_V3.md](DESIGN_V3.md). macOS implements it: a 48 pt title bar with the folder switcher, Browse / Analyze / Act, a single search-or-ask field (⌘K; Ask Chat, Library hand-off, Pages), an activity button with a per-job popover, and the Settings gear; a 232 pt area sidebar with 50 pt rail rows, mono meta lines, ⌘1–⌘9, and a pipeline block (title, grained bar, five stage labels, controls); serif page headers with mono crumbs; square hairline panels, metric cells, segmented bars, square toggles/radios/checks, chips, a bottom-centre toast with Undo; the v3 LavaLamp (warm wax glows, lavender while a model runs, Full/Calm/Off in Settings → Appearance); and a 2× multi-octave grain texture after the first per-pixel version was rejected as too coarse. Instrument Serif and Archivo ship in `Resources/Fonts` (SIL OFL) and register at launch. Library, People cards, Cleanup groups, Settings and the Welcome sheet are restyled; the remaining pages inherit the square primitives and still need their v3 layouts (Library selected pane, Moments tracks, Takes/Tools/Chat panels, Restructure steps). Every `RoundedRectangle`/`Capsule` in the app views is gone. The Help menu gains Show Welcome Sheet and a privacy note.

Fixes found while testing against `/Volumes/Adlon/Camera` (3,447 files, exFAT USB): hierarchical Vision labels collapsed to duplicate chips ("Sky Sky"), now deduped after formatting; the engine warned `clip_model_missing` once per batch (817 lines in one scan), now once per path; the welcome sheet's primary/secondary buttons were swapped. The scan ran at ~5 files/s without models (I/O-bound 20–40 MB raws) and thumbnails filled in after the scan; faces reported 2,080 detections and no groups because no face model is installed. No model was downloaded (NEXT.md working rule); Adlon was read only.

Website: rebuilt in the same language (hero on the v3 lava canvas, drawn product frame of the Deep Analyze page, areas, front-ends, privacy gate, downloads, architecture), with the real app icon restored from `FileID.icns` (a cleanup pass had swapped it for a placeholder) and the fonts self-hosted. GTK: palette, square geometry, serif/mono classes and the 3 px nav rail are in `theme.rs`; strict Clippy and 54 tests pass on this Mac. WinUI: v3 color/brush/font/radius resources and the bundled fonts are in `Theme.xaml`/the csproj (not compiled here). Verified: full serial Swift suite **589 tests** pass on the redesigned app; release and debug bundles launch (assembled outside the synced folder, see the build note below).

## 2026-10-15 — Mac completion pass folded into main; IPC 1.16.0

The uncommitted `codex/people-oriented-thumbnails` tree (3,400 changed lines: best takes, video stabilization/framing/enlargement, moments and cast, reviewed naming, People refresh, 265-entry MLX model browser, right-side chat) was checkpointed as `03c50bcd`, then merged with `main` plus the two green open PRs, #248 (restored shared engine) and #249 (GTK theme). Twenty-six files conflicted. Resolutions: IPC schema is **1.16.0**, the union of both lineages' optional fields (`listModels`/`benchmarkModel` DTOs, `ChatRequest.modelKind`, `ToolRecipe.videoFraming`/`videoStabilization`, `FaceClusteringResult.deferredFaces`), mirrored in Swift, Rust and C# including every struct literal and the GTK recipe builders. `shared/models/catalog.json` keeps main's portable 333-entry format; the Mac MLX list stays the bundled resource behind `MLXModelCatalog` (renamed from `ModelCatalog`, which collided with the new IPC DTO). The branch's unlanded portable face-refresh/crop-publication/naming-context Rust slice was dropped in favour of #248's rewrite of the same files (rationale in DECISIONS.md); `face_bbox`, the goal-change take invalidation and the IPC conformance tests were kept.

Engine fixes on top of the merge: macOS now implements `reassignFace` (existing/new/detached destination, representative and count reconciliation, emptied-unnamed-person cleanup, three new tests); `listModels` reports bundled catalog entries with their real vision/text role and `candidate` status instead of labelling everything curated vision; engine state (logs, undo journal, recovery log, stored plans, face crops) follows `FILEID_DATABASE_PATH` through `EngineStateRoot`, so test-spawned engines stop truncating the user's real restructure undo journal and appending to `~/Library/Application Support/FileID/logs`.

Verified locally: Swift app, engine and tests build under Swift 6.4; full serial suite passes **589 tests** (174 shared, 46 app, 369 engine) including the three new `reassignFace` cases; shared Rust engine strict Clippy clean, 915 tests pass with 18 failing only under this Mac's sandbox (`sysinfo` reports no available memory; CI hosts are the gate); GTK app strict Clippy clean and 54 tests pass on this Mac via Homebrew GTK4; runtime-egress gate and its 24 tests, bootstrap supply-chain inventory, model catalog/license, workflow pin/permission/runner, catalog schema and current-docs gates pass. Reviewed digests were refreshed for the four Swift egress-capable sources, `video_export.rs` (test literals only) and the two packaging scripts (resource-bundle/stdlib copying, no network).

Build-environment note: the repo lives in a synced Desktop folder whose FinderInfo xattrs break codesign inside `.build`; the Swift build now lives in `~/Library/Caches/fileid-build` behind an untracked symlink.

The release bundle (`run.sh --no-run`) assembles with the catalog resource bundle and the Swift compatibility dylib; interactive validation against `/Volumes/Adlon` and the Prototype v3 redesign follow in the next entry.

## 2026-10-14 — Shared engine restored from the August rollback

Commit 879985e5 (2026-08-09) reset the repository to a mid-June snapshot and discarded about seven weeks of engine hardening. The shared Rust engine is restored from the pre-rollback tip (25cda38c) file by file with three-way merges onto current `main`. Every feature built since August is kept: catalog, timeline, tools, chat, model provenance and verified weights, read-only source guards, portable speech and IPC 1.10–1.14. Runtime downloads from GitHub/NVIDIA and the whisper.cpp backend stay removed (Hugging Face-only egress).

Restored: crash-safe restructure journals with inode-bound identity, Linux backends for reveal/trash/tags/OCR/HEIC/video frames, statically linked ONNX Runtime on Linux (main's dynamic load could not find `libonnxruntime.so`, so ML scans were broken there), SHA-256 content hashes matching macOS (legacy BLAKE3 hashes kept for heal), case-sensitive Linux path hashes, protected face identities with fragment recovery, a process-wide GPU failure latch, metadata/document/audio-first Deep Analyze naming, and `cancelRestructure`/`reassignFace`/`purgeExcluded` (IPC 1.15.0; macOS answers `reassignFace` with `not_implemented_yet`).

Bugs found by a new end-to-end IPC driver and fixed: Wipe Library failed on every shared-engine platform because `'delete-all'` is invalid for the content-storing `catalog_evidence_fts`; single-file Deep Analyze needed `llama-mtmd-cli` even when `llama-server` was installed; WAV/ID3v1 tags kept NUL padding (names like `FileID QA_ - Test Tone`); Linux video keyframes used `ffmpeg` from `PATH` instead of the vetted runtime; upgraded Linux catalogs would have hidden unchanged files after the path-hash change (one-time rehash recorded in `user_version`). Restructure apply now enforces both the inode check and the move's planned identity, adopting a missing `file_ref` only when hash and size still match.

Verified in the Linux builder container: engine strict Clippy, rustfmt, 968 lib + 956 bin tests; CLI 59+12, TUI 111, GTK 52 tests; runtime egress gate and its 24 tests; binary privacy scan; health and portable-parity probes; the real engine over IPC with MobileCLIP, CLIP text, YuNet/SFace, BGE and SmolVLM-256M on llama-server (41/41 checks: scan, duplicates, tags, rename, trash/restore, restructure apply/undo, faces, Deep Analyze image/document/audio, rescan, wipe, clean shutdown).

## 2026-10-14 — Repository cleanup: dead code, junk files, audit tags

Removed one-off artifacts (`artifacts/`, dated audit/lockstep reports, the Windows-port phase plan, branch-disposition logs, a bulk-rename example and three unused build scripts), stripped ~700 audit-campaign tags from comments, and dropped unused dependencies (`tokio-util`, `thiserror`, `windows-core`, the `vlm-native`/`llama-cpp-2` stub; GTK `tokio`, `serde`, `tracing-appender`). A bin-only dead-code scan on Linux and Windows with the per-item `allow(dead_code)` attributes stripped drove deletion of the unwired VLM face-comparison bridge (both platforms), the retired SCRFD detector (helpers now in `models/face_geometry.rs`), the never-integrated USN journal/elevation modules, unused Windows reveal/thumbnail wrappers, the superseded scene-label disk cache, OCR per-line boxes and assorted unused fields/variants. Florence-2 is gone from the registry and manifests. The WinUI dead-member analyzers (IDE0051/52/60, CS0169/0414) now report nothing.

Fixes found along the way: a GPU device-removed failure now latches process-wide (the flag consulted by new scans and the VLM fallback was never set); POSIX `watch_parent` shuts the engine down when its parent exits; the macOS IPC sink cancels superseded drain backstops; Windows Library tiles announce name, kind, date and face/text indicators like macOS VoiceOver. Twenty-four engine files written as one-liners were rustfmt-formatted.

Verified: Linux VM engine strict Clippy, 634 lib tests plus integration tests (including the new process-wide GPU latch test); GTK strict Clippy and 52 tests; Windows VM engine Clippy, .NET 54 IPC + 580 App tests and `dotnet format`; Mac `swift build --build-tests` and the affected Deep Analyze/Restructure/IPC sink suites.
## 2026-10-14 — Portable speech transcription on Windows and Linux

Timeline jobs on the shared engine now transcribe speech with an installed catalog speech model (Qwen3-ASR preferred) through the same pinned llama.cpp runtime FileID already manages, so whisper.cpp is not needed. A speech pass runs after the visual pass with its own resident lease; FFmpeg extracts 16 kHz mono WAV in 30-second non-overlapping chunks sent as OpenAI `input_audio`; each chunk becomes a searchable passage with per-chunk coverage so resumed jobs skip verified chunks.

Verified on the Linux VM with llama.cpp b9254 built from the pinned commit: the real `FileIDEngine` over IPC ran a timeline job on a 6.5-second clip with synthetic speech (SmolVLM-256M for frames, Qwen3-ASR-0.6B for speech) in 64 s; the stored passage reads "Happy birthday, Sam! Now blow out the candles on the cake. One, two, three.", speech coverage is verified, and catalog search for "birthday" and "candles" returns it. Engine lib tests (653) and strict Clippy pass. Limits: chunk-level timestamps (no word timing); silence-aligned chunk boundaries are a follow-up.

## 2026-10-13 — Extended model catalog, on-device benchmarking and tuning

`shared/models/catalog.json` adds 333 opt-in, SHA256-pinned local models (113 vision, 195 text, 13 embedding, 10 speech, 2 reranker; Apache-2.0/MIT plus opt-in Gemma terms) generated from trusted Hugging Face publishers with upstream-chain license checks. The shared engine resolves runnable GGUF vision entries through the curated download/provenance/resident-server path; the runtime egress gate verifies every catalog URL. IPC 1.14.0 adds `listModels` (install state, hardware fit, local benchmark) and `benchmarkModel`/`cancelBenchmark` with progress and results, mirrored in Rust, Swift and C#. The benchmark measures load time, llama-server prefill/decode, caption latency, peak memory, moment-JSON validity and exact answers on locally rendered probes; tuning keeps the fastest allowlisted llama-server flags whose greedy output is unchanged. GTK Settings and a WinUI Models workbench expose the catalog, Install, Benchmark and Benchmark + tune.

Verified: Linux VM engine 649 lib tests and strict Clippy; GTK 52 tests and strict Clippy; Windows VM 54 IPC + 580 App .NET tests; Mac `swift build` and IPC schema conformance. A real run on the Linux VM with llama.cpp b9254 (built from the pinned commit for testing) and SmolVLM-256M measured 0.72 s load, 194 tok/s decode, 1.28 s/image, 0.67 GB peak, 80% probes and 0% valid moment JSON; six tuning candidates ran and none was kept. Qwen3-VL-2B was refused by memory admission on the 7 GB VM. Not verified: GPU tuning, Windows/macOS real-model benchmarks, or the WinUI workbench interactively.

## 2026-10-13 — PR #238 exact-head failures fixed; branch consolidation finalized

The previous #238 head failed three hosted jobs. macOS `IPC schema conformance` rejected `applyRestructure`/`restructurePlan` because schema 1.13.0 added `contentHash`/`sizeBytes`/`fileRef`/`modifiedAt` to restructure moves while the Swift `RestructureMove` mirror dropped them; the C# mirror dropped them too (its test does not check field preservation), so the Windows app would have stripped stale-plan identity on apply. Both mirrors now carry the four optional fields. Windows x64 and ARM64-native failed eight resident-owner/runtime-cache tests because the runner's `temp_dir()` is an 8.3 short path (`RUNNER~1`) that the runtime fingerprint correctly rejects as non-canonical; the two fixtures now canonicalize their roots. The Windows `cargo audit` step's advisory-db cache error is pre-existing and `continue-on-error` (cargo-deny is the gate). This Linux dev host has no C linker, `swift`, or `dotnet`, so these fixes are verified by hosted CI only.

The nine non-ancestral checkpoint heads listed in `BRANCH_AUDIT.md` are preserved as `archive/2026-10-13/<branch>` tags before their refs and the four integration worktrees are removed.

## 2026-10-13 — Missing-model fixture isolated from runner environment

Consolidated Linux x64 CI passed 609 engine tests but one model-provenance test panicked because it unwrapped an unset `FILEID_MODELS_DIR`. The missing-weights fixture now uses generated scratch paths and verifies the typed refusal without ambient environment state. The separate actual verified-start test still rejects a non-VLM model before native loading. Both focused tests pass in the Linux VM; rerun the complete exact-head suite.

## 2026-10-13 — Native-tools release version aligned

Consolidated PR #238's Linux ARM64 native-tools job passed Rust tests, release builds, and its three-binary privacy scan, then failed package assembly because the CLI and TUI manifests still declared 0.1.1 while `platforms/windows/VERSION` and the engine declared 0.1.2. Both manifests and their lockfile package entries now declare 0.1.2. Locked offline Cargo metadata and package-version preflight pass; exact-head CI must rerun.

## 2026-10-13 — Platform follow-ons consolidated for final review

The Store integration branch now contains the reviewed Windows export owner, Linux People/Cleanup/Settings, and Mac motion/accessibility/benchmark commits. The source merge had documentation conflicts only, resolved by retaining each decision and validation record. PR #238 is the consolidated review target. Branch-specific VM results are recorded below; combined exact-head hosted CI and packaged platform acceptance are still open. This is a stopping point for feature development, not a production release claim.

## 2026-10-13 — Windows workbench completion under review

The isolated `codex/windows-ui-integration` worktree ports the distinct Windows native UI checkpoint onto the current Store integration: durable export ownership across engine generations, capability-gated cancellation, history reconciliation, and catalog job action state. The native Windows solution builds with zero warnings; 54 IPC and 571 App tests pass in the Windows VM. This is still a draft integration, with packaged WinUI interaction and GPU/model behavior open.

## 2026-10-13 — Linux native tab parity under review

The isolated `codex/linux-ui-integration` worktree ports compatible People, Cleanup, Settings, and engine-readiness refinements from the older `parity/linux-ui` checkpoint onto the current GTK app. The older timeline workbench and startup fixture referenced a removed native runtime module and stale IPC fields, so the current workbench is retained. Linux VM GTK compilation, strict Clippy, and 49 tests pass (1 intentionally ignored). A real GTK plus engine launch passed under Xvfb with an isolated D-Bus session; the inherited desktop bus did not create the fixture database, so the bus condition is part of the smoke receipt. Settings offers optional pinned HF weights with explicit backend-unavailable messaging; no new downloader or network endpoint is added.

## 2026-10-13 — Native parity follow-on under review

The isolated `codex/native-parity-integration` worktree carries the older native Apple motion and accessibility checkpoint over Store PR #236 without rolling back newer engine or media work. It pauses decorative timelines when the window is inactive, Reduce Motion is on, or the user pauses them; it also improves spoken labels and text sizing for shared controls. The catalog benchmark follow-on records deterministic fixture identity, source and binary hashes, warm sample distributions, and host conditions. Its 16 harness tests pass. Hosted Swift compilation and on-device Mac interaction are still pending; the owner deferred local Mac testing. Remaining Linux/Windows UI, media, runtime, and branch checkpoints are still being reviewed.

## 2026-10-13 — Store/parity integration in review after shared-engine draft

Hosted PR #236 exposed CLI/TUI restructure builders that still used the older shared-engine record shape. The CLI now reads the planned source identity and smart name from the catalog, carries identity into its serialized apply plan, and tests those fields. The TUI preview reads the smart name. The script digest and CLI/TUI lockfile inventory are also updated. Linux VM CLI and TUI source checks pass. A first separate-target CLI test attempt exhausted scratch disk; generated build targets were removed, and the focused test is rerunning with the shared cache. Windows VM Rust library tests pass (625, with 8 deliberately ignored).

PR #235 passed all 16 exact-head checks and merged the durable shared Rust index and scheduler into `main` at `347f7e64`; exact-main workflows are queued. Its older `parity/shared-engine` ref was proven ancestral and removed. The stacked Store PR #236 closed automatically when GitHub deleted #235’s base branch; its current replacement is draft PR #238 against `main`, with hosted checks running.

The merged Rust engine passes strict Linux Clippy and 611 library tests (8 deliberately ignored). GTK passes strict Clippy, 49 headless tests, and one real-engine Search/Tools/Chat workbench round trip under Xvfb. The disposable portable parity probe passes catalog index restore, export collision recovery, Undo, restructure Undo, restart, and a true cross-device export to `/dev/shm`. The native Windows solution builds with zero warnings; 54 IPC and 539 app tests pass. Windows Rust check, strict Clippy, and 625 library tests pass (8 deliberately ignored); native UI and GPU/model interaction remain open. Repository-wide `.NET format --verify-no-changes` reports widespread existing line-ending and whitespace diagnostics across the mixed-format tree; that gate remains open. The Hugging Face-only runtime-egress gate passes; its 23 policy tests had one stale expected-inventory failure, whose corrected focused case passes. The Store branch's opt-in Microsoft/NVIDIA CUDA downloader was excluded to preserve the repository's stated egress rule. Settings now gives local CUDA runtime setup paths.

The Store branch's newer resident VLM owner, request cancellation, source checks, Deep scope, catalog workbench, Chat controls, and file-move changes are present in this integration worktree. Its older GTK Deep/Restructure implementations were superseded by the current tabs; saved Deep exclusions were ported into the current Deep command path. Native Windows UI, GPU/model execution, Store package startup, Mac package signing, real corpus, hardware performance, release legal review, and remaining next-version features are not accepted by these fixture results.

## 2026-10-13 — Resident owner awaited checkout race closed; Windows path normalization and egress gate clean

Iteration20 resolves the P1 close-during-checkout race in resident service `acquire_with`. Explicit no-post-close-spawn and commit fences ensure that closed or cancelled service state before or during load/proof immediately shuts down the spawned child process, refuses commit to resident cache, and records sticky cleanup failures typed as `HostAdmissionError`. Additive policy-change checks reap active processes if resident policy changes to Disabled during startup.

Windows native canonical path normalization: `runtime_cache.rs` updated to normalize paths through `crate::util::path_safety::strip_extended_length`, resolving Windows verbatim (`\\?\`) drive prefix comparison mismatch where `canonicalize(&path)? == path` previously failed.

Five new resident owner unit fixtures added to `resident_owner_tests.rs`:
1. `resident_owner_close_during_awaited_proof_denies_load`
2. `resident_owner_cancel_during_awaited_proof_denies_load`
3. `resident_owner_close_during_awaited_load_shuts_down_process_without_commit`
4. `resident_owner_cancel_during_awaited_load_shuts_down_process_without_commit`
5. `resident_owner_policy_change_during_startup_reaps_process_and_refuses`
All 15 resident owner fixtures pass serialized (`--test-threads=1`). Strict engine `cargo clippy --all-targets -- -D warnings` PASS.

Linux GTK app: fixed brittle newline-wrapped assertion in `tabs/deep_analyze.rs` (line 673). Linux app compilation, `cargo test` (50 passed, 3 ignored display fixtures), and all-target Clippy PASS with 0 warnings.

Windows app: `dotnet test FileID.IpcSchema.Tests` 52/52 pass; `dotnet test FileID.App.Tests` 542/542 pass.

Runtime egress release gate: `check_runtime_egress.py` and `test_check_runtime_egress.py` updated with fresh SHA256 hashes for 7 modified transport-capable sources; `deep_scope.rs` and `native_process.rs` added to `RAW_NETWORK_FILES` and `REVIEWED_NETWORK_SOURCE_SHA256`; test file stems (`*_tests.rs`, `*_test.rs`) excluded from production sources. Both unit tests (24/24) and release gate script PASS with exit 0.

## 2026-10-12 — Original resident owner reaches Deep; CPU-policy retention only

Iteration19 integrates an original-compatible resident owner into actual Deep checkout/finalization and main shutdown, not an older candidate. Exclusive owned async guard spans the job; healthy completed CPU-requested policy may retain one server/proof/host residency across jobs. NonCPU jobs retire at terminal until verified accelerator accounting; CPU-requested flags are not proof of provider or working set.120s idle/1s reaper and actual shared-scheduler memory pressure retire only idle entries; close denies initial new checkout, native reaping/sticky failure stays owned. Model proof is reused with admitted source snapshot rechecks, changed weight source refuses and retires before another job.16MiB cancellable/abandonment-aware runtime fingerprint hashes bounded canonical candidate bytes before/after startup, includes SHA256/size/time/UNIX device+inode; runtime change causes awaited old-owner retirement then load. No duplicate internal512MiB/private production tracker. Optional CLI discovery now permits a healthy cached native owner without treating it as permission for inference fallback: separate open/fault-free/not-stopping discovery predicate; R3 fallback still requires confirmed clean exits.

Corrected strict original all-target Clippy PASS17s; only5NEW runtime fingerprint fixtures PASS36s phase/0.02s bodies +10NEW owner/proof/reuse/pressure/idle/closed/waiter/missing actual weights/source fixtures PASS0s phase/0.16s bodies. Two actual complete_with_cancel calls through the SAME cached generated native owner and authenticated loopback; one model proof/load across jobs, not vendor/model inference.13new roots archived inside WSL, oversized sparse fixture remains in original WSL with Windows descriptor.12source roles/before/after/full-role patches/full source/cache/index/locks/schema proof. Missing guessed commands/models.rs read retained before work; first Clippy101/10s suspicious consecutive-if formatting inside select macro stopped before tests, failed entire source kept; exact newline correction in distinct LF driver, no suppression/old/full/review/model/native vendor/GPU/Windows/Apple/acquisition replay. Legacy terminal/provenance source contracts adapted/compiled only.

P1 OPEN discovered during post-validation source disposition: acquire_with checks service closed before lock/preparation, then awaits proof/key/load and commits without a new close/cancel fence. Current Deep shutdown also signals its job and shared tracker later closes, but the generic close-during-checkout/startup race is NOT accepted. Preserve current validated bytes and add bounded delayed-producer/load/close fixtures before correcting; no source change or accepted-test replay this iteration. GPU/provider/DLL/loader/file hierarchy/Windows identity/device-cache replacement/real native model reuse/working set/status IPC/text/stream/independent NEW-source gates remain OPEN. Required reviewer delivery FAILED twice/UNDIAGNOSED, original8350MB/smoke UNKNOWN/core/Apple/generation/Tools/timeline/native/Store/performance/hardware unchanged. Board16/34complete; no app publication/final external command/completion promise.

Evidence resident-owner-20261012/iteration19-checkpoint.json. Generic close/await race is a named source finding, not diagnosed by initial closed-owner fixture; native/independent acceptance remains separate.

## 2026-10-12 — CLI verified job lifetime and independent persistent request cancellation

Iteration18: original runner job owns one canonical registered pinned pair; successful preparation hashes once, alias reuse stays same proof, changed metadata/canonical source/inode or bad pins stick refusal without automatic rehash. Actual CLI caption requires matching prepared paths and freshness after device discovery; Deep/cluster prepare before raster/composite work.16MiB metadata admission ends before model CPU-I-O. Metadata/forged unchanged stamps/Windows identity/post-check native loader and runtime/provider cache invalidation remain unaccepted. Persistent healthy start stores its own stop flag, not startup-job cancellation; explicit public complete_with_cancel observes independent request/stop across turn, admission, host and dispatch. Predispatch cancellation preserves idle native and independently live512MiB reader; dispatched cancellation awaits bounded confirmed reap before return; actual payload and per-file pipeline no longer race/drop outside cleanup. Original R1 terminal/R4 same-Arc/native registry/scope and512MiB work preserved. Corrected strict Clippy12s; only9NEW job fixtures35s phase/0.02s bodies +8NEW request fixtures1s phase/0.29s bodies,15roots archived inside WSL. Own executable/authenticated loopback/FIFO/generated non-model bytes only; no vendor/model/GPU/Windows/Apple/old/full/review/acquisition. Unique legacy-call edit rejection and two pre-test Clippy failures (used underscore guard101/8s; binary dead default wrapper101/15s) preserved; exact rename and cfg(test) helper/public explicit API, no suppression/dummy consumer. Legacy constructor/signature fixtures compiled only.

Board16/34complete. True resident service/native model reuse/cache/active status/idle-pressure/text/stream/shutdown, verified provider/accelerator/other ONNX/media/whisper and independent NEW-source/native acceptance remain open; this is not model residency/inference acceptance. Required reviewer delivery FAILED twice/UNDIAGNOSED; original8350MB/smoke UNKNOWN/core/Apple/generation/Tools/timeline/native/Store/performance/hardware remain. No app publication/final external command/completion promise; guarded drivers NOT final commands.

Additional scope inventory: original src grep finds verify_pair_async only at its declaration, no shipping caller; cluster change is function-level verified-input graft, NOT reachable cluster-generation acceptance. Runner constructor/raw public binary alone does not establish runtime/provider provenance; source metadata/forged unchanged stamps are not immutable loader rights.

Evidence job-weights-request-cancel-20261012 and iteration18-checkpoint.json; original21 frozen paths,14exact changed/new roles and full validated source/cache/index/locks/schema binding. New-fixture acceptance is not independent review or native model service acceptance.

## 2026-10-12 — Resident interfaces dispositioned; pinned persistent startup prerequisite integrated

Iteration17 froze candidate4/current original16 and rejected wholesale resident/server/native-runtime/scheduler import. Candidate external384MiB caption/128MiB text work duplicates original internal512MiB RequestWork, private tracker conflicts with shared shutdown, startup cancel cannot be blindly reused across jobs, result.is_ok/kill-on-any-error erases R1/R4 safe-native-terminal/dual-host lifetime. Streaming/text/active/idle-pressure service APIs and verified cache identity differ; original8350MB UNKNOWN is not diagnosed by mock/new unit checks. Inventory-disposition.json records eight concrete incompatibilities.

New original model_provenance is a bounded persistent-start prerequisite, not a resident service.16MiB/CPU1/I-O1 admission and blocking worker through actual end; cancellation/awaiter abandonment checked. Registry VLM/two distinct SHA256-pinned artifacts, absolute bounded nonempty regular nonsymlink files,1MiB chunks/initial byte cap/snapshot+UNIX device/inode/replacement checks; returns canonical verified paths and logs verified bytes only, never active/loaded/provider acceptance. Actual VlmServer::start_verified passes those paths into original start/probe/model admission after hash work ends; Deep persistent startup uses it. Internal512MiB/native/host ownership unchanged, no duplicate work lease. CLI/cluster provenance, actual resident reuse/cache/idle-pressure/cross-request cancellation and post-hash/native loader/file hierarchy races remain separate.

First-source strict original all-target Clippy PASS15s; only12NEW production hash/worker/generated non-model bytes/cancel/queued/abandoned/symlink/replacement/pin/type/registry/actual missing verified-start/source fixtures PASS32s phase/0.08s bodies,10new roots archived inside WSL. No installed models/native/vendor/GPU/Windows/Apple/acquisition/old/full/smoke/review replay; original pins/locks/index/schema protected. Five-path original source ledger/patches/cache/commands/results/state in verified-resident-prerequisites-20261012. Prevalidation JS syntax failure made zero calls, preserved/corrected with same exact tools; board0.02s descriptor preserved then corrected to actual0.08s log without replay. No new actual compiler/test failure.

Board16/34complete; service/cache/verified provider/accelerator/other callers/NEW source independent/native and core/Apple/generation/Tools/timeline/Store/performance/hardware gates remain. Hash does not grant model-license acceptance or prove working set/capacity, GPU99 unaccounted. Required file-output review failed twice/UNDIAGNOSED, no retry/substitution/harness mutation. Original8350MB/smoke UNKNOWN retained; no application publication/final externally monitor-rerunnable command/completion promise.

## 2026-10-12 — Owned bounded probes precede model admission; canonical runtime discovery

Iteration16 integrates actual original CLI version/device and server device probes through shared owned captured pipes,128MiB/CPU1/I-O1,256KiB per pipe/5s execution deadline/cancellation and awaited cleanup. Same lease Arc spans native and returned host buffers, remaining charged after native exit until parsing/drop. Clean nonzero result can mean unsupported optional listing; host/control/cap/timeout/cleanup failure stays typed HostAdmissionError. Actual Deep optional CLI find is async/cancellable and no longer .ok()-erases refusal. Server validates/probes each candidate before model CPU-I-O reserve; candidate startup carries that device argument instead of nested probing.

Narrow original native_runtime validator, not stale resident/native-runtime import: explicit canonical FILEID_LLAMA_CLI/FILEID_LLAMA_SERVER or app-owned CUDA/universal/app bundles, host suffix, no PATH lookup. Explicit invalid configuration fails rather than silently falling back. Absolute/canonical/regular/20k..200MB/header/architecture/executable checks run in16MiB/CPU1/I-O1 blocking worker with actual-worker lease/abandonment/cancel checks. Windows PE/Linux ELF/thin64 Mach-O source logic; only generated Linux headers/discovery checked, synthetic headers not executed. File identity/cache replacement races, universal Mach-O/native Windows/Apple/vendor loader/provider/inference/capacity remain unaccepted; limits are conservative bounds, GPU99 unchanged/unaccounted.

Corrected strict original all-target Clippy PASS14s; only15NEW actual helper/own-executable/caps/timeout/cancel/queued/closed/returned-buffer and pure header/canonical discovery/source fixtures PASS32s phase/0.38s bodies;14new roots archived inside successful WSL invocation. Initial Clippy101/7s stopped before tests (timer outside scope, removed-validator unused import); failed source/log retained, bounded timer/import correction without suppression. Exact-edit overlap rejection and separate zero-call JS syntax failure preserved. Seven-path before/failed/after/full-role patches/corrected full-source/cache/lock/schema/index proof in owned-runtime-probes-20261012, no acquisition/old/full/smoke/model/GPU/Windows/Apple/review replay. R1–R5 bodies/admission/native owner/RequestWork/scope/planning/raster/main/scheduler unchanged apart from actual pre-model discovery consumers.

Board16/34complete. Next5/22 actual resident/service/cache contract integration, no external duplicate work admission or guessed accelerator budget. NEW CLI/probe/discovery independent/native acceptance pending; required reviewer-file delivery remains FAILED twice/UNDIAGNOSED, no retry/harness/model/protocol substitute. Core/Apple/generation/native/Tools/timeline/Store/performance/hardware and original8350MB/smoke UNKNOWN remain; no app publication/final externally monitor-rerunnable command/completion promise.

## 2026-10-12 — Original CLI caption now admitted, tracked and bounded

Iteration15 source inventory found original models/vlm.rs, no vlm_native.rs; guessed missing-file read failure preserved before mutation/compiler/model execution. Candidate resident/native_runtime sources frozen but not imported: incompatible server/service signatures, external384MiB work conflicts with original internal512MiB RequestWork, sync probe ignores cleanup errors. Actual original caption remains the correct next consumer; runtime discovery/host validation/probes/service/cache/verified accelerator mapping are separate unfinished seams.

Original caption now types headroom refusal, reserves model estimate+512MiB/CPU1/I-O1 after existing device discovery, and calls production run_caption_command. New OwnedProcess::spawn_piped atomically captures stdout/stderr under the same closed/faulted registry and parent-ownership barrier; existing persistent server spawn delegates without changing null-pipe semantics. Native, caller and stderr task own the same lease Arc, one demand until actual lifetime ends. Output bounded1MiB/diagnostics256KiB, callbacks stream, image diagnostics redacted; read/cap/nonzero/reader faults propagate. Cancel/error awaits bounded native cleanup before return; abandoned helper stops shared native owner and aborts asynchronous drain, retained native resources remain through confirmed reap. No model/provider/GPU working-set proof from these conservative host estimates; legacy GPU99 remains unaccounted.

First-source strict original all-target Clippy PASS12s; only10NEW production helper/own test-executable/shared tracker/stream callback/caps/cancel/abandoned/closed/predispatch/preflight/source fixtures PASS30s phase/0.09s bodies. Nine generated roots archived inside successful WSL invocation. Public caption missing-model typed refusal reached before probe/spawn; actual vendor CLI generation/runtime/model/GPU/native Windows/Apple/whole-engine not executed. No acquisitions/new compiler/test failure/old/full/smoke/independent-review replay. Four-path before/after/patches/full validated source/cache/lock/schema/index bindings in cli-owned-caption-20261012. Handler/server/admission/planning/scope/raster/main/scheduler unchanged; common native adapter only exposes captured pipes and production wait.

Board16/34complete. Next5/22 shared owned bounded version/device probes, ensuring admission before model reserve (avoid nested CPU-I-O), then original runtime/env/host validation and resident service closure without duplicate work charges. NEW CLI independent source/native/inference closure open; repeated required-file delivery remains FAILED/UNDIAGNOSED, no retry/substitution/harness mutation. Core/Apple/generation/Tools/timeline/native/Store/performance/hardware and historical8350MB/smoke UNKNOWN remain; no app publication/final external command/completion promise. Iteration15 reflection/task updated; inventory read failure retained.

## 2026-10-12 — Corrected R1–R5 source review recovered; required delivery failed again

Fresh independent reviewer ab470666-4aeb-4049-9a03-880826c4aa5a inspected19frozen original files and found all R1–R5 RESOLVED at bounded source level, no new findings, Merge verdict OK with notes. Required corrected-ownership-review-20261012/reviewer-report.json remained absent, so run/mission FAILED despite runner exit0/attested source result/complete structured output. Parent copied exact saved structured/native report to separate parent-consumed/recovered-structured-report.json and preserved raw status/output/stderr/terminal/recovery/structured/attestation artifacts. Both this and prior missing required reports stay absent; no manufacture/reviewer retry/relaunch/model/profile/protocol substitution. Parent accepts independent advisory source closure only, not required-delivery/runtime/release acceptance. No pending supervisor requests; mission740e3f8d-13d5-4f55-89f1-dab0eb8db0b9 closed FAILED.

Review limitations independently dispositioned:19frozen/live SHA256 pins and original index unchanged, reviewer attempted/observed mutation false. Flat basename delta paths let unchanged pipeline/deep_analyze.rs overwrite the handler delta with empty bytes; reviewer inspected current authoritative handler/named findings directly. Empty artifact preserved, parent saved distinct full-role handler delta separately without source change/review replay. R1/R4 packet carried initial failed Clippy receipt; existing corrected exit0/12s receipt/log now copied separately, no inference that initial failure passed, no rerun. Management status-key schema rejection and wrong mission-CWD lookup failures retained; same native management corrected only reported missionStatus key and recorded creation directory before closing FAILED. Earlier cp1252 DECISIONS metadata failure retained/corrected with newline-byte count only.

R5 first-source Clippy13s/eight new terminal-helper/owned-supervisor GateChild/source-contract fixtures28s phase/0.02s bodies and7archived roots remain named seam acceptance only. R1–R4 earlier generated seams unchanged, no accepted test/build/smoke/review replay. Evidence corrected-ownership-review-20261012/parent-consumed integrity/disposition/evidence notes/raw failure and batch-terminal-cleanup-20261012 source/cache/index/validation/state. Board16/34complete; task5/22 actual resident/native service/other caller/verified accelerator mapping, core/Apple/generation/native/Store/performance/hardware and original8350MB/smoke UNKNOWN remain. Required-output routing root cause UNDIAGNOSED; repeated failure is not authority for alternate agents/protocol or harness mutation. No application publication/final external monitor-rerunnable command/completion promise.

## 2026-10-12 — Retained-server terminal finalization corrected; fresh review preparing

Iteration14 R5 actual batch cleanup is awaited before post-start success/cancel/scope/admission terminal events and handler return. Existing startup/probe/fallback failure branches already await bounded shutdown. Actual main dispatch holds its existing single-flight RAII guard across awaited handler; only source contract/production terminal-helper future-return seam tested, not real native whole-handler gate execution. Production helper reports cleanup failure as owned deep_analyze_failed with any original reason, preserves processed/failed/cancelled/model counts and sticky/unconfirmed resource ownership, and includes cleanup time in total_seconds. Infrastructure cleanup fault does not invent a failed file.

First-source strict original all-target Clippy PASS13s; only8new production terminal-helper/actual OwnedProcess supervisor with generated GateChild mock/handler-main source fixtures PASS28s compile+tests. Delayed reap prevents event/future return and holds64MB lease; sticky kill failure is reported before completion, keeps unconfirmed charge until actual confirmed exit, remains observable at tracker shutdown. Seven new roots archived inside successful WSL invocation. No new validation failure/acquisition/old/full/native-smoke/vendor/model/GPU/Windows/Apple or completed-review replay. Three-path exact source ledger plus whole validated Rust/source/index/schema/lock/cache bindings in batch-terminal-cleanup-20261012; scope/planning/raster/R1–R4/main/scheduler protected.

Independent fresh corrected-delta review preparing over frozen current original R1–R5 authority and immediate consumers, same retained builtin reviewer/model/native/file-only routing with explicit structured output planned. Earlier required-file reviewer FAIL stays failed; recovered report is advisory, absent file not manufactured/retried. Finish delivery/disposition before iteration14 advancement. Board16/34complete; host-only seam progress not native/inference/GPU/provider/resident/service/core/Apple/generation/Store/performance or historical8350MB/smoke UNKNOWN closure. No application publication/final externally rerunnable acceptance command; guarded drivers are not final commands.

## 2026-10-12 — Typed midbatch probe and sticky failed-reaped fallback guards corrected

Iteration13 R2/R3 actual original consumer corrections: midbatch payload probe no longer erases HostAdmissionError with is_err. Production probe_requests_fallback returns that contextual typed refusal unchanged; actual handler cleans retained server, emits owned batch failure and returns without CLI selection. Healthy probe keeps server, ordinary non-admission rejection reaches existing cleanup and only then fallback eligibility. Failed-file counts and scope/planning/empty/raster retained; whole post-start native handler acceptance remains open.

ProcessTracker::allows_fallback checks registry open plus every retained handle confirmed-exited and failure-free. Sticky failed-but-reaped cleanup now blocks candidate retry/startup CLI and payload/midbatch handoff, not merely actual spawn. Existing atomic close/spawn/registration barrier unchanged; shutdown still reports sticky fault, unconfirmed owner retains its resource lease, clean ordinary confirmed exit remains eligible until shutdown closes tracker. Old has_unreaped now test-only diagnostic; no fake production consumer/warning suppression.

First-source original all-target strict Clippy PASS13s; only4new actual payload probe/policy cases PASS28s compile+0.08s tests and5new controlled sticky-owner/fallback/consumer cases PASS0s phase/0.01s tests. Own executable child + generated JPEG/authenticated separate loopback HTTP only; no vendor weights/inference/GPU/real whole-batch/Windows/Apple acceptance. Four new roots archived before successful WSL exit. No new compiler/test/driver failure, dependency acquisition/version drift/old suite/smoke/review replay. Prior R1/R4 source/fixtures, pipeline/scope/planning/main/scheduler/index/schema/locks protected.

Evidence probe-fallback-guards-20261012 six-path snapshots/patches/source bindings/cache/driver/raw Clippy+two selected test logs/results/retained state receipts and iteration13-checkpoint.json. R2/R3 named seams accepted, independent corrected-source review pending, earlier failed reviewer output not manufactured/relaunched. Next R5 bounded retained-server cleanup before every post-start terminal/single-flight return, then corrected-delta review. Board16/34complete; actual resource/service/GPU/provider/core/Apple/generation/Store/native/hardware/performance and original8350MB/smoke UNKNOWN remain. No app publication/final external verification command.

## 2026-10-12 — Healthy terminal errors and dual host/native work lifetime corrected

Iteration12 source corrections R1/R4 in original native_admission/vlm_server, with one new8-case fixture module and a single old controlled fixture dispatch marker (compiled only). RequestWork now tracks dispatch/fully received HTTP terminal and owns its own identical host Arc<Lease> as well as the native owner. Predispatch missing image or fully consumed400/invalidUTF8/malformedJSON/missingcontent preserves healthy server/next request; incomplete/transport/capped response or dispatched abandonment remains stop-and-retain-until-reap. Native completion classification occurs after whole bounded body, before interpretation;400 body errors are propagated rather than hidden.

Confirmed native exit cannot uncharge still-live host HTTP/parse/read work. Production bounded read moved into admitted spawn_blocking with its own identical lease Arc through real metadata/open/read completion; abandoned predispatch request releases native work but live read retains admission even after native reap. Generated FIFO provides controlled running blocking-read evidence, not a private/model/media file; file-handle/hierarchy races and real working-set budgeting remain unaccepted.

Corrected original all-target strict Clippy PASS12s; only8new complete/own-executable/authenticated generated loopback/FIFO fixtures PASS26s build+0.11s tests,496filtered. Eight generated roots archived inside WSL invocation; durable original FIFO retained, Windows metadata-only FIFO archive and ordinary file copies. Earlier initial Clippy101/11s unused_async legacy test helper failure and correction-driver preflight missing corrected-corrected-source-bindings.json failure preserved. Test helper now awaits its blocking filesystem worker, no suppression/invented production consumer; driver exact reference corrected in separate LF file. No old/full/model/GPU/native-smoke/Windows/Apple or completed-review/check replay.

Evidence request-terminal-lifetime-20261012 before/after/four patches/initial+corrected source bindings/cache/failed drivers+source+stop packets/Clippy/eight fixtures/results/retained state; original index/schema/locks/main/scheduler/native owner/handler/scope/raster/planning protected. R1/R4 accepted named generated seams only, independent corrected-source review pending. R2 probe typed refusal/R3 sticky failed-reaped eligibility/R5 post-start terminal cleanup remain BLOCK; earlier required-reviewer-output failure not relabelled. Board16/34complete, actual inference/GPU/provider/resident/service/other caller/core/Apple/generation/Store/hardware/native release and original8350MB/smoke UNKNOWN remain. No app publication/final external verification command.

## 2026-10-12 — Original ownership review delivery failed; five source blockers recovered/dispositioned

Iteration11 bounded typing slice retained strict Clippy+4new actual metadata/preflight/classifier passes; three generated roots archived, initial CRLF script-header failure preserved/corrected in separate LF driver. Independent reviewer d26358b9-4979-4f87-acbe-96ac00c61317 ended FAILED because required reviewer-report.md absent, despite runner exit0. Supported complete childReport recovered from retained status acceptance metadata to a different parent-consumed/recovered-child-report.json; original missing-output gate not relabelled/manufactured, no reviewer/workload retry or alternate CLI/model. Fifteen frozen/live original source/consumer/fixture pins unchanged. Run-wide tracked docs effects reflect parent STATE/NEXT edits during review, not evidence of reviewer source edits.

Parent inspection confirms five P1 VALID/BLOCK: R1 healthy process killed by pre-dispatch or fully received rejection/parse error; R2 midbatch probe is_err erases typed host refusal into CLI fallback; R3 has_unreaped omits sticky failed-reaped owner even though spawn blocks it; R4 work guard has no Arc lease, so child exit uncharges still-active host buffers/future; R5 batch terminals/handler gate released before retained server cleanup. Source inspection coverage/independent findings are usable advisory evidence, not passed output/approval/runtime gates. No corrections to these five yet; next pair R1 native terminal versus safe errors/healthy reuse and R4 dual host/native lease lifetime, with new exact generated fixtures before R2/R3/R5. No old/full/model/GPU/native suite replay.

Preserve original-host-owner-review-20261012 parent-consumed raw status/output/terminal/failure metadata/recovered report/parent disposition and all fifteen pins; server-preflight-typing-20261012 typed source/validation/state. Original index/schema/manifests/locks/main/scheduler/native owner unchanged by typing validation; board16/34complete, no application publication/final external command. GPU/provider/resident/CLI/media/whisper/ONNX/core/Apple/generation/native/performance/Store and historical8350MB/smoke UNKNOWN remain open.

## 2026-10-12 — Preflight typing closed; original ownership review pending with healthy-server blocker

Iteration11 closes raw require_model_headroom errors before typed reserve_host: original VlmServer wraps metadata/nonregular/empty/available-memory refusal in HostAdmissionError and actual Deep handler uses startup_allows_cli_fallback to reject this type including contexts. Strict original all-target Clippy PASS11s and only4new actual startup/preflight/classifier fixtures PASS26s; three generated roots archived within WSL. No model/HTTP/native spawn/old test replay. Initial generated driver failed shell header exit2 because Windows Python translated LF to CRLF; bad script retained, separate LF-normalized driver used same shell/toolchain/cache/checks, no workload had started on failed invocation.

Independent original integrated native/host/Deep/main review d26358b9-4979-4f87-acbe-96ac00c61317 running, mission805184da-157c-4648-b623-61f5c75b979b. Twelve sources/fixtures frozen; three immediate consumer/scope-planning files supplied after bounded supervisor request, original twelve verified unchanged. Reviewer found valid new healthy-server regression: complete() only completes RequestWork on Ok, so pre-dispatch read errors/fully received400s stop healthy native owner against keep-healthy/reprobe behavior. BLOCK pending full report, narrow correction and new regressions; ongoing read-only review is not source/native acceptance. Supervisor reply delivered; stale waiting notice has no pending request.

Preserve server-preflight-typing-20261012 exact before/after/patches/bindings/cache/Clippy/new4fixtures/archived state/CRLF failure/LF driver; original-host-owner-review-20261012 frozen source/manifests/evidence and pending review record. Original index/schema/locks/main/scheduler/native owner protected by preflight delta. Board16/34complete; actual GPU/service/core/generation/Apple/native/hardware/Store gates open, no app publication/final external command. Iteration11 not closed while review pending.

## 2026-10-12 — Real server host admission and native request ownership; synthetic acceptance only

Iteration10 reflection prioritized5/22 real host consumers. Original VlmServer now reserves existing conservative GGUF+projection estimate with CPU1/I-O1, transfers shared Arc lease to native owner before awaits, retires startup CPU-I-O after healthy readiness and retains host memory to confirmed reap. Real complete() serializes, bounds32KiB prompt/4096tokens and admits512MiB/CPU1/I-O1 before read/encode/HTTP. Its Work guard releases only on successful terminal; error/dropped dispatched future requests stop and retains work until confirmed exit. Duplicate/stopping/faulted/reaped owners cannot replace charges. Abandoned pending admission removes queue without native dispatch. Typed host rejection fails closed rather than escaping to unadmitted CLI; fallback awaits confirmed cleanup or emits owned failure. Original scope/admitted planning/privacy/empty/raster/main/schema/locks retained.

First-source all-target original Clippy PASS15s; only7new host+2new controlled-reap fixtures PASS28s/1s. Generated authenticated loopback HTTP exercises actual complete() with own test-executable child; sparse weight-sized files test stat/estimate, never model loader. Controlled mock tests hold charges through unconfirmed reap. Five state roots archived within initial WSL invocation. Prior owner assertion updated for Some lease/compiled only; no old/full/handler/resource/candidate/smoke/Windows/Apple/model/GPU replay. No fresh backend validation failure. Later checkpoint wrapper misclassified expected new-file no-index exit1 with newline warning/no whitespace output; retained stop receipt/classification correction and checked only remaining two new files, no accepted check/build/test replay. All earlier failures/8350MB/smoke UNKNOWN remain.

HOST accounting only: legacy GPU99 offload remains unaccounted/unaccepted, capacity/provider mapping and resident cache/service/other native/ONNX users remain open. Independent review/native whole-engine/core/Apple/generation/hardware/performance/Store gates pending. Preserve server-host-admission-20261012 backups/after/patches/source/cache/Clippy/new fixtures/archived state and iteration10-checkpoint; durable WSL same-named state/original identical-lock target. Original index unchanged; board16/34complete, no application publication/final external acceptance command.

## 2026-10-12 — Persistent server native owner integrated; new generated-child acceptance only

Iteration9 reflection moved22/5 from candidate-only helpers to actual original server/lifecycle seams. Minimal native_process adapter registered from frozen candidate, retaining ordinary confirmed-clean Arc-specific retirement and sticky failure records. Persistent VlmServer immediately registers owned child, propagates confirmed startup cleanup instead of ignored stop_child timeout, blocks fallback/new spawn with unconfirmed or failed cleanup, and checks status before completion. Spawn/registration and permanent shutdown close share a registry mutex; no post-close native side effect. Main aborts stdio dispatch, cancels Deep, awaits tracker cleanup before sink teardown, emits native_cleanup_failed_at_shutdown on failure and returns error rather than logging clean success. Older handler/scope/scheduler/schema/DTOs and legacy server argument/auth/loopback/offload policy not replaced.

This is process ownership, NOT real residency/admission completeness: production server still supplies None lease; actual model/startup/request RAM/GPU/CPU-I-O and resident service/CLI/probe/media/whisper users remain unintegrated. Work/snapshot diagnostics test-only. Whole real-engine teardown is source/static closure, not execution acceptance.

Initial newline-sensitive unchecked assembly truncated the new adapter to18lines, caught by atomic edit/read-offset failures before compiler/tests. Failed bytes preserved; normalized frozen source and exact occurrence/order assertions rebuilt260lines. Initial strict Clippy exit101/8s needless-update error corrected with explicit conditional fields, no warnings suppressed. Corrected all-target original Clippy PASS13s and only8new original-integrated fixtures PASS26s: generated own executable native children ordinary exit/drop/work/close/concurrent shutdown/Linux parent-death; generated sticky-fault resource case; original caller/shutdown source contract. Seven generated state roots archived within initial WSL invocation. No models/vendor runtimes/GPU/Windows/Apple/whole-engine/old tracker/full/smoke replay; original8350MB UNKNOWN.

Preserve iteration9-checkpoint.json/native-owner-integration-20261012 backups/frozen/failed/checked-assembly/source/patches/cache/Clippy/new fixture/state receipts and durable WSL state; identical original target reused. Source/schema/manifests/locks/index/scope/scheduler protected. Independent review and real service/accounting/native/core/Apple/generation/performance/Store gates remain; board16/34complete, no app publication or final external rerunnable acceptance command.

## 2026-10-12 — Deep scope planning admitted/cancellable; additive scheduler prerequisites validated

Iteration8 worked10/5 against the original core. DeepAnalyzeAll planning now uses spawn_blocking with shared128MiB/CPU1/I-O1 admission, user and abandoned-await cancellation, and actual lease retirement before model handoff. SQLite256-row keyset pages use an initial maximum ID and release the DB lock before filesystem checks. Cancellation checkpoints cover exclusion roots, queries, rows and targets; target output4,194,304 and path131,072-byte bounds fail before exceeding admitted allocation. Explicit empty remains in-memory/no queue/no loader even while scheduler busy. Confirmed planning cancellation sends only terminal cancelled=true/zero failures; errors retain owned failure semantics. Prior selected/exclusion/current-root/per-raster guards retained.

Additive scheduler graft supplies accelerator charges/capacities and opt-in queued admission while retaining original priority/FIFO, legacy Background deferral and unknown shared accelerator capacities. Resident-memory retention releases CPU/I-O, keeps accelerator ownership until actual lease drop. No older whole scheduler/handler/modules imported. Snapshot/pressure diagnostics are test-only until real resident/status consumers land; do not claim production monitoring, GPU or model service integration.

Initial full-lock cache verifier failed on absent Android-only archive before compiler/tests; original-lock matching cached hashes plus locked/offline target closure corrected it without download/acquisition retry. First strict Clippy exit101 exposed unused production diagnostics; corrected cfg(test) lifecycle, no diagnostic suppression/artificial consumer. Corrected strict original all-target Clippy PASS14s; only8new scope admission and5new resource prerequisites PASS (commands28s/0s). Older7handler/standalone/full/candidate tracker tests not replayed. Two generated513-row state roots retained in durable WSL home and copied into Windows evidence before leaving the invocation. Source/schema/manifests/locks/index/protected old fixture unchanged by validation; identical-lock original target reused, no GTK artifact mix.

Preserve iteration8-checkpoint.json and scope-admission-prerequisites-20261012 before/after/patches/bindings/cache/failure/Clippy/new fixtures/retained-generated-state. Real resident/native modules, shutdown, verified GPU provenance, fairness/independent review, legacy synchronous per-file/raster operations, file-handle/hierarchy race/Windows/generation/performance/Store/core/Apple gates remain open. Original8350MB UNKNOWN; no capabilities, app publication or final external rerunnable acceptance command; board16/34complete.

## 2026-10-12 — Actual Deep scope/terminal/raster guards integrated; seven new handler tests pass

Ralph iteration7 reflection prioritized original-core enforcement and runtime closure. Registered DeepScope and wired original six-field DeepAnalyzeAll: supported/nonfailed selection in caller-deduplicated order, explicit empty terminal without model lookup, exclusions only for whole library, current exclusion-root checks and per-file guard before skip/inference. CLI/server rasterization rechecks scope and uses the resolved allowed source, rejecting aliases retargeted into exclusions. Invalid/changed scope emits owned deep_analyze_failed plus terminal counters; no schema/DTO/lock change or frontend capability opening.

Initial original-core strict Clippy exit101 exposed three fixture-only lints in the newly registered scope/new fixture modules; corrected root-ownership assertions and String::new without suppressions. Corrected strict all-target Clippy passed14s; seven new actual-handler/SQLite/terminal/root-change/raster-guard fixtures passed. Previously successful standalone scope/full suites, actual decode/model/GPU/Windows paths not run. Seven generated fixture directories retained in owned WSL state and verified after WSL invocation. Filesystem planning remains synchronous/unadmitted; bounded cancellable admitted blocking work, file-handle/hierarchy replacement race boundaries, Windows/independent review and actual inference/admission acceptance remain open.

Twelve original/runtime source pairs frozen for closure review. Original lacks resident/native_process/native_runtime files/registrations; candidate server startup depends on service/lease/tracker, original main lacks service shutdown. Candidate older Deep handler ignores IDs/exclusions and would erase the new guards; no whole-handler/module/DTO import performed. Next minimal graft must preserve scope and avoid inherited/nested shared CPU-I-O admission. Original8350MB remains UNKNOWN; runtime integration still incomplete.

Preserve iteration7-checkpoint.json, deep-scope-handler-20261012 backups/patches/bindings/cache/Clippy/new-test/failure packets, runtime-integration-closure-20261012 source pairs/review and durable WSL deep-scope-handler-20261012 target/state. Two exact-edit ambiguities and JS preparation SyntaxError (zero calls) retained separately. Original index/schema/locks unchanged; no app source publication, board16/34complete, final externally rerunnable/core/Apple/native/generation/performance gates still open.

## 2026-10-12 — Ordinary tracker retirement repaired in candidate; strict Clippy and new contracts pass

Ralph iteration6 addressed22/26. Read-only Windows XAML reference inspection finds all247files present, so missing files do not explain design-time XamlCompiler exit1/66CS0246. Formatter remains incomplete; no speculative rerun, SDK substitution, source workaround or diagnostic suppression.

Original shipping core has no native_process.rs. Exclusive runtime candidate now shares registration storage with its existing supervisor and retires exactly a confirmed-clean handle by Arc resource identity on ordinary exit. Failed cleanup remains observable until shutdown reports it; unconfirmed process/admission ownership remains charged. Exact source/scheduler snapshots and before/after diff retained. Runtime lock differs from GTK, so their compiled artifact versions were not mixed. Official isolated locked acquisition passed5s. Initial archive verifier mishandled prerelease hyphens (ort/ort-sys rc.10, smallvec alpha.10), failed before compiler, and is retained. Corrected exact locked filename matching verifies314SHA256 archives without acquisition retry or lock change. Candidate strict all-target Clippy passed46s; only three new generated mock-child tests passed (128ordinaryexits, unconfirmed registration/admission, sticky cleanup failure after confirmed reaping). No actual OS child, installed runtime/model/GPU or old/full test suite executed. Shipping integration/independent review and original8350MB remain unaccepted.

Artifacts `iteration6-checkpoint.json`, `tracker-retirement-20261012` backups/diff/source hashes/failure/package/Clippy/new-test receipts; durable WSL `fileid-completion-runtime/tracker-retirement-20261012/{cargo-home,target,state}`. Metadata guide read beyond complete99lines retained without workload effects. Original index unchanged, no application publication, board16/34complete. Reflection prioritizes original-authority runtime integration and actual Deep handler/admission enforcement over speculative formatter replay. Final externally rerunnable acceptance/core/Apple/native/generation/performance gates remain open.

## 2026-10-12 — Native Deep regression found and fixed; Windows cache rebinding passes, formatter blocked

Ralph iteration5 addressed26/32. Dedicated generated-state GTK Deep fixture caught terminal transport status being replaced by idle capability messaging (assertion at deep_analyze.rs:924); failed source/log/state hashes and exact previous test binary retained. Added explicit terminal presentation ownership to DeepRun: finish owns the terminal label, begin resets ownership, idle update cannot replace an owned outcome. Runtime capability gates stay closed. Corrected-source strict all-target GTK Clippy passed, one new focused unit passed, and both exact ignored native Deep fixtures passed under installed Xvfb/GTK with empty generated settings unchanged. No actual backend/model/inference, old smoke or successful/full unit suite replay. Independent integrated review and broader native acceptance remain incomplete.

Windows reported fixture BOM/CRLF-only normalization has exact backup and unchanged-logical-text proof. First offline IPC assets rebind failed NU1004 because globally imposed win-x64 conflicts with the IPC test net8-only lock; project-shaped no-dependencies cache-only restore passed, existing verified packages reused, locks unchanged. Format now shows no encoding/line-ending/whitespace findings but still exits2: App design-time XamlCompiler.exe exits1 and66CS0246 follow. Generated formatter-only per-project RID alignment did not resolve it; logs and XAML input/output preserved. No diagnostic suppression, production-source workaround, successful compiler/contract/IPC/full-suite replay or format acceptance. Metadata inspection AttributeError (list-versus-map) retained separately without source/workload effects.

Evidence `iteration5-checkpoint.json`, `windows-remaining-close-20261012`, `gtk-terminal-status-fix-20261012`; prior failed binary retained under WSL `gtk-locked-recovery-20261012/retained-binaries`. Post-invocation archival failed because three ephemeral /tmp roots were absent (cause UNKNOWN); logs/settings hashes remain, not original temporary directories. Preserve state-retention-stop.json; archive future fixtures inside their original WSL invocation, without replaying accepted tests. Original Git index and dependency locks unchanged; no app source publication. Board16/34complete. Final externally rerunnable acceptance, authoritative shared core/Apple/generation/resource/performance/native/Store gates remain open.

## 2026-10-12 — Locked dependency recovery and focused Windows/GTK checks pass; format/native gates remain

Ralph iteration4 addressed26/32 and reflection. Owner requests using engineering judgment without routine prompts until complete; recorded authority preserves existing dependency/toolchain/privacy/license/publication limits. Original Git index SHA unchanged; no app source published. Windows official-feed isolated locked restore passed17.34s with four locks/central versions unchanged. Raw ZIP SHA512-versus-lock comparison failed34/34 and is preserved as an invalid signature-inclusive comparison. Explicit correction used installed SDK NuGet.Packaging signature-excluding content hashes plus independent raw archive receipts:34/34PASS. Metadata helper compiled against installed SDK only, no new package dependency. Changed fixture compiled32.09s/0warnings/errors; exactly one previously failing Chat contract passed1/1/0skipped withTRX. Historical IPC52 and UNKNOWN full app-suite result were not replayed or relabeled.

Format verify exit2 retained. Explicit two-file Chat policy BOM/CRLF correction has exact backups and unchanged-logical-text proof; initial edit-tool physical-byte proof failure retained before complete formatting rewrite. One authorized x64/win-x64 diagnostic format still exits2: now NativeWorkbenchCompletionContractTests.cs encoding/line endings and IPC test assets referencing missing old cache. No blanket formatting, CS0246 source fixes, successful compiler/test replay or format acceptance. Preserve scripts/package cache/helper artifacts/raw UTF16 and decoded logs/TRX under `windows-locked-recovery-20261012`.

GTK first invocation exited127 because MSYS converted the WSL script path; failure preserved, explicit invocation-only correction used MSYS_NO_PATHCONV=1 with same WSL/bash/installed Rust1.90. Official locked fetch passed;324downloadedarchiveSHA256 values match locks. Strict all-target GTK Clippy passed; only seven relevant new unit fixtures passed: readiness1/closedcapability1/timelinecontrols1/Deeptransportstatus4. Original Rust source/lock snapshot hashes unchanged. No full suite/old smoke/native GTK/ignored Deep fixture/inference acceptance. Preserve `/home/adamm/fileid-completion-runtime/gtk-locked-recovery-20261012/{cargo-home,target,state}` and `gtk-locked-recovery-20261012` source/hash/command/failure receipts. Root EditorConfig mistaken-read ENOENT also retained before correct discovered-path read.

Board16/34complete;26format and32independent/native closure remain. Next bounded fixture formatting-only correction/offline IPC asset rebinding and dedicated generated-state native GTK fixtures, without successful-check or second-smoke replay. Final externally rerunnable acceptance command still unestablished; runtime8350MB/core/Apple/generation/performance gates remain open. Aggregate `iteration4-checkpoint.json`.

## 2026-10-12 — Cache recovery blocked; locked official build-package acquisition authorized

Ralph iteration3 advanced bounded32/34 review and recorded reflection. Historical WSL target is missing, cause UNKNOWN; preflight stopped without compilation. Installed Rust1.90 remains. Owner authorized fresh isolated offline Cargo cache/output preparation using existing Windows registry; one-shot lock/hash preflight stopped with271missingarchive/indexentries before any copy/build/test/download. Failed script/result retained at `gtk-minimum-overlay-20261012/{seed_locked_cargo_once.py,locked-cache-seed-result.json,wsl-artifact-preflight-stop.json}`. Source cache listing is metadata only, not proof that all extracted sources are absent. No retry, lock changes or toolchain installation.

Existing Store/startup review: twelve sources frozen and ten match historical protected hashes. Complete tracked startup hunk read, XML parsing, Store VERSION consistency and referenced PNG dimensions passed. MainWindow.xaml contains separate workbench additions and must not be staged wholesale as startup-only work. Full source/dependency closure, projected publication compilation, native resource/XBF/Store/accessibility and CI acceptance remain pending; no app edits/source publication. Evidence `store-startup-review-20261012/{source-manifest,bounded-source-review}.json` and saved diff.

Owner then chose Allow locked build-package downloads: missing existing locked development packages from explicit official NuGet/crates.io feeds into generated isolated caches, versions/locks unchanged and hashes verified; align invocation RIDs with existing locks. No separate model/CUDA/vendor inference runtime, new dependency, toolchain or private-config acquisition. No downloads/restore/build/test/format yet under this authority. Next prioritize reproducible validation rather than more unverifiable implementation. Historical Windows NETSDK1004/NU1101/NU1004, IPC52/full-suite UNKNOWN, runtime8350MB and Linux second-smoke failures remain. Board16/34complete; no final externally rerunnable acceptance command. Authorization `locked-build-package-authorization-20261012.json` and reflection in `.ralph/fileid-completion.md`.

## 2026-10-12 — Documentation checkpoint pushed; minimum GTK Deep overlay integrated source-only

Ralph iteration2 advanced32/34. Created clean isolated publication worktree from original HEAD754f8b0 and branch `codex/fileid-completion-progress-20261012`. Reviewed only new `shared/docs/COMPLETION-CHECKPOINT.md`, explicitly distinguishing unpublished application changes from this documentation commit. Current-doc contract and staged whitespace passed; committed/pushed `a29f715575a9da61641464a9e54ac90efdbaec4d`. Original Git index byte hash unchanged; no dirty original source/history staged or main/release push. GitHub run query returned an empty list: CI NOT RUN, not green. Existing Store/startup/icon/parity source review/publication remains pending34. Publication evidence `publication-20261012/{local-commit-result,remote-disposition,ci-runs}.json` and push log.

GTK: exact reviewed Deep/runtime candidates hash-bound and backed up before minimum integration. Replaced Deep caption stub with reviewed fail-closed UI/status handling and retained original six-field schema1.8 payload/client. Thin native_runtime bridge imports only reviewed VLM_KIND/require_vlm plus closed-capability fixture; no unrelated ELF/config helpers, Settings, whole Workbenches/EngineClient or old DTO. Added nested Deep status helper and isolated fixture launcher/main module declaration. Both ignored Deep fixtures now require exclusive generated empty settings; original native fixture checks new unavailable text/closed Analyze/Cancel controls and reaches existing generated-event Deep regression helper after readiness. No inference/native run.

New/fully replaced Rust modules parse/format with rustfmt; launcher bash syntax and source whitespace passed. Original index unchanged. New source is integrated but NOT compiler/Clippy/test/native/independent-review accepted; remaining32 review/validation and all8 native acceptance remain open. Exact snapshots/patches at `gtk-minimum-overlay-20261012/integration-result.json`. Windows26 remains paused after failed authorized offline restore; no retries/downloads/completed IPC rerun. No final external acceptance command yet.

## 2026-10-12 — Continuation authorized; missing Windows assets/cache block verification; GTK source closure advances

Owner requested completion of all outstanding work and incremental GitHub pushes, including reviewed/validated existing branch work. Publication is authorized, but no commit/push has occurred. Board16/34complete; remaining gates are not accepted. Ralph iteration1 resumes26 and32 without rerunning IPC52.

PowerShell tool launch failed before execution; exact failure preserved. Under owner continuation, the same installed Windows PowerShell executable was invoked by absolute path through the shell tool. Changed-fixture project build stopped before compilation: NETSDK1004, missing `obj/project.assets.json`, exit1/0.77s. Prior App.Tests output is empty and app obj absent; cause UNKNOWN. Owner explicitly allowed one locked offline restore using existing local cache and generated config with no network feeds. It failed NU1101 (required packages absent) and NU1004 (Theme/IPC empty RID versus win-x64 lock sections), exit1/1.13s. Four lockfiles and central versions byte-hash unchanged. No downloads, dependency changes, tests or format; no retry. Earlier production build and IPC52 receipts remain historical, full app-suite final result still UNKNOWN. Evidence `windows-chat-integration-20261011/{powershell-tool-launch-failure,remaining-fixture-compile-stop,locked-offline-restore-result}.json` and logs.

Independent GTK source work: byte-backed up three original files; test-only event publisher now updates readiness before delivery for Ready/Failed/Exited, with a new unrun lifecycle fixture. Integrated only the exact reviewed timelineSample job-control closure, not whole candidate Workbenches/EngineClient or older four-field DTO. Unit fixture now checks all six timeline job states remain actionless. Native fixture asserts paused timeline controls absent, leaves its record paused, and moves persistence-only cancellation coverage to a separate synthetic catalogIndex record. No running index/model/timeline inference claim. Scoped source whitespace check passed; new GTK source/tests uncompiled/unrun, no native/WSL smoke or independent review acceptance. Compatible Deep overlay and native acceptance remain pending32/8. Evidence `gtk-test-closure-20261012/{before-manifest,source-result}.json` and exact snapshots/patches. Original8350MB UNKNOWN/tracker, Linux second smoke, Apple/native/core/generation/performance gates remain open.

## 2026-10-11 — Todo status refreshed; overall parity unfinished

Owner requested status/todo update only. Board now16/33complete,17remaining and0active; paused partial work no longer shown as actively running. Task25 explicitly Windows Chat-only integration,33 source-only fixture/wrapper correction complete. Next priority26 remains partial/blocked: clean build and IPC52 retained; corrected fixture uncompiled/unrun, final app-suite receipt/lifetime UNKNOWN, format unrun. GTKtestoverlay, Deep scope/admission, runtime8350MB/trackerP2, generated Chat/timeline/media acceptance, Rust relocation/Apple hosting and native/performance gates remain outstanding. Prior verbose todo history saved before cleanup; no execution or source changes implied by this status refresh.

## 2026-10-11 — Chat fixture and wrapper corrected; no further execution

Owner selected **Correct fixture and wrapper only**. Saved exact two-file byte backups, new deltas and hashes. Chat source-contract fixture now bounds `ChatAsync` before `SendChatWorkbenchAsync`, asserts a nonempty range and retains the no-send-registration-removal assertion; read-only history cleanup no longer enters its slice. Scratch `verify-offline.ps1` scopes `ErrorActionPreference=Continue` around native invocation/exit-code capture and restores the prior preference afterward. Other16 integrated paths remain byte-identical; no production behavior changes. Task33complete ONLYsource correction/metadata. Corrected fixture uncompiled/unrun, wrapper unexecuted; no build/test/format/process inspection/intervention. Task26incomplete; prior clean production build/IPC52 receipt retained, app final suite result and owned test-process termination UNKNOWN. Evidence `windows-chat-integration-20261011/{fixture-wrapper-backups,fixture-wrapper-source-result.json}`. Further execution requires explicit authorization; no completed IPC rerun. All earlier failed commands/source incidents and GTK/native/runtime blockers preserved.

## 2026-10-11 — Windows build passes; Chat contract fixture/test delivery blocked

Owner approved **Correct invocation and continue**. Corrected offline solution build without RID passed in25.36s,0warnings/0errors; original NETSDK1134 attempt preserved. IPC suite52passed/0failed/0skipped withTRX. App suite reported `NativeWorkbenchCompletionContractTests.DispatchAndChatSendObserversSurviveOnlyUiAwaitCancellation [FAIL]`. Source inspection identifies the fixture's ChatAsync→CatalogSearchAsync range also includes the mechanically separated non-send history helper, whose request-registration removal is legitimate; fixture boundary correction needs separate source authority, not weakening send ownership.

PowerShell `ErrorActionPreference=Stop` converted native stderr into `NativeCommandError` before test-result metadata delivery. Bounded artifact read found only IPC TRX; final app summary/TRX and owned test-process termination **UNKNOWN**, not inspected/intervened. Stopped: no further source changes/build/test retries/format/native work. Task26incomplete; integrated17paths/backups remain. Exact evidence at `windows-chat-integration-20261011/app-test-stop.json`; ask narrow fixture/harness correction and separately scoped remaining execution/lifetime evidence. Do not rerun completed IPC52 or claim full app-suite acceptance. GTK/native/runtime8350MB UNKNOWN/P2 and historical failures unchanged.

## 2026-10-11 — Windows Chat integrated; offline build invocation stopped

Owner authorized **Recover metadata and continue** after the preserved truncated-manifest failure. One bounded local parse passed. Parent prepared backups and applied17 Windows Chat-compatible paths: guarded Chat view/state/policy/revision/send ownership, dispatch/FIFO helpers, Chat-only client routing/retirement, ControlButton seam and scoped tests. Reviewed non-send helper mechanically renamed `SendChatWorkbenchAsync` so original Tools/Catalog routing and behavior remain unchanged; only4 Chat source-contract fixtures extracted. Exact integrated bindings passed;586 protected sources and Git index unchanged at binding. No IPC/backend/dependency/GTK/Apple/perf imports. Task25complete for this Windows-only integration, not native acceptance.

First offline solution build exited1 in0.50s with `NETSDK1134`: solution-level `RuntimeIdentifier=win-x64` is unsupported. Stopped before compilation; no tests/format or automatic retry. Task26stopped. Raw PowerShell UTF16 log/result retained at `windows-chat-integration-20261011/{offline-build.log,offline-build-result.json,verification-stopped.json}` alongside backups/source bindings. Request one build-command correction removing only the solution-level RID, then pending offline cached verification; no source correction or broader execution implied. All GTK/native/runtime8350MB UNKNOWN/P2 gates and historical failures unchanged.

## 2026-10-11 — Windows Chat integration authorized; preparation stopped

Owner selected **Integrate Windows and verify offline**: parent-only backed-up reviewed Chat-compatible minimal hunks, preserving schema1.8 and unrelated dirty work, then cached offline headless .NET verification. Preparation stopped before backups/source changes: parsing the prerequisite manifest returned `SyntaxError: Expected property name or '}' in JSON at position 51160 (line 1477 column 2)` because the read-tool result was truncated. No retry, integration, build, tests or format execution. Earlier lookup of the absent original `NativeWorkbenchCompletionContractTests.cs` also retained; candidate Chat-only test subset remains unprepared. Failure saved at `windows-chat-integration-20261011/preparation-stopped.json`. Task25 stopped again,26 not started; explicit bounded metadata-recovery continuation required. No Tools/Catalog/IPC/backend/GTK/Apple/runtime scope expansion; prior source reviews and all residual native/runtime blockers unchanged.

## 2026-10-11 — NEW-delta source candidates disposed; GTKtestoverlay stillBLOCK

Workflow `820f601b-743a-41b9-8a03-5eefef492736` bothchecked supportedreports/fulloutputs/metadata/receipt read; no supervisorrequests. Windows `f75484e1-19bb-49f1-888a-bc39276a63a0`: sixpath NEW guardedChat/ACK/citation source delta **OK with notes/noissues**, parentadmits exactfrozen candidateONLY. ReviewerinitialmistypedpathENOENTthen correctprovidedsource read retained, no authored source/execution. GTK `c124b7c9-e7bc-4191-9b34-78212d31d980`: fivepath NEWproduction source **OK with notes/noissues**, minimalDeep testoverlay/broaderWorkbenches integration **BLOCK**: P1originalnativefixture timelineCancel lookup conflicts unaccepted controls; missingTEST-ONLY originalpublish readinessadapter. Wholecandidate EngineClient's unchangedfourfieldtestliteral notactualsixfieldcompatible and excludedfromminimaloverlay. Do NOT weakenproductionguards or importwholeTools/Catalog/IPC/EngineClient byimplication. Tasks28/29/30completed onlybounded sourcecandidatecorrection/review/parentdisposition; alloldfailedworkercriteria remainFAILED. SeparateTask32unapprovedGTKtestclosure tracks residualblockers. Originalsourceapply/build/test/native/model/WSL/inference/acquisitionabsent; Tasks25stopped/26notstarted. Exactdispositions/reports at `parent-metadata-recovery/parent-consumed`; original8350MB UNKNOWN/BLOCK/runtimeP2deferred/historicalincidents unchanged. Next step needs explicit scopechoice, no silentintegration.

## 2026-10-11 — Parentmetadata recovered; NEW-delta reviews approved

Owner selected **Recover metadata and review**. ParentONLY metadataassembly PASS on firstinvocation, safe heterogeneous selectors: sixWindows afterhash/beforeafter/newdiff/hunks/missing localprotectedpostchecks captured; shared109GTKfrozen checks RETAINED/notrerun.216previouslyunbound originalfrontend snapshotpins bound. KnownDeep test-only readinessadapter and combinednative timelineCancel fixture conflicts explicitlyrecorded/unresolved; no sourcechange/mergehunkapply/testworkload. Exact artifacts at `prerequisite-fix1/parent-metadata-recovery`; Task31complete onlymissingartifactassembly. Validated twofreshnative NEW-delta source-only reviews Windows/GTK; Task29inprogress (recordbeforelaunch). Oldwriter/continuation run/criterion failures allremainfailed; report/checksuccess not model/runtime/native/integrationacceptance. Tasks28/30incomplete sourceacceptance,25stopped/26notstarted. Reviews restrict to6Windows/5GTK newly changed paths and immediate still-uninspected interactions, not completed old sourceinspections/test reruns; protectedactualschema1.8/no backend/Tools/Catalog implicitadoption. Sourceintegration/native/model/WSL/compiler/build/format/tests/inference/acquisitions absent, original8350MB UNKNOWN/BLOCK/runtimeP2deferred/historicalincidents intact.

## 2026-10-11 — GTKcontinuation partial byte-bound source; closure metadata stop

Workflow `051ba053-2eb0-453c-ab1f-9df1ff380528`/retained-new child `08cf566c-7ef4-482c-92b7-5935e8638a4e` failed criterion1: fiveallowed GTKpaths corrected, sixnew/oneupdated inlinefixtures UNRUN. Writer completed exact fivebefore/after snapshots/hashes/29hunks plus109frozen/129localprotected checks/newwhitespace; then remainingclosure Pythoncommand failed KeyErrorlane (heterogeneous prior manifest). STOP/no retry; full savedpartialhandoff/metadata/receipt/disposition consumed/preserved at `gtk-continuation/parent-consumed`. No pending supervisor requests. Sourceproof scopedwriterchecks only—not review/compiler/nativeacceptance. MinimumDeep declaration inventory names test-only Ready adapter missing; unowned combinednative fixture still expects unavailabletimelineCancel. No unownedsourcechange inferred. Windows6partialpaths still lackafterhash/diff/postchecks and unreviewed. Allsource originalapply/integration/build/test/native/model/WSL/inference/acquisition absent; task30/28incomplete,29notstarted. Recommend explicit parent-only metadata consolidation, no newsource edits or repeatedworkers/inspections/tests; then independently review onlyNEWdeltas ifauthorized. Bothfailedrunstatuses preserved; runtime8350MB UNKNOWN/BLOCK, trackerP2deferred/historicalincidents intact.

## 2026-10-11 — GTKone-continuation approved; Windowspartial stop preserved

Owner separately chose **Authorize one GTK continuation**: same retainednative worker/existing sourcebrief/exact absolute auditpath, no oldinspection/testreruns; Task30inprogress. Validated onechild workflow `prerequisite-fix1/gtk-continuation/workflow.js`; this record beforelaunch. Originalworkflow finished `bounded_prerequisite_source_or_delivery_blocker`, twofailedwriters/zero reviews; bothsaved handoffs/metadata/receipt fullyconsumed/captured. Windowslate native steering DIDarrive: one correctedmetadata getpredicate call passed, six allowed Chat source/test paths edited, then new unsupported rglookahead query failed; STOPagain before afterhash/diff/whitespace/protectedpostchecks. Failedcriterion1 unchanged, partialdelta NOTaccepted, no Windowsfollowup authority inferred. New fixtures unrun/uncompiled; original appsourceuntouched. GTKprevious noedits failure preserved; fresh GTKcontinuation only. HoldTask29reviews untilboth exact sourcehand-offs available; Task28incomplete,25stopped/26notstarted. No inference/native/model/WSL/build/test/acquisition/integration; runtimeP2deferred/8350MB UNKNOWN/BLOCK/historicalincidents retained. Evidence in `prerequisite-fix1/supervisor-preparation-failures` and `gtk-continuation/authorization.json`.

## 2026-10-11 — Source-preparation failures; GTK stopped without edits

Workflow `9c3f4aba-adfe-4a30-8a2c-3a1e77533637`: GTKworker `b9c56145-6f9e-44bf-8d2a-9226af546fb8` guessed review-root auditpath (ENOENT), stopped pre-edits, contact_supervisor timed out; criterion1not-satisfied/failed handoff fullyread/preserved. Parentverified correct `prerequisite-review/parent-consumed/contract-path-audit.json` and clarified brief absolutepath only. Native reply request `4db528eb-0e79-40db-82e1-5d4ea3687815` foundnopending; no GTKresume/retry. Windowsworker `05fc5872-dec8-40c0-a849-e961a87eb76e` metadata predicate KeyErrorlane (manifest has nonlane records), pre-edits. Parentauthorizes only predicateget plus exactlyone metadata invocation under existingsourceauthority; native reply `08522a4a-c6c2-4bde-9eaf-fbf5c357d3b3` foundnopending. Same-live-native steer `c8609130-5ba5-4698-802f-a56a37ef0410` queued; delivery/execution notconfirmed. Parentcodemode tools.subagent TypeError madezero calls, preserved; directnative status/control per notification guidance, no CLI/profile substitute. No exposed intercomtool found; no routingcause inferred. Reports/routinglimits in `prerequisite-fix1/supervisor-preparation-failures`. Reviewstage remains blocked byfailedwriter; no sourceapply/test/native/WSL/model/inference/acquisition/newchild. Tasks28/29uncompleted; originalfailure metadata remains failed. Fresh bounded continuation requires explicit approval.

## 2026-10-11 — Bounded frontend correction authorized; no integration

Owner chose **Correct Windows and GTK sources**: two isolated tightly coupled frontend seams, then independent NEW-delta source review and only still-uninspected GTKclosure assessment against exact original. Tasks28/29inprogress. Packet `hardening-integration-20261011/prerequisite-fix1` freezes118input/actual-original source records plus protected engine/schema/DTO manifests; validated native4child writer→reviewworkflow. Windowsowned Chat-only gate/ACKidentity/historycitations and authored unrun fixtures; GTKowned startupvalidation/unavailableDeep/timeline/summary guards/actualschema1.8 None literals with preserved captions/errorownership/isolation. Optional extra GTKpaths need parentauthority; no wholeTools/Catalog/backend/DTO/entrypoint changes. No tests/build/format/compiler/app/native/model/WSL/smoke/inference/acquisition/privateconfigs or originalsourceapply allowed. RuntimeP2deferred/8350MB UNKNOWN/BLOCK and incidents unchanged. Current record before launch; parent acceptance required after full saved handoffs.

## 2026-10-11 — Prerequisite reports consumed; integration still stopped

Workflow `588ed53d-8f3c-4868-a160-3744f913adf6` all3 checked supported reports read fully from status metadata (advertised output files empty/preserved; full manualNotes/report captures saved). No pending supervisor requests. Task27source review/triage complete, not merge acceptance. Apple new3consumer/package scope **OK with notes**: eight cumulative source/test paths required, unchanged package/lock;20Swift fixtures/Maccompile/native gates unrun. Windows **BLOCK**: unsupported generation/Stop claims, ACK drops presentation correlation, history refresh drops citations; preserve originalschema1.8 DTO, minimal corrected Chat-only closure—not wholeTools/Catalog copies.

GTK **BLOCK/incomplete** reports global optional-runtime startup regression, loaders/validation mismatch, early-error stranded ownership and unsupported timeline/summary controls. Its claimed original-contract delivery failure is not substantiated: parent independently verified all5 snapshots byte/hash-match actual original.21relative engine lookups were from older Linuxworktree cwd, mislabeled currentoriginal; actual original Deep DTOsixfields vs olderbranchfour. Preserve exact stopped report and source attribution evidence; candidatefourfield literals are missing actual originalschema1.8 fields, not a broken snapshot. GTKtest-only/actual-original backend closure remains incomplete. Parent source/hash audit only; no reviewer rerun, fixes, apply/build/native/WSL/model/acquisition. Captures/disposition at `hardening-integration-20261011/prerequisite-review/parent-consumed`. Task25still stopped,26notstarted. Runtime8350MB UNKNOWN/BLOCK, trackerP2deferred and all historical incidents unchanged. New corrections need explicit authority.

## 2026-10-11 — Owner authorizes NEW prerequisite-only source reviews

Owner selected **Review prerequisite closure** after integration stop. New3-lane read-only Windows/GTK/Apple scope inspects previously unreviewed cumulative support/consumer/back-end contracts, not completed narrow deltas. Parent froze459 text source/original-contract records (no models/private settings) and validated native workflow; explicit authorization/common scoped prompts under `hardening-integration-20261011/prerequisite-review`. Task27in progress. No source applied/tests/build/native/WSL/inference/acquisition; checked reports must contain honest not-run evidence. Review must give exact minimal merge closure and source/backend guard blockers before any apply; runtimeP2 stays deferred and8350MB UNKNOWN/BLOCK. Originalfailed statuses/incidents unchanged; parent retains integration/architecture/records. No source-review child launched at this record point.

## 2026-10-11 — Integration approved, stopped BEFORE apply on unreviewed prerequisite closure

Owner approved **Integrate and verify Windows offline**: reviewed compatible frontend/harness files plus reviewed prerequisites only; stop on dirty conflicts/unreviewed dependencies; isolated cached .NET checks after safe merge, no native/model/WSL/GTK/Mac/smoke/acquisition/commits. Parenttasks25/26 created; dirtyoriginalpatch/status and exact13before/base/candidate copies captured. All13 texts are baseline-match/safe-new, but NOT a standalone dependency closure: original Windows lacks persistent ChatSend/generation-aware ChatAsync/ControlButton completion prerequisites; GTK lacks native_runtime/Deep dispatch; Apple original has no AtmosphereTimeline/pause consumers. Earlier full completion sources have saved writer/test evidence but no accepted cumulative prerequisite review. Narrow recent P1/new-diff reviews cannot certify the earlier FIFO/ownership/backend/consumer layer. Stop condition honored: NO source applied, NO build/test started, no guard enabled.

Preparation helper exit1 cp1252 UnicodeEncodeError writing BOM-containing C#diff preserved without source changes; parent reported and made one scratch-only UTF8 serializer correction with separate attempt2 outputs under existing preparation authority. Attempt2 metadata succeeded; original failure stays failed. Full backup/compatibility and blocker evidence under `hardening-integration-20261011`; task25blocked,26notstarted. Next requires explicit prerequisite-only source-review/disposition, not copying missing layers or assuming checked narrow reviews accept all earlier changes.

## 2026-10-11 — Bounded source corrections accepted as candidates; all pass2 reports consumed

Consumed all8 saved full outputs/metadata and aggregate receipt of `a1f5f3c6-db07-4291-95a9-814018c57d5e` (`bounded_pass2_source_reports_need_parent_disposition`). Four report-only retained redeliveries and two NEW-diff source reviewers now have checked delivery using honest nonempty not-run ledgers; original four failed review statuses remain failed. No original inspection/test rerun, no invented execution. Both writers remain checked/review-required in SDK; parent SOURCE disposition is separately recorded, not a historical host-status rewrite. No pending supervisor request.

Fresh motion reviewer5adec3bb: OK-notes, current-local-reason/deferred-native schedule selection and previously-active live-detach versus terminal suppression source corrected;5newfixtures/20totalSwift authored allUNRUN. GTK reviewerb810606b: OK NEW fixture prep, explicit isolated-XDG/empty-settings guard beforeGTK/private settings, generated-state standalone launcher authoredUNRUN, prior assertions/production preserved. Windows/perf retained scoped source reviews remain OK-notes. No compile/native/render/AT/profile/performance/integration claims.

Parent verified13 actual current source hashes against retained candidates, captured immutable bytes and confirmed four empty indexes without executing tests/native workloads. Accept13 files as **bounded SOURCE candidates only**: Windows3paths/19priorfocused tests; perf2paths/16priorfake tests; GTK3paths/4priorWindowsSTD tests plusunrunfixture/launcher; motion5paths/20unrunSwift fixtures. Tasks20/23/24 completed ONLY at source scope. Evidence `hardening-wave1/repair-pass2/parent-consumed/{parent-disposition.json,bound-source-manifest.json,bound-sources/,workflow-receipt.json,...}`. No source applied to original, no staging/commits/acquisition/publication.

Broader parity/core integration/combined checks/native hardware still pending. Runtime original8350MB causeUNKNOWN/nativeBLOCK and trackerP2 deferred; originalnpm effects/Linuxsecondsmoke/runners/rejections preserved. Bounded correction authority excludes integration and new native/model/WSL checks; next-step disposition must respect those boundaries, not infer extra authority from checked reports.

## 2026-10-11 — Owner approves pass2 source corrections and report-only native delivery

Owner selected **Continue bounded corrections** after the9-child BLOCK was read and reported. Approved ONLY motion2P1 scheduling corrections plus isolated GTK fixture/standalone-launcher source preparation, report-only redelivery from four exact retained completed inspections, and independent review of newly changed source. No old inspection/test reruns or native/Swift/GTK/WSL/app/model/launcher execution; runtime tracker P2 remains deferred. Truthful nonempty `not-run` declarations record nonexecution, never reviewer command/test success; failed original acceptance metadata remains failed. No gate disabled/native acceptance inferred.

Frozen pass2 baseline captures five motion sources, GTK Deep source and absent optional launcher, with exact hashes/bytes/unstaged proof in `hardening-wave1/repair-pass2/inputs`. Common/exclusive briefs, explicit authorization and validated native `workflow.js` prepared; tasks23/24 in progress BEFORE launch. Same retained writer/reviewer profile/model/tool contracts; isolated source writers and report-only readers (no live-source reads) may overlap safely. Source artifact checks only; all authored fixtures remain unrun. Parent alone owns final exact-byte integration/records/policy/admission. No source correction launched at this record point, no source integration/staging/commit/acquisition/publication.

## 2026-10-11 — Four candidate handoffs saved; fresh source bugs and review evidence-gate mismatch

Workflow `06da6bd3-ef4d-4551-b754-972c9984738e` ended `hardening_new_review_or_delivery_blocker` with9children: four writers/read-only runtime reviewer complete; four fresh reviewers failed host acceptance for `commands-run evidence missing from child report`. All reports/handoffs/metadata and aggregate receipt read/preserved. Supported JSON fields parse now, but parent explicitly selected checked-level review while prohibiting execution; minimum SDK gate combines commands-run, and all four truthfully returned empty arrays. Runtime reader used one honest `not-run` declaration (no commands executed) and passed that evidence gate. No invented execution, lowered native gate, reviewer rerun or relabeled failed acceptance.

Windows candidate3paths: cached headless build0warnings/errors,19focused tests (13new), targeted format0. Perf2paths:16fakeEngine tests. GTK2paths:4existing-Windows-rustc STD-only production tests; authored GTK fixture unrun. Motion5paths:9newSwift fixtures/15totalunrun; separately authorized one corrected artifact-only delivery succeeded after preserved bytes-literal SyntaxError/no-change edit mismatch. No source/check-suite reruns during delivery. Independent source findings: Windows/perf OK notes/no issues; GTK P2 fixture must require isolated disposable XDG/empty-settings startup (no private settings or guard weakening); motion BLOCK2P1—local resume evaluates scheduling from old non-observable clock before onChange, and live native detachment removes deferred inactive scheduling publication for a still-mounted timeline. Source clock arithmetic tests miss those schedule invalidations. Task23/24 recorded, not launched. Runtime tracker P2 remains separately scoped task22; original native failureUNKNOWN/BLOCK.

All new source reviews are independent evidence, not successful host acceptance or native/integration acceptance. Parent has stopped new launches pending explicit handoff/correction disposition. Nothing integrated/staged/committed/acquired/published; no extra inference/WSL/native tests/smoke. Captures, original host rejection metadata and parent disposition in `hardening-wave1/repair-pass1/review-delivery-failure`; current24-task board retained. No remaining work from this workflow presumed active after aggregate receipt.

## 2026-10-11 — Perf/GTK candidates delivered; runtime source notes and motion serializer pause

Consumed new perf (`61f9158b`) and GTK (`76d9aabe`) handoffs and runtime source/evidence reviewer (`99b47768`) report under workflow `06da6bd3-ef4d-4551-b754-972c9984738e`. Corrected report schema delivers: writer metadata is checked/review-required, reader metadata checked. Perf changes two owned scripts, primes every measured query even at zero/low extra warmups, validates required response/hit fields and reports16 passing fake-engine tests (1.405s), not real speedup. GTK changes Deep source plus STD-only presentation helper; four actual-production helper tests passed with existing Windows rustc1.96, while authored GTK event fixture/full app compile/native gates remain unexecuted. Both NEW-diff reviews are pending; no integration.

Runtime reviewer assesses original five P1/integrity P2 fixes at source level, source-only OK-with-notes but merge/native BLOCK: original8350MB cause UNKNOWN. New P2 at native_process.rs:118 retains confirmed clean process records until shutdown, increasing lifetime state/scans; task22 records a separately unapproved correction scope preserving unconfirmed/fault evidence. No model/test execution by reviewer.

Motion worker `f24a6df4` paused on scratch serializer SyntaxError (em dash in bytes literal, before execution); five source edits and source/artifact checks remain preserved, not Swift/native validated. Parent inspected script/log/checks and answered native supervisor requests681f685c andf09fa5bf within existing artifact-delivery authority: preserve failed script/body/log, correct ASCII literal/report wording, nonexecuting syntax/text validation, and ONE corrected delivery invocation only; no candidate edits/check-suite reruns/native work. The subsequent exact-text mismatch made no change and did not consume the authorized invocation. Any invalid preparation/failed invocation stops/reports. Stale attention notification followed an already delivered reply; no duplicate revival/interrupt or protocol substitution. Windows/motion final handoffs and all NEW-diff reviews still pending. Durable parent candidate/gate/permission record under `hardening-wave1/repair-pass1/scratch/parent-completed-candidates.json`.

## 2026-10-11 — Owner approves bounded corrections with strict future handoffs

Owner chose **Continue with bounded repairs** after the six report-schema failures were reported. Preserve all original rejected runs and recovered responses; new native handoffs use only supported acceptance-report root fields, with source verdict/metadata inside manualNotes, not extra JSON keys. No review reruns or further inference/native runtime execution. Prepared four exclusive source-correction scopes: Chat history presentation revision; GTK retained-error transport/cancel presentation; deferred identity-safe atmosphere publication; honest per-query warm priming/contract-shaped fake fixtures. Frozen exact current inputs (10 existing paths,5 allowed new paths), source bytes/hashes, dirty patches and unstaged proof are under `hardening-wave1/repair-pass1/inputs`; all heads remain754f8b0. Allowed checks are cached Windows headless focused fixtures, Python stdlib fakes, optional actual-production STD-only GTK presentation logic via existing Windows rustc; Swift/GTK/WSL/native rendering gates remain unexecuted.

Four original retained writer sessions are available and terminal; validated `hardening-wave1/repair-pass1/workflow.js` will resume them through the same native model/tool contracts, plus a NEW read-only runtime source/diagnostic-evidence review and subsequent independent new-diff reviews. Runtime stays BLOCK, original8350MB cause UNKNOWN; broader source cleanup remains separately scoped. No source correction launched at this record point, no integration/staging/commit/acquisition/publication. Parent task20 in progress; authority recorded in repair-pass1/authorization.json.

## 2026-10-11 — One diagnostic passed; five source reviews recovered after report-schema rejection

Consumed `3d0948f1-f726-48ec-8dce-2403cc7d7453/classification/resident-once.md` in full. Offline library-only compilation passed in17.741s; exactly one unchanged ignored resident regression passed in8.878s wall/8.64s harness (1passed,499filtered). Diagnostic captured native fixture PID10668, `Inference cancelled`, no tracked unreaped cleanup, and all scheduler counters0; final shutdown passed. No source/lock edits or follow-on execution. **Original8350MB/70.01s failure remains UNKNOWN/failed; runtime NOT accepted.** Current old exported fixture also contains CPU override; neither its historical identity nor causal effect is established, so do not blame/root-correct the original failure. Parent disposition saved under `scratch/runtime/classification-once-20261011/parent-result-disposition.json`.

Five hardening reviewers completed, but advertised output files are empty and retained metadata says acceptance rejected: parent requested unsupported top-level review JSON fields, which reviewers placed inside `acceptance-report`. Parent stopped new launches, recovered exact final responses from retained transcript lines and preserved the host rejection in `hardening-wave1/retained-review-captures`, without rerunning reviewers. Raw source verdicts: Apple controls/media OK-for-source-only; Apple motion/GTK/Windows each BLOCK on one P1. Parent read source paths confirming synchronous representable callbacks mutate SwiftUI State; GTK transport terminals overwrite latched actionable errors; deferred Chat history redraw can replace a newer accepted send terminal. No review transport, integration, native/AT/rendering or performance acceptance is inferred from completed notifications. Sixth harness review `29a9814a-c2a3-485c-8eb0-ec7bc1afc4c0` is now recovered/read from transcript line102, with the same host schema rejection. Its source BLOCK adds P1 warm-labelled sample contamination at supported zero/low warmups (only Family primed), and P2 contract-invalid positive fake responses accepting malformed hits. Four candidate P1s/one P2 now scoped; all six original reports remain rejected, despite workflow aggregate `ok=true` and empty outputs. Parent source-audit task19 completed only as recovered-data triage, not native/review-transport acceptance; task20 remains not launched. New parent tasks20/21 scope bounded corrections and reconcile adjacent app risks; duplicated Theme control suggestions are already addressed in the separate controls candidate. Delivery/schema failure stays preserved; future native handoffs require supported report fields and explicit disposition, not relabeling these runs successful.

## 2026-10-11 — Owner expands app refactoring authority; source-only hardening review

Owner explicitly permits broad app rewrites to harden behavior, improve performance and clean the codebase. Apply within the established Rust-core/native-client architecture and retained in-process Apple adapter decision; no new dependencies/acquisitions, private inspection, destructive migration, publication or expanded native/model execution. Start six independent source-only reviews of saved Windows/Linux/media/Apple-motion/Apple-controls/harness candidates and adjacent app risks; these fresh reviews never launched in recovery2. Prioritize concrete correctness/lifetime defects and bounded simplifications, with measured performance/native UI gates before acceptance. Preserve all source and incident bytes; reviewers do not edit files or rerun builds/tests/apps/models.

Separately, corrected one-test classification workflow `3d0948f1-f726-48ec-8dce-2403cc7d7453` launched after script validation and explicit correction approval. It remains the sole authorized native/model execution and must stop afterward; no diagnostic result yet. Earlier `e17e75f2` launch remains failed. Authority/TODO packet: `hardening-wave1/authorization.md`, parent task19. Broad permission is not a claim of perfect behavior, speed, native rendering or release readiness.

## 2026-10-11 — Classification launch rejected before child dispatch

Parent workflow `e17e75f2-3b80-4ccd-b42c-f495d5ffbbc5` failed before dispatch: parent incorrectly supplied `outputMode: file`; valid values are `inline` and `file-only`. The failed receipt has complete child inventory, an empty runIds array and no child run ID/output. The authorized classification test was not dispatched. Parent read the receipt, found no pending supervisor requests, stopped and preserved `scratch/runtime/classification-once-20261011/launch-rejected.json`; no silent retry or protocol/model/CLI substitution. Corrected same-native launch requires owner disposition under the stop/report recovery rule. No new runtime evidence or acceptance; earlier failures and candidate bytes remain preserved.

## 2026-10-11 — Recovery2 blocked; owner approves one instrumented classification test

Workflow `d5871f1f-fc06-4301-8163-94833b1b4c7b` completed with `same_native_recovery_execution_blocker`: runtime child `231d3aff-9b06-4da0-b112-692282082944` failed acceptance (`criterion-1` not satisfied); three native candidate writers completed. Parent read the saved runtime handoff in full. None of the seven fresh reviewers launched. Retained evidence cannot classify the 8350 MB cancellation result because returned cleanup error/native PID were not printed; PID54068 is a Rust test thread, not native ownership evidence. Runtime produced a separately hashed, unexecuted test-only diagnostic (resident.rs SHA256 `8caaf229fc2eb1c6beed8c1ee01bb426b9d2d09f0227a0800b277a2acab48f2c`) without changing assertions; no subsequent inference/WSL checks occurred. Other four repair files retain their tested hashes.

After parent reported the blocked outcome and asked explicitly, the owner chose **Run one bounded classification test**. New activity is limited to offline compilation and one exact ignored Windows resident lib test using the same approved server/models, generated fixture and correctly rooted isolated CPU settings, then stop for disposition. No automatic retry, fallback, WSL/handler/CLI/full-suite checks, fix, unconfirmed lease release or unrelated-process intervention. Original failure, source and binaries remain preserved; a diagnostic result does not retroactively accept the failed workflow or runtime. Authority/brief recorded under `briefs/runtime-classification-once-20261011.md` and `scratch/runtime/classification-once-20261011/parent-authorization.json`; no execution result yet.

## 2026-10-11 — Three native candidates saved; resident runtime regression blocks acceptance

Consumed recovery2 handoffs for `perf-harness` (child `cfec76c4-0986-41bd-971c-f175961b855a`), `apple-accessibility` (`2c80a7aa-4168-4bc7-8cd9-1a6adc420472`) and `apple-motion` (`7fe56e45-5034-4c80-aa3f-e146511871fd`) under workflow `d5871f1f-fc06-4301-8163-94833b1b4c7b/recovery2/handoffs`. Benchmark candidate changes two scripts and reports 14 passing stdlib fake-engine tests, with process trials/warmups/exact identities/per-query samples; no actual benchmark/performance comparison. Control candidate changes only Theme.swift; motion candidate changes six owned files and authors six unexecuted Swift tests. Both Apple candidates have only source/artifact checks, no Swift/native/render/accessibility/profile acceptance. Fresh review and integration remain pending.

Runtime worker `231d3aff-9b06-4da0-b112-692282082944` reports final-byte Windows offline unit/focused/full tests, strict Clippy and actual canonical CLI check passed, but the subsequent real resident regression failed without retry: `installed_verified_runtime_reuses_session_streams_and_cancels` expected `memory_mb=0`, observed `8350` after 70.01s; cancellation returned an error and active model was None. The returned cleanup error was not printed, so neither a native termination timeout nor an original accounting defect is established. Parent read the failed log and test source, then answered supervisor request `f0d68b18-a8e4-4ace-ba18-98a6e9d02cfd`: only retained-evidence/current-code and redacted exact fixture-owned process classification, no inference retry/WSL checks/unconfirmed release. Optional owned diagnostic source edits are unexecuted/separately hashed candidates, not a rerun. If the error cannot be recovered, return a blocked handoff requiring explicit instrumented-run disposition. Failed log/disposition are under `scratch/runtime/fix-pass1/byte-bound`; no acceptance or cleanup success is inferred from hidden model state or unit passes.

## 2026-10-11 — Owner authorizes same-native runner recovery

Owner explicitly selected recovery through the existing native subagent protocol, not a direct/CLI/model fallback. Doctor reports current async/filesystem/supervisor paths available; runner PID 26980 is absent and bounded Windows/WSL owned-path checks found no attributable runtime process. Retained stderr is empty, so disappearance cause is unestablished; pending terminal descriptors are not successful reap receipts. Recovery disposition is saved under `runner-failure-20261011/recovery-disposition.json`.

Workflow `d5871f1f-fc06-4301-8163-94833b1b4c7b` resumes the retained runtime fix session and relaunches only the three untouched native/UI/performance single-seam candidates, then requests fresh inline reviews of all four core candidates and three native candidates. Parent alone owns visible TODOs, records, architecture and integration. Existing acquisition/no-cleanup/no-publishing/native-validation restrictions are unchanged. Another infrastructure failure means stop/report rather than silent retry. Current launch is active, not implementation/review/parity acceptance; completion notifications are the revisit trigger. Answered two live Apple-motion supervisor asks with the exact existing `native-wave1/common.md` and `native-wave1/inventories/performance-gates.json` paths; clarified the packets and preserved the ENOENT discrepancy rather than creating substitutes.

Parent scope primitive subsequently passed six standalone Windows and six standalone Linux Rust-1.90 tests with warnings denied, generated fixture directories only, literal directory boundaries, bounded positive selections, empty-selection semantics, Windows kernel ordinal/UNC/verbatim comparison and actual Linux symlink/alias/retarget cases. Final logs are `parent-deep-scope/windows-tests-final.log` and `/home/adamm/fileid-completion-parent-scope-20261011/tests.log`. It remains unregistered and not production scope enforcement; full crate/handler/admission/current-root checks, fresh review, native UI wiring and Mac validation remain gates. No model/real benchmark/heavy build was used for these standalone tests.

## 2026-10-11 — Runner disappearance blocks current workflows; candidate sources preserved

Status inspection reports both workflows `53652b69-9372-46ed-ac91-e5f345fd2f44` (native wave) and `aeb00f8b-3a90-4138-b2bc-c3403827d36e` (core fixes) failed: `Async runner process 26980 exited or disappeared before writing a result. Marked run failed by stale-run reconciliation.` Three native writer runs have no persisted resumable child session; hash comparison shows all three worktrees unchanged from their frozen dirty inputs, with no new source paths or staged files. Runtime fix child `5aa79136-afb0-4c9d-b024-020a3565fd14` is failed with a retained resume route; partial dirty sources are captured, not accepted. Linux/Windows/media implementation handoffs remain complete but unreviewed; the fresh-review stage did not run. Stop dependent work and obtain explicit recovery disposition rather than silently restart/fallback.

Captured statuses, full tracked patches, changed source copies and SHA256 manifests under `%TEMP%/fileid-completion-20261010/runner-failure-20261011`; no cleanup/overwrite/index/publication. Native/performance wave is not completed implementation. Parent separately authored the unregistered `commands/deep_scope.rs` candidate and ran its six standalone Windows Rust-1.90 tests against generated fixture paths (including kernel case comparison/UNC boundaries). It is NOT production scope enforcement: module/handler/admission/per-target integration, Linux/Mac checks, full crate suites and fresh review remain pending; native fail-closed guards remain. No heavier validation proceeds during this infrastructure blocker.

## 2026-10-11 — Inventories consumed; portable core and native-performance boundary confirmed

All six read-only architecture/Apple-adapter/UI/performance inventories completed successfully and were consumed/preserved under `%TEMP%/fileid-completion-20261010/native-wave1/inventories`. They are source inventories, not implementation/native/render/performance acceptance. Owner clarified that the substantial behavioral core must be the same across operating systems, explicitly retained Apple acceleration adapters, selected all Apple-native services in-process, and required each platform's best performance. Rust owns catalog writes/migrations, jobs/pipeline, inference policy/admission, search/timeline/Chat and mutation/recovery; native frontends own presentation/interaction, not duplicate domain engines. In-process adapters retain narrow MLX/CoreML/ANE/Vision/AVFoundation/bookmark service mechanics; cooperative cancellation/teardown, sandbox rights and real per-platform performance remain gates.

Prepared three exclusive single-seam worktrees from a hash-verified protected dirty snapshot: `apple-motion`, `apple-accessibility`, `perf-harness`. Workflow `53652b69-9372-46ed-ac91-e5f345fd2f44` implements Apple atmosphere/window lifecycle, shared-control semantics, and reproducible lexical harness/unit tests, followed by fresh inline reviews. No real benchmark, package resolution, native Mac launch, engine relocation or completion-lane overwrite is authorized in that wave. Initial launch was rejected before workers because `options.task` is invalid; explicitly corrected on the same native protocol, not substituted. Board/briefs/snapshots live under `native-wave1`; no commits/index/push/cleanup.

Media pass1 handoff read: three owned-file repairs, source-PTS/origin/tail frame/PCM exact-byte references, unchanged export-normalization controls and injected PNG write/flush failure checks reported passing. Windows/Linux/media implementations remain unaccepted; runtime fix writer and the existing fresh-review workflow are still active. Original npm/review delivery failures and unexplained Linux launch evidence remain unresolved. No native Mac, pixel-perfect, acceleration, personal-corpus or release acceptance is claimed.

## 2026-10-11 — Owner requests cohesive native UI and expanded parallel work

Owner requested applying their UI design skill and parallel implementation/management/UI/performance/code-review work with continuously updated TODOs. Located `~/.codex/skills/adam-ui-design/SKILL.md` and read its six relevant design/composition/personalization/motion/rendering/quality references. Native FileID/macOS identity remains authoritative; translate applicable guidance to SwiftUI/WinUI/GTK without web UI, a generic dashboard reskin, new assets/dependencies or fabricated visual/performance acceptance. Parent schedules distinct read-only architecture, Apple-adapter, per-platform UI and performance inventories while current exclusive fix writers run; new writers wait for nonoverlapping ownership and reviewed inputs. Local native subagents only; no GitHub fleet submission/publication is implied.

## 2026-10-11 — Owner expands target to one Rust engine across all desktop platforms

Owner explicitly requested shared Rust engine convergence for Windows/macOS/Linux with native frontends and chose preserving Apple acceleration/services behind thin native adapters. The target is `shared/engine` owning orchestration, catalog writes, policy, resource/model lifetimes, mutations/recovery and IPC; SwiftUI/WinUI/GTK remain native. Current macOS engine is still Swift, and Rust source is still physically under Windows; this is an approved migration target, not an implemented/validated claim. Parent is mapping path/contract/data/native-helper/build/signing seams and will not relocate source under active lane writers. No new dependency/model/download, destructive catalog migration, Swift-reference removal or Mac hardware access is implied.

Active bounded fix workflow: `aeb00f8b-3a90-4138-b2bc-c3403827d36e`. Linux pass1 implementation handoff saved: one owned Deep Analyze file, exact None-model error/terminal regression, 44 unit tests plus two explicitly run GTK tests and strict offline checks; fresh review remains pending. No launch-smoke rerun occurred and prior reliability remains unresolved. Runtime/media/Windows fixes and changed-blast-radius reviews remain active. All original package/review failures remain recorded.

## 2026-10-11 — Headless recovery saved; concrete core defects and review-delivery failures (in progress)

Runtime recovery completed with a fresh cached-only headless build, current source/binary identities and generated local inference/cancellation checks saved in workflow `09d54fe2-eb8c-4b57-8cbd-67ed1d2ef5b6/recovery/runtime.json`. Original npm-install side-effect unknowns remain unresolved; fresh success does not clear that incident. The recovery-start three stale hashes are reconciled, not evidence of final integrated acceptance.

All four fresh reviewers returned concrete BLOCK JSON but failed required file-only delivery (`reviews/{runtime,media,windows,linux}.json` absent). Their retention-managed responses are preserved separately under `%TEMP%/fileid-completion-20261010/parent-review-captures`, explicitly labeled delivery-failed and unaccepted. No failed review run is relabeled passed. Next bounded fixes/reviews remain on the native subagent protocol; changed-blast-radius reviews will return inline structured results rather than requiring read-only agents to produce the missing file binding.

Nine blocking findings: runtime CLI configuration mismatch, shutdown retention race, startup-cancellation admission released before confirmed reaping, ignored kill/wait timeout outcomes, and hashing outside shared CPU/I/O admission; Windows known-unsent export ownership and Chat timeout/history recovery; Linux Deep Analyze swallowing None-model errors; Linux media source-PTS normalization. Two P2s cover native PNG flush and server-only integrity diagnostics. Parent source inspection corroborated the Windows FIFO ownership seam and ran an actual generated +2s media probe: request2.5 returns blue/900Hz while source-PTS-preserving references return red/300Hz. Evidence: `/home/adamm/fileid-completion-media-review-pts-20261011/{result,commands}.json`; original engine SHA256 `51f153919d9a90d3744f16e756880ac2f049d22130180f317fa53fe6ead32a07`. No source edits or acquisitions were needed for the reproduction.

Captured all four current dirty lane inputs, unstaged status, patches and source hashes before fixes in `core-fix-inputs-pass1`. Original checkout and incident artifacts remain preserved; no downstream timeline/Chat/Tools implementation or completion-lane integration is unlocked. Linux second-invocation command was recovered from the original transcript, but exit/assertion/fixture remain unestablished; launch reliability is still unresolved and no additional smoke rerun is authorized.

## 2026-10-11 — Bounded audit and headless runtime recovery authorized (in progress)

Owner explicitly selected audit followed by a fresh cached-only headless rebuild. Workflow `09d54fe2-eb8c-4b57-8cbd-67ed1d2ef5b6` resumes the same retained runtime worker, then gates fresh runtime/media/Windows/Linux reviews on successful recovery. No downstream implementation or original-checkout integration is unlocked by this authorization.

Worker reported a scratch-only audit: upstream provisioning ran plain npm install/build; installed lock lists 650 packages and possible lifecycle hooks. No attributable outside-area write was established from retained artifacts. Effective npm configuration, cache/log paths, actual network activity and lifecycle effects remain unknown; no personal/npmrc inspection was authorized or performed by the audit. Parent answered supervisor request `7cc99be5-457a-49b6-a479-05be4891d85b`: proceed with the existing cached-only headless-build authorization because no outside-scope effect was established, not because absence was proved. Preserve the incident, stop on any newly established outside-scope effect or provisioning/acquisition step, and do not equate fresh-build success with security clearance of the previous install. Independent review and parent acceptance remain pending.

## 2026-10-11 — Runtime timeout and unauthorized package installation (blocked)

Workflow `76b7aa97-e394-4b97-8bb2-2153a963db86` ended with a core execution failure. Runtime child `0d9b15fa-063c-4631-9907-4083a0dc3620` timed out after 7200000 ms without its required handoff. Media/Windows/Linux handoffs are preserved, not independently accepted or integrated; downstream timeline/Chat/Tools remain gated.

Parent inspection found `hardened/llama-build.log` lines 275–278 recording UI provisioning, `npm install (first time)` and a successful local npm build. `hardened/llama-build/CMakeCache.txt` records `LLAMA_BUILD_UI:BOOL=ON`. This violates the owner's no-package-installation constraint. Zero-request runtime traps do not establish build-time egress compliance. Package lifecycle execution, outbound activity and resulting side effects have not been characterized; do not claim this build is clean or trusted.

Preserved the 24-file partial diff against frozen input as `%TEMP%/fileid-completion-20261010/scratch/runtime/recovery-frozen.diff` and actual hashes in `recovery-source-state.json`. The manifest is stale for `validate-inference-runtime.py`, `models/vlm.rs` and `models/vlm_server.rs`; tests cannot be assumed to cover those exact bytes. No staged changes were present. No matching WSL validation process was observed; the Windows llama process belongs to unrelated LM Studio and was not touched. Parent launched no recovery worker, rebuild, dependent stage, cleanup, commit or push after discovering the violation. Owner disposition is required.

## 2026-10-10 — Completion lanes and isolated validation bootstrap (superseded by blocker above)

Owner requested completion of the remaining real macOS parity. Seven manually isolated lanes use the frozen dirty input at `%TEMP%/fileid-completion-20261010/baseline`; workflow `76b7aa97-e394-4b97-8bb2-2153a963db86` independently reviews core runtime/media/native UI before unlocking timeline/Chat/Tools. Windows, Linux and media implementation handoffs are saved, not yet accepted or merged. Windows reports 534 app +49 IPC tests and retained client-owned export tracking; Linux reports 43 app tests, whole-app formatting and Xvfb checks. One Linux launch-smoke attempt remains unexplained despite a passing traced diagnostic and must stay visible to reviewers.

With explicit approval, the parent acquired only the existing pinned permissive model set through FileID's prewarm path into isolated `validation-models`; all 12 files were independently SHA256-verified (process exit 0). Generated inputs include 66 geometric PNGs, offline allowlisted Microsoft SAPI speech, standard/delayed-audio/rotated video and a 96-second chunk-boundary fixture. Parent used no personal-library inputs, acquired no additional models or CUDA/vendor archives, accepted no NVIDIA/Gemma terms and made no Git commit or push. The earlier no-package-installation claim is invalidated by the runtime build log; see the newest incident entry. Runtime/model quality, integrated GPU execution and native Linux/ARM64 acceptance remain unverified by the parent.

The existing 100,000-record synthetic warm keyword benchmark passed after fixing its Windows SQLite connection lifetime: 100 requests, median 26.20 ms, p95 112.01 ms, maximum 149.48 ms. This is the existing-engine lexical baseline only, not semantic/hybrid, model acquisition, scan throughput or foreground-resource acceptance. The initial cleanup failure is retained as a failed attempt.

Owner approved a narrowly audited source patch disabling outbound download helpers in the pinned Linux llama build while preserving authenticated loopback inference; pristine source/patch/binary identities and blocked-download tests remain review gates. Native Windows exports that change positive audio edit-list offsets must fail safely without publication; this bounded limitation is disclosed rather than claiming every SDR input converts. Parent owns scan ModelStack startup CPU/I/O admission to avoid nested single-core reservation deadlock.

Confirmed actual Mac Deep Analyze scope fields were missing from the canonical schema/Rust/C# mirrors. Owner approved schema-first alignment: schema 1.8.0 now includes optional bounded `fileIDs` and `excludedFolders`, with null/omitted IDs meaning whole library and an empty selection meaning no files. Rust rejects misspelled scope keys. Parent codec checks pass: 52 C# IPC tests, four Rust scope tests and six Rust conformance tests on both library/binary targets, plus targeted C# format verification. Backend enforcement and typed native preference/wiring are still pending; UI exclusion guards must not be relaxed merely because DTOs exist. The validated codec prerequisite is `%TEMP%/fileid-completion-20261010/prerequisites/deep-scope/manifest.json`.

## 2026-10-10 — Reviewed Windows/Linux catalog and workbench parity slice

Integrated the three isolated parity lanes into `codex/store-startup-and-listing` without committing, stashing, or overwriting unrelated user edits. Original edits and lane patches are backed up under `%TEMP%/fileid-parity-integration-20261010`; all worktrees remain available. Independent engine and UI re-reviews closed the reported blockers. This is a bounded milestone, not full macOS parity or release sign-off.

The shared Rust engine now provides keyword/semantic/hybrid and seed-similarity retrieval with verified model identities, persisted model-separated HNSW graphs, durable index jobs/recovery, and process-local index resource admission. Chat retrieves confirmed People, user-edited event titles, and existing timestamped evidence without claiming model-generated answers. WinUI and GTK expose Search & Moments, chapter corrections/Undo, index jobs, File Tools, and local evidence Chat with request correlation. GTK now compiles all six tabs; Deep Analyze offers existing-caption review, not inference. Preserved the user's restructure identity/journal safeguards and corrected the merged planner's identity/person column offsets.

Parent validation: Windows solution build and format verification, 502 app tests and 49 IPC tests; strict Windows engine Clippy, fmt, 468 library tests and 470 binary tests. WSL Ubuntu: strict app/engine Clippy, 37 app tests, 443 engine library tests and 444 binary tests, plus the explicitly run real-engine GTK/Xvfb workbench test and entrypoint smoke. Two additional engine watchdog tests passed on each host; two manual/model tests remain ignored. The changed Linux Rust files pass targeted formatting; whole-app `cargo fmt --check` still reports pre-existing formatting in main/spring/Cleanup/People/Settings, which was left untouched. Strict runtime-egress gate and all 24 policy tests pass after reviewing changed source pins; model-license, catalog-schema and current-document checks pass.

`shared/scripts/check_portable_parity.py` passed on Windows and WSL disposable catalogs/files: actual index restoration, export collision refusal/Undo/restart ownership, and Restructure Apply/Undo without clobbering an unrelated occupied destination. WSL exports on `/dev/shm` exercised cross-device recovery to `/home/adamm`. Unit fixtures cover source-removal/publication failure and conservative reconciliation. Enabled Tools Undo in both ports and GTK Restructure Apply/Undo only after this acceptance. These synthetic-vector/file probes do not validate models, GPUs, a real library, Store startup, output quality, or native Linux/aarch64. Timeline/speech/chapter generation, portable model-backed chat, isolated cancellable conversion/video workers, full resource accounting and large-library/hardware acceptance remain open in `NEXT_VERSION.md`. No model/runtime downloads, real-corpus mutations, package installs, Git push or hosted-CI claims were made.

## 2026-10-05 — Windows release audit continuation

GitHub is current at `754f8b0b` (`origin/main` matches); branch `codex/store-startup-and-listing` has 56 local dirty files. Rust Clippy, 427 Rust tests, cargo fmt, .NET format verification/tests, package identity/payload verification, and `git diff --check` pass; `cargo deny` exits successfully with 12 dependency-policy warnings. Added a 64 MiB aggregate decompression limit and regression test. The complete audit is not signed off: managed scan `c55087c1-207f-4b7b-99da-f1c1de769530` remains at discovery 0/399; a stale restructure plan can move a replacement file; Store-identity theme startup is still unverified; CUDA/cuDNN acceptance and runtime verification remain open. See [`WINDOWS_AUDIT_2026-10-05.md`](WINDOWS_AUDIT_2026-10-05.md).

## 2026-10-05 — Diagnostic package trust requirement

Owner approved a temporary side-by-side diagnostics install. `Add-AppxPackage` rejected the package with `0x800B0109` even when the signing certificate was in both CurrentUser `Root` and `TrustedPeople`. Removed the certificate from both CurrentUser stores; verified the diagnostics app is not installed, the Store app is still `AdamNolle.FileID_0.1.1.0`, and no copies of the certificate remain in either CurrentUser or LocalMachine stores. Windows appears to require LocalMachine trust for this sideload path. Asked for separate approval before making that broader trust change.

## 2026-10-05 — Windows Store 0.1.2.0 baseline package

Raised the Windows product version from `0.1.1` to `0.1.2` because this PC already has the Store package `0.1.1.0`; aligned `VERSION`, the engine Cargo package/lock entry, and Store manifest at `0.1.2.0`. Updated the existing release-version assertion. `verify-version.ps1`, Rust Clippy, Rust tests, Store-config solution build, all 429 app tests, all 49 IPC tests, `dotnet format --verify-no-changes`, and all 24 runtime-egress policy tests pass; the strict runtime-egress gate passes. Built `FileID-0.1.2-x64.msix` in `%TEMP%\FileIDStoreCandidate-0.1.2`; package identity/payload verification passes and SHA-256 is `1c54beab32b1d254b466bb4083e38ba00875025aec49f000be97f6378cea039a`. This is a baseline package with the Store launch defect still unresolved, so it has not been installed, submitted to WACK, uploaded, or submitted to Partner Center.

## 2026-10-05 — Store package follow-up

Closed the Store app's startup-error dialog and confirmed the failed app and its engine had exited. Re-ran the Store package identity/payload verifier on the prepared `0.1.1.0` MSIX; it passed as `AdamNolle.FileID`. MakeAppx unpacked the package successfully into a fresh temporary directory. Reviewed the changes to `App.xaml.cs` and `MainWindow.xaml.cs` that prompted the strict runtime-egress source-pin failure; they add only XAML/startup diagnostics. Updated the source pins and reran the strict gate successfully (only Hugging Face model and exact-pinned CUDA sources allowed). This validates the package container and declared payload only; package startup, App Certification Kit, and screenshots remain blocked on the actual packaged launch diagnosis. No package was installed, uploaded, or submitted, and no trust-store changes were made. The installed Store version is `0.1.1.0`, so raised the Windows product version to `0.1.2` and aligned the engine, Cargo lock root entry, and Store manifest at `0.1.2.0`. `verify-version.ps1` and `cargo check --locked --lib` pass. The already-prepared `0.1.1.0` package can diagnose the installed-version launch failure but cannot be the update candidate. The side-by-side diagnostic package remains staged pending approval to trust its temporary certificate.

## 2026-10-05 — RTX 5080 CUDA host probe

`nvidia-smi` reports NVIDIA GeForce RTX 5080, driver 617.14, 16,303 MiB VRAM. `nvcc` is not on PATH and no standalone CUDA Toolkit directory is installed. The Store app's latest engine log says the optional ONNX CUDA provider pack is absent; this host check confirms only the GPU and driver, not CUDA inference. No CUDA runtime pack was downloaded and no NVIDIA license acceptance was recorded.
## 2026-10-05 — Side-by-side Store diagnostic package prepared

Built and verified the current Store-format x64 package in a unique `%TEMP%` directory; converted a copy to identity `AdamNolle.FileID.Diagnostics` so it can coexist with the installed Store app. The diagnostic MSIX SHA-256 is `39e998be2e9288e3c02812252963ffd5e2b4ba72a57bccfad57a4163f987ce60`. Signed it with a one-day self-signed certificate whose publisher subject matches the manifest; its public certificate is `DiagnosticPublisher.cer` in the same temporary directory. The signing private certificate was removed from `CurrentUser\My`; the public certificate is not trusted and `Get-AuthenticodeSignature` reports an untrusted chain, as expected. Windows App Runtime 1.7 and VC++ Desktop frameworks are already installed. No package was installed, no trust store changed, and the Microsoft Store install was left untouched. Asked the owner to approve temporarily trusting the diagnostic certificate in `CurrentUser\TrustedPeople`, running the package side-by-side, then removing both package and certificate.
## 2026-10-05 — Store package launch reproduced

Launched the installed Store package from `shell:AppsFolder` at 2026-10-05 12:00:52 UTC. The package again logged `XamlParseException` from `MainWindow.InitializeComponent()` after warning that `GoldBrush` could not be resolved, and displayed the generic startup-error dialog. The package's `FileID.pri` and `FileID.Theme.pri` are present; MakePri confirms the installed `FileID.pri` contains `App.xbf`, `MainWindow.xbf`, and `FileID.Theme/Theme.xbf`. This rules out a missing PRI payload but does not identify the failing XAML resource. The current Store binary predates the newly moved XAML diagnostic hook. XAML ETW capture was attempted but `logman` returned Access Denied; no admin-only state was changed. Closed the error dialog and confirmed the app/engine processes exited.

Added a guarded startup audit that will log the merged dictionary count, each dictionary's source/key count, and whether it directly contains `GoldBrush`. It runs immediately after app directories are ready and cannot abort startup. Store-configuration Release solution build passed (0 warnings/errors), Windows app tests passed 429/429, and `dotnet format --verify-no-changes --no-restore` passed after this edit.
## 2026-10-05 — Windows Store update follow-up

Fetched GitHub; this worktree and `origin/main` are both at `754f8b0b69b0e04ac6764cff01fa34d136ebb8ad`, with no upstream commits missing. PRs #219 and #220 are merged, and all 18 workflow checks for this exact `main` commit completed successfully. GitHub's combined status endpoint still reports `pending` without status contexts. The owner reports FileID Store approval; this PC has installed Store package `0.1.1.0`. Partner Center itself was not reverified because the browser is at the Microsoft sign-in page.

The Store install remains a release blocker. Windows event logs show `Microsoft.UI.Xaml.dll` `0xC000027B`; the app log identifies `XamlParseException` at `MainWindow.InitializeComponent()`. The unpackaged Release build reached `OnLaunched complete`, engine readiness, and a Settings binding event, but that does not reproduce the Store package identity. The Store listing draft contains one genuine Deep Analyze screenshot; more authentic app screenshots and an App Certification Kit report are still needed. CUDA has not been exercised on this RTX 5080. Do not use or submit the promo-video draft. No package was uploaded or submitted in this turn.

Moved `DebugSettings.XamlResourceReferenceFailed` subscription before `App.InitializeComponent()` so a future packaged run can log resource-load failures during both `App.xaml` and `MainWindow.xaml` initialization. Store-configuration Release solution build passed with 0 warnings/errors; app tests passed 429/429; IPC schema tests passed 49/49; `dotnet format FileID.sln --verify-no-changes --no-restore` passed. This is diagnostic instrumentation only; it does not close the Store launch gate.
## 2026-10-05 — Optional CUDA runtime provisioning
Added explicit, user-triggered Windows CUDA runtime installs for ONNX Runtime CUDA 12.4/cuDNN 9 and the pinned llama.cpp CUDA build. Runtime archives are SHA256-pinned; downloads are limited by the release egress gate to exact reviewed official Microsoft/NVIDIA URLs, and the app presents the relevant license acceptance before downloading. The Store build still uses its bundled Vulkan runtime for Deep Analyze until the user installs the optional CUDA build. Current host: MSI MS-7E62, Ryzen 9 9900X (12C/24T), 64 GB RAM, GeForce RTX 5080 (16 GB VRAM, driver 617.14), Windows 11 Pro build 26300; the old `G:\TrueNAS` corpus is not mounted.

Verification: Rust format and Clippy passed; all 428 Windows engine tests passed. Windows solution build passed; app tests passed 432/432, IPC schema tests passed, and `dotnet format --verify-no-changes` passed. All 24 runtime-egress policy tests passed; strict release egress and known-blocker audits passed. CUDA execution has not yet been verified on this system’s RTX 5080; the CUDA packs were not downloaded for this validation run. Both Windows test projects are now in `FileID.sln`; solution-level testing passes all 481 app and IPC-schema tests. The Store-installed 0.1.1.0 app still fails while loading `MainWindow` XAML; that and authentic Store screenshots remain open release blockers. No promo video is part of the Store listing. `origin/main` remains at `754f8b0b`; no commits or pushes were made.

## 2026-10-04 — Store startup settings repair
On `codex/store-startup-and-listing`, removed the Settings action that sent `llama_runtime_cuda_x64` through generic model prewarm; the kind was absent from the engine registry, matching the owner’s screenshot `unknown_model` error. NVIDIA Settings copy now states that the Store build uses its bundled Vulkan runtime. Overrode WinUI accent/toggle on-state brushes to FileID gold, including hover, pressed, and disabled states. Added Release XAML resource-failure logging so packaged launch failures can be diagnosed from the local log. Regenerated the full-bleed folder/F icon across Windows app, Store, installer, and website assets. NuGet restore normalized a previously modified `FileID.IpcSchema/packages.lock.json`; review that lockfile diff before integration if the local edit was intentional. No Store package was built or submitted in that step.

The Store-installed 0.1.1.0 package still fails while loading `MainWindow` XAML; the checkout cannot reproduce Store package identity without installing a locally signed package. Store screenshots remain unprepared because the available UI automation exposed no native app windows.

## 2026-10-13 19:34 UTC — Portable video merged; shared engine VM verification

PR #234 passed all 18 exact-head checks and merged into `main` at `5a7ef8cb7962b67433bf6f715aa9f60a2246c02d`. The stacked shared-engine PR #235 was retargeted to `main`; the completed `codex/portable-video-export` branch was removed locally and remotely. Seven exact-main workflows started for the merge commit and are pending. No release acceptance follows from the merge.

The shared-engine integration also passed Windows VM `cargo check --all-targets`, strict Clippy, and all 475 Rust library tests, including portable video/Undo, alongside the previously verified Linux 451-test and strict Clippy results. Hosted PR #235 exposed missing CLI/TUI/Linux dependency lock entries and the corresponding Flatpak source manifest; both are regenerated, verified, and pushed as follow-up commits. Current exact-head CI is still running. The older `parity/shared-engine` source branch remains until this integration lands. Three reviewed redundant or superseded remote refs have been removed; other distinct WIP branches remain under review.

## 2026-10-13 19:10 UTC — Shared Rust engine integration under review

An isolated `codex/shared-engine-integration` worktree merges the older `parity/shared-engine` checkpoint into the portable-video branch without changing PR #234's head. The merge retains current catalog chapter/text search and video File Tools fields, adds the branch's persistent visual catalog index and shared resource scheduler, and enables the approved `instant-distance` serialization feature with MIT/Apache-2.0 `serde-big-array` 0.5.1. Linux VM source compilation, strict Clippy, and 451 Rust library tests pass; Rust formatting, runtime-egress, and bootstrap supply-chain gates pass. Windows build/runtime, broader cross-platform integration, hosted CI, and release acceptance remain open.

## 2026-10-13 18:53 UTC — GitHub draft review and policy repair

Committed and pushed portable video checkpoint `f97bba79` to `codex/portable-video-export` and opened draft PR #234. The first hosted action-pins job found the new FFmpeg builder scripts absent from the repository's reviewed shell inventory and a stale digest for Linux staging. The reviewed script digests and explicit builder allowance now pass all 18 local bootstrap-policy tests and the direct gate. The runtime-egress test's exact role inventory also needed the already reviewed video-worker entry; its focused inventory test and direct gate pass. This policy repair is a separate follow-up commit. Other hosted jobs are still running; no merge or release acceptance is claimed.

## 2026-10-13 18:47 UTC — Portable video worker lifetime checkpoint

The Linux VM passed the complete Rust engine suite (420 library and 421 binary tests, plus two ancillary tests), strict Clippy, 38 GTK tests and strict Clippy after the video cancellation and parent-death changes. Its clean-source FFmpeg/OpenH264 bundle staged with the engine and GTK app, passed media and app privacy checks, and the app stayed alive under Xvfb for a bounded startup smoke. A Linux parent-death regression test verified that the export worker exits when its engine parent dies.

The Windows VM passed the complete Rust engine suite (444 library and 446 binary tests, plus two ancillary tests), strict Clippy, 51 IPC tests, 432 App tests, and a zero-warning WinUI solution build. Its job-closure regression test verified that a child stops when the owning engine job closes. The subsequent Windows worker-assignment race fix passed all five focused video tests and strict Clippy. Interactive WinUI automation opened File Tools, loaded capabilities, selected a scratch video search hit, displayed video controls, and confirmed Stop is disabled while idle. Folder selection and the complete native preview/execute/Undo path remain untested in the UI; Rust catalog round trips cover those operations on both VMs. The owner deferred further Mac testing. Signed packages, offline network capture, physical hardware, complete process-crash/restart reconciliation, and the remaining next-version features remain release gates.

## 2026-10-13 18:11 UTC — Portable video cancellation and native File Tools QA

The Rust File Tools engine now routes video `cancel` outside the catalog lock. A process-local operation registry signals the active export, whose FFmpeg child is killed and reaped; execution checks the signal before staging and again before publication. GTK and WinUI expose Stop export only while a video execution is pending. Regression checks verify the registered-operation boundary, actual worker termination, cancellation before output publication, and cancellation after a stage file exists with the partial file removed and original unchanged. The latest Linux VM engine suite passed 418 tests and strict Clippy; GTK passed 38 tests and strict Clippy. The latest Windows VM engine suite passed 443 tests and strict Clippy; the native WinUI solution built with zero warnings/errors.

Interactive Windows File Tools QA found the dialog initially stayed disabled after its capability response. Its engine listener was detached by a WinUI `Unloaded` event during dialog presentation. The dialog now relies on its existing `using` lifetime for disposal. A second interactive VM run opened File Tools, accepted capabilities, showed usable controls, and kept Stop export disabled while idle. The runtime-egress gate and Rust formatting/working-tree whitespace checks pass. This does not establish a complete end-to-end File Tools interaction, worker parent-death/restart containment, signed packaging, or release acceptance. Mac package work remains deferred by the owner; the branch is uncommitted and unpublished.

## 2026-10-13 17:42 UTC — Portable video native QA and clean-source media rebuild

The Linux and Windows x64 FFmpeg/OpenH264 builders now compile from fresh private trees extracted from the verified FFmpeg tarball and pinned OpenH264 Git object; cached source-tree edits cannot enter a build. Both clean-source bundles rebuilt successfully. Linux staged the rebuilt media with the GTK app and shared engine; checksum and privacy scans passed for ten media binaries and two app/engine binaries, a linked source directory was rejected, the new runtime passed generated-video and catalog preview/execute/Undo tests, and GTK remained alive under Xvfb. The full Linux Rust engine suite passed 414 tests and GTK passed 38; both strict Clippy gates passed. The generated portrait fixture now also checks actual black side padding and nonblack center pixels in the exported frame.

The Windows VM passed all 439 Rust engine library tests, 51 IPC tests, and 432 App tests. The WinUI solution rebuilt with zero warnings or errors after a small video-picker guard fix; targeted formatting and strict Rust Clippy passed. The rebuilt Windows x64 media bundle passed its imported-DLL allowlist, binary privacy scan, native checksum/configuration staging, generated video/padding and catalog preview/execute/Undo tests, and native engine IPC reported video export available. The staging validator rejected an unexpected subdirectory. A development WinUI app launched in the interactive VM with the tested engine and media colocated, dismissed first-run onboarding, and stayed open without the earlier missing-engine message. This is a startup smoke, not full File Tools widget or hardware/GPU acceptance. Rust formatting, shell syntax, working-tree whitespace, and the runtime-egress release check passed.

The native Mac Xcode 27.0 suites and scratch app/engine launch passed earlier in this session. A release package compiled and assembled, but signing `mlx.metallib` from SSH failed with `errSecInternalComponent`; signing a disposable copy succeeded in the owner's local Terminal. At the owner's request, macOS package testing is deferred to their later local session. No signed current-source Mac package or TestFlight acceptance is claimed. A Codex Security diff review of the earlier portable-video patch completed with zero reportable findings and partial release coverage; its open questions concerned unsigned package media integrity and source-cache provenance. The clean-source/staging hardening above followed that snapshot. The branch remains uncommitted and unpublished; cancellation/worker death, exact signed packages, patent/distribution review, full native controls, held-out fidelity/performance, GPU/ARM64, hosted CI, and the wider `NEXT_VERSION.md` goals remain open. Adlon remained untouched.

## 2026-10-13 — Portable fit-and-pad media implementation under native verification

On branch `codex/portable-video-export` from `7cba77fb`, Linux and Windows now have a Rust local FFmpeg/OpenH264 adapter for bounded MP4/MOV/M4V input and original-preserving H.264/AAC MP4 fit-and-pad export in the existing File Tools preview/execute/Undo flow. GTK and WinUI expose the source, 9:16, 16:9, 1:1, and 4:5 choices only when the vetted runtime is available. The owner approved the new LGPL FFmpeg dependency. Reproducible Linux and Windows x64 build scripts pin upstream FFmpeg 9.0.2 checksum/signature and OpenH264 2.6.0 commit; bundles carry source, license, recipe, and checksum records. Linux staged GTK, engine, and media binaries passed privacy scans; Windows cross-built media binaries also passed the privacy scan. The runtime disables FFmpeg network/GPL/nonfree features and rejects unsupported HDR, extra streams, or external MOV references. No model weights or Adlon data were touched.

Native Mac Xcode 27.0 Swift suites passed (168 shared, 21 app, 342 engine tests), and an isolated scratch app+engine bundle launched and closed cleanly. Linux strict engine/GTK Clippy passed; 414 serial Rust library tests and 38 GTK tests passed with real media export and catalog preview/execute/Undo coverage. Its final staged engine reported video capability and GTK stayed running under Xvfb. Windows WinUI solution built with zero errors/warnings; IPC tests passed 51/51 and App tests 432/432. The final native Windows FFmpeg bundle launches without external compiler DLLs and generated a 1280×720 H.264/AAC export with matching two-second audio/video durations. Its staging validator passed checksum/source/runtime checks and rejected an injected, unlisted DLL. Windows strict Rust Clippy passed, while the cold full test build and Rust catalog video round trip remain in progress at this checkpoint. A repository-wide .NET format run exposed pre-existing line-ending diagnostics; targeted verification of the changed WinUI code file passed. These checks establish a development slice, not production acceptance. Tracked reframing, cancellation and worker death handling, patent/distribution review, signed runtime packaging, hardware/GPU paths, quality benchmarks, and the other `NEXT_VERSION.md` gates remain open. No commit, push, merge, or release occurred.
## 2026-10-10 — Mac completion pass, 265 models and right-side chat

Latest human scope: finish the Mac app, stop, and log Linux/Windows work. This supersedes the historical all-platform objective. The local `codex/people-oriented-thumbnails` changes now include the requested Mac best-take, conversion/stabilization/social framing, chapter/cast, reviewed naming and People paths, plus a curated model browser and right-side chat inspector. The declared limits and detailed native port acceptance matrix are in [MAC_FINISH.md](MAC_FINISH.md). No publishing/CI/production-signing result is claimed.

The bundled catalog adds 265 permissive, revision/hash-pinned MLX entries (72 vision, 193 text), with recursive upstream license metadata and exact pinned-runtime/quantization/processor filtering. Eight legacy favorites/defaults remain stable. Generic model IDs round-trip through the existing string contract; the existing local downloader/factory remains the only model network path. MLXLLM comes from the already locked package. The native browser separates roles, search, hardware fit, installation, user-triggered download/load and errors. IPC v1.15 adds optional selected chat model binding, mirrored in Swift/Rust/C#; chat does not download or silently substitute a model.

Chat is a 380-point right inspector beside the current tab, with Command-K/Escape/close, local conversation/draft persistence, reduced-motion behavior and narrow-width navigation collapse. Native screenshot checks cover chat, catalog browsing and video controls in FileID's existing dark palette/materials. Cast detail returns current compatible or reviewed people, excludes stale/ignored/unknown identities and distinguishes timed from untimed sampled appearances.

Native stabilization was repaired using translation-seeded homography and Vision-to-display coordinate conversion. Actual generated worker exports reduce normalized translation jitter by >35% and rotation jitter by >25%, preserve audio/timing/source bytes and support Undo. Photo/video conventional enlargement and 3840-pixel video targets are wired. Reviewed naming contexts enter inference and metadata-first Restructure planning, reject live source/late evidence changes, and use the existing short-name/collision/preview/Undo path. Native face partition extraction was repaired; actual source revisions are checked per distinct path and rechecked before persistence while incompatible evidence stays deferred.

Verification: full native Swift suite passed **568 tests in 118 suites**; both products build under Swift 6. Additional opt-in native UI/resource checks passed. Model policy/catalog/schema/current-doc and runtime-egress gates passed; runtime-egress gate tests passed 23 and model-policy gate tests passed 3. The shared assembly script now embeds SwiftPM resources and Swift SDK compatibility dylibs; release signing handles those dylibs inside-out. `/tmp/FileID-Mac-20261010.app` passed local ad-hoc signature verification and an offline engine catalog probe with its build-resource fallback hidden (265/72/193). This is a local debug artifact, not a notarized release.

Approved Qwen3.5 2B evaluation download passed (1,749,080,975 bytes, internal cache). Actual sequence inference hit the unchanged available-memory guard; no measured-quality/default-promotion claim follows. Conventional enlargement does not recover neural detail. SDR/stream/ten-minute/60-fps limits, sampled detection and broader real-footage calibration are explicit in MAC_FINISH.md. `/Volumes/Adlon` was not accessed. The approved local tokenizer also passed a CPU-only concise-template routing test; it does not establish visual inference accuracy. No further port implementation should resume automatically after this pass.


## 2026-10-09 — Saved-goal scoring, people reframing and compatible face grouping

Continued the local `codex/people-oriented-thumbnails` worktree toward the full five-feature release. Mac video events now evaluate saved open-vocabulary goals through the existing bounded multi-image VLM timeline worker and persist goal/source/model-scoped passage, coverage and outcome evidence. The native TakeWorkbench starts/resumes/cancels evaluation and refreshes draft recommendations. Unknown or identity-ambiguous evidence abstains; failure and whole-recording success require all planned windows. Reviewed user scores take precedence. Both engines invalidate old outcomes/preferred rankings when a goal changes; Undo restores eligibility. Real-model event accuracy and portable generation/review remain unverified.

IPC v1.13 adds optional `ToolRecipe.videoFraming` and `FaceClusteringResult.deferredFaces`. Mac Tools now wires a Follow people mode to bounded native Vision sampling, safe group containment, smooth crop paths, and full-picture fallback. Default fitting remains intact; unsupported portable auto recipes fail explicitly. Actual isolated native UI preview/export/Undo produced a 1080x1920 H.264 file and preserved source bytes, then moved the same-hash derived file into internal recovery and removed its catalog relationship. QA evidence is under `/tmp/fileid-native-reframe-qa-f6b8360e38dd`; the fresh home/catalog/model/log roots and bundle ID prevented user-library restoration, and the app exited cleanly. Generated shapes exercised fallback; real-person tracking accuracy, object tracking, editable previews, stabilization, neural enhancement and portable workers remain open.

New image-rs scans decode upright pixels but inverse-transform detected boxes back into explicit raw source coordinates. They use the current portable v2 cache namespace; unverified native HEIC/video decoders retain v1. Healthy caches and delayed failures skip ONNX-session admission. Portable grouping now compares only a current selected-model/processing/file-stat partition, retains deferred/ignored assignments and confirmed IDs, rechecks participants at commit, and honors late correction verdicts. Compatible-only merge suggestions and GTK/Windows active-face/card/detail predicates prevent ignored, failed or incompatible evidence from anchoring suggestions. Deferred coverage is explicit in the result and UI. Crop replacements restore their prior bytes after ordinary commit/stage failure; abrupt-process crash reconciliation remains open.

Both Mac products build and the full serial Swift suite passes 548 tests (170 shared, 25 app, 353 engine). Rust all-target tests pass 437 library, 438 binary and two registry tests; two existing hardware tests are ignored. Strict Rust/GTK Clippy passes, as do all 40 GTK tests, eight extracted actual C# card/query/reconciliation/status regressions and 14 source-linked IPC/schema cases. These C# checks do not prove a native WinUI build or render. Catalog migration parity, reviewed runtime egress plus its 23 regressions, current-document checks and diff whitespace checks pass. No new shipping dependencies, model downloads or telemetry paths were added. No commit/push/CI/landing or full-feature completion is claimed.

## 2026-10-09 — Portable durable face refresh

The local `codex/people-oriented-thumbnails` slice now refreshes stale portable face caches before People grouping. The worker uses existing registered YuNet/SFace sessions and a separate `rust-landmark-overlap-v2-orientation` namespace, opens sources once per file, decodes bounded upright pixels, preserves explicit raw-box provenance, rejects ambiguous landmark matches, and checks descriptor/path/catalog/bbox identity before publication. Encoding and crop staging occur outside the database writer; guarded cache writes retain confirmed People and ignored faces. Source-scoped v24 failures use bounded exponential retry delays, successful refresh clears them, and cancel/shutdown stops remaining work before assignments publish. Scan and deep-analysis admission exclude concurrent People processing. The IPC command description records these semantics without changing payloads or protocol version.

Generated fixtures verify all eight JPEG orientations, crop persistence/resume, source replacement during inference, cancellation, changed bboxes, failure suppression/backoff, malformed vectors, bounded page advancement, and current model/processing-space validation. Rust all-target tests pass (423 library, 424 binary, two registry tests; two existing hardware tests ignored), along with strict all-target Clippy. All 39 GTK tests and strict Clippy pass. The reviewed runtime-egress gate and its 23 regression tests pass. Five extracted actual C# card/query/reconciliation regressions, catalog migration parity, current-document checks and diff whitespace checks pass; this is not a full native WinUI build. No new shipping dependencies or network paths were added. Native Windows/Linux runtime, actual ONNX accuracy/performance, HEIC/video adapters, same-size/same-mtime catalog replacement detection, backlog/retry UI, and upright *new-scan* inference remain open. The current raw scan namespace is deliberately retained until a provenance-preserving transition is implemented. The full five-feature goal remains active; this slice is not a release or all-platform completion.

## 2026-10-09 — Portable People display and Windows representative refresh

Continued the local `codex/people-oriented-thumbnails` slice. GTK fallback thumbnails now transform embedded EXIF orientation before cropping, accept both imported explicit raw-pixel JSON boxes and native upright normalized CSV boxes through a pure Rust library coordinate parser, defer ambiguous rotated legacy boxes to the full image, and reject known images above the existing 50 MP decoded-image cap before loading full pixels. The representative thumbnail key includes face model/processing/source provenance. Actual generated JPEGs exercise all eight orientations, matching native/imported crops, full-image fallback, missing sources, original-byte preservation, and confirmed-identity stability through SQL revision changes. Saved per-face JPEGs retain their existing preferred fast path. This does not change portable inference decoding or regenerate old saved crops.

Windows card reconciliation now includes face bbox/model/processing/source provenance plus local saved-crop size/mtime. Changed crops get a fresh `BitmapImage` with `IgnoreImageCache`; stable cards retain their instances. Selection reconciliation keeps the confirmed person selected after replacement. The production People query excludes ignored faces and rejects a representative that belongs to another person or is ignored, choosing a stable active fallback. Existing filter tests now call the production query instead of copying its SQL; real SQLite regressions cover visibility, Unknown filtering, ignored faces, fallback, and revision changes.

Strict engine and GTK Clippy pass. Full Rust all-target testing passes 413 library tests, 412 binary tests, and two registry tests; two explicitly hardware-dependent tests remain ignored, and benches/examples complete. All 39 GTK tests pass on this Mac, including 12 People tests. A temporary internal-drive C# harness compiles the exact changed card model, collection merge, selection reconciliation, production query, and five extracted source regressions against real WinUI reference assemblies and the existing Microsoft.Data.Sqlite 9.0.0 dependency; all five run successfully. It supplies only an internal fixture AppPaths root and does not create WinUI objects. Logs: `/tmp/fileid-portable-face-full.log`, `/tmp/fileid-portable-face-clippy.log`, `/tmp/fileid-linux-people-full.log`, `/tmp/fileid-linux-people-clippy.log`, `/tmp/fileid-windows-people-typecheck.log`. The .NET 8.0.425 developer SDK was restored in `/tmp/fileid-dotnet` after verifying Microsoft's published SHA-512; no shipping dependency or model was added. A full app build is unproven: macOS cannot execute the Windows XAML compiler, and a globally forced Win-x64 RID conflicts with the RID-free IPC project lock. Package locks were preserved. Changed Windows source and test whitespace verification passes in the configured CRLF/BOM checkout form (repository-normalized LF bytes are retained). Native WinUI/Linux-host UI, actual People image refresh, and exact-slice CI/landing remain open.

The all-platform goal stays active. Rust scanning still feeds raw unoriented image pixels to inference; upright decode must retain raw-box provenance and use an explicit new processing namespace with durable refresh before changing established caches. Calibrated identity performance, portable refresh execution, native coverage/retry UI, automatic best-take outcomes, stabilized/enhanced/tracked conversion, and the remaining full feature acceptance criteria remain incomplete.

## 2026-10-09 — People thumbnail orientation and refresh invalidation

On `codex/people-oriented-thumbnails`, the Mac People card now uses source EXIF orientation for explicit imported raw-pixel face boxes, crops upright thumbnail pixels through the shared parser, and falls back to the complete image when source metadata or rotated legacy dimensions are unavailable. Native normalized boxes stay upright. Card task identity includes the representative face/path/bbox and cache provenance; the thumbnail memory cache accepts that revision so processing/model/source or catalog size/mtime refreshes become visible without changing confirmed people. No schema, IPC, model download, or dependency was added. The reviewed runtime-egress source digest was updated after verifying the local ImageIO read and crop added no network path.

Both Mac app/engine build. Focused app regressions pass 11 tests across two suites (including eight actual JPEG orientation cases). The full serial Swift run passes **535 tests across 110 suites**: 168 shared, 25 app, 342 engine, using the freshly built engine worker. Logs are `/tmp/fileid-people-thumbnails-build.log`, `/tmp/fileid-people-thumbnails-tests.log`, and `/tmp/fileid-people-thumbnails-full.log`. Source preservation and confirmed-identity stability are checked. The direct runtime-egress and current-document gates pass, and all 23 runtime-egress policy regressions pass. This is a geometry/cache correction, not face precision/recall evidence. It is local and uncommitted; no native UI smoke test or slice CI is claimed. The base `main` is `7cba77fbef4406cbad44bf0adfffc668d7c84c24`; its documentation-only repository-policy run 37874219088 passed. No Adlon access or write was performed; generated images/builds remain on the internal drive.

The all-platform five-feature goal remains active and incomplete. Portable face refresh/display provenance, coverage and explicit retry, measured face accuracy, automatic outcome evidence, tracked reframing, stabilization, AI enhancement, broader conversion adapters, and port-native review remain required.

## 2026-10-08 21:18 CDT — Social-frame export merged, release checks ongoing

PR #232 merged to `main` at `3df088db5ef1c73a4cc51c32a8e61ce5b07680e7` after all 19 exact-head checks passed. The eight exact-main workflows started and are the remaining merge acceptance check. The Mac native worker, C# line-ending fix, reviewed runtime-egress digest, generated frame/audio tests, full local Swift suite, Mac release build, pinned Rust and Linux tests/Clippy, and cross-engine conversion/Undo round trip passed. A separate local landscape-to-vertical fixture reopened as 720×1280 H.264/AAC with two-second duration and visible picture/padding. App Store Connect still had no TestFlight build at 21:18 CDT; uploaded build 875 predates this merge. No Adlon write occurred.

## 2026-10-08 — Native Mac social-frame video export

IPC v1.12 adds optional `ToolRecipe.videoAspectRatio` with source, 9:16, 16:9, 1:1, and 4:5. The Mac File Tools picker and isolated AVFoundation worker fit the full displayed source into the selected frame, pad unused space, and export a new H.264/AAC MP4 through the existing staged operation/Undo path. Output names include the selected frame. Reopen checks cover target aspect, source duration, streams, audio sync, codec, and dimensions. A generated portrait-with-tone fixture verifies all four frame ratios, audio/timing, source hash, and visible side padding in a horizontal export. The existing full preview/execute/Undo test now exercises 16:9. This is fit-and-pad, not subject-tracked reframing, stabilization, or AI enhancement. Linux/Windows DTOs mirror the schema; portable Rust tool execution explicitly rejects framed recipes until its video adapter exists. Mac engine/app build, focused Swift tests, Rust engine tests and pinned-toolchain Clippy, Linux tests/Clippy pass locally; C# awaits hosted checks. Adlon was not written.

## 2026-10-08 19:58 CDT — App Store release safety and TestFlight checkpoint

Authenticated App Store Connect shows **No Builds** for FileID TestFlight, and the macOS 1.0 distribution version has no selectable Build, despite Xcode Organizer's successful upload of signed 0.1.1 (875) at 12:53 CDT. The archive metadata matches `com.fileid.app`, Apple app ID `6818813859`, and the developer team in the App Store Connect app record. Apple's reason for the missing build is unknown; testers cannot install it yet. The existing internal group has only the owner. The 24-hour follow-up point is October 9 at 12:53 CDT; use Apple's build-processing support path if the build remains absent then.

Cleared and saved the App Review **Sign-in required** checkbox; FileID has no account sign-in. Changed and saved the macOS 1.0 release choice from automatic to **Manually release this version**. Both values persisted after a reload. No review submission or public release was made. Product-page assets and several review/legal fields remain incomplete and require verified information. All unused team API keys remain revoked. No Adlon write occurred.

## 2026-10-08 evening — Compact Mac runtime merged; TestFlight processing open

PR #229 merged as `bec145e55f99bc0ad8ef72314150fcab72e7dfc6`, deleting its task branch. All eight exact-commit workflows passed: hosted macOS app, repository policy, Linux engine/CLI/TUI/GTK, Flatpak packaging, Windows .NET x64/ARM64, Windows Store package, six-target native tools, and Adlon Windows engine x64/ARM64 native/ARM64 cross-build. Local full 341-test Swift suite and fresh Metal-library app/engine launch passed before merge. No Qwen3.5 2B weights or inference were used. Authenticated App Store Connect TestFlight still said “Submit a build to start testing” about 19:20 CDT despite Xcode's 12:53 CDT upload of build 875, so internal testing is unavailable until Apple processing is visible. All unused App Store Connect API keys are revoked. No Adlon data writes occurred; caches and fixtures stayed on the internal drive.

## 2026-10-08 — Hosted Swift 6.3 toolchain correction

The compact macOS vision PR #229 remains under CI review. The Xcode 26.3 hosted run failed during dependency resolution: MLX Swift 0.32.3 requires Swift tools 6.3, while Xcode 26.3 provides Swift 6.2. The macOS workflow now targets GitHub's macOS 26 image and explicitly selects Xcode 26.6, which Apple documents as including Swift 6.3. The bootstrap and runtime-egress policy checks passed for the prior PR head; full exact-head and exact-main CI remain to be verified after this workflow change. No new model weights were downloaded, and TestFlight build 875 remains unverified in App Store Connect.

## 2026-10-08 — Compact macOS vision candidate and MLX runtime update

The macOS picker now has an opt-in Apache-2.0 Qwen3.5 2B (4-bit) candidate pinned to an immutable Hugging Face revision. It is not the automatic recommendation. The MLX Swift runtime moved from `mlx-swift-examples` 2.29.1 to `mlx-swift-lm` 3.32.3, with the existing Qwen3-VL weight adapter updated for the new model protocol. FileID still fetches and verifies the pinned repository itself, then passes only its local cache directory to the MLX factory; an unexpected repository is rejected and the old model-specific prompt/stop-token settings remain. The existing memory admission guard is unchanged. No new weights were downloaded, and no Qwen3.5 inference or quality comparison is claimed. The previous Qwen3-VL 4B inference run was declined by the memory guard on the 16 GB M1 Pro. Opt-in weight download approval and rights-cleared model evaluation remain open.

At 17:58 CDT, a fresh App Store Connect TestFlight reload still showed **No Builds** for FileID. Uploaded build 875 remains unavailable for owner installation or internal-group assignment. Apple processing is not complete/visible; follow its build status and use Apple support if it remains absent beyond the documented processing window.

Local macOS engine and app builds pass, and the full serial Swift suite passes 341 tests across 65 suites with a fresh worker path. The Rust manifest consistency suite passes 2 tests. Bootstrap supply-chain policy passes 18 tests, runtime-egress policy passes 23 tests, and both direct policy checks pass after reviewing their exact script/source digests. An isolated debug bundle assembled from the same scratch build launched both app and engine and displayed only the internal-drive three-file fixture, then closed cleanly. The new MLX Metal library built successfully (175 MB), the second invocation hit its matching revision stamp, and the SwiftPM source stayed clean. The bundle was reassembled with that new library; app and engine launched, then the temporary instance closed. Neither smoke test exercised model inference. The normal `run.sh` initially encountered generated Xcode 27 patches in its ignored SwiftPM MLX checkout; those exact script-generated changes were restored, and default `swift package resolve` now succeeds. Hosted macOS CI was corrected to select Xcode 26.6 for the Swift-tools-6.3 requirement; exact-head and exact-main checks remain open. The uploaded TestFlight 0.1.1 (875) is from the earlier main commit; this runtime update has not been uploaded to Apple. All model/cache/build/test artifacts for this work are on the internal drive; Adlon remains read-only example data.

## 2026-10-08 — Related-take proposals, IPC v1.11

The Mac Best Takes window can now ask the engine for visually similar media among its current search results, review proposed membership, and then use the existing explicit event save. Swift and Rust engines compare current-model CLIP embeddings and file creation dates in bounded groups, excluding known byte-identical copies, derived exports, and files already assigned to a group. Returned cosine similarity is not an outcome score. No file or catalog mutation occurs on suggestion. This does not establish automatic detection of a hit, catch, gift, or any other outcome; all outcome ranking still requires reviewed evidence. Schema and Swift/Rust/C# DTOs moved to IPC v1.11; no migration, dependency, or model download was added. Synthetic regression covers similar video keyframes, unrelated footage, far dates, copies, derivatives, and old-model embeddings. Local full Swift tests passed (167 shared, 21 app, 340 engine); pinned Rust 1.90 all-target tests and strict Clippy passed; GTK 38 tests and strict Clippy passed. Local .NET is unavailable; GitHub CI must validate C# and package targets. The 0.90/20-minute proposal filter still needs rights-cleared calibration and catalog-wide job design.

## 2026-10-08 — Unused API key revoked; owner enrolled for TestFlight

With the owner's action-time approval, revoked unusable team Developer key `6VXJ3PBDMS`; App Store Connect now shows **zero active team API keys** and three revoked upload attempts. Xcode's authenticated upload of build 875 succeeded independently of these keys. Added only `adammnolle@gmail.com` (the Account Holder/Admin) to the existing `FileID Internal Testers` group. The group shows **1 tester, 0 builds, No Builds Available** as of 13:08 CDT; Apple processing and build assignment remain open. No invite was sent to anyone else.

## 2026-10-08 — App Store validation and build 875 upload

Xcode Organizer rejected build 874 because `LSApplicationCategoryType` was absent and the packaged `mlx.metallib` and embedded provisioning profile were mode 0600. `assemble_app.sh` now declares `public.app-category.productivity`; `testflight.sh` makes the bundle readable and traversable before signing. Signed build 875 (`platforms/apple/dist/FileID-0.1.1-875.pkg`, SHA-256 `886f10c6c944476e5ee281168915f72b4b51bf622dc01f149e44ef79410cdf27`) passes extracted-app strict code-signature, installer signature, category, and world-readability checks. Xcode Organizer's App Store Connect validation passed without errors. A local `.xcarchive` assembled with metadata-preserving `ditto` and matching FileID/FileIDEngine dSYMs uploaded successfully through Xcode's signed-in team account; Xcode shows build 875 as **Uploaded**. At 12:58 CDT App Store Connect TestFlight still displayed **No Builds**, so Apple processing, availability, and tester assignment remain to verify. No Adlon data or server volume was written. The unused replacement API key `6VXJ3PBDMS` remains active without an accessible `.p8`; do not generate another key to continue this upload path.

## 2026-10-08 — Best-take review slice and TestFlight key download blocker

IPC v1.10 now defines typed event groups, take feedback, take evidence, and recommendation responses. The Mac engine and shared Rust engine both create/edit/delete groups, record reviewed outcomes and preferences, journal corrections, and undo the last matching edit. Ranking puts the desired outcome ahead of technical quality and abstains on missing or stale evidence; it does not claim automatic event detection. A native Mac Best Takes window opens from Search & Moments, lets users group search hits, play/open takes, set a free-text goal, review outcomes, mark a preference, and Undo. Swift/C#/Rust DTOs mirror the schema. No database migration, model, or dependency was added. Automatic grouping/detection, temporal highlights, port-native review UI, and held-out accuracy remain open.

The opt-in Qwen3-VL 4B eight-frame fixture reached the existing memory admission guard on this 16 GB M1 Pro and did not run inference. The guard was preserved. Its Metal library must be copied beside the actual `EngineTests.xctest/Contents/MacOS/EngineTests` executable after signing, followed by `swift test --skip-build`; see TEST.md. The Mac app builds and the full serial Swift suite passes 527 tests across shared, app, and engine targets with `FILEID_TEST_ENGINE_PATH` set to the freshly built worker. Pinned Rust all-target tests pass (410 library, 411 binary, two IPC integration tests; two existing hardware tests ignored), as does strict all-target Clippy. The parallel Swift attempt launched the test runner as a media worker and failed eight existing worker-backed assertions; the configured serial rerun passes. Swift → Rust → Swift catalog/evidence/face-provenance/Undo round trip, catalog schema, current-doc, and reviewed runtime-egress-baseline checks pass. The first PR GTK CI compile exposed two native request initializers missing the new optional fields; those constructors now match IPC v1.10 and local GTK strict Clippy passes. Local `dotnet` is unavailable; C# compilation/test and native Linux-host checks require CI. Exact-head and merged-main GitHub CI remain to be recorded after merge.

All 38 local GTK tests pass after the request-constructor fix.

Signed Mac App Store package `platforms/apple/dist/FileID-0.1.1-874.pkg` was built from this slice's Mac sources on the internal drive (SHA-256 `67d60d67ec87ef26af4afb27598c6f456255ee08ee46fd218aa9ecc1814b4ae9`). `pkgutil --check-signature` and extracted-app `codesign --verify --deep --strict` pass. Its build number is 874; it has not been uploaded or processed by Apple. Later GTK/docs-only commits do not change the packaged Mac binary. No Adlon path was used.

With explicit user authorization, the second unusable App Store Connect Developer key `U84VDNT53Z` was revoked and replacement `6VXJ3PBDMS` was generated. The browser's confirmed one-time Download action again consumed the button without delivering a `.p8` file to the automation download handler or local Downloads directory. No secret was printed or committed. The replacement key is active but unusable for local upload; TestFlight still has zero builds. Apple's free Transporter app is an alternative upload route, but its App Store Get action stalled on the Apple account sheet; that sheet was canceled and Transporter was not installed. Do not regenerate keys repeatedly without a verified download path. Use an owner-operated browser download or an authenticated Apple-supported upload route, keep credentials private, and verify the actual build in App Store Connect before claiming availability.

## 2026-10-08 — PR #225 merged; exact-main signed macOS package and sandbox smoke test

PR #225 merged to `main` at `4e3d708a0bcfa153714ddb3d772f9d52d8294fe1`. It includes the macOS timeline, face-refresh, scan-progress, catalog-search, naming, and conventional photo-enlargement work plus shared Rust, GTK, WinUI, schema, and documentation parity described below. The signed Mac App Store package from this exact commit is `platforms/apple/dist/FileID-0.1.1-867.pkg` (local ignored artifact; SHA-256 `01d0659aeccb6cd5e3505bb2a5ab888ae79dee999c541c2867d51672c166cc53`). `pkgutil --check-signature` and extracted-app `codesign --verify --deep --strict` passed. The extracted, sandboxed app launched and scanned three files in an internal `/tmp` fixture, reported `Completed — 3 of 3 tagged`, showed all three in Library, and found document text through Search & Moments. No Adlon volume was selected or written. All eight exact-main GitHub workflows passed, including macOS, Linux/GTK, Flatpak, Windows engine/app/Store package, native tools, and repository policy; the Linux and Windows self-hosted jobs ran on isolated Adlon CI guests.

TestFlight has **no uploaded build**. Team API access, app record, signing identity, and App Store profile are ready. The App Store Connect in-app browser consumed a one-time team Developer API-key download without saving a `.p8` file. The first unusable key was revoked with user authorization; a second unusable key remained active pending a separate revocation answer. Use a signed-in browser with a working download handler or Apple Transporter, store any new key only in a private local path, then upload the verified package and confirm processing in App Store Connect. Do not commit key material. The broad next-version acceptance gates remain open.

## 2026-10-08 — macOS fixture smoke test and text-evidence retrieval

An isolated macOS app launch on an internal `/tmp` corpus found a scan-progress bug: the engine had finished three files, but the UI still displayed `Tagging 0 / 3`. The engine now emits its terminal progress snapshot before `scanComplete`; a rebuilt app showed `Completed — 3 of 3 tagged` on the same fixture. The native Search & Moments panel played the test clip and saved a timestamped manual chapter. File Tools previewed and exported a 640×360 JPEG as a 1280×720 PNG; Undo moved the unchanged export to internal recovery storage and left the original intact. The welcome sheet now respects `Skip for now` across launches, and stale photo-only and face-model-size copy was corrected.

Catalog search and chat now retrieve bounded snippets from existing `doc_fts` and `ocr_fts` indexes in Swift and the shared Rust engine. The actual macOS chat found text inside the scanned document, which previously returned no evidence. The default reply now labels sampled-frame uncertainty only when those results are present. An internal test corpus and isolated `CFFIXED_USER_HOME` kept the catalog, thumbnails, models, logs, and export recovery off Adlon. No model weights were present in that test home; the optional visual-model quality evaluation was skipped.

The full native Swift suite passed (337 engine tests plus app/shared suites); the App Store sandbox Release engine and app both built. Rust tests, pinned-toolchain strict Clippy and format passed; GTK Clippy and all 38 GTK tests passed. The C# IPC project ran 50 tests with no skips, and its changed DTO files pass focused formatting verification. The project-wide IPC formatting check on this Mac still reports eight unchanged legacy files; Windows-host CI remains authoritative for its full solution gate. Actual Swift ↔ Rust catalog, chat, index-job, conversion/enlargement and Undo probes passed. Schema, current-doc, model-license, reviewed-egress-baseline, runner-policy, and diff checks passed. These are development checks; held-out face/moment quality, model-backed runtime, Linux/Windows native UI and TestFlight upload are still open.

## 2026-10-07 — Orient imported face boxes before native refresh

Native ImageIO decoding already rotates images using EXIF. Imported Rust pixel boxes now undergo the matching orientation transform before both landmark matching and fallback cropping. Native normalized boxes remain unchanged. Source orientation is read from the same ImageIO source as the bounded decoded pixels; invalid orientations or rotated legacy pixel boxes without source dimensions fail closed. Native processing labels advance to v3 so prior caches refresh through the existing correction-preserving path.

Actual encoded/decoded JPEG fixtures verify the same colored crop region across all eight orientations, including a 90° case where the old crop picks background. Geometry/cache tests pass (13); the JPEG regression passes. Portable upright decoding/refresh, UI coverage, calibration, and hardware recognition-quality gates remain pending.


## 2026-10-07 — Preserve event words in names with confirmed People

Fixed the shared Swift/Rust smart-name formatting path so a surname alone does not erase an event/place word (`Alex Jones` plus `jones-beach-sunset` now retains `Jones Beach Sunset`). Full confirmed names and their generated first-name prefixes are removed as complete prefixes; conjunctions are removed only between confirmed names. This avoids duplicated two-person prefixes while preserving unrelated event words. Matching regressions failed before the fix and pass in both engines. Naming preferences, companion-file grouping, and human preference/quality evaluation remain pending.


## 2026-10-07 — Native face refresh batches and persistent retries

Canonical v24 adds source/model/bbox-scoped face refresh failures without rewriting People or corrections. Native refresh advances through bounded 5,000-face batches, records failed attempts with 60-second-to-one-hour exponential backoff, leaves canceled work eligible, and clears retry state after successful persistence. Edited sources/boxes and different model namespaces bypass old delays. The old permanent in-session failure skip is removed. All 521 native Swift tests in 104 suites pass for the face-refresh slice; synthetic tests cover retry timing, newer-row progress, correction races, preserved person membership, malformed-vector repair, and database reopen. Portable execution and user-visible coverage/retry controls remain unfinished.

The retry table and existing identities/corrections survive the actual Swift → Rust → Swift internal catalog round trip. Rust tests (407 library / 408 executable / two manifest), strict Rust and GTK Clippy, schema/current-document/egress checks, and diff checks pass. Native current-namespace cache selection now also validates finite, unit-length vector contents rather than accepting size alone; a new synthetic test verifies invalid cached floats become eligible and retain person membership after repair.



## 2026-10-07 — GTK manual chapter editor and catalog search

Added native GTK Search & Moments with text and timestamp search, bounded image previews, manual chapter create/update/delete, and Undo through the shared Rust catalog. Weak signal subscriptions and generation checks discard stale previews/responses and detach when the dialog closes. Chapter search results select their matching marker for editing. No dependency was added.

Verified actual GTK widgets against the Rust engine on this Mac using only `/tmp/FileIDLinuxToolsQAData/Picture.png`: create, update a single chapter, delete, Undo, and search the restored title/description/timestamp. The fixture source hash remains unchanged. Strict GTK Clippy and debug build pass. This is not Linux-host acceptance; automatic chapters and video playback remain unfinished here.


## 2026-10-07 — Conventional photo enlargement and native port tools

Added optional IPC v1.9 `ToolRecipe.allowUpscale`, mirrored in Swift/Rust/C#. Existing recipes continue to downsize only. macOS uses oriented ImageIO decoding and high-quality CoreGraphics interpolation; Rust uses its existing Lanczos3 resize path. All outputs use the bounded original-preserving preview/execute/journal/Undo flow. This is conventional enlargement, not neural super-resolution. Other tool kinds reject true. Completed, failed, and undone plans require a fresh preview; history now retains undone exports with recovery paths.

Added native WinUI and GTK File Tools dialogs with catalog search, multi-selection, available recipes, output folder picking, exact preview, execution, history and Undo. Requests are correlated, input changes invalidate previews, and listeners/tasks detach on close. WinUI controls pass API/type checks against actual SDK/IPC assemblies with generated-field/service stand-ins; full Windows app build/runtime is still pending. GTK builds with existing locked dependencies, passes strict Clippy and 38 tests on this Mac, and its actual internal-fixture flow produced a 64×32 export from a 16×8 PNG, preserved the original bytes, and moved the export into journaled recovery via Undo. The macOS GTK QA engine initially stalled in dyld opening the Desktop executable; staging that same binary under `/tmp` restored Ready without modifying transport. Actual Linux hardware is still required.

Full Swift validation passed 518 tests/104 suites (two explicit model-evaluation tests skip without opt-in); Rust passed 407 library/408 executable tests plus two manifest tests, with two throughput tests intentionally ignored; C# IPC passed 50 tests. Saved legacy and enlargement plans crossed Swift/Rust execution and persistent Undo. Focused post-history-change verification is recorded in the tool logs. Egress/source review stays local-only. No shipping dependency, model-stack change, commit/push, release, hosted CI acceptance, or full five-feature completion is claimed. The approved evaluation model is downloaded; the memory guard and pending FFmpeg dependency question remain unchanged.

## 2026-10-07 — Windows manual Moments surface wired; native acceptance pending

Added a native WinUI Search & Moments dialog from Library. It routes correlated catalog responses through the engine client, searches existing file/chapter evidence, opens local-file video playback at a requested timestamp, creates/edits/removes markers and requests durable chapter Undo. Edits and preview remain catalog/local-file operations. Request IDs and spawn generation protect against stale responses; engine restart clears pending state with a refresh instruction. The dialog owns and disposes its player/subscription, and selected chapter seeks survive delayed media preparation. Stored invalid/out-of-duration timestamps report a playback limitation rather than overflow. Automatic analysis remains unavailable in the shared engine; Linux's panel is still unimplemented.

Validation: C# syntax and XAML XML checks passed; the new control compiled with actual cached WinUI/Windows SDK/IPC references in a temporary type-check project, using generated-field and engine-facade stand-ins. This is API/type checking, not a full app build or runtime test. The native app restore/build on this Mac did not pass runtime-identifier/locked-assets checks; full WinUI build, app tests, formatting and real playback still require the Windows environment. IPC schema tests passed all 49 cases. Existing modified C# files retain the repository's canonical line endings to avoid whole-file churn. The engine-client reviewed digest was updated after a catalog-event-only audit; no download or network routing was added. The full five-feature goal remains active and incomplete.

## 2026-10-07 — Approved model evaluation cache and bounded sequence decoding

The owner approved downloading the registered Apache-2.0 Qwen3-VL 4B model for evaluation and instructed continued implementation. The pinned MLX revision `552af30c9952c44f1e1a27c7c5810ded58e892bc` downloaded through the existing integrity-checking downloader into `/tmp/FileIDMomentQAData/huggingface`; the explicit opt-in download test passed. Added `FILEID_HF_CACHE_ROOT` to the shared macOS cache-path resolver so engine and app use the same isolated model directory. Built pinned MLX Metal kernels into the test directory. Inference remains unevaluated: the 16 GB host had about 4.2 GB available, below the existing 5 GB model budget plus safety reserve. The load safeguard was retained; downloaded weights are not a recognition-quality result.

Native QA confirmed chapter search and precise playback at three seconds. The new bounded `--sample-video-sequence` child decodes up to eight 256-pixel frames in one launch, checks source metadata before/after, creates outputs without overwriting, and cleans partial results on failure. Timeline jobs cancel this worker and deduplicate actual presentation timestamps before inference, allowing low-frame-rate clips with at least two distinct frames. An isolated 2 fps H.264 fixture returned eight samples at two distinct times in about half a second, preserved its source hash, and rejected occupied outputs without changing them. Default Swift validation passed 515 tests across 104 suites; model download/inference tests require explicit environment opt-in.

The shared Rust VLM server now constructs bounded one-to-eight-image requests in order, enforces an aggregate encoded-image budget and generation/input limits, and retains authenticated loopback-only, no-redirect transport. Focused tests cover image order, empty/oversized requests and aggregate sparse-file rejection. This adapter is not a portable video worker or UI; those remain required. Strict pinned Clippy passed after integration. The unconnected portable moment-parser draft is held outside the repository at `/tmp/fileid-portable-moments-draft.rs` until a decoder/job path can use it.

A dependency decision is pending for a bundled, vetted LGPL FFmpeg runtime to enable broad portable decoding/conversion/stabilization. No FFmpeg dependency or bundle has been added. The full all-platform feature goal remains active; best takes, cast/tracks, People backlog/calibration, naming preferences/companions, enhancement/reframing and portable native UI are still incomplete. No commit, push, merge, hosted CI or shipping acceptance is claimed.

## 2026-10-07 — Significant-moment sequence implementation and native playback fix

The active owner goal now requests all five features on every platform, superseding prior Windows feature-work deferral. Local `codex/next-version-scope-audit` work adds IPC v1.8 optional `timelineMode` in Swift/Rust/C#, macOS depth selection, overlapping four-second/eight-frame visual inference with quiet fallback and motion-peak placement, bounded JSON/frame references, low-confidence chapter drafts, and per-window sampled coverage for resume. Publishing rechecks the decoded source, catalog revision, and running job in a transaction. Reanalysis removes only that window's unedited drafts and preserves user corrections, including model abstention. No dependency or model weight was added to FileID.

Native isolated-app review reproduced a SIGABRT in `_AVKit_SwiftUI` metadata when opening Moments. Replaced SwiftUI VideoPlayer in Moments and Chat with a small AVPlayerView bridge that retains seeking/controls and pauses/detaches on teardown. Corrected the Moments row label's full-width hit shape. QA uses `/tmp/FileIDMomentQAData` and a separate bundle ID; installed release and Adlon data remain untouched. The isolated app has no installed visual model/Metal library, so this run cannot establish model-backed recognition quality.

Validation so far: 509 Swift tests across 102 suites pass, including seven new moment/parser/persistence tests; both native Release products build; pinned Rust 1.90 tests pass (402 library, 403 executable, two manifest integrations; two existing throughput benchmarks ignored), strict Clippy and rustfmt pass; all 49 C# IPC tests pass and changed DTO formatting passes. Full C# formatting reports pre-existing findings in other IPC files; full WinUI/GTK execution is not verified here. Actual Swift→Rust→Swift catalog/provenance/correction/Undo and native health probes pass; 23 runtime-egress mutation tests pass. DeepAnalyze's reviewed digest was updated after confirming inference-only changes. Portable moment decoding/inference/UI, real-model evaluation, tracks/cast, best takes, face calibration/backlog, naming preferences/companions, broad tools/enhancement/reframing, and release/hardware gates remain required. No commit/push/merge or hosted-CI acceptance is claimed; goal stays active.

## 2026-10-07 — Five requested features audited; remaining delivery plan expanded

Audited local source at `b1d00681` against the owner's original next-version request. Best-take outcome/quality storage exists, but production goal-conditioned ranking does not. Native photo/chapter and limited macOS SDR video exports exist; Swift/Rust explicitly advertise stabilization/upscale/tracked reframing unavailable, and portable video export remains unavailable. Moments include manual markers, local timestamped speech, sparse captions and low-confidence caption-transition chapters, not reliable dense event recognition or a complete movie cast/catalog. Concise naming and face alignment/provenance/persistence improvements exist; naming preference/companion acceptance and measured face accuracy/speed remain open.

Expanded NEXT_VERSION.md in place with source evidence, M0–M6 delivery details, broad-event evaluation and abstention, supported conversion/repair tiers, shared evidence/operations design, People calibration and incremental refresh, enhancement fidelity, tracked aspect variants, and prioritized additional improvements. Updated NEXT.md and appended rationale to DECISIONS.md. Work is documentation only on `codex/next-version-scope-audit`; no product code, dependency, weight, schema, installed app, or protected example data changed. `python3 shared/scripts/check_current_docs.py` and `git diff --check` passed. No commit/push/merge or fresh hosted-CI/hardware acceptance is claimed.

## 2026-10-07 — Mac and Linux milestones merged; main CI follow-up

PR [#222](https://github.com/WebWorldWide/FileID/pull/222) merged as `cf61a6ab1df44caf9589fb4abb38f704dcea05e5`. Its macOS timeline worker adds bounded, cancellable low-resolution visual-change signals to guide sparse model sampling; these signals are not event detection or proof that an event did not occur. Exact-head macOS build, App Store sandbox build, tests, integration probes, and privacy checks passed in [run 37675371238](https://github.com/WebWorldWide/FileID/actions/runs/37675371238); policy passed in [run 37675371126](https://github.com/WebWorldWide/FileID/actions/runs/37675371126). The merged-main macOS workflow [37679170907](https://github.com/WebWorldWide/FileID/actions/runs/37679170907) and policy workflow [37679170836](https://github.com/WebWorldWide/FileID/actions/runs/37679170836) both passed.

PR [#223](https://github.com/WebWorldWide/FileID/pull/223) merged as `05a162be34700d9b42255e9d8b19c072ec2cc033`, now `main`. It completes the Linux GTK six-tab shell, restores first-run model-download progress from current IPC events, and adds Restructure preview, selective apply, and undo. Rebased exact-head Linux, Flatpak, and policy workflows passed in [37679667260](https://github.com/WebWorldWide/FileID/actions/runs/37679667260), [37679667248](https://github.com/WebWorldWide/FileID/actions/runs/37679667248), and [37679667238](https://github.com/WebWorldWide/FileID/actions/runs/37679667238). The merged-main Linux engine/CLI/TUI/GTK workflow [37680534466](https://github.com/WebWorldWide/FileID/actions/runs/37680534466) passed, including Rust tests, Clippy, health probes, and privacy checks on `adlon-fileid-linux`; repository policy [37680534735](https://github.com/WebWorldWide/FileID/actions/runs/37680534735) passed. The merged-main Flatpak workflow [37680534406](https://github.com/WebWorldWide/FileID/actions/runs/37680534406) was still running at 2026-10-07 20:33 UTC, stalled in the GitHub-hosted `Install flatpak + flatpak-builder` step. It has a 60-minute job timeout; do not report full main CI green until it completes.

All Adlon jobs use isolated CI guest disks. The Adlon example-data volume was not mounted, read, indexed, or modified. Preserve that boundary in future testing. Runtime-egress regression tests passed 23/23; no new runtime network destinations were introduced. Current main: `05a162be34700d9b42255e9d8b19c072ec2cc033`.

TestFlight: the team API-access request and internal-use agreement were accepted. The upload API key still needs to be created and installed locally; no build has been uploaded. The TestFlight app record and internal tester group already exist. Continue only with the still-pending user approval for creating the App Store Connect API key, then validate the signed sandboxed archive before upload.

## 2026-10-03 — Sparse timeline chapter drafts merged (PR #214)

PR [#214](https://github.com/WebWorldWide/FileID/pull/214) was squash-merged to `main` at `ba12b17b738bca1567e37daa72ed8cdcc5b985e6`; exact PR head was `08f21faf1f60750ffd090700c840495346659ada`. Mac timeline jobs now make reviewable low-confidence chapter drafts only when a sampled caption changes and the next frame confirms the transition. Drafts store source revision/model provenance, are labeled as sparse/unverified, refresh the selected video after job completion, and preserve accepted user edits. Cancellation and source revision are checked before persistence. No schema, IPC, dependency, Windows, or Linux source change.

Exact-head macOS workflow `37143652457` and action-pin policy `37143652446` passed. Local validation passed: 491 Swift tests across 99 suites, including four chapter tests; Release app/engine builds; catalog schema; runtime-egress; current-document; self-hosted-runner policy; diff checks. The PR branch was deleted. Post-merge macOS `37145111901` and repository-policy `37145111879` both pass on `ba12b17b738bca1567e37daa72ed8cdcc5b985e6`. The macOS run passed Release engine/app and Store-sandbox builds, 491 tests, cross-engine merge, health/catalog recovery, smoke, and privacy probes. GitHub noted existing Node.js 20 action deprecations; no check failed.

The preceding TestFlight scaffold merge `6cde4a817e276b5b325fa36f9a7926e2abdf073a` has all seven workflows green; runner IDs are recorded below. The independent Windows Store PR #213 and its checkout were left untouched.

## 2026-10-03 — TestFlight sandbox scaffold merged to main; all seven workflows green

PR [#212](https://github.com/WebWorldWide/FileID/pull/212) was squash-merged at `6cde4a817e276b5b325fa36f9a7926e2abdf073a`; corrected PR head was `cb5bea3c10b8cde29fd3e95422eadc8d80b4268f`. The Store-only app/helper sandbox build, bookmark flow, container-local model cache, packaging/upload script, and Swift/Rust/C# IPC mirror are on `main`. Local credential preflight confirms TestFlight upload cannot proceed without a Mac App Store provisioning profile, usable Apple Distribution app identity, Mac Installer Distribution identity, and App Store Connect API key. The app record `6818813859` and `FileID Internal Testers` group exist; no build was uploaded.

All seven merged-main workflows pass on `6cde4a817e276b5b325fa36f9a7926e2abdf073a`: Linux `37140880192`, macOS `37140880181`, repository policy `37140880104`, Linux Flatpak `37140880171`, Windows app `.NET` `37140880225`, Windows engine `37140880180`, and native tools `37140880202`. Linux used `adlon-fileid-linux`; Windows app and cross-engine jobs used `adlon-fileid-windows`. Native x64 Windows engine tests and smoke probes passed on Adlon. The example-data corpus was not mounted or accessed; jobs used isolated runner guest disks.

## 2026-10-03 — TestFlight sandbox and App Store Connect setup

The Mac App Store variant has dedicated app/helper sandbox entitlements, scoped bookmarks for selected roots and export destinations, helper-side bookmark validation/retention, and an app-container model cache. Developer builds keep their existing Documents cache behavior. IPC v1.7 carries bookmark fields and folder-grant commands in Swift, Rust, and C# DTOs. `platforms/apple/scripts/testflight.sh` builds, signs, packages, verifies, and uploads when all local owner-managed assets exist.

Registered App ID `com.fileid.app`, created macOS App Store Connect record `6818813859`, and created internal group `FileID Internal Testers`. Automatic build distribution is off; the group has zero testers and zero builds. TestFlight upload, processing, install, and real sandbox acceptance are not complete. Keep certificates and `.p8` keys outside Git and Adlon. After owner-managed signing/API assets are installed, run the script, wait for processing, and validate sandboxed scan/export/model download.

## 2026-10-03 — Event and timestamp chat retrieval merged; main CI green

PR #210 merged to `main` as `e272fb233eaf7db2180e10c7a497f5d631c8e0b7`. macOS chat now resolves exact titles of explicitly user-edited event groups, parses `MM:SS` and `HH:MM:SS`, and searches timestamped chapter/passage/person evidence within the selected event. Chapter and passage intervals must contain the requested time; point observations may be within 15 seconds. Stale chapter/passage evidence is excluded, and event/time filters survive conversational refinements. This retrieves existing evidence; it does not generate chapters, fill coverage gaps, or claim complete event detection. No schema, IPC, model, dependency, or network changes.

Four focused event/time tests pass. The full native Swift suite passes 483 tests in 96 suites; Release engine/app builds pass. Current-document, catalog-schema, runtime-egress, and diff checks pass. Exact-head PR checks: macOS `37124464429`, repository policy `37124464443`. All five main workflows pass on `e272fb233eaf7db2180e10c7a497f5d631c8e0b7`: macOS `37125792358`; repository policy `37125792306`; Linux `37125802324`; Windows engine `37125802333`; Windows app `37126581678`. Linux jobs ran on `adlon-fileid-linux`. Windows x64 and ARM64 cross-builds ran on `adlon-fileid-windows`; native ARM64 engine tests ran on hosted ARM hardware. Adlon's example-data volume was not mounted or accessed. The feature branch was deleted; `origin` has only `main`. Preserve the unrelated existing local `codex/store-msix` worktree.

Next Mac slice: populate the timeline with bounded, cancellable timestamped evidence and explicit coverage; then measure scheduler contention before tuning resource limits. The full next-version goal remains active. Windows/Linux feature work and physical acceptance remain deferred until the owner is on that PC. See `AGENT_HANDOFF.md`.

## 2026-10-03 — Confirmed-person chat retrieval merged; main CI green

PR #208 merged to `main` as `244bc7b5a1d873ce8fc7020bd828d7e0f4acc80b`. macOS chat resolves exact saved People labels and first-name aliases, applies identity filters before limits, returns timestamped appearance evidence, labels user-confirmed and unverified model-linked observations distinctly, and carries identity filters through refinements. Four focused tests and the complete native suite (480 tests in 96 suites) passed. Current-document, catalog-schema, runtime-egress, and diff checks passed; both Release products rebuilt locally. No IPC, schema, dependency, model, or network changes.

All five GitHub Actions workflows passed against the exact merge SHA: macOS `37121130979`; repository policy `37121130970`; Linux `37121199441`; Windows engine `37121199224`; Windows app `37121917095`. Linux workflow jobs ran on `adlon-fileid-linux`. Windows x64 and ARM64 cross-builds ran on `adlon-fileid-windows`; native Windows ARM64 engine execution used hosted ARM hardware. Adlon data volume was not mounted or accessed; no example data was modified. `origin` contains only `main`; the feature branch was deleted. An unrelated existing local `codex/store-msix` worktree is intentionally preserved.

Next Mac slice: event/temporal retrieval over existing chapter, observation, event, and take evidence. The full next-version goal remains active. New Windows/Linux product work and physical acceptance are deferred until the owner is on that PC. See `AGENT_HANDOFF.md` for next-agent instructions.

## 2026-10-03 — Scan admission timing instrumentation

Scan workers now measure time spent waiting for their background CPU reservation. `TaggedFile.admissionWaitMs` stays engine-internal and ephemeral; the existing local JSONL `batch` event reports admission-wait P50/P95/max and count delayed over 1 ms, separately from `perFileTotalMs`. No file paths, database fields, IPC fields, dependencies, or network behavior were added.

The focused foreground-contention test passes, as do all 478 Swift tests across 96 suites. Both Release products build, and `bash run.sh --no-wipe` launched FileID and FileIDEngine while retaining the local library. The eight existing `ScanPipelinePerfTests` are synthetic discovery/writer checks: their 3,339–6,012 files/s batches show `visionP50Ms: 0` and `utilization: 0`, so they do not measure tagging throughput. Both standard FileID model directories contain no files, so no model-backed scan benchmark was run and no capacity tuning is justified yet. The no-new-egress audit passed. Adlon data was not used.

Next, capture actual scan and admission-wait percentiles with installed local inference weights and internal-drive fixtures while foreground work runs. Compare stage timings and memory before changing scheduler capacity or adding I/O/memory estimates. The full next-version feature plan remains active; keep Windows/Linux implementation and hardware acceptance deferred until the owner is on that PC.

## 2026-10-03 — Scan tagging scheduler accepted on main

Each macOS scan worker now reserves one background CPU unit while `Tagging.processFile` runs. The permit yields to interactive inference, retries temporary capacity conflicts with cancellation checks, and releases after the file completes. `Hardware.workerCap` remains the outer worker bound. Per-file scan I/O and memory are not estimated yet; throughput under contention still needs measurement before changing either bound.

The 10 scheduler tests and full native suite pass: 477 tests across 95 suites (162 Shared, 20 App, 295 Engine). The Release no-wipe launcher rebuilt and started FileID plus FileIDEngine without resetting the local library. PR #206 passed exact-head macOS and policy runs `37113626893` and `37113626892` at `da98182442a02fe051d62e17878362d63b4102f8`, then squash-merged as `e0acedc50ceb1574cf1f150271d3243a532eedaa`.

All five final-main workflows passed on `e0acedc50ceb1574cf1f150271d3243a532eedaa`: macOS `37114730291`, repository policy `37114730266`, Linux `37114739219`, Windows app `37114739168`, and Windows engine `37114739211`. All four Linux jobs ran on `adlon-fileid-linux`; Windows app x64/ARM64 and Windows engine x64/ARM64-cross ran on `adlon-fileid-windows`; Windows engine ARM64-native ran on a hosted ARM runner. GitHub has only `main`; PR #206's feature branch was deleted. The unrelated local `FileID-msix-store` worktree remains on `codex/store-msix` and must be preserved. No Adlon example-data paths were used as inputs or outputs.

## 2026-10-03 — Schedule face embedding work

At that increment, FaceClustering obtained a background CPU reservation for each source image before running the bounded ArcFace face-print extraction pass. The existing four-image extraction cap remains in force. PR #206 subsequently added a CPU reservation around per-file scan tagging; discovery, separate Vision/CLIP stages, conversions, and other heavy jobs remain outside shared scheduler admission.

The scheduler suite passes all 10 tests. Full native Swift validation passes 477 tests across 95 suites (162 Shared, 20 App, 295 Engine), using an external scratch directory to avoid code-signing failures caused by Finder metadata in the project-local dependency cache. The Release engine and app build, and the final `bash run.sh --no-wipe` launch kept the existing library state and started both app and engine processes. This change does not establish face accuracy, interactive latency, or complete scheduler coverage. Adlon remains example-only; fixtures ran on internal temporary storage.


## 2026-10-03 — Shared Mac resource admission

The Mac now has a process-wide scheduler that atomically reserves estimated memory, CPU concurrency permits, and storage-I/O permits across native catalog indexing and DeepAnalyze model loading/inference. Resident VLMs retain their memory claim while releasing load-time CPU/I/O; interactive requests queue ahead of background waiters, and catalog index jobs pause durably when they cannot fit. Apple GPU/ANE work shares the unified-memory budget. The scheduler remains process-local and does not yet cover every heavy pipeline or measure actual CPU/I/O pressure.

PR #203 passed both exact-head checks at `8794d771fd507936f75d7ad1801fcaf9ff760bbc` (macOS `37107056401`, policy `37107056412`) and merged as `186af22280b0cd9339d821ec71cf8e004e576496`. All merged-main checks passed: macOS `37108172094`, policy `37108172101`, Adlon Linux `37108273420` (all four jobs on `adlon-fileid-linux`), Windows app `37108273150` (x64 and ARM64 on `adlon-fileid-windows`), and Windows Engine `37108273213` (x64 and ARM64 cross-build on `adlon-fileid-windows`; native ARM64 hosted). The remote feature branch was deleted; `origin` has only `main`.

Local Swift validation passes all 473 tests across 95 suites (162 Shared, 20 App, 291 Engine), including six scheduler tests and index deferral/retry after a resident model unloads. Clean Release Engine and app builds pass. The no-wipe launcher uses the existing Xcode 27-compatible MLX Metal builder; its first clean-cache build produced the 97 MB kernel library and launched FileID while preserving the local library, caches, logs, and preferences. An isolated actual-process Engine fixture passed index recovery/cancel/retry. Bootstrap integrity (18 tests), runtime-egress mutation tests (23), known-blockers egress audit, catalog/schema/license/document checks, shell syntax, and diff checks pass. The first exact-head policy run caught a stale reviewed-source hash for `DeepAnalyze.swift`; diff review found no network-path change, the inventory was refreshed, and final exact-head checks passed. New feature work and physical acceptance on Windows/Linux stay deferred until the owner is on that PC. Adlon was not used as a data source or output destination.


## 2026-10-03 — Index jobs merged and retrieval baseline accepted

PR #201 passed all eleven checks at `e86f17c467916164c89af3dfc83069051c6d0654` and merged at `d1208df1967cc35d1aa27b5ec32ed8f0eb17b39c`. All eleven merged-main checks also passed. Hosted macOS run `37101046158` ran 466 tests and actual-process catalog/index recovery fixtures. Adlon Linux run `37101046113` passed all four jobs on `adlon-fileid-linux`; Windows engine run `37101046112` passed x64 and ARM64 cross-build jobs on `adlon-fileid-windows` plus hosted native ARM64. Windows app run `37101046114` passed both packaging jobs on `adlon-fileid-windows`; x64 job `111140478096` executed all 48 IPC tests with zero skips and verified its TRX. ARM64 cross-builds validate compilation/lint, not native execution. Local Release engine/app products, Release health/index process probes and the twenty focused post-extraction tests pass. Its source branch is removed. Evidence JSON and inspected runner logs are retained under the internal-drive `~/.codex/fileid-handoffs/` directory.

All eighteen checks on retrieval baseline main `94c96d51caf43007c147b0bb584bfcec8124e3e7` passed. Adlon Linux run `37093055639`, Windows engine run `37093055626` and Windows app run `37093055618` succeeded. Actual Network Service x64 app job `111117286936` executed all 48 IPC tests with no skips and verified its TRX; broader legacy app-service discovery still skips and remains a release blocker. Runner names and logs were inspected. Privacy baseline still has six release blockers, model replacements remain research candidates, and full NEXT_VERSION.md scope remains active. New PC features and physical hardware acceptance stay deferred.


## 2026-10-02 — Durable native search index jobs

Native index preparation now has persistent catalogIndex state/progress, explicit pause/cancel/retry, startup interruption recovery and conservative memory admission. Controls dispatch by worker kind and index retry needs no visual model. Tools displays search-index jobs and polls local snapshots while open. Cancellation checks cover row processing, compaction, snapshot loops and chunked cache reads. Retry uses verified snapshots and SQLite revision history, preserving the prior snapshot during a cancelled partial update. Admission counts historical disk caches as well as live/raw vectors. No dependency, model or migration was added; existing string-kind DTOs mirror the canonical description.

Focused native validation passed 20 tests across two suites, covering recovery/memory, mid-update cancellation, failure retry, historical-cache budget and graph cancellation alongside existing restart/delta/eligibility/ownership tests. All 466 native tests passed across 94 suites (162 Shared, 20 App, 284 Engine). Fresh native health and Swift → Rust → Swift catalog/evidence/face-provenance/Undo probes passed. A new actual-process native fixture proves interruption recovery, cancellation, explicit retry without a visual model and usable semantic IPC; both catalog round trip and index-job recovery now run in macOS CI. Initial hosted release compilation at `8f36caf4a3b8be397a28f09b771c79613a3ed361` exceeded Swift's type-check limit in the large detached-task closure. Extracted a typed worker helper and split memory arithmetic without changing behavior. Fresh local Release engine/app builds and Release health/index-job process probes pass. Exact-head/main CI remains pending. Baseline main PR #198 app x64/ARM64 jobs passed on Adlon; x64 executed all 48 IPC tests with no skips. Legacy full-service discovery remains skipped. The general atomic resource scheduler/model routing, text/catalog indexes and all remaining NEXT_VERSION.md features remain open. PC new features and physical acceptance stay deferred. Adlon corpus locations remain untouched.


## 2026-10-02 — Native persistent hybrid retrieval validation

Catalog v23 adds transactional model-separated embedding epochs/change logs, source invalidation and failed-file eligibility. The engine-owned CLIP HNSW cache restores a bounded checksummed graph/mapping pair, incrementally applies changes, and rebuilds on missing history, divergent database checkpoints, model mismatch or corruption. IPC v1.6 exposes optional keyword/semantic/hybrid mode, compatible query vectors and bounded limits. Native Library search/similarity now uses the engine; hybrid results preserve chapter/page evidence and verify current vector fingerprints. Cold preparation returns `indexing` and leaves keyword results available. PC DTOs/migrations remain coherent; new PC visual execution is explicitly deferred.

Local native validation passed 461 Swift tests across 94 suites with `FILEID_TEST_ENGINE_PATH` set to the freshly built engine and `--no-parallel`. Eleven new catalog tests cover restart/deltas, corruption/pruned history, source/user-evidence preservation, protected cache destinations/capacity, divergent same-generation checkpoints, rollback, hybrid timestamp evidence/failed filtering, input compatibility pre-ranking eligibility/recovery, file-scoped moment deduplication, and concurrent graph ownership. Engine/app products compiled during verification. Pinned Rust 1.90 strict all-target Clippy passed after boxing the expanded command variant without changing its wire encoding. Actual native health probes passed. Pinned Rust all-target tests passed (394 library, 395 binary, two IPC integration tests; two existing hardware tests remain ignored), as did the actual Swift → Rust → Swift catalog/evidence/face-provenance/Undo round trip. Final native validation also includes file-scoped deduplication before limits and concurrent refreshed queries. Final pinned Rust all-target tests/strict Clippy and the fresh cross-engine round trip passed again. Egress inventory mutation tests passed (23 fixtures), the reviewed-source digest reflects only local IPC additions, and the no-new-egress audit passed against the unchanged six-blocker release baseline. PR #198 passed all eighteen exact-head checks at `b220584041001be18d40ed3dcd0450fbb568e00c` and merged as `94c96d51caf43007c147b0bb584bfcec8124e3e7`. Merged-main Linux, macOS, native tools, packaging and policy passed; the four serial Adlon Windows jobs remain in progress/queued. Final main acceptance will be recorded after all complete.

This is a retrieval milestone, not completion of the full next-version plan. Durable budgeted/cancellable index jobs, additional embedding spaces, richer search, model routing, reversible chat actions, naming preferences, face calibration/history, dense timeline analysis, best takes and toolbox remain active. Windows/Linux feature implementation and physical acceptance stay deferred to the owner's PC. Adlon corpus locations were never used as write destinations.

## 2026-10-02 — Mac retrieval checkpoint merged; Adlon CI accepted

Cache compatibility PR #195 merged as `144bc4b20851e8b0baf873103200225e0c57192d` after both exact-head checks passed; its fresh main Mac/policy checks also passed. Native graph/snapshot PR #196 merged as `f9c2c6b461087c84d70a441eec92cc32a61dd5db` after both checks passed at `dff844f9be1fdcfcc9e98c8783f5bdcf43332960`. The final code passed all 450 native tests across 93 suites, native engine build and actual-process health probes. Fresh graph merged-main Mac run `37084108015` and policy run `37084108059` both passed at `f9c2c6b461087c84d70a441eec92cc32a61dd5db`. Benchmark source/results are committed; real accuracy and end-to-end search gates remain open.

All nineteen health merged-main checks passed at `db7e4e9fbd1cd65ca0219de5a6384fd5fad9c5cf`. Adlon Linux run `37075835327`, Windows engine run `37075835430` and Windows app run `37075835456` completed successfully. The actual NetworkService x64 app job executed all 48 IPC tests with zero skips, report verification and formatting. The broader legacy app-service discovery still skips and remains a separate release blocker; green CI does not establish full port acceptance.

The republished Store proposal was preserved in verified remote tag `archive/2026-10-02/store-msix-republished` at `07c0ad8e688e0293484ae628e9f3c7aeac862e90`, then removed with an exact-head lease. Its old local checkout is untouched. GitHub has only main after source-branch cleanup. The implementation worktree is no longer present; continue from the primary checkout or create a new managed worktree from latest main. Mac catalog integration and the full `NEXT_VERSION.md` scope remain active; new port implementation and physical PC validation remain deferred.


## 2026-10-02 — native index recall regression and benchmark

Release-mode benchmarking exposed loss of routes between dense clusters in the existing closest-only HNSW pruning. Diversified neighbour selection during insertion and trimming improved synthetic mean recall at ten from 62.5% to 100% on 100,000 × 512 vectors, and from 57% to 100% on 16,000 × 128 vectors. Each run uses twenty unseen queries and exact top-ten comparison. The final 100k run measured 1.07 ms warm index-only p95, 62.91 s build, 1.07 s save and 0.58 s load; restored results were identical. These are synthetic index measurements, not face precision or end-to-end search claims.

A smaller clustered retrieval regression test and reproducible release benchmark are included. Snapshot construction version 2 rejects older closest-only graphs. All remaining persistent catalog integration and held-out accuracy gates stay open. Cache-compatibility PR #195 passed both required checks at `686df8603c786800e128ecb8a9f1ec9d28d0f868` and merged as `144bc4b20851e8b0baf873103200225e0c57192d`. Health merged-main Windows checks are still compiling on Adlon; no failures are reported.


## 2026-10-02 — native nearest-neighbor snapshot groundwork

The existing Swift HNSW graph now has bounded, checksummed binary snapshots tied to an exact model identity and caller-supplied source revision. Restoration preserves node IDs, tombstones, graph topology and RNG state, so subsequent inserts retain deterministic behavior. Atomic disk writes use the shared read-only-location guard; invalid files, graphs, model identities and source revisions are rejected. Four new tests cover restored search/insertion equality, empty indexes, incompatible/stale snapshots, corrupted/truncated/bounded malformed input and protected output rejection.

This is a storage API, not yet a catalog-integrated persistent index. Automatic cache reuse, SQLite change tracking, entity mapping, rebuild recovery, hybrid engine retrieval and latency acceptance remain unfinished. The snapshot-only implementation passed all 449 native tests across 92 suites. The final combined diversified graph change passes all 450 native tests across 93 suites, including the clustered recall regression. No dependency, IPC or database schema changed.

## 2026-10-02 — macOS verified CLIP embedding compatibility

Mac search and restructure now use a shared CLIP space identity derived from the pinned image encoder, text encoder, tokenizer artifacts and preprocessing version. Local model loading verifies those artifact hashes. Newly inferred vectors must be finite, 512-dimensional and normalized; legacy `mobileclip_s2`, malformed and failed-file candidates are excluded rather than relabeled. Rescans refresh legacy image/video caches without replacing accepted names, user tags or face assignments. An unrenderable legacy OBJ clears only its incompatible derived embedding and records the completed attempt.

Native engine build and all 445 Swift tests across 91 suites pass with the actual worker binary. Native app build and actual-process health IPC checks also pass. The cross-engine catalog fixture was not rerun locally for this milestone because the prior Rust binary was unavailable; unchanged Rust behavior remains covered by CI. The reviewed egress-baseline check passes; six existing strict release blockers remain. No model weights were downloaded and no accuracy or retrieval-latency gain is claimed. Persistent nearest-neighbor indexes and hybrid engine search remain next work.

Owner priority is now macOS first; new Windows/Linux implementation and physical acceptance wait for the owner's PC. PR #194 merged after all 18 exact-head checks passed. Its fresh merged-main checks are still running. The unvalidated thirteen-file Windows restoration is preserved at `archive/2026-10-02/windows-safety-restore-rebased` (`e5f51dbe621a285327b15a07e984e36125ca6b22`); do not merge the older broad WIP wholesale.


## 2026-10-02 — Canonical health probes and genuine IPC test gate (merged in PR #194)

IPC v1.5 promotes the existing native health probe into the canonical contract and Rust/C# mirrors. Valid replies echo a bounded ASCII nonce and the actual process ID; invalid probes fail without echoing the input, and no probe re-emits ready or starts analysis. A shared actual-process fixture covers batched correlation, boundary/invalid nonces and recovery after rejection. The catalog fixture harness now explicitly decodes the UTF-8 wire protocol on Windows.

The Adlon Windows VM passed all 48 IPC tests, format verification and the nine TRX-guard cases in isolated C:\personal-ci\checks storage. Formatter-only repairs fix the existing IPC test project's encoding/whitespace. The Windows app workflow now has an unconditional IPC suite/report/format gate; its legacy app service-test discovery still skips and remains a release blocker. Rust 1.90, Swift and fresh hosted/main CI acceptance remain pending while this change is reviewed. The accidentally started Homebrew Rust 1.98 build was interrupted and is not acceptance evidence. No corpus data or model weights changed.

## 2026-10-02 — Day-end recovery and Adlon capacity repair

Atomic People merges PR #190 passed all sixteen exact-head checks and merged at 3d46a969. Clang 19.1.5 installed successfully in the existing Windows CI VM. Compiler-path PR #192 passed all four checks and merged at dddc365; fresh main run 37033359014 passed x64 and ARM64 cross-builds on Adlon and native ARM64 on hosted hardware. Linux CI setup failed because the guest disk was full; expanded only its existing internal-storage virtual disk to 128 GB and grew ext4 online, leaving about 47 GB free. All four Linux jobs subsequently passed on adlon-fileid-linux at main 3d46a969 (run 37028488104). The example-data corpus remains unmounted and untouched.

Verified and pushed annotated recovery tags for all 27 proposal heads, including advanced Store work, then removed those GitHub branches with exact leases and closed their proposals. Local Store work remains intact with an independent remote backup tag. Unfinished Windows safety/test parity is preserved at archive/2026-10-02/windows-test-parity-wip (5d06976c), not merged. Its genuine test gate exposes missing lifecycle, exact-trash and restructure safety APIs. The ordinary main app workflow currently skips tests; green packaging does not establish full app acceptance. AGENT_HANDOFF.md contains the continuation steps and exact failure/recovery references. The full next-version implementation and release gates remain unfinished.

## 2026-10-02 — Adlon x64 engine passed; cross-build needs Clang

Stable People PR #189 merged at ff6eda2 after all sixteen checks passed. Actual main bb33211 Windows x64 engine passed on adlon-fileid-windows. Its ARM64 cross-build failed in ring because clang was absent. Add the official Visual Studio LLVM component and per-job Clang path; do not weaken Clippy/build gates, stop other jobs or touch the corpus. Native ARM passed on hosted hardware. Actual Windows app jobs are still running. Atomic merge PR #190 and unfinished Windows safety/test-parity draft #191 have their own fresh checks; the full next-version goal remains active. The strict TRX report guard passed all nine fixtures on the Windows VM.

## 2026-10-02 — Atomic explicit People merges

A forced SQLite DELETE failure reproduced a Rust merge that reported success after committing partial assignments. Both engines now validate fresh selections and commit assignments, structured name transfer, counts and representatives in one transaction. Empty destinations inherit one complete source name; named destinations retain their identity. Rust SQL and worker failures emit a failed completion. Explicit merges still delete selected source rows; retained aliases/history remain pending.

Real-process fixtures pass six merge cases on each engine, including stale selections and forced rollback. Rust 1.90 Clippy passes; 393 library / 394 executable tests and two registry integrations pass (two preexisting ignored corpus tests). Swift passes 437 tests / 89 suites. Workflow pins/permissions, runner routing, catalog schema and three binary privacy scans pass. The macOS workflow now runs the cross-engine regression. Hosted review and actual Adlon matrix results remain required; this is not release acceptance.

## 2026-10-02 — Stable People integration after platform validation

Reclustering now updates retained identity rows instead of deleting and recreating them. Shared fixtures cover deterministic ID reuse and protected partitions; Rust real-catalog tests cover structured names, offline/unknown records, correction references, same-image exclusions and rollback after a forced insertion failure. Native consolidation retains absorbed identity records and hides empty unnamed records from People cards. Rust 1.90 Clippy passes with warnings denied; 391 library / 392 executable tests and the two registry integration checks pass. The native Swift suite passes 437 tests / 89 suites. Actual-engine catalog, Tools and Chat round trips and binary privacy checks pass. All sixteen GitHub checks passed at 7f03fff. Only documentation conflicts with bootstrap main were resolved; fresh merge-head checks remain required. This is not full release acceptance.

The Linux main CI jobs passed on Adlon. Windows bootstrap PR #188 moves the SDK install into the runner-owned cache and supplies Bash/Python paths; its initial runner-context expression was corrected to step scope. Both Windows app checks, native ARM64 engine and ARM64 cross engine checks passed; all six hosted bootstrap checks passed and #188 merged at bb33211. Actual main x64 engine is running on Adlon and passed service-account setup, Clippy and release compilation; its test build and remaining queued jobs still need inspection. The known WinUI test-directory skip remains a separate release blocker.

The full next-version goal remains active. Continue the NEXT_VERSION ledger after this milestone; preserve Adlon corpus read-only and use internal fixtures only.


> Snapshot of what's working and where we left off. Update at the end of every working session.
>
> **How to read this file:** newest entry at the top. Each entry is a one-day-or-one-release summary of what landed. For *why* a decision was made, see [`DECISIONS.md`](DECISIONS.md). For *what's next*, see [`NEXT.md`](NEXT.md). For *user-visible release notes*, see [`/CHANGELOG.md`](../../CHANGELOG.md).
>
> Older entries below V15.0 are historical context — load-bearing for archaeology, not for current state. Skim if you want the journey; skip if you want the destination.
>
> **Trimmed to a lean baseline (2026-05-21).** Only the most-recent entries are kept here; everything older lives in `git log`.


## 2026-10-02 — Full implementation resumed; resolve Adlon service bootstrap

The owner explicitly resumed the complete next-version objective with no day-end stopping requirement. The goal remains active until every product and release requirement is proven. PR #186 is merged at c3044395; its eighteen pre-merge checks passed. On main, all four Linux jobs passed on Adlon; Windows jobs failed before compilation because the service could not find Bash or install .NET into Program Files. The follow-up adds explicit per-job Bash/Python paths and a writable SDK cache, preserving non-admin service execution and all build/test assertions. Fresh Windows results are still required.

FileProvider created fifty-one duplicate/stale numbered copies and an invalid `refs/heads/main 2` file in the Desktop checkout. Thirty-seven copies were exact duplicates; the others represented older/intermediate snapshots, including omitted v22 migration and source-protection fixes. Copies and a hash inventory were preserved at /Users/adamnolle/.codex/fileid-handoffs/sync-duplicates-2026-10-02 before removing them from compiler/Git inputs. Canonical tracked sources were unchanged. Continue the full ledger after CI bootstrap, beginning with stable People IDs and transaction-safe correction preservation.

## 2026-10-01 — End-of-day integration and Adlon CI setup

The user requested a natural stopping point, integration into main, branch cleanup and clear next-agent instructions. The completed next-version milestones are ready for integration; this is not completion of the full next-version plan. Both Adlon repository-scoped runners are online in existing Linux/Windows CI VMs, with separate guest-disk checkouts and no corpus mounts. Reviewed-main Linux and Windows jobs now route there; PRs, native ARM, macOS, packaging and release publication retain the documented hosted paths. See CI_RUNNERS.md for paths, services, capacity and trust boundaries. Nine routing policy tests reject removal of main/fork/native-ARM guards.

The existing owner edits to release signing, Xcode 27 MLX kernel compatibility, engine-path tests and Serena configuration are included. Shell syntax and the exact reviewed bootstrap digests/tests pass. The native suite passes 430 tests in 87 suites after restoring the last complete face-cache milestone. Previously completed Rust checks remain 385 library/386 executable tests plus two integrations; final hosted/main CI verification is recorded in AGENT_HANDOFF.md.

Stable person-ID persistence is deliberately deferred: the native prototype passed focused tests but the Rust persistence path was unwired. Its complete recoverable patch is saved only on the internal Mac at /Users/adamnolle/.codex/fileid-handoffs/stable-person-ids-2026-10-01.patch (based on eb438d9). Shipping source retains the tested compatible-space safeguards, not the partial prototype. The next agent must finish both engines and transaction/correction fixtures before landing it. No Adlon example-data write or release publication occurred.

## 2026-10-01 — Reject incompatible face spaces before clustering

Both engines require coherent model/processing provenance, current catalog source revisions and normalized finite 128-d vectors before comparing faces. Native verifies the selected runtime space and rereads its input before persist; auto-merge ignores excluded faces and rechecks its space. Rust verifies its snapshot and returns current People unchanged for empty input. Unversioned stored person centroids no longer drive identity inheritance; face-ID overlap remains. Oversized batches reject instead of wiping an unexamined tail.

Native full suite passed 430 tests; Rust passed 385 library/386 executable tests plus two integrations. Focused deadline tests and the fresh native full run pass with original assertions after an earlier host-contention failure. No model promotion, dependency, threshold calibration or Adlon write is introduced. Durable incremental clustering, stable identity IDs and complete refresh/coverage remain required; legacy/offline caches may defer a whole pass. Native app build, actual pinned Rust 1.90 Clippy, cross-engine catalog/face/tool/chat round trips, schema/current-doc checks, three clean binary privacy scans and the no-new-egress audit pass. The strict runtime egress baseline still blocks release. Video commit 40db581 has all 18 hosted checks green; inspect newer commits independently.

## 2026-10-01 — Native video conversion through the export journal

IPC v1.4 adds a video recipe. Native Tools exports self-contained SDR MP4/MOV/M4V to H.264/AAC MP4 using Apple's 1280/1920 presets, preserving originals and using existing preview/fingerprint/staging/derivative/history/Undo receipts. A cancellable parent-monitored worker probes inputs and reopens outputs before publication, checking duration, streams, codecs and orientation. HDR, alpha, protected and auxiliary-track inputs fail explicitly. All external asset references are forbidden. Explicit MP4 MIME hints fixed real .part-stage validation failure. Rust revalidates saved recipes and rejects unavailable video operations before mutation. File Tools now opens in a separate native window; its app-owned session retains pending requests and recipe state across closing/reopening. Engine lifetime follows app termination rather than main-window disappearance. The app honors the engine database override for isolated UI fixtures. Native port video workers remain pending.

Native full suite passed 428 tests; generated portrait/tone inputs cover actual export, audio timing, private metadata removal and Undo. Rust passed 383 library/384 executable tests plus two integrations and pinned 1.90 Clippy; C# conformance passed 46. The previous face-cache commit has all 18 hosted checks green. All 23 egress policy tests, the reviewed no-new-egress audit and final native app build pass. Actual isolated on-hardware UI checks confirm retained query/video settings, a live engine after closing the main window, and engine shutdown on app quit. Focused app reader tests pass. Inspect hosted CI on the latest push. Strict runtime egress's existing GitHub/NVIDIA baseline remains a release blocker. No dependency, weight, Adlon write or installed-release change is introduced.

## 2026-10-01 — Versioned face caches and source geometry

Canonical v22 adds nullable actual-weight/processing/source metadata while preserving legacy People and corrections. Native extraction refreshes bounded outdated-cache batches, rejects source/database/bbox changes and invalid vectors, and publishes refreshed JPEGs only after committed embeddings. Rust tags new SFace results with the selected weight hash and processing version. SQL synchronizes observation membership, invalidates changed boxes and stale sources, and preserves manually edited observations. New portable bboxes include source dimensions so native thumbnail scaling cannot distort crops. FACE_CACHE.md records exact limits and remaining legacy clustering-space isolation/backlog/calibration work.

Verification: 425 native tests, native app build, 382 Rust library/383 executable tests plus two integrations, pinned Rust 1.90 Clippy, schema/current-doc checks, actual cross-engine face/catalog/chat round trips, 23 runtime-egress policy tests and two clean binary privacy scans. Previous model-admission commit has all 18 hosted checks green. Strict runtime egress still rejects the pre-existing GitHub/NVIDIA runtime-download baseline; only the reviewed no-new-egress audit passes. This remains a release blocker, not a privacy acceptance result. Adlon and the installed release remain untouched; owner release/signing work stays unstaged.

## 2026-10-01 — Model headroom, cancellable residency, and independent decoder deadlines

Initial shared memory admission reserves system/app headroom and rejects missing probes, oversized models, and current pressure before loading. Native model load/unload/inference now share a cancellable exclusive gate; cancelled handoffs do not release resources still owned by active work. Rust checks GGUF/projection sizes before server/per-file startup. Corrected speculative-page double counting against Apple’s kernel header. Full native testing exposed cooperative-executor watchdog delay; a dispatch timer now preserves the original one-second timeout/five-second assertion under the full suite. See SCHEDULER.md for conservative budgets and remaining parallel/resource controls.

Native full suite passed 420 tests; Rust passed 381 library/382 executable tests plus two integrations, with actual pinned 1.90 Clippy. Focused native residency/worker tests pass, including 32 cancellation handoffs. This does not establish actual model residency/latency or dedicated-GPU headroom on untested hardware. No dependencies, model weights, Adlon writes, or installed-release changes were introduced.

## 2026-10-01 — Contextual chat media filters

Shared parser fixtures now preserve a subject across explicit refinements, switch media types, combine keywords, reset fresh queries, and keep unsupported negations literal. File and timestamp/page evidence filters apply before SQL result limits. Swift stores the user message and reads its recent conversation context in one transaction. Actual Swift → Rust → Swift search refinement and clear pass without modifying source files. Full native tests passed 416; Rust passed 380 library/381 executable plus two integrations, with pinned 1.90 Clippy. Semantic/person/event retrieval and general request planning remain pending. Adlon remains untouched.

## 2026-10-01 — Local chat, shared history, and interactive queue priority

IPC v1.3 adds local conversation requests and streamed evidence responses across Swift/Rust/C#. Native macOS Chat is accessible from all six tabs, returns files/pages/timestamps immediately, seeks available video evidence, persists deletable local history, and reuses an already loaded model for bounded summaries without downloading weights. Model text cannot execute file changes, SQL, or shell commands. Pending interactive summaries precede background jobs; active heavy work remains serialized. Clear/cancel suppresses stale responses and preserves catalog files. Rust keyword retrieval/history is cross-engine compatible, with model summaries explicitly unavailable. See CHAT.md for limits.

Native verification passed 414 tests; Rust passed 378 library tests, 379 executable tests, and two integration tests (two existing benchmarks ignored), with actual pinned Rust 1.90 Clippy passing. C# conformance passed 46 tests and the new DTO passed focused formatting. Actual cross-engine conversation persistence/clear preserved source hashes. Shared migration parity, runtime-egress checks including all 23 policy tests, and binary privacy checks pass. The prior pushed People/Tools milestone has all 18 hosted checks green; chat requires its own post-push CI run. No loaded-model inference benchmark or native port UI acceptance is claimed. Adlon and the installed release remain untouched; owner release/signing edits are preserved.

## 2026-10-01 — Safer face alignment and shared geometry fixtures

Native landmark matching now requires overlapping face boxes, size-relative center agreement, and an unambiguous candidate; nearby faces cannot supply each other's landmarks merely because their centers are within 8% of an image. Ambiguous matching retains the existing bbox-crop fallback. Render alignment pixels once per image rather than once per face, with byte-equivalence tests. Swift/Rust reject nonfinite geometry and empty Rust images; bounded edge sampling avoids unsafe integer conversion. Shared rights-clear alignment fixtures run in both engines. Swift bbox parsing rejects shifted malformed fields and invalid dimensions. Corrected the obsolete InsightFace/preprocessing header; the active model remains OpenCV SFace with raw RGB input.

Full native tests passed 410/410, including 11 focused geometry/bbox tests. Rust focused alignment tests passed in both targets; full suites passed 376 library tests, 377 executable tests, and two integration tests (two existing benchmarks ignored), with genuine Rust 1.90 Clippy passing. The full Rust run additionally exposed nondeterministic HNSW construction despite a fixed seed; a reusable one-thread construction pool and eight-concurrent-rebuild regression now address that risk. Rayon is an existing transitive dependency, now named directly after exact license/MSRV verification. Hosted photo tests also now receive the built-engine path explicitly; fresh CI results remain pending. These changes do not establish identity precision/recall or retroactively rebuild cached embeddings; processing-version caches, incremental assignment, persistent indexes, labeled-corpus calibration, and UI loading improvements remain pending. No Adlon or installed-release changes occurred.

## 2026-10-01 — Safe photo/chapter exports and incremental GitHub delivery

Implemented IPC v1.2 typed export previews, execution, history, and Undo; native macOS File Tools; bounded cancellable photo workers; original/export relationships; source-byte and chapter-snapshot checks; metadata-aware photo limits; JSON/WebVTT chapters; Rust photo/chapter adapters with explicit cancellation/color-profile limits. Internal cross-engine preview → execution → persistent Undo passed in both directions. Registered staging cleanup preserves unrelated files and aliases. Full next-version scope remains in NEXT_VERSION.md. The final full native suite passed 405 tests and the native app build passed. Rust suites passed 374 library tests, 375 executable tests, and two integration tests (two existing benchmarks ignored); genuine Rust 1.90 Clippy passed with patched lockfiles. C# conformance passed 46 tests. The earlier local 1.90 claim was not reliable because Homebrew cargo-clippy was selected; the actual pinned binary is now verified.

Verified foundation and CI fixes are pushed to codex/fileid-next-version-current, with draft PR #186. Remote main had rewritten history but an identical baseline tree; cherry-picking preserved owner changes. No Adlon writes, source mutations, new model weights, new application dependencies, or installed-release replacements occurred.

## 2026-10-01 — Next-version catalog foundation implemented; full plan pending

Branch `codex/fileid-next-version` adds canonical v21 catalog SQL/migrations, IPC v1.1 Swift/Rust/C# mirrors, persistent incremental name/evidence FTS, stale-source invalidation, model/dimension-separated embedding storage, native macOS Search & Moments with playback seeking and manual chapter edit/Undo, and durable macOS visual-sampling jobs. Timeline decoding is isolated in a cancellable engine subprocess; sparse captions retain incomplete coverage and an unverified label. Concise filename generation now limits stems to 60 characters, abstains on generic/unchanged names, and handles collisions within each directory.

Adlon remains strictly read-only example data. Swift/Rust mutation/output checks cover existing aliases and uncreated destinations; managed media originals are protected. Additional guards cover Cleanup trash, database/cache/log/model writes and license markers, including fail-closed dangling file/directory symlinks. Tests use internal temporary fixtures or stored example paths. No media or application data was written to Adlon; the installed notarized app and prior release artifacts were not replaced. Existing user changes to release scripts, bulk-mutation tests, and persistence history were preserved.

Validation: native Swift build and 400 tests passed with the native SwiftPM build system (157 Shared, 18 Search, 225 Engine), including process-level scan cancellation, catalog invalidation/Undo/reopen, and decoder shutdown. Rust functional suites passed (369 library, 370 executable, 2 integration; 2 existing integration tests ignored); clippy passed on the host and with the CI-pinned Rust 1.90 toolchain. C# IPC tests passed 46/46; the new catalog DTO passed focused formatting verification. Full C# formatting verification reports pre-existing whitespace/line-ending issues in other IPC files; full WinUI tests stop with NETSDK1100 on this macOS host; GTK4/libadwaita are unavailable here. Native port UI/hardware checks remain pending. Shared migration parity, current documentation/model-license/action-pin/workflow-permission checks, and both engine binary privacy scans passed. An actual Swift → Rust → Swift catalog round trip preserved timestamp evidence and correction Undo on this macOS host. A three-second synthetic internal-drive video produced distinct PNGs at actual times 0 and 1 second with duration/source-revision metadata. The pinned MLX Metal library was built into the internal scratch products using the existing helper; model-based timeline quality remains unverified; no inference benchmark was run. The 100,000-file synthetic warm keyword/evidence benchmark recorded p95 113.07 ms (Swift) and 238.22 ms (Rust) over 100 IPC requests each; full semantic/person/model-contention gates remain pending. No candidate model or new application dependency was downloaded/bundled.

This is not the completed next-version plan: memory-budgeted parallel scheduling, persistent semantic ANN, People accuracy work, chat, automatic temporal analysis/chapters, best takes, conversion/enhancement/reframing, broad adapters, and port UI/hardware/release acceptance remain. See NEXT_VERSION.md for the full implementation ledger and proposed gates.

## 2026-09-25 — Notarized macOS release accepted and installed

Rebuilt both release binaries after the build cache was cleared. Xcode 27 can build the pinned MLX `mlx.metallib` when its CMake Metal commands use `-std=metal3.2` and the `fence.metal` system-scope fallback is selected for that language version. `scripts/ensure_mlx_metallib.sh` now applies those two narrow fixes to the generated SwiftPM checkout when using Xcode 27 or later; the 97 MB library built successfully without another Xcode download. After the owner stored the `fileid-notary` app-specific password profile in Keychain, `scripts/release.sh v0.1.0` built, Developer ID signed, notarized, and stapled both the app and DMG. Apple accepted app submission `38969d0c-c0f8-4728-97da-3b59fab7c0aa` and DMG submission `ea476524-35d4-48cf-a48b-f5f03397107e`. Strict signature verification, matching Team IDs, the binary privacy scan, DMG checksum verification, staple validation, and Gatekeeper assessments of the DMG and contained app passed. The notarized `/Applications/FileID.app` passes Gatekeeper and launches. Release artifact: `platforms/apple/dist/FileID-v0.1.0.dmg`, SHA-256 `e26face2d4c14c7f0cb9c186bc37f257ab9f5618aecd87a99b117a768eb32f78`.

Installed CLIP, RAM++, SFace, BGE-small, and Qwen3-VL 8B through FileID onboarding; the welcome sheet automatically closed when all models were ready. The notarized installed engine scanned one temporary PNG in a separate database, extracted `FileID OCR 12345`, proposed `file-id-ocr-12345`, and completed Deep Analyze with zero failures. The installed app and engine remain running and pass strict signature and Gatekeeper checks after launch. All 218 Swift tests pass when built under `/tmp`; the Desktop checkout's generated resource bundle acquired Finder metadata and failed codesign. Two bulk-mutation tests were updated to return Sendable scalars across the GRDB actor boundary under Xcode 27.

## 2026-09-24 — macOS development signing verified; distribution signing pending

Built both release binaries with Xcode 27 and installed a locally signed test build at `/Applications/FileID.app` using the Apple Development identity (Team ID `RSDJXF7DXN`). `codesign --verify --deep --strict` passes after launch; the app and engine run together. Signing inside the iCloud-managed checkout or `~/Applications` failed delayed verification because FileProvider reattached Finder metadata, so the app was re-signed under `/Applications`. Gatekeeper rejects this development-signed app, so it is not a distributable release. Updated `scripts/release.sh --skip-notarize` to prefer Apple Development over ad-hoc signing when Developer ID is absent.

The paid team was verified on Apple's account portal, and a G2 Developer ID Application certificate was created and imported into the login Keychain. Its public key matches the CSR whose private key lives in that Keychain. A timestamped Developer ID signature on a temporary app copy passes strict verification. `run.sh --no-wipe --no-run` built the binaries but could not build `mlx.metallib`: the pinned MLX sources fail in Xcode 27's Metal compiler (`steel_gemm_segmented`, `mma.h`); Xcode 27.1 beta fails the same way. The installed local app omits that library, so Deep Analyze is unavailable. The full release now awaits Xcode 26.6 for the Metal build and a `fileid-notary` Keychain profile. The owner reported storing the profile, but `notarytool history --keychain-profile fileid-notary` still reports no Keychain item from this user session; requested the nonsecret command output to diagnose. `release.sh` keeps signed code in `/tmp` through notarization and DMG assembly to avoid FileProvider invalidating its seal. No library state was wiped.

## 2026-08-12 — Windows: Proposed Smart-Rename database sync fix & 95K bulk rename apply

Fixed a sync bug in the Windows engine's bulk-rename command and successfully processed the massive pending smart-rename backlog directly on the user's hard drive:

- **Proposed smart-name DB sync fix (`bulk.rs`)**: Fixed a bug where `handle_rename_files` in the Windows Rust engine renamed the file on disk and updated `path_text` but did not clear `vlm_proposed_name`. Now it correctly sets `vlm_proposed_name = NULL` upon success, matching the macOS behavior and ensuring that renamed files correctly disappear from the pending pill in the GUI app.
- **Library helper exports (`path_safety.rs` & `dbwriter.rs`)**: Changed `stable_path_hash` and `nfc_path_search` from `pub(crate)` to `pub` so they can be consumed by external tools/examples.
- **Standalone bulk-rename helper (`apply_renames.rs`)**: Created a standalone Cargo example tool `apply_renames` that runs direct high-performance transaction-backed renames. Used it to safely apply **94,984 pending proposed renames** directly on the `F:` drive, resolving case-only NTFS renames and resolving collisions. Verified the database count of pending proposed renames is now exactly `0`.

## 2026-08-11 — Windows bug fixes: smart-name pill, tag visibility, Restructure error surfacing + apply timeout

Three user-reported bugs diagnosed and fixed across the Windows C# app and Rust engine:

**1. Smart-name pill disappears after tab navigation (`DeepAnalyzeView.xaml.cs`)**
- Root cause: `_proposedNameCount` was reset to `0` at every `DeepAnalyzeStarting` event; navigating away and back wiped the in-memory counter, hiding all pending renames.
- Fix: added `RestorePendingNamesCountAsync()` called from `OnLoadedHandler`. It reads `PendingProposedRenameCountAsync` from the DB on every tab load and restores `_proposedNameCount`, guarded so it doesn't override an actively-running run's live counter.

**2. Tags not visibly applied to files (`bulk.rs` + `shell/tags.rs` + `DeepAnalyzeView.xaml.cs`)**
- Root cause: tags ARE being written correctly, but only to the `.filename.fileid-tags.json` sidecar for file types without a Windows property handler. Explorer's Details > Tags column stays blank for those (JPEG/PNG/MP4 get IPropertyStore; everything else is sidecar-only). No error, just silent sidecar writes with no UI explanation.
- Fix: added `write_tags_full(path, tags) -> Result<bool>` in `shell/tags.rs` returning whether IPropertyStore succeeded. `handle_apply_tags` in `bulk.rs` now uses it to count `iprops_count` vs `sidecar_only_count`, appending a summary `BulkActionItem` message. `DeepAnalyzeView.RunApplyAsync` status text now explains that Explorer Keywords only works for supported media file types.

**3. Restructure: error kinds silently dropped + no apply timeout (`RestructureView.xaml.cs`)**
- Bug A: `SyncEngineError` only filtered on `"plan_restructure_failed"` and `"apply_restructure"`. Engine errors `"plan_restructure_db"` (DB query failure during planning) and `"undo_restructure"` were silently dropped, leaving the tab frozen on "Computing plan..." with no feedback.
  - Fix: widened the filter to all four restructure error kinds; added a dedicated undo-error branch with a specific error dialog.
- Bug B: if the engine crashed or the pipe died mid-apply, `SyncApplyResult` never fired, leaving `_applying = true` forever and the Apply buttons permanently disabled with "Moving N files..." frozen.
  - Fix: added a `DispatcherQueueTimer _applyTimeoutTimer` (90 s). `ArmApplyTimer()` called after `ApplyRestructureAsync` is dispatched; `SyncApplyResult` stops it on arrival. `OnApplyTimerTick` releases `_applying`, resets status text, and shows an error dialog. Timer cancelled in `OnUnloaded`.

**cargo clippy `-D warnings`**: clean. **dotnet format CHARSET**: pre-existing (unrelated to these changes).

## 2026-06-16 (latest) — Learn-from-corrections: instance-based folder memory (both engines, lockstep)

The consuming logic for the v18 `restructure_feedback` table landed, completing the SOTA instance-based
"learn-your-style" loop (no model retraining). A new `restructure_feedback` module on each engine
(`pipeline/restructure_feedback.rs` / `Pipeline/RestructureFeedback.swift`):
- **`record(applied moves, now)`** — every move the user APPLIES is an approved example, so each moved file's
  `filename_tokens` are credited (+1 weight, UPSERT) toward its destination folder's basename. Wired into the
  apply loop (`restructure_apply.rs` / `Restructure.swift`) **alongside the undo journal**, so it shares the
  forward-only gate (stays empty on an undo run) and runs as ONE batched write after the loop. Best-effort —
  a feedback write never fails an apply.
- **`boost(&mut moves)` / `boost(proposals) -> proposals`** — the plan command sums each proposed move's
  (filename tokens → destination folder) feedback weight; at/above `FEEDBACK_AUTO_WEIGHT = 3` it upgrades the
  move to Auto with a "you've filed files like this here before" note. **Additive** — only raises confidence on
  moves the planner already produced, never re-routes — so it can't regress the calibrated image/non-image
  passes. Wired into `commands/restructure.rs` (new `db_for_boost` Arc clone) / `Restructure.proposeAll` on the
  full proposal set, before the anchor strip preserves the upgraded confidence into the emitted plan.

Validated against **authored labeled scenarios** (assistant-as-domain-expert, in lieu of real-data UAT): record
3 "acme invoice" files → /Invoices, then a NEW acme-invoice the planner marked Review is upgraded to Auto; an
unrelated move with no history stays Review; re-recording the same token→folder accumulates weight. Lockstep
parity tests on both engines (Rust 3, macOS 3).

**Both engines fully green:** Rust **349** lib tests + `clippy --all-targets -D warnings` clean; macOS build +
**232** tests (incl. the restructure apply-guard + round-trip suites). `filename_tokens` made `pub(crate)` (Rust)
for reuse; the Swift mirror's `filenameTokens` was already module-internal. Windows app C# is CI-only as always.
Next: commit on a branch → confirm both CI workflows → deep whole-codebase audit.

## 2026-06-16 — Restructure deep-research sweep + 4 verified best-in-class wins

`/deep-research` (27 web sources → 21 verified claims) + a 3-agent codebase audit graded Restructure against
the state of the art. Headline: the architecture already matches or beats the documented field (density
clustering, c-TF-IDF naming, journal-backed reversible apply, barycentre Sankey). Verification caught several
**audit false positives** (image profile IS calibrated; `Path::starts_with` is component-aware so the
"/Library2" containment bug is unreal; Windows already surfaces confidence+reason and already has the Undo
button). Landed + verified (Rust 343 + clippy, macOS build + 226):
- **Incremental crash-safe undo journal** (both engines) — append each inverse move as it happens + periodic
  fsync, instead of one write after the loop, so a crash mid-apply still leaves completed moves undoable.
  This is the research's #1 open question (the field only ships best-effort undo).
- **Single folder-granularity knob** (both engines) — `FILEID_RESTRUCTURE_GRANULARITY` ∈ {loose,normal,tight}
  shifts the cluster cosines (HDBSCAN `min_cluster_size` philosophy); one lever for owner calibration.
- **Empty-dir cleanup on undo** (both engines) — undo removes the orphan empty group folders apply created
  (`remove_dir` empty-only, root-contained).
- **Confidence + reason surfaced on macOS** — `RestructureView` rows now show the band badge + the engine's
  "why filed here" (the IPC always carried them; `mapProposals` was dropping them). Windows already had it.

Then a 3-agent **lockstep parity sweep** (instructed to verify values against code, since the prior audit had
false positives): **engine constants/algorithms = zero divergences**; **DB migrations (17) + IPC (31 cmds / 24
events) + conformance = perfect sync** (a library round-trips cleanly). One real bug found + fixed: the new
**person-as-tag name diverged** (macOS used `PersonRow.displayName`, full; Windows used title+first only) —
both now build an identical `personTagName` / `FormatPersonTagName` (title+first+middle+last+suffix joined,
else legacy name). Two agent claims were misses (Windows DOES have the Restructure confidence badge in
`DrillDownSheet` + the Undo button). macOS verified (build + 226); Windows person-tag change is CI-pending.

**All three CI workflows are green on `main`** (macOS app `0f61a04`, Windows engine `6cc3291`, Windows app
`fa40dfb`). Getting macOS green surfaced a real find: the long-standing `nonImageGroupsByFilename` CI failure was
NOT an engine bug — on-runner diagnostics proved the lone no-signal file is excluded before clustering and the
moves never contained it; the failure was the test's `#expect(!moves.contains { $0.fileID == 999 })`
negated-trailing-closure mis-evaluating on the runner's Xcode 16 swift-testing macro (not on local Xcode 26.5).
Fixed by materializing the ids + closure-free `contains`. Also hardened `macos.yml` to stop caching build
products (stale-object hazard) and kept the engine determinism improvements (singleton pre-exclusion + kNN clamp).

Remaining (research-backed, in NEXT.md): list-tier + "apply only high-confidence"; name-based routing signal
(Dropbox finding, needs real-data validation); learn-from-corrections (new migration); per-bucket approval +
before/after tree (large UI); granularity Settings slider; mid-review re-plan fix; file_ref stale guard;
owner threshold calibration. Pixel-level app parity + a full no-bug sweep need on-hardware runs + CI.

## 2026-06-16 — 5-item UX batch: byte-exact dedup, person-name filenames, apply buttons, explainer, auto-advance

Five user-requested changes, all lockstep on both platforms. macOS + both engines verified locally; the Windows
app slices (C#/XAML) are CI-pending (no local WinUI build).
- **Item 3 — person names → Deep Analyze filenames** (the reported bug). Named people are now prepended (deduped,
  ≤3, sanitized) onto the VLM proposed filename + injected into the caption/rename prompts. Byte-faithful
  `apply_person_prefix`/`applyPersonPrefix` + `fetch_face_names`/`format_person_ref` on both engines. Rust
  clippy + 343 tests; Swift build + 222 tests.
- **Item 1 — macOS byte-exact dedup.** Cleanup groups by `content_hash` (SHA-256, CryptoKit, **no new dep**)
  instead of perceptual phash, so only literally byte-identical photos count as duplicates. `ContentHash.swift`
  ports the Windows `content_hash` STRUCTURE (full ≤16 MB; head+4×interior+tail+size composite above), computed
  at scan into the existing `content_hash` BLOB; dedup + counter queries switched to GROUP BY content_hash.
  4 new tests + 226 total green. Values are macOS-local (SHA-256 ≠ Windows BLAKE3) — see DECISIONS.
- **Item 5 — apply buttons.** Deep Analyze tab now has separate **Apply tags / Apply people-as-tags / Apply all**
  (smart-name review path unchanged). New capability: person names written onto files as Finder/Explorer tags
  (DB-only before). macOS app-side via `TagWriter`; Windows reuses `applyTags`/`renameFiles` grouped by tag/person
  — no IPC contract change.
- **Item 2 — auto-advance.** People tab shows a gold "Continue to Deep Analyze →" CTA once ≥1 person is named
  (starts analysis + switches tab); the skip path stays. Both platforms.
- **Item 4 — explainer.** Dismissible, persisted "Tagging vs. Deep Analyze" banner on the Deep Analyze tab. Both
  platforms.

Verified: macOS `swift build` + 226 tests; Windows engine `cargo clippy -D warnings` + 343 tests. Windows app
(items 2/4/5 C#/XAML) is CI-pending.

## 2026-06-16 — Whole-codebase adversarial audit (6 parallel agents) + Windows undo button

Windows "Undo last run" button landed (WinUI `RestructureView` — `CanUndoRestructure`-driven, in the
ApplyBar; CI-pending, no local WinUI build). Then a 6-agent parallel audit swept the ENTIRE codebase
(Rust engine ×3 slices, Swift engine, Swift app, C# app). The **security-critical slice**
(IPC/shell/downloader) and the **ML slice** came back CLEAN — no-telemetry single-egress invariant
confirmed holding, all 32 default models SHA-pinned, file-op/traversal/IPC-framing/watchdog/WAL all
defended. Real bugs found + FIXED, all verified green:
- **P1 (Swift, data-loss + parity):** the macOS `files` UPSERT clobbered phash/GPS/camera/has_faces on
  a stage-skipped rescan — the Rust engine's R3-04 COALESCE/CASE-WHEN hardening was never ported.
  Ported verbatim + added the missing regression test.
- **P1 (Swift app, wedge):** Restructure apply/undo wedged `applying` forever if the engine replied
  with a bare error (db_unavailable: engine alive, no result, no reset) — the `lastErrorSignal`
  handler only cleared `loading`. Now clears `applying` too.
- **P2 (Rust, parity):** `path_search` stored verbatim (not NFC-normalized) at restructure-apply /
  bulk-rename / trash-restore → NFD-accented names unfindable until rescan. Normalized at all three
  (macOS already did). **P2 (Rust, parity):** image-pass *drained* tags so unclustered images lost
  content-tag grouping in the non-image pass — read non-destructively now (matches macOS).
- **P2 (Swift app):** `modelDownloadProgress`/`autoPilotActive` never reset on engine-exit (stale
  download bar + defeated watchdog after a crash); Cleanup per-group delete lacked a double-tap guard.
  Both fixed.

Verified: macOS swift test **222/222**, Rust cargo test **343/343** + clippy -D warnings clean.
Cosmetic/self-limiting P2s (C# dead error-kind, vestigial Tag-is-int drag branch, ClipSearchService
dispose race, ScanCoordinator bumpProcessed perf, the known-deferred bbox-verdict cross-platform key)
tracked in NEXT.md — no user impact; the C# ones are unverifiable without a local WinUI build.

## 2026-06-16 — Restructure R2: one-click "Undo last run" (reversibility) + R1 validated on a real library

**R1 validated on the owner's TrueNAS library** and tuned: real data exposed three naming bugs —
extension tokens leaking on double extensions (`E14.jpg.lps`→"jpg"), English connectors ("Boys
The"), and versioned junk folders (`Desktop 1.0` not caught) — all fixed (filename stopwords +
token-prefix junk detection, both engines). Result is good + conservative: résumés pulled out of
`Desktop 1.0` into a "Nolle Resume" group, copyright docs grouped, diverse docs left in place.

**R2 undo landed.** Apply was one-way. Now `apply` writes an inverse-move journal (each file's
new→original path; truncating → last-run-only) and `undoLast` replays the inverse moves THROUGH
`apply` itself — reusing every safety check (stale-guard, containment, no-clobber, DB update)
rather than duplicating them — then clears the journal so a run can't be undone twice. New IPC
command `undoRestructure`; the macOS app shows an "Undo last run" button after any apply that moved
files (+ corrected "you can reverse this" confirmation copy).

Both engines + the full contract: macOS (`Restructure.undoLast` + dispatch + EngineClient +
RestructureView), Rust (`RestructureApply::undo_last` + `handle_undo_restructure` +
`UndoRestructure` IPC), schema + C# command + C# VM (`CanUndoRestructure`). **macOS swift test
220/220** incl. a real apply→undo round-trip (file relocated → restored → DB + journal correct);
**Rust cargo test 343/343 + clippy -D warnings clean.** Remaining: the Windows app's XAML "Undo"
button (GUI parity, CI). **VLM cluster naming (P2) is CUT to R3** — real-data c-TF-IDF names are
already good, so it's marginal polish, not a ship blocker.

## 2026-06-16 — Restructure R1: butler now organizes ALL file types, not just photos (both engines)

**The fix for "Restructure just sucks."** Root cause: the semantic butler only ran on images
with a CLIP embedding (`Restructure.swift` guard `kind == "image"`); every document, PDF,
video, and download fell through to a 7-bucket date cascade — so a real mixed library dumped
all docs into `Documents/<Year>/` with zero content awareness. R1 adds an **additive non-image
semantic pass**: cluster everything the image pass didn't claim by a **filename-token + tag
bag-of-words** signature (the bag-of-words IS the representative vector — no model needed),
reusing the exact same density clusterer + learn-your-style folder matching under a separate,
tighter `nonImageProfile`. The image path is byte-identical (a `Profile` was extracted with the
old constants), so it cannot regress. Generic dumping grounds (Downloads/Desktop/Temp…) are
barred from being learn-your-style prototypes — the whole point is to move files OUT of them.

Both engines, byte-faithful + lockstep: macOS `RestructureSemantic.swift` + `Restructure.swift`;
Rust `restructure_semantic.rs` + `commands/restructure.rs` (also un-gated tag loading so docs get
their tags too, matching macOS). Owner kill-switch `FILEID_RESTRUCTURE_NONIMAGE=0`; thresholds
env-tunable (`FILEID_RESTRUCTURE_NI_*`) for calibration on a real library before defaults promote.

Verified here: macOS `swift build` + **swift test 218/218** (2 new non-image tests); Rust
**cargo test 343/343** (2 mirrored) + **clippy -D warnings clean**. R3-07B (IPC 64 MiB cap +
macOS newline-scan resume) was already landed in a prior session — verified end-to-end, so
whole-library plans render; only a stale comment needed fixing. **Remaining: R2** (VLM cluster
naming + one-click "Undo last run") and **owner UAT** to calibrate the non-image thresholds on a
real library (NEXT.md). macOS restructure builds + tests green — `RESTRUCTURE.md`'s "written,
unverified" line is now stale.

## 2026-06-16 — RAM++ in the first-run modal (macOS) + Welcome re-show parity (both platforms)

RAM++ was installable only from Settings on macOS — the first-run WelcomeSheet offered
CLIP / Face / Deep Analyze but not the tagger, so a new user silently got the weaker
CLIP/Vision tag fallback unless they hunted for it. Brought macOS to Windows parity:
RAM++ is now a gating row in `WelcomeSheet.swift` (row 2: CLIP → RAM++ → Face → Deep
Analyze), included in "Install all", the `.onAppear` refresh, `allInstalled`, and
`anyInProgress`; `FileIDApp.shouldShowWelcome()` now re-shows the sheet when RAM++ is
missing too. Pure wiring — `RamPlusModelInstaller` (download / SHA-256 / 12-part) already
existed and is identically shaped to the CLIP/ArcFace installers already in the sheet.

**Welcome re-show gating split (both platforms):** the re-show gate is now the three core
sub-1 GB models (CLIP + RAM++ + face); the multi-GB Deep Analyze VLM is install-once /
skippable and no longer re-nags every launch. macOS already had this split implicitly
(`shouldShowWelcome` ⊂ `allInstalled`); Windows now mirrors it via a new
`ModelInstallerService.CoreModelsInstalled` (CLIP+RAM+++ArcFace) consumed by
`MaybeShowWelcomeSheetAsync`, leaving `AllInstalled` (incl. VLM) for auto-dismiss + Done.

Parity audit of the onboarding/model surface also **cleared two suspected drifts**: the
Deep-Analyze VLM is already family+tier-aligned (Qwen2.5-VL-7B ≥16 GB / Gemma-3-4B <16 GB
on both; MLX vs GGUF formats differ by necessity, not drift), and CLIP is byte-identical
(same `Xenova/clip-vit-base-patch32` ONNX, same SHA-256s → embeddings round-trip safely).

macOS verified here: `swift build` clean, full suite **216/216 green**. Windows C# (the
`CoreModelsInstalled` split) is build-pending on CI — no local C# toolchain in this env.

## 2026-06-15 — bbox cross-platform parity landed (#55) — macOS lockstep COMPLETE

bbox parity was the last lockstep item. Root cause: macOS stores face bbox as "x,y,w,h"
NORMALIZED bottom-left (Vision); Windows stores JSON {x,y,w,h,…} in PIXELS top-left
(SCRFD). A library scanned on one OS + opened on the other had its faces fail to crop
(foreign parser → nil → excluded/blank). Fix is **macOS-side read-tolerance only** —
new `FaceBBox.parseNormalized` (FileIDShared) parses BOTH formats → normalized bottom-left,
threaded through the 3 macOS bbox readers (parseBBox/cropFaceCGImage, FaceAlign
matchLandmarks, PeopleView.cropFace). Windows needs NO change: it never reads bbox back
for cropping (saves face-crop JPEGs at scan time, clusters from embeddings; its only bbox
reads are R3-15 string-equality matches). The CSV branch is byte-identical → within-platform
behavior unchanged (safe). FaceBBoxTests verify CSV passthrough + the JSON pixel→normalized
+ origin-flip conversion; full macOS suite 216 green.

**macOS model-stack lockstep is now COMPLETE** — SFace/CLIP swap, RAM++ tagger (+ install),
VLM tags, R3-15, IPC cap, FaceAlign (on by default), detection-recall, and bbox parity all
merged + green. Remaining work is purely on-hardware/GUI UAT + release signing (NEXT.md).

## 2026-06-15 — face quality: detection recall fix + FaceAlign ON by default (#53, #54)

Two face-quality fixes after on-Mac feedback ("faces not detected + different people merged"):
- **Detection recall (#53):** the image fed to Vision face detection was downscaled to
  512 px, so faces <~10% of a 4000 px frame (~50 px) fell at/below Vision's limit and were
  missed. Bumped to 1536 px (CLIP/RAM++/phash/OCR downsample internally → unaffected),
  tunable via `FILEID_SCAN_MAX_PIXELS`. Cluster auto-merge + pass-1 cosines made env-tunable
  (`FILEID_FACE_TIGHT_COS`/`SMALL_COS`/`PASS1_COS`, defaults preserved) for corpus calibration.
- **FaceAlign ON by default (#54):** flipped `FaceAlign.enabled` to default-on (escape hatch
  `FILEID_FACE_ALIGN=0`). Aligned SFace crops are discriminative, so the thresholds (which
  assume aligned input) stop over-merging different people.

The fix for face quality was alignment + detection-resolution + threshold calibration —
NOT retraining the embedder (which would overfit + fork the cross-platform 128-d space +
break licensing). Full macOS suite 213 green; build debug+release clean.

## 2026-06-15 — 5-point FaceAlign landed opt-in (#51); only bbox parity remains (cross-platform, deferred)

FaceAlign (#51) wires `align112` into the macOS face-embed backfill behind
`FILEID_FACE_ALIGN` (default off): one `VNDetectFaceLandmarksRequest` per image →
5 NAMED landmark regions (leftEye/rightEye/nose/outerLips), assigned to template
slots by image-x (so no subject/viewer naming ambiguity), matched to the stored
bbox by center, aligned; falls back to the bbox crop on no match. Deterministic
(no landmark-order guessing), no schema change (landmarks re-derived at embed),
diagnostic `face_align_applied` log. FaceAlignTests verify the similarity fit;
full macOS suite 213 green. **Mac validation:** scan with the flag unset vs `=1`,
compare People clustering (the thresholds already assume aligned input, so it
should tighten, not regress); flip the default once confirmed.

**Only bbox pixel/JSON parity remains** — and it's deliberately deferred, not
merged blind. macOS stores normalized bbox, Windows stores pixels in JSON; safe
cross-platform read-tolerance needs a coordinate-space conversion threaded through
every consumer (parseBBox / cropFaceCGImage / matchLandmarks / PeopleView.cropFace
/ bboxArea), the exact multi-consumer change a prior swap broke clustering on. It
only matters for a library scanned on one OS and opened on the other (single-platform
users are unaffected), so it needs a real cross-platform DB + both-platform
validation — recipe in NEXT.md. Everything else in the lockstep is merged + green.

## 2026-06-15 — R3-15 data-loss fix + lockstep delta follow-ups landed (PRs #48–#49); only FaceAlign/bbox remain (Mac-gated)

Closed the last deferred FIX and the delta-re-audit follow-ups. Both engines build-
green; the new code was delta-re-audited by 5 agents (the macOS frame-scan even
survived a 200k-trial differential fuzz, 0 mismatches) and a delta-2 confirmed dry.

- **#48 R3-15 — durable face-verification keys (both engines, the last data-loss fix).**
  v13's face_a/face_b are face_print ids that churn on every faces_evaluated re-scan,
  so a user "different people" verdict silently stopped blocking the merge. Fix =
  churn-stable (file_id, bbox) keys via coordinated migration **v17** (identical
  identifier both engines; both canonical parity arrays updated + asserted equal),
  verdict-write populates them (Windows; macOS write is app-side/not_implemented),
  apply re-resolves (file,bbox)→current face id with legacy fallback. Additive
  migration + graceful-degrade = bounded blast radius. Churn-survival regression test
  on both engines. Windows 342 tests; macOS MigrationParityTests green.
- **#49 delta follow-ups.** The delta re-audit found: R3-15 was half-closed —
  `handle_find_merge_suggestions` still re-prompted rejected pairs via the churning
  ids (now resolves via the stable key too); RAM++ `FILEID_RAMPLUS_THRESHOLD` was a
  no-op with the per-class sidecar present + env knobs lacked a [0,1] guard; the RAM++
  downloads weren't SHA-256-pinned (now in ModelManifest, with the correct 925 MB size
  + a pre-preflight staging sweep); the VLM tag pass now uses 40-token greedy (Windows
  parity) and parseVLMTags trims/splits on all whitespace. (A ModelManifest parity test
  caught the JSON platform tag — fixed: RAM++ entries are now macos+windows.)

**macOS model-stack lockstep status:** RAM++ tagger (engine + install UI), VLM tags,
SFace/CLIP swap, and now the IPC cap + R3-15 are all MERGED. The only remaining
lockstep pieces are **FaceAlign** (Vision landmark order is undocumented →
Mac-only-determinable) and **bbox pixel/JSON parity** (coordinate-space change +
cluster-threshold retune → needs labeled data). Both are the user's-own-principles
"verify on Mac / tune against real data" items — full recipes in NEXT.md. Everything
mergeable + verifiable-here is on `main` and green. Behavioral validation of the
merged lockstep (install RAM++, scan, confirm tags/scores; Deep Analyze → vlm tags)
is the Mac UAT.

## 2026-06-14 — post-audit: IPC cap (R3-07B) + macOS model-stack lockstep underway (PRs #43–#46)

After the audit converged (round 7), turned to the remaining-work survey's real
code items — closing the last deferred IPC item and starting the macOS lockstep
(bringing the macOS engine onto the known-good Windows commercial-clean stack).
All merged green on `main`; macOS edits are build-verified (swift build debug+
release + unit tests) but their ML *behavior* still needs a Mac + labeled photos.

- **#43 R3-07B/R5-12 — IPC frame cap 32→64 MiB + O(n²)→O(n) macOS frame scan.** Bumped
  all 5 symmetric cap sites (incl. the macOS engine's stdin LineBuffer, a tighter
  16 MiB cap the survey missed). Both macOS framers now carry a scanned-prefix offset
  so a large frame isn't re-scanned every readability tick; LineBuffer made testable
  + 10 SharedTests. Two survey items debunked as already-fixed false positives
  (IpcSchema.Tests runs directly in CI; rename-heal exact-dup is guarded on both
  engines via the round-3 old-path-gone gate).
- **#44 RAM++ primary tagger (engine).** 4585-class RAM++ (RamPlusService, faithful
  port of ram_plus.rs) replaces the weaker Apple Vision classifier; per-tag scores →
  tags.score. Degrades gracefully to Vision tags when the model isn't installed.
- **#45 VLM searchable tags (source='vlm').** Second VLM pass in Deep Analyze mirrors
  the Windows Both-mode; parseVLMTags byte-identical + 4 ported unit tests.
- **#46 RAM++ install UI.** RamPlusModelInstaller + Settings card download the 3 RAM++
  files from the project HF mirror — activates the engine-side tagger.

**Remaining lockstep (NOT yet landed — see NEXT.md):** 5-point FaceAlign (⚠ Vision
landmark order is undocumented → Mac-only-determinable; wrong order = orthogonal
embeddings), bbox pixel/JSON parity (coupled + a prior swap broke clustering →
needs a threshold retune), and R3-15 durable face-verification keys (both-engine
additive migration + verdict write/resolve — a real data-loss fix). These need a
Mac / labeled data / focused care and are the next priorities.

## 2026-06-14 — round 7: the last-uncovered UI surface — 39 defects fixed + 4 delta regressions (PRs #40–#41); audit converged

Swept the surface rounds 1–6 never reached: the big action-bearing **C# Views +
ViewModels** (Library/People/Cleanup/DeepAnalyze + their VMs, EngineClient command
senders, modal sheets, sidebar) and the **remaining Swift Views** (Settings,
Cleanup, TreeDiff, sidebar, window shell, and the uncovered parts of the big three).
17 finder units → 3-lens default-reject vote → domain-expert recipe surfaced
**39 confirmed real defects** (0 P0/P1, 17 P2, 22 P3). All fixed via per-file
parallel fixers, every diff re-verified against live code + read before commit.

- **#40 macOS app (17):** stale thumbnails/previews from offset-keyed lists and
  `.task` without `id:` (Cleanup CopyTile, FilePreview, FinderTags, TreeDiff dup-id);
  heavy sync work off the MainActor (bulk delete+tag, face-reassign write, the 27×
  COUNT(*)/render pipeline strip, a dead per-batch COUNT); missing in-flight guards
  on bulk-merge (+ no silent row-drop on failure); a suggestions sheet force-opening
  over user nav; a bookmark-restore lost-update; an un-cancellable tag read; CLIP
  phantom "Downloading…" + per-tick syscalls; Start-button un-wedge; folder-pick
  readability pre-validation.
- **#41 Windows app (22):** overlapping-refresh races in 3 ViewModels (mirror the
  CI-green LibraryViewModel A4/A5 generation-guard + active-loads); re-entrant
  double-apply on bulk merge / mark-unknown / trash / per-row merge; inflight
  thumbnail-CTS removed by key without identity check (+ leak); the latched
  DeepAnalyzeLast re-applied every progress tick (inflated pill / stale caption);
  Cancel not stopping the Analyze-Selected batch; multi-MB IPC encode + blocking
  recursive wipe deletes on the UI thread; an O(N²)→O(N) selection-maintenance
  coalesce; a stale select-mode snapshot; a dead double row-build; the pipeline
  strip not resetting after a wipe; the per-prefix BulkActionResult reply gate.
- **Round-7 delta (folded into #40/#41):** the delta stage caught a self-inflicted
  regression in **4 files** (its 5th straight non-empty round): the FilePreview
  `.task(id:)` lacked the cancellation guard its own sibling added (stale-poster
  race); the CLIP `presentFilePaths` cache wasn't refreshed on partial-install
  failure; the Windows thumbnail `cts.Dispose()` was unconditional (cross-thread
  concurrent dispose) vs the guarded CleanupView twin; the pipeline-strip reset
  fired on "Clear folder" too (blanked an intact library) → re-derive the floor
  from the DB. All fixed; **delta-2 came back dry.**

**Audit converged.** Tally across the campaign: **64 real defects fixed** over
7 find-rounds (8/20/12/11/7/+delta/39) + 5 delta-rounds, every batch merged
CI-green with the only-`main`/no-open-PRs terminal state held between batches.
The find→verify→expert→read→delta→confirm-dry method covered the engine, data
paths, and the full UI surface on both platforms; round 7 was the last untouched
tier. Gates at HEAD: macOS `swift build` debug+release + 195 tests; Windows
`cargo clippy -D warnings` + 341 tests + .NET app (x64/arm64) + engine
(x64/arm64-native/arm64-cross); all post-merge `main` CI green. Remaining work is
exclusively HARDWARE / GUI / LABELED-DATA UAT + the two deferred coordinated
cross-platform changes — see NEXT.md.

## 2026-06-14 — round 6: action-bearing UI Views audited — 7 defects fixed (PRs #37–#39)

Pushed the same method onto the surface rounds 1–5 left for last: the **action-bearing
UI Views** on both platforms (Restructure, Deep Analyze, People naming, the model-install
Welcome sheet, the file-preview sheet). 7 candidates → 7 real, all merged CI-green; the
delta stage again caught a self-inflicted regression (R6-07), continuing its 4-for-4 record.

- **#37 macOS app Views (5):** R6-01 RestructureView applied the *live* eligible-move set
  at confirm time, not the set shown when the confirm dialog opened — a move that became
  ineligible between present and tap was still applied (P1) → snapshot `pendingMoves` at
  present; R6-02 DeepAnalyzeViews ran 4 Hz on-main DB `COUNT`s for the status header →
  cached via `refreshStatusCounts()` on appear/change; R6-03 Sankey source-tap drilled down
  on the basename, colliding distinct folders that share a leaf name → use the full
  `identityKey` path; R6-06 Sankey cursor `@State` was written on every mouse move even off
  any ribbon (layout thrash) → write only over a ribbon; R6-07 WelcomeSheet keyed the
  Failed-state `onChange` on the error *message string*, so a retry failing with the same
  message never re-flipped to Failed (spun forever) → key on the monotonic `lastErrorSignal`;
  also added a 45 s VLM download-stall watchdog.
- **#38 Windows app Views (2):** R6-04 RestructureView.xaml.cs `_applying`/`_applyingPlan`
  were per-instance, so a re-navigated view could release the plan another apply was mid-flight
  on → made `static` + release-guarded on `ReferenceEquals(plan, _applyingPlan)`; R6-05
  FilePreviewSheet.xaml.cs `OnMediaPlayerFailed` could enqueue against a stale media generation
  after unload → capture `_mediaGen` and bail on mismatch/unload.
- **Round-6 delta (#39):** R6-07's stall watchdog kept its 45 s timer armed through the
  silent post-download MLX cold-load and false-fired "Download stalled" on a legitimately
  loading model → gated the fire on `vlmLastFraction < 0.999` so it arms only while the
  download is actually in flight; the `vlmInstalled` sentinel owns the cold-load phase.

Gates at HEAD: macOS `swift build` debug+release + CI macOS-app green; Windows `cargo clippy
-D warnings` + 341 tests + both Windows workflows green; all post-merge `main` CI green.
Only `main`; no open PRs. Running tally across the campaign: 60 real defects fixed over
6 find-rounds + 4 delta-rounds.

## 2026-06-14 — rounds 4–5 deep audit: 23 more defects fixed (PRs #30–#35); the engine + app are now exhaustively audited

Extended the round-3 method to the surfaces rounds 1–3 didn't reach. Each round:
per-file finders → 3-lens default-reject vote → per-finding domain-expert
re-verification + fix recipe (with cross-platform parity check) → apply + test →
**delta re-audit of the landed diff** → confirm-dry. The delta stage earned its
keep: it caught a self-inflicted regression in **every** round (round-3 delta 2,
round-4 delta 2, round-5 delta 1 — all fixed + confirm-dry'd clean), which the
find+verify passes missed.

**Round 4 — engine files rounds 1–3 skipped (FFI, IPC, migrations, stdio loop,
person-ops, core clustering, discovery).** 14 candidates → 12 real.
- **#30 Windows engine (9):** R4-01 incremental skip-set was a tautological
  stored-vs-stored predicate that silently stranded edited files (P1) → now carries
  (size,mtime) + revalidates vs the live file (macOS already did this); R4-02/08
  Pass-2 clustering O(n²)+singleton-merge (P1); R4-03 cpu_topology FFI heap-OOB UB;
  R4-04 one-byte-per-read stdin; R4-05/06/07 person-ops data-loss (mark-unknown
  leaves sub-fields / merge deletes face-anchored verdicts / merge drops the
  source name); R4-09 EP-arm-on-forced-CPU false-poison; R4-12 CUDA version sort.
- **#31 macOS engine (3):** R4-02/08 Pass-2 twin; R4-10 engine-writer busy timeout
  (was dropping writes under the app's WAL lock); R4-11 cancelScan start-window race.
- **Round-4 delta (#32):** R4-07 over-grafted a name onto an already-named merge
  target; R4-11 cancel attributed to the enqueued (not running) epoch could poison
  a queued scan. Both fixed.

**Round 5 — app-side data paths + model install + C# (rounds 1–4 skipped).**
15 candidates → 11 real (the 12th = the already-deferred R3-07 PART B).
- **#33 macOS app (9):** R5-01 bulk-merge union-find could DELETE a user-named
  person + leave the survivor unnamed (P1) → keeps the named/larger root;
  R5-02 bulkMarkUnknown off-main batch; R5-03 bulk-rename notify-once; R5-04
  bulk-tag dropped off-window selections → id→FileRow model; R5-07 respawn-flap cap;
  R5-08 case-only-rename inode check; R5-09/10/11 off-main + cancellation hardening.
- **#34 Windows+C# (3):** R5-05 model-install legacy-sentinel now SHA256-revalidates
  before vouching (stale installs masqueraded as current); R5-06 C# auto-cluster gate
  reset on crash; R5-07 C# respawn-flap cap (cross-platform twin).
- **Round-5 delta (#35):** R5-11's off-main tag-edit conversion introduced a
  lost-update race + deferred draft-wipe → serialized via a per-editor task chain.

**Tally for the session:** 53 real defects fixed across 5 find-rounds + 3 delta-rounds
(8 + 20 + 2 + 12 + 11), all merged CI-green; 3 deferred with full both-platform
recipes in NEXT.md (R3-15 cross-platform face-verification-anchor migration; R3-07
PART B / R5-12 IPC cap raise). Gates at HEAD: Windows `cargo clippy -D warnings` +
341 tests; macOS `swift build` debug+release + 195 tests; both CI workflows + the
.NET app build green on `main`. On-hardware e2e (isolated Adlon copy) GREEN. Only
`main`; no open PRs. Remaining work is exclusively HARDWARE / GUI / LABELED-DATA /
the two deferred coordinated changes — see NEXT.md.

## 2026-06-14 (round 3) — round-3 deep audit: 20 more defects fixed across both platforms (PRs #25–#27); 1 schema-migration finding deferred

Ran a third, deeper adversarial audit: 16 per-file finders over the highest-risk subsystems →
3-lens **default-reject** verification (32 candidates → 21 survivors) → a per-finding
**domain-expert re-verification + fix-recipe** pass (all 21 confirmed real; 3 had the suggested
fix corrected). Landed in three platform-clean PRs:

- **#25 Windows engine (7):** R3-03 face-clustering unknown→named merge (P1 data-loss);
  R3-04 upsert nulling phash/camera/GPS + flipping has_faces/has_text on a stage-skipped re-scan
  (P1); R3-16 hoist heal `symlink_metadata` out of the writer txn; R3-17 heal size corroboration
  (cross-volume MFT-ref collision — Windows mirror of F-A2); R3-18 SEC-5 non-ASCII case-fold bypass;
  R3-19 `tags_evaluated` wiping auto-tags when no tagger ran; R3-21 scan-notice lost under
  backpressure. clippy clean; 340 tests (+2).
- **#26 macOS engine (9):** R3-01 empty-PARSED-description clobbering a caption (P1, extends F-A6);
  R3-02 unknown-unmark-during-window deletes a person + orphans faces (P1 data-loss); R3-09 HNSW
  `vDSP_distancesq` (no per-call scratch); R3-10 auto-merge `named` predicate widened to
  title/middle/suffix; R3-11 auto-merge re-reads identity under the writer lock; R3-12 semantic
  restructure HNSW above 5_000 files (was O(n²)); R3-13 PDF open-failure recorded as success;
  R3-14 hoist heal `lstat` out of the writer txn; R3-20 download progress monotonic guard.
  swift build debug+release clean; 195 tests (+1, persistCoalesces extended).
- **#27 macOS app (4):** R3-05 `duplicateGroupsAsync` off-main twin (Cleanup tab); R3-06 off-main
  `@Observable` writes (`version`/`lastError`) serialized on main + lock-backed `lastError` shadow;
  R3-07 PART A oversized-frame message made actionable; R3-08 serial AsyncStream event pump so
  `handleEvent` runs in receipt order. Built via `swift build --product FileID`.

**Deferred (see NEXT.md):** R3-15 (a "different people" verdict is lost after a re-scan churns
face_print ids — needs a churn-stable face identity → a NEW append-only migration mirrored
identically on BOTH engines, the C12 fork-bug class, plus Windows-runtime verification; not landed
blind). R3-07 PART B (32→64 MiB inbound cap + O(n²) buffer-scan fix + cross-platform constant
mirror — IPC-contract change, land coordinated).

Method note: the 3-lens skeptic pass over-passes (~40% historical FP), so the per-finding
domain-expert recipe pass is the load-bearing filter; every landed fix was read against the real
code before applying. See DECISIONS.md.

## 2026-06-14 (earlier) — deep-audit batch: 8 confirmed defects fixed across both engines (PRs #23–#24 merged; main green) + full on-hardware e2e

Ran an adversarial multi-agent audit (finder shards → 2-of-3 skeptic verification) over the
highest-risk subsystems, then **expert-re-verified every candidate before fixing** — the skeptic pass
alone still carried a ~40% false-positive rate. Net: **8 genuinely-real defects fixed, 6
false/over-stated rejected with rationale.**

**Windows engine (PR #23, CI-verified — `#[cfg(windows)]` paths don't compile under macOS clippy):**
- **SEC-5 casing bypass** (`restructure_apply.rs`): the reparse-point-in-chain walk compared
  paths with case-sensitive `starts_with` after only one side was normalized, so a drive whose
  casing differed from the root could slip the containment break. Replaced with a component-wise
  case-insensitive `ci_starts_with` (avoids the sibling-prefix bug a lowercased-string compare would
  reintroduce).
- **Verdict swallow** (`bulk.rs handle_find_merge_suggestions`): a `face_verifications` query whose
  error was `.ok()`-dropped could silently skip the "these two are different people" exclusions and
  re-suggest a rejected merge. Now propagates with `?`.
- **`cancelled` flag** (`deep_analyze.rs`): four non-cancel error exits hard-coded `cancelled: true`,
  mislabeling a model-load / DB-query failure as a user cancel. Now reports the real
  `cancel.load(Relaxed)`.

**macOS engine (PR #24, `swift build` debug+release clean, `swift test` 194/194):**
- **F-A2 heal size corroboration** (`DBWriter.healMovedRow`): rename/move heal matched on `file_ref`
  (st_ino) alone; st_ino has no generation number, so a reused inode could re-bind a deleted row onto
  an unrelated new file and hand it the prior file's tags / named person / OCR. Candidate now also
  requires `size_bytes` match. New regression test (reused inode + different size → fresh row,
  inherits nothing).
- **F-A4 restructure conflicts array**: `apply()` never populated `conflicts` despite the `(2)`
  uniquify path. Now reports each uniquified planned dest; existing test updated.
- **F-A5 restructure mkdir error swallowed**: silent `failed += 1` on `createDirectory` failure →
  added a redacted `restructure_mkdir_failed` warning.
- **F-A6 Deep Analyze empty VLM output**: empty generation → `description=""` →
  `COALESCE(?, vlm_description)` overwrote a prior good caption. Now surfaced as `Inference failed:`
  so the runner's `isFailure` skips the destructive write.
- **F-A7 VisionWorkerPool continuation leak**: a task cancelled while parked in `acquire()` leaked
  its continuation (`withCheckedContinuation` ignores cancellation). Now wrapped in
  `withTaskCancellationHandler`; `acquire()`→Optional, `with()`→`T?`, caller breaks on nil.

**Rejected (verified false/over-stated):** #1 file_ref COALESCE (current behavior correct; the "fix"
would leave a stale ref), #8 ReadStore TOCTOU (read-only double-open, low impact), #9 semantic
containment (PathBuf `.starts_with` is component-aware), #10 empty VLM tags (DELETE is inside
`if !tags.is_empty()`), #12 int width (face counts ≪ INT64_MAX), #13 mtime 1s tolerance (deliberate
FS-precision accommodation).

**On-hardware e2e (isolated /tmp copy of 40 Adlon photos, throwaway HOME, real models symlinked
read-only — corpus never modified):** scan 40/40 (0 failed) → face clustering 87 faces/41 persons →
semantic plan 40 moves → **apply 40/40 applied, 0 failed** → DB consistency check: 40 rows = 40 files
on disk, **0 missing, 0 orphans** (path_text refreshed correctly). The 41-from-87 person
fragmentation is the documented F-4 single-linkage limitation (blocked on labeled data), not a
regression.

## 2026-06-14 (later) — backlog cleared to terminal states (PRs #18–#20 merged; main green)

Continued the finish-everything push after PR #16. Five more PRs landed + merged, all CI-green:
- **#18 — macOS concurrency + flaky-CI fix.** `ReadStore` counters worker uses scoped `withLock`
  (Swift-6 lock-in-async gone); R-07 dedicated shutdown mirror so clustering aborts a fresh shutdown;
  AND the real fix for the intermittent CI hang the restored gate exposed — six tests read an IPCSink
  pipe with a BLOCKING `availableData` on the cooperative pool (parallel runs starved the executor and
  wedged the harness to the 12-min SIGALRM). Replaced with a shared non-blocking `WireCapture` (GCD
  readability handler + lock buffer) and added `swift test --no-parallel` as defense-in-depth. The
  process-spawning `ScanCancellationTests` is skipped on the GitHub runner (local + unit coverage kept).
- **#19 — restructure tiers + honest apply bar.** Engine `RestructurePlan` now populates per-move
  `tier` + `folderClassifications` (engine-authoritative Tidy/Keep); the vestigial two-step
  "shortcuts → convert" apply bar (both buttons did the same real-move confirmation; "reversible" copy
  mislabeled an irreversible move) collapsed to one "Apply moves" button.
- **#20 — Windows `hardwareReprobed`** reports the memoized `active_provider()` (actually-bound EP),
  not a fresh probe, so a post-install "Verify" shows "pack ✓ — restart to use it".

**Net:** every code-actionable backlog item is landed (this session also: containment fix, both-platform
apply-cancel, test-gate integrity, Deep Analyze verification). What remains in NEXT.md is exclusively
blocked on a specific resource (hand-labeled face data for F-4; the RTX 2060 for per-vendor GPU; the
owner's Mac/GUI for semantic search + Tidy/Keep render + `walkStreaming` UX) or deliberately deferred
because a blind change would regress a working path (R-11, in-process cancel test, the intentional
face-embedding backfill cap). `main` is the only branch; all GitHub workflows green.

## 2026-06-14 — Xcode-unblocked: Deep Analyze verified, cross-platform apply-cancel fixed, macOS test gate restored (PR #16 merged)

Xcode 26.5 was installed on the dev Mac, lifting the "no `swift test` / no Metal" ceiling. That
immediately surfaced and fixed three real defects and verified the last blocked feature.

**Bugs found + fixed (PR #16, both platforms, all CI-green):**
- **Restructure apply was uncancellable on BOTH platforms.** The F-C6-013 cooperative cancel loop
  existed but neither dispatcher ever set the flag — Windows built a fresh never-set `AtomicBool`
  (`with_cancel` was test-only); macOS ran the apply in a discarded `Task.detached` while `cancelScan`
  used a different mechanism (`ScanCoordinator`). A long apply on a large library could not be stopped.
  Wired `CancelScan`/`cancelScan` → the apply on both sides, with no stale-cancel (fresh apply = fresh
  signal). Deterministic tests added (`apply_dispatch_honors_preset_cancel`,
  `requestCancelCancelsRestructureTask`).
- **The macOS `EngineTests` target hadn't compiled since campaign commit `976a248`** — `Database`
  ambiguous (GRDB vs FileIDEngine) in 11 files, a stale `dbModified:` label, a Swift-6 capture, plus
  never-run tests with latent setup bugs (a `/private` vs `realpath` root mismatch, the R-14 CLIP
  carve-out, and an impossible `cache_spill == 0` assertion). Repaired → **192 tests, 48 suites, green**
  — the first time the macOS suite has actually run.
- **The CI `swift test` step never failed the job.** `if ! cmd; then status=$?` captured the negated
  condition's status (always 0), so a failing OR non-compiling suite reported exit 0 — the macOS test
  gate had silently never failed. Fixed to capture the real exit code. (This immediately caught a
  pre-existing CI-only hang in the process-spawning `ScanCancellationTests` — a leaked engine child
  wedging the harness; after collector/watchdog/stdout-drain hardening it's skipped on the GitHub
  runner and runs on every local `swift test`. Tracked in NEXT for an in-process rewrite.)

**Deep Analyze (MLX VLM) verified end-to-end on-hardware** (the last previously-blocked feature):
placed the cached `mlx.metallib` next to the engine, downloaded Qwen3-VL 4B (3.5 GB). `deepAnalyzeFile`
produced an accurate caption ("A smiling boy in a white Nike shirt hugs a happy, fluffy dog…") + a
smart-rename (`boy_hugging_dog_wooden_background`) in 8.5 s; `deepAnalyzeFolder` captioned 3/3 images;
a corrupt non-image stub was gracefully skipped (processed=0, failed=0, no crash). Caption quality is
genuinely good.

## 2026-06-13 (latest) — on-hardware write-path + perf verification loop; 1 bug found+fixed (PR #13 merged)

Drove the **real release engine** against isolated throwaway sandboxes (`HOME`/`CFFIXED_USER_HOME`
override → disposable DB; synthetic `/tmp` libraries) and the read-only Adlon/TrueNAS corpus, to
exercise every path the earlier campaign couldn't on hardware. No corpus data or the user's library DB
was ever modified.

**Bug found + fixed (merged to main, PR #13, commit `b927031`):** the restructure-apply SEC-7
containment guard (`pathIsContained`) rejected **valid in-root moves** when the library root resolved
through macOS's `/private` shortening. `resolvingSymlinksInPath()` strips `/private` only when the path
EXISTS, so the (existing) root canonicalized to `/tmp/…` while a not-yet-created destination parent
stayed `/private/tmp/…`, breaking the prefix check — every move failed as "escapes_root". Latent in
production (real libraries live under `/Users/…`, never `/private`) but a real hole in a security guard.
Fixed by resolving symlinks against the deepest EXISTING ancestor then re-appending the literal tail;
the escape vector stays closed (true-escape + existing-symlink-escape both still rejected, unit cover
added in `PathContainmentTests`). After the fix the isolated apply run reports `applied=2 failed=2`:
both valid moves land (D-7 → `shared (2).jpg`), `path_text`+`path_hash` refreshed, the stale-plan move
and the `../` escape both fail with files untouched.

**Verified working on-hardware (no change needed):**
- **Restructure apply** — the one write-path never exercised on hardware: D-7 auto-rename, B4
  stale-plan guard, SEC-7 escape rejection, `path_hash` refresh — all confirmed end-to-end.
- **Incremental skip-set** — rescan of the already-scanned 9,745-file Bernadine/CD processed **0 files
  in 2.95 s** (vs 156 s full): ~53× rescan speedup, the unchanged files skipped at discovery.
- **Rename/move heal (F-2)** — rename `foo.jpg→bar.jpg` then rescan: same row id re-bound to the new
  path, attached tag preserved, no duplicate row, `rename_heal` logged.
- **Garbage-file robustness** — the 10 perpetual `image_decode_failed` files on Bernadine/CD are not
  JPEGs at all (UTF-16LE `\\?\C:\Users\…` Windows path stubs / cloud placeholders with `.JPG`
  extensions); the engine fails them gracefully and continues, no crash. Source-data artifact, not a bug.
- **Graceful mid-scan cancel** — cancel during tagging returns a prompt terminal `scanComplete` (178
  files persisted, 0 failed), no crash, no hang.
- **People pipeline / face-embedding backfill** — ran clustering once on the real DB: ArcFace/SFace
  embeddings went `533 → 5533` (exactly +5000 = `maxExtractionsPerRun`), clustered into 947 persons,
  `unmatchedFaces=0`, 52.6 s, no crash. Confirms the lazy backfill (`extractPendingPrints`) embeds a
  fresh window per run and clustering is stable. The DB has 46,079 detected faces (all with Vision
  `print_data`); embedding is the same incremental-per-run backfill as CLIP, so a large library needs
  several clustering passes to fully populate People — by design (`maxFacesPerRun`/`maxExtractionsPerRun`
  caps), documented as a UX item in NEXT, not a bug.
- **DB health** — `PRAGMA integrity_check` = ok and `foreign_key_check` empty after all the scans,
  clustering, apply, and heal operations (59,998 files, 50,518 phashes, 947 persons). **phash/dedup
  foundation** confirmed: byte-identical images get identical phash, a different image a different one.

**Perf assessment (M1 Pro):** decode is already capped at 512 px (`CGImageSourceCreateThumbnailAtIndex`,
EXIF from the same source); CLIP + faces run on the CoreML EP; first-scan CPU is genuinely maxed
(~875 %/1000 %) doing real pipeline work across 14 workers — near-optimal for this tier. The remaining
levers (faces ANE vs CPU+GPU compute-units, model size) are correctness-sensitive and stay ML-UAT
items, not blind flips. Adaptive scaling (PR #13) gives bigger machines headroom without touching the
M1 baseline.

## 2026-06-13 (later) — macOS adaptive hardware scaling (branch `perf/adaptive-scaling-2026-06-13`, commit `f80d768`)

The macOS engine was using M1-Pro-shaped constants for the two stages that should
scale with the machine. Now they're hardware-derived, with the M1 Pro tier left
byte-identical so the verified baseline is untouched:
- `VisionWorker.visionConcurrencyGate`: hardcoded `14` → `Hardware.workerCap`
  (M1 Pro 14; M-Ultra 32) so the Vision/ANE stage scales with cores instead of
  silently feeding a bigger ANE only 14-wide.
- `Hardware.MemoryTier` (low `<12`/balanced `12–48`/high `≥48` GB) mirroring the
  Windows `memory_tier`, driving `DBWriter.maxBatchFiles` (64/100/500). M1 16 GB →
  balanced → 100 (the proven value, unchanged).

On the dev M1 Pro all three reduce to the prior constants — the box is already
CPU-maxed (~875% of 1000% avg during a scan), so the headroom only manifests on
bigger silicon and is **unmeasured here**. Per-chip tuning recipe (gate, ANE
semaphore, worker-cap storage-bound caveat, batch/RSS) is in NEXT.md
(`2026-06-13 (later)`). `swift build` debug + release clean. Runtime memory-pressure
adaptation (F-3) is still spec-only; these tiers are static at startup.

## 2026-06-13 — "audit-2026-06-10" perfection campaign: 131 findings + 2 criticals fixed, 22 self-introduced regressions caught, clean on-hardware macOS scan (branch `fix/audit-2026-06-10`)

The deepest adversarial pass yet — run cross-platform off `main`, closed on this branch.

**Method.** Three adversarial audit workflows (WF-1 unit-correctness, WF-2 cross-platform parity,
WF-3 perf/memory-adaptive) → triage → **7 fix waves** → a **delta re-audit loop (2 rounds)** over
the campaign's own diff. **252 raw findings → 131 fixable + 15 rejected** (each rejection a
deliberate guard or a cited prior ruling). Full record in `shared/docs/audit-2026-06-10/`
(`findings.json`, `TRIAGE.md`, `reaudit-confirmed.json`).

**What landed, by wave:**
- **Wave R — 30 Rust-local engine fixes** (the FIX-LOCAL set, clippy/test-verifiable here):
  EP-guard breadcrumb clear + revision-keyed install sentinel, terminal phase/IPC events never
  droppable + outbound frame cap, trash restore-conflict + batch enumeration + recovery sidecar,
  anchor-strip exempting the semantic butler's moves, Deep Analyze CPU-EP honor / target scope /
  skip semantics, SleepGuard same-thread release, redaction home-username mask, COM apartment
  scoping, pptx member cap, ranged-resume progress, watchdog PID-reuse, parallelized discovery
  syscalls.
- **C2 — IPC contract parity, schema-first.** Every change landed in `ipc.schema.json` first, then
  mirrored across all four DTO targets (Rust → C# → Swift): optional `deepAnalyzeAll` fields,
  `cancelPrewarm.modelKind`, canonical error-kind vocabulary, Windows DA eta/path,
  `discoveryComplete` backstop, v16 `path_search` NFC symmetry.
- **C3 — 44 macOS-engine fixes**, including a **CRITICAL gate-trio**: an ungated `DELETE` meant a
  Vision/OCR/face **timeout silently wiped a file's tags / `person_id` / OCR** (now every
  destructive re-write is gated on the stage having actually run). Also the **face-clustering
  data-loss + determinism cluster** (port of the Windows S0 snapshot-under-lock, fixed-seed HNSW,
  `is_unknown`/verdict guards, union-find de-chaining) and the **butler restructure ENGINE port**
  (path_hash, B4 stale-plan guard, uniquify, sanitize, tiering, Windows-canonical naming).
- **C4 — 21 macOS-app fixes**, including a **CRITICAL dual-writer**: "Restart Engine" spawned a new
  engine without reaping the old one → two writers on one DB (now terminate-and-reap before spawn).
  Plus restructure single-flight apply, off-main merge/search, read-conn UAF guard, Deep Analyze
  staleness, model-download progress reset.
- **C5 — 12 Windows C# fixes**: read-conn drain dispose, single-flight apply, bulk-tag confirm+undo,
  selection/rename identity, Sankey single-parse, log-lock, CUDA toggle.
- **C6 — perf**: macOS discovery-time incremental skip-set (activated), decoupled DB commit, cached
  statements, streamed (bounded-memory) semantic search, Vision autoreleasepool, cancellable +
  progress-emitting restructure apply (both platforms).
- **Feature wave** — **F-2** macOS rename-heal (moved/renamed files keep tags/faces/OCR via APFS
  inode `file_ref`, old-path-gone-gated) and **F-C3-021-app** (route the macOS Restructure tab
  through the engine butler, retire the app-side classifier).

**The delta re-audit earned its keep.** Round 1 found + fixed **22 self-introduced regressions**
(`reaudit-confirmed.json`, R-01..R-22), incl. 2 HIGH: face clustering became a **silent no-op after
any scan-cancel** (a sticky scan-scoped cancel mirror gated the standalone cluster job), and the new
discovery **skip-set defeated the orphan sweep** (skipped files retained a stale `scanned_at`,
saturating the 5000-row prune-candidate cap → real orphans never pruned). Round 2 of the re-audit
loop is in progress.

**Local gates at HEAD:** `cargo clippy --all-targets -D warnings` clean · `cargo test` **336
passing** (was 292 baseline; **+44 regression tests**) · `swift build` debug + release clean (no
Xcode locally → `swift test` is CI-only). **CI green on all three workflows** (`macos.yml`,
`windows-engine.yml`, `windows-app.yml`) on the branch through the C6 batch.

**On-hardware macOS verification** (owner's external drive `Adlon`, `/Volumes/Adlon/TrueNAS`,
**62,746 files, READ-ONLY** — no permanent changes to corpus data):
- Full scan **clean**: 59,633 processed / 54 failed (**0.09 %**, all genuine "Could not decode image"
  on corrupt backup images), **~120 files/s** (Vision-only — no GPU models on this box), **peak RSS
  1,187 MB** (< 1.5 GB target), no crashes. Produced 307,666 tags + 26,678 files-with-faces.
- Incremental skip-set verified: rescan of a 311-file folder processed **0 files in 9.5 ms**.
- Restructure butler plan produced **13,131 moves** (photo/video/audio + GPS Places +
  `Documents/<year>`, Windows-canonical naming) with no crash.
- Mid-scan cancel terminated promptly with final status written, **no hang**.
- **Apply/move write-paths were NOT run on hardware** (would move corpus files) — covered by macOS
  unit tests + the proven Windows port. The on-Mac apply UAT is the remaining macOS gate (NEXT.md).

## 2026-06-10 — Production-readiness campaign closed: zero open findings, perf sweep, hardening live, T4/T5/T7 shipped (branch `fix/bug-audit-sweep`)

The full campaign that started with the 2026-06-09 sweep is **closed with zero open confirmed
findings** across every record. What landed on top of the entry below:

- **Merge reconciliation** — origin/main's 123-commit line (commercial-clean stack, its own
  audits) merged into the branch's 19-commit fix line; R0 merge-interaction review found + fixed
  7 semantic conflicts git couldn't see (`R0-findings.json`).
- **Deferred findings closed** — L1 (schema-conformance suites lock Rust + C# mirrors to
  `ipc.schema.json`; zero drift) and U4 (macOS IPC wire dup'ed off fd 2; MLX/Metal diagnostics
  go to `engine-stderr.log`, wire stays pure JSON — pinned by iterate.sh).
- **Security hardening live** — SHA256 manifest (`shared/models/manifest.json`, registry-locked
  both platforms, VLMs revision-pinned with sentinel), TLS CA-allowlist pinning (11 roots +
  rotation runbook in SECURITY.md), tokenizer DoS bounds. SECURITY.md rewritten to match.
- **macOS features** — T4 Finder-tag undo journal + tile tag dots, T5 bulk-rename perf hoist,
  T7 sign/notarize/DMG pipeline (`scripts/release.sh`; `--skip-notarize` dry run produces a
  92 MB hardened-runtime DMG that passes `codesign --verify` + DR check; real signing is
  owner-gated on the Developer ID cert).
- **Audit Sweep A** (R1–R6 fix-regression + N1–N3/N5–N8 depth lenses): 16 confirmed + 16 lows,
  all adversarially verified, all fixed — incl. the **v14 migration fork** (C12: chains
  re-unified, canonical 16-id list pinned by tests on both platforms), the C14 char-boundary
  truncate panic, NFC-insensitive search (v16_path_search), StablePathHash (SipHash-1-3, shared
  vectors), staging-orphan sweeps, byte-weighted predecode budget, video-thumb semaphore, and
  the L7 newer-DB downgrade guard (`db_newer_than_engine`, both engines).
- **Perf sweep** — 35 candidates from 6 lenses, 27 adversarially refuted, 6 landed (`b653d00`):
  EXIF read off the already-open CGImageSource (2–5 ms/image × 14–32 workers on NAS), COUNT(*)
  badge queries, single-pass restructure stats, arcface clone removal. 2 unproven candidates
  dropped on record (DECISIONS.md).
- **Closing Sweep B** (P1–P5 parity, N4 robustness, R7 delta, loop-until-dry): round 1 → 9
  confirmed fixed (deep-analyze/cluster duplicate-command parity, scanComplete-on-cancel,
  discoveryComplete, face_prints.excluded population, rankByCosine failed-filter, redaction
  parity ×2, sanitizer delegation, Apply default arm); round 2 → 7 fixed (cancelled-scan counts,
  **Windows queueState finally wired** — the SidebarQueueList was bound to an event the engine
  never emitted, command_decode_failed parity, /Volumes redaction both sides, PAR-111-mirror
  busy-bounce exemption on macOS); round 3 → **completely dry** (0 candidates, 22 verifiedClean).
  Record: `audit-2026-06-09-merge/sweep-b-findings.json`.

**CI epilogue:** the macOS workflow's first real execution of the C1 process suite (yesterday's
"green" run had silently never started it) caught one final engine bug — the shutdown IPC
command never exited the engine (`break` inside the command loop's switch broke the SWITCH;
stdin EOF was the only real exit, which the app's pipe-close masked). Fixed with a labeled
break (verified: 0.13 s exit on the shutdown frame with stdin held open), the C1 test harness
made un-hangable (a blocking waitUntilExit inside a task group had turned a slow exit into a
60-min CI hang), and macos.yml now caps `swift test` at 12 minutes with a survivor-process dump.

Local gates at HEAD: `swift build` clean 0 · `cargo clippy --all-targets -D warnings` 0 ·
`cargo test` 292 green · release dry-run DMG green · **CI green all three workflows** (macOS
92/92 incl. the C1 suite; Windows engine x64+arm64; Windows app). **Hardware UAT is the
remaining gate** — see NEXT.md for the checklist. "Zero known bugs" = every recorded finding
closed/accepted + gates green + UAT clean; the C#/.NET side and all runtime behavior verify in
CI/on-hardware only.

## 2026-06-09 — Full cross-platform bug-audit sweep (branch `fix/bug-audit-sweep`)

Ran a read-only multi-agent static audit across macOS (Swift), the Windows Rust engine, and the
Windows .NET app (18 scoped finders + adversarial verifiers): **88 raw → 73 confirmed** (2
critical, 13 high, 28 medium, 30 low) + 4 uncertain. Remediated **72 of 73 confirmed + 3 of 4
uncertain** on this branch (≈30 atomic commits); the lone deferral is the IPC ID-casing drift
(L1 — no runtime impact, needs a coordinated Windows-verified wire rename; see DECISIONS.md).

Highlights:
- **macOS (Swift)** — fixed: cancel/shutdown-during-scan **deadlock** (unbuffered AsyncChannel
  producer never cancelled); `INSERT OR REPLACE` rowid churn that cascade-deleted faces/embeddings/
  **manual person assignments** on every re-scan (now an id-preserving UPSERT + v12 FTS-sync
  triggers + change-detection skip); IPCSink progress-coalescing clobbering `scanComplete`;
  VisionWorker reused-VNRequest race; FTS5 MATCH injection-to-zero-results; person/FTS
  reconciliation on delete; rename apply/undo disk↔DB consistency; CLIPTextEncoder UI-thread
  freeze; download integrity (error propagation, size verify, no double-resume); +others.
- **Windows Rust** — fixed: restructure **data-loss** overwrite (now non-overwriting +
  disambiguation); pause→resume lost-wakeup **deadlock**; image-decode **OOM**; ArcFace **BGR→RGB**
  (cross-platform parity); VLM stderr-pipe **hang**; OCR-never-runs (uninit COM apartment);
  `planRestructure` dead SQL (illegal `GROUP_CONCAT(DISTINCT,sep)`); range-downloader permit
  **deadlock** + 416/stale-part recovery; per-download cancel registry; zip-bomb actual-bytes
  cap; ADS `:` rename guard; long-path moves; +others.
- **Windows .NET** — fixed: WinVerifyTrust egress/UI-block/handle-leak (cache-only revocation,
  off-thread); AppSettings split-brain (single canonical instance); OnProcessExited exit-code
  race; expected-exit latch; `Local\` single-instance (multi-user); install watchdog null
  dispatcher; path-redaction gaps (UNC/space/sibling-username); search debounce ODE; failed-file
  filter consistency; ReadStore leak; Sankey O(N²)→O(N) + debounce; People virtualized
  checkboxes; +others.

**Verification status:** macOS `swift build` (app + engine) is **green**; the swift-testing suite
can't run in this env (no Xcode — CommandLineTools only). Windows: the non-`cfg(windows)` Rust
**`cargo check` is green** (cfg(windows) code + .NET unverifiable on macOS). All Windows build/run
verification and the macOS UAT are pending on the user's hardware — see NEXT.md.

## 2026-06-04 (latest) — Six-workflow deep bug+perf audit: ~35 bugs fixed + 4 self-introduced regressions caught by re-audit (UNCOMMITTED on `main`)

Maximum-coverage adversarial sweep of the whole Windows app+engine off `main` (built on the prior uncommitted sweep). **Six serialized workflows** (concurrent fan-outs trip a server rate-limit → must serialize): (1) engine deep-correctness — 15 subsystems × 3-skeptic refute-by-default verify (18 confirmed); (2) app deep-correctness — 10 areas, UI-thread/async/lifecycle/leak lens (16 confirmed); (3) perf/memory/4 GB-target (7 confirmed); (4) security/data-integrity/concurrency (3 confirmed + the contested rechecks); (5) **re-audit of the fix diff** — caught 4 regressions MY fixes introduced; (6) focused re-audit of the regression repairs — clean. ~270 finder/verifier agents total. Per-finding record: `shared/docs/audit-2026-06-04c/` (engine/app/perf/sec + both re-audits + TRIAGE.md).

**~35 distinct fixes** (≈21 engine/perf/sec + ≈14 app), each batch re-greened. **Gates green:** engine `cargo clippy --all-targets -D` + `cargo test` (all pass; +3 new tests: HNSW determinism, anchor-strip ×2); app `dotnet build` 0/0 + App.Tests + IpcSchema.Tests + `dotnet format`. **NOT committed/pushed** (owner's call) — see `git diff` (39 files; this sweep + the prior uncommitted one).

**HIGH (data-loss / crash / hang):**
- **Face-clustering phase-3 DELETE+re-INSERT silently discarded People-tab edits** (rename/merge/mark-unknown) committed during its lock-free phase-2 window → permanent identity-edit loss. Fix: read the identity snapshot in phase 3 *under the persist lock* (not phase 1), so a concurrent edit is carried forward.
- **HNSW built with an entropy seed** → face clustering nondeterministic on >5k-face libraries (People identities/names hopped on every rescan). Fix: fixed `.seed()` + determinism test.
- **`EngineClient.ReadBoundedFrameAsync` O(n²)** (empirically 132 s for a 4 MiB frame) → multi-minute hang decoding a large `restructurePlan`. Fix: incremental scan offset + flat-chunk newline scan → O(n).
- **Restructure "Keep"/Anchor moves silently applied** despite the UI promising those folders stay untouched (Windows `classify()` always emits a canonical destination; macOS emits no proposals for anchor folders). Fix: engine drops Anchor-folder moves from the plan after counting (Keep tile count preserved) + tests.
- **Mid-scan GPU device-removal left image rows `failed=false`** → permanently stranded in the incremental skip-set. Fix: mark image/video failed when the GPU dies mid-ML.
- **`ModelInstallerService` raised PropertyChanged off the UI thread** (RPC_E_WRONG_THREAD class) → marshal via captured `_ui`.

**MED highlights:** GPU-death dropped Audio/Doc CPU tags (persist them); empty/rescan notice racily dropped on a <250 ms scan (single-shot guard + post-drain fallback); cancel couldn't interrupt an in-flight VLM request (select! on cancel); EP-variant chosen from override-blind `active_provider()` while BGE pins CPU (resolve for the bound EP); ep_guard `.ep_attempt` breadcrumb race (now an armed-EP *set*); WordPiece ASCII-only lowercasing → non-ASCII `[UNK]`; BGE pooling OOB panic on a malformed ONNX (bounds-validate); downloader http-downgrade redirect (https-only) + orphaned `.part` sweep; OCR missing COM init (silently produced nothing — it was the one shell module without `CoInitializeEx`); applyTags COM/sidecar writes + face-crop JPEG encode moved OFF the SQLite writer lock; Library refresh races (generation guard + in-flight counter); per-request thumbnail cancellation; ReadStore + 2 SqliteConnection leaks; FilePreview stale-nav guard; revertMerge wrong `file_count`.

**The re-audit earned its keep — caught 4 regressions in my own fixes (all repaired, gates re-green):** the async `DebugLog` sink lost the last <200 ms of forensic lines on a native fast-fail → **reverted to synchronous** (durability is load-bearing per CLAUDE.md; the perf opt needs a durable-async design); ep_guard's "first-arm-wins" breadcrumb recorded the WRONG EP under heterogeneous concurrent binds → **armed-EP-set breadcrumb** (disables every in-flight guarded EP on a stale crumb — over-disabling is recoverable, a crash-loop is not); the FilePreview stale-nav guard fell through to an unguarded `ShowPlaceholder` that clobbered the current sibling → guard the fall-through; the smart-rename pill reset was undone by a stale `DeepAnalyzeLast` → clear it on run-start.

**Deferred (real, documented, out of this pass — see NEXT.md / TRIAGE.md):** VLM server-death mid-batch CLI fallback; CLIP-tokenizer punctuation (ML-quality A/B); long-path trash manifest (build change); wipe-vs-bulk-handler interlock (benign, deadlock-risk); applyRestructure outbound chunking (narrow, file-move-path risk); AppSettings lost-update (settings-refactor); Sankey "Other" drill-down; startup-auth-on-UI-thread (contested); rename-heal `UPDATE OR REPLACE` FTS desync (narrow, FTS-schema risk). On-hardware verification (RTX 2060 / 4 GB DirectML) remains the gate for the runtime/GPU/COM paths.

## 2026-06-04 (later) — Five-workflow bug-audit sweep: 11 bugs fixed + 1 fix-introduced hang caught by the re-audit (UNCOMMITTED on `main`)

Exhaustive adversarial audit of the whole Windows app off `main`: four parallel find→refute-by-default→verify workflows (engine safety/concurrency/DB · app UI-thread/async/lifecycle/IPC · IPC-contract+perf · recent-diff regression), then a fifth refute-by-default RE-AUDIT + completeness-critic over the fix diff (~50 finder/verifier agents; the workflows had to be **serialized** — 4 concurrent tripped a server rate-limit that aborted every finder mid-task). **11 distinct confirmed bugs fixed; the re-audit caught a hang one of the fixes introduced (fixed + regression-tested).** Gate re-green: engine clippy `-D` + **267 tests** (+1 E4 test) + fmt; app build 0/0 + **131 App.Tests** + **38 IpcSchema.Tests** + format. **NOT committed/pushed** (owner's call) — 10 files (4 app + 6 engine). Per-finding record: `shared/docs/audit-2026-06-04b/`.

**HIGH (app, crash/hang):** People + Cleanup `RefreshAsync` raised `IsLoading`/`ErrorMessage` from the `ConfigureAwait(false)` thread-pool continuation → x:Bind drove `ProgressRing.IsActive`/`StatusText` off the UI thread → RPC_E_WRONG_THREAD native fast-fail on every People/Cleanup refresh (the V15.x DispatcherObject class) → `OnUi()` marshal mirroring LibraryViewModel. `EngineClient.OnProcessExited` could tear down a freshly-respawned engine when the OLD process's queued `Exited` ran after `StartAsync` reinstalled the fields (RestartAsync race) → `sender != _process` stale-exit guard. `restructurePlan` > 1 MiB (~3.5k moves) was silently dropped by the C# read-frame cap → empty Restructure tab on a large library → cap 1→32 MiB + a visible `ipc_frame_too_large` error on any oversize drop.

**MED:** `wipeLibrary` didn't interlock against the now-lock-free face-clustering PHASE-2 → a wipe could be followed by the persist re-inserting phantom `persons` (ghost People cards after a "wipe") → wipe waits on `face_cluster_active`. The new `face_clustering_busy` kind collided with the app's `Contains("cluster")` gate-release → wrongly cleared the auto-cluster single-flight on a busy bounce → exact-match `== "face_clustering_failed"`. SEC-5 junction-TOCTOU (`has_reparse_point_in_chain`) compared a raw parent vs a verbatim `\\?\` root → the ancestor walk broke after the leaf → normalize both via `strip_extended_length` (NOT canonicalize, which follows the junction).

**LOW:** single-file Deep Analyze reported a genuine failure as `cancelled:true` (suppressed the warning) → derive from the cancel flag; restructure new-group folders deduped on the pre-sanitized name → dedup on the sanitized name; merge-suggestions sheet flashed "No likely merges" over "Looking…" → drop the null-reset; BGE text encoder ran single-threaded on CPU on a GPU box (CPU-pinned but inherited the GPU EP's intra=1) → force CPU `p_cores`.

**Re-audit catch (the point of the fifth workflow):** the E4 sanitized-dedup `while` loop could spin forever when a group base name sanitized to ≥~200 chars (every `"{base} {n}"` truncates to the same string) — a NEW hang the fix introduced, invisible to clippy/tests. Fixed by reserving suffix room so each candidate is distinct + bounded; added the `sanitization_colliding_group_names_get_distinct_folders` regression test. The two app-thread HIGHs and the wipe race are the headline user-facing wins.

## 2026-06-04 — Suggested-merges hang fix + over-split tuning + exhaustive perf audit (branch win-face-fix-perf)

Built on `origin/main` (PR #10). Two bodies of work, headless-green, ready to merge to `main` (the push is the owner's).

**Face — suggested-merges hang + over-split (implements `shared/docs/PLAN-suggested-faces-fix.md`).** The People → Suggested-merges sheet hung for minutes because the engine's single `Arc<Mutex<Connection>>` serialized the read-only suggestion query behind the multi-minute clustering write-lock. Fixes: `db::open_read()` (ephemeral `SQLITE_OPEN_READ_ONLY` conn; `handle_find_merge_suggestions` opens its own read conn instead of `db.lock()`); `handle_run_face_clustering` restructured into load (lock) → `cluster()`+`consolidate()` (LOCK-FREE) → persist (re-lock), so the writer mutex is free during the multi-second compute; an engine-side single-flight guard (`face_cluster_active`) bounces a concurrent run; app `WaitForMergeSuggestionsAsync(30s)` with an actionable timeout; auto-cluster dropped on user-Cancel. Over-split: `AUTOMERGE_COS_DEFAULT` 0.85→0.75 (Balanced, env-overridable), the 12k-cluster consolidate no-op replaced by an HNSW centroid neighbor search (cap lifted, brute-parity test), Pass-3 floors exposed as `FILEID_FACE_PASS3_*` env knobs.

**Perf — exhaustive audit for the 4 GB / low-mem target.** 15-finder read-only audit over the whole Windows tree → refute-by-default verify → synthesize (33 confirmed / 7 refuted; the C# list-virtualization + LavaLamp/Win2D dimensions fully refuted — no waste). 21 safe (headless-verified) + 9 hardware-sensitive (applied conservatively, GATED so the 6 GB RTX 2060 reference box is byte-identical) findings applied. Safe highlights: borrowed-view RGB resize drops a full-frame clone per image on the primary RAM++ tagger + CLIP; three SQLite reads moved off the UI thread (fake-async M.D.Sqlite); SemanticSearch top-K lazy materialization; prepared-statement + VRAM/EP-probe caching; HNSW query-buffer reuse; shared thumbnail-cache key; IpcCoder span decode; query-embedding LRU. Hardware-sensitive (pending on-hardware confirmation): memory_tier wired into worker_count/pool/predecode (Low-tier only), VRAM-probe-None fails safe to pool=1, vision semaphore vision_cap=1 only at pool=1, BGE pinned to CPU EP, downloader streaming concat.

**Gates:** engine `cargo clippy --all-targets -D warnings` + 266 tests; app `dotnet build` (WinUI) 0 warnings + 131 App.Tests + 38 IpcSchema.Tests + `dotnet format`. Commits `d7b0159f` (face) + `c07f93e8` (perf). The obsolete local `windows-v16.22-v16.26` branch (RAM++ ONNX + drop Qwen-3B) is superseded by origin/main and dropped (see DECISIONS). On-hardware verification of the hardware-sensitive perf knobs + the 0.75 automerge default remains the owner's gate.

## 2026-06-04 — Face scanning "totally broken" root-caused + fixed (3-workflow audit → gap-verify → re-audit)

On-hardware report (RTX 2060): face scanning totally broken, "WAY too many similar faces",
suggested-merges too slow, and a `clip_text` install-stall toast. Three adversarial workflows: a full
face-pipeline audit (8 finders → refute-by-default verify → completeness critic; 34 findings, 17
confirmed, 2 blockers), a gap-verify of the 8 critic suspects (7 refuted — incl. an EMPIRICAL load of
the on-disk YuNet ONNX proving its 12 output names match `yunet.rs` and the decode math is OpenCV-exact,
so faces detect/embed/cluster correctly), and a re-audit of the fix diff (16 findings → 3 confirmed →
all fixed). **ROOT CAUSE (blocker): `scan.rs` hard-gated EVERY scan on the `clip_text` sentinel, but
`clip_text` (the CLIP *text* encoder) is query-time-only and never used by the scan/face chain — so the
user's stalled `clip_text` install (the toast) aborted ALL scanning with `models_not_installed` → zero
faces.** Removed it from the gate (`[mobileclip_s2, arcface]` only).

**Engine fixes:** clip_text gate (above); ABORT the scan when a pre-flight-required model passed its
sentinel but failed to LOAD (was warn-only → a corrupt/AV-quarantined model stamped every file
scanned-but-faceless and the timestamp-only incremental skip-set then stranded them forever); on a
mid-scan GPU TDR mark only image/video rows `failed=true` so they retry (docs already CPU-processed stay
visible); new verification-aware centroid auto-merge `consolidate()` (default 0.85, env
`FILEID_FACE_AUTOMERGE_COS`, `=1.0` disables) folding over-split duplicate clusters — blocked by BOTH
"different people" verdicts AND differing user names (stable across re-scan); merge-suggestion band
retuned `0.32..0.66 → 0.55..0.97` (drops impostor noise, surfaces stranded same-person fragments);
suggestion sweep releases the writer lock before its O(P²) compute; YuNet output-name contract checked
at load (loud fail vs silent zero-faces); orphaned face-crop JPEGs pruned post-commit on re-scan;
downloader `read_timeout` 120→60s so a stalled install self-heals before the alarm.

**App fixes:** install stall-guard now latches THIS kind's terminal (`Fraction >= 1.0`) via a
PropertyChanged subscription — fixes the false "clip_text stopped responding" toast under Install-All
(the shared progress slot was overwritten by other concurrent downloads); `PrewarmNoProgressTimeout`
90→120s; auto-clustering also fires on Failed/Cancelled scans (faces persisted before a non-Complete
terminal now surface); People grid hides `is_unknown` clusters (matches macOS; makes "mark as unknown"
actually prune); People Re-cluster awaits engine readiness + logs aborts (was a silent no-op).

Headless-green: engine clippy `-D` + **264 tests**; app build 0/0 + **App.Tests 108** + **IpcSchema.Tests
34** + format. Branch `win-face-cluster-merge-perf-2026-06-03`. Clustering thresholds + the 0.85
auto-merge need on-hardware calibration on the labeled `G:\TrueNAS` library (over-split philosophy
unchanged; auto-merge is conservative + env-disable). Deferred items (RAW decode, rotated video,
consolidate 12k cap, suggestions HNSW, content-keyed verifications) in NEXT.md.

## 2026-06-03 — Full-repo Windows bug audit (4 workflows) + production-hardening fix pass

Exhaustive adversarial audit of the whole Windows app (Rust engine + WinUI) via four
find→refute-by-default workflows: **78 confirmed bugs** (~70 distinct; verifiers rejected ~40 false
positives). Full inventory + per-item file:line + fix-status in [`AUDIT-2026-06-03.md`](AUDIT-2026-06-03.md).
Fixed the high-confidence set, THEN drove a fix-all workflow (8 file-disjoint cells) + a hand-built
IPC-contract change to close EVERY remaining deferred item, THEN ran a 3-pass refute-by-default
RE-AUDIT loop (5 → 7 → 1 confirmed) that caught 13 fix-introduced regressions — incl. a
`tags_evaluated` decode-failure/online-only gap, an off-UI-thread `IsLoading` write in Find-Similar, a
masked orphaned-test break, and a cancel that wedged the install slot — all fixed. ~70 distinct bugs
addressed. Headless-gate-green: engine clippy `-D` + fmt + **258 tests**; app build 0/0 + **App.Tests
108** + **IpcSchema.Tests 34** + format. Branch `win-prod-hardening-2026-06-03`, NOT yet merged —
review the branch. The user's flicker report is fully diagnosed + fixed (see below).

**HIGH fixed (engine):** face-clustering wiped every user-assigned name on every scan (snapshot +
member-majority re-attach); timeout/GPU-dead row wiped a file's auto-tags (added `tags_evaluated`
gate, mirroring faces/OCR/doc); restructure move/symlink missing `\\?\` long-path prefix; VLM CLI
stderr piped-not-drained deadlock; `cpu` EP override silently ignored (TDR-recovery escape);
`file_ref` cross-volume MFT collision collapsed two files into one row (heal now requires
old-path-gone for ALL matches); CLIP-text query bound a GPU EP outside the ep_guard window
(crash-loop); wipe-during-scan interleave (engine cancels+waits before truncate).
**HIGH fixed (app):** Library search wrote XAML off the UI thread (fast-fail) → `OnUi` marshal; Deep
Analyze stale `Complete` fought the live UI at 4 Hz on 2nd+ run → cleared on Starting + scan start;
`ModelInstaller.Reset` omitted RamPlus/Accelerator → stuck-spinner.
**MEDIUM/perf fixed:** downloader 200-vs-206 resume corruption + corrupt-part cleanup; rename-heal
LIMIT-1 orphan; pipeline strip blanked-to-grey on completion + 10 Hz redundant redraw + filled-dot
stroke; `ReadStore.RecentAsync` missing `failed=0`; WinVerifyTrust state-handle leak per spawn;
FilePreview rename silent-failure; HNSW per-query O(n²) scratch re-alloc (reusable `Searcher`);
brute-force kNN full-sort → bounded top-k; ram_plus empty-suppress alloc; bounded_read buffer reuse;
heic decode-cap; per-EP `ep_guard` reenable; cancel-flush.

**All previously-deferred items now FIXED** this pass: LibraryView trash false-success (await result,
remove only Ok tiles); Cleanup/People `MergeById` identity-stable merge (kills the ~1 Hz rebuild
flicker + preserves keeper/selection) + People select-mode; TreeDiff ItemTemplate; Sankey
debounce/flow-matrix/touch; ShimmerView/LavaLamp lifecycle + occlusion + live ReducedMotion; per-model
prewarm cancel (engine static registry + schema `modelKind` + C# wiring + slot reset-on-cancel) +
cancel-as-failure + progress-order; ORT_DYLIB_PATH override-aware pin + CPU-override thread-count +
rename no-clobber MoveFileExW; composite `(kind,scanned_at)` index (v14) + `created_at` capture;
schema-drift (`skippedStages`/`currentCaption`/`modelKind`); RuntimeProbe memoize + input-name cache +
Pass-2 centroid + ThumbnailDiskCache cap + watchdog + path-redaction + completed-count. **On-hardware
confirmation still wanted** for the visual flicker fixes (RTX 2060 build-and-look) + GPU/EP paths
(real NVIDIA/Intel box); engine is fully headless-verified. The ~6.5 f/s GPU ceiling is unchanged
(perf fixes target clustering/query, not the RAM++ tagger). **Note:** `FileID.IpcSchema.Tests` is NOT
in `FileID.sln` (a known gotcha that masked a test break this pass) — recommend adding it to CI.

## 2026-06-02 (later 7) — User-reported GPU-pack bugs + 18-bug sweep (PR #8)

Fixed two user-reported Windows bugs + an adversarial-hunt sweep, via a diagnose→hunt→fix workflow chain (38-agent read-only diagnose/hunt → 8-cell file-disjoint fix + 3 verifiers). All headless-gate-green (engine clippy -D + fmt + tests; app build 0/0 + format + 108 tests). Merged to main (PR #8, 420a5ce), all 5 CI jobs green.

- **GPU acceleration pack now installs ONLY on user action** (`CudaAutoInstaller.cs`): removed the NVIDIA auto-install on engine-Ready (the `TryInstallOrtCudaPack` + auto `PrewarmModelAsync(llama_runtime_cuda_x64)`); kept GPU detection so the Accelerator slot still shows status. Installs only via WelcomeSheet GPU button / Settings / Install-all. **OPEN PRODUCT DECISION:** the Intel/OpenVINO auto-install (`TryInstallOpenVinoPack`) was left intact — Intel has no explicit install button, so gating it would orphan Intel's only path. Decide: leave it, or gate it + add an Intel install entry point.
- **Download flicker fixed** (`ModelSlot.cs` + WelcomeSheet/SettingsView bindings): the GPU pack runs two sequential sub-installs into one slot, rewinding `Fraction` 1.0→~0 at the boundary → the bar jumped backward + `IsIndeterminate` re-flapped (marquee↔fill). Now publishes a MONOTONIC `Fraction` (`Math.Max` while Downloading) + sticky `HasStarted`; `IsStarting`/`ShowRateEta` gate on `HasStarted` across all 5 WelcomeSheet + 3 SettingsView rows. Added a per-row in-flight re-entry guard (no duplicate Prewarm on double-click). **Visual needs the RTX 2060 to confirm** (one smooth non-rewinding bar; no auto-download on launch).
- **18-bug sweep** (refute-by-default verified): brush-churn/`Resources[]` (MainWindow/PeopleView/DrillDownSheet → ctor-cache + GetBrushSafe); IPC silent-failure/timeouts (RestoreFromTrash/DeepAnalyzeFile/Prewarm → bounded result-await); lifecycle guards (LibraryView _unloaded + ThumbnailService dispose; FilePreviewSheet post-unload; RestructureView static deselect-set reset); UndoStack batch-id parse guard (no IndexOutOfRange); engine `prewarm.rs` (aggregate parallel-download errors + clean partial on sentinel-write fail + log register_dll_dirs Err) + `scan.rs` (actionable model-load-timeout EngineError). Corrected stale CudaAutoInstaller comments in registry.rs/main.rs.

## 2026-06-02 (later 6) — Verified "what's-left" audit + Windows ship-hardening + RAM++ 256 closure + on-hardware

Answered "what's left for v1.0" with a refute-by-default audit workflow (5 cells vs current main) — it found the persistence docs overstate remaining work; **the sole hard external blocker is the EV cert.** Then landed the high-value doable-here code, ran the on-hardware test (authorized), and definitively closed the 256 question.

- **PR #6 ship-hardening → main (138760c, CI-green all 5 jobs):** image-decode cap (deep_analyze.rs 50 MP); **IPC capital-ID casing aligned Rust+C#+schema** (~25 fields, both round-trip suites pass — closes the long-standing eng-ipc casing drift); per-monitor DPI `WM_DPICHANGED` handler; WiX `RollbackBoundary` (Burn `<Chain>`); single-source version (`VERSION`+`Directory.Build.props`→csproj/WiX/Cargo + drift-guard, kills the 5 hardcoded `0.1.0`). Headless-gated first (engine clippy -D + fmt + 255 tests; app build 0/0 + format + tests).
- **`windows-app.yml`** gained the source-URL allowlist scan (app-only PRs were bypassing the engine workflow's scan).
- **RAM++ 384→256 perf lever — CLOSED as a dead end (definitive).** The prior export had completed (`out256/`, `[1,3,256,256]`); I fp16-converted it to 660 MB and A/B'd tag-F1 vs the 384 model on 60 corpus images with the engine-faithful pipeline = **0.76**, well below the 0.90 gate. fp32-256 scored IDENTICAL 0.76 → resolution-inherent loss (lossy position-bias interpolation), NOT a fp16/threshold artifact. RAM++ stays at 384; the ~6.5 f/s ceiling stands. (Python 3.11 was already present — the real blocker was never the toolchain, it was quality.)
- **On-hardware (RTX 2060 / DirectML, fully ISOLATED state — real 24k-file library verified byte-identical/untouched):** the merged engine ran crash-free — 120 imgs/20 s ≈ 6 f/s, 1128 `source='auto'` tags (accurate concrete nouns), 218 SFace 128-d (512-byte) embeddings, 105 clusters with no mega-blob, peak RAM 4.2 GB at 120-file scale. Validates the IPC-casing + decode-cap changes on real hardware.
- **Record corrected:** `NEXT.md` "(later 6)" lists the ~10 audit-verified already-DONE items (SHA256 pinning + gate, release.yml, AutomationProperties, memory bounding, HNSW, USN, WS7, ARM64, WS6 DB-contract) so future sessions stop re-chasing them, plus the genuine remaining work by blocker (EV cert; Mac behavior-layer; Windows-HW soak/matrix; lower-priority doable-here).

## 2026-06-02 (later 5) — WS6 macOS lockstep: DB-contract half (epoch / tag-source / IPC) — PR #5, build-verify track

Tackled the macOS lockstep that "needs a Mac" by splitting it into the **persisted-bytes contract** (do-able + macOS-CI-build-verifiable from here) vs the **behavior-verifiable** half (needs a Mac). Implemented the former via a 10-cell file-disjoint Workflow + 4 adversarial verifiers, grounded in the **current** Windows engine source (the LOCKSTEP doc was stale on month-name and false-positive on vlm_model — verified each claim against code per the "verify directives" rule). Pushed `macos-lockstep` → **PR #5** (macOS CI `pull_request` building; the only gate, since no Windows source changed).

- **Timestamp epoch** 2001-ref → Unix(1970) across writer **and every reader** (DBWriter, DeepAnalyzeRunner, FaceClustering `persons.*` — a verifier-caught straggler, ReadStore incl. a pre-existing writer/reader mismatch, Restructure — dropped `+978_307_200`). **Scan tag source** `vision`→`auto` (writer + all readers) + rescan DELETE/REPLACE + trim-skip-empty; dropped orientation/capability extra tags; byte-faithful hyphen sanitizer. **IPC contract**: `startScan` reshaped to rootPath/rootDisplay?/rescan (unsandboxed model — no `.entitlements`), +`markPersonsDifferent`/`wipeLibrary` commands, +8 reply events/DTOs, +`EngineInfo.hardware`/`HardwareInfo`, +`EngineError.modelKind`, +`deepAnalyzeAll.tagsOnly`; both switches + round-trip test updated.
- **Reverted** the face-bbox JSON swap — it broke macOS clustering (`bboxArea` CSV-parse) and still wasn't byte-faithful (px vs normalized).
- **Deferred (need a Mac to behavior-verify; in `MACOS_LOCKSTEP_NOTES.md` Part 3):** face bbox coord-space + FaceAlign/landmark embeddings (Part 2 #1), RAM++ CoreML tagger (#3), content-hash + rename-heal, restructure-routing rewrite, VLM-tag gen. Found a pre-existing latent `ID`-vs-`Id` schema/Windows-wire casing drift (not a DB-round-trip blocker).
- **HONESTY:** edit-only; Swift not built here. macOS CI build-verifies compilation; the cross-platform DB round-trip that *defines* lockstep still requires the user's Mac — this is build-verified, not lockstep-verified.

## 2026-06-02 (later 4) — Production-hardening pass cont'd: WS1b/WS3/WS7/WS-CD (5 more verified merges)

Continued the v1.0 plan via investigate→implement→adversarial-verify→gate→merge workflows. All headless-gate-green (engine clippy/fmt/test + app build/format/test), pushed to `main`, CI green:

- **WS1b on-demand video thumbnails** (`91b637e`) — new `generateVideoThumbnail` command + `thumbnailGenerated` event (schema + Rust + C#, round-trip-tested). Engine handler runs `keyframe_25pct` out-of-process, fits-192 + JPEG + base64, echoes `modifiedAt` so the app writes ThumbnailDiskCache with the SAME key the tile computes; ThumbnailService correlates the response back to the awaiting tile (20s timeout). Restores video tiles for the EXISTING library (no rescan) without re-exposing the crash class. Verified by a 3-lens adversarial pass (cache-key round-trip, correlation lifecycle, engine panic-safety) — all clean.
- **WS3 ProposeRenames** (`cb208cd`) — the bound-but-ignored checkbox now functions: new `AnalyzeMode::CaptionAndTags` (caption+tags, rename gate excluded) chosen when `!tags_only && !proposeRenames`; `proposeRenames` threaded through schema/Rust/C#/view, default true (no regression).
- **WS7 18 medium/polish fixes** (`abc06a9`) — a fresh 6-lens audit of current main (refute-by-default, adversarially verified) → 19 findings, 18 fixed, 1 dropped as a false positive (SuggestedMerges "transitive dangling" — mergeClusters deletes the source, dest survives). ThumbnailDiskCache (.tmp-orphan, LRU race, LastAccessTicks×2); engine deep_analyze silent-returns + batch_clip `.expect()`; People mark-unknown silent-fail; WelcomeSheet persistence-not-awaited; remaining GoldBrush/style indexer reads → ThemeHelper; DeepAnalyze warm-up timeout; installer ready-timeout 30→75s.
- **WS-CD pt.1** (`50d73f9`) — `publish-bundle.ps1` signtool `$LASTEXITCODE` check (THE ships-unsigned-silently blocker) + `CI_RELEASE` skip-guards + per-MSI signature verify; `release.yml` tag-triggered Windows CD, ready-but-dormant until the EV cert. (PS parse-clean, YAML valid; CI doesn't build the installer so unverifiable beyond that.)
- **WS3 resumable-scan** — investigated + found ALREADY IMPLEMENTED (discovery skip-set on `scanned_at >= modified_at`); the planned `last_file_index` checkpoint is redundant and deliberately not built (DECISIONS 2026-06-02). WS3 complete.

**Plan status:** WS0/WS1(a,b,c)/WS2/WS3/WS4-a11y/WS5-mem/WS7/WS-CD-pt1 all merged + CI-green. Remaining is externally blocked or needs hardware/toolchain not in this env (NEXT.md "(later 4)"): WS5 256-export (Py 3.11–3.13), WS6 macOS lockstep (a Mac), WS-CD EV cert + WiX-build (RollbackBoundary/version) + network SHA256 population + push-verify CI-gate hardening; plus hardware-verify-only polish (per-monitor DPI, keyboard-E2E UI-automation, HNSW/perceived-speed perf, the optional scan-recovery banner).

## 2026-06-02 (later 3) — Production-hardening pass: 6 verified merges (plan `majestic-foraging-tome.md`)

Drove the approved v1.0 production plan via file-disjoint Workflow fan-outs + verified per-workstream merges. Each workstream: headless gate matching CI exactly (engine `cargo clippy --all-targets -D warnings` / `fmt --check` / `test` from the engine dir for the pinned 1.90 toolchain; app `dotnet build` / `format --verify-no-changes` / `test`), then merge to `main`, branch deleted, untracked strays kept out of every commit. Six landed, all green:

- **WS4 accessibility pt.1** (`7b2b799`) — 161 `AutomationProperties.Name/HelpText` across all six tabs + sidebar + sheets (8-agent fan-out, per-cell adversarial review). 28 WCAG-AA contrast flags deferred to WS7.
- **WS2 silent-failure elimination** (`b98becb`) — 20 callsites surfaced via new `EngineClient.WaitForBulkActionResultAsync` (mirrors WipeLibraryAndWait) + `SqliteErrorTranslator` (DB/IO jargon → actionable copy): Cleanup trash (was fire-and-forget + unconditional refresh — failed deletes looked successful), Restructure plan/apply, DeepAnalyze, Bulk rename/tag, People merge + SuggestedMerges, Settings cancel, onboarding; ReadStore/ClipSearch errors consumed into `LibraryViewModel.ErrorMessage` (UI-thread-marshaled — covers the OpenAsync-throws path that skipped RefreshAsync).
- **WS0 model download-integrity** (`51c3364`) — `check_size_plausible` (loose size-sanity in both download paths; catches truncation / HTML-error-page-as-model even with no pinned hash) + `.part-N` orphan guard (oversized stale part → discard, not "done") + 3 unit tests. Hash VALUES + the non-`None` CI gate deferred to WS-CD (need real artifacts; RAM++ hash not final until the WS5 256-export). Rationale in DECISIONS.md.
- **WS3 pt.1 data-integrity** (`6c608f6`) — engine `db::quick_check` at writer open → `db_integrity_check_failed` EngineError with wipe+rescan guidance (was: silently proceed on a torn-page DB); RestructureView per-file selection persistence across nav (static `_deselectedFileIds` — was reset on every tab switch, silently discarding the user's include/exclude choices).
- **WS1c sweep** (`ee8c680`) — 12 theme-brush (`TextFillColor*` / `SubtleFill*` / `CardStrokeColorDefault`) code-behind reads in imperative sheet-builds routed through `ThemeHelper.GetBrushSafe` — closes the remaining SuggestedMergesSheet `KeyNotFoundException` native-fast-fail shape. Framework styles + the custom GoldBrush (reliably present in the merged dictionary) left as-is.
- **WS5 memory bound** (`2f0d6b9`) — L1 BitmapImage cache re-expressed as a real ~128 MB byte budget (was 5000 entries ≈ ~550 MB of decoded bitmaps; the old "~25 MB" comment counted the encoded size). Holds the 50K-scroll working set bounded; LRU evicts the coldest, a miss just re-decodes.

**Remaining** (NEXT.md "(later 3)" has exact resume steps): WS1b out-of-proc video keyframe (restores video thumbnails — the crash itself is already fixed, this is feature-restore; IPC + engine + app); WS3 ProposeRenames (IPC-crossing) + resumable-scan (ship flag-gated, verify on hardware); WS4 per-monitor DPI + keyboard E2E test; WS7 polish + the 28 contrast flags; WS-CD (all CI/CD, the explicit final phase). Externally blocked: WS5 256-export (needs Py 3.11–3.13), WS6 macOS lockstep (needs a Mac), WS-CD EV cert.

## 2026-06-02 (later 2) — Scan-crash fix: in-proc shell VIDEO thumbnail provider fast-fail (merged to main)

User hit a hard crash mid-scan on the real `G:\TrueNAS\Users` library (~8300 files in). Root-caused from the logs + an adversarial diagnosis workflow (19 agents, 15 candidates, 1 prime suspect, 12 dismissed) and fixed; headless-verified (app build 0/0 + tests + `dotnet format` clean).

- **Root cause (diagnosed from logs, not guessed):** the **engine was innocent** — `engine.jsonl` shows it streaming `[TAGGING] ram_plus_summary` then `stdin EOF; entering shutdown → FileIDEngine exiting cleanly` (it only stopped because its parent died and closed the pipe). The **app died by native fast-fail** — `app.log` ends abruptly at 12:58:11 mid-`[THUMB]` churn with NO managed exception (no WER dump armed). The corpus was `.jpeg + .mov`; `ThumbnailService` excludes **audio** from the in-process shell `IThumbnailProvider` (the documented 2026-05-30 `.mp3`-art crash class — unpackaged WinUI has no DllHost/COM-surrogate isolation, so a flaky native handler's `RaiseFailFastException` tears down the whole process with no catchable exception) but **never added the symmetric VIDEO skip**, so every cache-cold `.mov` invoked the in-proc Media-Foundation video frame extractor — a flaky one fast-failed the app.
- **Fix:** added a `VideoExtensions` skip-set mirroring `AudioExtensions` and short-circuit it BEFORE the shell call in `RenderAsync` (`ThumbnailService.cs`) — video tiles now render the placeholder (a previously-cached keyframe still shows via the L2 disk read). The adversarial workflow **confirmed this as the sole prime suspect** and **dismissed** all 12 other hypotheses (TCS/DrainAsync thread-pool continuation, off-thread DispatcherObject, ItemsRepeater recycle race, disk-cache decode, ProgressEvent-burst subscribers, `Resources[...]` indexing) — verified safe: `RequestAsync` uses a `RunContinuationsAsynchronously` TCS, the `tile.Thumbnail` assignment is `DispatcherQueue.TryEnqueue`-marshaled, recycled tiles are `IsDetached`-guarded, and `RunBytesSetSource` fully `catch`-guards its `async void` body.
- **Follow-up (NEXT.md):** restore LIVE video thumbnails safely via an OUT-OF-PROCESS extractor (shell `IThumbnailCache`, or reuse the engine's scan-time keyframe) — the in-proc shell chain is still used for images (lower risk: WIC fallback + happy path), so out-of-proc is the durable fix for the whole class. WER dump arming (`build/enable-crash-dumps.ps1`) recommended for the next repro.

## 2026-06-02 (later) — Multi-workflow perf + bug + lockstep sweep (branch `perf-bug-lockstep-2026-06-02`)

Three orchestrated workflows (perf-lever analysis, adversarial bug-hunt, Windows↔macOS lockstep audit) + on-hardware measurement on the RTX 2060 against `G:\TrueNAS\Users` (13,277 images). Engine headless-green throughout: `cargo clippy -D warnings` clean + **246** tests; pinned 1.90. No C# edits this pass (the dotnet gate is unaffected). NOT yet committed/merged.

- **Perf — two safe wins landed; the throughput ceiling is honestly characterized.** (1) **RAM++ CPU preprocess hoisted out of the model-session Mutex + GPU permit** (`tagging.rs`/`ram_plus.rs`: new `preprocess_tensor` + `tag_prepared`; the lock now wraps only the GPU forward). (2) **Pre-decoded RGB read-ahead byte-budgeted** (~256 MB) instead of a flat `worker×2` frame count (`tagging.rs`) — bounds the 5.7 GB RSS problem + the pathological-frame case. Both verified non-regressing (0 panics, all files tagged). **Measured on the 2060 (CUDA, cap 400): ~6–8 files/s with ~25 % run-to-run variance — RAM++ swung 517→671 ms/file on IDENTICAL code between runs (GPU-clock/thermal), so these <5 % wins sit BELOW the measurement-noise floor; they are architecturally sound hygiene, NOT a measured throughput win.** New repeatable harness `build/perf_bench.ps1` (isolated state, file-capped, GPU-sampled, `[STATS]`-parsed).
- **Perf research (cited, adversarially verified) — the real levers.** **INT8 is a dead end on this stack** (DirectML quantized conv ~10× *slower* per microsoft/DirectML#282; CUDA EP can't consume INT8 nodes; TensorRT auto-INT8 ≈1.0× for Swin — "FP16 recommended"). **The shipped model is genuinely fp16** — verified by inspecting the ONNX (924 MB FLOAT16 vs 0.4 MB FLOAT32; the 882 MB is the baked `[1,4585,51,512]`+`[512,233835]` tag-embedding constants), so the registry comment is right and fp16 conversion is already done (`build/inspect_onnx.py`). **The one real throughput lever is a lower-res 384→256 re-export (~1.8–2.7×, works on the shipped DirectML EP, relieves VRAM)** — toolchain prepared (torch 2.12 + checkpoint downloaded, `export_ram_plus_onnx.py` gained `--image-size`, A/B harness `build/ram_ab.py` ready) but **BLOCKED in this env**: Python 3.14 forces transformers 5.x, and `recognize-anything`'s vendored BERT needs the old `transformers.modeling_utils` symbols (`find_pruneable_heads_and_indices` is gone in 5.x). Needs a Python 3.11–3.13 env (transformers ~4.25 + timm<1.0). Spec in NEXT.md.
- **Bug-hunt (10-cell adversarial workflow) → 3 confirmed; 1 fixed.** **eng-ipc-0 (high) FIXED:** `spawn_blocking` JoinError now emits a terminal event in `planRestructure` / `applyRestructure` / `embedTextQuery` / `embedImageQuery` (was: Restructure plan/apply hangs forever, search stalls 5 s) — mirrors the `face_clustering` PAR-111 precedent. **eng-ipc-1/2 (medium/low) SPECCED, deferred:** IPC field-name casing drift (`queryID`/`personID`/`sourcePersonID`/`batchID`/… serialized lowercase-`d`, violating `ipc.schema.json` → breaks macOS round-trip). Full ~25-field both-sides inventory in NEXT.md; deferred as ONE atomic, test-guarded Rust+C# PR (a partial edit breaks the live Windows app; it is NOT a live Windows bug). Note: the bug-hunt under-reported (capacity blips zeroed several cells) — a fuller re-run is queued.
- **Lockstep audit (56-agent workflow) → 39 confirmed divergences → [`LOCKSTEP-2026-06-02.md`](LOCKSTEP-2026-06-02.md).** The cross-platform DB round-trip is broken on multiple axes, almost all **macOS-side** (needs a Mac to fix+verify): **CRITICAL** macOS writes timestamps as 2001-reference epoch vs Windows UNIX epoch (~31 yr silent corruption; the fix must reconcile several internally-inconsistent macOS read/write sites) and `startScan` uses `rootBookmark:Data` vs the schema's `rootPath`; **HIGH** macOS `FaceAlign.align112` has zero callsites (embeds unaligned crops) + Apple Vision extracts no landmarks, 9 reply events + `wipeLibrary`/`markPersonsDifferent` absent on macOS, source token `vision` vs `auto`, rule-cascade month/category token + VLM-rename divergences. Doc lists each with file:line on both sides + the byte-faithful fix + a `win_verifiable` flag.
- **Infra:** capacity blips repeatedly killed freshly-launched subagent bursts; the workflow scripts were hardened with a 4-try `ra()` retry wrapper (spreads attempts across wall-clock) which got bug-hunt + lockstep through. Reusable workflow scripts saved under the session `workflows/scripts/`.
- **Merged to `main` (5196252) + CI GREEN** (Windows engine ✓ + macOS app ✓; Windows app workflow correctly skipped — zero C# changes in that commit). Then **consolidated branches → only `main` remains**: deleted the 4 fully-merged local + 3 merged remote branches; no open PRs. The stale `fix/win-installs-liborder-cleanup-preview` (d9a0bf4) was **triaged not blind-merged** — its install-flow rewrite (delete CudaAutoInstaller/Llama) is SUPERSEDED by main's all-vendor auto-install (a merge breaks the build: `App.xaml.cs` calls the deleted `*.Hook()`), and its Cleanup keeper/delete-safety is superseded by the accuracy sweep's "likely duplicates — verify before deleting". **Salvaged the two still-good, install-independent parts onto main:** engine `tagging.rs` decoder-thread graceful spawn (no mid-scan panic if the OS refuses a thread under handle/RAM pressure) + `ReadStore` newest-first ordering (`scanned_at DESC, id DESC` — macOS parity); dropped the rest + deleted the branch.

## 2026-06-02 — Audit fixes merged to main (CI green) + RAM++ batching DISPROVEN + accuracy/residual sweep (28 fixes)

Three things landed since the audit:

- **`audit-fixes-2026-06-01` merged to `main` — all 3 GitHub workflows GREEN** (Windows engine 10m45s, Windows app 4m25s, macOS 3m41s). Notably the **macOS lockstep Swift compiled + passed on the real macOS runner** (the previously-unverifiable v13 `face_verification_anchors` migration, the `DBWriter` ON-CONFLICT cascade rewrite, the `timeIntervalSince1970` epoch fix, the canonical `vlm_model` tokens). The cross-platform DB round-trip (db-incompat) is now reconciled on the engine side.
- **Batched RAM++ MEASURED on the RTX 2060 → DISPROVEN.** Built the infra (dynamic-batch ONNX export + `RamPlusBatchCoordinator`, env-gated) then profiled the real wall. **GPU is compute+VRAM SATURATED at batch=1** (util mean 73% / p50 87% / p90 97%; VRAM 5348/5955 MB = 90% full) — the single-image *pool* already fills the GPU. A/B (same ONNX/corpus): single-pool **2.1 f/s** vs batched=4 **1.6 f/s** = **~23% SLOWER**. Production fp16+pool = **6.2 f/s**, near this card's ceiling for Swin-L @384. The "GPU <1% utilized / batching is the only win" premise was **wrong**. Coordinator kept **opt-in OFF** for high-SM/VRAM cards (re-validate per card); false "throughput fix" comment corrected. Real levers = TensorRT EP or a lighter tagger. See [`DECISIONS.md`](DECISIONS.md).
- **Accuracy + residual-bug sweep (10-dimension workflow, 45 agents, adversarially verified) → 30 confirmed; 28 fixed (branch `accuracy-residual-fixes-2026-06-01`).** Headless-green: engine `clippy -D warnings` clean + **246** tests; app build 0/0 + `format --verify` clean + tests green. Highlights — **accuracy:** CLIP nearest→bilinear resize (parity + de-aliasing #1), empty-RAM++→CLIP scene fallback (#7), YuNet landmark-clamp removed (#8), cluster name collision disambiguation + sanitize (#2/#9), c-TF-IDF per-file dedup (#18), dim-mismatch embedding skip (#15), OCR line-bbox union (#30). **Data-loss / correctness:** stale `face_prints`/`ocr`/`doc` cleared via stage-ran flags (#5/#11), Deep-Analyze single-file error now emits terminal `Complete` (no stranded card #6) + single-in-flight gate (#10) + VLM transaction (#23) + temp-file RAII (#24), Cleanup >16 MB "likely duplicates — verify before deleting" (no false byte-identical claim #3), `embed` `query_id`-on-failure (no 5s stall #12), scan coordinator pause/cancel (#20), long-path trash/rename (#28/#29), tags-sidecar follows rename/restructure (#27), path-redaction fallback leak closed (#26). **Schema:** `action` pattern reconciled with the 8 real discriminators (#13). **Deferred:** CLIP tokenizer reference-regex (#16 — needs scene-matrix regen + threshold retune); Cleanup phash parity (#4 — exact-content kept by design for delete safety, divergence documented).

## 2026-06-01 (later) — Full top-to-bottom Windows audit (4-stream, ~675 agents) + 7 verified fixes (branch `audit-fixes-2026-06-01`)

A multi-workflow audit of the entire Windows app across **four adversarially-verified streams** — engine static (18 units, all 75 Rust files × 6 dimensions), app static (15 units, all C#/XAML, threading/fast-fail first), macOS parity (24 Windows↔Swift pairs), and a live on-hardware run — synthesized into [`AUDIT-2026-06-01.md`](AUDIT-2026-06-01.md). **618 raw findings → 153 adversarially confirmed** (engine 48, app 39, parity 66) + on-hardware telemetry. Headless-green throughout: engine `cargo clippy -D warnings` clean + `cargo test` **243** (+1 new); app `dotnet build` 0/0, `dotnet format --verify` exit 0, IpcSchema **34/34**, App.Tests **108/108**.

- **On-hardware (RTX 2060, real `G:\TrueNAS\iMac Documents`, isolated temp DB via `build/audit_onhw.ps1` — the real 24k-file library was never touched).** CUDA EP **binds AND completes cleanly** (`executionProvider=cuda`, pack + cuDNN load) — the long-"unverified" 3-5× path actually works; the prior "DirectML" reports were stale-pack state, not a code defect. Scan: 311 files / **0 failures**, 2,639 content-accurate tags, faces all **128-d SFace** (no stale ArcFace), restructure + merge-suggestions functional. **Perf is the real problem:** **4.9 files/s even on CUDA** (target ≥140); CLIP barely batches (avg ~1.5 img/dispatch); per-file wall ~1.5 s vs ~0.36 s active → serialization stall; peak RSS **5.7 GB** (vs 1.5 GB cap); clustering over-splits (176 persons / 624 faces). A first DirectML attempt aborted at the model gate from a *test-harness* bug (Models junction one dir level too high) — the synthesis's HW-1 "DirectML never completes" was reclassified **UNVERIFIED** (re-measure separately).
- **8 fixes landed + headless-verified.** Engine (data-loss/crash): `wipe_all` FK-leak scope guard (**ENG-2** — was leaking `foreign_keys=OFF` on the persistent writer on any error path); `file_ref` lossless `u64→i64` bitcast at all 5 binds + high-bit regression test (**ENG-18** — a high-sequence NTFS ref `> i64::MAX` aborted the whole scan batch via rusqlite `ToSql`); restructure no-op-check-before-uniquify (**ENG-42** — was renaming already-correct files to ` (2)`); `SFace.embed` 128-d assert (**ENG-69**); per-file read-buffer pre-alloc clamp (**ENG-71** — a bogus/huge stat size aborted all decoder threads via `Vec::with_capacity`). App: `UndoStack` lock (**APP-1** — cross-thread `LinkedList` corruption); `AutoTriggerFaceClustering` re-entrancy gate (**PAR-111** — a rescan's 2nd `ScanComplete` re-fired clustering, racing the engine); model-install watchdog ctor-captured UI dispatcher (**APP-2** — was `null` post-`ConfigureAwait`, silently inert).
- **Perf wave — root cause PROFILED (RAM++), not guessed.** Two hypotheses were tested on the RTX 2060 and **disproven** (CLIP fill-window 20→75 ms: no gain → reverted; DBWriter back-pressure: `out_tx` buffers 256). Permanent `[STATS]` instrumentation (`ramplus_us`/`vision_wait_us`) then pinned it: **RAM++ Swin-L @384 ≈ 670 ms/file on `pool_size=2`** (VRAM-clamped on 6 GB) → workers wait ~680 ms for the RAM++ pool; CLIP (~190 ms) is starved downstream. A candidate fix was then TESTED on hardware — a CUDA pool=3 (EP-aware VRAM sizing) — and it **REGRESSED** to 3.9 files/s (RAM++ 670→812 ms, RSS→7.6 GB): 3 Swin-L sessions over-subscribe the one GPU and thrash, confirming RAM++ is **GPU-COMPUTE-bound, not concurrency-bound** (reverted). The only real win left is **batched RAM++** (offline dynamic-axis ONNX re-export + a batch coordinator) or a lighter tagger — specced in NEXT.md.
- **Second fix wave (headless-verified).** Engine: **ENG-59** per-EP crash-disable markers (two packs can now both stay disabled; was one overwritten `.ep_disabled` file); **ENG-88** zip-bomb ACTUAL-decompressed-bytes cap via `Read::take` (was trusting the attacker-declared header size); **ENG-91/92** rename keeps `path_hash` in sync + no longer reports false success on a failed DB write; **ENG-97** path-redaction anchored on the real app root + canonical app-dir (was leaking any user path containing a folder named "FileID", username and all); **PAR-69/96** restructure filename sanitizer ported byte-faithfully from macOS `componentSafe` (Windows reserved names / trailing dots / replace-not-delete — was emitting NTFS-invalid folder names + cross-platform tree drift). App: **PAR-116** kind-filter pushed into ReadStore SQL (was a post-LIMIT C# filter → under-filled grids); **PAR-117** `failed=0` in semantic search. Plus permanent RAM++/vision-wait `[STATS]` instrumentation + 2 new regression tests (engine **245** tests). All headless-green (engine clippy + tests + fmt; app build 0/0 + format + 108/108).
- **Adversarial self-review of every fix (17-agent workflow) → 5 gaps closed, 0 regressions.** The review returned 10 correct + 7 concerns. Closed: **ENG-88** cumulative zip cap now charges ACTUAL decompressed bytes (declared-size accounting let a many-entry bomb evade the 2 GiB total); **PAR-116** kind-filter now threads through the PRIMARY text-search path (`ClipSearchService`), not just browse/find-similar; **ENG-91** path_hash also synced at the restructure-apply move site; **ENG-97** redaction prefix now requires a separator boundary (was passing `…\Local\FileIDBackup\…` through) + the new test is Windows-gated; **PAR-111** face-clustering JoinError now emits an error event so the auto gate releases on a clustering panic. Left intentionally: ENG-59 reenable-all (bounded/safe), RAMPP-POOL (tested + reverted). Re-verified green after closures.
- **Most serious OPEN issue: the cross-platform DB does not round-trip** (db-incompat, needs a Mac) — macOS missing the v13 migration; SFace 128-d-vs-ArcFace-512-d face-embedding + alignment mismatch; `source=`/`vlm_model`/timestamp-epoch token drifts. Full prioritized backlog in the report + [`NEXT.md`](NEXT.md). Not committed/merged pending review.

## 2026-06-01 - Windows: Wipe = reset-to-clean + Restructure macOS-parity overhaul (branch `windows/wipe-restructure-overhaul`)

Two user-reported Windows issues. Headless-green: app `dotnet build` 0 warn / 0 err, `dotnet format --verify` exit 0, `FileID.App.Tests` 108 (+6 new) + `FileID.IpcSchema.Tests` 34 passed. On `windows/wipe-restructure-overhaul`; the WinUI runtime path needs the RTX 2060 (see NEXT.md).

1. **"Wipe + Rescan" -> "Wipe" (the button "couldn't wipe").** Root cause: `RunWipeAsync` always called `TriggerRescanAsync()` after a successful wipe, so the library repopulated on the spot - the wipe looked like a no-op. Removed both rescan calls (engine-side `wipeLibrary` truncate + the stop/delete/restart fallback are unchanged). On success the app now resets to first-run state - `AppViewModel.FolderPath = null` nulls `LastFolderPath`/`LastFolderDisplay` and returns the sidebar to the empty picker - and shows a "Library wiped" confirmation. Downloaded models under `Models/` are kept (per the user's "reset to a totally clean state, keep models"). `SidebarFolderHeader.xaml(.cs)`.
2. **Restructure tab - recommendation-first + file-first (macOS parity).** Replaced the analytics-first UI (Anchor/Mixed/Junk count strip, confidence-tier chips, flat category list) with a port of macOS `RestructureView.swift`: stat hero (Staying / Tidying / Reorganizing) + a reworked Deep-Analyze nudge (real "Run Deep Analyze" button gated on caption fraction < 0.4) + Flow/Tree toggle + unified surface (Sankey hero + Keep/Tidy/Reorganize recommendation cards) + Staying-put expander + nothing-to-move card. Cards expand in place to the actual files (checkbox + "from <folder>") with per-file + per-group selection; "See all" reuses `DrillDownSheet` via a new `SetOutcomeFilter`. Pure app-side - the engine plan already carried `Tier`/`Confidence`/`Reason`/`FolderClassifications`. New VMs `RestructureOutcome` / `RestructureFileRowVm` / `RestructureRecommendationVm` + a shared `RestructureGrouping` (Tier->outcome, unit-tested, replaces the duplicated mapping in the view + DrillDownSheet). All lists are ItemsRepeater + DataTemplate over observable VMs (V15.x fast-fail-safe); the stat hero + hover cross-highlight are inlined into the view (no separate control/bus) and one DataTemplate is tinted from the VM (no selector).

## 2026-05-31 (later) — Windows: Suggested-merges crash fixed + faces/merge audit (merged to `main`)

User report: opening **People → Suggested merges** hard-crashes the app. Root-caused + fixed, then audited the whole faces/merge path. Headless-green: solution `dotnet build` 0/0, `FileID.App.Tests` 102 + `FileID.IpcSchema.Tests` 34 passed, `dotnet format --verify` exit 0; engine `cargo clippy -D warnings` clean, `cargo test` 242 passed, `cargo fmt --check` clean. Merged to `main`; the win-installs work (`d9a0bf4`) is intentionally NOT included — it stays on its own branch, still gated on hardware verification. GUI runtime still needs the RTX 2060 (see NEXT.md).

1. **The crash (P0).** `SuggestedMergesSheet` built each row imperatively in `Render()` — which runs in a raw `DispatcherQueue.TryEnqueue` callback with no try/catch — and indexed *theme-dictionary* brushes via `Application.Current.Resources["TextFillColorSecondaryBrush"]`/`["SubtleFillColorTertiaryBrush"]` (throws `KeyNotFoundException`; the XAML correctly uses `{ThemeResource}` for exactly these), plus rebuilt full `UIElement` subtrees as ItemsRepeater items per engine event (the V15.4 layout-pass fast-fail shape). Replaced with a `DataTemplate` over a new `MergeSuggestionVm` (mirrors `PersonCluster.AnchorImage`: lazy/cached `BitmapImage`, `DecodePixelWidth=80`), `{ThemeResource}` resolved natively, `_unloaded` guard. Both crash mechanisms gone.
2. **Merge hardening (P1, engine).** `handle_merge_clusters` now guards `source==dest` (was: delete the person row while its faces still point at it → orphaned faces) and recomputes the destination `representative_face_id` (highest-quality embedded face) instead of leaving it stale.
3. **"Different people" via IPC + survives re-cluster (P1).** Was a direct app-side `ReadWrite` SQLite write (violated single-writer; `SQLITE_BUSY` risk) keyed on `person_id` — which churns every re-cluster, so the verdict silently stopped suppressing. New `markPersonsDifferent` IPC command routes the write through the engine's single writer; migration **v13** adds `face_a`/`face_b` to `face_verifications` and the verdict + `findMergeSuggestions` filter now key on the *stable* anchor `face_prints.id` pair (legacy person-pair rows still honored). **macOS must mirror v13.**
4. **Suggestion speed + freshness (P2).** `findMergeSuggestions` replaced two per-person correlated subqueries with a single rep-face JOIN. After a merge the sheet also resolves sibling rows referencing the merged-away person.

Known gap (flagged, deferred): `revertMerge` has no UI caller and `handle_merge_clusters` records no merge history, so merges are effectively un-undoable — true undo needs a history record (out of scope for the crash fix).

## 2026-05-31 (audit hardening) — ETA fix + data-loss/crash fixes + security + perf/quality (merged to main, CI-green)

A workflow audit (81 agents: parity + ETA design + adversarially-verified bug/security/perf hunt) drove a multi-phase pass. **All landed work is headless-verified** (engine `clippy -D warnings` + 242 tests incl. 11 new; app build + `dotnet format` + IpcSchema 34/34 + App 102/102). **Merged to `main` (PR #3 → `3b11713`); all three CI workflows green** — Windows engine (x64 + arm64-native + arm64-cross), Windows app (.NET, x64 + arm64), macOS app (SwiftPM build + test + smoke). The macOS edits (B8/S5/S8) thus got their first real verification on the macOS runner.

- **Phase 0 — critical data-loss + crash fixes (engine, 7 new tests).** B1 rename-heal no longer collapses coexisting byte-identical copies (heal only on `file_ref` move or hash-match-with-old-path-gone). B3 restructure drops `MOVEFILE_REPLACE_EXISTING` + uniquifies colliding dests. B2 clustering modal-dim filter (no panic on legacy/corrupt embeddings). B4/B5/S6/S7 restructure stale-plan revalidation + corrected atomicity comment + durable recovery sidecar + source containment. B6 `ep_guard` arms the override-aware EP (`runtime::armed_provider`). B7 removed `panic="abort"`. C1/C2/C4 doc-extract zip-bomb caps + trash-log 1024-cap.
- **Phase 1 — the broken ETA (engine + Windows app + macOS, 2 new tests).** Root cause fixed: ETA divides remaining by a rolling wall-clock EMA, not the per-batch DB-flush rate ("13s for an hour" gone). Windows UI shows the active-stage-labeled ETA ("Tagging — 48m left", "Counting files…"). macOS **B8** rolling-rate reset per session. *Decision:* no IPC `stages[]` array — a scan has 2 live stages; faces/captions are separate jobs with their own ETAs (see DECISIONS).
- **Phase 2 — security.** S9/S12 path redaction in logs; S4 bounded C# stdout framing (1 MiB + resync); S5 bounded Swift IPC buffer; S8 macOS `blobToEmbedding` empty-guards. S2 verify-or-bail is wired but inert (all `registry.rs` `sha256: None`) — activation = fetch+hash artifacts (network step). S1 macOS in-process unzip deferred to Mac.
- **Phase 3 — perf (engine).** P2 Deep Analyze CLI VLM now passes `-ngl 99` (was CPU-only → 5–20× on GPU runtimes, quality-neutral). P4 OpenVINO `AUTO:GPU,CPU` device pin. P16 sargable BINARY-range rescan/deep-analyze prefix seeks (was non-sargable `LIKE 'root%'`; +1 new test). P3 EP-aware vision/CLIP concurrency (rises to pool size on CUDA/TensorRT; no-op on 6 GB by design; DirectML keeps the TDR floor).
- **Phase 4 — quality.** P18 widen merge-suggestion band (dedicated `MERGE_SUGGEST_COS_HIGH=0.66`, additive). P17 mutual-kNN Pass-1 gated behind `FILEID_FACE_MUTUAL_KNN` (default off, on-hardware A/B). P22 already env-tunable.
- **Deferred (verification-gated), specced in NEXT.md:** S2 hash population + S1 macOS unzip; P1 batch RAM++ (ONNX re-export, Python/HF); CUDA-bind 3–5× verify on the RTX 2060; P19/P20/P21 quality tuning; macOS parity EG1–EG5 (RAM++ port, FaceAlign wiring, content-hash rebind, SFace contract cleanup, doc-text/BGE); Windows UI parity UG1–UG5 (Deep Analyze status card, RAM-fit gating, Settings); P12/P13 ANN search index.

## 2026-05-31 (later) — OpenVINO pack assembled + hosted on HF (merged, CI-green)

The B3 OpenVINO handoff is DONE. Assembled `ort-openvino-win-x64-1.22.0.zip` verbatim from the
official PyPI wheels `onnxruntime-openvino==1.22.0` + `openvino==2025.1.0` (ORT 1.22 + OpenVINO
provider + the matched OV 2025.1 runtime DLLs + a `plugins.xml` + bundled MIT/Apache-2.0 license
texts), uploaded to `huggingface.co/Web-World-Wide/OpenVINO` (model card documents provenance +
license). `registry.rs` `ort_openvino_x64` now points at the real repo (was the
`fileid-ort-openvino` placeholder), ~40 MB download. Verified the hosted zip round-trips and
`onnxruntime.dll` is a valid PE @ ProductVersion 1.22.0 with the OpenVINO provider + Intel GPU
plugin present. Commercial-clean (MIT + Apache-2.0; no proprietary bits). Merged to main
(`4d201bd`), both Windows workflows green. **Only remaining OpenVINO gap: bind + perf verification
on a real Intel GPU** (none in the dev env) — safe regardless via ep_guard.

## 2026-05-31 — All-vendor HW acceleration auto-install + vLLM decision (branch `windows-allvendor-accel`)

Builds on the merged CUDA pack. Headless-verified (engine clippy+tests; app build+format+tests). On-branch.

- **vLLM vs llama.cpp — researched, KEEP llama.cpp.** vLLM is a server throughput engine (pre-allocates ~90% VRAM, NVIDIA/Linux-first, no Metal); FileID is single-user on-device on consumer GPUs (6 GB 2060) across Windows+macOS — llama.cpp's exact lane. No backend change. Full rationale + sources in DECISIONS.
- **B1 — EP crash-safety gate (`models/ep_guard.rs`), the linchpin.** Arms a `packs/.ep_attempt` breadcrumb around the first ORT session bind (scan.rs), disarms on success; a stale breadcrumb at next startup (main.rs `resolve_poison_at_startup`) → the bind crashed → persistent `.ep_disabled`, fall back to DirectML until re-enable (Verify install / pack reinstall / override). `detect()` treats a disabled EP as absent. Bounds auto-enable risk to one crash → auto-revert.
- **B2 — CUDA auto-install on NVIDIA.** `CudaAutoInstaller.TryInstallOrtCudaPack` now auto-fetches cuDNN + `ort_cuda_x64` (gated by the now-wired `DisableAutoInstallCudnn`), independent of the llama-cuda sentinel. Stale `CudnnAutoInstaller` comment fixed.
- **B3 — OpenVINO framework (Intel), Apache-2.0.** `ort_openvino_x64` registry entry (HF `Web-World-Wide/fileid-ort-openvino`); `ORT_DYLIB_PATH` pin generalized to the detected vendor's pack via `runtime::active_pack_dir` (NVIDIA→cuda, Intel→openvino); `CudaAutoInstaller` Intel branch + `DisableAutoInstallOpenVino`; Accelerator sentinel/routing/size wired. **HANDOFF:** assemble + upload the OpenVINO ORT 1.22.0 artifact, then verify on Intel HW — until then the auto-install 404s gracefully and Intel stays on DirectML (B1-safe).
- **B4 — QNN/Snapdragon: no hosted pack (proprietary SDK).** DirectML baseline; QNN used only if the device provides it. Settings copy updated.
- **Still pending your RTX 2060:** confirm CUDA auto-installs + binds (`ExecutionProvider=="cuda"`, 3-5x), and that a forced bad bind reverts to DirectML via B1 instead of crash-looping.

## 2026-05-30 (later 5) — Crash + grid arrow keys + tag noise + CUDA pack (branch `windows-scan-fixes`)

Four user-reported issues from a real ~2h scan of a 24k+ library on `G:\TrueNAS`. All
headless-verified (engine clippy+232 tests; app build+format+102 tests). On-branch, not yet merged.

- **>1h crash — DIAGNOSED + MITIGATED.** Engine was innocent (`engine.jsonl`: clean shutdown
  after the app closed the pipe). The APP died by **native fast-fail** (`last-session.txt`
  clean_exit=false, ran 22:58→01:00 ≈ 2h; nothing logged despite full UnhandledException/AppDomain
  handlers). Died on the UI thread mid-burst extracting `.mp3` album art via the **in-process shell
  IThumbnailProvider** — shell providers run in-proc, so a flaky audio art handler fast-faults the
  whole app. Fix: `ThumbnailService` skips the shell provider for audio exts (after the L2 disk read,
  so cached covers still show). `build/enable-crash-dumps.ps1` arms WER full-dump capture for the
  next repro to confirm. Diverges from macOS (QLThumbnailGenerator is out-of-process).
- **Arrow keys — IMPLEMENTED.** The Library grid is an `ItemsRepeater` (no built-in keyboard nav;
  9dd7785 only fixed the preview sheet). Added a focus cursor over `ViewModel.Items`: arrows (±1 / ±row),
  Home/End, PageUp/Down, Shift+arrows extend, Enter opens preview, Space toggles select — wired on
  `GridScroller` tunneling PreviewKeyDown (handledEventsToo) so the ScrollViewer can't eat arrows first.
- **Tag accuracy — DIAGNOSED + duration noise removed.** `tag_report.py` on the real 32,899-file DB:
  RAM++ content tags are solid (child 0.95, cake 0.97, birthday cake 0.985). Noise was score-0.000
  enrichment. Removed audio/video **duration** tags (`3 sec`/`1 min` — metadata, not content). `iPhone`
  (camera) + `Year_*` KEPT per user (useful filter facets). Weak generics (huddle 0.70, floor 0.795)
  left for optional on-hardware floor tuning.
- **Perf 3-5x — ROOT-CAUSED + CUDA pack built (NOT yet on-hardware verified).** Real [STATS]:
  ~1,273 ms/file (~5 files/s); engine log: "NVIDIA … CUDA pack not installed; using DirectML
  (~3-5x slower)". Cause: pyke ort's binaries ship base onnxruntime.dll + providers_shared but NOT
  `onnxruntime_providers_cuda.dll`, so the EP chain falls through to DirectML. Built the **CUDA
  Performance Pack**: registry `ort_cuda_x64` = Microsoft's onnxruntime-win-x64-gpu-**1.22.0** zip
  (MIT, github.com, version matched to the shipped onnxruntime.dll), `ORT_DYLIB_PATH` pinned to the
  pack's matched runtime (inert until installed), provider-specific detection, Accelerator slot +
  Settings install the provider+cuDNN. cudart/cublas already present (llama.cpp-cuda pack); cuDNN
  auto-installs. **The RTX 2060 must confirm the EP binds + the 3-5x — see NEXT.md.** All-vendor:
  AMD/Intel/Snapdragon keep DirectML (production path); OpenVINO/QNN packs follow the same pattern.

## 2026-05-30 (later 4) — Processing-stat flicker + preview arrow/Space keys (Windows runtime bugs)

Three bugs the user hit in the running WinUI app:

- **Tagged / Memory / ETA erratic during a scan — FIXED.** The earlier "later 2" fix
  clamped only the phase *label*; the *stats* still flickered. Root cause: the engine
  emits `ScanProgress` from TWO concurrent sources during the discovery↔tagging pipeline
  overlap — the discovery ticker (`scan_session.rs:240`: processed=0, eta=None, fps=0,
  its own RSS read) and the tagging emitter (`:400`: live processed/eta/fps). `EngineClient.Apply`
  replaced `LastProgress` wholesale on each, so the sidebar bounced N→0→N / real→"computing"→real
  / two RSS readings. Fix: gate the WHOLE `ProgressEvent` on the monotonic phase rank —
  drop any event whose phase is below the latch, so `LastProgress` only holds one phase's
  stats at a time. Tagging events carry the LIVE `discovered` count (`scan_session.rs:404`),
  so "Discovered" keeps climbing through the overlap.
- **Arrow keys dead on the preview sheet — FIXED.** The sheet is hosted in a `ContentDialog`,
  which owns keyboard focus once shown, so the sheet's own `PreviewKeyDown` never fired.
  Fix: the host wires the handler on the DIALOG via `AddHandler(PreviewKeyDownEvent, …,
  handledEventsToo:true)` — tunneling reaches the dialog (ancestor of the focused element)
  before focus-nav or a focused button can eat the key.
- **Space starts/pauses video+audio — ADDED.** Files load paused (`AutoPlay=False`); Space
  now toggles `PreviewMedia.MediaPlayer` play/pause via the same handler (guarded so typing
  in the tag box still types a space).
- **macOS lockstep: nothing to port — verified, not assumed.** The macOS engine has exactly
  ONE `ScanProgress` construction site (`FileIDEngineMain.swift:606 emitProgress()`) built
  from a single `cur` session snapshot, so the Windows dual-emitter race structurally can't
  occur there. The arrow/Space fixes are WinUI-`ContentDialog`-focus-specific (SwiftUI has no
  analog). All three fixes are legitimately Windows-only.
- **Verified headless:** `dotnet build` x64 0/0, `dotnet format --verify-no-changes` 0,
  IpcSchema 34/34, App.Tests 102/102. (Live-GUI confirmation — flicker gone, keys live — is
  the user's to eyeball; the headless engine path can't drive the renderer.)

## 2026-05-30 (later 3) — On-hardware verify + macOS lockstep + RAM++ lock-in + consolidate to main (CI GREEN)

**Final: all three GitHub CI workflows green on `main`@784cc7b** — Windows engine ✓,
Windows app (.NET) ✓, macOS app ✓. The consolidation merge first tripped two real
failures, both fixed forward: (1) macOS `FaceAlign.swift` had a latent closure-arity bug
(a `(Float,Float,Float)->Float` closure called on a tuple — Swift dropped tuple-splat
years ago; never compiled, only surfaced when macOS CI built the lockstep branch for the
first time) → closure now takes the tuple; (2) `CleanupViewModel.cs` was written UTF-8
*without* BOM, failing the `dotnet format --verify-no-changes` CHARSET gate (my headless
gate ran build+test but not format) → re-encoded with BOM, format gate now passes locally
+ in CI. Lesson recorded: add `dotnet format` to the headless gate; macOS Swift only gets
real verification from macOS CI, so merge-then-watch is the loop.


Closed out the scan/cleanup batch: on-hardware test on the RTX 2060, ported the safe fixes to
macOS, tuned RAM++ to "locked in," and consolidated all work onto `main` (branches removed).

- **On-hardware (RTX 2060, 100-photo sample from `G:\TrueNAS\Users`, seed 42).** Built via
  `sample_corpus.ps1`; scanned with the release engine; the test **backed up and restored the
  user's 24,305-file working library** around the run (RESTORE_OK + independently re-confirmed
  24305 rows / 167.5 MB). Results: 100/100 tagged, 0 failed, 974 tags; **`content_hash` set on
  100/100** (Cleanup exact-dupes path is live); **restructure planner SQL ran with no
  DISTINCT error** (D1 verified on real data); tag set **clean — no "catch", no animal
  misclassification**, high-confidence content tags (boy 0.94, child 0.94, basketball 0.97).
- **RAM++ locked in.** The floor raise (0.5→0.62) cut weak tags; the remaining "too generic"
  offenders on the sample were posture/clothing fillers (stand 47×, pose 20×, wear, lay, sit),
  so those + `catch` are now in the built-in `SUPPRESSED_TAGS` (unit-tested, case-insensitive),
  on top of the no-rebuild `ram_plus_suppress.txt` sidecar. `cargo test --lib` green.
- **macOS lockstep (unverified-until-Mac, per apple/CLAUDE.md).** Ported the two mechanical,
  obviously-correct fixes: the identical `GROUP_CONCAT(DISTINCT …)` crash in `Restructure.swift`
  → deduped correlated subquery; Faces-badge removal in `LibraryView.swift` (tile + detail row).
  Consciously NOT ported (documented in DECISIONS): RAM++ tuning (macOS uses Apple Vision, no
  RAM++), Cleanup exact-dupes (macOS engine writes only phash; `content_hash` has no writer +
  BLAKE3 needs a dep), and the phase clamp (macOS `ScanCoordinator` is already one-way).
- **Consolidated to `main`.** Merged `windows-e2e-correctness` (this whole session) and the
  standing `macos-lockstep` branch (commercial-clean SFace/ViT-B/32 swap) into `main`, then
  removed every other branch so only `main` remains. Final headless build green (engine
  clippy+test, app build + both test projects). STATE/NEXT/DECISIONS updated to record the
  on-hardware verify, the macOS lockstep ports, and the consolidation.

## 2026-05-30 (later 2) — Scan/Cleanup UX pass: flicker + RAM++ tags + Faces badge + restructure SQL + exact dupes

Same branch `windows-e2e-correctness`. Second batch of reported Windows issues (Processing
sidebar, tag quality, the gold Faces badge, a DISTINCT crash, Cleanup semantics). All
headless-verified; on-hardware + macOS parity follow-ups remain.

- **A — Processing sidebar flicker — FIXED.** Discovery + tagging `ProgressEvent`s interleave,
  and `EngineClient.Apply` set `Phase` on every one, so the phase label / `PhaseIcon` /
  pipeline dot flipped Discovering<->Tagging several times a second. Added a monotonic
  phase-rank latch (`_shownPhaseRank` + `PhaseRank()`): a ProgressEvent may only ADVANCE the
  shown phase, never regress; `PhaseChangedEvent` / `ScanCompleteEvent` stay authoritative and
  re-sync the latch; reset on StartScan / ClearPhaseAndError / ResetForWipe /
  SetOptimisticScanningPhase. Fixes every consumer with one change.
- **B — RAM++ tag quality — knobs + tuning loop landed (empirical tuning is on-hardware).**
  `models/ram_plus.rs`: new `ram_plus_suppress.txt` sidecar (one tag/line, case-insensitive,
  merged with the built-in const — no rebuild to extend; `#` comments + blanks skipped); added
  `"catch"` to the built-in suppress set; raised the precision floor 0.5->0.62 and made it
  env-overridable (`FILEID_RAMPLUS_PRECISION_FLOOR`, mirrors `FILEID_RAMPLUS_THRESHOLD`). New
  harness: `build/sample_corpus.ps1` (fixed N-photo sample) + `build/tag_report.py` (frequency
  + mean-score histogram + lowest-confidence-accepted list). The "lock in until perfect" loop
  runs against `G:\TrueNAS` (on-hardware).
- **C — gold "Faces" badge removed.** FilePreviewSheet (the pill + its two code-behind refs +
  the "Faces: Detected" metadata row) and the LibraryView tile face overlay. Text/OCR badge
  kept. Diverges from macOS (still shows it) -> macOS follow-up (DECISIONS/NEXT).
- **D1 — restructure "DISTINCT aggregates must have exactly one argument" crash — FIXED.**
  `commands/restructure.rs` used `GROUP_CONCAT(DISTINCT p.name, char(31))`, which SQLite rejects
  at run (separator arg illegal under DISTINCT) -> the Restructure planner threw "Couldn't read
  files table" (a GLOBAL toast, so it read like a Cleanup error). Replaced with a deduped+ordered
  correlated subquery, extracted to a `PLAN_FILES_SQL` const + a unit test that prepares AND runs
  it (the old form prepared but failed at run).
- **D3/D2 — Cleanup = 1:1 bit-identical + previews — FIXED.** `CleanupViewModel` grouped by
  `phash` with Hamming<=4 fuzzy clustering (perceptual near-dupes, not byte-identical; empty
  groups -> nothing to preview). Switched to exact `content_hash` (BLAKE3/composite BLOB, hex)
  + `size_bytes` grouping, O(n) dictionary, dropped the union-find. `DuplicateGroup.PerceptualHash`
  -> `ContentHash`; CleanupView.xaml `Tag` + refresh tooltip updated. Real byte-dupes now populate
  groups, so the existing `ThumbnailService` previews render. Diverges from macOS (phash) ->
  macOS follow-up. Caveat: `content_hash` is full BLAKE3 only <=16 MB (else head+tail+size
  composite) — equality + matching size is "virtually certain identical"; a true byte-compare on
  collision is a possible future hardening.
- **Verified headless:** engine `cargo clippy --all-targets -- -D warnings` exit 0, `cargo test
  --lib` 232/232 (incl. new restructure-SQL + suppress-sidecar tests); app `dotnet build` x64
  GREEN (0 warn / 0 err), FileID.IpcSchema.Tests 34/34, FileID.App.Tests 102/102. On-hardware
  (flicker hold-steady, RAM++ tuning to clean tags, Cleanup byte-dupe groups + thumbnails,
  Restructure tab no-toast) still to run on the RTX 2060 / `G:\TrueNAS`.

## 2026-05-30 — Windows end-to-end correctness pass (P1–P5 landed; UI polish + on-hardware remain)

Branch `windows-e2e-correctness`. Fixing the reported Windows issues: `ram_plus`
startup toast, wrong download modal, out-of-date Deep Analyze, "Wipe partially
failed", Settings cleanup.

- **P1 — `ram_plus` "not registered" toast — FIXED (committed).** Root cause: a
  STALE `FileIDEngine.exe` (running engine predates commit 674da1d which added the
  ram_plus registry arm); the current app sends prewarm("ram_plus") and the old
  engine returns Unknown. Code: prewarm.rs emits user-facing text + a distinct
  `models_dir_unavailable` kind; ModelInstallerService routes `unknown_model` /
  `models_dir_unavailable` to the install slot as "engine out of date — reinstall/
  rebuild". The LIVE toast clears only after a clean engine rebuild
  (build-all.ps1 -Clean -Run). Leaner guard than a build-stamp handshake (DECISIONS).
- **P4 — "Wipe partially failed" DB lock — FIXED (committed).** Cross-process race:
  app deleted fileid.sqlite right after engine exit (3x200ms retry too short). Fix:
  new `wipeLibrary` IPC — engine (sole DB owner) truncates all tables in-process via
  db::wipe_all (sqlite_master-driven, FTS5-safe, preserves grdb_migrations) + clears
  face_crops/thumbs + WAL checkpoint, replies `libraryWiped`; no file deletion.
  SidebarFolderHeader prefers it + auto-rescans; legacy delete path kept as fallback
  with exponential backoff. Schema + Rust ipc/mod.rs + C# DTOs/converters updated.
- **P2 — wrong download modal — FIXED (committed).** WelcomeSheet showed the old
  non-commercial models (ArcFace MobileFace/~13MB/InsightFace, MobileCLIP-S2) and
  had NO RAM++ row (onboarding could never reach AllInstalled, which gates on
  RamPlus; RAM++ downloaded invisibly). Now Face="YuNet + SFace" (Apache-2.0),
  CLIP="ViT-B/32", + new RAM++ row bound to ModelInstallerService.RamPlus; sizes
  bound to the slots.
- **P3 — Deep Analyze naming gate — FIXED (committed).** The gate hard-disabled
  "Analyze All" whenever any face cluster was unnamed; now advisory (macOS two-path):
  the banner suggests naming for sharper captions, but the user can analyze now and
  name later. Optional deferred polish (NEXT): status card with per-model
  not-yet-analyzed counts + ETA, RAM-fit badge, "Smart names -> Review and apply" card.
- **P5 — Settings model cards — FIXED (committed).** Same stale strings as the welcome
  modal: "ArcFace + SCRFD / ~120 MB" -> "Face models (YuNet + SFace) / ~39 MB";
  "MobileCLIP-S2 / ~210 MB" -> "CLIP ViT-B/32 / ~220 MB"; + new RAM++ card bound to
  Svc.RamPlus (Tag="ram_plus" routed through SlotFor). Settings already had logs
  access, recent scans, engine info, performance/NVIDIA, storage, and About — a full
  macOS-style Advanced-disclosure reorg was scoped out as high-risk cosmetic churn
  for this correctness pass (NEXT).
- **Verified headless:** engine `cargo check` + `cargo clippy --all-targets -D
  warnings` + `cargo test` GREEN; app `dotnet build` (x64) GREEN; FileID.IpcSchema.Tests
  34/34 (incl. new WipeLibraryIpcTests for the wipeLibrary/libraryWiped round-trip);
  FileID.App.Tests 102/102. All on branch `windows-e2e-correctness`, working tree clean.

## 2026-05-30 (later) — Butler restructure built (P1–P4) + macOS mirror + docs rewrite + condense

On `butler-overhaul` (off the merged commercial-clean `main`). Implements the butler
redesign from [`RESTRUCTURE.md`](RESTRUCTURE.md) end-to-end and rewrites the dev/docs surface.

- **Butler engine (Windows; verified: clippy `-D` + 230 tests).** `pipeline/restructure_semantic.rs`
  (P1): CLIP+tags+time fusion → density cluster (reuses `identity_clustering`) →
  learn-your-style folder prototypes → proposed moves, wired into `commands/restructure.rs`
  with a rule-cascade fallback. **P2:** c-TF-IDF distinctive-term group naming (live
  local-VLM naming deferred to a background pass — a per-call llama subprocess is too slow
  for an interactive plan). **P3:** per-move confidence bands (auto/review/ask) from
  folder-match strength + top-1−top-2 margin + cohesion, plus a plain-language reason;
  surfaced over IPC + a "What to apply" tier strip (selective apply that holds "ask" back) +
  a drill-down confidence pill + reason. **P4:** Sankey gets the Okabe-Ito CVD-safe palette +
  an "Other" long-tail node (no silent drop).
- **macOS mirror — engine port CI-verified; app-side UI pending.** `RestructureSemantic.swift`
  ports the engine faithfully (reuses `IdentityClustering`); `proposeAll` runs it + stamps
  confidence/reason; IPC `RestructureMove` gains confidence/reason. The macOS CI
  (`swift build --product FileIDEngine/FileID` + `swift test`) compiled the port and passed the
  new parity tests. The app-side UI wiring (reason display, confidence→Keep/Tidy/Reorganize
  mapping, Okabe-Ito Sankey) remains — documented in `platforms/apple/MACOS_BUTLER_NOTES.md`.
- **Docs rewritten from scratch** against verified source: all three `CLAUDE.md` +
  SHIP/PRIVACY/SECURITY/CONTRIBUTING/TESTING/COVERAGE/SYMBOLS/VISUAL-LANGUAGE/BUGS. Honest
  findings surfaced: model-download SHA256 is wired but inert (every `registry.rs` entry is
  `sha256: None`) — now the top open hardening item; the old "Phase 8 coverage gate" was fictional.
- **Condense pass** (engine, behavior-preserving): match-arm merges, if/else→match,
  loop→iterator, push-loop→`extend`.
- **Verified**: clippy `-D warnings`, 230 engine tests, `dotnet build`/`test` (133), `dotnet
  format` (headless), **and all three GitHub workflows green on `main`** — Windows engine,
  Windows app, and macOS (which compiled the Swift port + ran the parity tests). **Not yet**
  verified on-hardware (butler plan quality on `G:\TrueNAS`); the macOS *app-side UI* wiring is
  the remaining Swift work.

## 2026-05-30 — Accuracy tightening + UI fixes + docs refresh + butler-restructure research/design

On `polish-docs-ui-tests` (off the merged commercial-clean `main`).

- **Accuracy (precision bias).** RAM++ `max_tags` 12→8 + a 0.5 precision floor under
  the per-class thresholds — validated on `G:\TrueNAS` (345→243 tags on 27 photos,
  cleaner, still accurate). Deep Analyze CAPTION/RENAME prompts sharpened for
  specificity (decoding already greedy). RAM++ generic-tag suppress-list
  ("face"/"image"/"photo"/…) in the engine + a read-side filter in `ReadStore`
  (legacy DBs need no re-scan).
- **UI.** Root-caused the spurious "faces" chip to RAM++'s 4585-vocab (not C#) and
  fixed it. Sidebar toggle is correct end-to-end on current main (V16.29 fix present +
  wired); added a null-guard for the startup/teardown race. Preview path diagnosed
  sound + bounded (the one full-file-read fallback documented, not blindly rewritten).
- **Docs.** README, `platforms/windows/CLAUDE.md`, `ARCHITECTURE.md` refreshed for the
  commercial-clean stack (RAM++ / ViT-B/32 / YuNet+SFace / Qwen-7B; v1–v12; Apache-2.0).
- **Cleanup + tests.** Removed the unused `DotProductScalar`; +7 engine tests (RAM++
  suppress, registry URL/alias/sentinel invariants, SFace normalize). clippy `-D
  warnings` + 224 engine tests + app tests green; dotnet format clean.
- **Butler restructure.** 5-angle cited deep-research synthesized into
  [`RESTRUCTURE.md`](RESTRUCTURE.md) — cluster-then-name, learn-your-style folder
  prototypes (Dropbox Smart Move pattern), 3-tier confidence, augmented Sankey. 4-phase
  build plan in `NEXT.md`; **P1 (semantic + style engine) is the next build.**
- **Deferred (documented, own pass):** the `Scrfd` reference removal (tested/silenced),
  a comprehensive comment-condense pass, the butler build (P1–P4), and the macOS mirror
  of the faces-tag fix + accuracy tuning.

## 2026-05-29 — Commercial-clean (Apache-2.0) model stack + RAM++ primary tagger (Windows; on-hardware verified)

Branch `windows-ramplus-adopt` (off `main`/V16.29). Adopts **RAM++** as the primary in-scan
tagger and replaces every non-commercial weight with an Apache/MIT one, so the app ships
license-clean under a new root **Apache-2.0 `LICENSE`**. See DECISIONS 2026-05-29 for the why.

**Engine (Rust)** — 6 commits:
- **RAM++** (`models/ram_plus.rs`): Swin-L @384, 4585-tag ONNX (fp16, self-hosted
  `Web-World-Wide/ram-plus-onnx`), per-class thresholds, `FILEID_RAMPLUS_THRESHOLD` override.
  Primary tagger in `pipeline/tagging.rs`; CLIP scene tags gated to fallback. VRAM pool budget
  1500→2000 MB.
- **Faces** (`models/{yunet,sface,face_align}.rs`): YuNet (MIT) detect + SFace (Apache, **128-d**)
  embed + 5-pt similarity alignment to the 112×112 template. `arcface.rs` removed; `scrfd.rs`
  kept as reference. v12 migration wipes face tables. Cluster bands calibrated on-hardware
  (pass1 0.66 / pass3_min_mean 0.60, set in the measured gap between genuine clusters ~0.85+ and
  chained blobs ~0.50) — largest cluster on a 1475-face set cut 90%→7%, known single identity (27
  studio portraits) stays one cluster at mean cohesion 0.93.
- **CLIP** → OpenAI ViT-B/32 (MIT), 512-d (schema unchanged); scene-embedding matrix regenerated.
- **VLM**: Qwen-3B (research-only) dropped → Qwen-7B (Apache) recommended + Mistral-Small-3.2.
- `registry.rs` arms repointed (ids/sentinels kept as stable keys → no install/gate churn).

**App (C#)**: AppSettings v5 migration (default 7B, allowed-VLM allowlist), RAM++ installer
slot, "Face models (YuNet + SFace)" label, display sizes. `dotnet build`/`test`/`format` clean.

**Verify**: clippy `-D warnings` clean; **217 engine tests + app tests green**. **On hardware
(RTX 2060, DirectML EP) against `G:\TrueNAS`** via the new `build/iterate.ps1` + `scan_assertions.py`
harness: faces detect+embed (128-d/512-byte prints), single-person (27/27→1) and multi-person
(11→4, recurring subject grouped) clustering correct, RAM++ tags specific + accurate, HEIC
decodes + tags, all models bind the GPU. Bounded stability soak (2000 files) run.

**Open**: macOS lockstep (WS-MAC, Swift not yet written); rename-heal collapses coexisting
exact-duplicate files (pre-existing, see NEXT.md); throughput re-baseline (DirectML ~6–7 files/s;
CUDA Pack = 3–5× path); SFace cluster-band calibration on labeled faces.

## 2026-05-27 — V16.29 SmolVLM removal, tag-quality diagnostic + threshold + audio duration, sidebar + Deep Analyze fixes

Targeted response to a user-reported triple: (1) tag chips on images/videos/audio "still
suck" — only the year shows; (2) "remove all SmolVLM stuff"; (3) navbar toggle doesn't
collapse + Deep Analyze tab doesn't show downloaded models.

**Engine (Rust)**:
- **SmolVLM dropped**: `VlmModelKind::SmolVlm` enum arm gone in `pipeline/deep_analyze.rs`;
  registry arm in `models/registry.rs` removed; `model_kinds_have_unique_ids` test updated to
  the three remaining kinds (Qwen 3B / 7B, Gemma 3 4B); `size_estimates_increase_with_capability`
  rewritten to compare without SmolVLM's tier. CLIP scene tags become the canonical auto-tagger
  (the comment in `scene_vocab.rs` that called CLIP a "placeholder" is now factually accurate;
  the const docstrings updated to reflect that).
- **Tag-quality diagnostic** (`pipeline/tagging.rs:1244-1290`): `[TAGGING] scene_summary` info
  line per image/video with `scene_emit_count` + `max_score`, and a separate `scene_skipped`
  line when either the labeler or embedding is missing. Gives the user a way to grep the log
  and diagnose why their image cards came back year-only.
- **CLIP scene threshold tuned** (`scene_vocab.rs:128`): `SCENE_COSINE_THRESHOLD` 0.18 → 0.15.
  History on this lever in the file: 0.24 filtered everything → 0.18 showed some chips →
  0.15 biases harder toward recall now that scene tags are the *canonical* auto-tagger.
- **Audio duration chip** (`pipeline/audio_meta.rs`): symphonia exposes `n_frames` +
  `sample_rate` on the default track; emit a "12 min" / "1 h 05 min" / "30 sec" chip even when
  there's no ID3 / Vorbis metadata. Voice memos (`Evernote 20130505 211937.wav` and the like)
  now have a useful chip beyond the year fallback.

**Windows app (C#)**:
- **SmolVLM removed end-to-end**: `ModelInstallerService.Vlm` slot deleted (single VLM concept
  now — `DeepVlm`); `VlmSentinelIds` deleted; `UpdateVlmRecommendation` deleted; `_vlmModelKind`
  field deleted; switch arms in `SlotFor` + `SlotForErrorPath` cleaned. CudaAutoInstaller drops
  the SmolVLM-gated CUDA-defer; downloads run when NVIDIA + engine ready (the 8-concurrent HTTP
  semaphore in the downloader handles contention). EngineClient's post-scan VLM auto-advance
  chain (`AutoTriggerDeepAnalyzeAsync`, `WireVlmInstallWatch`, `OnVlmSlotStatusChanged`,
  `SmolVlmWeightsPresent`) removed — CLIP scene tags are emitted inline during the scan, so no
  separate background tagging pass is needed.
- **DeepAnalyzeView**: SmolVLM card → Gemma 3 4B card (third slot was previously dead UI for
  users who installed Gemma; the model-kind sentinel was tracked but no card existed). All
  card subscriptions + tap routing switched to the `DeepVlm` slot (which already tracked
  Qwen / Gemma installs).
- **WelcomeSheet**: SmolVLM-tagger row removed; the 4-row layout is now CLIP · ArcFace ·
  Qwen Deep Analyze · GPU pack. CLIP comment updated to acknowledge it powers both semantic
  search AND scan-time scene tags.
- **AppSettings v3 → v4**: `DisableAutoInstallSmolVlm` property dropped; `AutoChainDeepAnalyze`
  property dropped (post-scan VLM auto-chain is gone). `AllowedVlmKinds` no longer contains
  `"smolvlm"`. Schema migration v3 → v4 flips any leftover `SelectedVlmModelKind = "smolvlm"`
  to `qwen2_5_vl_3b` with a log line. Tests in `AppSettingsTests` updated (schema 3 → 4, the
  `DisableAutoInstallSmolVlm` assertion removed).
- **Settings view**: "Tag automatically with AI after scans" toggle removed (the underlying
  AutoChainDeepAnalyze setting is gone). Sentinel-based VLM-installed migration switched to
  DeepVlm slot + drops smolvlm from the sentinel-id list.
- **Sidebar collapse fix** (`MainWindow.xaml.cs::ApplySidebarVisibility`): `SidebarColumn`
  XAML defines `MinWidth="240" MaxWidth="320"`; setting `Width = 0` to collapse was being
  silently clamped to 240px by MinWidth. Now clear `MinWidth = 0` BEFORE `Width = 0` on
  collapse, and restore `MinWidth = 240` BEFORE `Width = 260` on expand.

**macOS app**:
- `AIModelKind.smolvlm` enum case dropped from `apple/shared/.../AIModels.swift`; switch arms
  exhaustiveness preserved everywhere; `safeDefaultFor(ramGB:)` fallback now Qwen2.5-VL 3B.
  Engine-side `DeepAnalyze.swift::vlmConfig` + `gpuCacheBudgetMB` arms removed. Package.swift
  comment + CLAUDE.md model table + `wipe_local_state.sh` doc updated.

**Docs**:
- Current-state docs (ARCHITECTURE.md, MODELS.md, README.md, both CLAUDE.md, PHASES.md) lose
  SmolVLM from the model lineup tables and prose.
- Historical entries in DECISIONS.md, NEXT.md, STATE.md left intact — they document the V16.X
  architecture as it was at the time, per the append-only convention.

### Build/test (local, in-agent)
- `cargo clippy --all-targets -- -D warnings` clean.
- `cargo test --lib` → **212 passed, 0 failed**.
- `dotnet build` → 0 warnings, 0 errors.
- `dotnet format FileID.sln --verify-no-changes` → clean (pre-push gate per V16.28 memory).
- `dotnet test FileID.App.Tests` → **101 passed, 0 failed** (V16.28 was 102; -1 for the
  SmolVLM InlineData entry in WelcomeSheetModelSizeTests).
- `dotnet test FileID.IpcSchema.Tests` → **31 passed, 0 failed**.

### On-hardware verify (gated on user)
- Rescan a folder of mixed kinds. Grep engine log for `[TAGGING] scene_summary` — every image
  should have `scene_emit_count >= 1` (with threshold 0.15 most photos clear it). Cards should
  show scene chips, not just year. If you still see year-only, check `scene_skipped` lines —
  they'll tell us whether the embedding or labeler is missing.
- Audio cards should show a duration chip (`12 min`, `1 h 05 min`) even on voice memos.
- Click the title-bar hamburger — the sidebar should collapse all the way to zero width.
- Deep Analyze tab now shows three cards: Qwen 3B (recommended), Qwen 7B, Gemma 3 4B. Install
  any of them; the card should flip to "Installed" once the download lands.

## 2026-05-26 — V16.28 hardening pass: OCR overflow, thumbnail-cache LRU, bulk-select batching, tile hover (Windows)

Targeted security/perf/parity pass on top of V16.27. No new features; the goal was to land concrete
fixes for issues surfaced by a code audit while pushing back on the audit items that turned out to
be wrong (`restructure_apply.rs` "unwraps" are test-only; `platform.rs:389` already uses
`unwrap_or`; `LibraryView.swift:506` is the kind-filter chip animation, not the tab switcher —
tab crossfade already matches at 0.22s).

**Engine (Rust)**:
- **OCR dimension overflow defense** (`engine/src/shell/ocr.rs`): `recognize` now caps each side
  at 16384 before any multiplication, so `width * height * 4` cannot overflow u32 and
  `SoftwareBitmap::CreateCopyFromBuffer`'s i32 dim parameters stay in range. Added 3 unit tests
  (zero dim, oversize dim, short buffer); all early-bail before any Windows API call.
- **Keyword extractor tidy** (`engine/src/util/keywords.rs:44`): replaced
  `u32::try_from(phrase.len()).unwrap_or(u32::MAX)` with `phrase.len() as u32`. Phrase length is
  bounded by the doc-extract 16 MB cap upstream; the saturating-cast defense was dead code.
- **OCR public-API comment** (`engine/src/shell/ocr.rs:13-25`): `OcrResult.lines` /
  `OcrResult.locale` / `OcrLine` are populated but not yet consumed. Replaced bare
  `#[allow(dead_code)]` with a one-line comment naming the future consumer (per-line OCR overlay)
  so the next maintainer knows why the surface is intentionally fat.

**Windows App (C#)**:
- **ThumbnailDiskCache: in-memory LRU index** (`FileID.App/Services/ThumbnailDiskCache.cs`): the
  previous sweep walked `EnumerateFiles("*.bin", SearchOption.AllDirectories)` on every cap trip
  — O(N) disk IO on libraries with 10K+ cached thumbnails. Replaced with a
  `ConcurrentDictionary<string, CacheEntry>` index seeded once at startup by `Prime()`. Reads
  touch `LastAccessTicks` in memory (no more `SetLastAccessTimeUtc` syscall per cache hit);
  writes update the index and recompute `_cachedBytes` by delta. On cap exceed, sort the
  in-memory index by ticks and delete oldest until under headroom — zero filesystem walks after
  startup. Eviction policy is factored into a pure `SelectEvictions(...)` helper covered by 4
  unit tests in `Tests/FileID.App.Tests/ThumbnailDiskCacheTests.cs`.
- **LibraryViewModel: bulk-selection batching** (`FileID.App/ViewModels/LibraryViewModel.cs` +
  `Views/Library/LibraryView.xaml.cs`): `OnTilePropertyChanged` was firing two PropertyChanged
  events + a `SelectionRegistry` republish on every per-tile `IsSelected` toggle. Ctrl+A on 10K
  tiles burned 20K notifications and 10K `_selected.ToList()` allocations (`SelectedItems`
  getter). New `BulkSelectionScope()` IDisposable wraps the three bulk-mutation sites in
  `LibraryView.xaml.cs` (Ctrl+A / `OnSelectAllClicked`, shift-click range select, plain-click
  clear-all). Per-tile handler still updates `_selected` but defers notifications under the
  scope; on dispose, fires one batch. `SelectedItems` now caches the list snapshot and
  invalidates on real change. `ClearSelection()` rewired through the same scope.
- **Tile hover stroke animation** (`Views/Library/LibraryView.xaml` + `.xaml.cs`): macOS tiles
  ramp their white stroke 0.08 → 0.18 opacity over `easeOut(0.18s)` alongside the existing
  scale (LibraryView.swift:676-680). Windows tiles were animating scale only. Replaced the
  Grid's themed `BorderBrush` with an inline `SolidColorBrush` per tile (so each instance owns
  an animatable opacity), and added `ApplyTileStrokeOpacity` — a `Storyboard` + `DoubleAnimation`
  with `CubicEase EaseOut` that runs alongside the scale spring. Shadow opacity animation
  (0.18 → 0.45, blur 5 → 14) is deferred since it needs per-tile `Composition.DropShadow`
  plumbing with cleanup on tile recycle.
- **ReadStore.cs: pre-existing Span-in-async fix** (`FileID.App/Services/ReadStore.cs:303`): the
  V16.27 in-flight work had introduced `MemoryMarshal.Cast<byte, float>` inside an `async`
  method, which is a C# 13 preview feature unsupported under .NET 8's stable language version
  (CS8652). Extracted the cast into a sync `BlobToFloats(byte[]) -> float[]` helper at the
  same level as `DotProduct`. Pre-existing blocker, not a regression from this session — the
  V16.27 build was broken on disk until this fix.

**ReadStore search query audit** (B3, audit-only): `SearchAsync` at `ReadStore.cs:144-166`
OR-joins six branches. The `ocr_fts` / `doc_fts` MATCH branches are fast (FTS5-backed). The four
`LIKE '%x%'` branches (`f.path_text`, `f.vlm_proposed_name`, `f.vlm_description`, `tags.tag`,
`persons.name/first_name/last_name`) are non-sargable — any one of them forces SQLite into a
files-table full scan, and indexes won't help leading-wildcard LIKE. The real fix is a migration
v8 that extends `doc_fts` (or adds a new `text_fts`) covering `path_text`,
`vlm_proposed_name`/`description`, `tag`, and `person_name` so the query becomes MATCH-only. Out
of scope this session — needs the user's real library to validate the migration. Surfaced as a
NEXT.md follow-up.

**Comment surgery** (D2, narrow): cleaned the LibraryViewModel header (was mangled with a stray
"The shape is the same:" run-on), trimmed the redundant "detach listeners" prose in `Dispose`,
and compressed the per-tile-PropertyChanged-forwarding comment to keep just the WHY (the "VM's
SelectedCount stayed silently stale" bug rationale). Other V16.27 files (`tagging.rs`,
`doc_extract.rs`, `audio_meta.rs`, `ReadStore.cs`) were inspected; no slop worth churning over —
the comments there are WHY-style technical notes (cross-references to SwiftUI line numbers,
performance pitfalls, invariant statements) that map cleanly to CLAUDE.md's keep-WHY rule.

### Build/test (local, in-agent)
- `cargo +1.90 check` clean. `cargo +1.90 clippy --all-targets -- -D warnings` clean.
- `cargo +1.90 test --lib` → **212 passed, 0 failed** (V16.27 was 209; +3 OCR overflow tests).
- `dotnet build src/FileID.App/FileID.App.csproj` → 0 warnings, 0 errors.
- `dotnet test Tests/FileID.App.Tests/` → **102 passed, 0 failed** (V16.27 was 98; +4
  `ThumbnailDiskCacheTests.SelectEvictions_*` tests).
- `dotnet test Tests/FileID.IpcSchema.Tests/` → **31 passed, 0 failed**.

### On-hardware verify (gated on user)
Same gates as V16.27 still pending. Additionally:
- Scroll a library with 10K+ thumbnails; the previous 30s "cache sweep" pause should be gone (no
  more directory walk after startup).
- Ctrl+A in a 10K-tile library: selection should land instantly, not over multiple seconds.
- Hover a Library tile: stroke should brighten from a faint 0.08 to a clear 0.18 over 0.18s,
  matching the macOS tile hover affordance.

## 2026-05-26 — V16.27 scan-pipeline single-read finalization + UI parity polish (Windows)

Pipeline I/O consolidation on top of V16.26, paired with two surgical UI-parity fixes the macOS
audit surfaced.

**Engine (Windows, `pipeline/tagging.rs` + `doc_extract.rs` + `audio_meta.rs`)**:
- **EXIF ghost-read fix**: `run_decoder_thread` now seeds `exif_data = Some((None, None, None))`
  on every successful image `read_to_end`, so the worker's `parse_exif_blocking` fallback is
  unreachable for images. Every non-EXIF format (PNG, GIF, screenshots, etc.) skips one wasted
  re-open + re-fail per file. `parse_exif_blocking` deleted as dead code.
- **Doc / PDF / Audio single-read**: extended the image-style pre-read pattern to Doc/Pdf/Audio
  kinds (files ≤ `FULL_HASH_MAX_BYTES` = 16 MB). The decoder thread reads once, hashes from the
  buffer, and threads `Option<&[u8]>` into the kind-specific extractor. `doc_extract::extract`
  and `audio_meta::extract` now accept `bytes: Option<&[u8]>` and dispatch internally:
    - `doc_extract`: zip helpers refactored to generic `<R: Read + Seek>` inner functions that
      take either a `File` or a `Cursor<&[u8]>`; plain-text path uses `String::from_utf8_lossy`
      on the buffer when supplied.
    - `audio_meta`: tiny `BytesMediaSource` adapter wraps `Cursor<Vec<u8>>` with symphonia's
      `MediaSource` trait (declares seekable + byte_len).
  Worker's `content_hash` fallback is unchanged — still fires correctly for video (codec API
  needs a path), unrecognized kinds, and the > 16 MB long-tail.

**Windows UI parity**:
- **ApplyBar hover spring** (`RestructureView.xaml.cs`): wired four `PointerEntered`/`PointerExited`
  handlers on `ApplySymlinkButton` + `ApplyMovesButton` via the existing `SpringEasing.AnimateScale`
  helper, mirroring macOS `RestructureApplyBar.swift:114-117` (response: 0.28, dampingFraction: 0.7,
  scale 1.02 on hover-while-enabled). The XAML comment had promised this; now it matches.
- **TagChip Kind brushes** (`Theme.xaml`): defined `TagChipKindForegroundBrush` (#FFFFFF) and
  `TagChipKindBackgroundBrush` (#808080 @ 0.30) so `TagChip.xaml.cs:74-75` no longer silently
  falls through to hardcoded values. Latent footgun closed.
- **TagChip.FormatTag macOS-parity fix** (`TagChip.xaml.cs:135`): the C# port used
  `ToTitleCase(ToLowerInvariant(...))`, which mangled internal capitals — `iPhone-14` → `Iphone 14`
  vs macOS `LibraryView.swift:646-652` `first.uppercased() + dropFirst()` → `IPhone 14`. Rewrote
  to match the Swift implementation exactly: pre-formatted space-bearing labels pass through, only
  the leading character of the final segment is uppercased, internal model-number casing is
  preserved. Adds an early `Contains(' ')` guard so `"Has TEXT"` stays as-is (previously it would
  have title-cased to `"Has Text"`). Test `FormatTag_MatchesMacParitySpec(iPhone-14, IPhone 14)`
  now passes — was failing on HEAD.

**Repo hygiene**:
- `.gitignore`: stray `onnxruntime.dll` / `onnxruntime_providers_shared.dll` under
  `src/engine/` (fetch-runtime-deps.ps1 sometimes drops them next to the binary for local dev).
- Staged `scene_embeddings_precomputed.rs` (real source — `scene_vocab.rs:35` includes it). The
  include is now wrapped in `mod scene_embeddings { ... } pub use scene_embeddings::SCENE_EMBEDDINGS;`
  with `#[allow(clippy::excessive_precision)]` so the precomputed CLIP rows stay byte-faithful with
  the source notebook without spamming 5 884 lint suggestions.
- `downloader.rs` SHA streaming: heap-allocated the 64 KB chunk buffer (`vec![0u8; 65536]`
  instead of `[0u8; 65536]`) so the async future doesn't balloon to ~67 KB and propagate
  `clippy::large_futures` errors through `prewarm.rs` callers. Pure quality fix; preserves the
  user's in-flight streaming-SHA logic exactly.
- `xml_text_runs` in `doc_extract.rs`: collapsed the nested-`if` into a match guard
  (`Ok(Event::Text(t)) if depth > 0 =>`) to silence the new `clippy::collapsible_match` lint.

### Build/test (local, in-agent)
- `cargo +1.90 check` clean. `cargo +1.90 clippy --all-targets -- -D warnings` clean against
  the full working tree (engine + user's in-flight edits). `cargo +1.90 test --lib` →
  **209 passed, 0 failed** (up from V16.26's 204 — added bytes-vs-path equivalence tests for
  `doc_extract` (txt + docx) and `audio_meta`, plus a sanity test for the new
  `BytesMediaSource` adapter). `dotnet build FileID.sln -c Debug` → 0 errors, 0 warnings.
  `dotnet test Tests/FileID.App.Tests/` → **98 passed, 0 failed** (the
  `FormatTag_MatchesMacParitySpec(iPhone-14, IPhone 14)` regression that was failing on HEAD
  is now green).  `dotnet test Tests/FileID.IpcSchema.Tests/` → **31 passed, 0 failed**.

### On-hardware verify
- Scan a library with PNG + GIF + JPG + docx + mp3 + pdf + a > 16 MB file. JPEGs surface
  camera/GPS in the preview metadata; PNGs scan without crash; docs/audio surface keyword chips
  / artist+album tags; > 16 MB file exercises the composite-hash fallback successfully.
- Restructure tab: hover the gold "Apply as shortcuts" and outlined "Convert to real moves" —
  both spring up to ~1.02× and settle. Disabled state stays at 1.0.
- Library Kind chips render visually identical to before (theme brushes match the previous
  hardcoded hex).

## 2026-05-22 — V16.26 no-self-host policy + hanging-feature sweep + PDF / HNSW / BGE unhang

Hardened-policy pass on top of V16.25: every artifact the engine downloads must already exist on
a public upstream (HuggingFace, ggml-org GitHub releases, NVIDIA developer CDN). No FileID-hosted
files. Plus a sweep that wires three previously-dormant modules.

**Removed (would require self-hosting; legal + sustainability exposure)**:
- **RAM++ integration** — `models::ramplus`, the scan-pipeline block, `ModelStack.ramplus`, the
  registry arm, `shared/scripts/convert_ramplus_onnx.py`, the `MODELS.md` entry. No public RAM++
  ONNX exists — only the official PyTorch `.pth` on `xinyu1205/recognize-anything-plus-model`.
  Image tagging stays on the V16.21 VLM tagger (SmolVLM / Qwen2.5-VL / Gemma 3) exactly as shipped.
- **Performance-Pack registry arms** (`cuda_pack_x64`, `openvino_pack_x64`, `qnn_pack_arm64`)
  plus the `LookupResult::NotYetAvailable` variant + `not_yet_available()` helper they used. The
  engine still picks up the matching execution providers when the user has the SDK DLLs on the
  loader path (system CUDA toolkit via `runtime::system_cuda_toolkit_dir`; user-installed Intel
  OpenVINO redist; Snapdragon's bundled QNN runtime). cuDNN + llama.cpp runtimes remain bundled
  (both publicly redistributable: NVIDIA developer CDN + ggml-org GitHub releases).
- **YAMNet (Phase 5b)** — same hosting blocker as RAM++ (no public general ONNX). Documentation
  removed.

**Unhung (modules previously gated behind `allow(dead_code)` now have real callers)**:
- **HNSW into `face_clustering`** above 5 k faces — turns O(n²) all-pairs cosine into O(log n)
  per query. Uses `instant-distance` (pure-Rust); the brute-force path still wins ≤ 5 k.
- **PDF text extraction** added to `doc_extract` via the gated `pdfium-render` binding (same
  binding `deep_analyze` already uses for rasterization).
- **BGE-small text embeddings** (`models::bge_text`) registered + loaded in `ModelStack` +
  invoked in `process_file_predecoded` for doc text + persisted into `text_embeddings` (new
  migration v11). The pure-Rust WordPiece tokenizer is now live via BGE.

**Tagging promise vs V16.21 — strictly better-or-equal, never worse**:
- Images: same (VLM tagger).
- Documents: strictly new (RAKE keyword chips + FTS5 + BGE semantic search; was zero before).
- Audio: strictly new (artist / album / title / genre / year chips; was zero before).
- Faces: same accuracy, faster above 5 k.
- Rename/move: tags preserved (was orphaned).

### Build/test (local, in-agent)
- `cargo +1.90 clippy --all-targets -- -D warnings` clean; `cargo +1.90 test --lib` → **204
  passed, 0 failed**. C# `dotnet build FileID.sln -c Debug` → 0 warnings, 0 errors.

### Documented follow-ups (in-policy; no self-hosting needed)
- USN reader (`FSCTL_READ_USN_JOURNAL`) + scan-skip-set integration.
- Whisper.cpp subprocess transcription (whisper.cpp binaries on ggml-org GitHub + GGUF Whisper
  models on HuggingFace — fully publicly downloadable).
- Florence-2 inference: 4 ORT sessions + Rust autoregressive generation loop + `tokenizers`
  crate + Deep Analyze backend `modelKind: "florence2_base"`.
- General image multi-label tagger: hold pending a public, clean-licensed, general-purpose ONNX
  (WD-Tagger family is anime-trained → bad for typical user photos; RAM++ has no public ONNX).

## 2026-05-22 — V16.25 research-implementation Phases 3–7: identity, docs, audio, variants, Florence-2

Five phases land on top of V16.24 (Phases 0–2 + content_hash brick from earlier today).

**Phase 3 — identity / USN / vector index.**
- **Rename/move heal**: BLAKE3 `content_hash` + Win32 MFT `file_ref` columns (migration v8),
  computed in discovery/tagging, dbwriter does a pre-INSERT lookup + `UPDATE OR REPLACE` so a
  renamed/moved file re-binds to its existing row instead of orphaning tags / embeddings / faces /
  OCR.
- **USN journal foundation**: `util::elevation::is_elevated` + `pipeline::usn::query_journal`
  (`FSCTL_QUERY_USN_JOURNAL`) + v9 `usn_state` cursor table. Scan-driver integration is Phase 3b;
  the default scan stays on the verified jwalk + timestamp-skip path.
- **Vector index**: pure-Rust HNSW via `instant-distance` — no C/C++ build dep (`usearch` rejected
  for that reason). `util::hnsw_index` build/search wrapper + tests; face_clustering integration
  above ~5 k faces is Phase 3c.

**Phase 4 — document content pipeline.**
- Pure-Rust text extraction (`pipeline::doc_extract`) for txt / md / docx / pptx / xlsx via the
  existing `zip` + new `quick-xml` 0.36. PDF text extraction is Phase 4b (re-uses the gated
  `pdfium-render` binding).
- RAKE-style keyword extraction (`util::keywords`) → `source='auto'` tag chips, no ML model.
- Migration v10: `doc_text` + `doc_fts` (FTS5) — same shape as `ocr_text` / `ocr_fts`.

**Phase 5 — audio metadata.**
- `pipeline::audio_meta` reads artist / album / title / genre / year via `symphonia` (pure-Rust,
  MPL-2.0, no system ffmpeg) → `source='auto'` chips. Audio libraries get real content-style tags
  today. YAMNet sound-event tagging + Whisper transcription are Phase 5b (both need offline ONNX
  conversion, same Python-3.14 constraint that gated RAM++).

**Phase 6 — per-vendor quantized variants.**
- Framework landed in Phase 1 (`models::variants` + pack-presence gating). This phase = explicit
  documentation that per-model accelerated variants (`_int8` for OpenVINO/Intel-NPU, `_qnn.bin` for
  Snapdragon HTP) ship alongside each model's base hosting; the resolver falls back to fp32 when
  the variant file is absent, so untested NPU hardware safely runs on DirectML/CPU.

**Phase 7 — Florence-2 foundation.**
- `models::florence2` skeleton + a real registry arm for `onnx-community/Florence-2-base` (4 ONNX
  files + tokenizer + config, ~440 MB total, MIT). Users can install today; the inference wiring (4
  ORT sessions + Rust autoregressive generation loop + `tokenizers` crate for the BART tokenizer +
  Deep Analyze backend `modelKind: "florence2_base"`) is Phase 7b — the plan ranked it last and
  defer-able since SmolVLM / Qwen / Gemma + RAM++ + Windows.Media.Ocr cover everything except
  phrase-grounded OD.

### Build/test (local, in-agent)
- `cargo +1.90 clippy --all-targets -- -D warnings` clean; `cargo +1.90 test` green across the full
  suite. 10 migrations applied (`v1`–`v10`); new tests: HNSW round-trip + composite hash edges +
  RAKE keywords + doc_extract OOXML + audio_meta dedup + florence2 paths + v8/v9/v10 schema spot-checks.
- **Needs user hardware:** Phase 0 long-path / OneDrive online-only / file-lock retry; CPU
  multi-threading uplift (Phase 1); rename-heal across a real move; doc/audio tag chips render.

### Documented follow-ups (foundation present; full integration deferred)
- **Phase 3b**: USN reader (`FSCTL_READ_USN_JOURNAL`) + scan-skip-set integration.
- **Phase 3c**: HNSW into `face_clustering` above ~5 k faces.
- **Phase 4b**: PDF text extraction (re-use existing pdfium binding); BGE-small text embeddings for
  semantic doc search; GLiNER NER for entity tags.
- **Phase 5b**: YAMNet sound-event tagging + Whisper transcription (both need offline ONNX hosting).
- **Phase 6 hosting**: per-model `_int8` (OpenVINO) + `_qnn` (Qualcomm AI Hub) variant files.
- **Phase 7b**: Florence-2 inference (4 ORT sessions + generation loop + `tokenizers` dep + Deep
  Analyze grounded-OD backend).
- **RAM++ activation**: run `shared/scripts/convert_ramplus_onnx.py` on **transformers 4.x / Python
  3.11–3.13** to produce + host the ONNX (Python 3.14 / transformers 5 blocked locally).

## 2026-05-22 — V16.24 research-implementation Phase 2: RAM++ tagging (+ Phase 3 kickoff)

- **RAM++ wrapper + pipeline** (`models/ramplus.rs`): 384px ImageNet-norm input → per-tag logits →
  sigmoid + per-tag calibrated threshold → `(tag, score)` (`source='auto'`). Wired into the scan
  fast pass right after the CLIP embed as the **primary scan-time tagger when installed**, gated
  behind the existing "model missing → stage skips" path — **zero regression**: the VLM tagger stays
  default until RAM++ is present. Single VRAM-bounded Session (batch-coordinator perf is a noted
  follow-up). I/O tensor names read from the session (robust to re-export). Supersedes the CLIP
  zero-shot scene labeler. Variant-aware load via `models::variants` (Phase 1).
- **Offline conversion**: RAM++ has no first-party ONNX. `shared/scripts/convert_ramplus_onnx.py`
  exports the `generate_tag` image→logits path (opset 17, einsum-vectorized) + copies the tag list +
  thresholds; `MODELS.md` + `DECISIONS.md` document hosting. Registry arm `"ramplus"` is
  `not_yet_available` until hosting lands; a locally-converted `ramplus.onnx` in `Models\ramplus\`
  is picked up directly.
- **Local conversion attempt — blocked (documented)**: the only local interpreter is Python 3.14,
  which forces transformers 5.x; the 2023 RAM++ stack targets transformers 4.x. The script's bundled
  compat shims clear all imports + reach model construction, but full v5 support isn't worth chasing.
  Run the script on **transformers 4.x / Python 3.11–3.13** for a clean export. App behavior is
  unchanged meanwhile (RAM++ gated off). Toolchain (torch/transformers/timm/scipy) was installed into
  the user Python; RAM++ source + weights are cached under `%TEMP%`.
- **Phase 3 kickoff**: `util::content_hash` — BLAKE3 content identity (full ≤ 16 MB; head+tail+size
  composite above) for rename/move rebind. `blake3` dep added (pure-Rust, no C/C++ build).

### Build/test (local, in-agent)
- `cargo +1.90 clippy --all-targets -- -D warnings` clean; `cargo +1.90 test` → **184 passed, 0
  failed** (177 after Phase 1, +3 RAM++ wrapper, +4 content-hash incl. composite-path edge cases).

## 2026-05-22 — V16.23 research-implementation Phase 1: ML/hardware foundation

Shared plumbing every later phase builds on. Engine-only; no new dependencies.

- **`runtime::active_provider()`** — cached (`OnceLock`) single source of truth for which EP this
  process binds, driving the two helpers below.
- **`runtime::configure_session_builder()`** — replaces the hardcoded `.with_intra_threads(1)` in all
  four model wrappers (ArcFace / SCRFD / MobileCLIP / CLIP-text). Graph-opt Level3 everywhere except
  QNN (Level1/Basic — the HTP partitioner rejects ORT's aggressive fusion); intra-op threads =
  performance-core count on the **CPU EP** (CPU-only boxes were single-threaded before — a real
  throughput uplift) while staying 1 on GPU/NPU EPs.
- **`models::variants::resolve_model_path()`** — per-EP quantized-variant selection (`_int8` for
  OpenVINO/Intel-NPU, `_qnn.bin` for Snapdragon HTP) with **fp32 fallback when the variant file is
  absent**, so untested hardware always runs the universal graph (DirectML → CPU) rather than failing.
  Consumed by the Phase 2+ models.
- **`models::wordpiece_tokenizer`** — pure-Rust BERT WordPiece (no `tokenizers` crate) for the
  upcoming GLiNER + BGE text models.
- **QNN HTP backend** — `execution_providers_for_chain` now binds `QnnHtp.dll` for the Snapdragon NPU
  (falls through to DirectML/Adreno if the pack is absent). OpenVINO's NPU `device_type` hint + INT8
  variants are deferred to Phase 6 (need NPU detection; can't regress Intel-GPU users untested).

### Build/test (local, in-agent)
- `cargo +1.90 clippy --all-targets -- -D warnings` clean; `cargo +1.90 test` → **177 passed, 0
  failed** (+10: 4 variant-resolution incl. fp32 fallback, 6 WordPiece).
- **Needs user hardware:** confirm CPU-only inference now uses multiple threads (faster scan where no
  usable GPU); QNN/OpenVINO NPU paths await Snapdragon/Intel hardware + the Phase 6 variants.

## 2026-05-22 — V16.22 research-implementation Phase 0: robustness + doc accuracy

First slice of the approved multi-phase plan to implement the "local high-accuracy file tagging"
research (`~/.claude/plans/i-want-to-implement-radiant-sunset.md`). Phase 0 is engine-side robustness
+ the report's pitfall fixes; no new dependencies.

- **Long paths (>260).** The engine `.exe` has no long-path manifest, so deep directories were
  invisible to the scan and deep files failed to open. `discovery` now walks a `\\?\`-verbatim root
  (children inherit it; jwalk traverses past MAX_PATH), stores normal-form paths (verbatim stripped on
  emit — DB / UI / cross-platform parity preserved), and reconverts to extended-length at the FS-access
  sites (image decode + EXIF). New `util::path_safety::{to_extended_length, strip_extended_length}`
  (+ 4 round-trip tests).
- **OneDrive / cloud placeholders.** Discovery flags `online_only` from the file attributes
  (`OFFLINE` | `RECALL_ON_OPEN` | `RECALL_ON_DATA_ACCESS`); the decoder skips content reads for those
  files (metadata-only row) so scanning never silently hydrates a multi-GB cloud download — both a perf
  and a no-telemetry-egress concern.
- **File-lock resilience + AV-friendliness.** Image opens go through `open_image_file`: 3-attempt
  retry-with-backoff on `ERROR_SHARING_VIOLATION` / `LOCK_VIOLATION`, opened with
  `FILE_FLAG_SEQUENTIAL_SCAN`.
- **Doc accuracy.** `platforms/windows/CLAUDE.md` no longer claims "Phase 0 ships only the engine"
  (everything it listed as deferred shipped by V16.21); MSRV corrected 1.78 → 1.90. Fixed a pre-existing
  `useless_conversion` clippy warning in `shell/tags.rs`.

### Build/test (local, in-agent)
- Engine: `cargo +1.90 clippy --all-targets -- -D warnings` clean; `cargo +1.90 test` → **167 passed,
  0 failed** (+4 long-path round-trip tests). App: `dotnet build FileID.sln -c Debug` → 0/0.
- **Needs user hardware:** a real scan over a >260-char path tree and a OneDrive online-only folder
  (confirm deep files get analyzed + stored with normal-form paths; online-only files get metadata-only
  rows and trigger no download).

## 2026-05-22 — V16.21 welcome models, discrete-GPU forcing, tag quality, progress flicker

Six Windows fixes spanning the WinUI app + Rust engine:

- **No more silent SmolVLM download.** Deleted `SmolVlmAutoInstaller` and its `App.xaml.cs` hook +
  `EngineClient` re-arm — model downloads are now strictly user-initiated (welcome screen / Deep
  Analyze tab). First-scan auto-tagging still resumes the moment SmolVLM is installed (the
  `WireVlmInstallWatch` path is unchanged).
- **Welcome screen offers a hardware-tiered Deep-Analyze model.** Split the single VLM row into two:
  the SmolVLM **tagger** row and a new **Qwen** Deep-Analyze row sized to the box
  (`ModelInstallerService.DeepVlm` slot + `UpdateDeepVlmRecommendation`: ≥16 GB RAM **or** ≥8 GB
  VRAM → Qwen 7B, else 3B). Installing it persists `AppSettings.SelectedVlmModelKind` so the Deep
  Analyze tab agrees. `Install all` now covers both VLM rows; `SlotFor`/sentinels split smolvlm→Vlm,
  qwen/gemma→DeepVlm.
- **Better image tags.** `"Has Location"`/`"Has Text"`/`"Has Faces"` capability tags are no longer
  emitted (`push_enriched_extras`) — they read as content but described a capability and crowded out
  real tags. `TAG_PROMPT` rewritten for 1–2 specific concrete tags; `parse_vlm_tags` caps at 2 and
  drops a generic-token stop-list (`photo`/`object`/`location`/…).
- **Discrete GPU forced.** `probe_gpu_vendor` now returns the DXGI adapter index of the highest-VRAM
  non-software adapter; `execution_providers_for_chain` pins DirectML to it via `with_device_id`
  (the scan path: CLIP/ArcFace/SCRFD). CUDA stays default (the iGPU isn't CUDA-visible). For
  llama.cpp (Deep Analyze) a best-effort `--list-devices` probe pins `--device VulkanN` only when a
  clearly-dominant (≥2 GiB) discrete device exists — no-op on CUDA builds / single-GPU boxes.
- **Download progress no longer flickers.** Welcome + Settings model rows now use one `ProgressBar`
  (indeterminate → determinate at first byte) instead of swapping a `ProgressBar`↔`ProgressRing` on
  every `Fraction`-crosses-0; the sidebar scan bar latches `IsIndeterminate=false` once the file
  total is known.

### Build/test (local, in-agent)
- Engine: `cargo +1.90 clippy --all-targets -D warnings` clean; `cargo +1.90 test` → **163 passed, 0
  failed** (new tests: `parse_vlm_tags` cap/stop-list, `parse_best_vulkan_device`). (Running clippy
  from the repo root picks `stable` 1.95 and surfaces unrelated toolchain-drift lints — use `+1.90`.)
- App: `dotnet build FileID.sln -c Debug` → **0 warnings, 0 errors**.
- **Needs user hardware:** discrete-GPU forcing (verify dGPU load in Task Manager during a scan +
  llama.cpp device log), the welcome flow end-to-end, and that tags read as 1–2 descriptive words.

## 2026-05-22 — V16.20 push V16.16–V16.19 + clear two pre-existing CI reds

Committed and pushed the session's work (CLIP split, crash fix, Deep Analyze gating, preview
nav/video, Restructure auto-gen, Cleanup thumbnails, docs trim) to `origin/main`. Two pipelines
were already red before this push and are fixed here:
- **Engine** `Privacy — source URL allowlist scan` (x64) had failed since `models/vlm_server.rs`
  landed — it formats `http://127.0.0.1:{port}` for the local llama-server and `127.0.0.1` wasn't
  allowlisted. Fixed by exempting loopback hosts in the scan (loopback is never egress; see
  DECISIONS V16.20). arm64 was always green (the scan is x64-only).
- **App** `Format check` (x64) had failed on `Add braces to 'if' statement` (IDE0011); the brace
  fix was already in this session's tree, so `dotnet format --verify-no-changes` is clean now.

### Build/test (local, pre-push)
- Engine: `cargo +1.90 fmt --check` + `clippy --all-targets -D warnings` + `test --all-targets`
  all green; URL-allowlist scan replicated locally → PASS.
- App: `dotnet build -c Release -p:Platform=x64` → 0 errors; `dotnet format --verify-no-changes` clean.

## 2026-05-21 — V16.19 macOS parity: Restructure auto-generates + Cleanup thumbnails

- **Restructure auto-generates** (macOS RestructureView.swift `.task`/`.onChange`): no manual
  "Generate plan" click. `RestructureView.OnLoaded` renders an already-computed plan (cached on
  the engine across tab switches) or, if none, auto-runs `PlanRestructureAsync` when a library
  folder is scanned; it also re-generates on `DeepAnalyzeComplete` so the People/<name> buckets
  reflect newly-named clusters. The Generate button stays as a manual re-gen.
- **Cleanup shows thumbnails** (macOS CopyTile parity): each duplicate group is now a
  horizontal strip of 132-px thumbnail tiles (thumbnail + filename + size + Keep radio) instead
  of text rows. Tiles load lazily through `ThumbnailService` via the members ItemsRepeater's
  `ElementPrepared`/`ElementClearing` (cancel + release on recycle) — the same
  virtualization-friendly pattern LibraryView uses. `DuplicateMember` gained `Thumbnail` +
  `ShowPlaceholder` + recycle guards.

### Build/test
- C# `dotnet build` 0/0, `dotnet format` clean, BOM intact.
- **User on hardware:** open Restructure with a scanned folder → a plan appears without
  clicking Generate; open Cleanup → each duplicate group shows file thumbnails.

## 2026-05-21 — V16.18 preview: arrow-key navigation + video player hardening

User-reported: arrow keys didn't move between items in the preview, and the video player was
buggy. `FilePreviewSheet`:
- **Arrow-key nav fixed.** The ←/→/Esc handler existed but only fired with keyboard focus
  inside the sheet — and the host ContentDialog (no default button) left focus on the dialog
  chrome, so keys never reached it. The sheet now grabs focus on `Loaded` and uses tunneling
  `PreviewKeyDown`, so ←/→ navigate siblings from anywhere in the sheet (overriding a focused
  video's seek), while the tag `TextBox` keeps ←/→ for its cursor. Esc closes.
- **Video player hardened.** Switched to `MediaSource.CreateFromStorageFile` (the StorageFile
  broker — same path the thumbnail loader uses) instead of a raw `file://` URI, which is more
  reliable for arbitrary local paths. The `MediaSource` is now disposed on navigation and the
  `MediaPlayer` is disposed on close — pause+null alone left audio playing and the file handle
  pinned. A generation guard drops stale async loads when arrow-navigating quickly through clips.

### Build/test
- C# `dotnet build` 0/0, `dotnet format` clean, BOM intact (UI behavior is the user's check).
- **User on hardware:** open a preview → ←/→ move between files (incl. over a video); play a
  video then close → audio stops + the file isn't locked; arrow through several clips → no glitch.

## 2026-05-21 — V16.17 CLIP scene-tagging OFF; CLIP kept for semantic search

SmolVLM is the sole tagger; CLIP must not emit tags — but free-text semantic search is kept
(user asked to keep it). CLIP (MobileCLIP-S2) did two independent jobs sharing the per-file
image embedding: scan-time scene tags (`source='auto'`) and the Library's semantic-search
embedding. Scene tags are now off; the search embedding stays. (SmolVLM is a generative VLM,
not a dual-encoder, so it can't do embedding search itself — CLIP runs alongside it for that.)

- **Engine.** `ENABLE_CLIP_SCENE_TAGS = false` → the `tagging.rs:954` scene-scoring block is
  skipped, so no `source='auto'` tags. `ENABLE_CLIP = true` keeps the MobileCLIP image encoder
  loading + the per-file embedding (stored in `clip_embeddings`) for semantic search.
  `load_default` builds the scene labeler ONLY when BOTH flags are on, so the ~21 s
  scene-matrix build is skipped (it's tags-only). SmolVLM (`source='vlm'`) is the sole tagger;
  `ReadStore` already orders vlm ahead of auto. The `commands/embed.rs` `!ENABLE_CLIP`
  short-circuit + the C# empty→null guards stay as harmless defense.
- **App.** Library semantic search works as before (MobileCLIP query embedding → cosine over
  `clip_embeddings`); the "install CLIP for search" banner, the MobileCLIP install card
  (Settings + Welcome), and CLIP in onboarding (`InstallAll`/`AllInstalled`) all stay. Settings
  diagnostic now reads "Tags: SmolVLM; Semantic search: MobileCLIP-S2."
- **Net:** no CLIP tags (SmolVLM only), semantic search preserved. To drop CLIP entirely
  (search → FTS5), flip `ENABLE_CLIP = false`.

### Build/test
- Engine on the pinned **1.90** toolchain: `clippy --all-targets -D warnings` clean, `test
  --lib` 158/0, `fmt --check` clean. C# `dotnet build` 0/0, `dotnet format` clean, UTF-8 BOM
  intact (incl. a BOM added to `WelcomeSheet.xaml` per `.editorconfig`).
- **User on hardware:** re-scan → tags are SmolVLM-only (`SELECT DISTINCT source FROM tags`
  has no `auto`); free-text search ("a dog at the beach") still returns semantic matches;
  `clip_embeddings` populates on new files; engine log shows no ~21 s scene-matrix build.

## 2026-05-21 — V16.16 mid-scan crash root-caused + fixed; Deep Analyze gating honest

The "click a page mid-scan → crash" bug was misattributed (the V16.5c DetailHostView
async-race theory). Three crash dumps from today (pid 19792, 12:03:21/23/32) were
identical: `NullReferenceException at RestructureView.OnVisualizationModeChanged` — a
`<ComboBox SelectedIndex="0" SelectionChanged=…>` raising SelectionChanged during
`InitializeComponent()`, before the `Sankey`/`TreeDiff` fields exist. It fired every time
the Restructure tab opened; `App.OnUnhandledException` (e.Handled=true) softened it to a
half-built tab, not a hard kill.

- **Crash fixed.** `RestructureView.OnVisualizationModeChanged` null-guards its siblings +
  wraps in `DebugLog.SafeRun`. Audited the init-fire pattern repo-wide — only this site crashed.
- **Settings EP-override clobber fixed (same pattern).** `SettingsView.OnProviderOverrideChanged`
  fired during `InitializeComponent` (before `HydrateToggles`/`_initializingToggles`),
  resetting the GPU EP override to "auto" on every Settings open. Now `!IsLoaded`-guarded.
- **ViewModel teardown race hardened.** People/Cleanup/Library `RefreshAsync` now create the
  linked `CancellationTokenSource` INSIDE the try, so a `Dispose()`-race
  `ObjectDisposedException` (from `_disposalCts.Token`) is caught as a clean no-op instead of
  escaping to the caller — that was the empty-message "OnLoaded refresh threw" log noise.
- **Deep Analyze gating honest** (`commands/deep_analyze.rs`): weights-gate FIRST →
  `vlm_model_missing` ("install it from the Deep Analyze tab") instead of a misleading
  runtime error / N silent per-file failures; one `llama_cpp_missing` when no backend can
  run the present weights. The engine source was already correct (registry pinned **b9254**,
  persistent llama-server is the default backend); the user's `llama_cpp_missing` is a STALE
  on-disk runtime (b4475, no llama-mtmd-cli.exe) + uninstalled Qwen weights — a rebuild +
  reinstall, not a code bug.
- **Audits + hygiene.** Dead code: all 32 engine `#[allow(dead_code)]` sites are deliberate
  (functional structs, a documented test fixture, non-Windows cfg-stubs, a parity primitive,
  future hooks) — nothing safe to remove; clippy confirms no *unmarked* dead code. Standards:
  `cargo fmt`/`clippy -D warnings`/`dotnet format`/analyzers all clean, BOM intact. Comments:
  conservative condensation of the verbose history blocks in the high-traffic views/services
  (ThumbnailService, sidebar controls, DeepAnalyzeView) — the load-bearing invariant/forensics
  comments CLAUDE.md flags are kept deliberately.
- **Docs.** STATE/NEXT/DECISIONS trimmed to a lean baseline; PACKS.md + DB-RESEARCH.md
  retired (refs fixed); PHASES checkbox/label + stale Phase-N notes corrected.

### Build/test
- C# `dotnet build FileID.sln -c Debug -p:Platform=x64` green (0/0) + `dotnet format` clean.
  Engine `cargo check`/`clippy --all-targets -D warnings`/`test --lib` (158/0)/`fmt --check`
  all green. (These gates run headlessly in the agent env now — see auto-memory.)
- **User, on hardware:** rebuild engine → relaunch (auto-reinstalls the b9254 runtime) →
  install Qwen2.5-VL-3B → open Restructure mid-scan (no crash) → scan → SmolVLM tags + Deep
  Analyze captions. Per NEXT.md V16.16.

## 2026-05-21 — V16.15 face crops fixed + 1-2 word tags + download jitter + dead code

- **Faces (root-caused + fixed).** SCRFD emits bbox as `[x1,y1,x2,y2]` corners
  (`scrfd.rs`, rescaled to original-image px by `detect()`), but `tagging.rs` fed it to
  `crop_and_resize_face` + stored it as `[x,y,w,h]` — so the crop ran from the face's
  top-left to the image's bottom-right ("not a face"/blank), and that smear was also fed
  to ArcFace (corrupting clustering). Now converted corners→xywh once at the
  detect→`DetectedFace` site → real face crops, meaningful embeddings, correct persisted
  bbox. (`validate_face_geometry` was already correct.) Follow-up: landmark-aligned
  ArcFace chips for better cluster accuracy.
- **Tags are 1-2 words.** `parse_vlm_tags` drops 3+-word fragments (was >3); the SmolVLM
  TAG_PROMPT already asks for 1-2 words.
- **Deep Analyze model reality (verified).** Qwen3-VL-4B has **no GGUF** (ggml-org has
  only Qwen3-VL 2B/30B; macOS uses MLX), and Qwen2.5-VL-7B (~4.7 GB) OOMs on the 4 GB
  card at `-ngl 99`. So Deep Analyze stays **Qwen2.5-VL-3B** (strongest Qwen that fits +
  already a card + full descriptive captions). Gemma-3-4B card swap + 7B-with-VRAM-aware
  `-ngl` flagged as follow-ups (need blind-unverifiable C# x:Name work / an engine change).
  See DECISIONS.
- **Download "freaking out" fixed.** `ModelSlot.UpdateRate` no longer zeroes rate/ETA at
  every per-file fraction reset in a multi-file bundle (carries the prior rate) — that was
  the 0-blip / "Stalled" flicker; sample interval 500→250 ms. `downloader.rs` progress
  throttle 100→50 ms + progress channel 256→512. (Already 12-way parallel range-GET; true
  throughput is near-capped.)
- **Dead code.** Removed the unused `run_ocr_blocking_arc` (live path is
  `run_ocr_blocking`). Remaining engine `#[allow(dead_code)]` are deliberate (test helper
  `ModelStack::empty`, non-Windows cfg-stubs, the pool-path CLIP `embed`). A broad
  slop-comment purge is **deferred** — much of the codebase's verbosity is the
  load-bearing institutional memory the CLAUDE.md says not to strip; touched code is
  WHY-focused.

### Build/test
- Engine `cargo clippy --all-targets -D warnings` clean + `cargo test --lib` **158/0**
  (toolchain 1.90). C# (`ModelSlot`) `dotnet format` clean + BOM intact. WinUI compile is
  the user's VS build. Verify faces/tags/downloads on hardware per NEXT.md V16.15.

## 2026-05-21 — V16.14 small-screen / anti-clipping UI pass

User reported laptop UI content getting cut off. XAML audit (read-only — can't render
here) + conservative responsive fixes to the clear overflow patterns:
- **Deep Analyze action row** (7 controls: Whole library / Selected / Current / Skip
  toggle / Propose renames / Cancel) wrapped in a horizontal ScrollViewer (the
  PeopleView/CleanupView header pattern), so its right-hand controls can't clip on a
  narrow window — the most likely "cut off" culprit.
- **Oversized modal sheets shrunk to fit a laptop** (each already has an inner
  ScrollViewer for overflow): `FilePreviewSheet` 1080×720 → **880×520** (the worst —
  720-tall didn't fit a 768-px screen once title bar + taskbar are subtracted);
  `PersonDetailSheet` 480→440 H; `SuggestedMergesSheet` 520→440 H; `DrillDownSheet`
  700×520 → 640×440; `MainWindow` WelcomeOverlay MinWidth 660 → 580.
- Left as-is (degrades gracefully, doesn't hard-clip): Settings storage path
  (TextTrimming + tooltip), PersonDetail name fields (tight but fit), FilePreview
  toolbar (the `*` filename column absorbs the squeeze before buttons clip), sidebar
  (260 px with a Ctrl+Shift+S toggle).

All 6 edited `.xaml` parse as well-formed XML + BOM intact. **Not render-verified**
(no WinUI build/display here) — the user must eyeball on the laptop and report any
remaining clipping (which view + element).

## 2026-05-21 — V16.13 model-load timeout fix + tagging/Deep-Analyze split (first on-hardware run)

The build finally ran on the user's box (NVIDIA **~4 GB VRAM / DirectML**) after they
installed the VS WinUI PRI component (the CLI can't build WinUI here). First scan failed
with a false "models took >30 s / corrupted" — root-caused from the engine log to the
**21.5 s CLIP scene-matrix build** blowing the 30 s `load_default` timeout. Fixed, plus
the user's model-role ask.

- **Scene-label matrix is disk-cached** (`scene_vocab.rs`): build once (~21 s, first
  launch), reload ~instantly after (raw LE f32 + content-hash-keyed header under
  `Models/clip_scene_cache/`; the hit path also skips loading the 253 MB text session).
  **Model-load timeout 30 → 120 s** (`scan.rs`) so the one-time build can't false-fail.
  → first launch slow once, later launches <10 s. Immediate workaround for the user: a
  second "Start Scan" in the same session already worked (matrix cached process-static).
- **Tagging vs Deep Analyze split.** Auto-tag hardwired to **SmolVLM**
  (`EngineClient.AutoTriggerDeepAnalyzeAsync`, gated on SmolVLM weights present); **Deep
  Analyze defaults to Qwen 2.5-VL 3B** (`AppSettings.SelectedVlmModelKind` default → qwen
  + v2→v3 migration off the leaked smolvlm). SmolVLM auto-installs; Qwen installs
  on-demand from the Deep Analyze card.
- **Deep Analyze cards now honest** (V16.12.1): `DeepAnalyzeView.SyncCards` checks each
  model's gguf on disk instead of mirroring the shared "any VLM" slot — Qwen no longer
  falsely shows "Installed".
- **Hardware tailoring confirmed from logs:** DXGI vendor probe (NVIDIA), VRAM probe
  (3935 MB), EP chain cuda→tensorrt→directml→cpu, pool clamped to 1 to fit 4 GB, per-vendor
  runtime auto-install (Vulkan + SmolVLM + CUDA llama runtime + cuDNN all present). Open
  gap: ONNX runs on **DirectML** (the `cuda` ORT pack is `not_yet_available` → ~3-5×
  slower); the VLM path already uses CUDA. Sourcing the ORT CUDA EP DLLs is a follow-up.

### Build/test
- Engine `cargo clippy --all-targets -D warnings` clean (toolchain 1.90, the CI pin).
- C# (`AppSettings`, `EngineClient`, `DeepAnalyzeView`, build-all.ps1 SDK fix) —
  `dotnet format` clean + UTF-8 BOM intact; full WinUI compile is the user's VS build (the
  dotnet CLI here lacks `Microsoft.Build.Packaging.Pri.Tasks.dll`).
- Verify on hardware per NEXT.md V16.13.
