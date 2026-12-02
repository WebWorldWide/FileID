//! `fileid` CLI. Reads and apply paths run in-process on `fileid-engine`; `scan --models` spawns the engine binary because it owns the async runtime lifecycle.

mod context;
mod dedupe;
mod info;
mod models;
mod people;
mod restructure;
mod scan;
mod scan_models;
mod search;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use context::{Ctx, terminal_text};

/// Shown at the foot of `fileid --help`: a few copy-pasteable starting points.
const HELP_FOOTER: &str = "\
Examples:
  fileid scan ~/Pictures              fast index — names + text, no models needed
  fileid search \"invoice 2023\"        keyword-search the library
  fileid models download mobileclip_s2   install the required scan model
  fileid scan ~/Pictures --models     full AI scan — tags · faces · visual search

AI scans need one model (mobileclip_s2); face grouping is opt-in (`fileid models download arcface`, which shows its note first). See `fileid models list`.
Everything runs on-device — no cloud, no telemetry. Run a bare `fileid` for a tour.";

#[derive(Parser)]
#[command(
    name = "fileid",
    version,
    about = "FileID — on-device AI file organizer (CLI front-end over the Rust engine)",
    long_about = None,
    after_help = HELP_FOOTER,
)]
struct Cli {
    #[command(flatten)]
    global: GlobalArgs,
    // Optional so a bare invocation can print the intro; clap still owns help and errors.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Args)]
struct GlobalArgs {
    /// Library SQLite path. Overrides environment and platform defaults.
    #[arg(long, global = true, value_name = "PATH")]
    db: Option<PathBuf>,

    /// Emit machine-readable JSON instead of human tables.
    #[arg(long, global = true)]
    json: bool,

    /// Suppress progress and non-essential output.
    #[arg(long, global = true)]
    quiet: bool,

    /// Disable ANSI color.
    #[arg(long = "no-color", global = true)]
    no_color: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Index a directory into the library.
    ///
    /// Default: model-free FTS indexer (filenames + plain-text content).
    /// `--models`: drives the engine's FULL pipeline (image tags, CLIP
    /// embeddings, faces, perceptual + content hashes) by spawning the engine
    /// binary — requires the AI models to be installed.
    ///
    /// Example: fileid scan ~/Pictures --models
    Scan {
        /// Directory to scan.
        #[arg(value_name = "PATH")]
        path: PathBuf,
        /// Reprocess every file, even unchanged ones.
        #[arg(long)]
        rescan: bool,
        /// Run the FULL ML pipeline via the engine (needs installed models).
        #[arg(long)]
        models: bool,
    },

    /// Search the library.
    ///
    /// With QUERY terms: model-free FTS keyword search. With `--similar
    /// <path-or-id>`: visual / semantic nearest-neighbor over stored CLIP
    /// embeddings (needs a `scan --models` / desktop scan to have populated
    /// them).
    ///
    /// Example: fileid search "vacation 2023"   ·   fileid search --similar 1234
    Search {
        /// Search terms (FTS keyword search). Omit when using `--similar`.
        #[arg(value_name = "QUERY", num_args = 0.., conflicts_with = "similar")]
        query: Vec<String>,
        /// Find files visually/semantically nearest to this file
        /// (`<path-or-id>`) using stored CLIP embeddings.
        #[arg(long, value_name = "PATH-OR-ID")]
        similar: Option<String>,
        /// Maximum results.
        #[arg(long, default_value_t = 50, value_parser = parse_result_limit)]
        limit: usize,
    },

    /// Show a file's metadata, tags, people, and a text snippet.
    ///
    /// Example: fileid info ~/Pictures/IMG_1234.jpg   (or a numeric file id)
    Info {
        /// A file path or numeric file id.
        #[arg(value_name = "PATH-OR-ID")]
        target: String,
    },

    /// List person clusters (id, name, face count).
    ///
    /// Example: fileid people
    People,

    /// List (or, with `--apply`, remove) duplicate / near-duplicate groups.
    ///
    /// Listing is read-only. `--apply` keeps one file of each group (for exact
    /// duplicates the original: not a copy by name, then the oldest) and
    /// removes the rest — to the Recycle Bin / Trash by default (recoverable;
    /// Windows + Linux), or permanently with `--delete`. SAFE: nothing is
    /// removed without `--apply`, and `--apply` prompts unless `--yes`.
    ///
    /// Example: fileid dedupe --exact            (list byte-identical groups)
    ///          fileid dedupe --exact --apply    (trash all but one per group)
    Dedupe {
        /// Group byte-identical files (live SHA-256 verification). Default.
        #[arg(long)]
        exact: bool,
        /// Group near-duplicates by perceptual-hash Hamming distance.
        #[arg(long)]
        similar: bool,
        /// Near-dup Hamming threshold with `--similar` (bits, 0–16; default 8).
        #[arg(long, requires = "similar", value_parser = clap::value_parser!(u32).range(0..=16))]
        threshold: Option<u32>,
        /// Remove duplicates (keep one per group). Destructive — see `--delete`.
        #[arg(long)]
        apply: bool,
        /// Preview what `--apply` would remove; change nothing.
        #[arg(long = "dry-run", requires = "apply")]
        dry_run: bool,
        /// Permanently delete instead of trashing (irreversible).
        #[arg(long, requires = "apply")]
        delete: bool,
        /// Skip the confirmation prompt.
        #[arg(long, requires = "apply")]
        yes: bool,
    },

    /// Compute the proposed reorganization, or (with `--apply`) execute it.
    ///
    /// Without `--apply` this prints a read-only plan. `--apply` moves files
    /// into the proposed layout via the engine's exact apply path; SAFE —
    /// it prompts unless `--yes`, and `--dry-run` previews without moving.
    ///
    /// Example: fileid restructure --plan            (preview only)
    ///          fileid restructure --apply --dry-run (preview the moves)
    Restructure {
        /// Produce the read-only plan (default when neither flag is given).
        #[arg(long)]
        plan: bool,
        /// Execute the plan (move files). Destructive unless `--symlinks`.
        #[arg(long)]
        apply: bool,
        /// Preview what `--apply` would move; change nothing.
        #[arg(long = "dry-run", requires = "apply")]
        dry_run: bool,
        /// Create symlinks to the proposed layout instead of moving originals.
        #[arg(long, requires = "apply")]
        symlinks: bool,
        /// Skip the confirmation prompt.
        #[arg(long, requires = "apply")]
        yes: bool,
        /// Library root the plan organizes into. Defaults to the indexed
        /// files' common ancestor.
        #[arg(value_name = "ROOT")]
        root: Option<PathBuf>,
    },

    /// List or download the engine's AI models (for full-ML `scan --models`).
    ///
    /// `list` shows the commercial-clean model set, each model's installed
    /// state, size, license, and HuggingFace repo. `download` fetches +
    /// installs them into the engine's own models dir so `scan --models` can
    /// use them — user-initiated downloads from huggingface.co (the only
    /// network egress).
    ///
    /// Example: fileid models list   ·   fileid models download --all
    Models {
        #[command(subcommand)]
        cmd: ModelsCmd,
    },
}

#[derive(Subcommand)]
enum ModelsCmd {
    /// List the engine's AI models: installed state, size, license, HF repo.
    ///
    /// Example: fileid models list
    List,

    /// Download + install models into the engine's models dir.
    ///
    /// Name specific models, or `--all` for the whole set. `--dry-run` previews
    /// the repos + total size without fetching anything (the set is tens of GB
    /// with the Deep Analyze VLMs). A large or `--all` download prompts for
    /// confirmation unless `--yes`.
    ///
    /// Example: fileid models download mobileclip_s2   (the required one)
    Download {
        /// Download the entire commercial-clean default model set (face grouping is opt-in and not included).
        #[arg(long)]
        all: bool,
        /// Show what WOULD download (repos + total size); fetch nothing.
        #[arg(long = "dry-run")]
        dry_run: bool,
        /// Skip the confirmation prompt for a large / `--all` download.
        #[arg(long)]
        yes: bool,
        /// Model names to download (e.g. `arcface mobileclip_s2 ram_plus`).
        #[arg(value_name = "NAME", num_args = 0.., conflicts_with = "all")]
        names: Vec<String>,
    },
}

fn parse_result_limit(raw: &str) -> Result<usize, String> {
    let value = raw
        .parse::<usize>()
        .map_err(|_| "limit must be a whole number".to_string())?;
    if (1..=10_000).contains(&value) {
        Ok(value)
    } else {
        Err("limit must be between 1 and 10000".to_string())
    }
}

/// Intro for a bare `fileid`; replaces clap's terse "USAGE:" error.
fn intro() -> &'static str {
    "FileID — on-device AI file organizer.\n\
     Tag, search, dedupe, and tidy your files locally — no cloud, no telemetry.\n\
     \n\
     Get started\n  \
     fileid scan ~/Pictures            index a folder fast (names + text; no models)\n  \
     fileid search \"invoice 2023\"       keyword-search what you indexed\n  \
     fileid models list                see the AI models and what's installed\n  \
     fileid models download mobileclip_s2   install the required scan model\n  \
     fileid scan ~/Pictures --models   full AI scan: image tags, faces, visual search\n\
     \n\
     More\n  \
     fileid search --similar 1234      files that look like file #1234   (needs an AI scan)\n  \
     fileid people                     people found by face clustering   (needs an AI scan)\n  \
     fileid dedupe --similar           find visually-similar duplicates\n  \
     fileid restructure --plan         preview a tidy folder layout\n  \
     fileid info <path-or-id>          everything indexed about one file\n\
     \n\
     The AI scan needs one model, mobileclip_s2; `fileid models download` fetches it. Face\n\
     grouping (arcface) is opt-in and shows its note first. Without models, `fileid scan` still does a fast names + plain-text index.\n\
     \n\
     Run `fileid <command> --help` for details and an example.\n\
     (macOS: with no --db, commands read your FileID desktop app's library.)"
}

/// Pins the engine to its own writable models dir (not the read-only macOS CoreML app-support path) unless `FILEID_MODELS_DIR` is set, so `models download` and `scan --models` read the same weights.
pub(crate) fn ensure_engine_models_dir() {
    if std::env::var_os("FILEID_MODELS_DIR").is_some_and(|v| !v.is_empty()) {
        return;
    }
    if let Ok(dir) = fileid_engine::paths::engine_models_dir() {
        // SAFETY: runs on the CLI command thread before any engine work spawns threads.
        unsafe { std::env::set_var("FILEID_MODELS_DIR", dir) };
    }
}

/// Diagnostics go to stderr; with `--json` they are one JSON object so failures stay parseable.
fn report_failure(json: bool, level: &str, kind: &str, e: &anyhow::Error) {
    if json {
        eprintln!(
            "{}",
            serde_json::json!({ "level": level, "kind": kind, "message": format!("{e:#}") })
        );
    } else {
        eprintln!("{level}: {}", terminal_text(&format!("{e:#}")));
    }
}

/// Exit status of a process killed by SIGPIPE, which is what a Unix tool conventionally reports when its reader goes away.
const EXIT_STDOUT_CLOSED: u8 = 141;

fn is_stdout_closed_panic(payload: &(dyn std::any::Any + Send)) -> bool {
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied());
    message.is_some_and(|message| {
        message.starts_with("failed printing to stdout")
            && (message.contains("Broken pipe") || message.contains("os error 232"))
    })
}

/// `println!` panics when the reader of a pipe (`fileid ... | head`) has gone away; that is the reader's choice, not a crash.
fn main() -> ExitCode {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !is_stdout_closed_panic(info.payload()) {
            default_hook(info);
        }
    }));
    match std::panic::catch_unwind(run) {
        Ok(code) => code,
        Err(payload) if is_stdout_closed_panic(&*payload) => ExitCode::from(EXIT_STDOUT_CLOSED),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

fn run() -> ExitCode {
    let cli = Cli::parse();
    let json_output = cli.global.json;

    let Some(command) = cli.command else {
        println!("{}", intro());
        return ExitCode::SUCCESS;
    };

    let ctx = match Ctx::resolve(
        cli.global.db,
        cli.global.json,
        cli.global.quiet,
        cli.global.no_color,
    ) {
        Ok(c) => c,
        Err(e) => {
            report_failure(json_output, "error", "context", &e);
            return ExitCode::FAILURE;
        }
    };

    let result = match command {
        Command::Scan {
            path,
            rescan,
            models,
        } => {
            if models {
                scan_models::run(&ctx, &path, rescan)
            } else {
                scan::run(&ctx, &path, rescan)
            }
        }
        Command::Search {
            query,
            similar,
            limit,
        } => search::run(&ctx, &query, similar.as_deref(), limit),
        Command::Info { target } => info::run(&ctx, &target),
        Command::People => people::run(&ctx),
        Command::Dedupe {
            exact,
            similar,
            threshold,
            apply,
            dry_run,
            delete,
            yes,
        } => dedupe::run(
            &ctx,
            exact,
            similar,
            threshold.unwrap_or(dedupe::DEFAULT_SIMILAR_THRESHOLD),
            apply,
            dry_run,
            delete,
            yes,
        ),
        Command::Restructure {
            plan,
            apply,
            dry_run,
            symlinks,
            yes,
            root,
        } => restructure::run(&ctx, plan, apply, dry_run, symlinks, yes, root),
        Command::Models { cmd } => match cmd {
            ModelsCmd::List => models::list(&ctx),
            ModelsCmd::Download {
                all,
                dry_run,
                yes,
                names,
            } => models::download(&ctx, all, dry_run, yes, &names),
        },
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.downcast_ref::<scan::PartialScan>().is_some() => {
            // Exit 3 (rsync-style) lets scripts tell a partial scan from a failure.
            report_failure(json_output, "warning", "partialScan", &e);
            ExitCode::from(3)
        }
        Err(e) => {
            report_failure(json_output, "error", "command", &e);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_rejects_ambiguous_mode_and_unbounded_limits() {
        assert!(Cli::try_parse_from(["fileid", "search", "cats", "--similar", "1"]).is_err());
        assert!(Cli::try_parse_from(["fileid", "search", "cats", "--limit", "0"]).is_err());
        assert!(Cli::try_parse_from(["fileid", "search", "cats", "--limit", "10001"]).is_err());
        assert!(Cli::try_parse_from(["fileid", "search", "cats", "--limit", "10000"]).is_ok());
    }

    #[test]
    fn mutating_options_require_an_explicit_apply() {
        for args in [
            ["fileid", "dedupe", "--dry-run"].as_slice(),
            ["fileid", "dedupe", "--delete"].as_slice(),
            ["fileid", "restructure", "--symlinks"].as_slice(),
            ["fileid", "restructure", "--yes"].as_slice(),
        ] {
            assert!(Cli::try_parse_from(args).is_err(), "accepted {args:?}");
        }
    }

    #[test]
    fn only_a_closed_stdout_panic_counts_as_a_closed_pipe() {
        let closed: Box<dyn std::any::Any + Send> =
            Box::new("failed printing to stdout: Broken pipe (os error 32)".to_owned());
        let other: Box<dyn std::any::Any + Send> = Box::new("index out of bounds");
        let full: Box<dyn std::any::Any + Send> =
            Box::new("failed printing to stdout: No space left on device (os error 28)".to_owned());
        assert!(is_stdout_closed_panic(&*closed));
        assert!(!is_stdout_closed_panic(&*other));
        assert!(!is_stdout_closed_panic(&*full));
    }

    #[test]
    fn a_similarity_threshold_needs_the_similar_flag() {
        assert!(Cli::try_parse_from(["fileid", "dedupe", "--threshold", "4"]).is_err());
        assert!(Cli::try_parse_from(["fileid", "dedupe", "--exact", "--threshold", "4"]).is_err());
        assert!(Cli::try_parse_from(["fileid", "dedupe", "--similar", "--threshold", "4"]).is_ok());
    }

    #[test]
    fn model_download_rejects_all_plus_named_selection() {
        assert!(Cli::try_parse_from(["fileid", "models", "download", "--all", "arcface"]).is_err());
    }
}
