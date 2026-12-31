# FileID — Linux

GTK4 + libadwaita Rust app using the shared Rust engine over typed stdio IPC. The compiled UI exposes all six tabs plus Search & Moments, File Tools, and local evidence Chat. Deep Analyze currently reviews stored captions rather than running inference. This is a locally integrated parity slice, not complete macOS or release acceptance.

See [`CLAUDE.md`](./CLAUDE.md) for the full platform conventions, toolkit rationale, and TODO list.

## Build

```bash
sudo apt install build-essential libgtk-4-dev libadwaita-1-dev  # or distro equivalent
./build/build.sh
./dist/fileid/fileid-linux
```

### In-process model evaluation

To build the shared engine with FileID's own inference backend, run this from `platforms/linux`. Choose a fresh output directory.

```bash
FILEID_LINUX_OWN_LLM=1 FILEID_LINUX_DIST_DIR="$PWD/dist/owned" ./build/build.sh
```

This enables the engine's `own-llm` feature for supported GGUF models. The build does not fetch weights or stage a separate inference server. Leave `FILEID_LINUX_LLAMA_DIR` unset for this configuration. GTK and libadwaita still come from the host. The GTK Deep Analyze tab displays stored results. To exercise generation, use the engine IPC test below from the repository root with an existing local model.

```bash
# The directory must contain qwen3_vl_2b_instruct_gguf_q8_0/{model,mmproj}.gguf.
FILEID_CONFORMANCE_GGUF=/path/to/gguf-parent python3 -B shared/scripts/conformance.py \
  --engine platforms/linux/dist/owned/FileIDEngine --flavor rust --case describe-gguf-model
```

Check for one pass. A skip means the fixture did not run.

## Status

| Surface | Status |
|---------|--------|
| Shared engine | Builds and launches on Linux/WSL. Scans require `mobileclip_s2` (CLIP image encoder); face grouping (`arcface`, YuNet + SFace) is opt-in behind a note; real model-backed scans were not exercised without those bundles. |
| GTK app shell | Native dark window with gold brand palette, keyboard-accessible Library / People / Cleanup / Deep Analyze / Restructure / Settings navigation, folder picker, scan control, and live engine status. A missing-model scan error opens Settings with install guidance. |
| Library | Wired to read-only engine SQLite queries: filename/tag/text search, kind filters, image thumbnails, and image preview. Verified with generated files under an isolated XDG data directory. |
| Settings: scan models | Only the two required bundles are offered. Install sends user-initiated `prewarmModel`; engine events drive queued/progress/error/cancel/retry states. Installed status requires the engine registry's revision-keyed sentinel and full pinned-file SHA-256 validation in a background worker. An offline fake-engine fixture covered IPC and rejection of an unverified completion; no weights were downloaded. |
| People | Native SQLite-backed face cards with representative crops, active photo/face counts, photo detail, structured names, mark-unknown/hide/show, manual cluster merging, and engine-suggested merge review. Mutations use the real shared engine IPC writer and refresh from SQLite after confirmation. `Group photos by face` uses the engine's clustering command when ungrouped faces exist; no real model-backed clustering was exercised. Face reassignment is not exposed because the shared IPC has no `reassignFace` command. |
| Cleanup | Exact duplicate groups are verified with full-file SHA-256; visually similar image groups use indexed perceptual hashes and start with nothing selected. Native confirmation moves user-selected files to freedesktop.org Trash through typed engine IPC, with an in-app restore action for the last batch and a system Trash shortcut. Verification, empty, partial, loading, failure, and restore-conflict states are visible. Exercised with generated images, an isolated SQLite library, and staged GTK plus engine under WSL/Xvfb; no user library or model bundle was touched. |
| Search & Moments | Keyword, semantic, hybrid and seed-similarity retrieval using compatible persisted engine indexes; real text embeddings are requested when available, otherwise availability is explicit. Chapters support editing, corrections and Undo; index jobs expose current-contract controls. |
| File Tools / Chat | Supported image/chapter exports use preview/execute/history and accepted no-clobber recovery Undo. Chat retrieves stored People/event/time evidence with local history, not model-generated answers. Unsupported conversions remain explicit. |
| Deep Analyze / Restructure | Both compile and are reachable. Deep Analyze reviews existing captions; VLM downloads/inference remain unsupported. Restructure uses current-contract planning and confirmed Apply/Undo; paged/Sankey plans and cancellation remain unfinished. |
| Shell ops | Image thumbnails decode with `fileid-image`. Cleanup uses reversible XDG Trash metadata and no-overwrite restore on Linux; video thumbnails and other native Linux shell integrations remain unsupported/stubbed. |

October 10 local validation passed strict app/engine Clippy, 37 app tests, shared engine tests, real-engine GTK/Xvfb workbench fixtures and entrypoint smoke. Disposable index/export/Restructure probes also passed, including cross-device export recovery from `/dev/shm`. No real library or model bundle was modified. Changed parity files pass targeted rustfmt; whole-app formatting has existing drift in unrelated files. Native Linux/aarch64, GPU/model execution, output fidelity and large-library performance remain unverified; see [`shared/docs/NEXT_VERSION.md`](../../shared/docs/NEXT_VERSION.md).
