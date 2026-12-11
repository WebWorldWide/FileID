//! Pure `&App` to terminal-cell rendering. The UI paints its own near-black surface,
//! uses FileID's gold/lavender/cyan/pink palette, and pairs every color cue with
//! text or a symbol so status remains readable without color perception.

use crate::term::layout::{Alignment, Constraint, Layout, Rect, Rects};
use crate::term::style::{Color, Modifier, Style};
use crate::term::text::{Line, Span, Text};
use crate::term::widgets::{
    Block, Borders, Clear, Frame, Gauge, List, ListItem, ListState, Paragraph, Wrap,
};

use crate::app::{App, BrowseRow, Browser, DirCounts, DownloadState, Tab, dir_label};
use crate::context::terminal_text;
use crate::data::{PLAN_CAP, short};
use fileid_engine::util::display::{self, file_size_i64, fmt_date};

// ── Palette ──
/// Main panel background (`#141417`). Painted under the whole UI so light
/// terminal themes can't render the gold/light foreground invisibly.
const BG: Color = Color::Rgb(20, 20, 23);
/// Elevated surface (`#1b1b21`) — modals, overlays.
const SURFACE: Color = Color::Rgb(27, 27, 33);
/// Near-white body text (`#e6e6ea`) — strong contrast on `BG`.
const FG: Color = Color::Rgb(230, 230, 234);
/// Quieter body text for unselected list rows (`#cfcfd6`).
const SECONDARY: Color = Color::Rgb(207, 207, 214);
/// Secondary labels (`#9a9aa4`).
const DIM: Color = Color::Rgb(154, 154, 164);
/// Tertiary / hint text (`#84848e`), 4.97:1 against `BG`.
const FAINT: Color = Color::Rgb(132, 132, 142);
/// Inactive tab label (`#91919a`).
const TAB_OFF: Color = Color::Rgb(145, 145, 154);
/// Hairline divider (`#25252c`).
const DIVIDER: Color = Color::Rgb(37, 37, 44);
/// Panel border (`#2a2a32`).
const BORDER: Color = Color::Rgb(42, 42, 50);
/// Key-pill background (`#23232b`).
const PILL_BG: Color = Color::Rgb(35, 35, 43);
const GOLD: Color = Color::Rgb(255, 204, 0);
/// Muted gold for a focused panel's border — `rgba(255,204,0,.30)` over `BG`.
const GOLD_DIM: Color = Color::Rgb(91, 76, 21);
/// Selected-row tint — `rgba(255,204,0,.14)` over `BG`.
const SEL_BG: Color = Color::Rgb(53, 46, 20);
const LAVENDER: Color = Color::Rgb(177, 155, 206);
const CYAN: Color = Color::Rgb(160, 226, 234);
const PINK: Color = Color::Rgb(242, 166, 192);
/// "Kept / safe / on-device" green (`#86d9a4`) — privacy + keep markers.
const GREEN: Color = Color::Rgb(134, 217, 164);
/// The install gauge's unfilled track — a dark gold-brown (`#302a1c`) so the
/// gold fill reads clearly against it inside the gold-tinted banner band.
const GAUGE_TRACK: Color = Color::Rgb(48, 42, 28);

/// Top-level vertical split: header (2) · body · status line (1) · key bar (1). The body stays at index 1, which callers depend on.
pub fn frame_chunks(area: Rect) -> Rects {
    Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(area)
}

pub fn render(f: &mut Frame, app: &App) {
    let area = f.area();
    // Paint first: later widgets patch only fg, so this bg shows through on light and dark terminals alike.
    f.render_widget(Block::default().style(Style::default().bg(BG).fg(FG)), area);

    let chunks = frame_chunks(area);
    render_header(f, app, chunks[0]);
    render_body(f, app, chunks[1]);
    render_status(f, app, chunks[2]);
    render_key_bar(f, app, chunks[3]);
    if app.show_help {
        render_help(f, area);
    }
    if let Some(browser) = &app.browser {
        render_browser(f, browser, area);
    }
    if app.input_active {
        render_input(f, app, area);
    }
    if let Some(offer) = &app.download_offer {
        render_download_offer(f, offer, area);
    }
}

/// Header: brand and numbered tabs on row 0, then a hairline with a gold underline under the active tab.
fn render_header(f: &mut Frame, app: &App, area: Rect) {
    const FULL: [&str; 6] = [
        "Library",
        "People",
        "Cleanup",
        "Deep Analyze",
        "Restructure",
        "Settings",
    ];
    const COMPACT: [&str; 6] = ["Lib", "Ppl", "Clean", "Analyze", "Tidy", "Set"];
    const MINIMAL: [&str; 6] = ["", "", "", "", "", ""];

    let width_for = |names: &[&str; 6], brand_gap: usize, tab_gap: usize| {
        6 + brand_gap
            + names
                .iter()
                .map(|name| 1 + usize::from(!name.is_empty()) + name.chars().count())
                .sum::<usize>()
            + tab_gap * (names.len() - 1)
    };
    let (names, brand_gap, tab_gap) = if width_for(&FULL, 3, 3) <= area.width as usize {
        (&FULL, "   ", "   ")
    } else if width_for(&COMPACT, 3, 3) <= area.width as usize {
        (&COMPACT, "   ", "   ")
    } else {
        (&MINIMAL, "  ", " ")
    };

    let mut spans: Vec<Span> = Vec::with_capacity(Tab::ALL.len() * 2 + 2);
    spans.push(Span::styled(
        "FileID",
        Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::raw(brand_gap));
    let mut col = area.x.saturating_add(6 + brand_gap.chars().count() as u16);
    let mut active: Option<(u16, u16)> = None;
    for (i, t) in Tab::ALL.iter().enumerate() {
        let label = if names[i].is_empty() {
            format!("{}", i + 1)
        } else {
            format!("{} {}", i + 1, names[i])
        };
        let w = label.chars().count() as u16;
        if *t == app.tab {
            spans.push(Span::styled(
                label,
                Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
            ));
            active = Some((col, w));
        } else {
            spans.push(Span::styled(label, Style::default().fg(TAB_OFF)));
        }
        col = col.saturating_add(w);
        if i + 1 < Tab::ALL.len() {
            spans.push(Span::raw(tab_gap));
            col = col.saturating_add(tab_gap.chars().count() as u16);
        }
    }
    f.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect { height: 1, ..area },
    );

    if area.height < 2 {
        return;
    }
    let row1 = Rect {
        y: area.y + 1,
        height: 1,
        ..area
    };
    let rule = "─".repeat(area.width as usize);
    f.render_widget(
        Paragraph::new(Span::styled(rule, Style::default().fg(DIVIDER))),
        row1,
    );
    if let Some((sx, w)) = active {
        let right = area.x.saturating_add(area.width);
        if w > 0 && sx < right {
            let seg_w = w.min(right - sx);
            let seg = Rect {
                x: sx,
                y: area.y + 1,
                width: seg_w,
                height: 1,
            };
            let bar = "─".repeat(seg_w as usize);
            f.render_widget(
                Paragraph::new(Span::styled(
                    bar,
                    Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
                )),
                seg,
            );
        }
    }
}

fn render_body(f: &mut Frame, app: &App, area: Rect) {
    let area = render_model_banner(f, app, area);
    // Only the Library tab shows the welcome; Settings and its model-download prompt
    // must stay reachable before the first scan creates the library DB.
    if !app.data.db_exists && !app.loading && app.tab == Tab::Library {
        render_welcome(f, app, area);
        return;
    }
    match app.tab {
        Tab::Library => render_library(f, app, area),
        Tab::People => render_people(f, app, area),
        Tab::Cleanup => render_cleanup(f, app, area),
        Tab::DeepAnalyze => render_deep_analyze(f, app, area),
        Tab::Restructure => render_restructure(f, app, area),
        Tab::Settings => render_settings(f, app, area),
    }
}

/// Gold-tinted notice above every tab's body while AI models are missing or downloading, not a fleeting status message. Returns the body area below it.
fn render_model_banner(f: &mut Frame, app: &App, area: Rect) -> Rect {
    if let Some(dl) = &app.download {
        if area.height >= 2 {
            return render_download_gauge(f, dl, area);
        }
        return area;
    }
    if app.missing_models.is_empty() || area.height < 2 {
        return area;
    }
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(area);
    let pill = Style::default()
        .fg(Color::Black)
        .bg(GOLD)
        .add_modifier(Modifier::BOLD);
    let line = Line::from(vec![
        Span::styled(" ⚠ ", pill),
        Span::styled(
            "  AI models not installed — press ",
            Style::default().fg(FG).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" D ", pill),
        Span::styled(
            " to download (~1.6 GB). Tags, faces & search need them.",
            Style::default().fg(FG),
        ),
    ]);
    f.render_widget(
        Paragraph::new(line).style(Style::default().bg(SEL_BG)),
        rows[0],
    );
    rows[1]
}

/// The AI-model install gauge band: title, a [`Gauge`] with the overall percent, and the live label where there is room. Degrades to a 2-row band on short terminals; the percent is clamped so the widget cannot panic.
fn render_download_gauge(f: &mut Frame, dl: &DownloadState, area: Rect) -> Rect {
    let pct = dl.percent.min(100);
    let band_h = if area.height >= 5 { 3 } else { 2 };
    let rows = Layout::vertical([Constraint::Length(band_h), Constraint::Min(0)]).split(area);
    let band = rows[0];
    f.render_widget(Block::default().style(Style::default().bg(SEL_BG)), band);

    let inner = if band_h == 3 {
        Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(band)
    } else {
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).split(band)
    };

    let title = if dl.done {
        Line::from(vec![
            Span::styled(
                " ✓ ",
                Style::default()
                    .fg(Color::Black)
                    .bg(GREEN)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "  AI models installed — press ",
                Style::default().fg(GREEN).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " s ",
                Style::default()
                    .fg(Color::Black)
                    .bg(GOLD)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" to scan with full AI", Style::default().fg(GREEN)),
        ])
    } else {
        Line::from(vec![
            Span::styled(
                " ⟳ ",
                Style::default()
                    .fg(Color::Black)
                    .bg(GOLD)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "  Installing AI models…",
                Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
            ),
        ])
    };
    f.render_widget(
        Paragraph::new(title).style(Style::default().bg(SEL_BG)),
        inner[0],
    );

    let bar = if dl.done { GREEN } else { GOLD };
    let gauge = Gauge::default()
        .gauge_style(Style::default().fg(bar).bg(GAUGE_TRACK))
        .percent(pct)
        .label(Span::styled(
            format!("{pct}%"),
            Style::default().fg(FG).add_modifier(Modifier::BOLD),
        ));
    f.render_widget(gauge, inner[1]);

    if band_h == 3 {
        let label = truncate(&dl.label, band.width.saturating_sub(2) as usize);
        f.render_widget(
            Paragraph::new(Span::styled(format!("  {label}"), Style::default().fg(DIM)))
                .style(Style::default().bg(SEL_BG)),
            inner[2],
        );
    }
    rows[1]
}

/// First-run / empty-library welcome. Plain words about what FileID is, three
/// numbered next-steps in brand colors, and the on-device privacy reassurance.
fn render_welcome(f: &mut Frame, app: &App, area: Rect) {
    let step = |n: &'static str, color: Color, head: &'static str, sub: &'static str| {
        vec![
            Line::from(vec![
                Span::styled(
                    format!("  {n}  "),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(head, Style::default().fg(FG)),
            ]),
            Line::from(Span::styled(
                format!("     {sub}"),
                Style::default().fg(FAINT),
            )),
        ]
    };

    let mut lines = vec![
        Line::from(Span::styled(
            "Welcome to FileID",
            Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Point FileID at a folder and it builds one searchable library that",
            Style::default().fg(DIM),
        )),
        Line::from(vec![
            Span::styled("understands what's ", Style::default().fg(DIM)),
            Span::styled("inside", Style::default().fg(SECONDARY)),
            Span::styled(
                " your files — photos, PDFs, videos, docs.",
                Style::default().fg(DIM),
            ),
        ]),
        Line::from(""),
    ];
    lines.extend(step(
        "1",
        GOLD,
        "Press  s  to pick a folder to scan",
        "a file browser opens — no typing needed",
    ));
    lines.extend(step(
        "2",
        CYAN,
        "Wait while it reads your files",
        "progress shows on the status line below",
    ));
    lines.extend(step(
        "3",
        LAVENDER,
        "Browse, search, and tidy up",
        "switch tabs with Tab or the number keys",
    ));
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("● ", Style::default().fg(GREEN)),
        Span::styled(
            "Everything stays on this computer. No cloud, no telemetry.",
            Style::default().fg(DIM),
        ),
    ]));

    if app.scratch {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "This is a private scratch library — it starts empty and only ever holds",
            Style::default().fg(FAINT),
        )));
        lines.push(Line::from(Span::styled(
            "what you scan here. Open another with  --db <path>  (e.g. the desktop app's).",
            Style::default().fg(FAINT),
        )));
        lines.push(Line::from(Span::styled(
            format!("scratch: {}", short(&app.db_label)),
            Style::default().fg(FAINT),
        )));
    } else {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("Resolved path: {}", short(&app.db_label)),
            Style::default().fg(FAINT),
        )));
        lines.push(Line::from(Span::styled(
            "Or index from the CLI:  fileid scan <path> --models  …then reload with  r",
            Style::default().fg(FAINT),
        )));
    }

    let p = Paragraph::new(Text::from(lines))
        .wrap(Wrap { trim: true })
        .block(focus_block("FileID"));
    f.render_widget(p, area);
}

fn render_library(f: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(area);
    let visible = app.visible_files();

    if app.scanning {
        let status = truncate(&app.status, rows[0].width.saturating_sub(22) as usize);
        render_context(
            f,
            rows[0],
            vec![
                Span::styled("⟳ ", Style::default().fg(GOLD).add_modifier(Modifier::BOLD)),
                Span::styled("Reading your files…  ", Style::default().fg(GOLD)),
                Span::styled(status, Style::default().fg(DIM)),
            ],
            None,
        );
    } else {
        let left = if app.search_active {
            vec![
                Span::styled("⌕ ", Style::default().fg(CYAN)),
                Span::styled(terminal_text(&app.search), Style::default().fg(FG)),
                Span::styled("█", Style::default().fg(GOLD)),
            ]
        } else if !app.search.is_empty() {
            vec![
                Span::styled("⌕ ", Style::default().fg(CYAN)),
                Span::styled(
                    format!("/{}", terminal_text(&app.search)),
                    Style::default().fg(FG),
                ),
            ]
        } else {
            vec![
                Span::styled("⌕ ", Style::default().fg(CYAN)),
                Span::styled(
                    "Type to search by name or what's inside…",
                    Style::default().fg(FAINT),
                ),
            ]
        };
        let count = library_count_label(
            app.search.is_empty(),
            app.visible_truncated(),
            app.data.total_files,
            app.data.files.len(),
            visible.len(),
        );
        render_context(f, rows[0], left, Some(count));
    }

    if visible.is_empty() && !app.scanning {
        if app.search_pending() {
            render_empty(
                f,
                rows[1],
                "Files",
                "Searching…",
                "Looking through names and the text inside files.",
                None,
            );
        } else if !app.search.is_empty() {
            render_empty(
                f,
                rows[1],
                "Files",
                "No matches.",
                &format!(
                    "Nothing in this library matches \u{201c}{}\u{201d}.",
                    terminal_text(&app.search)
                ),
                Some(cta("Esc", "clear the search")),
            );
        } else {
            render_empty(
                f,
                rows[1],
                "Files",
                "No files yet.",
                "FileID builds one searchable library from a folder you pick — photos, PDFs, videos and docs, with tags and text it reads on-device.",
                Some(cta("s", "pick a folder and scan it")),
            );
        }
        return;
    }

    let cursor = app.cursor_clamped(visible.len());
    let cols =
        Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).split(rows[1]);
    let cw = content_width(cols[0]);
    render_calm_list(f, cols[0], "Files", &visible, cursor, |fr| file_row(cw, fr));
    render_file_detail(f, app, cols[1], visible.get(cursor).copied());
}

fn render_file_detail(f: &mut Frame, app: &App, area: Rect, file: Option<&crate::data::FileRow>) {
    let block = titled_block("Preview", CYAN);
    let Some(fr) = file else {
        let p = Paragraph::new(Span::styled(
            "Select a file to see its details.",
            Style::default().fg(DIM),
        ))
        .block(block);
        f.render_widget(p, area);
        return;
    };

    let mut lines = vec![
        Line::from(Span::styled(
            "▦  no inline preview in the terminal",
            Style::default().fg(FAINT),
        )),
        Line::from(""),
        Line::from(Span::styled(
            basename(&fr.path),
            Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(short(&fr.path), Style::default().fg(FAINT))),
        Line::from(""),
        kv(
            "Kind",
            &format!(
                "{} · {}",
                friendly_kind(&fr.kind),
                fr.extension.to_uppercase()
            ),
        ),
        kv("Size", &file_size_i64(fr.size)),
        kv(
            "Modified",
            &fr.modified.map_or_else(|| "—".into(), fmt_date),
        ),
    ];
    let contains = match (fr.has_text, fr.has_faces) {
        (true, true) => Some("text · faces"),
        (true, false) => Some("text"),
        (false, true) => Some("faces"),
        (false, false) => None,
    };
    if let Some(c) = contains {
        lines.push(kv("Contains", c));
    }

    lines.push(Line::from(""));
    lines.push(section("Tags"));
    match app.data.tags.get(&fr.id).filter(|t| !t.is_empty()) {
        Some(tags) => lines.push(Line::from(Span::styled(
            terminal_text(&tags.join("  ·  ")),
            Style::default().fg(LAVENDER),
        ))),
        None => lines.push(Line::from(Span::styled(
            "none yet",
            Style::default().fg(FAINT),
        ))),
    }

    if let Some(snip) = app.data.snippets.get(&fr.id) {
        lines.push(Line::from(""));
        lines.push(section("What's in it"));
        lines.push(Line::from(Span::styled(
            terminal_text(snip),
            Style::default().fg(DIM),
        )));
    }

    let p = Paragraph::new(Text::from(lines))
        .wrap(Wrap { trim: true })
        .block(block);
    f.render_widget(p, area);
}

fn render_people(f: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(area);
    if app.data.people.is_empty() {
        render_context(
            f,
            rows[0],
            vec![Span::styled(
                "People — faces the engine grouped automatically.",
                Style::default().fg(DIM),
            )],
            None,
        );
        render_empty(
            f,
            rows[1],
            "Groups",
            "No people yet.",
            "FileID detects faces during a full scan and groups the ones that match into people you can name. Needs the AI face models installed.",
            Some(cta("s", "scan a folder to detect & group faces")),
        );
        return;
    }
    render_context(
        f,
        rows[0],
        vec![Span::styled(
            format!(
                "FileID grouped the faces it found into {}.",
                plural(app.data.people.len(), "group", "groups")
            ),
            Style::default().fg(DIM),
        )],
        None,
    );
    let cw = content_width(rows[1]);
    render_calm_list(f, rows[1], "Groups", &app.data.people, app.cursor(), |p| {
        person_row(cw, p)
    });
}

fn render_cleanup(f: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(area);
    if app.data.dupes_pending {
        // The snapshot painted but the deferred live verification is still
        // reading files — say so instead of a misleading "none found".
        render_context(
            f,
            rows[0],
            vec![Span::styled(
                "Cleanup — verifying duplicates against file contents…",
                Style::default().fg(DIM),
            )],
            None,
        );
        render_empty(
            f,
            rows[1],
            "Duplicate sets",
            "Verifying duplicates…",
            "Cleanup reads each candidate file to confirm true byte-for-byte copies. The other tabs are ready now; this list fills in when verification finishes.",
            None,
        );
        return;
    }
    if app.data.dupes.is_empty() {
        let context = if app.data.dupes_truncated {
            format!(
                "Cleanup — partial preview of {} same-size candidates.",
                app.data.dupe_candidate_count
            )
        } else {
            "Cleanup — files saved more than once.".to_string()
        };
        render_context(
            f,
            rows[0],
            vec![Span::styled(context, Style::default().fg(DIM))],
            None,
        );
        render_empty(
            f,
            rows[1],
            "Duplicate sets",
            if app.data.dupes_truncated {
                "No duplicates in this partial preview."
            } else {
                "No duplicates found."
            },
            "Cleanup spots files saved more than once by hashing their contents during a scan. It's a read-only preview — FileID never deletes anything here.",
            Some(cta("s", "scan a folder to check for duplicates")),
        );
        return;
    }
    let mut context = vec![
        Span::styled("Same file saved more than once. ", Style::default().fg(DIM)),
        Span::styled("This is a read-only preview", Style::default().fg(GREEN)),
        Span::styled(
            " — the first copy is the one worth keeping.",
            Style::default().fg(DIM),
        ),
    ];
    if app.data.dupes_truncated {
        context.insert(
            0,
            Span::styled(
                "PARTIAL DUPLICATE PREVIEW · ",
                Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
            ),
        );
    }
    render_context(f, rows[0], context, None);

    let cols =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).split(rows[1]);
    let cursor = app.cursor();
    let cw = content_width(cols[0]);
    render_calm_list(f, cols[0], "Duplicate sets", &app.data.dupes, cursor, |g| {
        dup_row(cw, g)
    });

    // Read-only: FileID never deletes here.
    let block = titled_block("Copies", CYAN);
    let detail = match app.data.dupes.get(cursor) {
        Some(g) => {
            let mut lines = vec![
                section(&format!(
                    "{} of this file",
                    plural(g.copies as usize, "copy", "copies")
                )),
                Line::from(""),
            ];
            for (i, p) in g.paths.iter().enumerate() {
                if i == 0 {
                    lines.push(Line::from(vec![
                        Span::styled(
                            "keep ",
                            Style::default().fg(GREEN).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(short(p), Style::default().fg(SECONDARY)),
                    ]));
                } else {
                    lines.push(Line::from(vec![
                        Span::styled("dup  ", Style::default().fg(PINK)),
                        Span::styled(short(p), Style::default().fg(DIM)),
                    ]));
                }
            }
            if g.copies > g.paths.len() as i64 {
                lines.push(Line::from(Span::styled(
                    format!("… and {} more copies", g.copies - g.paths.len() as i64),
                    Style::default().fg(FAINT),
                )));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Read-only preview — FileID never deletes anything here.",
                Style::default().fg(FAINT),
            )));
            Paragraph::new(Text::from(lines)).wrap(Wrap { trim: true })
        }
        None => Paragraph::new(Span::styled("—", Style::default().fg(DIM))),
    };
    f.render_widget(detail.block(block), cols[1]);
}

fn render_deep_analyze(f: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(area);
    let count = app.data.total_analyses.max(0) as usize;
    render_context(
        f,
        rows[0],
        vec![
            Span::styled(
                "Deep Analyze — captions and suggested names generated on-device.",
                Style::default().fg(DIM),
            ),
            if app.data.analyses_truncated {
                Span::styled("  PARTIAL LIST", Style::default().fg(GOLD))
            } else {
                Span::raw("")
            },
        ],
        Some(plural(count, "result", "results")),
    );
    if app.data.analyses.is_empty() {
        render_empty(
            f,
            rows[1],
            "Deep Analyze",
            "No analyzed files yet.",
            "Run Deep Analyze in a FileID desktop app, then reload here to review its captions and filename suggestions. Applying names remains an explicit desktop action.",
            Some(cta("r", "reload results from the library")),
        );
        return;
    }

    let cols =
        Layout::horizontal([Constraint::Percentage(44), Constraint::Percentage(56)]).split(rows[1]);
    let cursor = app.cursor();
    let content_w = content_width(cols[0]);
    render_calm_list(
        f,
        cols[0],
        "Analyzed files",
        &app.data.analyses,
        cursor,
        |row| analyze_row(content_w, row),
    );

    let detail = match app.data.analyses.get(cursor) {
        Some(row) => {
            let mut lines = vec![
                section("Original"),
                Line::from(Span::styled(
                    basename(&row.path),
                    Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(short(&row.path), Style::default().fg(FAINT))),
            ];
            if let Some(name) = &row.proposed_name {
                lines.extend([
                    Line::from(""),
                    section("Suggested filename"),
                    Line::from(Span::styled(
                        terminal_text(name),
                        Style::default().fg(LAVENDER),
                    )),
                ]);
            }
            if !row.description.is_empty() {
                lines.extend([
                    Line::from(""),
                    section("Description"),
                    Line::from(Span::styled(
                        terminal_text(&row.description),
                        Style::default().fg(FG),
                    )),
                ]);
            }
            lines.push(Line::from(""));
            lines.push(kv("Model", row.model.as_deref().unwrap_or("—")));
            lines.push(kv(
                "Analyzed",
                &row.analyzed_at.map_or_else(|| "—".into(), fmt_date),
            ));
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Review-only — no filename is changed from the terminal.",
                Style::default().fg(GREEN),
            )));
            Paragraph::new(Text::from(lines)).wrap(Wrap { trim: true })
        }
        None => Paragraph::new(Span::styled("Select a result.", Style::default().fg(DIM))),
    };
    f.render_widget(detail.block(titled_block("Review", CYAN)), cols[1]);
}

fn render_restructure(f: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(area);
    if app.data.plan.is_empty() {
        let context = if app.data.plan_truncated {
            vec![Span::styled(
                format!(
                    "Partial preview — newest {PLAN_CAP} of {} indexed files.",
                    app.data.plan_candidate_count
                ),
                Style::default().fg(GOLD),
            )]
        } else {
            vec![Span::styled(
                "Restructure — a suggested tidy-up.",
                Style::default().fg(DIM),
            )]
        };
        render_context(f, rows[0], context, None);
        render_empty(
            f,
            rows[1],
            "Suggested moves",
            if app.data.plan_truncated {
                "No moves in this partial preview."
            } else if app.data.total_files > 0 {
                "Already organized — nothing to move."
            } else {
                "No moves to suggest yet."
            },
            "Restructure previews a tidy, dated folder layout from your indexed files — a read-only plan you review before anything moves.",
            Some(cta("s", "scan a folder, then this plan fills in")),
        );
        return;
    }
    let mut context = vec![Span::styled(
        "Suggested tidy-up — read-only preview, nothing moves.   ",
        Style::default().fg(DIM),
    )];
    if app.data.plan_truncated {
        context.push(Span::styled(
            format!(
                "PARTIAL newest {PLAN_CAP}/{}   ",
                app.data.plan_candidate_count
            ),
            Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
        ));
    }
    context.extend([
        Span::styled("● ", Style::default().fg(GREEN)),
        Span::styled("auto  ", Style::default().fg(DIM)),
        Span::styled("◐ ", Style::default().fg(GOLD)),
        Span::styled("check", Style::default().fg(DIM)),
    ]);
    render_context(f, rows[0], context, None);
    let cw = content_width(rows[1]);
    render_calm_list(
        f,
        rows[1],
        "Suggested moves",
        &app.data.plan,
        app.cursor(),
        |m| plan_row(cw, m),
    );
}

/// The live AI-model status line for Settings: a green "all installed", an
/// in-flight "Installing… NN%" while a download runs, or a gold "not installed —
/// <names>" listing exactly which weights are missing. Mirrors the standing
/// banner so the same truth shows in both places.
fn model_status_line(app: &App) -> Line<'static> {
    if let Some(dl) = &app.download {
        return if dl.done {
            Line::from(vec![
                Span::styled("● ", Style::default().fg(GREEN)),
                Span::styled("All AI models installed.", Style::default().fg(FG)),
            ])
        } else {
            Line::from(vec![
                Span::styled("● ", Style::default().fg(GOLD)),
                Span::styled(
                    format!("Installing… {}%", dl.percent.min(100)),
                    Style::default().fg(FG),
                ),
            ])
        };
    }
    if app.missing_models.is_empty() {
        Line::from(vec![
            Span::styled("● ", Style::default().fg(GREEN)),
            Span::styled(
                "Status: all required models installed.",
                Style::default().fg(FG),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled("● ", Style::default().fg(GOLD)),
            Span::styled(
                format!("Status: not installed — {}", app.missing_models.join(", ")),
                Style::default().fg(FG),
            ),
        ])
    }
}

fn render_settings(f: &mut Frame, app: &App, area: Rect) {
    let bullet = |text: &'static str| {
        Line::from(vec![
            Span::styled("● ", Style::default().fg(GREEN)),
            Span::styled(text, Style::default().fg(FG)),
        ])
    };
    let mut lines = vec![
        section("Library"),
        kv(
            "Mode",
            if app.scratch {
                "scratch (opens empty)"
            } else {
                "explicit --db / env"
            },
        ),
        kv("Saved at", &app.db_label),
        kv("Exists", if app.data.db_exists { "yes" } else { "no" }),
        kv("Files indexed", &app.data.total_files.to_string()),
        kv("Tags", &app.data.total_tags.to_string()),
        kv("People", &app.data.people.len().to_string()),
        kv("Deep Analyze", &app.data.total_analyses.to_string()),
        kv("Duplicate sets", &app.data.dupes.len().to_string()),
        Line::from(""),
        section("Privacy"),
        bullet("Everything runs on this computer."),
        bullet("No cloud, no telemetry — ever."),
        bullet("Only network use: downloading AI models from huggingface.co."),
        Line::from(""),
        section("AI models"),
        model_status_line(app),
        Line::from(vec![
            Span::styled(
                " D ",
                Style::default()
                    .fg(Color::Black)
                    .bg(GOLD)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  Download scan/search AI models", Style::default().fg(FG)),
        ]),
        Line::from(Span::styled(
            "Curated non-VLM set for tags, faces & search. Fetched from huggingface.co; progress shows above.",
            Style::default().fg(DIM),
        )),
        Line::from(""),
        section("Folder browser"),
        Line::from(Span::styled(
            "Press s anywhere to browse:  ↑↓ move · Enter open · ← up · d drives · . hidden files.",
            Style::default().fg(DIM),
        )),
        Line::from(""),
        section("Under the hood"),
        Line::from(Span::styled(
            "Reads the same library DB as the CLI and desktop apps (no contract drift).",
            Style::default().fg(DIM),
        )),
        Line::from(Span::styled(
            "Scan (s) drives the engine and groups faces; semantic search stays in the CLI.",
            Style::default().fg(DIM),
        )),
    ];
    if app.scratch {
        lines.insert(
            8,
            Line::from(Span::styled(
                "Private scratch library — holds only what you scan here.",
                Style::default().fg(FAINT),
            )),
        );
    }
    let p = Paragraph::new(Text::from(lines))
        .wrap(Wrap { trim: true })
        .block(titled_block("Settings", CYAN));
    f.render_widget(p, area);
}

/// The status line: a ✓/⏳ prefix + the live status message. The actionable keys
/// live on their OWN always-visible row (`render_key_bar`).
fn render_status(f: &mut Frame, app: &App, area: Rect) {
    // A failed scan/download/load shows ⚠ until the next action, never a success ✓.
    let (icon, color) = if app.status_error {
        ("⚠", PINK)
    } else if app.loading {
        ("⏳", PINK)
    } else {
        ("✓", GREEN)
    };
    let line = Line::from(vec![
        Span::styled(format!("{icon} "), Style::default().fg(color)),
        Span::styled(
            truncate(&app.status, area.width.saturating_sub(3) as usize),
            Style::default().fg(DIM),
        ),
    ]);
    f.render_widget(Paragraph::new(line).style(Style::default().bg(BG)), area);
}

/// Always-visible bottom key bar: dark pills with gold keys. A modal overlay shows its own keys; otherwise the active tab's actions, with `press ? for all keys` pinned right.
fn render_key_bar(f: &mut Frame, app: &App, area: Rect) {
    // Re-assert BG so the row stays legible on light terminals.
    f.render_widget(Block::default().style(Style::default().bg(BG)), area);

    let hints = key_hints(app);
    let mut spans: Vec<Span> = Vec::with_capacity(hints.len() * 3);
    for (i, (key, label)) in hints.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(
            format!(" {key} "),
            Style::default()
                .fg(GOLD)
                .bg(PILL_BG)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(format!(" {label}"), Style::default().fg(DIM)));
    }

    // The `press ? for all keys` tail is for the normal tab views only — modal
    // states already pin their own keys and need the full width.
    let modal = app.show_help
        || app.input_active
        || app.browser.is_some()
        || app.search_active
        || app.download_offer.is_some();
    const TAIL_W: u16 = 22;
    if !modal && area.width > 40 + TAIL_W {
        let parts =
            Layout::horizontal([Constraint::Min(0), Constraint::Length(TAIL_W)]).split(area);
        f.render_widget(Paragraph::new(Line::from(spans)), parts[0]);
        let tail = Line::from(vec![
            Span::styled("press ", Style::default().fg(FAINT)),
            Span::styled(
                " ? ",
                Style::default()
                    .fg(GOLD)
                    .bg(PILL_BG)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" for all keys", Style::default().fg(FAINT)),
        ]);
        f.render_widget(Paragraph::new(tail).alignment(Alignment::Right), parts[1]);
    } else {
        f.render_widget(Paragraph::new(Line::from(spans)), area);
    }
}

/// Context-aware key hints for the bottom bar. Returned as `(key, label)` pairs
/// so the renderer can pill-style the keys uniformly. Only keys that actually do
/// something are advertised (no aspirational actions).
fn key_hints(app: &App) -> Vec<(&'static str, &'static str)> {
    if app.show_help {
        return vec![
            ("?", "close help"),
            ("Esc", "close help"),
            ("Ctrl-C", "quit"),
        ];
    }
    if app.download_offer.is_some() {
        return vec![("Enter", "download"), ("Esc", "cancel"), ("Ctrl-C", "quit")];
    }
    if app.input_active {
        return vec![
            ("a-z", "type a path"),
            ("Enter", "confirm"),
            ("Esc", "cancel"),
        ];
    }
    if let Some(b) = &app.browser {
        // `hidden off`/`hidden on` are both static, so the bar stays a Vec of
        // `&'static str` while still reflecting the toggle state.
        let hidden = if b.show_hidden {
            "hidden on"
        } else {
            "hidden off"
        };
        return vec![
            ("↑↓", "move"),
            ("Bksp", "up"),
            ("d", "drives"),
            (".", hidden),
            ("s", "scan"),
            ("Esc", "cancel"),
        ];
    }
    if app.search_active {
        return vec![("a-z", "filter"), ("Enter", "done"), ("Esc", "clear")];
    }
    // Concise so the busiest tab (Library) still fits an 80-col terminal with the
    // right-pinned `? for all keys` tail; the `?` overlay carries fuller wording.
    let mut v = Vec::with_capacity(6);
    if app.tab != Tab::Settings {
        v.push(("↑↓", "move"));
    }
    if app.tab == Tab::Library {
        v.push(("/", "search"));
    }
    v.push(("Tab", "switch"));
    v.push(("s", "scan"));
    if app.tab == Tab::Settings {
        v.push(("D", "get AI models"));
    }
    v.push(("q", "quit"));
    v
}

/// The `?` help overlay: every key, the folder-browser keys, and the model /
/// runtime download notes. Kept compact enough to fit a 24-row terminal.
fn render_help(f: &mut Frame, area: Rect) {
    let header = |s: &'static str| {
        Line::from(Span::styled(
            s,
            Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
        ))
    };
    let note = |s: &'static str| Line::from(Span::styled(s, Style::default().fg(LAVENDER)));
    let lines = vec![
        hrow("Tab / Shift-Tab", "next / previous tab"),
        hrow("1 – 6", "jump to a tab"),
        hrow("↑↓  /  j k", "move selection"),
        hrow("PgUp / PgDn", "move ten rows"),
        hrow("g / G", "first / last in list"),
        hrow("s", "browse folders + scan"),
        hrow("D", "download AI models (any tab)"),
        hrow("/", "search (Library tab)"),
        hrow("r", "reload from the library DB"),
        hrow("? / q / Esc", "close this help"),
        hrow("Ctrl-C", "quit from anywhere"),
        Line::from(""),
        header("Folder browser (press s):"),
        hrow("↑↓  Enter", "highlight / open a subfolder"),
        hrow("Backspace / h", "go up a level"),
        hrow("s", "scan THIS folder"),
        hrow("t", "type a path instead · Esc cancel"),
        hrow("d  ·  .", "external drives · show hidden"),
        Line::from(""),
        note("Press D to download AI models (~1.6 GB) for a full-AI scan."),
    ];
    let w = 64.min(area.width.saturating_sub(4)).max(34);
    let h = (lines.len() as u16 + 2).min(area.height.saturating_sub(2));
    let popup = centered(area, w, h);
    overlay_bg(f, popup);
    let p = Paragraph::new(Text::from(lines))
        .wrap(Wrap { trim: true })
        .block(overlay_block("Keys"));
    f.render_widget(p, popup);
}

/// The folder browser overlay (the `s` key). Shows the current folder as a
/// title, a scrollable list of its subdirectories (with a leading `..`), an
/// optional file preview + permission notice, and a one-line key hint. Pure read
/// of `&Browser`.
fn render_browser(f: &mut Frame, browser: &Browser, area: Rect) {
    let w = 78.min(area.width.saturating_sub(2)).max(30);
    let h = 24.min(area.height.saturating_sub(2)).max(10);
    let popup = centered(area, w, h);
    overlay_bg(f, popup);

    let block = overlay_block("Pick a folder to scan");
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let files_h: u16 = if browser.files.is_empty() {
        0
    } else {
        (browser.files.len() as u16 + 1).min(7)
    };
    let mut constraints = vec![
        Constraint::Length(1),
        Constraint::Length(2),
        Constraint::Min(3),
    ];
    if files_h > 0 {
        constraints.push(Constraint::Length(files_h));
    }
    if browser.notice.is_some() {
        constraints.push(Constraint::Length(1));
    }
    constraints.push(Constraint::Length(1));
    let rows = Layout::vertical(constraints).split(inner);

    let headline = if browser.virtual_drives {
        " → Open a drive "
    } else {
        " → Scan this folder "
    };
    let shortcut = if browser.virtual_drives {
        " Enter "
    } else {
        " s "
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                headline,
                Style::default()
                    .fg(Color::Black)
                    .bg(GOLD)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  press ", Style::default().fg(DIM)),
            Span::styled(
                shortcut,
                Style::default()
                    .fg(GOLD)
                    .bg(PILL_BG)
                    .add_modifier(Modifier::BOLD),
            ),
        ])),
        rows[0],
    );

    let here = if browser.virtual_drives {
        "This computer".to_string()
    } else {
        truncate(&short(&browser.cwd.to_string_lossy()), inner.width as usize)
    };
    let summary = if browser.virtual_drives {
        format!("{} available location(s)", browser.rows.len())
    } else {
        count_summary(&browser.here)
    };
    f.render_widget(
        Paragraph::new(Text::from(vec![
            Line::from(Span::styled(
                here,
                Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(summary, Style::default().fg(DIM))),
        ])),
        rows[1],
    );

    // computed lazily (one shallow read_dir per on-screen row, cached).
    let list_area = rows[2];
    let total = browser.rows.len();
    let vh = (list_area.height as usize).max(1);
    let offset = if total <= vh {
        0
    } else {
        browser.selected.saturating_sub(vh / 2).min(total - vh)
    };
    let end = (offset + vh).min(total);
    let cw = list_area.width.saturating_sub(2) as usize;
    let items: Vec<ListItem> = browser.rows[offset..end]
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let selected = offset + i == browser.selected;
            let content = match row {
                BrowseRow::Parent => vec![Span::styled(
                    "..   (up a level)",
                    Style::default().fg(LAVENDER),
                )],
                BrowseRow::Dir(p) => {
                    let label = dir_label(p);
                    let name = if label.ends_with(['/', '\\']) {
                        label
                    } else {
                        format!("{label}/")
                    };
                    // Drive roots are not counted: a sleeping disk or a dropped network share would stall the frame.
                    let counts = if browser.virtual_drives {
                        Some(String::new())
                    } else {
                        browser.count_for(p).map(|c| count_summary(&c))
                    };
                    dir_row(&name, counts.as_deref(), cw)
                }
            };
            calm_item(selected, content)
        })
        .collect();
    let list =
        List::new(items).highlight_style(Style::default().bg(SEL_BG).add_modifier(Modifier::BOLD));
    let mut state = ListState::default();
    if total > 0 {
        state.select(Some(browser.selected.saturating_sub(offset)));
    }
    f.render_stateful_widget(list, list_area, &mut state);

    let mut idx = 3;
    if files_h > 0 {
        render_file_preview(f, browser, rows[idx]);
        idx += 1;
    }
    if let Some(notice) = &browser.notice {
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate(notice, inner.width as usize),
                Style::default().fg(PINK),
            )),
            rows[idx],
        );
        idx += 1;
    }
    let hidden_state = if browser.show_hidden {
        "hidden:on"
    } else {
        "hidden:off"
    };
    let hint = if browser.virtual_drives {
        "↑↓ move · Enter open drive · Esc cancel".to_string()
    } else {
        format!("↑↓ move · Enter open · ← up · d drives · . {hidden_state} · s scan · Esc cancel")
    };
    f.render_widget(
        Paragraph::new(Span::styled(
            truncate(&hint, inner.width as usize),
            Style::default().fg(DIM),
        )),
        rows[idx],
    );
}

/// The dimmed "files here" preview inside the browser: a header with the total,
/// then the file names (image files cyan-flagged), collapsing the overflow into
/// a `+N more` line.
fn render_file_preview(f: &mut Frame, browser: &Browser, area: Rect) {
    let width = area.width as usize;
    let header = format!(
        "Files here ({}{}):",
        browser.files_total,
        if browser.here.capped { "+" } else { "" }
    );
    let mut lines = vec![Line::from(Span::styled(
        header,
        Style::default().fg(DIM).add_modifier(Modifier::BOLD),
    ))];

    let body_cap = (area.height as usize).saturating_sub(1);
    let kept = browser.files.len();
    let need_more = kept > body_cap || browser.files_total > kept || browser.here.capped;
    let show = if need_more {
        body_cap.saturating_sub(1)
    } else {
        body_cap
    };

    for fe in browser.files.iter().take(show) {
        let (marker, color) = if fe.is_image {
            ("▪ ", CYAN)
        } else {
            ("· ", FAINT)
        };
        lines.push(Line::from(vec![
            Span::styled(marker, Style::default().fg(color)),
            Span::styled(
                truncate(&fe.name, width.saturating_sub(2)),
                Style::default().fg(DIM),
            ),
        ]));
    }
    if need_more {
        let remaining = browser.files_total.saturating_sub(show);
        let plus = if browser.here.capped { "+" } else { "" };
        lines.push(Line::from(Span::styled(
            format!("  … and {remaining}{plus} more"),
            Style::default().fg(FAINT),
        )));
    }
    f.render_widget(Paragraph::new(Text::from(lines)), area);
}

/// One subdirectory row's CONTENT spans (no selection gutter): `Name/` on the
/// left, its shallow counts dim and right-aligned. `counts == None` means the
/// folder was unreadable.
fn dir_row(name: &str, counts: Option<&str>, usable: usize) -> Vec<Span<'static>> {
    let counts = counts.unwrap_or("· unreadable");
    let cw = counts.chars().count();
    let (name_t, pad) = name_pad(usable, 0, cw, name, 1, 4);
    vec![
        Span::styled(name_t, Style::default().fg(SECONDARY)),
        Span::raw(" ".repeat(pad)),
        Span::styled(counts.to_string(), Style::default().fg(DIM)),
    ]
}

/// Compact one-line tally for a folder: `143 images · 27 files · 12 folders`. A
/// `+` suffix marks a count that hit the shallow walk cap.
fn count_summary(c: &DirCounts) -> String {
    format!(
        "{} · {} · {}",
        count_part(c.images, c.capped, "image", "images"),
        count_part(c.files, c.capped, "file", "files"),
        count_part(c.dirs, c.capped, "folder", "folders"),
    )
}

fn count_part(n: usize, capped: bool, singular: &str, plural: &str) -> String {
    let word = if n == 1 && !capped { singular } else { plural };
    let suffix = if capped { "+" } else { "" };
    format!("{n}{suffix} {word}")
}

/// Single-line folder-path prompt (the `t` fallback from the browser): type a
/// path, `Enter`/`Tab` confirm, `Esc` cancel. Shows the typed text + a block
/// cursor, a `~` hint, and an inline error (pink) when a confirm hit a bad path.
fn render_input(f: &mut Frame, app: &App, area: Rect) {
    let w = 66.min(area.width.saturating_sub(4)).max(24);
    let h = 6;
    let popup = centered(area, w, h);
    overlay_bg(f, popup);

    let field_max = w.saturating_sub(5) as usize;
    let mut lines = vec![
        Line::from(Span::styled(
            "Folder to scan",
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("> ", Style::default().fg(GOLD).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("{}\u{2588}", input_tail(&app.input, field_max)),
                Style::default().fg(FG),
            ),
        ]),
    ];
    match &app.input_error {
        Some(err) => lines.push(Line::from(Span::styled(
            truncate(err, w.saturating_sub(2) as usize),
            Style::default().fg(PINK),
        ))),
        None => lines.push(Line::from(Span::styled(
            "~ expands to your home folder",
            Style::default().fg(DIM),
        ))),
    }
    lines.push(Line::from(Span::styled(
        "Enter / Tab confirm · Esc cancel",
        Style::default().fg(FAINT),
    )));
    f.render_widget(
        Paragraph::new(Text::from(lines)).block(overlay_block("Scan folder")),
        popup,
    );
}

/// The consent prompt `D` opens: what downloads, how big, from where, and that it is once. Copy follows the
/// macOS app's model sheets.
fn render_download_offer(f: &mut Frame, offer: &crate::models::DownloadOffer, area: Rect) {
    let w = 64.min(area.width.saturating_sub(4)).max(24);
    let inner = w.saturating_sub(2) as usize;
    let text = |s: &str, color: Color| -> Vec<Line<'static>> {
        wrap_words(s, inner)
            .into_iter()
            .map(|row| Line::from(Span::styled(row, Style::default().fg(color))))
            .collect()
    };
    let mut lines = text(
        "FileID needs these AI models to tag and search your files:",
        FG,
    );
    for name in &offer.models {
        lines.push(Line::from(vec![
            Span::styled("  • ", Style::default().fg(GOLD)),
            Span::styled(
                truncate(name, inner.saturating_sub(4)),
                Style::default().fg(SECONDARY),
            ),
        ]));
    }
    lines.push(Line::from(""));
    lines.extend(text(
        &format!(
            "About {}. It downloads once from the internet (huggingface.co) and then works without a connection.",
            display::file_size(offer.bytes)
        ),
        FG,
    ));
    lines.extend(text(
        "The AI runs on this computer. Your files never leave it.",
        DIM,
    ));
    lines.push(Line::from(""));
    lines.extend(text("Enter / y download · Esc / n cancel", FAINT));
    let h = (lines.len() as u16 + 2).min(area.height);
    let popup = centered(area, w, h);
    overlay_bg(f, popup);
    f.render_widget(
        Paragraph::new(Text::from(lines)).block(overlay_block("Download AI models?")),
        popup,
    );
}

/// Greedy word wrap by character count; a word longer than `width` is cut.
fn wrap_words(s: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut row = String::new();
    for word in terminal_text(s).split_whitespace() {
        let word = truncate(word, width);
        let len = row.chars().count();
        if len > 0 && len + 1 + word.chars().count() > width {
            rows.push(std::mem::take(&mut row));
        }
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(&word);
    }
    if !row.is_empty() || rows.is_empty() {
        rows.push(row);
    }
    rows
}

/// A plain-language context strip under the tabs: left description spans, with an
/// optional right-aligned count (the mockup's `12,481 files`).
fn render_context(f: &mut Frame, area: Rect, left: Vec<Span<'static>>, right: Option<String>) {
    match right {
        Some(r) if area.width > 20 => {
            let rw = r.chars().count() as u16 + 1;
            let parts =
                Layout::horizontal([Constraint::Min(0), Constraint::Length(rw)]).split(area);
            f.render_widget(Paragraph::new(Line::from(left)), parts[0]);
            f.render_widget(
                Paragraph::new(Span::styled(r, Style::default().fg(DIM)))
                    .alignment(Alignment::Right),
                parts[1],
            );
        }
        _ => f.render_widget(Paragraph::new(Line::from(left)), area),
    }
}

/// A list with the calm selection band: the highlighted row gets a solid gold
/// left bar, a gold-tint background, and bold text, while each cell keeps its own
/// accent colour because the highlight patches background only, never foreground.
/// Auto-scrolls the cursor into view via `ListState`.
fn render_calm_list<T>(
    f: &mut Frame,
    area: Rect,
    title: &str,
    data: &[T],
    cursor: usize,
    row: impl Fn(&T) -> Vec<Span<'static>>,
) {
    let len = data.len();
    let viewport = area.height.saturating_sub(2) as usize;
    let cursor = cursor.min(len.saturating_sub(1));
    let offset = if viewport == 0 || cursor < viewport {
        0
    } else {
        cursor - viewport + 1
    };
    let end = (offset + viewport).min(len);
    let items: Vec<ListItem> = data[offset..end]
        .iter()
        .enumerate()
        .map(|(i, d)| calm_item(offset + i == cursor, row(d)))
        .collect();
    let block = focus_block(title);
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(SEL_BG).add_modifier(Modifier::BOLD));
    let mut state = ListState::default();
    if len > 0 {
        state.select(Some(cursor - offset));
    }
    f.render_stateful_widget(list, area, &mut state);
}

/// Wrap row CONTENT in the 2-char selection gutter: a gold `▌` bar when selected,
/// a blank otherwise. The bg-only highlight tints the whole band behind it.
fn calm_item(selected: bool, content: Vec<Span<'static>>) -> ListItem<'static> {
    let mut line = Vec::with_capacity(content.len() + 2);
    line.push(if selected {
        Span::styled("▌", Style::default().fg(GOLD))
    } else {
        Span::raw(" ")
    });
    line.push(Span::raw(" "));
    line.extend(content);
    ListItem::new(Line::from(line))
}

/// An empty-state panel: a bold headline, a dim explanation of what the tab does
/// and where its data comes from, and — crucially — a gold call-to-action keycap
/// so "how do I actually fill this?" is answered on every empty screen.
fn render_empty(
    f: &mut Frame,
    area: Rect,
    title: &str,
    head: &str,
    sub: &str,
    action: Option<Vec<Span<'static>>>,
) {
    let mut lines = vec![
        Line::from(Span::styled(
            head.to_string(),
            Style::default().fg(SECONDARY).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(sub.to_string(), Style::default().fg(DIM))),
    ];
    if let Some(action) = action {
        lines.push(Line::from(""));
        lines.push(Line::from(action));
    }
    f.render_widget(
        Paragraph::new(Text::from(lines))
            .wrap(Wrap { trim: true })
            .block(focus_block(title)),
        area,
    );
}

/// A gold call-to-action line: a black-on-gold key chip + a plain-language
/// instruction. The terminal stand-in for "click here to get started".
fn cta(key: &str, text: &str) -> Vec<Span<'static>> {
    vec![
        Span::styled(
            format!(" {key} "),
            Style::default()
                .fg(Color::Black)
                .bg(GOLD)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("  {text}"), Style::default().fg(FG)),
    ]
}

/// Usable text width inside a calm-list column: panel border (2) + gutter (2).
fn content_width(area: Rect) -> usize {
    (area.width as usize).saturating_sub(4)
}

/// A focused panel: muted-gold border + bright-gold title.
fn focus_block(title: &str) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(GOLD_DIM))
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
        ))
}

/// A secondary panel: dim border + accent title.
fn titled_block(title: &str, accent: Color) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER))
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(accent).add_modifier(Modifier::BOLD),
        ))
}

/// An overlay panel: gold border + gold title on the elevated surface.
fn overlay_block(title: &str) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(GOLD))
        .style(Style::default().bg(SURFACE))
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
        ))
}

/// Centered sub-rect, clamped to `area`.
fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect {
        x: area.x + (area.width.saturating_sub(w)) / 2,
        y: area.y + (area.height.saturating_sub(h)) / 2,
        width: w,
        height: h,
    }
}

/// `Clear` resets cells to the terminal default; re-establish the elevated
/// surface bg over the popup so overlays stay legible on light terminals too.
fn overlay_bg(f: &mut Frame, area: Rect) {
    f.render_widget(Clear, area);
    f.render_widget(
        Block::default().style(Style::default().bg(SURFACE).fg(FG)),
        area,
    );
}

/// Show the END of a path field (what the user is typing) when it overflows,
/// prefixing `…`. Mirrors how shells keep the cursor end visible.
fn input_tail(s: &str, max: usize) -> String {
    let s = terminal_text(s);
    let count = s.chars().count();
    if max == 0 || count <= max {
        return s;
    }
    let tail: String = s.chars().skip(count - (max - 1)).collect();
    format!("…{tail}")
}

/// Truncate `name` to the room left after the fixed `lead`/`trail` column widths
/// (reserving `gap` between name and trailing column, never below `name_floor`),
/// then return that name plus the run of spaces that pushes `trail` flush right.
fn name_pad(
    total: usize,
    lead: usize,
    trail: usize,
    name: &str,
    gap: usize,
    name_floor: usize,
) -> (String, usize) {
    let name_room = total.saturating_sub(lead + trail + gap).max(name_floor);
    let name_t = truncate(name, name_room);
    let used = lead + name_t.chars().count() + trail;
    let pad = total.saturating_sub(used).max(gap);
    (name_t, pad)
}

/// One Library file row's content spans: a coloured 3-letter kind code, the
/// name, and a right-aligned size.
fn file_row(content_w: usize, fr: &crate::data::FileRow) -> Vec<Span<'static>> {
    let (code, color) = kind_code(&fr.kind);
    let size = file_size_i64(fr.size);
    let sizew = size.chars().count();
    let (name, pad) = name_pad(content_w, 5, sizew, &basename(&fr.path), 1, 4); // 5 = "CODE " field
    vec![
        Span::styled(format!("{code:<4} "), Style::default().fg(color)),
        Span::styled(name, Style::default().fg(SECONDARY)),
        Span::raw(" ".repeat(pad)),
        Span::styled(size, Style::default().fg(DIM)),
    ]
}

/// One People group row: a per-person coloured face dot (cycled by id, the
/// terminal stand-in for the mockup's distinct avatar gradients), the name
/// (faint when still unnamed), and a right-aligned photo/face tally.
fn person_row(content_w: usize, p: &crate::data::Person) -> Vec<Span<'static>> {
    let named = p.name != "Unnamed" && p.name != "Unknown";
    let avatar = [LAVENDER, CYAN, PINK, GOLD, GREEN];
    let dot_color = avatar[(p.id.unsigned_abs() as usize) % avatar.len()];
    let tally = format!("{} files · {} faces", p.files, p.faces);
    let tw = tally.chars().count();
    let (name, pad) = name_pad(content_w, 2, tw, &p.name, 1, 4);
    vec![
        Span::styled("● ", Style::default().fg(dot_color)),
        Span::styled(
            name,
            Style::default().fg(if named { SECONDARY } else { FAINT }),
        ),
        Span::raw(" ".repeat(pad)),
        Span::styled(tally, Style::default().fg(DIM)),
    ]
}

/// One Cleanup duplicate-set row: a pink `N×` copy count, the file name, and a
/// right-aligned per-copy size.
fn dup_row(content_w: usize, g: &crate::data::DupGroup) -> Vec<Span<'static>> {
    let count = format!("{}×", g.copies);
    let cw = count.chars().count();
    let name = g.paths.first().map_or_else(String::new, |p| basename(p));
    let size = file_size_i64(g.size);
    let sizew = size.chars().count();
    let (name_t, pad) = name_pad(content_w, cw + 1, sizew, &name, 1, 4);
    vec![
        Span::styled(format!("{count} "), Style::default().fg(PINK)),
        Span::styled(name_t, Style::default().fg(SECONDARY)),
        Span::raw(" ".repeat(pad)),
        Span::styled(size, Style::default().fg(DIM)),
    ]
}

fn analyze_row(content_w: usize, row: &crate::data::AnalyzeRow) -> Vec<Span<'static>> {
    let proposed = row.proposed_name.as_deref().unwrap_or("caption only");
    let proposed = truncate(proposed, content_w.saturating_div(2).max(8));
    let tail_width = proposed.chars().count();
    let (name, pad) = name_pad(content_w, 3, tail_width, &basename(&row.path), 2, 5);
    vec![
        Span::styled("AI ", Style::default().fg(LAVENDER)),
        Span::styled(name, Style::default().fg(SECONDARY)),
        Span::raw(" ".repeat(pad)),
        Span::styled(proposed, Style::default().fg(DIM)),
    ]
}

/// One Restructure row: a confidence dot, a cyan category tag, the source name,
/// and a right-aligned `→ destination` (the mockup's "Sure? · File · Goes to").
fn plan_row(content_w: usize, m: &crate::data::PlanRow) -> Vec<Span<'static>> {
    let (dot, dot_color) = match m.confidence {
        "auto" => ("●", GREEN),
        "review" => ("◐", GOLD),
        _ => ("●", PINK),
    };
    let cat = truncate(&m.category, 12);
    let catw = cat.chars().count();
    let dest = terminal_text(&m.destination);
    let tailw = 2 + dest.chars().count(); // "→ " + dest
    let fixed = 2 + catw + 1; // dot + category + space
    let (name, pad) = name_pad(content_w, fixed, tailw, &basename(&m.source), 2, 6);
    vec![
        Span::styled(format!("{dot} "), Style::default().fg(dot_color)),
        Span::styled(format!("{cat} "), Style::default().fg(CYAN)),
        Span::styled(name, Style::default().fg(SECONDARY)),
        Span::raw(" ".repeat(pad)),
        Span::styled("→ ", Style::default().fg(DIM)),
        Span::styled(dest, Style::default().fg(LAVENDER)),
    ]
}

/// A dim, uppercase, letter-spaced section header (the mockup's `TAGS`, `PREVIEW`
/// captions).
fn section(s: &str) -> Line<'static> {
    Line::from(Span::styled(
        terminal_text(s).to_uppercase(),
        Style::default().fg(FAINT).add_modifier(Modifier::BOLD),
    ))
}

/// A key/value detail row: dim padded key + body-coloured value.
fn kv(key: &str, value: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            format!("{:<16}", terminal_text(key)),
            Style::default().fg(DIM),
        ),
        Span::styled(terminal_text(value), Style::default().fg(FG)),
    ])
}

/// A help-overlay key row: gold key + body-coloured description.
fn hrow(key: &str, desc: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{key:<16}"), Style::default().fg(GOLD)),
        Span::styled(desc.to_string(), Style::default().fg(FG)),
    ])
}

fn library_count_label(
    search_empty: bool,
    truncated: bool,
    total_files: i64,
    loaded: usize,
    visible: usize,
) -> String {
    if search_empty {
        if truncated {
            format!("newest {loaded} of {total_files} files")
        } else {
            format!("{total_files} files")
        }
    } else if truncated {
        format!("{visible}+ matches")
    } else {
        plural(visible, "match", "matches")
    }
}

/// `N word` with singular/plural agreement.
fn plural(n: usize, singular: &str, plural: &str) -> String {
    format!("{n} {}", if n == 1 { singular } else { plural })
}

/// A 3-letter kind code + its accent colour (mockup: IMG cyan, VID pink, PDF
/// gold, DOC lavender).
fn kind_code(kind: &str) -> (&'static str, Color) {
    match kind {
        "image" => ("IMG", CYAN),
        "video" => ("VID", PINK),
        "pdf" => ("PDF", GOLD),
        "doc" => ("DOC", LAVENDER),
        "audio" => ("AUD", LAVENDER),
        "model" => ("3D", DIM),
        _ => ("FILE", DIM),
    }
}

/// Plain-language kind for the detail panel.
fn friendly_kind(kind: &str) -> &'static str {
    match kind {
        "image" => "Photo",
        "video" => "Video",
        "pdf" => "PDF",
        "doc" => "Document",
        "audio" => "Audio",
        "model" => "3D model",
        _ => "File",
    }
}

fn basename(path: &str) -> String {
    terminal_text(display::basename(path))
}

fn truncate(s: &str, max: usize) -> String {
    display::truncate(&terminal_text(s), max)
}

#[cfg(test)]
mod tests {
    #[test]
    fn library_header_marks_a_capped_list_as_partial() {
        assert_eq!(
            library_count_label(true, true, 40_000, 5_000, 5_000),
            "newest 5000 of 40000 files"
        );
        assert_eq!(library_count_label(true, false, 120, 120, 120), "120 files");
        assert_eq!(
            library_count_label(false, true, 40_000, 5_000, 300),
            "300+ matches"
        );
        assert_eq!(library_count_label(false, false, 120, 120, 1), "1 match");
    }

    use super::*;

    #[test]
    fn frame_chunks_splits_header_body_status_keybar() {
        let area = Rect {
            x: 0,
            y: 0,
            width: 80,
            height: 24,
        };
        let c = frame_chunks(area);
        assert_eq!(c.len(), 4);
        assert_eq!(c[0].height, 2);
        assert_eq!(c[2].height, 1);
        assert_eq!(c[3].height, 1);
        assert_eq!(c[1].height, 20);
        assert_eq!(c[0].height + c[1].height + c[2].height + c[3].height, 24);
    }

    #[test]
    fn basename_handles_both_separators() {
        assert_eq!(basename("/a/b/c.txt"), "c.txt");
        assert_eq!(basename("C:\\a\\b\\c.txt"), "c.txt");
        assert_eq!(basename("noslash"), "noslash");
    }

    #[test]
    fn wrap_words_fills_rows_without_splitting_words() {
        assert_eq!(
            wrap_words("one two three four", 9),
            vec!["one two", "three", "four"]
        );
        assert_eq!(wrap_words("abcdefghij", 4), vec!["abc…"]);
        assert_eq!(wrap_words("", 10), vec![""]);
    }

    #[test]
    fn truncate_adds_ellipsis() {
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("ab", 4), "ab");
    }

    #[test]
    fn terminal_text_neutralizes_control_sequences() {
        assert_eq!(terminal_text("name\x1b[2J\nnext"), "name�[2J next");
        assert_eq!(terminal_text("café 📷"), "café 📷");
    }

    #[test]
    fn kind_codes_match_design() {
        assert_eq!(kind_code("image").0, "IMG");
        assert_eq!(kind_code("video").0, "VID");
        assert_eq!(kind_code("pdf").0, "PDF");
        assert_eq!(kind_code("doc").0, "DOC");
        assert_eq!(kind_code("whatever").0, "FILE");
    }

    /// Headless full-frame render (no real terminal):
    /// proves the brand/tabs, Library pane, and live file data all paint.
    #[test]
    fn renders_library_frame_with_live_data() {
        use crate::app::App;
        use crate::data::{FileRow, LoadMsg, Snapshot};

        let mut app = App::new("/tmp/x.sqlite".into());
        let snap = Snapshot {
            db_exists: true,
            files: vec![FileRow {
                id: 1,
                path: "/tmp/corpus/report.txt".into(),
                kind: "doc".into(),
                extension: "txt".into(),
                size: 2048,
                modified: Some(1_609_459_200.0),
                has_text: true,
                has_faces: false,
            }],
            ..Snapshot::default()
        };
        app.apply_load(LoadMsg::Done(Box::new(snap)));

        let buf = &crate::term::render_headless(100, 30, |f| render(f, &app));
        let mut text = String::new();
        for y in 0..buf.area().height {
            for x in 0..buf.area().width {
                text.push_str(buf[(x, y)].symbol());
            }
        }
        assert!(text.contains("FileID"), "brand/header missing");
        assert!(text.contains("Library"), "Library tab label missing");
        assert!(text.contains("report.txt"), "live file row not rendered");
    }

    #[test]
    fn restructure_partial_preview_is_visibly_labeled() {
        use crate::app::{App, Tab};
        use crate::data::{LoadMsg, PlanRow, Snapshot};

        let mut app = App::new("/tmp/x.sqlite".into());
        app.tab = Tab::Restructure;
        app.apply_load(LoadMsg::Done(Box::new(Snapshot {
            db_exists: true,
            plan: vec![PlanRow {
                source: "/library/a.txt".into(),
                destination: "/library/Documents/a.txt".into(),
                category: "Documents".into(),
                confidence: "auto",
            }],
            plan_truncated: true,
            plan_candidate_count: 3_005,
            ..Snapshot::default()
        })));
        let buffer = &crate::term::render_headless(100, 30, |frame| render(frame, &app));
        let mut text = String::new();
        for y in 0..buffer.area().height {
            for x in 0..buffer.area().width {
                text.push_str(buffer[(x, y)].symbol());
            }
        }
        assert!(text.contains("PARTIAL newest 3000/3005"));
    }

    fn restructure_screen(plan: Vec<crate::data::PlanRow>, total_files: i64) -> String {
        use crate::app::{App, Tab};
        use crate::data::{LoadMsg, Snapshot};

        let mut app = App::new("/tmp/x.sqlite".into());
        app.tab = Tab::Restructure;
        app.apply_load(LoadMsg::Done(Box::new(Snapshot {
            db_exists: true,
            plan,
            total_files,
            ..Snapshot::default()
        })));
        let buffer = &crate::term::render_headless(110, 30, |frame| render(frame, &app));
        let mut text = String::new();
        for y in 0..buffer.area().height {
            for x in 0..buffer.area().width {
                text.push_str(buffer[(x, y)].symbol());
            }
        }
        text
    }

    #[test]
    fn restructure_rows_show_the_whole_destination_under_the_library() {
        let text = restructure_screen(
            vec![crate::data::PlanRow {
                source: "/library/a/DSC01692.ARW".into(),
                destination: "Photos/2026/September/DSC01692.ARW".into(),
                category: "Photos".into(),
                confidence: "auto",
            }],
            1,
        );
        assert!(
            text.contains("→ Photos/2026/September/DSC01692.ARW"),
            "{text}"
        );
    }

    #[test]
    fn an_organized_library_says_so_instead_of_inviting_a_scan() {
        let text = restructure_screen(Vec::new(), 36);
        assert!(text.contains("Already organized"), "{text}");
        assert!(!restructure_screen(Vec::new(), 0).contains("Already organized"));
    }

    #[test]
    fn cleanup_partial_preview_is_visibly_labeled() {
        use crate::app::{App, Tab};
        use crate::data::{DupGroup, LoadMsg, Snapshot};

        let mut app = App::new("/tmp/x.sqlite".into());
        app.tab = Tab::Cleanup;
        app.apply_load(LoadMsg::Done(Box::new(Snapshot {
            db_exists: true,
            dupes: vec![DupGroup {
                size: 4,
                copies: 2,
                paths: vec!["/library/a.bin".into(), "/library/b.bin".into()],
            }],
            dupes_truncated: true,
            dupe_candidate_count: 6_000,
            ..Snapshot::default()
        })));
        let buffer = &crate::term::render_headless(100, 30, |frame| render(frame, &app));
        let mut text = String::new();
        for y in 0..buffer.area().height {
            for x in 0..buffer.area().width {
                text.push_str(buffer[(x, y)].symbol());
            }
        }
        assert!(text.contains("PARTIAL DUPLICATE PREVIEW"));
    }

    #[test]
    fn input_tail_keeps_end_visible() {
        assert_eq!(input_tail("/short", 20), "/short");
        assert_eq!(input_tail("/unsafe\x1b[2J", 20), "/unsafe�[2J");
        let out = input_tail("/very/long/path/to/some/deep/folder", 10);
        assert_eq!(out.chars().count(), 10);
        assert!(out.starts_with('…'));
        assert!(out.ends_with("folder"));
    }

    /// The UI must paint its OWN dark background so it's legible on a
    /// light-background terminal. Every cell of the body region must carry the
    /// brand near-black `BG` (never the terminal default `Color::Reset`), and a
    /// known label (the gold brand accent) must render in a readable foreground.
    ///
    /// We sweep the body chunk specifically on the first-run welcome screen
    /// (loaded-but-no-DB, Library tab): it uses only foreground accents — no
    /// selected-row tint, no keycap chips — so every body cell must carry `BG`.
    #[test]
    fn paints_dark_background_and_gold_accent() {
        use crate::app::App;
        use crate::data::{LoadMsg, Snapshot};

        let (w, h) = (80u16, 24u16);
        let mut app = App::new("/tmp/x.sqlite".into());
        app.apply_load(LoadMsg::Done(Box::new(Snapshot {
            db_exists: false,
            ..Snapshot::default()
        })));
        let buf = &crate::term::render_headless(w, h, |f| render(f, &app));

        let body = frame_chunks(Rect {
            x: 0,
            y: 0,
            width: w,
            height: h,
        })[1];
        for y in body.top()..body.bottom() {
            for x in 0..w {
                let bg = buf[(x, y)].bg;
                assert_ne!(
                    bg,
                    Color::Reset,
                    "cell ({x},{y}) left on terminal-default bg"
                );
                assert_eq!(bg, BG, "cell ({x},{y}) not painted with brand dark bg");
            }
        }

        let has_gold = (0..h).any(|y| (0..w).any(|x| buf[(x, y)].fg == GOLD));
        assert!(has_gold, "gold brand accent not rendered in any cell");
    }

    #[test]
    fn muted_text_meets_normal_text_contrast() {
        fn luminance(color: Color) -> f64 {
            let Color::Rgb(r, g, b) = color else {
                panic!("palette test requires RGB colors")
            };
            let channel = |value: u8| {
                let value = f64::from(value) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
        }
        let background = luminance(BG);
        for color in [DIM, FAINT, TAB_OFF] {
            let ratio = (luminance(color) + 0.05) / (background + 0.05);
            assert!(ratio >= 4.5, "muted text contrast is only {ratio:.2}:1");
        }
    }

    /// The active tab is underlined in bright gold on the header's divider row
    /// (row 1) — the terminal stand-in for the mockup's 2px gold underline.
    #[test]
    fn active_tab_gets_a_gold_underline() {
        use crate::app::App;

        let app = App::new("/tmp/x.sqlite".into());
        let buf = &crate::term::render_headless(80, 24, |f| render(f, &app));

        let gold_rule = (0..80).any(|x| buf[(x, 1)].fg == GOLD && buf[(x, 1)].symbol() == "─");
        assert!(gold_rule, "no gold underline on the active tab");
    }

    #[test]
    fn header_keeps_all_six_tabs_visible_at_standard_widths() {
        use crate::app::{App, Tab};

        let wide = frame_text(100, 24, &App::new("/tmp/x.sqlite".into()));
        let wide_header = wide.lines().next().unwrap_or("");
        assert!(wide_header.contains("6 Settings"));

        let mut app = App::new("/tmp/x.sqlite".into());
        app.tab = Tab::Settings;
        let standard = frame_text(80, 24, &app);
        let standard_header = standard.lines().next().unwrap_or("");
        assert!(standard_header.contains("1 Lib"));
        assert!(standard_header.contains("6 Set"));
        assert_eq!(standard_header.chars().count(), 80);
    }

    /// Sweep a whole headless frame buffer into one string (row-major).
    fn frame_text(w: u16, h: u16, app: &crate::app::App) -> String {
        let buf = &crate::term::render_headless(w, h, |f| render(f, app));
        let mut s = String::new();
        for y in 0..buf.area().height {
            for x in 0..buf.area().width {
                s.push_str(buf[(x, y)].symbol());
            }
            s.push('\n');
        }
        s
    }

    /// The always-visible key bar shows the active tab's actions. On Library it
    /// advertises scan + search; switching to People drops `search`. The keys are
    /// rendered as dark pills (no brackets), with `for all keys` pinned right.
    #[test]
    fn key_bar_advertises_tab_actions_and_fits_80_cols() {
        use crate::app::{App, Tab};

        let app = App::new("/tmp/x.sqlite".into());
        let lib = frame_text(80, 24, &app);
        let bar = lib.lines().last().unwrap_or("");
        assert!(bar.contains("scan"), "key bar missing scan: {bar:?}");
        assert!(
            bar.contains("search"),
            "Library bar missing search: {bar:?}"
        );
        assert!(bar.contains("quit"), "key bar missing quit: {bar:?}");
        assert!(
            bar.contains("for all keys"),
            "key bar missing the help tail: {bar:?}"
        );
        assert!(
            bar.trim_end().chars().count() <= 80,
            "key bar overflows 80 cols: {bar:?}"
        );

        let mut app2 = App::new("/tmp/x.sqlite".into());
        app2.tab = Tab::People;
        let ppl = frame_text(80, 24, &app2);
        let bar = ppl.lines().last().unwrap_or("");
        assert!(
            bar.contains("scan"),
            "key bar missing scan off-Library: {bar:?}"
        );
        assert!(
            !bar.contains("search"),
            "search hint must be Library-only: {bar:?}"
        );
    }

    /// The folder browser overlay paints the current folder, its subdirectories
    /// (with a `..` row), the file preview, and the one-line key hint.
    #[test]
    fn browser_overlay_renders_cwd_subdirs_counts_files_and_affordance() {
        use crate::app::{App, Browser};

        let base = std::env::temp_dir().join(format!("fileid-ui-browse-{}", std::process::id()));
        std::fs::create_dir_all(base.join("Pictures")).unwrap();
        std::fs::create_dir_all(base.join("Documents")).unwrap();
        std::fs::write(base.join("photo.png"), "img").unwrap();
        std::fs::write(base.join("notes.txt"), "txt").unwrap();

        let mut app = App::new("/tmp/x.sqlite".into());
        app.browser = Some(Browser::open(base.clone()));
        let text = frame_text(100, 30, &app);

        assert!(
            text.contains("Pick a folder to scan"),
            "browser title missing"
        );
        assert!(text.contains("Scan this folder"), "scan affordance missing");
        assert!(text.contains("Pictures/"), "subdir Pictures not listed");
        assert!(text.contains("Documents/"), "subdir Documents not listed");
        assert!(text.contains("folders"), "per-folder/own counts missing");
        assert!(text.contains("Files here"), "file preview header missing");
        assert!(text.contains("photo.png"), "preview file not listed");
        assert!(text.contains(".."), "the up-a-level row is missing");
        assert!(text.contains("d drives"), "browser drives hint missing");
        assert!(
            text.contains("hidden:off"),
            "browser hidden-toggle hint missing"
        );
        assert!(text.contains("s scan"), "browser scan hint missing");

        let _ = std::fs::remove_dir_all(&base);
    }

    /// At a tight 80×24 the browser overlay still shows the new drives jump +
    /// hidden-toggle hints un-clipped (the in-popup hint truncates gracefully
    /// rather than overflowing).
    #[test]
    fn browser_overlay_hints_render_at_80_cols() {
        use crate::app::{App, Browser};

        let mut app = App::new("/tmp/x.sqlite".into());
        app.browser = Some(Browser::open(std::env::temp_dir()));
        let text = frame_text(80, 24, &app);
        assert!(
            text.contains("d drives"),
            "drives hint clipped/missing at 80 cols"
        );
        assert!(
            text.contains("hidden:off"),
            "hidden hint clipped/missing at 80 cols"
        );
        assert!(
            text.contains("Esc cancel"),
            "cancel hint clipped at 80 cols"
        );
    }

    /// Dotfiles are hidden by default, and the browser hint reflects
    /// the toggle state; pressing `.` flips it to `hidden:on`.
    #[test]
    fn browser_dotfile_toggle_reflects_state_in_hint() {
        use crate::app::{App, Browser};
        use crate::term::input::{KeyCode, KeyModifiers};

        let base = std::env::temp_dir().join(format!("fileid-ui-dot-{}", std::process::id()));
        std::fs::create_dir_all(base.join("Shown")).unwrap();
        std::fs::create_dir_all(base.join(".cache")).unwrap();
        std::fs::write(base.join(".env"), "x").unwrap();

        let mut app = App::new("/tmp/x.sqlite".into());
        app.browser = Some(Browser::open(base.clone()));
        let text = frame_text(100, 30, &app);
        assert!(
            text.contains("hidden:off"),
            "default state must read hidden:off"
        );
        assert!(
            !text.contains(".cache/"),
            "hidden subdir must not render by default"
        );

        app.on_key(KeyCode::Char('.'), KeyModifiers::NONE);
        let text = frame_text(100, 30, &app);
        assert!(
            text.contains("hidden:on"),
            "toggled state must read hidden:on"
        );
        assert!(
            text.contains(".cache/"),
            "hidden subdir renders once toggled on"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    /// The Settings panel surfaces the model-download action, and the
    /// always-visible key bar advertises `D` — fitting an 80-col row.
    #[test]
    fn settings_tab_shows_model_download_action_and_key() {
        use crate::app::{App, Tab};
        use crate::data::{LoadMsg, Snapshot};

        let mut app = App::new("/tmp/x.sqlite".into());
        app.tab = Tab::Settings;
        app.apply_load(LoadMsg::Done(Box::new(Snapshot {
            db_exists: true,
            ..Snapshot::default()
        })));
        let text = frame_text(80, 30, &app);
        assert!(
            text.contains("Download scan/search AI models"),
            "Settings panel missing the download action"
        );
        assert!(
            text.contains("get AI models"),
            "Settings key bar missing the model-download hint"
        );
        let bar = text.lines().last().unwrap_or("");
        assert!(
            bar.trim_end().chars().count() <= 80,
            "Settings key bar overflows 80 cols: {bar:?}"
        );
    }

    /// Empty-scratch start: a loaded-but-empty library (db_exists, zero rows on
    /// every tab) plus an open folder browser must render at any terminal size —
    /// including tiny ones that collapse panels to zero area — without panicking
    /// (no out-of-range list index, no `len - 1` underflow, no bad slice range).
    #[test]
    fn renders_every_tab_and_browser_empty_without_panic() {
        use crate::app::{App, Browser, Tab};
        use crate::data::{LoadMsg, Snapshot};

        for (w, h) in [(100u16, 30u16), (80, 24), (20, 6), (4, 3), (1, 1)] {
            for tab in Tab::ALL {
                let mut app = App::new("/tmp/x.sqlite".into());
                app.tab = tab;
                app.missing_models = vec!["MobileCLIP".to_string()];
                app.apply_load(LoadMsg::Done(Box::new(Snapshot {
                    db_exists: true,
                    ..Snapshot::default()
                })));
                let _ = frame_text(w, h, &app);

                app.browser = Some(Browser::open(std::env::temp_dir()));
                let _ = frame_text(w, h, &app);
            }
        }
    }

    /// The standing "models missing" banner renders above EVERY tab's body (so a
    /// fresh install can't miss the prompt to press `D`), and the Settings panel —
    /// `D`'s on-screen home — is reachable even before the first scan creates the
    /// library DB. The welcome screen must not mask every tab, or Settings and the download prompt become unreachable.
    #[test]
    fn models_missing_banner_and_settings_reachable_on_a_fresh_library() {
        use crate::app::{App, Tab};
        use crate::data::{LoadMsg, Snapshot};

        for tab in Tab::ALL {
            let mut app = App::new("/tmp/x.sqlite".into());
            app.missing_models = vec!["CLIP image encoder".to_string()];
            app.apply_load(LoadMsg::Done(Box::new(Snapshot {
                db_exists: false,
                ..Snapshot::default()
            })));
            app.tab = tab;
            let text = frame_text(100, 30, &app);
            assert!(
                text.contains("AI models not installed"),
                "{tab:?}: the standing models-missing banner must render above the body",
            );
            // The size covers the TUI's non-VLM model set only.
            assert!(
                text.contains("~1.6 GB"),
                "{tab:?}: banner must state the real ~1.6 GB size"
            );
            assert!(
                !text.contains("25 GB"),
                "{tab:?}: banner must not claim the VLM ~25 GB total"
            );
        }

        let mut app = App::new("/tmp/x.sqlite".into());
        app.apply_load(LoadMsg::Done(Box::new(Snapshot {
            db_exists: false,
            ..Snapshot::default()
        })));
        app.tab = Tab::Settings;
        assert!(
            frame_text(100, 30, &app).contains("Download scan/search AI models"),
            "Settings (the D prompt) must be reachable before the first scan",
        );
        app.tab = Tab::Library;
        assert!(
            frame_text(100, 30, &app).contains("Welcome to FileID"),
            "Library keeps the first-run welcome screen",
        );
    }

    /// While a download is in flight the banner becomes a real progress gauge:
    /// the `Installing AI models…` title, the overall percent, the live label,
    /// and a visibly gold-filled bar (full-block cells in the gold accent).
    #[test]
    fn models_banner_shows_download_gauge() {
        use crate::app::{App, DownloadState};
        use crate::data::{LoadMsg, Snapshot};

        let mut app = App::new("/tmp/x.sqlite".into());
        app.apply_load(LoadMsg::Done(Box::new(Snapshot {
            db_exists: false,
            ..Snapshot::default()
        })));
        app.download = Some(DownloadState {
            percent: 62,
            label: "arcface · 182/271 MB · 3.4 MB/s · model 2/9".to_string(),
            done: false,
        });

        let text = frame_text(100, 30, &app);
        assert!(text.contains("Installing AI models"), "gauge title missing");
        assert!(text.contains("62%"), "gauge percent label missing");
        assert!(text.contains("arcface"), "gauge live label missing");

        let buf = &crate::term::render_headless(100, 30, |f| render(f, &app));
        let gold_fill = (0..30)
            .any(|y| (0..100).any(|x| buf[(x, y)].fg == GOLD && buf[(x, y)].symbol() == "█"));
        assert!(gold_fill, "gauge must paint a gold-filled bar");
    }

    /// The install gauge must render at ANY terminal size — including ones that
    /// collapse the band to near-zero — without panicking (no bad `Layout` split,
    /// no `Gauge::percent` overflow at the 0/47/100 boundaries).
    #[test]
    fn download_gauge_renders_at_every_size_without_panic() {
        use crate::app::{App, DownloadState};
        use crate::data::{LoadMsg, Snapshot};

        for (w, h) in [(100u16, 30u16), (80, 24), (20, 6), (4, 3), (1, 1)] {
            for (percent, done) in [(0u16, false), (47, false), (100, true)] {
                let mut app = App::new("/tmp/x.sqlite".into());
                app.apply_load(LoadMsg::Done(Box::new(Snapshot {
                    db_exists: true,
                    ..Snapshot::default()
                })));
                app.download = Some(DownloadState {
                    percent,
                    label: "arcface · 182/271 MB".to_string(),
                    done,
                });
                let _ = frame_text(w, h, &app);
            }
        }
    }

    /// When the final `PROGRESS\t100\tdone` lands the gauge flips to its brief
    /// green success state telling the user they can now scan with full AI.
    #[test]
    fn models_banner_gauge_done_state_invites_a_scan() {
        use crate::app::{App, DownloadState};
        use crate::data::{LoadMsg, Snapshot};

        let mut app = App::new("/tmp/x.sqlite".into());
        app.apply_load(LoadMsg::Done(Box::new(Snapshot {
            db_exists: false,
            ..Snapshot::default()
        })));
        app.download = Some(DownloadState {
            percent: 100,
            label: "done".to_string(),
            done: true,
        });
        let text = frame_text(100, 30, &app);
        assert!(
            text.contains("AI models installed"),
            "done gauge must confirm install"
        );
        assert!(
            text.contains("scan with full AI"),
            "done gauge must invite a scan"
        );
        assert!(text.contains("100%"), "done gauge shows 100%");
    }

    /// A failed action (e.g. the scan pre-flight bailing on missing models) wears
    /// a distinct ⚠ on the status line, never the success ✓.
    #[test]
    fn status_line_marks_errors_distinctly() {
        use crate::app::App;
        use crate::data::LoadMsg;

        let mut app = App::new("/tmp/x.sqlite".into());
        app.apply_load(LoadMsg::Error(
            "scan needs AI models not installed".to_string(),
        ));
        let text = frame_text(100, 30, &app);
        assert!(
            text.contains("⚠"),
            "an errored status must show the ⚠ marker"
        );
        assert!(
            text.contains("scan needs AI models not installed"),
            "the error text persists"
        );
    }

    /// Every tab's empty state now answers "how do I fill this?" instead of
    /// showing a blank panel: Library prompts a scan, a no-hit search shows a
    /// distinct no-match state, and People/Cleanup/Restructure each explain
    /// themselves and point at `s`.
    #[test]
    fn empty_states_explain_the_tab_and_offer_a_next_step() {
        use crate::app::{App, Tab};
        use crate::data::{LoadMsg, Snapshot};

        let load = || {
            let mut app = App::new("/tmp/x.sqlite".into());
            app.apply_load(LoadMsg::Done(Box::new(Snapshot {
                db_exists: true,
                ..Snapshot::default()
            })));
            app
        };

        let mut lib = load();
        let t = frame_text(100, 30, &lib);
        assert!(
            t.contains("No files yet."),
            "Library empty headline missing"
        );
        assert!(
            t.contains("pick a folder and scan it"),
            "Library empty CTA missing"
        );

        lib.search = "zzz-no-such-thing".to_string();
        let t = frame_text(100, 30, &lib);
        assert!(
            t.contains("No matches."),
            "Library no-match headline missing"
        );
        assert!(
            t.contains("clear the search"),
            "Library no-match CTA missing"
        );

        for (tab, headline, cta_text) in [
            (Tab::People, "No people yet.", "detect & group faces"),
            (Tab::Cleanup, "No duplicates found.", "check for duplicates"),
            (Tab::DeepAnalyze, "No analyzed files yet.", "reload results"),
            (
                Tab::Restructure,
                "No moves to suggest yet.",
                "this plan fills in",
            ),
        ] {
            let mut app = load();
            app.tab = tab;
            let t = frame_text(100, 30, &app);
            assert!(t.contains(headline), "{tab:?}: empty headline missing");
            assert!(
                t.contains(cta_text),
                "{tab:?}: empty-state call-to-action missing"
            );
        }
    }

    /// Settings surfaces a live model-status line: gold "not installed — …"
    /// naming the missing weights, flipping to green "all installed" when present.
    #[test]
    fn settings_shows_live_model_status() {
        use crate::app::{App, Tab};
        use crate::data::{LoadMsg, Snapshot};

        let mut app = App::new("/tmp/x.sqlite".into());
        app.apply_load(LoadMsg::Done(Box::new(Snapshot {
            db_exists: true,
            ..Snapshot::default()
        })));
        app.tab = Tab::Settings;

        app.missing_models = vec!["arcface".to_string(), "MobileCLIP".to_string()];
        let t = frame_text(90, 40, &app);
        assert!(
            t.contains("not installed"),
            "Settings must report missing models"
        );
        assert!(
            t.contains("arcface"),
            "Settings must name the missing models"
        );

        app.missing_models.clear();
        let t = frame_text(90, 40, &app);
        assert!(
            t.contains("all required models installed"),
            "Settings must confirm when all models are present",
        );
    }

    #[test]
    fn deep_analyze_renders_live_results_as_review_only() {
        use crate::app::{App, Tab};
        use crate::data::{AnalyzeRow, LoadMsg, Snapshot};

        let mut app = App::new("/tmp/x.sqlite".into());
        app.tab = Tab::DeepAnalyze;
        app.apply_load(LoadMsg::Done(Box::new(Snapshot {
            db_exists: true,
            analyses: vec![AnalyzeRow {
                path: "/library/IMG_0007.jpg".into(),
                description: "Two people walking beside a lake at sunset.".into(),
                proposed_name: Some("people-walking-lake-sunset.jpg".into()),
                model: Some("qwen3_vl_8b".into()),
                analyzed_at: Some(1_609_459_200.0),
            }],
            total_analyses: 1,
            ..Snapshot::default()
        })));

        let text = frame_text(100, 30, &app);
        assert!(text.contains("IMG_0007.jpg"));
        assert!(text.contains("people-walking-lake-sunset.jpg"));
        assert!(text.contains("Two people walking beside a lake"));
        assert!(text.contains("qwen3_vl_8b"));
        assert!(text.contains("Review-only"));
    }
}
