<p align="center">
  <img src="shared/docs/assets/readme/logo.png" width="112" height="112" alt="FileID logo">
</p>

<h1 align="center">FileID</h1>

<p align="center">
  <strong>Sort, search and clean up every photo, video and document you own.<br>The AI runs on your computer. Nothing is uploaded.</strong>
</p>

<p align="center">
  <a href="#build-from-source">Build from source</a> ·
  <a href="shared/docs/assets/readme/demo.mp4">Watch the demo</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#performance">Performance</a> ·
  <a href="https://fileid.webworldwide.online">Website</a>
</p>

<p align="center">
  <a href="https://github.com/WebWorldWide/FileID/actions/workflows/macos.yml"><img src="https://github.com/WebWorldWide/FileID/actions/workflows/macos.yml/badge.svg" alt="macOS"></a>
  <a href="https://github.com/WebWorldWide/FileID/actions/workflows/windows-engine.yml"><img src="https://github.com/WebWorldWide/FileID/actions/workflows/windows-engine.yml/badge.svg" alt="Windows engine"></a>
  <a href="https://github.com/WebWorldWide/FileID/actions/workflows/windows-app.yml"><img src="https://github.com/WebWorldWide/FileID/actions/workflows/windows-app.yml/badge.svg" alt="Windows app"></a>
  <a href="https://github.com/WebWorldWide/FileID/actions/workflows/linux.yml"><img src="https://github.com/WebWorldWide/FileID/actions/workflows/linux.yml/badge.svg" alt="Linux"></a>
</p>

<p align="center">
  <img src="shared/docs/assets/readme/hero.jpg" width="100%" alt="The FileID Library on macOS: a grid of photos, PDFs and screenshots, each with tags such as Cake, Coffee and Pizza that FileID added on its own">
</p>

Years of photos named `IMG_4821.JPG`, a Downloads folder nobody has opened since 2019, three copies of the same video. Cloud services will sort that out if you upload everything to them. FileID does the same job on your own machine. There is no account, and it works offline.

## What it does

<p align="center">
  <a href="shared/docs/assets/readme/demo.mp4"><img src="shared/docs/assets/readme/demo.gif" width="100%" alt="A 19-second tour of FileID: the Library, a search for 'dog on the beach', People, Duplicates, Organize Folders and Chat"></a>
  <br><sub>A 19-second tour on a demo library. <a href="shared/docs/assets/readme/demo.mp4">Open the MP4</a>.</sub>
</p>

### Find anything

FileID reads every file it scans. Photos get tags ("dog", "beach", "sunset"), text in screenshots and scans is read, PDFs and documents are indexed, and long videos are split into moments. Search by name, by the text inside a file, or by describing what you remember.

<img src="shared/docs/assets/readme/search.jpg" width="100%" alt="Searching the Library for 'dog on the beach' finds the beach photos with dogs first, even though their file names say nothing about dogs">

### People

Faces are grouped into people. Name someone once and FileID uses that name in descriptions, file names and Chat. When a group mixes two people, you can split it or merge it. Face grouping is opt-in: it downloads only after you read and confirm a short note about the face model's training data, it runs only on your device, and Settings can remove it, which also deletes the face data it made.

<img src="shared/docs/assets/readme/people.jpg" width="100%" alt="The People page with three people grouped from old public-domain portraits">

### Duplicates

Exact copies are checked byte by byte, and look-alike photos (a resized or re-saved copy) are grouped separately. You pick the copy to keep. The rest go to the Trash or Recycle Bin, so you can put them back.

<img src="shared/docs/assets/readme/duplicates.jpg" width="100%" alt="The Duplicates page: groups of identical files with one copy marked Keep and the space each group would free">

### Organize folders

FileID keeps the folders you already named and suggests a home for everything else, such as dated event folders for a loose camera roll. Every move is listed before it happens. Nothing moves until you press Move, and a move can be undone.

<img src="shared/docs/assets/readme/organize.jpg" width="100%" alt="Organize Folders: 41 files stay where they are, 32 files from Camera Roll and Downloads move into dated folders, drawn as a map from old folder to new">

### Ask your library

Chat answers questions about your files with a local AI model and cites the exact files it used, so you can check every answer.

<img src="shared/docs/assets/readme/chat.jpg" width="100%" alt="Chat answering 'Show me the dog photos from the beach' with numbered citations to the matching photos and their descriptions">

There is more: **Describe Files** writes a sentence about each file and suggests clearer names, which you approve before anything is renamed. **Best Takes** picks the sharpest shot from a burst. **Search & Moments** searches inside videos and suggests chapters. **File Tools** exports resized photos and trimmed or reframed video without touching the originals. On the Mac, FileID can also save its tags as Finder tags. **PDF and audio reading** and **video previews** (including mkv, avi and webm on the Mac) use FileID's own readers.

The screenshots show the Mac app on a demo library of public-domain and CC0 photos ([credits](shared/docs/assets/readme/CREDITS.md)). The Windows and Linux apps have the same pages.

## Private by design

<img src="shared/docs/assets/readme/settings.jpg" width="100%" alt="FileID Settings: the privacy section says nothing is sent anywhere and the only network use is a model download you start yourself">

- **Local only.** Your file index, faces, tags and chat history stay in a database on your computer. There is no account, cloud, analytics, crash reporting or update check.
- **One kind of network request.** FileID goes online only when you choose to download an AI model, and then only to Hugging Face. CI scans every shipped binary for telemetry code and checks that network code can reach only the allowed hosts. Details and how to check this yourself: [`PRIVACY.md`](shared/docs/PRIVACY.md).
- **Everything runs on your machine; you only download models.** Scanning, tags, search, faces, PDF and audio reading, video previews, descriptions and Chat all run on your computer with the runtimes that ship in the app. The one thing you download is the AI models you choose. FileID has no server to send anything to.
- **Careful with your files.** Renames, moves and deletions happen only after you confirm them. Deleted files go to the Trash or Recycle Bin, and Organize moves and renames can be undone.
- **Read-only drives stay untouched.** FileID can scan a drive mounted read-only. The engine detects it and refuses every change to it up front with a plain reason, so nothing is left half done. The Mac app marks the drive READ-ONLY and turns off the buttons that would change it.

## Platforms

| | App | Status |
|---|---|---|
| **macOS 15+** (Apple Silicon) | SwiftUI | The most complete app, tested on a 130,000-file drive |
| **Windows 10 22H2+ and 11** (x64, ARM64) | WinUI 3, .NET 10 | Built and tested in CI. Not yet tried on a Windows PC since the latest changes |
| **Linux** (x86_64, aarch64) | GTK4, libadwaita | Built and tested in CI. Flatpak and AppImage recipes are in [`packaging/`](packaging/) |
| **Command line** | `fileid` and `fileid-tui` | macOS, Linux and Windows, for servers, NAS boxes and the terminal |

All of them use the same engine, so a library scanned on one platform opens on another.

**Downloads.** The [latest release](https://github.com/WebWorldWide/FileID/releases/latest) is v0.1.0 from August 2026. It predates most of what is shown here. To try the current app, build it from source. Signed and notarized builds are not published yet.

## Build from source

You need Rust 1.100 (`rustup`) on every platform. One script at the repository root builds each platform:

```bash
./build.sh --help      # all flags
```

> [!WARNING]
> By default the Mac and Windows builds start from a clean slate: they delete FileID's local library database and settings (on Windows also the downloaded models). Pass `--no-wipe` to keep them.

**macOS** needs Xcode 16 or later with the Metal Toolchain and CMake.

```bash
bash platforms/apple/run.sh --no-wipe    # builds the engine and the app, then opens FileID.app
```

**Windows** needs the .NET 10 SDK and Visual Studio Build Tools 2022 with the UWP MSBuild component.

```powershell
.\platforms\windows\build\build-all.ps1          # engine + app
.\platforms\windows\build\publish-bundle.ps1 -SkipSign   # FileIDSetup.exe and per-architecture MSIs
```

**Linux** needs the GTK4 and libadwaita development packages (`sudo apt install build-essential libgtk-4-dev libadwaita-1-dev`).

```bash
./build.sh -linux --no-run
./platforms/linux/dist/fileid/fileid-linux
```

**CLI and TUI**

```bash
bash scripts/build-tools.sh    # installs fileid, fileid-tui and the engine into ~/.cargo/bin
```

On first launch a welcome sheet offers the core models (tags, search and documents). You can skip it and install them later from Settings. Face grouping is offered separately, on the People page and in Settings, behind a note you confirm. Description and Chat models are optional.

## How it works

FileID is two programs. The **app** is the window you use, written with each platform's own toolkit. The **engine** is a background process written in Rust that reads files, runs the AI models and owns the database. The app starts the engine and restarts it if it crashes, so a bad file or a driver problem does not take the window down.

```
  app (SwiftUI · WinUI 3 · GTK4)
     │   commands ↓   ↑ events
     │   (newline-delimited JSON)
  engine (Rust): scan · AI models · SQLite writer
     │
  library database (SQLite, WAL)
     └── the app reads it directly, read-only
```

- **One contract.** Every command and event is defined once in [`shared/ipc-schema/ipc.schema.json`](shared/ipc-schema/ipc.schema.json) and mirrored as Swift, Rust and C# types. If they drift apart, the build fails.
- **One engine everywhere.** The same Rust engine runs on macOS, Windows and Linux and behind the CLI and TUI. On the Mac it calls Apple's own frameworks through a small Swift library: ImageIO to decode photos, Vision to find faces and read text, and MLX to run the tagging, search and description models on the GPU. On Windows and Linux it runs those models on the CPU with [tract](https://github.com/sonos/tract), a pure-Rust inference library, and the description and Chat models with llama.cpp (Vulkan on Windows).
- **One writer.** Only the engine writes to the database. The app reads through read-only connections, so scrolling never waits for a scan.

### AI models

Every model FileID downloads by default is licensed Apache-2.0 or MIT, so the app can be used and sold freely. The face models are the exception to "commercially clean": they are not part of the default install (see Faces below). Models are downloaded from their upstream Hugging Face repositories when you ask for them; FileID does not redistribute weights. Full list with licences and pinned versions: [`MODELS.md`](shared/docs/MODELS.md).

| Job | Model | Licence |
|---|---|---|
| Tags | RAM++ Swin-L (4,585 tags) | Apache-2.0 |
| Search by description | CLIP ViT-B/32 | MIT |
| Faces (opt-in) | Apple Vision (Mac) or YuNet (Windows, Linux) to find faces, SFace to tell people apart. Downloaded only after you confirm a note: the weights are MIT and Apache-2.0, but their authors trained them on public research datasets whose terms do not clearly allow commercial use | MIT, Apache-2.0 |
| Document search | BGE-small | MIT |
| Descriptions, file names, Chat | Qwen3-VL 2B to 8B, Mistral Small 3.2 and larger models on the Mac (MLX); Qwen2.5-VL 7B, Qwen3-VL 2B to 8B and GLM-4.6V on Windows and Linux (GGUF). FileID suggests the largest one your memory can hold | Apache-2.0, MIT |

Gemma models are opt-in under Google's own terms, which FileID shows before you install one.

## Performance

Measured on a 16 GB M1 Pro MacBook Pro running a release build, scanning a read-only external drive (130,108 photos, videos and documents catalogued). The machine was shared with other work, so treat ranges as ranges.

| What | Result |
|---|---|
| First scan, main pass | 59 to 91 files per second |
| Tagging pass after the scan (RAM++ on the GPU) | 7.4 to 8 files per second, about 2.7 hours for the whole drive |
| Rescan when nothing changed | 0.7 to 6.5 seconds |
| Reopening the app until the file count shows | 0.67 to 1.0 seconds |
| Keyword search over 130,000 files | 50 to 56 ms median, 137 to 354 ms at the 95th percentile |
| Search by description, 95th percentile | 430 to 550 ms |
| Grouping 78,000 faces into people | 62 seconds, 2.6 GB peak memory |
| Exact duplicates found | 1,608 groups, 45.1 GB, listed within seconds |
| Peak memory during the scan | engine 4.5 to 5.4 GB, app 1.05 GB |

The target is 140 files per second on the main pass; it is not met yet. On Windows and Linux the scan runs on the CPU; it has not been measured on Windows or Linux hardware yet.

### An owned stack

FileID replaces third-party code with its own where its own is faster and smaller, and keeps the operating system's frameworks, the model runtimes, TLS, SQLite and the native toolkits. The engine's dependency tree went from 387 crates to 235 (CLI 396 to 236, TUI 434 to 279, GTK app 442 to 293). Each replacement is measured against the code it replaced with `shared/bench` (medians of 7 runs, machine load under 6; see [`STATE.md`](shared/docs/STATE.md)), and release binaries are stripped.

| In-house piece | Replaced | Speed | Stripped size |
|---|---|---|---|
| `fileid-http` (downloads) | reqwest | 2.37x on one stream, 0.38x the CPU a GiB | 0.63x |
| `fileid-pdf` (PDF text) | pdfium, PDFKit | 2.1x and 5.1x on 677 PDFs | 0.13x including libpdfium |
| `fileid-ann` (search index) | instant-distance | builds 7x to 25x faster on one thread, which is how the engine builds (1.10x slower on all cores at 100,000 x 512); queries 1.1x to 2.6x | 0.73x |
| logging | tracing-appender, tracing-subscriber JSON | 1.8x to 2.4x the events a second | 0.47x |
| directory walk | jwalk | level (1.00x to 1.04x), 0.62x to 0.67x the memory | 0.80x |
| memory probes | sysinfo | 1.3x, process size 41x | 0.91x |

Release binaries after stripping (Mac): engine 55.3 MB to 40.9 MB, CLI 46.0 MB to 30.4 MB.

## Known limits

- The face model (SFace) cannot always tell look-alike relatives apart, so a large group can mix siblings. A face model with commercially clean training data does not exist yet, which is why face grouping is opt-in.
- On the Mac, videos that macOS cannot decode get a preview only if they are mkv, avi or webm with H.264, HEVC, Motion-JPEG or VP8. MPG, WMV, VP9 and AV1 files get no preview or visual search.
- On Linux, Deep Analyze sees a PDF's page only when page 1 is a scan; other PDFs are described from their text. Windows draws pages with Windows.Data.Pdf and the Mac with PDFKit, and no FileID package ships pdfium.
- The Windows and Linux apps are tested in CI but have not been checked by hand on real hardware since the latest round of changes.
- No signed, notarized build has been published yet.

## Documentation

- [`ARCHITECTURE.md`](shared/docs/ARCHITECTURE.md): the two-process design, scan pipeline and model stack.
- [`PRIVACY.md`](shared/docs/PRIVACY.md): what FileID never does, and how to verify it.
- [`MODELS.md`](shared/docs/MODELS.md): every model, its licence and why it was chosen.
- [`STATE.md`](shared/docs/STATE.md), [`NEXT.md`](shared/docs/NEXT.md) and [`SHIP.md`](shared/docs/SHIP.md): what changed, what is next, and what is left before 1.0.
- [`DECISIONS.md`](shared/docs/DECISIONS.md): why things are the way they are.

## Contributing

Start with the root [`CLAUDE.md`](CLAUDE.md) for the rules every platform follows: no telemetry, permissively licensed models only, the IPC schema first, and no new dependencies without a written reason. Then read the guide for your platform: [macOS](platforms/apple/CLAUDE.md), [Windows and the engine](platforms/windows/CLAUDE.md), [Linux](platforms/linux/CLAUDE.md). New models go through [`MODELS.md`](shared/docs/MODELS.md) with their licence checked.

## Licence

[Apache-2.0](LICENSE). The bundled fonts (Instrument Serif, Archivo) are under the SIL Open Font License. Third-party licences are listed in [`THIRD_PARTY_NOTICES.txt`](THIRD_PARTY_NOTICES.txt) and audited in [`LICENSES.md`](shared/docs/LICENSES.md). Photos in the README media are public domain or CC0 ([credits](shared/docs/assets/readme/CREDITS.md)).
