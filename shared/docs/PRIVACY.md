# Privacy — what we don't do

FileID is on-device software. Your photos, documents, faces, OCR text, EXIF, file paths, and folder structure stay on your machine. This document spells out exactly what FileID *does not* do, so the product proposition is verifiable rather than rhetorical.

It applies to both shipping platforms — Windows (Rust `fileid-engine` + WinUI 3 / .NET 10 app) and macOS (Swift/SwiftUI engine + app). Linux is deferred.

## What we do — Windows Store version

The Windows Store package, the MSI and the setup bundle include the Vulkan llama.cpp runtime. It is staged from a SHA-256-pinned release archive during packaging; the installed app does not fetch runtime binaries at startup.

Linux packages (Flatpak, AppImage) build `llama-server` from a SHA-256-pinned llama.cpp source archive at packaging time, with a FileID patch that disables llama.cpp's outbound HTTP client (model download, remote media URLs, router proxy). The installed app never fetches it, and it serves only on loopback with a per-launch API key.

The Windows Store app downloads model files only from `huggingface.co`, only after you choose to install a model. FileID verifies pinned model hashes where the model registry provides them. Your selected model and download size may be visible to your network provider as ordinary HTTPS traffic. Requests do not include your file contents, filenames, folder paths, or search history. Installed models work offline.

FileID reads only files and folders you select or explicitly ask it to scan. Indexes, tags, face embeddings, OCR text, and analysis results remain in FileID's local data directory. The app does not send that data to FileID or other servers and does not include analytics, crash reporting, background update checks, or license-server checks.

## Everything runs on your machine; you only download models

Every feature works from what is installed plus the models you choose to download. Scanning, tagging, search, faces, PDF and audio reading, video previews, Describe Files and Chat all run in the engine and the runtimes packaged with the app; nothing is sent to a server to be processed. The one network client is FileID's own HTTP/1.1 client (`shared/crates/fileid-http`, over rustls with certificate pinning), and it is used for two things: downloading models from `huggingface.co` after you ask, and talking to the local model runtime on `127.0.0.1` with a per-launch key. Its redirects follow only `https` targets on `huggingface.co` and `hf.co`, at most 10 hops, and drop the authorization header when the host changes. CI checks that no new host, socket or process appears outside the reviewed files (`check_runtime_egress.py`) and scans every shipped binary for telemetry strings.

## How to verify

- **Source audit.** The engine's only outbound-HTTP code is `platforms/windows/src/engine/src/downloader.rs` (Windows, Rust) on top of `shared/crates/fileid-http` and the same Rust downloader on macOS (the Mac app has no network code of its own; it asks the helper to download). Every URL the downloader hits comes from the SHA256-pinned manifest in `shared/docs/MODELS.md`. The call sites are explicit and short.
- **Source URL allowlist (CI gate).** CI scans every `.rs` / `.cs` / `.xaml` / `.swift` source file for any `https?://` URL and fails the build if a host isn't on the allowlist (the five hosts above, plus XAML namespace URNs that are never resolved). A contributor can't silently add a download site, telemetry endpoint, or analytics URL. See `.github/workflows/windows-engine.yml` and `macos.yml`.
- **Telemetry-string scan (CI gate, release blocker).** CI scans every shipped binary — the engine `.exe`, the app `.exe`, and every bundled `.dll` — for a deny-list of 26 telemetry/crash-SDK strings (including the endpoint and queue path of the uploader in official ONNX Runtime 1.29+ builds), in both ASCII and UTF-16. Zero hits required. The identical list runs in all three workflows (`windows-engine.yml`, `windows-app.yml`, `macos.yml`) and in the release script `platforms/windows/build/publish-bundle.ps1`. A build containing a forbidden string cannot ship.
- **ONNX Runtime's own telemetry.** Official ONNX Runtime builds can collect usage events for Microsoft: from 1.29 on, an uploader on macOS and Linux; on Windows, ETW events. FileID ships no ONNX Runtime on any platform: the shared engine, the CLI, the TUI, the Linux app and the Mac app run their models on `fileid-nn`, FileID's own runtime (no telemetry code), and the Windows packages no longer carry `onnxruntime.dll` or `DirectML.dll`. The Mac app (the `FileID` binary and its shared Swift modules) links no ONNX Runtime, which CI checks on the built binaries. No FileID code links ONNX Runtime at all: the Swift engine that did (built only as a conformance test peer, never shipped) is gone. `check_binary_privacy.py --ort-runtime <library>` still loads a runtime with FileID's settings and fails if it writes anything or makes a network connection; the telemetry-string scan above covers every shipped binary.
- **Network capture.** Run FileID with Wireshark / Fiddler / mitmproxy attached. The only packets you'll see are the downloads listed above, when you trigger them, plus their TLS handshakes. Idle FileID = zero packets.
- **Offline check (macOS).** `shared/scripts/check_offline_capture.py` runs the engine, CLI and TUI through the user flows with every network attempt denied and recorded, and fails on anything but a model download you asked for. See below.
- **Path redaction in logs.** Even local logs redact user file paths before they're written: `redact_path_for_log(...)` (Rust engine), `PathRedactor.Redact(...)` (Windows app), `redactPathForLog(_:)` (macOS). Each keeps only the last one or two path components (`…/Vacation/IMG.jpg`), so the username and folder layout never reach the log. The single exception is FileID's **own** state tree (`%LOCALAPPDATA%\FileID\…` / `~/Library/Application Support/FileID/…`), which passes through verbatim because those paths are structural, useful for debugging, and the passthrough is anchored to the resolved root so no user path can ride along. One residual: `engine-stderr.log` (macOS) captures raw third-party library diagnostics (MLX/Metal/ONNX) rerouted off the IPC wire — those libraries occasionally print paths and are outside our redaction reach; the file is local-only and never leaves the machine, like every other log.

## Offline check (macOS)

The check runs every process under `sandbox-exec` with a profile that denies all network connections and binds. Each denial is tagged for the unified log, and by default a connection over IP or to the DNS resolver also kills the process at once, so a missed log line cannot hide an attempt. Every process also gets an HTTP proxy setting that points at a local recorder. The recorder notes each destination host, answers 403 and forwards nothing. Before and after the flows, controls prove the profile is enforced: curl to example.com must be denied and logged, curl to an IP must be killed, curl through the proxy must be recorded, and the engine's own model download without the proxy must be stopped. If a control fails, the check fails.

Flows: a cold scan with models, a full and an unchanged rescan, text, tag, semantic and similar-image search, People (cluster, name, merge, revert, review), Cleanup (look-alikes, takes, ranking), Moments, Deep Analyze and Chat (no VLM or LLM installed, so they refuse), rename suggestions and renames, File Tools export, remux and undo, video thumbnails, tags, Organize plan, apply and undo, Settings-style commands (models, roots, status, face grouping accept and remove, wipe). Then the CLI (scan, rescan, `scan --models`, search, similar, info, people, dedupe, restructure plan and apply, models list) and the TUI (every tab, search, a scan from the folder browser). Last, model installs into an empty folder: `fileid models download`, the engine's prewarm and the TUI's `D` key. Every destination they try must be huggingface.co or hf.co.

Run it on a scratch copy of a few hundred mixed files and a scratch copy of the models (never the folders of a real install):

```bash
python3 shared/scripts/check_offline_capture.py \
    --engine <release FileIDEngine, or FileID.app/Contents/MacOS/fileidd> \
    --cli <release fileid> --tui <release fileid-tui> \
    --library <test files> --models <scratch model copy> --work <new scratch folder>
```

Exit 0 means no attempt; 1, an unexpected attempt (the report names the phase, step and process); 2, a control failed; 3, a flow could not run. `--log-only` keeps processes alive and lists every logged attempt. The report is `<work>/offline-report.json`.

Result on 2026-12-11 (M1 Pro, macOS 27.2, release builds of `main` at `07958b28d`, 351 files copied from a real library plus every fileid-nn model): **no network attempt** in any flow. The shared engine, CLI and TUI ran 58 of 58 steps and the app-hosted `fileidd` (with `FileIDAppleKit`: Vision, ImageIO, AVFoundation) 38 of 38; no process was killed, nothing was denied and the recorder saw no request outside the install phase. The installs tried only `huggingface.co:443` (18 attempts from the CLI, the engine and the TUI; 6 from `fileidd`), and every control passed before and after. Not covered: the SwiftUI app process itself (not run; agents cannot drive its windows), a Deep Analyze or Chat run with an installed VLM or LLM, and Windows and Linux.

## Where data lives

| Platform | Database | Logs | Models | Thumbnails | Face crops |
|---|---|---|---|---|---|
| Windows | `%LOCALAPPDATA%\FileID\fileid.sqlite` | `%LOCALAPPDATA%\FileID\logs\` | `%LOCALAPPDATA%\FileID\Models\` | `%LOCALAPPDATA%\FileID\thumbs.cache\` | `%LOCALAPPDATA%\FileID\face_crops\` |
| macOS | `~/Library/Application Support/FileID/fileid.sqlite` | `~/Library/Application Support/FileID/logs/` | `~/Library/Application Support/FileID/Models/` + `Models/huggingface/` (older Developer ID installs: `~/Documents/huggingface/models/`) | `~/Library/Application Support/FileID/thumbs.cache/` | `~/Library/Application Support/FileID/face_crops/` |

The engine owns the SQLite WAL database (append-only migrations, one chain for every platform). Downloaded VLM weights cache under `%LOCALAPPDATA%\FileID\Models\HuggingFace\` (Windows); macOS caches them under `Application Support/FileID/Models/huggingface/` (the sandbox container in the Mac App Store build); a Developer ID install that already holds models in `~/Documents/huggingface/models/` keeps using it.

Uninstalling deletes the binaries. The user-data directory is intentionally **not** auto-deleted on uninstall — we don't want to surprise-wipe a multi-GB model + thumbnail cache. Clear it explicitly: `scripts/wipe_local_state.sh` on macOS, or delete `%LOCALAPPDATA%\FileID\` on Windows (a one-click Settings button is planned).

## What we promise about future versions

- These guarantees apply to every shipping build. No "minor exceptions" for "anonymized opt-in metrics later." If we ever decide telemetry is necessary, it requires a major version bump and a banner-level disclosure on first launch.
- The CI telemetry-string scan and source-URL allowlist are part of the release process. A build that trips either gate cannot ship.
- No third-party SDK gets added without an explicit privacy review documented in `shared/docs/DECISIONS.md`. The dependency lockfiles (`Cargo.lock`, `Package.resolved`, `Directory.Packages.props`) are reviewed for new transitive deps.

## What we *can't* promise

- **The OS sees your files.** macOS Spotlight indexes paths whether or not FileID talks to it; Windows Search may observe FileID's file activity through modification timestamps. We don't control the OS.
- **Face grouping is opt-in.** FileID does not download a face model, detect faces for People, or store face vectors until you open the Face grouping card and confirm its note. The note says the face model was trained by its authors on public research datasets whose terms do not clearly allow commercial use. The model runs only on your device; face vectors, people and names stay in the local database. Removing face grouping in Settings deletes the face models, every stored face vector, person and name, and the saved face crops; your photos are not touched. Your confirmation is stored only on your device.
- **Downloaded weights are governed by their upstream license.** The weights are static files — they don't phone home — but the HuggingFace download itself is observable to your network operator (it's a CDN GET). A network operator could see, for example, "this IP downloaded Qwen2.5-VL-7B." FileID's role ends once the file is on disk. Use a VPN if that's a concern.

If you find behavior that contradicts anything in this document, file a GitHub issue — it's a release blocker.
