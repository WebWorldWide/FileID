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

[Model lab](../production.html#models) lists 320 shared entries plus 214 Apple entries. These are overlapping catalog rows, including alternate quantizations and some weights with additional terms. The picker does not represent every public model, all curated manifest components, proof of licensing, or installed availability. Shared sizes are downloads, Apple sizes are weight bytes. Use the FileID model manager for actual machine fit, terms and installation.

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

## Accuracy

The **Accuracy** tab compares the latest completed score for each catalog revision within a suite, runner label and device label. Choose all answers, exact format or an individual task. Ties share a rank. The memory budget filters by estimated resident GB in the pinned catalog, omitting missing estimates when a limit is set. Allow extra memory for the OS and other applications. The earlier 32-token vision run stays separate. Results use developer-supplied device labels. Confirm actual placement with device telemetry before making hardware claims.

Run the following developer tools from the repo root after activating the plan. Point them at trusted local binaries and installed weights. Both verify artifact sizes and SHA-256 against the pinned catalog before inference. Neither tool downloads weights or accepts a personal library as evaluation input.

```sh
python3 -B design-preview/production/accuracy.py --runner /path/to/llama-server --directory /path/to/models/vlm --device none --hardware "Linux x64 CPU" qwen3_vl_2b_instruct_gguf_q4_k_m
python3 -B design-preview/production/text_bench.py --runner /path/to/llama-completion --directory /path/to/text qwen3_1_7b_gguf_q8_0
```

Vision expects `catalog-<id>/model.gguf` and `mmproj.gguf` in the same directory. Use `none` for CPU or a device from the runner's `--list-devices`. A temporary, authenticated loopback server runs one model at a time. The tool terminates its own process after use. The v3 test uses generated images, seed 17, temperature zero, 64 output tokens and a request to disable reasoning. It checks four grid counts, four positions, four structured counts, four presence answers and eight four-digit transcriptions. A terminal period on a word and a single Markdown fence around the right JSON object are allowed in the answer score. The exact score rejects both. Both require correct values, preserve leading zeros and reject extra keys. Blank answers count as misses. Use `--show-answers` to inspect synthetic responses on the console.

For models that spend the short limit on reasoning, add `--extended`. This keeps the 24 questions unchanged and requests 512 tokens with `reasoning_effort=none` and `enable_thinking=false`. A template can ignore those hints. The dashboard ranks the extended run separately. This benchmark does not change app settings.

The CPU test expects `<id>.gguf` in its text directory. It uses four threads and a new process per question. Its timing includes startup. Neither suite is a training set. See the [model pilot](../../shared/docs/FILEID_MODEL.md) for independent evaluation criteria.

## Maintenance

```sh
python3 design-preview/production/track.py catalog
python3 -B -m unittest discover -s design-preview/production -p "test*.py"
node design-preview/production/test_plan.cjs
```

Regenerate [catalog.js](catalog.js) after changing the pinned catalogs. Tests exercise task ordering, approval and verification rules, the generated snapshot and a simulated runner in temporary storage. They never download models or change the actual work log.

## Visual analysis and time remaining

The Tasks page shows saved descriptions, the number still without a description, elapsed time through the last report, saves per hour and a countdown to the estimated local finish date. This ETA covers visual analysis only. It excludes export verification and other project tasks. The count without a description includes pending and failed attempts. Expand **In progress** to see the latest note on each open workstream. A task can stay open for verification after its test process exits.

The visual analysis estimate tracks completed files within the current stage. After ten minutes of observations it uses up to the last 30 minutes. A new total, a lower count or a reporting gap resets sampling. If the last report is over four and a half minutes old the dashboard waits for an update. Pauses, retries and file complexity can affect completion time. Only aggregate counts and timestamps are needed.

### Hybrid visual analysis

[visual_pass.py](visual_pass.py) runs a resumable local job in three stages.

1. Qwen2.5-VL 7B describes eligible images, videos and PDFs that have no saved caption. Each batch sends up to 100 explicit IDs. A cross-model check protects existing captions. No stage proposes renames.
2. Inkling 2 Mini retries only files that are still blank after the first pass.
3. Inkling independently describes selected Qwen files in a separate catalog copy. Review includes earlier Qwen captions. Short descriptions (under 48 characters or six words), uncertainty phrases and heavy repetition trigger checks. These are screening rules, not measured confidence. Each media type contributes a reproducible 1% sample of its remaining captions, rounded up. Compare the results before accepting changes. The primary catalog retains the original Qwen captions.

Construct `CaptionPass(database, checkpoint, review)` with three distinct local paths. The review path must be unused for a new run. Supply `run(analyze, publish, check)` with callbacks for engine launch, dashboard updates and drive or cancellation checks. The engine callback takes a payload and a boolean. When true, use the review copy and verify its read-only roots before running FileID. For manual recovery use the same catalog, checkpoint and review paths.

Keep all three files and exports on the local results drive. The checkpoint records selection IDs, reasons and paths. Only counts, timing and model IDs go to the dashboard. Each stage computes its own ETA. The first-pass estimate excludes retries and independent checks. The dashboard counts missing descriptions and unavailable second opinions separately.

### Automatic scan recovery

The local Windows scan runner uses [scan_guard.py](scan_guard.py) around each `CaptionPass` batch. On Windows and Linux, it checks available physical RAM before starting a worker and every two seconds during inference. It waits below 5 GiB before starting. If free RAM drops below 3 GiB while running, it asks the worker to cancel and exit. After a pause, two samples of at least 5 GiB, 15 seconds apart, are required before launch. These defaults can be configured on `ScanGuard` for smaller machines. FileID's own model admission checks still apply.

A worker exit, internal helper failure or 15 minutes without a higher processed count triggers recovery. The guard first requests a clean shutdown. Only the owned worker can be terminated after its shutdown grace period. Retry delays are 15 seconds, 1 minute, 3 minutes and 10 minutes, followed by the memory check. Low memory before launch waits without consuming retries. Each retry validates the catalog and read-only roots and reselects only unsaved IDs in the same stage. Quality checks stay in the review copy. Manual cancellation, a drive mismatch, invalid selections and exhausted retries stop the run with its checkpoint available.

An integration can supply the local paths, checks, engine environment and dashboard writer without including private paths in source control.

```python
from scan_guard import ScanGuard, run_engine

guard = ScanGuard(check, status)

def launch(payload, review):
    command, directory, environment = engine_for(payload["modelKind"], review)
    run_engine(command, directory, environment, payload, guard)

def analyze(payload, review):
    guard.run(route, payload, review, launch, validate)

route.run(analyze, publish, check)
```

`check()` raises for a stop request or disconnected drive. `validate(review)` verifies the appropriate read-only roots and catalog before retrying. `status(reason, attempt, free_mib)` forwards the guard state to the dashboard. Keep the current stage in `phase` and report the reason as `guard` and the count as `retry` until the reason clears. Reset `analysisStart` on each transition and continue heartbeats during waits. A stale report suppresses automatic recovery claims. Run `python -B -m unittest test_scan_guard test_visual_pass` and `node test_plan.cjs` for recovery and dashboard tests.
