//! Full-screen render goldens. Every screen the TUI can show is rendered headlessly at several
//! terminal sizes and compared cell by cell (symbol, foreground, background, modifiers) with the
//! files under `src/goldens`. They were captured from the ratatui renderer before the in-house
//! terminal stack replaced it, so a pass means the screens are identical.
//! `FILEID_TUI_BLESS=1 cargo test golden` rewrites them.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::term::layout::{Constraint, Layout, Rect};
use crate::term::style::{Color, Modifier};
use crate::term::text::Span;
use crate::term::unicode::{cluster_width, graphemes};

use crate::app::{App, BrowseRow, Browser, DirCounts, DownloadState, FileEntry, Tab};
use crate::data::{AnalyzeRow, DupGroup, FileRow, LoadMsg, Person, PlanRow, Snapshot};

/// Sizes stored as readable dumps.
const FULL: [(u16, u16); 1] = [(80, 24)];
/// Sizes stored as digests of the same dump text.
const DIGEST: [(u16, u16); 5] = [(48, 16), (60, 20), (100, 30), (120, 40), (200, 60)];

fn render_dump(w: u16, h: u16, app: &App) -> String {
    let buf = crate::term::render_headless(w, h, |f| crate::ui::render(f, app));
    canonical(w, h, |x, y| {
        let c = &buf[(x, y)];
        (
            c.symbol().to_string(),
            color(c.fg),
            color(c.bg),
            modifiers(c.modifier),
        )
    })
}

fn color(c: Color) -> String {
    match c {
        Color::Reset => "-".into(),
        Color::Black => "black".into(),
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
    }
}

fn modifiers(m: Modifier) -> String {
    let mut s = String::new();
    for (bit, ch) in [
        (Modifier::BOLD, 'b'),
        (Modifier::DIM, 'd'),
        (Modifier::ITALIC, 'i'),
        (Modifier::UNDERLINED, 'u'),
        (Modifier::REVERSED, 'r'),
    ] {
        if m.contains(bit) {
            s.push(ch);
        }
    }
    s
}

/// One text row per screen row (the cell symbols between `|`), then one style letter per cell,
/// then the legend mapping each letter to `fg bg modifiers`.
fn canonical(
    w: u16,
    h: u16,
    cell: impl Fn(u16, u16) -> (String, String, String, String),
) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut legend: Vec<String> = Vec::new();
    let mut index: HashMap<String, u8> = HashMap::new();
    let mut text = String::new();
    let mut styles = String::new();
    for y in 0..h {
        text.push('|');
        for x in 0..w {
            let (symbol, fg, bg, md) = cell(x, y);
            text.push_str(&symbol);
            let key = format!("{fg} {bg} {md}");
            let letter = *index.entry(key.clone()).or_insert_with(|| {
                legend.push(key);
                LETTERS[(legend.len() - 1) % LETTERS.len()]
            });
            styles.push(letter as char);
        }
        text.push_str("|\n");
        styles.push('\n');
    }
    let mut out = text;
    out.push_str("--\n");
    out.push_str(&styles);
    out.push_str("--\n");
    for (i, key) in legend.iter().enumerate() {
        let _ = writeln!(
            out,
            "{} {}",
            LETTERS[i % LETTERS.len()] as char,
            key.trim_end()
        );
    }
    out
}

fn fnv1a(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn goldens_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/goldens")
}

fn bless() -> bool {
    std::env::var_os("FILEID_TUI_BLESS").is_some_and(|v| v == "1")
}

fn read_golden(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("missing golden {}: {e}", path.display()))
        .replace('\r', "")
}

fn loaded(snapshot: Snapshot) -> App {
    let mut app = App::new("/home/user/.local/share/fileid/library.sqlite".into());
    app.apply_load(LoadMsg::Done(Box::new(snapshot)));
    app.status = "Ready · 12 files".to_string();
    app
}

fn file(id: i64, path: &str, kind: &str, size: i64) -> FileRow {
    let extension = path.rsplit('.').next().unwrap_or("").to_string();
    FileRow {
        id,
        path: path.to_string(),
        kind: kind.to_string(),
        extension,
        size,
        modified: None,
        has_text: id % 2 == 0,
        has_faces: id % 3 == 0,
    }
}

fn library_files() -> Vec<FileRow> {
    vec![
        file(1, "/library/Photos/IMG_0001.jpg", "image", 3_481_221),
        file(2, "/library/Docs/report-2026-q3.pdf", "pdf", 912_004),
        file(3, "/library/Photos/東京タワー_夜景.jpg", "image", 5_120_334),
        file(4, "/library/Docs/cafe\u{301}_menu.pdf", "pdf", 40_960),
        file(5, "/library/Photos/📷 holiday.png", "image", 2_202_009),
        file(
            6,
            "/library/Photos/👨\u{200d}👩\u{200d}👧 family.heic",
            "image",
            1_048_576,
        ),
        file(7, "/library/Video/🇯🇵 trip.mov", "video", 734_003_200),
        file(8, "/library/Docs/naïve résumé.docx", "doc", 18_342),
        file(
            9,
            "/library/Docs/한국어 \u{1100}\u{1161}\u{11a8}.txt",
            "doc",
            1_200,
        ),
        file(
            10,
            "/library/Docs/Ｆｕｌｌｗｉｄｔｈ ｎｏｔｅｓ.txt",
            "doc",
            77,
        ),
        file(11, "/library/Docs/❤\u{fe0f} notes.txt", "doc", 4_096),
        file(12, "/library/Docs/مرحبا سلام.pdf", "pdf", 65_536),
        file(
            13,
            "/library/Audio/e\u{301}\u{302}x keycap 1\u{fe0f}\u{20e3}.m4a",
            "audio",
            3_300_000,
        ),
        file(
            14,
            "/library/Models/zero\u{200b}width ctrl\u{7}bell.usdz",
            "model",
            9_999_999,
        ),
        file(
            15,
            "/library/Misc/tab\there and a very long file name that keeps going well past any column width.bin",
            "other",
            1,
        ),
    ]
}

fn library_snapshot() -> Snapshot {
    let files = library_files();
    let mut tags = HashMap::new();
    tags.insert(
        3,
        vec![
            "night".to_string(),
            "city".to_string(),
            "東京".to_string(),
            "tower".to_string(),
            "lights 🌃".to_string(),
        ],
    );
    let mut snippets = HashMap::new();
    snippets.insert(
        3,
        "Tokyo Tower lit up at night 東京タワーの夜景 with long wrapped words such as supercalifragilisticexpialidocious and 👨\u{200d}👩\u{200d}👧 emoji plus   spaced   out   words at the end."
            .to_string(),
    );
    Snapshot {
        db_exists: true,
        total_files: files.len() as i64,
        total_tags: 5,
        files,
        tags,
        snippets,
        ..Snapshot::default()
    }
}

fn people() -> Vec<Person> {
    [
        (1, "Ada Lovelace", 42, 57),
        (2, "Unnamed", 7, 9),
        (3, "李小龍", 3, 3),
        (4, "Unknown", 120, 130),
        (
            5,
            "José Ñúñez with a deliberately long display name for truncation",
            1,
            1,
        ),
    ]
    .into_iter()
    .map(|(id, name, files, faces)| Person {
        id,
        name: name.to_string(),
        is_unknown: name == "Unknown",
        files,
        faces,
    })
    .collect()
}

fn dupes() -> Vec<DupGroup> {
    vec![
        DupGroup {
            size: 3_481_221,
            copies: 3,
            paths: vec![
                "/library/Photos/IMG_0001.jpg".into(),
                "/library/Backup/IMG_0001.jpg".into(),
                "/library/Backup/old/IMG_0001 (1).jpg".into(),
            ],
        },
        DupGroup {
            size: 40_960,
            copies: 12,
            paths: vec![
                "/library/Docs/東京タワー.pdf".into(),
                "/library/Docs/copy/東京タワー.pdf".into(),
            ],
        },
        DupGroup {
            size: 1,
            copies: 2,
            paths: vec!["/library/a.bin".into(), "/library/b.bin".into()],
        },
    ]
}

fn analyses() -> Vec<AnalyzeRow> {
    vec![
        AnalyzeRow {
            path: "/library/Photos/IMG_0007.jpg".into(),
            description: "Two people walking beside a lake at sunset, with mountains behind them and a small wooden boat tied to the pier in the foreground.".into(),
            proposed_name: Some("people-walking-lake-sunset.jpg".into()),
            model: Some("qwen3_vl_8b".into()),
            analyzed_at: None,
        },
        AnalyzeRow {
            path: "/library/Photos/東京タワー_夜景.jpg".into(),
            description: "東京タワーの夜景。The tower is lit in orange against a dark blue sky.".into(),
            proposed_name: None,
            model: None,
            analyzed_at: None,
        },
    ]
}

fn plan(n: usize) -> Vec<PlanRow> {
    let confidence = ["auto", "review", "manual"];
    (0..n)
        .map(|i| PlanRow {
            source: format!("/library/inbox/file_{i:03}_東京.jpg"),
            destination: format!("Photos/2026/September/file_{i:03}_東京.jpg"),
            category: if i % 4 == 0 {
                "Screenshots & Captures".into()
            } else {
                "Photos".into()
            },
            confidence: confidence[i % 3],
        })
        .collect()
}

fn browser(virtual_drives: bool) -> Browser {
    let cwd = PathBuf::from("/library/Photos");
    let dirs = [
        "2024",
        "2025 夏休み",
        "📷 Camera Roll",
        "Screenshots",
        "unreadable",
    ];
    let mut rows = vec![BrowseRow::Parent];
    rows.extend(dirs.iter().map(|d| BrowseRow::Dir(cwd.join(d))));
    let counts = vec![
        (
            cwd.join("2024"),
            Some(DirCounts {
                images: 143,
                files: 170,
                dirs: 12,
                capped: false,
            }),
        ),
        (
            cwd.join("2025 夏休み"),
            Some(DirCounts {
                images: 1,
                files: 1,
                dirs: 1,
                capped: false,
            }),
        ),
        (
            cwd.join("📷 Camera Roll"),
            Some(DirCounts {
                images: 5000,
                files: 5000,
                dirs: 0,
                capped: true,
            }),
        ),
        (cwd.join("Screenshots"), Some(DirCounts::default())),
        (cwd.join("unreadable"), None),
    ];
    let mut b = Browser::fixture(cwd, rows, counts);
    b.selected = 2;
    b.here = DirCounts {
        images: 9,
        files: 23,
        dirs: 5,
        capped: false,
    };
    b.files = [
        ("IMG_0001.jpg", true),
        ("notes.txt", false),
        ("東京タワー.png", true),
        (
            "a very long file name that will need truncating in the preview list.raw",
            true,
        ),
        ("budget.xlsx", false),
        ("x.heic", true),
    ]
    .into_iter()
    .map(|(name, is_image)| FileEntry {
        name: name.into(),
        is_image,
    })
    .collect();
    b.files_total = 23;
    b.notice = Some("Skipped 2 folders you don't have permission to read.".into());
    if virtual_drives {
        b.virtual_drives = true;
        b.rows = ["/", "/Volumes/Backup", "/Volumes/外付け"]
            .into_iter()
            .map(|p| BrowseRow::Dir(PathBuf::from(p)))
            .collect();
        b.files.clear();
        b.files_total = 0;
        b.notice = None;
        b.selected = 1;
    }
    b
}

pub fn scenarios() -> Vec<(&'static str, App)> {
    let mut out: Vec<(&'static str, App)> = Vec::new();

    out.push(("starting", App::new("/tmp/x.sqlite".into())));

    let mut app = loaded(Snapshot::default());
    app.missing_models = vec!["CLIP image encoder".into(), "arcface".into()];
    out.push(("welcome", app));

    let mut app = loaded(Snapshot::default());
    app.scratch = true;
    out.push(("welcome_scratch", app));

    let mut app = loaded(library_snapshot());
    app.selected[Tab::Library.index()] = 2;
    out.push(("library", app));

    let mut app = loaded(library_snapshot());
    app.selected[Tab::Library.index()] = 10;
    app.missing_models = vec!["MobileCLIP".into()];
    out.push(("library_unicode_cursor", app));

    let mut snap = library_snapshot();
    let base = snap.files.clone();
    snap.files = (0..60)
        .map(|i| {
            let mut f = base[i % base.len()].clone();
            f.id = 100 + i as i64;
            f
        })
        .collect();
    snap.files_truncated = true;
    snap.total_files = 40_000;
    let mut app = loaded(snap);
    app.selected[Tab::Library.index()] = 45;
    out.push(("library_scrolled_truncated", app));

    let mut app = loaded(library_snapshot());
    app.search_active = true;
    app.search = "photos".into();
    out.push(("library_search_typing", app));

    let mut snap = library_snapshot();
    snap.query = "zzz".into();
    snap.files.clear();
    let mut app = loaded(snap);
    app.search = "zzz".into();
    out.push(("library_no_match", app));

    let mut snap = library_snapshot();
    snap.query = "doc".into();
    let mut app = loaded(snap);
    app.search = "doc".into();
    out.push(("library_search_committed", app));

    let mut app = loaded(library_snapshot());
    app.search_active = true;
    app.search = "qqq".into();
    let mut snap = library_snapshot();
    snap.files.clear();
    app.data = snap;
    out.push(("library_searching", app));

    let mut app = loaded(library_snapshot());
    app.scanning = true;
    app.loading = true;
    app.status = "Reading 1,234 of 5,000 files — /library/Photos/東京タワー_夜景.jpg".into();
    out.push(("library_scanning", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        people: people(),
        ..Snapshot::default()
    });
    app.tab = Tab::People;
    app.selected[Tab::People.index()] = 2;
    out.push(("people", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        ..Snapshot::default()
    });
    app.tab = Tab::People;
    out.push(("people_empty", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        dupes: dupes(),
        dupes_truncated: true,
        dupe_candidate_count: 6_000,
        ..Snapshot::default()
    });
    app.tab = Tab::Cleanup;
    app.selected[Tab::Cleanup.index()] = 1;
    out.push(("cleanup", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        dupes_pending: true,
        ..Snapshot::default()
    });
    app.tab = Tab::Cleanup;
    out.push(("cleanup_pending", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        dupes_truncated: true,
        dupe_candidate_count: 12,
        ..Snapshot::default()
    });
    app.tab = Tab::Cleanup;
    out.push(("cleanup_empty_partial", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        analyses: analyses(),
        total_analyses: 2,
        analyses_truncated: true,
        ..Snapshot::default()
    });
    app.tab = Tab::DeepAnalyze;
    out.push(("deep_analyze", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        analyses: analyses(),
        total_analyses: 2,
        ..Snapshot::default()
    });
    app.tab = Tab::DeepAnalyze;
    app.selected[Tab::DeepAnalyze.index()] = 1;
    out.push(("deep_analyze_second", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        ..Snapshot::default()
    });
    app.tab = Tab::DeepAnalyze;
    out.push(("deep_analyze_empty", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        plan: plan(40),
        plan_truncated: true,
        plan_candidate_count: 3_005,
        total_files: 3_005,
        ..Snapshot::default()
    });
    app.tab = Tab::Restructure;
    app.selected[Tab::Restructure.index()] = 30;
    out.push(("restructure", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        total_files: 36,
        ..Snapshot::default()
    });
    app.tab = Tab::Restructure;
    out.push(("restructure_organized", app));

    let mut app = loaded(Snapshot {
        db_exists: true,
        plan_truncated: true,
        plan_candidate_count: 9_000,
        ..Snapshot::default()
    });
    app.tab = Tab::Restructure;
    out.push(("restructure_empty_partial", app));

    let mut app = loaded(library_snapshot());
    app.tab = Tab::Settings;
    app.scratch = true;
    app.missing_models = vec!["arcface".into(), "MobileCLIP".into()];
    out.push(("settings_missing", app));

    let mut app = loaded(library_snapshot());
    app.tab = Tab::Settings;
    out.push(("settings_installed", app));

    let mut app = loaded(Snapshot::default());
    app.tab = Tab::Settings;
    app.downloading = true;
    app.download = Some(DownloadState {
        percent: 62,
        label: "arcface · 182/271 MB · 3.4 MB/s · model 2/9 · 東京".into(),
        done: false,
    });
    out.push(("settings_downloading", app));

    let mut app = loaded(library_snapshot());
    app.download = Some(DownloadState {
        percent: 100,
        label: "done".into(),
        done: true,
    });
    out.push(("download_done", app));

    let mut app = loaded(library_snapshot());
    app.download = Some(DownloadState {
        percent: 3,
        label: "Preparing…".into(),
        done: false,
    });
    out.push(("download_start", app));

    let mut app = loaded(library_snapshot());
    app.download_offer = Some(crate::models::DownloadOffer {
        models: vec![
            "MobileCLIP-S2 image search".into(),
            "RAM++ image tags".into(),
            "CLIP text encoder".into(),
            "BGE text search".into(),
        ],
        bytes: 1_650_000_000,
    });
    out.push(("download_offer", app));

    let mut app = loaded(library_snapshot());
    app.show_help = true;
    out.push(("help", app));

    let mut app = loaded(library_snapshot());
    app.browser = Some(browser(false));
    out.push(("browser", app));

    let mut app = loaded(library_snapshot());
    let mut b = browser(false);
    b.show_hidden = true;
    b.files.truncate(2);
    b.files_total = 2;
    b.notice = None;
    b.selected = 5;
    app.browser = Some(b);
    out.push(("browser_short_list", app));

    let mut app = loaded(library_snapshot());
    app.browser = Some(browser(true));
    out.push(("browser_drives", app));

    let mut app = loaded(library_snapshot());
    app.input_active = true;
    app.input = "~/Pictures/2026/東京/a/really/long/path/that/scrolls/past/the/field".into();
    app.input_error = Some("No such folder: ~/Pictures/2026/東京/a/really/long/path".into());
    out.push(("input_error", app));

    let mut app = loaded(library_snapshot());
    app.input_active = true;
    app.input = "~/Pic".into();
    out.push(("input", app));

    let mut app = loaded(library_snapshot());
    app.apply_load(LoadMsg::Error(
        "scan needs AI models not installed — press D to download them first".into(),
    ));
    out.push(("status_error", app));

    out
}

#[test]
fn every_screen_matches_its_golden() {
    let dir = goldens_dir();
    let digest_path = dir.join("digests.txt");
    let mut digests = String::new();
    let expected_digests: HashMap<String, String> = if bless() {
        HashMap::new()
    } else {
        read_golden(&digest_path)
            .lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let mut failures = Vec::new();
    for (name, app) in scenarios() {
        for (w, h) in FULL {
            let dump = render_dump(w, h, &app);
            let path = dir.join(format!("{name}_{w}x{h}.txt"));
            if bless() {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&path, &dump).unwrap();
            } else if read_golden(&path) != dump {
                failures.push(format!("{name} {w}x{h}\n{dump}"));
            }
        }
        for (w, h) in DIGEST {
            let dump = render_dump(w, h, &app);
            let key = format!("{name}_{w}x{h}");
            let digest = format!("{:016x}", fnv1a(&dump));
            let _ = writeln!(digests, "{key} {digest}");
            if !bless() && expected_digests.get(&key) != Some(&digest) {
                failures.push(format!("{key} digest {digest}\n{dump}"));
            }
        }
    }
    if bless() {
        std::fs::write(&digest_path, digests).unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} screen(s) differ from their goldens:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Strings whose width and grapheme split the renderer must reproduce: the scenario file names
/// plus emoji sequences, combining marks, CJK and the scripts with width ligatures.
fn unicode_corpus() -> Vec<String> {
    let mut v: Vec<String> = library_files()
        .into_iter()
        .map(|f| crate::context::terminal_text(&f.path))
        .collect();
    for s in [
        "plain ascii",
        "café",
        "cafe\u{301}",
        "e\u{301}\u{302}\u{303}",
        "東京タワー",
        "Ｆｕｌｌ",
        "ｶﾞｷﾞ",
        "한국어",
        "\u{1100}\u{1161}\u{11a8}",
        "📷",
        "👍🏽",
        "👨\u{200d}👩\u{200d}👧\u{200d}👦",
        "🏳\u{fe0f}\u{200d}🌈",
        "🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
        "🇯🇵🇺🇸🇫",
        "❤",
        "❤\u{fe0f}",
        "❤\u{fe0e}",
        "☺\u{fe0f}",
        "⌚\u{fe0e}",
        "1\u{fe0f}\u{20e3}",
        "#\u{fe0f}\u{20e3}",
        "مرحبا سلام",
        "لا",
        "\u{5d0}\u{200d}\u{5dc}",
        "क्षत्रिय",
        "नमस्ते",
        "ภาษาไทย",
        "zero\u{200b}width",
        "soft\u{ad}hyphen",
        "nbsp\u{a0}here",
        "\u{fffd}[2J",
        "⚠ ⟳ ✓ ⏳ ● ◐ ▌ █ ─ → … · ▦ ▪ ⌕ × – “ ”",
        "\u{2018}\u{fe00}x",
        "\u{1f3fb}",
        "a\u{1f3fb}",
        "🧑\u{200d}🧑\u{200d}🧒",
        "\u{17d2}ក្ក",
        "ⴰ\u{2d7f}ⴱ",
        "ꓸꓼ",
        "Ω≈ç√∫˜µ≤≥÷",
        "\u{1F600}\u{1F601}\u{1F602}",
        "\u{20000}\u{2A6D6}",
        "tab\there",
    ] {
        v.push(s.to_string());
    }
    v
}

fn unicode_dump() -> String {
    let mut out = String::new();
    for s in unicode_corpus() {
        let span = Span::raw(s.as_str());
        let clusters: Vec<String> = graphemes(&s)
            .filter(|g| !g.contains(char::is_control))
            .map(|g| format!("{}:{}", g.len(), cluster_width(g)))
            .collect();
        let _ = writeln!(out, "{:?}\t{}\t{}", s, span.width(), clusters.join(","));
    }
    out
}

#[test]
fn unicode_width_and_graphemes_match_golden() {
    let path = goldens_dir().join("unicode.txt");
    let dump = unicode_dump();
    if bless() {
        std::fs::write(&path, &dump).unwrap();
        return;
    }
    let expected = read_golden(&path);
    for (want, got) in expected.lines().zip(dump.lines()) {
        assert_eq!(want, got);
    }
    assert_eq!(expected.lines().count(), dump.lines().count());
}

/// Every constraint list `ui.rs` splits with, at sizes where it fits (where ratatui's solver has a
/// single optimum; below that its tie-breaks differ from run to run).
fn layout_cases() -> Vec<(bool, Vec<Constraint>, Vec<u16>)> {
    use Constraint::{Length, Min, Percentage};
    let mut cases: Vec<(bool, Vec<Constraint>, Vec<u16>)> = Vec::new();
    let fits = |need: u16| -> Vec<u16> {
        let mut v: Vec<u16> = (need..need + 4).collect();
        v.extend([40, 100, 255, 300].into_iter().filter(|&n| n >= need));
        v
    };
    cases.push((true, vec![Length(2), Min(0), Length(1), Length(1)], fits(4)));
    for n in 1..=3 {
        cases.push((true, vec![Length(n), Min(0)], fits(n)));
    }
    cases.push((true, vec![Length(1), Length(1), Length(1)], vec![3, 4]));
    cases.push((true, vec![Length(1), Length(1)], vec![2, 3]));
    for (a, b) in [(55, 45), (45, 55), (44, 56)] {
        cases.push((
            false,
            vec![Percentage(a), Percentage(b)],
            (0..=300).collect(),
        ));
    }
    for n in [2, 9, 22, 28, 40] {
        cases.push((false, vec![Min(0), Length(n)], fits(n)));
    }
    for files in [None, Some(2), Some(4), Some(7)] {
        for notice in [false, true] {
            let mut c = vec![Length(1), Length(2), Min(3)];
            if let Some(f) = files {
                c.push(Length(f));
            }
            if notice {
                c.push(Length(1));
            }
            c.push(Length(1));
            let need = 7 + files.unwrap_or(0) + u16::from(notice);
            cases.push((true, c, fits(need)));
        }
    }
    cases
}

fn layout_dump() -> String {
    let mut out = String::new();
    for (vertical, constraints, sizes) in layout_cases() {
        let _ = write!(out, "{} {constraints:?}:", if vertical { "V" } else { "H" });
        for n in sizes {
            for offset in [0u16, 3] {
                let area = if vertical {
                    Rect::new(offset, offset, 17, n)
                } else {
                    Rect::new(offset, offset, n, 5)
                };
                let layout = if vertical {
                    Layout::vertical(constraints.clone())
                } else {
                    Layout::horizontal(constraints.clone())
                };
                let parts: Vec<String> = layout
                    .split(area)
                    .iter()
                    .map(|r| format!("{},{},{},{}", r.x, r.y, r.width, r.height))
                    .collect();
                let _ = write!(out, " {n}/{offset}=[{}]", parts.join(" "));
            }
        }
        out.push('\n');
    }
    out
}

#[test]
fn layout_matches_golden() {
    let path = goldens_dir().join("layout.txt");
    let dump = layout_dump();
    if bless() {
        std::fs::write(&path, &dump).unwrap();
        return;
    }
    assert_eq!(read_golden(&path), dump);
}
