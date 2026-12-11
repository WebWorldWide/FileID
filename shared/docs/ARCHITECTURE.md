# Architecture — cross-platform overview

## Chat control and scalable retrieval (IPC v1.17 / catalog v27)

`ChatRequest` gains optional `context` (page, selection, open person, folder) and a client CLIP `queryVector`; `ChatResponse` gains optional `actions`. Both engines parse imperatives deterministically, answer structured questions from fixed SQL templates, and fuse lexical, CLIP (HNSW) and BGE evidence with the same reciprocal-rank weights. Actions map onto existing commands and pages; destructive kinds carry a fixed `requiresConfirmation`. Retrieved file text never reaches the parser, and model proposals must be backed by the user's own words. Catalog v27 adds a trigger-maintained tag vocabulary and covering indexes for totals, ordering and duplicate twins. Details, the action table and the WinUI/GTK port note are in CHAT.md.

## Related-take proposals (IPC v1.11)

`suggestTakeGroups` is a read-only catalog request scoped to explicit file IDs. Both engines inspect only current-model visual embeddings from image and video scan results, order candidates by file creation date, and compare each candidate to a bounded set of recent group anchors. Exact byte duplicates, cataloged derivatives, and members of saved groups are omitted. The response carries member paths and cosine similarity; it does not create events or score whether the user's desired outcome occurred. macOS presents proposals for review, then uses the existing `saveEvent` action only after the user supplies a title and goal. The 20-minute/0.90 proposal filters need rights-cleared calibration before catalog-wide jobs or automatic ranking.

## Best-take review catalog (IPC v1.10)

Both engines use the existing v21 event, event-file, take-score, operation, and correction tables. Typed catalog actions create and edit groups, record user outcomes/preferences, and undo the last matching correction. Source revision checks stale scores after a file changes. Recommendation ranks a supported desired outcome before technical quality, returns ties, and abstains when evidence is incomplete or stale. The Mac Search & Moments window opens a native Best Takes review surface using catalog search hits as candidates. This is a manual review and ranking slice; automatic broad event grouping and model-backed outcome detection are still pending. The shared Rust implementation serves Linux and Windows clients; native port review UI is not yet implemented.

## Linux native app surface (2026-10-07)

The GTK `Stack` exposes the six product tabs in the canonical order: Library, People, Cleanup, Deep Analyze, Restructure, and Settings. Deep Analyze and Restructure use the shared engine's existing typed IPC routes; this UI wiring adds no schema fields or dependencies. The window restores only a valid saved tab and an existing saved library folder, and scanning remains an explicit user action. Restructure applies selected moves and supports undo; the current IPC contract does not expose restructure cancellation.

## Mac App Store sandbox file access

The `FILEID_APP_STORE` build keeps persistent user-selected roots as app-scoped bookmarks in the app. For helper IPC, it creates a distinct implicit-scope bookmark; the engine resolves it with default bookmark options, verifies that the resolved standardized path matches the request, and releases the security scope through an idempotent lease after the scan or file operation ends. Root access is replaceable and destination access is operation-scoped. Store-only behavior is compiled out of Developer builds. This path requires real signed sandbox acceptance before TestFlight distribution is considered complete; see [`NEXT.md`](NEXT.md).

## Native persistent retrieval (catalog v23 / IPC v1.9)

Exact catalog/chat text retrieval also reads bounded snippets from the existing document and OCR FTS5 tables, alongside filenames, descriptions, chapters, and passages. The Swift and shared Rust engines return `documentText`/`ocrText` evidence without a new index or schema field. This lexical path works without loaded model weights; it is not the full semantic or person/event hybrid-search acceptance target.

The macOS engine owns a model-specific CLIP HNSW index and a bounded file-ID/fingerprint manifest next to its internal catalog. SQLite v23 records per-namespace instance IDs, generations, random checkpoint nonces, and bounded change logs for CLIP, text, and catalog embeddings. Transactions roll these back together. Missing history, database divergence/reset, incompatible models, corrupt snapshots, or mismatched graph/manifest hashes cause a rebuild from SQLite. Source size/mtime changes discard derived CLIP/text vectors; failed-file changes update index eligibility without discarding accepted names, tags, people, or Undo.

Library semantic search and image similarity now use engine catalog requests rather than UI full-table cosine scans. Hybrid search fuses FTS file/evidence rankings and CLIP rankings; chapters/passages keep their timestamps/pages. Optional file scope deduplicates moments before the result limit for Library grids; all scope retains detailed hits. Refreshed matching retains actor ownership of the graph across coalesced workers, avoiding false empty results during concurrent requests. Before publication, the engine checks current embedding fingerprints and excludes failed files. Cold preparation returns an explicit `indexing` response; Library displays keyword results while waiting. Graph work runs off the command loop, and UI searches cancel their own obsolete waits. Snapshot files enforce Adlon write protection.

Only the pinned 512-dimensional CLIP namespace is indexed in this milestone. Text/catalog streams are tracked for later indexes. Limits are 200,000 active files and bounded graph/manifest reads. Full rebuilds are not yet budgeted, durably scheduled, or cancellable; keyword fallback remains available after failure. The synthetic graph benchmark is not an end-to-end search, real accuracy, or hardware release result. Rust/C# mirror optional v1.6 search fields; PC vector execution returns an explicit unsupported response until the owner resumes port work.

## macOS semantic-cache compatibility (2026-10-02)

The engine writes CLIP embeddings with the shared pinned artifact/preprocessing identity. Native semantic search and restructure accept only compatible finite normalized 512-dimensional vectors. Rescans refresh legacy image/video embeddings through fresh inference without rebuilding user evidence. SQLite remains authoritative and the native retrieval loop is still a flat scan; persistent incremental indexes and engine-owned hybrid search remain outstanding.

FileID is split across three platform implementations that share a contract, a database schema, and a visual language. This document describes the parts that are common; per-platform `CLAUDE.md` files describe what's specific.

## Process model

```
   ┌─────────────────────────┐                ┌──────────────────────────┐
   │  FileID (UI)            │  stdin (cmds)  │  FileIDEngine (CLI)      │
   │                         │ ─────────────▶ │                          │
   │  - SwiftUI / WinUI 3    │                │  - SQLite WAL writer     │
   │  - reads DB read-only   │                │  - scan pipeline         │
   │  - spawns engine        │                │  - ML inference          │
   │  - auto-respawn 1/4/16s │ ◀───────────── │  - logs (local-only)     │
   └─────────────────────────┘  stdout (events│                          │
              │                  newline-     │                          │
              ▼                  delimited    └──────────────────────────┘
        SQLite (R/O)             JSON)               │
        snapshot                                     ▼
                                              SQLite WAL (R/W)
                                              fileid.sqlite
```

Two binaries per platform. The app spawns the engine as a child process. They talk newline-delimited JSON over stdin (app → engine) and the engine event stream (macOS fd 2/stderr; Rust stdout). New catalog/tools/chat writes go through the engine. Legacy macOS ReadStore correction and mutation paths still write directly; the application-wide sole-writer boundary remains a migration target. SQLite WAL allows concurrent readers without blocking the writer.

When the engine crashes the app respawns it with bounded backoff (1 s / 4 s / 16 s within a 60 s window). Three failures in a row puts the app in `.crashed` state; user dismisses or retries.

## Owned stack and the models-only principle

A user downloads models and nothing else. The app, the engine and every runtime that is not a model ship in the installer; the only network egress is the user-initiated model download from `huggingface.co`. Where a feature still needs something the package does not carry, that is a gap and it is listed in `NEXT.md`, not a design.

What ships is our own code, the operating system's own pieces, model runtimes and a short list of vetted libraries:

- **Kept on purpose.** OS frameworks (Vision, AVFoundation, PDFKit, Speech and CryptoKit on the Mac; Media Foundation and Windows.Media.Ocr on Windows; GStreamer is planned for Linux video decoding), model runtimes until ours win (tract for ONNX, MLX on the Mac, llama.cpp for GGUF), rustls and ring for TLS, SQLite, and the native UI toolkits. Patent-pooled codecs (H.264, HEVC, AAC) stay with the OS decoders, because writing a decoder does not remove the patent licence.
- **The rule for replacing a library.** An in-house version is adopted only when it beats the library on speed and on stripped size, measured with the dev-only harness in `shared/bench` (load under 6, medians of 7 or more runs). A replacement that loses is reported and either reverted or kept with the numbers recorded. Results are in `STATE.md` (2026-12-02) and `DECISIONS.md`.

In-house libraries live in `shared/crates/<name>`, outside any platform folder, as path dependencies of the engine. Each has its own `[workspace]`, unit tests, a seeded mutation fuzz test for every parser, and a README that states the licence of any data embedded in it. CI runs a crate's clippy and tests on Linux and rebuilds the engine workflows when `shared/crates/**` changes.

| Crate | What it does | Replaced |
|---|---|---|
| `fileid-http` | HTTP/1.1 client over rustls for model downloads and the loopback runtime calls: strict head parser, chunked decoder, keep-alive pool, proxy variables, https-only redirects on the Hugging Face hosts | reqwest, hyper, h2 and about 60 more crates |
| `fileid-ann` | Deterministic HNSW index over f32 vectors with a bounds-checked snapshot format; used for visual search and face grouping | instant-distance |
| `fileid-pdf` | Reads PDF page count, metadata, text (CJK, right-to-left, `/ActualText`) and the main page image; never renders. The engine tries it first and falls back to PDFKit on the Mac on any error; elsewhere it is the only PDF text reader | all pdfium calls |
| `fileid-video` | MP4/MOV, Matroska/WebM, AVI and MPEG-TS demuxers, Motion-JPEG and VP8 key-frame decoders, NAL re-packaging for OS decoders, container date readers | `video_container_dates.rs`, many ffprobe and ffmpeg spawns |
| `fileid-audio` | Title, artist, album artist and album tags of MP3, FLAC, MP4, Ogg, WAV, AIFF, CAF, Matroska/WebM and ADTS files, with the same results as the library it replaced plus the AIFF, CAF, Matroska and ID3v1 tags it did not read | symphonia |
| `fileid-meta` | Bounded EXIF reader for JPEG, TIFF, PNG, WebP and HEIF, and a small XML tokenizer | kamadak-exif, quick-xml |

Smaller replacements live inside the engine: `util::walk` (parallel directory walk), `platform::mem` (memory totals and process size from OS calls), `logging::rolling` and `logging::json_lines` (daily log file, JSON lines), `util::hex` and `util::uuid`. `shared/bench` compares each with the code it replaced. Release binaries are stripped by `shared/scripts/strip-release.sh` and checked by `check_binary_stripped.py`.

Still to build or measure: a GPU backend for the in-house LLM runtime (`fileid-llm`, lab only; MLX and llama.cpp stay until it matches them), FFmpeg-free media on every platform (`NEXT.md`), and a Linux pdfium or an in-house page renderer.

## Storage

SQLite via WAL journaling. Schema versioned through v42 (v42 adds `face_adapters`, the optional personal face adapter trained on the user's own confirmations and keyed to the embedder; v41 adds `scan_sessions.skipped`, the reasons a scan left files and folders out, shown under Settings > Recent scans; v40 adds `library_roots.capture_dates_checked`, the version of the capture-date check a folder has had, so a catalog moved without its state folder is not read through again; v39 adds a trigram full-text index `files_search_fts` behind partial-name search; v38 adds the `files.name_sort` key with its keyset indexes for Name and Kind paging; v37 adds plain size and taken-date indexes on `files`; v36 moves the scan's failure memory from `scan_catchup.stages = 4` into its own `scan_failures` table; v35 adds indexes on the child tables' file and person columns so the invalidation trigger and deletes stop scanning whole tables; v34 is `scan_catchup`, the per-file marker for tagging and careful text owed after a scan; v27 is chat retrieval, v28 is take quality, v29 is the library_roots registry, v30 is the directory expression index behind Chat's folder totals, v31 holds the library-wide related-take proposals and their per-file fingerprints, v32 the face review queue (assessed faces, pending suggestions and rejected-identity constraints), v33 the merge and split suggestion queues, their dismissals and the model-separated face refresh backlog; see `platforms/apple/engine/Sources/FileIDEngine/Storage/Database.swift` for the canonical migration list, and `platforms/windows/src/engine/src/db/migrations.rs` for the byte-faithful Rust port). Both engines use the same `grdb_migrations` tracking table so a database created on one platform can be opened by the other.

PRAGMAs:
- `journal_mode = WAL`
- `synchronous = NORMAL`
- `temp_store = MEMORY`
- `mmap_size = 268435456` (256 MB)
- `cache_size = -65536` (64 MB)
- `wal_autocheckpoint = 10000` (~40 MB)
- `foreign_keys = ON`

Tables: `files`, `tags`, `ocr_text`, `ocr_fts` (FTS5 virtual), `persons`, `face_prints`, `face_verifications`, `clip_embeddings`, `scan_sessions`, plus `grdb_migrations` for tracking.

Embedding columns are raw `BLOB` of L2-normalized float32 little-endian arrays — 512-d for CLIP ViT-B/32 image/text (2048 bytes), 128-d for SFace face prints (512 bytes). Cross-platform compatible.

## IPC contract

Single source of truth: `shared/ipc-schema/ipc.schema.json`. Per-platform DTOs hand-maintained against the schema (codegen lands later). The wire format is Swift Codable's externally-tagged shape:

- `IPCCommand`: `{"id": "<uuid>", "payload": {"<variant>": <body>}}`
- `IPCEvent`: `{"t": "<iso8601>", "payload": {"<variant>": <body>}}`
- Variants with no payload encode their body as `{}` (e.g. `{"shutdown": {}}`)
- Variants whose Swift case has a single unnamed associated value wrap the body in `{"_0": ...}` (e.g. `{"ready": {"_0": {...}}}`)

Object keys are emitted in alphabetical order on the macOS side for byte-deterministic round-trips. Date fields are ISO8601 strings; binary blobs are base64. Newline-terminated, one frame per line.

## Scan pipeline

Three stages, each connected by a bounded async channel for backpressure:

```
Discovery (1 task, walkdir)
    │
    │  AsyncChannel<DiscoveredFile>, capacity 1024
    ▼
Tagging (N workers, N = num_physical_cores * 1.7)
    │   - read file
    │   - compute dHash (perceptual hash)
    │   - decode image (or PDF page / video keyframe / doc thumbnail)
    │   - YuNet face detection + 5-point alignment + SFace embedding (per face)
    │   - OCR (fast tier)
    │   - RAM++ auto-tagging (primary) + CLIP ViT-B/32 image embedding
    │   - parse EXIF / GPS / camera model
    │  AsyncChannel<TaggedFile>, capacity 256
    ▼
DBWriter (1 task, batched)
    │   - 100 files OR 200 ms per transaction
    │   - resume cursor in same transaction as inserts
    │   - p95 insert latency target: ≤ 50 ms
    ▼
Post-scan (orphan sweep, face clustering job auto-enqueued)
```

Semaphores (4 for vision-model inference, 2 for CLIP) bound concurrent ML calls. Sync mirrors (atomic-bool) for hot-path cancellation checks avoid the actor-hop tax inside tight loops.

Performance target: ≥ 140 files/s on M1 Pro (macOS) or comparable mid-tier x64, scaling per hardware tier (see `shared/docs/SHIP.md`).

## ML inference

### macOS
- Apple Vision (face rects + quality + OCR)
- fileid-nn, FileID's own ONNX runtime inside the shared Rust engine (CLIP ViT-B/32 image/text, RAM++, BGE-small; CPU). Scan CLIP and RAM++ run on MLX through the adapters
- fileid-nn, CPU (SFace 128-d embedder; legacy service names still say ArcFace)
- MLX Swift LM 3.33.0 (Deep Analyze: Qwen2.5-VL, Qwen3-VL, opt-in Qwen3.5 2B, Gemma 3, Mistral Small 3.2, PaliGemma). FileID verifies the pinned VLM repository locally before its offline-only MLX factory adapter loads weights and tokenizers; model residency still passes memory admission.

### Windows
- fileid-nn (CPU) for every ONNX model — see Inference acceleration below and `shared/docs/RUNTIME.md`
- llama.cpp (VLMs: Qwen2.5-VL 7B, Gemma 3, Mistral-Small-3.2 — all commercial-clean), pinned b12774 Vulkan build shipped in the Store package, the MSI and the setup bundle (x64); no CUDA path
- RAM++ ONNX (4585-tag auto-tagger, primary; CLIP scene tags as fallback) + CLIP ViT-B/32 ONNX (image + text)
- YuNet ONNX (face detection) + SFace ONNX (128-d embedding) with 5-point similarity alignment; landmarks → PnP for pose
- Windows.Media.Ocr (built-in WinRT OCR)
- `fileid-pdf` for PDF text and scanned-page pictures, `Windows.Data.Pdf` for other page images, Media Foundation for video, `fileid-video` for Motion-JPEG and VP8 frames Media Foundation cannot open

### Inference acceleration

Every ONNX model runs on fileid-nn (`shared/crates/fileid-nn`) on the CPU, the same on Windows, macOS and Linux (AVX2+FMA on x64, NEON on arm64, the AMX coprocessor on Apple silicon; matmul threaded over the performance cores). There is no per-vendor execution provider and no Performance Pack. GPU inference is a later, measured, cross-platform decision; see `shared/docs/RUNTIME.md` and DECISIONS (2026-11-18, 2026-12-08). llama.cpp (Describe Files, Chat) is separate: the pinned Vulkan build on Windows (any GPU), a CPU build on Linux, MLX on the Mac. CUDA is not used.

## Visual language

Single palette across platforms. Documented in `shared/docs/VISUAL-LANGUAGE.md`. Per-platform Theme files (`Theme.swift`, `Theme.xaml`) reference the same hex values. Custom motion primitives (Shimmer, CompletionRipple, IridescentBorder, LavaLamp) are visually identical across platforms; their implementations differ (SwiftUI Canvas / Microsoft.UI.Composition / GTK snapshot) but their parameters (colors, durations, easings) match.

## Privacy & security

Zero telemetry. Every guarantee is in `shared/docs/PRIVACY.md`. CI grep-gates shipped binaries for telemetry-related strings. The only network code in the engine is the model downloader. Logs are local-only and path-redacted.

Engine binary integrity verified at app spawn time:
- macOS: `SecCode` / `SecStaticCode` against the embedded code-signing identity
- Windows: `WinVerifyTrust` (Authenticode) against the EV cert thumbprint

The app refuses to spawn the engine if the signature doesn't match.

## Cross-platform discipline

Three rules every change should follow:

1. **The IPC schema is the source of truth.** Changing a payload means editing `shared/ipc-schema/ipc.schema.json` first, then updating all three (current: two) DTO files in lockstep.
2. **The macOS app is the visual reference.** The Windows port is 1:1 with macOS, not a "Windows-style reinterpretation". Linux will be the same against macOS.
3. **No telemetry, ever.** Don't propose features that violate this even if the integration is "tiny". The privacy posture is a product feature.

## Next-version catalog and timeline (2026-10-01)

Canonical `shared/catalog/v21.sql` is included directly by the Rust migrations; `check_catalog_schema.py` enforces it. Rust includes the v19 text-stage and v20 full-model migrations before v21. Existing names, identities, corrections, and legacy undo records remain in their original tables. New catalog records include revisions, chapters, coverage, passages, observations/tracks, events/takes, derivative relationships, jobs, operations, recipes, corrections, and local chat. Most entities are storage foundations, not implemented product features.

Persistent FTS indexes are incrementally maintained for file names/descriptions and chapter/passage evidence. Source size/mtime changes stale dependent observations, discard model-separated catalog embeddings, and clear generated filename/caption proposals without renaming originals. User markers remain available for reconfirmation. Embedding storage enforces model/dimensionality separation; persistent ANN retrieval is pending.

IPC v1.1 adds bounded typed catalog requests/responses. The new macOS panel sends all catalog writes to the engine. Existing `ReadStore` user-correction and mutation paths still use writable queues: the broad claim that the UI is entirely read-only is a target, not a description of every existing path. Move those legacy writes behind IPC before claiming a sole-writer architecture application-wide.

macOS timeline jobs persist state/checkpoints, recover interrupted work as paused, and reuse captions keyed by source revision, pinned model, and sample time. They still run on the existing serial major-job queue. A separate engine subprocess decodes each requested frame, reports actual presentation time, and is killed on timeout/cancellation. Model inference remains in-process. For new jobs, a cancellable child worker scans one-second 32×18 grayscale signatures in bounded 60-second chunks with one-second overlap. Each signal interval is recorded incomplete before work and sampled only after the chunk succeeds. These low-resolution changes select a visual-model sample within each ten-second window, with uniform fallback when no strong change exists. Signals guide sample selection; they do not identify events or prove an event is absent. Captions remain sparse and retain source/model provenance. Video speech uses Apple Speech only when on-device recognition is supported and authorized; audio is exported to guarded internal temporary files in overlapping 45-second chunks, then timestamped passages and per-chunk coverage are stored with source/model provenance. Verified chunks are reused on resume and job progress advances per chunk. Missing permission, unsupported recognition, or a failed chunk leaves coverage incomplete. Automatic visual event outcomes, shot analysis, tracks, dense chapters, and best takes remain pending.

Manual chapter edits and deletion atomically journal corrections and inverse operations. Undo survives restart and marks restored evidence stale if its source revision changed. Decoder output, caches, databases, downloads, logs, and original mutations use protected-location checks; full application write tracing remains required.

See [NEXT_VERSION.md](NEXT_VERSION.md) for implementation boundaries and release gates.

## Typed exports (IPC v1.2)

Tool requests carry supported recipes or saved operation IDs. Preview pins file selection, source SHA-256, chapter snapshots, and destination names; execution rejects changed evidence and publishes new outputs without overwriting. Both engines store export relationships and persistent Undo receipts in the catalog. macOS photo decoding runs in a bounded engine subprocess with cancellation and parent-death checks. Rust currently uses bounded in-process image-rs decoding and reports cancellation unavailable. See TOOLS.md; the general resource scheduler, restart reconciliation, video tools, and native port toolbox remain pending.

Face backfill matches Vision landmarks by overlapping normalized bbox with an ambiguity check, then aligns all faces against a single per-image pixel buffer. SFace consumes raw RGB values and normalizes internally. Swift/Rust share deterministic alignment fixtures; identity accuracy and old-cache refresh remain separate gates.

## Initial local chat (IPC v1.3)

ChatService/commands::chat own local catalog_chat history. Retrieval reuses persistent FTS, exact user-edited event titles, and explicit time filters over timestamped catalog evidence; it returns evidence independently of inference. macOS queues bounded summaries on its existing loaded MLX container, with interactive priority and request-owned cancellation; it does not load models. Runtime remains serial for heavy work and is not yet a memory-budgeted multi-model scheduler. Rust exposes keyword/history parity and explicitly lacks generation. Native port panels, hybrid retrieval, and typed operation execution remain pending. See CHAT.md for exact limits. Legacy macOS ReadStore mutations for cleanup, People, naming, and organization remain exceptions to the intended sole-writer boundary and must move to engine operations before full acceptance.

Initial model admission and native residency leases are documented in SCHEDULER.md. Available memory no longer double-counts speculative pages. Native inference/load/unload ownership is exclusive and cancellable; this remains one heavy model lane, not parallel task-model routing. Rust startup admission is conservative host-memory sizing, not free-VRAM certification.

## Versioned face evidence (v22)

Canonical shared/catalog/v22.sql adds nullable weight, processing, and source-revision metadata without relabeling legacy vectors. New native refreshes and Rust scan results create model-separated 128-d catalog vectors and uncalibrated observations, synchronize person assignment and exclusion, and invalidate changed boxes. Native processing refreshes bounded batches with source and database revision checks; JPEG encoding happens outside the transaction and publication follows committed rows. Legacy clustering still consumes its older embedding table: full space isolation, durable rebuild/backlog scheduling, incremental identity assignment and held-out calibration remain required.

## Native video tools (IPC v1.4)

The existing export journal now admits a video/mp4 recipe at 1280 or 1920 pixels on macOS. Probing, decoding, export and output verification run in a cancellable engine subprocess. Inputs are restricted to single-video SDR containers with at most one audio track; unsupported tracks/HDR/alpha/protected content are rejected. External asset references are forbidden. Output validation runs before the original/derived transaction and collision-safe publication. The portable adapter advertises this capability as unavailable and revalidates saved recipes before touching outputs. See TOOLS.md for exact limits; broad media operations and port parity remain pending.

Face comparison rejects unknown or mixed model/processing namespaces, stale revisions and invalid 128-d vectors before persistence. Legacy person centroids lack provenance and cannot drive inheritance. Reclustering reuses stable identities transactionally and preserves named/unknown/offline rows and correction references. Explicit merges validate selections, transfer one complete name into an empty destination and roll back every SQL failure; they still delete source identities, so aliases/history remain pending. See FACE_CACHE.md for whole-pass refresh limitations and remaining incremental/calibration gates.


## Command-channel health (IPC v1.5)

`healthCheck(requestID:)` replies as `healthCheckResult._0` with the unchanged nonce and actual engine PID. It acknowledges command-loop responsiveness only, with no catalog access, queue admission, model loading or ready-state refresh. Request IDs contain 1–128 ASCII letters/digits/underscores/hyphens; invalid values produce `invalid_health_request` without a success reply or input echo.

Clients must install a waiter before flushing the command, then correlate nonce/PID against the captured process generation and retire old waiters on cleanup. Canonical DTOs and both engines now support the wire operation; the Windows lifecycle integration remains unfinished. A health reply does not prove storage, model readiness or full engine health.


Native `CatalogVectorIndex` preparation uses a persistent `catalogIndex` job alongside the existing snapshot/revision protocol. Job controls dispatch by kind; resumable/retry states do not require a visual model. Checkpoints report progress, while only verified snapshots plus authoritative SQLite history establish index state. One coalesced worker owns graph mutation; general resource reservations and concurrent model routing remain unfinished. See SCHEDULER.md.
