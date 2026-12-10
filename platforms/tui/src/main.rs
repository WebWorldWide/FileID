//! `fileid-tui`: terminal UI over the shared engine. Reads run in-process; the `s` key spawns the engine binary for a full-pipeline scan (see `scan.rs`).

mod app;
mod context;
mod data;
#[cfg(test)]
mod golden;
mod models;
mod scan;
mod term;
mod ui;

use std::io::{IsTerminal as _, Stdout};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, SyncSender as Sender};
use std::time::Duration;

use fileid_engine::util::error::{Context as _, Result};
use term::Events;
use term::input::Event;
use term::terminal::Terminal;

use app::App;
use context::{Ctx, Invocation, terminal_text};
use data::LoadMsg;

/// Pins the engine's own writable models dir unless `FILEID_MODELS_DIR` is set, mirroring the CLI's `ensure_engine_models_dir`. Call before any worker thread spawns.
fn ensure_engine_models_dir() {
    if std::env::var_os("FILEID_MODELS_DIR").is_some_and(|v| !v.is_empty()) {
        return;
    }
    if let Ok(dir) = fileid_engine::paths::engine_models_dir() {
        // SAFETY: called at the top of main, before any thread is spawned.
        unsafe { std::env::set_var("FILEID_MODELS_DIR", dir) };
    }
}

fn main() -> ExitCode {
    // Must run before any worker thread (`set_var` races env reads). On macOS it keeps the model gate and the engine off the desktop app's CoreML dir, which the Rust engine cannot load.
    ensure_engine_models_dir();

    match context::parse_os_args(std::env::args_os().skip(1)) {
        Invocation::Print(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Invocation::Error(msg) => {
            eprintln!("error: {}", terminal_text(&msg));
            eprintln!("try `fileid-tui --help`");
            ExitCode::from(2)
        }
        Invocation::Run { .. } if !std::io::stdout().is_terminal() => {
            eprintln!(
                "error: fileid-tui needs a terminal, but its output is redirected to a file or pipe."
            );
            eprintln!(
                "Run it directly in a terminal window, or use `fileid` for scriptable output."
            );
            ExitCode::from(2)
        }
        Invocation::Run { db } => match run(db) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: {}", terminal_text(&format!("{e:#}")));
                ExitCode::FAILURE
            }
        },
    }
}

fn run(db_flag: Option<std::path::PathBuf>) -> Result<()> {
    let ctx = Ctx::resolve(db_flag)?;
    let mut app = App::new(ctx.db_label());
    app.scratch = ctx.scratch();
    // Seed before the first frame so a fresh install shows the prompt without waiting for the async load.
    app.missing_models = scan::missing_models_display();

    let (tx, rx): (Sender<LoadMsg>, Receiver<LoadMsg>) = mpsc::sync_channel(256);
    let generation = app.advance_load_generation();
    data::spawn_load(ctx.db.clone(), String::new(), tx.clone(), generation);

    // RAII: dropping the session restores cooked mode and the main screen on return and on panic, so the shell is never left in raw or alternate-screen state.
    let mut session = term::enter().context("entering terminal raw/alt-screen mode")?;
    let mut events = Events::default();
    event_loop(&mut session.terminal, &mut events, &mut app, &ctx, &tx, &rx)
}

fn event_loop(
    terminal: &mut Terminal<Stdout>,
    events: &mut Events,
    app: &mut App,
    ctx: &Ctx,
    tx: &Sender<LoadMsg>,
    rx: &Receiver<LoadMsg>,
) -> Result<()> {
    // Held across iterations so quitting can cancel an in-flight model download.
    let mut download: Option<models::DownloadHandle> = None;
    // Redraw only on a key, a loader/scan/download message or a resize: there is no time-based animation, and an idle tick must not rebuild every widget.
    let mut dirty = true;
    loop {
        if dirty {
            terminal.draw(|f| ui::render(f, app))?;
            dirty = false;
        }

        // Re-check model install state when a load/scan/download settles, so the "models missing" banner tracks reality.
        let was_loading = app.loading;
        let mut got_msg = false;
        for _ in 0..64 {
            let Ok(msg) = rx.try_recv() else { break };
            app.apply_load(msg);
            got_msg = true;
        }
        if was_loading && !app.loading {
            app.missing_models = scan::missing_models_display();
        }
        if got_msg {
            dirty = true;
        }

        if events.poll(Duration::from_millis(100))? {
            match events.read()? {
                Event::Key(key) => {
                    app.on_key(key.code, key.modifiers);
                    dirty = true;
                }
                Event::Resize => dirty = true,
            }
        }

        if app.live_search_requested {
            app.live_search_requested = false;
            let query = app.search.trim().to_string();
            if !query.is_empty() {
                data::spawn_live_search(ctx.db.clone(), query, tx.clone());
            }
        }
        if app.reload_requested {
            app.reload_requested = false;
            let generation = app.advance_load_generation();
            data::spawn_load(ctx.db.clone(), app.search.clone(), tx.clone(), generation);
        }
        // Run the scan on a worker thread so the UI stays live.
        if let Some(root) = app.scan_requested.take() {
            let generation = app.advance_load_generation();
            scan::spawn_scan(
                ctx.db.clone(),
                root,
                ctx.engine_data_home.clone(),
                app.search.clone(),
                tx.clone(),
                generation,
            );
        }
        // Run the model download on a worker thread so the UI stays live.
        if app.download_requested {
            app.download_requested = false;
            let generation = app.advance_load_generation();
            download = Some(models::spawn_download(
                ctx.db.clone(),
                app.search.clone(),
                tx.clone(),
                generation,
            ));
        }
        if app.should_quit {
            if let Some(handle) = &download {
                handle.cancel();
            }
            return Ok(());
        }
    }
}
