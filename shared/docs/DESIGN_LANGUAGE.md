# FileID design language

**Facelift proposal · December 2026**

[Interactive preview](../../design-preview/facelift.html) · [Research and rationale](../../design-preview/research.html) · [Current native visual language](VISUAL-LANGUAGE.md) · [Existing port contract](DESIGN_V3_PORT.md)

Use this document for the new browser concept and future native design reviews. The existing native specifications still describe the shipping interfaces. The preview uses local sample data. It never scans a real folder, installs a model or modifies an original.

## The experience

Someone remembers a yellow van in the desert. They should be able to find it by typing “yellow”, recognize it in the grid, enlarge it, save it and come back tomorrow. Someone else knows the filename. Both start in the same Library.

- Put the files first. Give photographs space, keep their natural colors and place filenames on the dark surface below.
- Give each action one name. **Chat** means Chat wherever it appears. **Save to Favorites** says exactly where a choice goes.
- Make work visible. State what is happening, what the person can do now and which steps are optional.
- Let people explore safely. Opening, comparing, favoriting and skipping leave the original alone. Make consequential operations separate, explicit decisions.
- Keep the personality in the logo, the light behind the window and the small details of the controls. The interface still has to work when the light is off.

## Identity and icon artwork

![FileID logo](assets/readme/logo.png)

Use the [original mark](assets/FileID-Logo.svg) and [app icon](assets/readme/logo.png). Preserve the question mark, warning triangle, diagonal stripes and iridescent field. Never tint, crop, stretch or add a second enclosing shape. Use the full-color export on either light or dark system surfaces. Give it at least 6 units of space before the name. The expanded sidebar uses a 40-unit icon and 30-unit FileID wordmark. The compact navigation button uses a 32-unit icon with a separate panel symbol. Use the app icon as the favicon.

![FileID navigation artwork](../../design-preview/media/fileid-marks.svg)

The [editable SVG](../../design-preview/media/fileid-marks.svg) contains eleven named groups on one 352 × 32 canvas. Each occupies a 32 × 32 cell. Keep the same order in [fileid-icons.js](../../design-preview/fileid-icons.js). For a new destination, append one cell, expand the SVG viewBox and width, and update the CSS sheet width to 100% times the number of marks.

- Draw at 32, review at 24 and check the Chat control at 23. Use a recognizable outline, a pearl face lit from the upper left, a dark recessed detail and one visible edge of foil. Leave about two units clear around most shapes.
- Library uses stacked photographs. Favorites uses a heart. People uses two figures. Search & Moments combines a lens and a play triangle. Deep Analyze uses a folded document. Chat carries the question mark in a pair of speech bubbles. Best Takes uses a starred frame. Duplicates uses matching sheets. Organize Folders shows a folder and arrow. File Tools uses crossed tools. Settings uses a gear.
- Pair every destination with visible text. Indicate the active page with a yellow label, a tinted background and programmatic current state. Preserve the artwork.
- Keep small utility symbols simple. Arrows, close, list and zoom use the [local Lucide subset](../../design-preview/media/LUCIDE-LICENSE.txt) at 14–22 units. Give icon buttons a spoken name and matching tooltip. Hide decorative artwork from assistive technology.

## Color and material

| Role | Value | Use |
| --- | --- | --- |
| Black | `#080808` | Window base, text on yellow, solid high-contrast surface |
| Graphite | `#171717` | Reading panels and preview details |
| White | `#FFFFFF` | Titles, filenames and essential text |
| Secondary white | `#D6D6D6` | Captions, locations and supporting text |
| Yellow | `#FFCC00` | Primary action, selected filter, favorite, check and focus |
| Yellow hover | `#FFE166` | Hovered primary button |
| Divider | White at 12.5% | One-unit boundary between adjacent panes |
| Selection | Yellow at 11% with a 14% inset line | Active navigation row |
| Foil | Yellow → `#FFF4B1` → `#AFF3D6` → `#C5E5FF` → `#D0B6F8` → `#FFC6DE` | Reflected light, icon edges and progress fill |

The progress fill runs at 112 degrees with stops at 6, 34, 51, 66, 84 and 100 percent. The foil hues stay together. Use a label and symbol for success, activity or a warning. Never use the color of a glow as the only indication of a state. Keep brand colors off user media.

**Contrast checks.** Black on yellow measures 13.25 to 1. On a flat `#505050` test patch, white measures 8.06 to 1, secondary white 5.55 to 1 and yellow 5.33 to 1. These are calculated pairs. Check rendered composites at the brightest point of the animation, including during scanning. Target at least 4.5 to 1 for ordinary text and 3 to 1 for essential graphics and large type. Increase the dark backing wherever a moving highlight defeats these targets.

### Frosted lava lamp

1. Paint a single black field across the full window. Put six overlapping, soft-edged shapes behind the content. Place yellow near the lower left, lower center and upper left. Carry foil through the middle left and both right corners.
2. Blur the light by 32–76 units. Translate, rotate and gently stretch each shape on its own 24–36 second alternating cycle. Offset the starting phases. The layout and text stay still.
3. Add one stationary 256 × 256 fine dither tile above the light. The [browser implementation](../../design-preview/facelift.js) generates the tile once. Keep grain off photos and type. Avoid per-frame random noise.
4. Darken the main pane with black at roughly 56–67%. Let more light through the lower sidebar behind the opaque controls. The scan panel gets a dark backing and a quiet one-unit rim.
5. **Settings → Lava lamp** is the sole control. Full uses the default treatment. Calm reduces opacity to 53% and lengthens cycles by 1.7 times. Off removes the lamp. Reduced motion freezes ambient animation. Reduced transparency or higher contrast removes the effect. Respect OS preferences even when Full is selected.

## Type, space and layout

Use the bundled [Instrument Serif and Archivo files](../../website/assets/fonts/). Fall back to Georgia and the system sans serif. Keep full filenames available in the preview. Use tabular numbers for time, counts and progress.

| Element | Type | Size and rhythm |
| --- | --- | --- |
| Page title | Instrument Serif regular | 46–66 desktop, 44 compact, line height 1 |
| Section title | Instrument Serif regular | 32, line height 1.15 |
| Reading text | Archivo regular | 16, line height 1.55, about 56–68 characters per line |
| Navigation and filenames | Archivo medium | 15, 14 on compact file tiles |
| Controls and metadata | Archivo regular or medium | 13–16, visible text on frequent actions |
| Sidebar group | Archivo semibold | 12, uppercase, 0.12 em tracking |
| Larger text | Archivo | 18–19 for primary content, 16 for key metadata, wrap filenames |

Use logical units in native layouts. Align controls to a four-unit rhythm. Start with 8 between closely related controls, 12 between icon and label, 16 for panel padding and 24–32 between groups. Allow optical adjustments for the shape of type. Use corners of 8 for small controls, 10–12 for rows and images, 16 for the scan panel and 18 for the viewer. Keep panels flush and avoid a separate container around every file.

| Window | Composition |
| --- | --- |
| Wide desktop | Sidebar 252–282, toolbar 76, content gutter 24–44. Image grid typically uses 18 horizontal and 28 vertical gaps. |
| Up to 1090 wide | Reduce gutter to 21 and simplify window controls. Let filters wrap. |
| Up to 940 wide | Replace the size slider with a cycle button. Preserve visible filter names. Move secondary list details into preview. |
| Up to 760 wide | Sidebar becomes a drawer. Keep the logo, search and Chat visible. Use 16-unit gutters, two default columns and 12-unit gaps. Stack comparison items when necessary. |
| Short or enlarged | Reduce gaps first. Let navigation scroll. At very short heights the entire pane can scroll so Settings and the last file stay reachable. |

Prefer 44–48 unit touch targets, especially for primary actions. Dense desktop rows may compress to 34. Keep focus outlines outside the target with space to spare. Check actual touch behavior on hardware before shipping.

## How the app works

### Library, search and preview

The top field filters the visible collection. Location, file type and query combine. Clearing a query preserves the other filters. Show a live result count and a clear way to return to all files. Search & Moments includes scene examples. People shows portraits in the sample library. A native identity match needs a review path for corrections.

Open a file to see the full frame, tags, location, date and size. Previous, next and the filmstrip follow the filtered order. Escape returns focus to the file reached. Show the heart on hover, keyboard focus and touch. A filled heart and the Favorites count confirm a save. In an empty Favorites view, explain how to use the heart.

Chat has its own labeled button. Suggest familiar words or scenes and return files that can be opened directly. The sample uses keyword matching. A native answer should identify the files behind it and state when a local model is unavailable.

### Scan, Analyze and Deep Analyze

The lower left panel remains in place while browsing. Show all three rows, including the optional one. The entire checklist opens the same Deep Analyze page as the sidebar destination.

| Step | What it does | When to advance |
| --- | --- | --- |
| 1 · Scan | Finds the files in the chosen folders. | Start automatically on Rescan. Show a count while the total is unknown. |
| 2 · Analyze | Adds tags and other searchable details. | Continue automatically. The library is ready when this pass finishes. |
| 3 · Deep Analyze | Adds longer descriptions to eligible files. | Mark Optional. Show the eligible count and require **Start Deep Analyze**. Browsing works without this step. |

Use a numbered circle for upcoming work, a percentage on the running row, a check and Done for finished work, and Paused for suspended work. The eight-unit rounded bar and file count describe the **current step**. Reset the bar only when the step label changes. Pause retains the count. Resume continues from it. Announce transitions without reading each tick. Keep both views synchronized as the user navigates.

The [sample workflow](../../design-preview/analysis.js) simulates two automatic passes over 38 records and one optional pass over 34 photos and clips. Descriptions are prewritten. Native tagging can overlap discovery. Derive stages from engine events and actual eligibility. Never infer elapsed time from this demo. Before a real run, explain model requirements, downloads and excluded files. Handle unavailable models, offline folders, cancellation and partial success. Report how many files succeeded and offer retry for the remainder.

### Best Takes

**Goal** — Help someone choose between similar shots without worrying about losing a file.

1. Scope to the selected location. Show groups with a scene name, count and media type. Keep photos and clips separate. Show the folder, date and elapsed capture time above the comparison.
2. Use the native catalog’s capture times and similarity evidence. Collapse equivalent copies and sidecars. Exclude failed, derived or already assigned records. Keep related sessions separate from a short burst. See the [grouping implementation](https://github.com/WebWorldWide/FileID/blob/f1b24adc7/platforms/windows/src/engine/src/commands/catalog_take_auto.rs).
3. The [browser example](../../design-preview/takes.js) substitutes curated scene labels and times for inference. It requires two or more items with the same folder, date, scene and type. Photo gaps are at most 4 seconds across 30 seconds, up to 60 items. Clip gaps are at most 15 minutes across an hour, up to 24 items. These cases illustrate the interaction. The production engine owns matching.
4. **Choose files** lets the user compare two to four photos or two to four clips by hand. Explain the limit and disable incompatible choices. Offer Cancel. Manual comparisons require no similarity claim.
5. Show complete frames, filenames, capture times and duration where available. State when clips are represented by stills. **Enlarge** opens the viewer. A suggestion needs one visible, verifiable reason. Omit the suggestion when evidence is weak. Start with nothing selected.
6. Pick one or several. Pair the yellow border with a check and Selected. Show a count. Enable **Save to Favorites** after a selection. **Skip group** moves on. Neither action removes files.
7. Show an Undo action with the last decision. Undo restores the previous picks and removes only favorites added by that decision. Preserve prior favorites and later manual changes. End with **Open Favorites** or **Review again**. If there are no matches, offer another location or manual comparison.

### Other tools

| Destination | First decision | Protection |
| --- | --- | --- |
| Duplicates | Compare copies and choose which to keep. | Place the location and choice next to each copy. A keep choice alone never deletes anything. |
| Organize Folders | Inspect proposed groups and their contents. | Show current and proposed paths before a move. Require confirmation and keep an undo record. |
| File Tools | Open a source and inspect size, location and details. | Name the output and destination before export. Keep the source by default. |
| Settings | Choose lamp intensity, larger text or higher contrast. | Apply immediately. Keep keyboard help visible. Preserve native accessibility settings. |

The browser demonstrates inspection and selection. Filesystem changes, model setup, real playback and persistent history belong to the native implementation.

## Interaction and release checks

Use familiar platform controls and accessible names. Tab follows reading order. Enter or Space activates a focused button. Command-K on Mac or Control-K elsewhere focuses search. Arrow keys move through files. Escape closes the active layer first. Move focus into dialogs, keep it inside and return it on dismissal. Give unavailable previews a text fallback. For errors, name the affected file, state what was preserved and offer a next action.

Use SwiftUI and AppKit on macOS, WinUI on Windows and GTK on Linux. Respect each system's text scaling, window controls and keyboard conventions. TUI and CLI should retain the same stage names, counts and action verbs in plain text. Keep machine-readable output free of decoration. The browser’s platform switcher and comparison footer are review tools.

Before adopting the design, check the following with the same sample files on each platform.

- [ ] Find a file by name and by scene, change view, enlarge it, save it and return to the same item.
- [ ] Pause each stage, navigate away and resume. Verify that Deep Analyze waits for a decision and that a failed run never appears complete.
- [ ] Compare photos and clips, select two, undo, check a previous favorite and recover from an empty location.
- [ ] Try long names, missing thumbnails, narrow and short windows, 200% zoom, keyboard-only navigation, screen readers, reduced motion and high contrast.
- [ ] Observe a younger first-time user and an older first-time user independently. Ask what the app is doing, what will happen to unselected photos and how to undo. Record hesitation and mistaken actions. Revise any step that needs coaching.

These checks are acceptance goals. Browser layout checks alone cannot establish accessibility or usability for every age.
