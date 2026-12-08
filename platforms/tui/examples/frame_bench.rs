//! Frame pipeline benchmark for the terminal stack: renders the TUI's busiest screen and times
//! render + diff + escape encoding + write per frame. Writes to stdout (redirect it to /dev/null
//! to include the real write syscalls) or, with `count`, to a byte counter.
//!
//! usage: frame_bench <full|line|cursor> <stdout|count> [frames] [width] [height]
//!   full    every frame switches between two different screens (a full repaint)
//!   line    only the status line changes (scan progress)
//!   cursor  the selection moves one row (list band + preview pane change)
#![allow(dead_code)]

#[path = "../src/app.rs"]
mod app;
#[path = "../src/context.rs"]
mod context;
#[path = "../src/data.rs"]
mod data;
#[path = "../src/models.rs"]
mod models;
#[path = "../src/scan.rs"]
mod scan;
#[path = "../src/ui.rs"]
mod ui;

use std::cell::Cell;
use std::collections::HashMap;
use std::io::{self, Write};
use std::rc::Rc;
use std::time::Instant;

use app::{App, Tab};
use data::{DupGroup, FileRow, LoadMsg, Snapshot};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::{Terminal, TerminalOptions, Viewport};

struct Counter(Rc<Cell<u64>>);

impl Write for Counter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.set(self.0.get() + buf.len() as u64);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn busy_app() -> App {
    let names = [
        "IMG_0001.jpg",
        "report-2026-q3.pdf",
        "東京タワー_夜景.jpg",
        "holiday.png",
        "trip.mov",
        "naïve résumé.docx",
        "budget.xlsx",
        "notes.txt",
    ];
    let kinds = [
        "image", "pdf", "image", "image", "video", "doc", "doc", "doc",
    ];
    let files: Vec<FileRow> = (0..120)
        .map(|i| FileRow {
            id: i as i64,
            path: format!(
                "/library/folder_{:02}/{:03}_{}",
                i % 17,
                i,
                names[i % names.len()]
            ),
            kind: kinds[i % kinds.len()].to_string(),
            extension: names[i % names.len()]
                .rsplit('.')
                .next()
                .unwrap()
                .to_string(),
            size: 1_000 + (i as i64) * 7_919_993,
            modified: None,
            has_text: i % 2 == 0,
            has_faces: i % 3 == 0,
        })
        .collect();
    let mut tags = HashMap::new();
    let mut snippets = HashMap::new();
    for i in 0..120i64 {
        tags.insert(
            i,
            vec![
                "night".into(),
                "city".into(),
                "東京".into(),
                format!("tag{i}"),
            ],
        );
        snippets.insert(
            i,
            format!("Snippet {i}: Tokyo Tower lit up at night 東京タワーの夜景 with a long description that wraps across several lines of the preview pane."),
        );
    }
    let dupes = (0..40)
        .map(|i| DupGroup {
            size: 4096 * i,
            copies: 2 + i % 4,
            paths: vec![format!("/library/a/{i}.bin"), format!("/library/b/{i}.bin")],
        })
        .collect();
    let mut app = App::new("/tmp/bench.sqlite".into());
    app.apply_load(LoadMsg::Done(Box::new(Snapshot {
        db_exists: true,
        total_files: files.len() as i64,
        files,
        tags,
        snippets,
        dupes,
        ..Snapshot::default()
    })));
    app.selected[Tab::Library.index()] = 7;
    app
}

fn run<W: Write>(writer: W, mode: &str, frames: usize, w: u16, h: u16) -> f64 {
    let options = TerminalOptions {
        viewport: Viewport::Fixed(Rect::new(0, 0, w, h)),
    };
    let mut terminal = Terminal::with_options(CrosstermBackend::new(writer), options).unwrap();
    let mut app = busy_app();
    terminal.draw(|f| ui::render(f, &app)).unwrap();
    let start = Instant::now();
    for i in 0..frames {
        match mode {
            "full" => {
                app.tab = if i % 2 == 0 {
                    Tab::Cleanup
                } else {
                    Tab::Library
                };
            }
            "line" => app.status = format!("Reading {} of 50,000 files…", 1_000 + i),
            "cursor" => app.selected[Tab::Library.index()] = 7 + (i % 40),
            other => panic!("unknown mode {other}"),
        }
        terminal.draw(|f| ui::render(f, &app)).unwrap();
    }
    start.elapsed().as_nanos() as f64 / frames as f64
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map_or("full", String::as_str).to_string();
    let sink = args.get(1).map_or("stdout", String::as_str).to_string();
    let frames: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2000);
    let w: u16 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(200);
    let h: u16 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(60);
    if sink == "count" {
        let bytes = Rc::new(Cell::new(0u64));
        let first = {
            let probe = Rc::new(Cell::new(0u64));
            run(Counter(probe.clone()), &mode, 0, w, h);
            probe.get()
        };
        run(Counter(bytes.clone()), &mode, frames, w, h);
        let per_frame = (bytes.get() - first) as f64 / frames as f64;
        eprintln!("mode={mode} first_frame_bytes={first} bytes_per_frame={per_frame:.1}");
    } else {
        let ns = run(io::stdout(), &mode, frames, w, h);
        eprintln!("mode={mode} ns_per_frame={ns:.0}");
    }
}
