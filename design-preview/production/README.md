# FileID production plan

Open [Production plan](../production.html) directly in the browser. Use **Review kickoff** to see what can start. Choose a task to read its completion criteria, prerequisites, reference and history. **Ready** means prerequisites are met. **Verified** requires a recorded result. The percentage of tasks completed is a count, never a prediction of delivery time or permission to ship.

This planning tool runs locally, outside the native app. It uses the existing FileID assets, browser JavaScript and Python 3.10+ standard library. There is no listening server or package install. The inventory refers to [f1b24adc7](https://github.com/WebWorldWide/FileID/commit/f1b24adc7). The [Windows handoff](../WINDOWS_HANDOFF.md) explains how to resume in a clean workspace.

## Updating progress

The user authorizes implementation in Codex. Until then, leave the project pending. A browser click never launches an agent or starts a release. The coordinator records approval once, then agents report in the **same tracker directory** even if they work in different worktrees. Use the absolute path to this copy of `track.py` if the current directory changes. The examples below start at the repo root.

```sh
python3 design-preview/production/track.py approve "Owner approved implementation in Codex"
python3 design-preview/production/track.py update BASE-01 running "Checking the base revision" --by "Integration"
python3 design-preview/production/track.py update BASE-01 blocked "Describe the concrete blocker and next step" --by "Integration"
python3 design-preview/production/track.py update BASE-01 done "Describe the verified outcome" --by "Integration" --evidence "Replace with actual revision, command and result"
```

Report starts, material changes, blockers, verification and reopenings. Use `todo` to reopen work. Start with dependent tasks when invalidating previous evidence. Use `pause "reason"` to put reporting and new benchmark launches on hold, and `approve "reason"` after renewed approval. Coordinate stopping agents separately. A pause takes effect between model tests. Interrupt a running local command with Control-C.

The page rereads [progress.js](progress.js) every 3.5 seconds while visible. It displays recorded reports, rather than guessing from open files or Git changes. Each writer briefly holds a directory lock and replaces the log atomically. If interrupted during a write, confirm no writer is active before removing a stale `progress.lock` directory. Keep private paths, credentials, customer data and personal media out of notes and logs. Review the log before sharing it, especially hardware identifiers from tests. Use only trusted repo scripts.

[backlog.js](backlog.js) is an array of groups. Each task row contains its stable ID, title, platform scope, priority, acceptance criteria, space-separated prerequisite IDs and an optional source override. Keep the JSON payload valid. The final release review depends on all other Required tasks as well as its explicit prerequisites. A release still requires a separate owner decision. Update the project’s native STATE, NEXT and DECISIONS documents when implementing the underlying work.

## Model lab

[Model lab](../production.html#models) lists 311 shared entries plus 214 Apple entries at the audited revision. These are overlapping catalog rows, including alternate quantizations and some weights with additional terms. The picker does not represent every public model, all curated manifest components, proof of licensing, or installed availability. Shared sizes are downloads, Apple sizes are weight bytes. Use the FileID model manager for actual machine fit, terms and installation.

To refresh **Show installed**, run the command below with an engine built from this checkout. The tracker uses a temporary catalog and sends only `listModels` and `shutdown`. It records a snapshot of the matching GGUF vision entries and their memory estimates. Refresh after installing or removing models or changing the model directory. Set `FILEID_MODELS_DIR` in the launching shell if necessary. A matching ID assumes the same engine revision. A green installed label alone does not establish benchmark quality.

```sh
python3 design-preview/production/track.py inventory --engine /path/to/FileIDEngine.exe
```

Installed rows show the last recorded test by model ID, including zero scores. Check **Rankings** for batch and hardware before comparing measurements. Imported JSONL stays separate. The history retains earlier failures after successful retries.

Search by name, repository, ID, quantization or license. Filter by task, format, catalog or vision candidates. **Select all matches** covers the full filter, including rows below Show more. The browser tries to preserve choices locally. **Prepare tests** exports a JSON plan with eligible candidates under `models` and the rest under `pending`. The local bridge targets the existing Rust GGUF vision example. It cannot run MLX or score unrelated tasks. Dedicated native IPC, task-specific fixtures and broader discovery are tracked under ML-01 through ML-11.

After approval and on a supported host, use a trusted release build of [model_bench](https://github.com/WebWorldWide/FileID/blob/f1b24adc7/platforms/windows/src/engine/examples/model_bench.rs) from the same catalog revision. Build from the clean workspace with the project's normal toolchain. Set the native runtime and installed-model paths in the environment if needed. No weights are fetched by this bridge.

```sh
cargo build --release --locked --manifest-path platforms/windows/src/engine/Cargo.toml --example model_bench
python3 design-preview/production/track.py bench /path/to/fileid-tests.json --runner /path/to/target/release/examples/model_bench
```

The bridge checks the selected ID, revision, format, projector and host against the checkout, then runs serially. The native example verifies installed files and saves its own latest measurement. Each completed result or failure also enters the local tracker. A single invocation is one batch. Use one runtime, configuration and host per batch. To retry failures, export the affected subset again. Review console errors and check native installation before retrying. The tracker records actual runs from this workspace.

**Rankings** also accepts a JSONL file from one comparable invocation of the native example. Each line contains `model` with either `benchmark` or `error`. Imported rows stay in memory and replace the previous import. Keep files under 5 MB and use one measurement per model. The picker separates batches and hardware. Verify external run provenance yourself because the native format lacks a complete suite and runtime fingerprint. Exact ties share rank. Failed tests and missing values stay unranked. Higher probe accuracy, valid JSON rate and token throughput win. Lower load time, seconds per image and peak GB win. Color, counting and OCR probes measure basic behavior. They do not establish subjective image quality or a universal best model.

## Maintenance

```sh
python3 design-preview/production/track.py catalog
python3 -B design-preview/production/test_track.py
```

Regenerate [catalog.js](catalog.js) after changing the pinned catalogs. Tests exercise task ordering, approval and verification rules, the generated snapshot and a simulated runner in temporary storage. They never download models or change the actual work log.
