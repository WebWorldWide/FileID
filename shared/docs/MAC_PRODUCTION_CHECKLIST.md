# Mac production checklist — Rust-only app, Adlon read-only

Every tick names its evidence. "Not exercised" is never a tick. Owner-only items are marked **[owner]**.
Evidence lived on the dev Mac, outside the repo: wave and round reports in `~/FileIDDev/briefs/rustfinal/` (wave2 to wave8, xplat, xplat2, cleanup, round5, round6) and acceptance captures, logs and catalogs in `~/FileIDDev/scratch/rf-accept4` to `rf-accept7`. The session summary is in `STATE.md` (2026-11-24 to 2026-11-26); open work is in `NEXT.md`. Re-checked against the code on `agent/integrate` on 2026-12-02: rows whose evidence is a measurement on the Adlon drive were not re-run, and say so.

Legend: [x] done with evidence · [ ] open · [~] partly (see note)

## 1. One engine
- [x] Swift engine sources, tests and the ONNX Runtime Swift package deleted (`fa8460e6`); tract replaces ONNX Runtime everywhere.
- [x] No Swift engine binary in any bundle (`assemble_app.sh` now also fails when `mlx.metallib` is missing); only `fileidd` opens model files and runs inference (round 4 and round 5 lane F: lsof/vmmap during scan, search, faces, chat, describe; `nm` of the FileID binary shows no inference symbols).
- [x] CI builds and tests no Swift engine; conformance runs plain Rust and app-hosted Rust only (126 pass, 37 skip plain and 161 pass, 2 skip app-hosted on `agent/lean`, 2026-12-01; the counts grew with the suite).
- [x] Docs (CLAUDE.md files, STATE, NEXT, SHIP) describe one engine (final docs pass, 2026-11-26).

## 2. Adlon read-only safety
- [x] Adlon mounted read-only at the OS level (2026-11-24; `touch` fails with EROFS).
- [x] Metadata manifest of every entry, diffed after every wave and round: 0 added, 0 removed, 0 changed (`~/FileIDDev/scratch/rf-adlon/manifest-0` to `manifest-6`, latest after round 5).
- [x] Live catalog `~/Library/Application Support/FileID` untouched (unchanged since 2026-11-19; checked after rounds 5, 6 and 7).
- [x] Engine detects any read-only volume by its flag (statfs `MNT_RDONLY`, statvfs `ST_RDONLY`, `GetVolumeInformationW` `FILE_READ_ONLY_VOLUME`) as well as the Adlon name, and refuses every mutating command up front with `location_read_only` and a plain sentence; a mixed batch is refused whole with its count; an Organize plan touching a read-only drive is refused whole (wave 5 readonly-proof on a real read-only exFAT image: every mutating command, 0-change manifest).
- [x] Mac app: READ-ONLY badge on the location, mutating controls disabled with the reason, Chat cards refuse in plain words (rounds 4–5 captures).
- [~] WinUI and GTK show the READ-ONLY badge and plain refusals (GTK fixed in wave 7, confirmed in rounds 6–7). Neither pre-disables write buttons like the Mac (the engine refuses instead) — follow-up in NEXT.md.
- [x] Mutating features work end to end on writable copies: Trash/put back (39/39 byte-identical), rename/Undo, Organize Move/Undo, tags, exports (round 4 lane D, round 5 lane D).

## 3. Whole-drive scan (Adlon, release bundle)
- [x] First scan completes: 130,108 catalogued; the rest are documented skips (`._*`, dotfiles, recycle bins, volume metadata) — round 4 A, round 5 A, wave 5 perf.
- [x] Peak RSS: fileidd 4.5–5.4 GB, FileID 1.05 GB; catalog 851 MB.
- [~] Speed: main pass ~59–91 files/s (Vision is ~150 files/s alone on this M1 Pro); post-scan RAM++ ~8 files/s with the GPU fully busy, ~2.7 h for the whole drive and ~90% of a fresh Camera scan. Below the 140 files/s target; no RAM++ option kept tag quality on the labelled set (wave 7). Owner decision in NEXT.md.
- [x] Unchanged rescan: 0.66–19 s with no post-scan rework; an older catalog copied without its state folder runs a one-time "Checking capture dates" step (~3 min), shown as its own step (catalog v40/v41; rounds 6–7, wave 9).
- [x] Relaunch: 0.67–1.0 s to the file counter, rows 0.3 s later; first launch of a new bundle 4 s.
- [x] Offline drive: library stays, location shows offline, nothing rebinds (round 4).
- [x] Face grouping resumes after a quit (wave 6b); grouping 78k faces takes ~62 s, peak 2.6 GB.

## 4. Accuracy
- [x] Chat: 138 questions answered with counts matching SQL (round 5); folder scope, follow-ups, failed-file kinds and counts, folder names without the word "folder" fixed and re-checked against SQL (waves 7–9, rounds 6–7).
- [x] Capture dates: photos correct on the round-5 sample; video QuickTime creation dates; epoch and FAT 1980 dates treated as no date; AVI dates in local time; WMV/MKV container dates; Google Takeout sidecar dates for new scans (waves 5–9, rounds 6–7).
- [x] Duplicates: 1,608 exact groups / 45.1 GB on the whole drive, totals match SQL, every group reachable, background byte check, RAW+JPEG and edited copies never grouped (waves 5–6, round 5 D).
- [~] Faces: mega-persons split (largest 8,389 → ~3,040 faces), large real people rejoinable through merge suggestions, grouping resumes after a quit; look-alike children still share persons. Every signal tried in waves 7–8 failed to separate them, so the SFace embedder is the limit — owner decision on a stronger licensed model (NEXT.md). The face models' training data is not commercially clean, so face grouping is becoming an opt-in download (`agent/face-optin`, not on `agent/integrate` yet).
- [x] Search: keyword p50 50–56 ms, p95 137–354 ms at 130k rows; visual search p95 ~430–550 ms.

## 5. Every page (1000×700 and default size, Larger text; dark-only by design)
- [x] Library at 130k rows: End/⌘↓ reach the last row on every sort, grid and list (wave 6, round 5 A).
- [x] People, Cleanup, Organize, Search & Moments, Chat, File Tools, Best Takes, Settings, Welcome captured at 1000×700 and Larger text (waves 5–6, round 5 E); remaining overflow items R5-19, R5-38, R5-39 in wave 7.
- [ ] **[owner]** Click-through of sheets, hover, drag and drop, menus and shortcuts: agents cannot click without Accessibility and Screen Recording permission for the terminal.

## 6. Gates
- [x] Engine fmt, clippy (plain, test-trash-root, apple-adapters), cargo test (2,072 plain with 24 ignored, 2,103 apple-adapters on `agent/lean`, 2026-12-01).
- [x] Conformance: plain 126 pass / 37 skip / 0 fail, app-hosted 161 pass / 2 skip / 0 fail (`agent/lean`, 2026-12-01). The two app-hosted skips need a staged Qwen3-VL 2B and pass with it.
- [x] Swift: FileID + FileIDAppleKit debug and release builds and `swift test` pass (`agent/lean`, 2026-12-01).
- [x] GTK 344, CLI 79, TUI 106, C# IpcSchema 71 (`agent/lean`, 2026-12-01). WinUI contract tests were last run at 218 on 2026-11-26.
- [x] Every policy script, including runtime egress with audited digest refreshes.
- [~] Hosted CI was green on all 8 workflows at `e19a3b92` and `0ed53d2b` (2026-11-26) and PR #345 is merged. Not re-confirmed on `agent/integrate` (PR #388); the WinUI, WiX, Windows, GTK and Flatpak changes of 2026-12-01 are proven only by hosted CI.

## 7. Windows and Linux
- [x] Line-by-line drill of GTK, WinUI, CLI, TUI, the engine's Windows/Linux code and packaging: 80 + 5 confirmed defects fixed, each verified by a skeptic and reviewed (`~/FileIDDev/briefs/rustfinal/xplat` and `xplat2`).
- [x] Hosted CI builds and tests them on Windows x64/arm64 and Linux x64/arm64.
- [ ] **[owner]** Click-through on a real Windows PC and a Linux desktop.

## 8. Code quality
- [x] Two cleanup passes: ~3,350 lines of narrating/history comments, stale Swift-engine references and dead code removed across ~280 files, behaviour unchanged (every gate; comment-only digest audit).

## 9. Acceptance on the real drive
- [x] Round 4: 40 defects; round 5: 50 (0 blockers, 3 major); round 6: 30 (0 blockers, 2 major); round 7: 13 (0 blockers, 0 major, 5 minor, 8 polish). Every round-7 item fixed in wave 9 and re-verified on real data by an independent verifier (`~/FileIDDev/briefs/rustfinal/round4…round7`, `wave9`).
- [x] Known limits, not defects: look-alike faces (embedder), videos AVFoundation cannot decode (mpg, wmv, VP9, AV1) have no preview (mkv, avi and webm with H.264, HEVC, Motion-JPEG or VP8 now get one from `fileid-video`), RAM++ speed (GPU).

## 10. Release **[owner]**
- [x] `xcrun notarytool store-credentials fileid-notary`: the profile exists (stored by the owner on 2026-11-30)
- [ ] `bash scripts/release.sh v<next>-rc1`, stapler validate, spctl
- [ ] App Store Connect API key + `FILEID_MAC_APP_STORE_PROFILE`, then `scripts/testflight.sh`
- [x] PR #345 is merged to `main` (`4a864c96`). Main CI on the merge was not re-read here.
- [ ] **[owner]** Merge `agent/integrate` (PR #388) after hosted CI is green on it.
