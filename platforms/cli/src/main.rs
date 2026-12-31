//! `fileid` CLI. Reads and apply paths run in-process on `fileid-engine`; `scan --models` spawns the engine binary because it owns the async runtime lifecycle.

mod args;
mod context;
mod dedupe;
mod info;
mod models;
mod people;
mod restructure;
mod scan;
mod scan_models;
mod search;
mod snapshot;

use std::process::ExitCode;

#[cfg(test)]
use args::Cli;
use args::{Command, ModelsCmd, ParseOutcome, parse_os_args};
use context::{Ctx, terminal_text};

/// Intro for a bare `fileid`; prints a friendly tour and exits 0.
fn intro() -> &'static str {
    "FileID — on-device AI file organizer.\n\
     Tag, search, dedupe, and tidy your files locally — no cloud, no telemetry.\n\
     \n\
     Get started\n  \
     fileid scan ~/Pictures            index a folder fast (names + text; no models)\n  \
     fileid search \"invoice 2023\"      keyword-search what you indexed\n  \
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
fn report_failure(json: bool, level: &str, kind: &str, e: &fileid_engine::util::error::Error) {
    if json {
        eprintln!(
            "{}",
            fileid_json::json!({ "level": level, "kind": kind, "message": format!("{e:#}") })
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
    let cli = match parse_os_args(std::env::args_os()) {
        ParseOutcome::Run(cli) => cli,
        ParseOutcome::ExitZero(text) => {
            println!("{text}");
            return ExitCode::SUCCESS;
        }
        ParseOutcome::ExitUsage(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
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
        Command::SnapshotSearch {
            path,
            contains,
            tags,
            limit,
        } => snapshot::search(&ctx, &path, &contains, &tags, limit),
        Command::Snapshot { path, benchmark } => snapshot::run(&ctx, &path, benchmark),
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
    fn help_subcommand_prints_main_or_command_help() {
        let help = |args: &[&str]| match args::parse_args(args.iter().copied()) {
            ParseOutcome::ExitZero(text) => text,
            _ => panic!("{args:?} is not help"),
        };
        assert!(help(&["fileid", "help"]).contains("Commands:"));
        assert!(help(&["fileid", "help", "scan"]).starts_with("Usage: fileid scan"));
        assert!(help(&["fileid", "help", "models", "download"]).contains("models download"));
        assert!(matches!(
            args::parse_args(["fileid", "help", "nope"]),
            ParseOutcome::ExitUsage(_)
        ));
    }

    #[test]
    fn every_command_help_shows_an_example() {
        for command in [
            "scan",
            "search",
            "snapshot",
            "info",
            "dedupe",
            "restructure",
            "models",
        ] {
            let ParseOutcome::ExitZero(text) = args::parse_args(["fileid", command, "--help"])
            else {
                panic!("{command} --help");
            };
            assert!(text.contains("\nExample"), "{command}: {text}");
        }
    }

    #[test]
    fn a_search_needs_words_or_a_similar_seed() {
        for args in [
            ["fileid", "search"].as_slice(),
            ["fileid", "search", "  "].as_slice(),
        ] {
            let Err(message) = Cli::try_parse_from(args) else {
                panic!("accepted {args:?}");
            };
            assert!(message.contains("<QUERY>"), "{message}");
            assert!(message.contains("fileid search --help"), "{message}");
        }
        assert!(Cli::try_parse_from(["fileid", "search", "--similar", "7"]).is_ok());
    }

    #[test]
    fn a_bad_threshold_names_the_flag_and_the_range() {
        for bad in ["abc", "17", "-1"] {
            let Err(message) =
                Cli::try_parse_from(["fileid", "dedupe", "--similar", "--threshold", bad])
            else {
                panic!("accepted {bad}");
            };
            assert!(
                message.contains(&format!("'{bad}'")) && message.contains("0 to 16"),
                "{message}"
            );
        }
    }

    #[test]
    fn an_argument_that_is_not_unicode_is_a_usage_error() {
        #[cfg(unix)]
        let bad = {
            use std::os::unix::ffi::OsStringExt;
            std::ffi::OsString::from_vec(b"caf\xff".to_vec())
        };
        #[cfg(windows)]
        let bad = {
            use std::os::windows::ffi::OsStringExt;
            std::ffi::OsString::from_wide(&[0x63, 0xD800])
        };
        let outcome = args::parse_os_args(["fileid".into(), "scan".into(), bad]);
        let ParseOutcome::ExitUsage(message) = outcome else {
            panic!("a non-Unicode argument must be a usage error");
        };
        assert!(message.contains("not valid Unicode"), "{message}");
    }

    #[test]
    fn model_download_rejects_all_plus_named_selection() {
        assert!(Cli::try_parse_from(["fileid", "models", "download", "--all", "arcface"]).is_err());
    }
}
