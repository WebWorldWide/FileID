# FileID design review

Moving to a Windows PC? Start with the [Windows handoff](WINDOWS_HANDOFF.md).

Open [Current UI](index.html) or [Facelift](facelift.html) in a browser. Switch between macOS, Windows, Linux, TUI, and CLI using the preview controls. Both pages work from disk with the checked-in FileID assets. The [engineering handoff](HANDOFF.md) records the source revision, remaining dependencies, and release checks.

## Production plan

Open the [live task list](production.html) to review dependencies, acceptance criteria, progress and benchmark selections. See [tracking and model tests](production/README.md) for the approval workflow and local commands.

## Current UI

The baseline follows FileID main at `f1b24adc7`. The desktop Library uses a subset of the repository’s public demo photos. Choose **App capture** on macOS for the original capture at supported screens. Windows and Linux are browser reconstructions from the WinUI XAML and GTK source. The TUI uses committed 80×24 screen fixtures. The CLI shows sample commands and illustrative output.

## Facelift

The [design language](../shared/docs/DESIGN_LANGUAGE.md) covers the visual rules, interaction states, accessibility goals and native rollout. The [research notes](research.html) explain the design choices. The navigation uses [editable SVG artwork](media/fileid-marks.svg) and the original FileID mark.

- Search for `mountain`, open a file, move with the arrow keys and press Escape. Use the heart to save a favorite.
- Choose **Rescan** to watch **Scan** and **Analyze** run automatically. Click the checklist to see what each step does, pause or resume, and start **Deep Analyze** if you want longer descriptions.
- In **Best Takes**, compare a suggested group or choose two to four photos or clips. Save a selection to Favorites and try Undo.
- Open **Settings** to adjust the lava lamp, larger text and higher contrast.

The catalog contains 38 sample records. [Photographs](media/SOURCES.md), [utility icons](media/LUCIDE-LICENSE.txt), fonts and scripts load from disk. Chat matches keywords. Capture times, suggestions, descriptions and scan progress are illustrative. Clips and audio have static previews. Reloading resets the session. The native apps and real files are unchanged.
