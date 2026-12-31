# Resume FileID on Windows

**Handoff · 31 December 2026**

[Task dashboard](production.html) · [Facelift](facelift.html) · [Current UI](index.html) · [Design language](../shared/docs/DESIGN_LANGUAGE.md) · [Engineering audit](HANDOFF.md)

The browser preview, custom artwork, production plan and benchmark bridge are ready for review. The native apps still use the existing UI. The initial tracker has 58 tasks, with UI-01, UI-02 and BASE-05 verified. BASE-05 covers CI on the audited revision `f1b24adc7`. No model was downloaded or benchmarked for this handoff. Read [progress.js](production/progress.js) for the latest status.

## Open the project

A fresh clone in a short local path avoids copying machine-specific build outputs. Use an existing clone only after checking for local work. Run the following from the repository root in PowerShell. The pages work directly from disk.

```powershell
git status --short --branch
git rev-parse HEAD
Start-Process .\design-preview\production.html
Start-Process .\design-preview\facelift.html
py -3 -B .\design-preview\production\test_track.py
```

The tracker tests need Python 3.10 or later. Use `python` if the Python launcher is unavailable. The test runner uses temporary files and simulated benchmark responses. The browser's selection and local model installations do not move through Git. Machine-local Codex skills also stay on the original computer. The approved visual decisions and vector source live in this repository.

## First session

1. Verify the remote and current branch. The original Mac checkout at `c3d974744` was 497 commits behind and showed 27 local deletions. The handoff was assembled from a separate clean checkout of `f1b24adc7`. Check Windows directly. Leave local changes untouched and keep the Windows and Linux build scripts in Git.
2. Review [the Windows guide](../platforms/windows/CLAUDE.md), [the tracker guide](production/README.md) and the current state. If asked only to review, stop after reporting readiness. When the owner gives the go-ahead for implementation, record approval once. Use the current plan state on subsequent resumes.
3. For BASE-01, create a working branch from the latest clean main and record the base SHA. A fresh clone already provides an isolated workspace. Keep one tracker as the source of truth if multiple agents use different worktrees. Record starts, pauses, blockers and results with the actual contributor and evidence. Keep machine-specific paths, secrets and private media out of Git.
4. For BASE-02, capture real hardware, drivers, toolchain versions, clean build and test output. Note unavailable platforms and missing weights explicitly. Capture existing WinUI behavior before changing it. Review BASE-03 and the linked prerequisite graph before porting the preview.
5. When parallel work is requested, separate WinUI styling and captures, dependency verification, and model evaluation. Assign one owner for shared schema changes and regenerate clients together. Keep native behavior, offline operation and recovery tests intact.

## Windows baseline after approval

Check the repo pins in [rust-toolchain.toml](../rust-toolchain.toml) and [global.json](../platforms/windows/global.json). The x64 build expects Rust with MSVC, .NET 10, Visual Studio build tools and a Windows SDK. Use the same host architecture and settings as the [Windows app workflow](../.github/workflows/windows-app.yml).

```powershell
rustup show active-toolchain
cargo --version
dotnet --list-sdks
.\platforms\windows\build\build-all.ps1 -RunTests
```

The script invokes Rust and IPC tests. Check their actual output and follow the Windows workflow separately for SQLite and WinUI app tests. Use a disposable library for interaction checks. Avoid wipe switches. Confirm the actual GPU and available corpus before relying on any historic performance numbers. Keep real hardware, signing, installer, accessibility and native model checks open until verified.

## Design and model decisions

- Use the real FileID logo, [editable icons](media/fileid-marks.svg), yellow, black, white and iridescent highlights. Keep **Chat**, a full-window frosted lava lamp with its controls in Settings only, and a visible Scan → Analyze → optional Deep Analyze workflow.
- Port using native WinUI, SwiftUI and GTK. Keep Best Takes groups explainable and scoped by media type. Preserve originals and existing favorites through undo.
- Audit the [owned stack](../shared/docs/OWNED-STACK.md) before replacing remaining runtimes. Require parity, speed and size evidence. Keep upstream and platform exceptions explicit.
- Model lab lists 525 overlapping catalog entries, including 85 GGUF vision test candidates at handoff. Verify actual availability, terms, memory and host support first. Use [the runner guide](production/README.md) for approved installed models. Keep unrelated roles, suites and machines separate. Broader model discovery, benchmarking and ranking remain on the plan.

## Suggested first prompt

> Read AGENTS.md and design-preview/WINDOWS_HANDOFF.md. Check this Windows clone, open the production dashboard and facelift, run the tracker tests and tell me which prerequisites are missing. Preserve my files and wait for my go-ahead before implementing the production plan.
