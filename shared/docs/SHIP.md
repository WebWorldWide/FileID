# FileID — Ship readiness (v1.0)

## 2026-12-02 Where the release stands

Not release-ready. Since 2026-11-15 the code has moved toward a leaner, owned stack, and these are the facts that bear on shipping, checked against `agent/integrate`:

- **Models only.** A user should download only models. Windows x64 now carries the pinned llama.cpp Vulkan runtime in the Store package, the MSI and the setup bundle (the ARM64 MSI has none until an ARM64 archive is pinned). The Mac bundle fails to assemble without `mlx.metallib`. No package carries pdfium: Windows draws PDF pages with Windows.Data.Pdf, the Mac with PDFKit, and Linux describes a PDF from its scanned page picture or its text (`fileid-pdf`). Video: mkv, avi and webm with H.264, HEVC, Motion-JPEG or VP8 get Mac previews from `fileid-video`; mpg, wmv, VP9 and AV1 do not, and no FFmpeg ships (`check_release_licence_scope.py` forbids it). The in-process MP4/MOV stream-copy runtime is not on this branch yet.
- **Commercially clean.** Every default weight is Apache-2.0 or MIT. The face models (YuNet, SFace) are the open exposure, because of their training data; face grouping is an opt-in download behind a note the user confirms. The personal face adapter (catalog v42) is off by default. CUDA redistribution is deleted. `DECISIONS.md` 2026-12-01.
- **Lean stack.** Engine closure 235 crates (387 before), binaries stripped by `shared/scripts/strip-release.sh` and checked by `check_binary_stripped.py` (Mac engine 40.9 MB, CLI 30.4 MB, TUI 28.5 MB). Numbers per component: `STATE.md` 2026-12-02.
- **Contract.** IPC 1.33.0 on this branch; the catalog is schema v42.
- **Still not seen or done.** Nothing on Windows or Linux has run on real hardware; the Mac signed build is not notarized (the `fileid-notary` profile exists, the run is the owner's); TestFlight upload; the Windows Authenticode certificate; the offline network capture on Windows and Linux; README screenshots. The list is `NEXT.md`.
- **Privacy, measured on macOS.** `check_offline_capture.py` (2026-12-11) ran the release engine, CLI, TUI and app-hosted `fileidd` through every user flow with the network denied and recorded: no attempt except the user-started model download, which went only to huggingface.co. Not yet run: the SwiftUI app process, and Deep Analyze or Chat with a model installed (`PRIVACY.md`).

## 2026-11-19 Throughput: ≥140 files/s is the Mac target, not a cross-platform claim

≥140 files/s is the target for the macOS Apple-native scan path (ImageIO decode, Vision, MLX CLIP/RAM++). Windows and Linux run the portable CPU path (`fileid-image` decode, `fileid-nn`), which has not been measured on Windows or Linux hardware and is not held to that number.

What the portable path measured (acceptance lane F, 2026-11-18): the portable pipeline (`FILEID_APPLE_SCAN=0`, CLIP on tract, no RAM++) on an M1 Pro (10 cores, 16 GB), on a shared machine at load average 17–40, scanned 200 large Sony JPEG/ARW originals in 19.7–24.1 s, about 8–10 files/s. Decode alone cost 390–470 ms per file, 4–9× the ImageIO decode of the same files (52–133 ms), and is the ceiling. With RAM++ on tract the cost is about 2.5 s per image and 4.3–4.9 GB of memory, so the portable scan skips RAM++ below 11 GiB installed and tags with CLIP scene tags. The Mac path in the same lane scanned 300 of the same originals in 56.6 s (about 5 files/s, load 30–39), so no run on these 24 MP originals came near 140 files/s on either path. The timings are indicative only (shared machine); the memory figures are the trustworthy ones. No Windows or Linux throughput is claimed until it is measured on that hardware.

## 2026-11-15 Where the release stands

Not release-ready, and closer than it has been. What is true today:

- **Code.** All three desktop apps, the CLI and the TUI are on `main`, and every workflow is green on `main` itself, including `Windows app (.NET)` on the self-hosted runner, which had failed on every push since at least 2026-11-07.
- **Mac, engine.** The Mac app runs only the shared Rust engine; the Swift engine and ONNX Runtime are deleted, and App Store builds bundle `fileidd` too. The evidence-backed checklist for the Mac release, with its open owner steps, is `MAC_PRODUCTION_CHECKLIST.md`. The App Store build still needs a TestFlight sandbox run (it passed a local App Sandbox check).
- **Mac, package.** A Developer ID signed release candidate of the current source exists (`v0.2.0-rc1`, not notarized) and passes every signature, privacy and layout check. Notarization needs the owner's notary credentials; the TestFlight build needs the App Store Connect key and the provisioning profile.
- **Not seen.** Nothing on Windows or on a Linux desktop has been seen on a screen since the 2026-11-12 audits; the WinUI app is only compiled by CI. On the Mac, sheets, hover states, playback and drag and drop have not been seen, and nothing has been seen on the signed build.
- **Not signed.** No signed package exists for Windows.

The single list of what is left, split into owner-only and agent-doable work, is `NEXT.md` "Production to-do (2026-11-14)"; the Mac's release steps are in `MAC_PRODUCTION_CHECKLIST.md`. The dated checkpoints below are history; where they disagree with this section or with NEXT, the newer text is right.

## 2026-11-06 Linux llama.cpp runtime packaging

Linux packages build `llama-server` from the pinned llama.cpp b12774 source archive (SHA-256 checked, outbound HTTP client patched out, CPU with run-time-selected ggml CPU variants) via `platforms/linux/build/build-llama-runtime.sh`; the Flatpak installs it at `/app/lib/fileid/llama.cpp`, the AppImage at `usr/bin/RuntimeBundles/llama.cpp`. The Flatpak CI job builds it in the offline sandbox and runs `--version` and a model-free outbound-HTTP probe inside the runtime; a separate CI job builds CPU and Vulkan variants on Ubuntu. Not yet done: a model-backed Deep Analyze run on native Linux hardware, the native AppImage build, aarch64, AUR/Nix bundling, and a Vulkan package after a real-GPU check. Locally verified only on macOS (pinned archive and file hashes, patch, configure and build of the same source, outbound probe against patched and unpatched builds).

## 2026-11-05 Signed App Store package

`scripts/testflight.sh --package-only` (release build with `-DFILEID_APP_STORE`, Apple Distribution signing, embedded provisioning profile, installer signing) produced `platforms/apple/dist/FileID-0.1.2-1434.pkg` (102 MB) with strict `codesign --verify --deep` and `pkgutil --check-signature` passing. Not uploaded: uploading to App Store Connect and every App Store Connect decision listed below stay with the owner.

## 2026-11-05 Sandboxed App Store build, run end to end

The App Store flavor (`-DFILEID_APP_STORE`, debug) was assembled, given the bundle id `com.fileid.app.sandboxtest` so it got its own container (never the real catalog or a future App Store install), signed ad hoc with `FileIDAppStore.entitlements` and the engine with `FileIDEngineAppStore.entitlements` (sandbox + inherit), and driven through the UI. Verified under the sandbox: app and engine launch and the catalog, logs and models live in the container; the welcome sheet downloads a model from Hugging Face (Faces, 39 MB) into the container (network client entitlement); the folder picker grants access and a 224-file mixed library (HEIC, JPEG, PNG screenshots, MOV, PDF, DOCX, TXT) scans; after quitting and relaunching, access comes back from the saved bookmark (thumbnails load, Rescan indexes 29 new files); Cleanup's Move to Trash puts a duplicate in the real `~/.Trash`; File Tools exports a photo through the engine's worker process into a separately chosen folder (destination bookmark) and Undo moves it into the container's `ExportRecovery`; no sandbox denials in the system log and no error lines in the app or engine logs; the engine refuses a root it has no grant for (0 files). Fixed: the export destination panel had no message and an "Open" button, and could not create a folder; it now says where the copies go, offers "Save Here", and allows New Folder. Not exercised here: Organize Folders moves (the test library was already tidy), Describe Files renames (needs the 5 GB model), Chat folder actions, Finder tags. Seen while testing, not a sandbox issue: after the newly signed engine's first launch (which compiled Vision's text model, ~50 s), careful text reads failed intermittently (IOSurface creation errors from the Neural Engine runtime) in that engine and in unsandboxed engines started while it stayed running, whose warm-up also took ~50 s instead of ~0.24 s; the breaker paused careful reads and fast reads continued, as designed. Once that app quit, the same unsandboxed scan was back to normal (warm-up 242 ms, 6.2 s vs 61 s, no failures), and an idle engine that had not just compiled did not cause it. Worth watching after updates on users' Macs; nothing in FileID's code was found to fix.

## 2026-11-03 Mac App Store readiness audit

Added `platforms/apple/Resources/PrivacyInfo.xcprivacy` (no tracking, no collected data; required-reason APIs declared against the calls actually found in app/engine/shared code: UserDefaults CA92.1, file timestamps 3B52.1 + C617.1, disk space E174.1 + 85F4.1, system uptime 35F9.1). Previously no manifest existed anywhere in the repo. `assemble_app.sh` now copies it into `Contents/Resources` and lints it (reviewed script digest refreshed in `check_bootstrap_supply_chain.py` and its test with the owner's approval; verified an assembled bundle contains it).

Already in place: sandboxed entitlements for app and engine (`FileIDAppStore.entitlements`, `FileIDEngineAppStore.entitlements`, engine inherits), `scripts/testflight.sh` (release build with `-DFILEID_APP_STORE`, hardened-runtime signing, `productbuild`, `altool` upload), `NSSpeechRecognitionUsageDescription` plus folder usage strings in both Info.plists, bundle `com.fileid.app` registered (App Store Connect 6818813859, TestFlight 875 validated 2026-10-08). Local signing material present: Apple Distribution and 3rd Party Mac Developer Installer identities, and `FileID_macOS_App_Store.provisionprofile` (team RSDJXF7DXN, app id RSDJXF7DXN.com.fileid.app, expires 2027-10-02).

Not done and why: no new package was built or uploaded this session (a release MLX build would distort the running benchmarks, and uploading is the owner's call). Owner decisions before submitting: export-compliance answer (`ITSAppUsesNonExemptEncryption` is not set in Info.plist; the app uses HTTPS to huggingface.co and CryptoKit hashing only, so `false` is the likely answer, but it is the owner's legal declaration), the App Privacy "Data Not Collected" questionnaire, age rating, screenshots, support/privacy URLs, and review notes explaining that models are downloaded on request from huggingface.co and run locally. `swift build -c release -Xswiftc -DFILEID_APP_STORE` and `bash scripts/testflight.sh --package-only` should be run once on a quiet machine to confirm the sandboxed build still compiles and signs.

## 2026-11-04 Mac App Store sandbox pass

The App Store flavor (`swift build -Xswiftc -DFILEID_APP_STORE`) compiles. Entitlements match what the app does: sandbox, user-selected read-write, app-scope bookmarks and network client (Hugging Face model downloads); the engine is sandboxed with `inherit` only. Two sandbox-only bugs fixed: (1) Chat folder actions ("scan my Downloads") resolved folders from `HOME`, which in the sandbox is the app container, and then scanned without a user grant; folders now resolve through the real home (`UserHome`), and in the App Store build the picker opens on the proposed folder so one click confirms and grants access. (2) Both "Open Trash" buttons opened the container's Trash; they use the real `~/.Trash`. Still unverified: a signed, sandboxed release bundle run end to end (`scripts/testflight.sh --package-only`), which needs a quiet machine for the release MLX build.

## 2026-10-13 platform integration checkpoint

PR #238 consolidates the Store, Windows, Linux, and native Mac follow-ons. The separate source branches passed their Windows and Linux VM suites and the benchmark harness; combined hosted CI, signed-package runtime checks, and the release gates below remain open. The owner deferred macOS local verification. This checkpoint does not certify a production release.

## 2026-10-13 shared-engine and Store integration review

PR #235 passed all 16 exact-head checks and merged into `main` at `347f7e64`; exact-main CI is pending. Store integration draft PR #238 targets `main`; Linux Rust/GTK, Windows .NET, and Windows Rust development suites pass, while hosted checks and native runtime acceptance remain open. Neither integration has signed cross-platform runtime acceptance. Production release still requires the native Store/Flatpak/Mac signed packages and legal, hardware, model, fidelity, performance, privacy, and crash-recovery gates listed below and in `NEXT_VERSION.md`.

## 2026-10-13 portable video development checkpoint

Mac, Linux, and Windows now have source-preserving fit-and-pad H.264/AAC export paths, with native Linux/Windows File Tools controls for an available local media runtime. The pinned LGPL FFmpeg/OpenH264 Linux and Windows x64 development bundles rebuild from fresh verified source trees, carry source/license records, and pass binary privacy and staging checks. Native Mac Xcode suites and scratch app launch passed; signed package acceptance was deferred by the owner after SSH Keychain signing failed. Linux passed 420 engine and 38 GTK tests, strict Clippy, staged bundle and Xvfb startup; stop tests killed/reaped FFmpeg and removed a partial output, and a parent-death test stopped its child. Windows passed 444 Rust, 51 IPC, and 432 App tests, strict Clippy, a zero-warning WinUI solution build, generated video/padding and catalog export/Undo with the clean-source native runtime, engine IPC capability, and interactive app and File Tools startup. A Windows job-closure test stopped its child; the interactive check caught and fixed early capability-listener disposal. This is a development checkpoint, not a release-ready media package. Release requires signed per-platform distribution, LGPL and codec patent review, independent license audit, offline network capture, full engine-crash/restart recovery, held-out fidelity and performance checks, ARM64 coverage, physical GPU/NPU checks, complete native controls, exact-head/main CI, and the remaining `NEXT_VERSION.md` milestones. PR #234 merged into `main` at `5a7ef8cb` after 18 exact-head checks; exact-main and release acceptance remain open.

## 2026-10-08 21:18 CDT merge/release checkpoint

Mac fit-and-pad video export is merged in PR #232 at `3df088db5ef1c73a4cc51c32a8e61ce5b07680e7`; all 19 exact-head checks passed. Eight exact-main workflows are still pending, so merged-main CI is not yet certified. This is a partial next-version capability, with tracked reframing, stabilization, enhancement, portable video parity, and the remaining quality/hardware gates still open. App Store Connect still shows **No Builds** for TestFlight upload 875 at 21:18 CDT; tester installation, packaged acceptance of current source, metadata/compliance, and App Review remain unverified. Adlon is read-only example data.

## 2026-10-08 Mac video frame checkpoint

Native Mac File Tools adds 9:16, 16:9, 1:1, and 4:5 fit-and-pad exports to existing H.264/AAC conversion, with source-preserving staged export/Undo and generated media validation. This is one production-capable format behavior, not the full auto-reframing request: tracked subject crop paths, safe areas, stabilization, AI photo/video enhancement, broader format fidelity, and portable video adapters remain release gates. The uploaded TestFlight build 875 predates this change; do not claim it contains framed export. Exact-head/main CI and packaged sandbox acceptance remain required.

## 2026-10-08 19:58 CDT release gate

Xcode uploaded signed FileID 0.1.1 (875), but authenticated App Store Connect still shows **No Builds** in TestFlight and no selectable distribution build. Processing/ingestion and owner installation are unverified, so TestFlight is not ready. The App Review sign-in-required setting is saved off; the version is saved for manual release after any approval. Screenshots, product copy, support/review contact, content-rights/age data, and export-compliance classification need accurate completion before App Review. Do not submit or publish by inference. If the build remains absent 24 hours after its 12:53 CDT October 8 upload, follow Apple's build-processing support path. The next-version quality, hardware, model, and distribution gates below remain open; Adlon remains read-only example data.

## 2026-10-08 evening validation checkpoint

The compact macOS runtime and opt-in model candidate are merged at `bec145e55f99bc0ad8ef72314150fcab72e7dfc6`. All eight exact-commit CI workflows passed, including Adlon Windows engine x64/ARM64 native/ARM64 cross-build. This is a development checkpoint, not the next-version release: the 2B model has no downloaded weights or inference benchmark, and many feature and hardware gates below remain open. App Store Connect still shows no TestFlight build after Xcode uploaded 0.1.1 (875); do not claim tester installation or sandbox acceptance until Apple exposes a processed build and it runs. Adlon remains read-only example data.

## Compact macOS VLM candidate (2026-10-08)

The opt-in Qwen3.5 2B model and MLX Swift LM 3.33.0 runtime compile with the macOS app and engine. A revision-matched Metal library builds, and an isolated debug app/engine bundle launches. This does not clear the model release gate: run actual local inference on rights-cleared positive/negative/uncertain media, compare it with the incumbent on identical fixtures, measure memory and latency under background load, and validate packaged sandbox behavior. Keep it out of automatic recommendations until those results pass. No model weights are bundled, and Adlon remains read-only example data.

## Related-take proposal checkpoint (2026-10-08)

IPC v1.11 adds read-only visual grouping proposals among selected search results. Local Swift, pinned Rust, and GTK suites and strict Clippy pass; C# and hosted CI remain the merge gate. This is a usability step toward Best Takes, not the release target: no calibrated broad-event detection, catalog-wide grouping job, held-out eight-category ranking benchmark, or GTK/WinUI review UI exists yet. Apple still must expose uploaded macOS build 875 in TestFlight before installation or sandbox acceptance can be claimed. Keep the broader conversion, face, search, chat, privacy, hardware, and distribution gates in this file open.

## Internal testing availability (2026-10-08, 13:08 CDT)

FileID 0.1.1 (875) uploaded through Xcode and passed App Store Connect validation, but Apple had not exposed a build to TestFlight at the latest check. The existing group contains only the owner's Apple account and shows **No Builds Available**. Tester install and sandbox runtime acceptance remain open gates. All three unusable Developer API keys are revoked; zero active team keys remain.

## TestFlight build 875 checkpoint (2026-10-08)

Xcode Organizer App Store Connect validation passed and uploaded signed FileID 0.1.1 (875) using the signed-in Apple team. The local installer is `platforms/apple/dist/FileID-0.1.1-875.pkg` (SHA-256 `886f10c6c944476e5ee281168915f72b4b51bf622dc01f149e44ef79410cdf27`). The previous 874 validation identified missing `LSApplicationCategoryType` and two root-only readable bundle files; both were corrected in packaging before build 875. TestFlight showed **No Builds** immediately after upload at 12:58 CDT, so processing and tester availability are open gates. This upload is from the PR #227 source, with exact-head/main CI still to be verified.

## Best-take review checkpoint (2026-10-08)

Mac and shared Rust now support manual event groups, desired-outcome feedback, preference, correction/Undo, and honest recommendation abstention under IPC v1.10; Mac has a native review window. Automatic broad best-take detection, measured event accuracy, native GTK/WinUI review controls, and the remaining conversion/media/hardware gates are open. The 4B model fixture did not pass memory admission on the 16 GB Mac, so no recognition quality is claimed. Updated signed Mac package `FileID-0.1.1-874.pkg` passes installer and extracted-app signature checks; TestFlight still has no uploaded build because the replacement Apple team key's one-time download did not reach local storage.

## Signed Mac package checkpoint (2026-10-08)

PR #225 is merged at `4e3d708a0bcfa153714ddb3d772f9d52d8294fe1`. Exact-main package `platforms/apple/dist/FileID-0.1.1-867.pkg` passed installer and extracted-app signature checks and a real sandboxed internal-fixture scan/search. App Store Connect has no TestFlight build yet: its one-time API-key download was not delivered by the in-app browser. All eight exact-main CI workflows passed, including Adlon guest Linux/Windows jobs; see `AGENT_HANDOFF.md` for run IDs and upload recovery. This checkpoint is not a release or completion of the next-version gates.

## Next-version checkpoint (2026-10-08)

The isolated Mac fixture now verifies native scan completion, timestamped manual chapter editing, document-content chat retrieval, and original-preserving photo enlargement/Undo. Swift and Rust suites, pinned Rust lint, and actual cross-engine catalog/chat/tool probes pass locally. This is a functional checkpoint, not release acceptance: model-backed accuracy, best takes, stabilization/enhancement/reframing, broad formats, native Linux/Windows execution, strict offline egress, protected-source write tracing, and the 100,000-file/16 GB performance targets remain open. The visual-model test requires explicit rights-clear frames and suitable available memory; default tests skip it. TestFlight has no uploaded build yet.

## Mac TestFlight scaffold (2026-10-03)

`com.fileid.app` and macOS App Store Connect record `6818813859` are registered; internal TestFlight group `FileID Internal Testers` exists with no testers/builds and automatic distribution disabled. Dedicated sandbox entitlements, separate persistent app and implicit-scope IPC bookmarks with bounded engine access leases, app-container model cache, and `platforms/apple/scripts/testflight.sh` are implemented. The local Mac App Store profile and Apple Distribution / Mac Installer Distribution identities are installed, and a signed package passed strict deep verification and installer signature checks. Apple’s API-access acknowledgment is accepted. Team-key creation was authorized, but browser delivery of the one-time `.p8` repeatedly failed; see the newest checkpoint. No build has been uploaded, no testers have been added, and sandbox runtime acceptance is open. See `NEXT.md` and `AGENT_HANDOFF.md` for exact continuation.

## Native persistent search checkpoint (2026-10-02)

Native Library hybrid/similarity IPC and persistent CLIP snapshots/deltas use catalog v23 provenance, SQLite epochs, restart/divergence checks, durable index jobs. PR #201 added progress, pause/cancel/retry and interruption recovery; its eleven checks, 466 native tests and actual-process recovery fixtures passed on merged head. PR #203 adds process-local memory/CPU/I/O admission to Mac catalog indexing and DeepAnalyze work, including resident-model memory claims. Exact-head and merged-main macOS/policy checks passed, as did Adlon Linux and Windows app/engine runs; see STATE.md for runner identities and run IDs. The scheduler still does not cover every heavy file pipeline, separate Apple GPU/ANE budgets, multiple resident models, or full release acceptance. Real 100,000-file latency, text/catalog indexes, person/event filtering, calibrated accuracy, hardware tests, offline network capture, six existing runtime-egress blockers, broader Windows app service-test discovery remain open.

## Latest Mac checkpoint and runner acceptance (2026-10-02)

PRs #195/#196 integrate verified CLIP compatibility and native graph/snapshot groundwork; all 450 native tests pass. Both PRs passed their exact-head checks and fresh merged-main Mac/policy validation. All nineteen health merged-main checks passed, including Adlon Linux/Windows and the genuine zero-skip 48-test IPC gate. Full legacy Windows service tests, physical hardware and the remaining `NEXT_VERSION.md` gates remain open. No release was published.

## Current owner priority and retrieval gate (2026-10-02)

Complete the Mac next-version implementation first; new Windows/Linux implementation and physical acceptance are deferred until the owner works on the PC. Verified CLIP cache identity is a prerequisite, not completion of the persistent search-index gate. Native accuracy, broad best-take evaluation, conversion fidelity, physical hardware, strict offline egress, signing and all remaining `NEXT_VERSION.md` acceptance gates remain open.

## 2026-10-02 — CI infrastructure checkpoint, release still blocked

Reviewed main Linux and Windows builds route to repository-scoped Adlon runners on separate existing CI guest disks; PRs, macOS and native Windows ARM64 remain hosted. See CI_RUNNERS.md for exact service accounts, completed results and the capacity/compiler fixes. Corpus /srv/data remains unmounted and untouched. No release was published for this runner setup.

The Windows app workflow's passing packaging jobs currently skip both suites because of a doubled relative Tests path. Full app-test acceptance is therefore still blocked. An archived repair restores strict TRX execution but exposes missing safety APIs; complete it and require every suite, analyzer/format and native gate before release. The broader feature, model/hardware, held-out accuracy, fidelity, privacy and signing gates in NEXT_VERSION.md remain open. Recovery tags are backups, not release approval.

> The v1.0 release-readiness inventory. Tracks what's done, what's left, and the
> bar each piece is held to. Not a session log — for *what happened* see
> [`STATE.md`](STATE.md); for *what's next* see [`NEXT.md`](NEXT.md); for *why*
> see [`DECISIONS.md`](DECISIONS.md).


## Next-version release status (2026-10-01)

The next-version branch is not release-ready. Its implemented foundation and unfinished features are tracked in [NEXT_VERSION.md](NEXT_VERSION.md). Native macOS catalog/manual-marker UI and sampled timeline jobs and initial local chat/photo/chapter exports do not establish automatic chapters, best takes, full conversion/enhancement, hybrid conversational search, or port parity. The existing notarized v0.1.0 release remains separate from this work.

Block release until all accepted feature milestones, held-out accuracy tests, 100,000-file search/interactive-contention benchmarks, original/derived output fidelity, protected-source write tracing, offline network capture, exact dependency/model distribution review, native platform builds, hardware acceptance, signing, and hosted CI pass. Record measured results; do not present proposed targets as achieved.

## What FileID is

An on-device, privacy-first AI file organizer — tag, dedupe, restructure, rename
tens of thousands of files locally. Three desktop apps, plus a CLI and a TUI:

- **macOS** — SwiftUI app, the visual + UX reference. Developer ID builds run the
  shared Rust engine only (Apple ML through in-process Swift adapters, MLX inference,
  fileid-nn for ONNX models); there is no Swift engine. App Store builds bundle the same
  engine.
- **Windows** — shared Rust engine (`fileid-engine`) + WinUI 3 / .NET 10 C# app.
- **Linux** — shared Rust engine + GTK4 / libadwaita app (Flatpak first).

App and engine talk newline-delimited JSON over stdio (IPC 1.33.0); the engine owns
a SQLite WAL catalog (schema v42, written by the
shared Rust engine through fileid-sqlite).

## Non-negotiables

These hold for every shipped feature, on every platform.

- **No telemetry, ever.** No analytics, no crash reporting, no update pings, no
  download instrumentation. The only network egress is user-initiated model
  downloads from `huggingface.co`. CI scans the shipped binaries for telemetry
  strings as a release blocker. See [`PRIVACY.md`](PRIVACY.md).
- **Apache-2.0.** Root `LICENSE`. Every weight FileID downloads by default is
  Apache-2.0 or MIT — no non-commercial or research-only models in the core
  feature set (see [`MODELS.md`](MODELS.md)). The project is free to be
  open-sourced *and* commercialized without a licensing blocker.
- **Performance is a feature.** Match or beat the macOS pipeline on comparable
  hardware; use the GPU/NPU when present.
- **The macOS app is the visual reference.** Windows is a 1:1 port — same palette
  (gold `#FFCC00`, lavender `#B19BCE`, cyan `#A0E2EA`, pink `#F2A6C0`), same
  spring motion, same LavaLampBackground. Native primitives, never web tech.

## Quality bar

For every shipped feature:

1. Works on first run, every time — no "click twice if it didn't work."
2. Empty / loading / error states are designed, not afterthoughts.
3. No dev-tool affordances in user-facing copy — no debug paths, internal IDs, or
   pipeline-phase jargon.
4. Accessible: screen reader reads every meaningful element; keyboard nav covers
   the primary flow; WCAG AA contrast.
5. No silent failures — anything that can fail is surfaced, dismissible, and
   explains what to do.
6. Animation + transitions match the native design language.
7. Documented: appears in the README with at least one screenshot.

For the overall product:

- Crash-free for 1 hour of normal use on a fresh DB over a 50K-file library.
- Memory bounded: peak RSS under budget during scan; idle RSS low after scan.
- Signed, packaged, downloadable from a public GitHub release.
- README + LICENSE + CONTRIBUTING + PRIVACY + screenshots in the repo.

## Model stack (commercial-clean)

Every default weight is Apache-2.0 / MIT and downloaded at runtime from upstream,
SHA-pinned, after the user explicitly triggers it. Full registry in
[`MODELS.md`](MODELS.md).

| Capability | Model | License |
|---|---|---|
| In-scan image tagging (primary) | RAM++ Swin-L @384 — 4585-tag ONNX, per-class thresholds + generic-tag suppress-list | Apache-2.0 |
| Image tagging (fallback) | CLIP zero-shot scene tags (when RAM++ isn't installed) | MIT |
| Image + text semantic search | CLIP ViT-B/32 — 512-d embeddings | MIT |
| Face detection + 5-pt landmarks (opt-in, see MODELS.md) | YuNet | MIT |
| Face embedding | SFace — 128-d, 5-point aligned | Apache-2.0 |
| Deep Analyze (VLM, opt-in) | Qwen2.5-VL 7B (default) · Gemma 3 4B · Mistral-Small-3.2 24B, via llama.cpp | Apache-2.0 (Gemma: Gemma Terms) |

Removed in the commercial-clean pass: the non-commercial Qwen2.5-VL-3B,
InsightFace ArcFace/SCRFD, and research-only MobileCLIP-S2.

Every ONNX model runs on fileid-nn on the CPU on Windows, macOS and Linux. On macOS the
app's scan CLIP and RAM++ run on MLX through the adapters.

## Restructure — butler-grade overhaul

Restructure is being rebuilt from a flat rule cascade into a "butler" that
proposes a reorganization feeling like *you* organized it: cluster by meaning,
extend your existing folder conventions, auto-file what it's sure of and ask about
the rest, always previewable and reversible. Full design in
[`RESTRUCTURE.md`](RESTRUCTURE.md).

| Phase | Scope | Status |
|---|---|---|
| **P1** | Engine: semantic + learn-your-style classify — fuse CLIP + tags + time, density-cluster (reuses `identity_clustering`), route each cluster to the nearest existing folder prototype or propose a new group; rule cascade is the fallback | **Landed (both engines)** |
| **R1** | Extend the butler to **all file types** — additive filename+tag bag-of-words pass for documents/video/audio (separate `nonImageProfile`, junk folders barred as prototypes); image path byte-identical | **Landed (both engines)** — owner threshold calibration pending |
| **P2** | VLM cluster naming (label-then-reason, constrained decoding) + label-then-group hierarchy | Planned (next) |
| **P3** | Confidence tiers (auto ≥ 0.95 / suggest 0.70–0.95 / ask < 0.70) gated by action risk + reversible command journal + learn-from-corrections | Planned |
| **P4** | Composition Sankey upgrade (barycentre ordering, destination-color links, Okabe-Ito palette, hover path-highlight, drill-down) + before/after tree + weight sliders | Planned |

The Sankey is the chosen primary reorg visualization. macOS mirrors each phase
after Windows lands.

## CI gates

A green CI run is required before any feature is called done. Telemetry +
source-URL scans are hard release blockers — no exceptions.

As of 2026-11-14 eight workflows run on `main`: Repository policy, macOS app,
Windows engine, Windows app (.NET), Windows Store package, Linux (engine + CLI +
TUI + GTK app), Native tools (engine + CLI + TUI), and Packaging (Linux — Flatpak +
llama.cpp runtime). The three described below are the original set; the workflow
files are the source of truth for their current steps.

- **`windows-engine.yml`** (x64 + arm64-native + arm64-cross): `cargo fmt`,
  `cargo clippy --all-targets -D warnings`, `cargo-deny` (license + advisory +
  dup-version + ban), source-URL allowlist, release build, `cargo test`, engine
  startup smoke, telemetry-string scan.
- **`windows-app.yml`** (x64 + arm64): `msbuild` Debug + Release,
  self-contained publish, xUnit test projects, `dotnet format --verify-no-changes`,
  vulnerable-package scan, telemetry-string scan, app startup smoke.
- **`macos.yml`**: `swift build` (app + engine), `swift test`, source-URL
  allowlist, telemetry-string scan, engine startup smoke.

Dev verifies headlessly in the agent environment (`cargo clippy`/`test`,
`dotnet build`/`test`/`format`); on-hardware verification runs on an RTX 2060
against the `G:\TrueNAS` corpus via `platforms/windows/build/iterate.ps1` +
`build/scan_assertions.py` (asserts file count, low failure rate, RAM++/CLIP tags
present, 128-d/512-byte SFace prints, person clusters formed).

## Remaining to v1.0

This list is from June 2026 and is kept as history; `NEXT.md` and the 2026-12-02 section at the top are current.

Priorities in [`NEXT.md`](NEXT.md). **Done as of 2026-06-10** (branch `fix/bug-audit-sweep`,
pending CI + hardware UAT): the full bug-audit campaign (zero open confirmed findings across
all records — see STATE.md), security hardening (SHA256 manifest + TLS pinning + tokenizer
bounds — SECURITY.md), macOS Finder-tag undo + bulk-rename polish, and the **macOS
sign/notarize/DMG pipeline** (`platforms/apple/scripts/release.sh`; real signing owner-gated
on the Developer ID cert). The major open items:

- **Restructure P2–P4** — VLM naming, confidence tiers + journal, Composition Sankey.
- **macOS lockstep (WS-MAC)** — mirror the commercial-clean swap into the Swift
  app: RAM++ tagger, ViT-B/32, SFace (128-d) with Apple Vision detection, VLM
  ladder. Goal: a face DB written on one platform round-trips on the other. Until
  then, treat face DBs as platform-local.
- **Throughput re-baseline** — measure the fileid-nn CPU path on the Windows hardware
  below (RAM++ Swin-L is the bound); GPU inference is a later cross-platform decision.
- **Face clustering** — Pass-1 single-linkage chains distinct people through
  bridge faces on very large libraries; structural fix (mutual-kNN / density-gated
  edges) + calibration against labeled faces.
- **Rename-heal exact-duplicate fix** — coexisting byte-identical files currently
  collapse to one row; fix so N pairs yield 2N rows and Cleanup surfaces the group.
- **Packaging + signing (Windows)** — WiX MSI + Authenticode EV cert.
- **Linux llama.cpp runtime** — Flatpak and AppImage build a pinned CPU `llama-server`
  (b12774, outbound HTTP patched out); still needs a model-backed native Linux run,
  the native AppImage build, aarch64, AUR/Nix bundling and a GPU-checked Vulkan variant.
- **Per-vendor on-hardware verification** — see the matrix below.

## Appendix — Windows per-vendor verification matrix

Every ONNX model runs on fileid-nn on the CPU; the only GPU use is llama.cpp (Describe
Files, Chat). GPU Performance Packs and ONNX Runtime execution providers no longer
exist. Rationale in `DECISIONS.md` (2026-11-18).

Run a 1,000-file scan on representative hardware per row and confirm the engine log
+ throughput.

| Vendor | Reference hardware | Inference | Status |
|--------|--------------------|-----------|--------|
| NVIDIA | RTX 2060 / 3060 / 4060+ | fileid-nn CPU (llama.cpp on Vulkan or CUDA) | ⬜ pending |
| AMD | RX 6600 / 7600+ | fileid-nn CPU (llama.cpp on Vulkan) | ⬜ pending |
| Intel | Arc A380 / Iris Xe / UHD iGPU | fileid-nn CPU (llama.cpp on Vulkan) | ⬜ pending |
| Qualcomm | Snapdragon X Elite | fileid-nn CPU (llama.cpp on CPU) | ⬜ pending |
| CPU | i7-12700 / Ryzen 7 7700 | fileid-nn CPU | ⬜ pending |

### Per-vendor acceptance (each row passes when all hold)

1. **Engine log shows the backend.** `%LOCALAPPDATA%\FileID\logs\app.log`
   after a fresh scan — `[ML] inference backend` says `fileid-nn-cpu`.
2. **Throughput target met** over a representative 1,000-file image library.
3. **Memory ceiling honored** — peak RSS within budget across the scan.
4. **No crash dumps** in `%LOCALAPPDATA%\CrashDumps\` during the run.
5. **Deep Analyze succeeds on 10 sample images** (llama.cpp Vulkan covers NVIDIA /
   AMD / Intel; CPU on Snapdragon) — surfaced via `[VLM]` log lines.
6. **`iterate.ps1` corpus regression green** on the host (`scan_assertions.py`).

Hardware certainty — proving the fileid-nn CPU path meets the throughput and memory
targets on real silicon — is the layer the six checks above provide.

### Build pre-reqs for the verification pass

- Authenticode EV cert installed + `FILEID_EV_THUMBPRINT` set, so signed binaries
  aren't SmartScreen-blocked on first run.
- `llama_runtime_x64` (Vulkan llama.cpp) downloadable from GitHub.

### Lane gate

Windows v1.0 ships when at least 4 of the rows are green — CPU plus at least one
each from NVIDIA / AMD / Intel. All rows is the goal; Snapdragon may launch in a
follow-on if hardware availability blocks. macOS ships once WS-MAC lockstep lands
and its existing CI + on-device checks pass.

## Initial tools milestone

Native macOS photo/chapter exports and Rust adapter contracts now exist; TOOLS.md lists exact supported pairs and fidelity/recovery limits. These do not satisfy the full conversion, enhancement, reframing, broad toolbox, port UI, or hardware gates. Keep the draft PR open until the accepted feature scope and release checks are actually complete.

Initial memory headroom checks, native residency cancellation, and decoder-watchdog coverage are implemented. Parallel model/resource admission, inference worker isolation, and model/hardware measurements remain release gates; refer to SCHEDULER.md.

Face-cache acceptance additionally requires legacy clustering-space isolation, complete resumable refresh/backlog handling, same-size/same-mtime replacement detection, held-out identity precision/recall and actual model inference checks. v22 provenance and synthetic geometry/migration tests establish none of those accuracy targets.

Native H.264/AAC SDR export has generated portrait/audio/metadata/Undo tests. It still requires portable worker/UI parity and the full real-world timing/color/fidelity matrix before release; its bounded presets do not establish stabilization, AI enhancement or tracked reframing.

Face comparison rejects unknown or mixed model/processing namespaces, stale revisions and invalid 128-d vectors before persistence. Stable reclustering identity persistence and atomic explicit-merge regression fixtures pass locally. Explicit source aliases/history, incremental refresh/assignment and held-out accuracy calibration remain release gates. Legacy person centroids lack provenance and cannot drive inheritance. See FACE_CACHE.md for whole-pass refresh limitations.


### Health-contract follow-up (under review, 2026-10-02)

A dedicated Windows IPC schema suite/report/format gate replaces the prior absence of IPC test execution. The isolated Adlon Windows VM passes 48 IPC tests and nine report-guard fixtures; new exact-head CI is still pending. The legacy app-service test discovery is still broken, so the full Windows safety/test repair and app-suite release gate remain open. Actual-process nonce/PID and invalid-probe checks are now required in macOS, Linux and native Windows engine CI. No server runner or corpus configuration changed in this follow-up.


October 2026 native index-job follow-up: persistent state, interruption recovery, pause/cancel/retry and conservative memory admission now have synthetic regression coverage. Complete exact-head/main CI and actual allocation/latency measurements before calling admission or end-to-end retrieval accepted. General atomic resource budgets, dense analysis/best takes, enhancement/broad converters, port UI/hardware, accuracy/fidelity, strict privacy and distribution gates remain open.
