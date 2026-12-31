use std::path::PathBuf;

pub(crate) struct Cli {
    pub global: GlobalArgs,
    pub command: Option<Command>,
}

pub(crate) struct GlobalArgs {
    pub db: Option<PathBuf>,
    pub json: bool,
    pub quiet: bool,
    pub no_color: bool,
}

pub(crate) enum Command {
    Scan {
        path: PathBuf,
        rescan: bool,
        models: bool,
    },
    Search {
        query: Vec<String>,
        similar: Option<String>,
        limit: usize,
    },
    SnapshotSearch {
        path: PathBuf,
        contains: String,
        tags: Vec<String>,
        limit: usize,
    },
    Snapshot {
        path: PathBuf,
        benchmark: bool,
    },
    Info {
        target: String,
    },
    People,
    Dedupe {
        exact: bool,
        similar: bool,
        threshold: Option<u32>,
        apply: bool,
        dry_run: bool,
        delete: bool,
        yes: bool,
    },
    Restructure {
        plan: bool,
        apply: bool,
        dry_run: bool,
        symlinks: bool,
        yes: bool,
        root: Option<PathBuf>,
    },
    Models {
        cmd: ModelsCmd,
    },
}

pub(crate) enum ModelsCmd {
    List,
    Download {
        all: bool,
        dry_run: bool,
        yes: bool,
        names: Vec<String>,
    },
}

pub(crate) enum ParseOutcome {
    Run(Cli),
    ExitZero(String),
    ExitUsage(String),
}

const MAIN_HELP: &str = "\
FileID — on-device AI file organizer (CLI front-end over the Rust engine)

Usage: fileid [OPTIONS] [COMMAND]

Commands:
  scan         Index a directory into the library
  search       Search the library
  snapshot     Export a portable FileID database of file metadata and tags
  info         Show a file's metadata, tags, people, and a text snippet
  people       List person clusters (id, name, face count)
  dedupe       List (or, with `--apply`, remove) duplicate / near-duplicate groups
  restructure  Compute the proposed reorganization, or (with `--apply`) execute it
  models       List or download the engine's AI models (for full-ML `scan --models`)
  help         Print this message or the help of the given command

Options:
      --db <PATH>   Library SQLite path. Overrides environment and platform defaults
      --json        Emit machine-readable JSON instead of human tables
      --quiet       Suppress progress and non-essential output
      --no-color    Disable ANSI color
  -h, --help        Print help
  -V, --version     Print version

Examples:
  fileid scan ~/Pictures              fast index — names + text, no models needed
  fileid search \"invoice 2023\"        keyword-search the library
  fileid models download mobileclip_s2   install the required scan model
  fileid scan ~/Pictures --models     full AI scan — tags · faces · visual search

AI scans need one model (mobileclip_s2); face grouping is opt-in (`fileid models download arcface`, which shows its note first). See `fileid models list`.
Everything runs on-device — no cloud, no telemetry. Run a bare `fileid` for a tour.";

fn subcommand_help(cmd: &str, sub: Option<&str>) -> &'static str {
    match (cmd, sub) {
        ("scan", _) => {
            "Usage: fileid scan [OPTIONS] <PATH>\n\nOptions:\n      --rescan    Reprocess every file, even unchanged ones\n      --models    Run the FULL ML pipeline via the engine (needs installed models)\n  -h, --help      Print help\n\nExamples:\n  fileid scan ~/Documents            fast index: names + plain text, no models\n  fileid scan ~/Pictures --models    full AI scan: tags, faces, visual search"
        }
        ("search", _) => {
            "Usage: fileid search [OPTIONS] [QUERY]...\n\nOptions:\n      --snapshot <FILE>       Search paths in a portable database (case sensitive)\n      --tag <TAG>             Require an exact tag with --snapshot (repeatable)\n      --similar <PATH-OR-ID>  Find files visually/semantically nearest to this file\n      --limit <LIMIT>         Maximum results [default: 50] (1..=10000)\n  -h, --help                  Print help\n\nExamples:\n  fileid search quarterly invoice     words found in names or extracted text\n  fileid search --similar 1234        files that look like file #1234 (needs an AI scan)"
        }
        ("snapshot", _) => {
            "Usage: fileid snapshot <NEW.fidb> [--benchmark]\n\nExport file IDs, paths, sizes, kinds, extensions, failure flags and unique tags.\nThe output contains private paths. Store it in a private local directory.\nExisting files are never replaced. This is a search snapshot, not a full backup.\n--benchmark compares warm exact tag lookups.\n\nExamples:\n  fileid snapshot library.fidb\n  fileid search --snapshot library.fidb --tag landscape"
        }
        ("info", _) => {
            "Usage: fileid info <PATH-OR-ID>\n\nOptions:\n  -h, --help  Print help\n\nExamples:\n  fileid info ~/Documents/invoice.pdf\n  fileid info 1234"
        }
        ("people", _) => {
            "Usage: fileid people\n\nOptions:\n  -h, --help  Print help\n\nPeople come from face grouping during `fileid scan --models` with the opt-in arcface model."
        }
        ("dedupe", _) => {
            "Usage: fileid dedupe [OPTIONS]\n\nOptions:\n      --exact              Group byte-identical files (live SHA-256 verification). Default\n      --similar            Group near-duplicates by perceptual-hash Hamming distance\n      --threshold <N>      Near-dup Hamming threshold with `--similar` (0..=16)\n      --apply              Remove duplicates (keep one per group)\n      --dry-run            Preview what `--apply` would remove; change nothing\n      --delete             Permanently delete instead of trashing\n      --yes                Skip the confirmation prompt\n  -h, --help               Print help\n\nExamples:\n  fileid dedupe                           list byte-identical copies\n  fileid dedupe --similar --threshold 4   near-duplicate images (needs an AI scan)\n  fileid dedupe --apply --dry-run         preview which copies would go to the Trash"
        }
        ("restructure", _) => {
            "Usage: fileid restructure [OPTIONS] [ROOT]\n\nOptions:\n      --plan       Produce the read-only plan (default)\n      --apply      Execute the plan (move files)\n      --dry-run    Preview what `--apply` would move; change nothing\n      --symlinks   Create symlinks to the proposed layout instead of moving originals\n      --yes        Skip the confirmation prompt\n  -h, --help     Print help\n\nExamples:\n  fileid restructure ~/Pictures                    read-only plan for one folder\n  fileid restructure --apply --dry-run ~/Pictures  preview the moves\n  fileid restructure --apply ~/Pictures            move files (undo journal kept)"
        }
        ("models", Some("list")) => {
            "Usage: fileid models list\n\nOptions:\n  -h, --help  Print help\n\nExample:\n  fileid models list"
        }
        ("models", Some("download")) => {
            "Usage: fileid models download [OPTIONS] [NAME]...\n\nOptions:\n      --all      Download the entire commercial-clean default model set\n      --dry-run  Show what WOULD download (repos + total size); fetch nothing\n      --yes      Skip the confirmation prompt\n  -h, --help   Print help\n\nExamples:\n  fileid models download mobileclip_s2 --dry-run   size, license, and source first\n  fileid models download mobileclip_s2             the one model AI scans need"
        }
        ("models", _) => {
            "Usage: fileid models <COMMAND>\n\nCommands:\n  list      List the engine's AI models\n  download  Download + install models into the engine's models dir\n\nOptions:\n  -h, --help  Print help\n\nExamples:\n  fileid models list\n  fileid models download mobileclip_s2"
        }
        _ => MAIN_HELP,
    }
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

fn next_value(
    args: &[String],
    i: &mut usize,
    inline: Option<&str>,
    flag: &str,
) -> Result<String, String> {
    if let Some(v) = inline {
        return Ok(v.to_string());
    }
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("a value is required for '{flag}' but none was supplied"))
}

fn split_flag(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((k, v)) => (k, Some(v)),
        None => (arg, None),
    }
}

/// Filters out global flags cleanly (anywhere in `args` unless past `--`), leaving subcommand args.
fn extract_globals(args: &[String], global: &mut GlobalArgs) -> Result<Vec<String>, String> {
    let mut rest = Vec::new();
    let mut i = 0;
    let mut after_double_dash = false;
    while i < args.len() {
        let a = &args[i];
        if after_double_dash {
            rest.push(a.clone());
            i += 1;
            continue;
        }
        if a == "--" {
            after_double_dash = true;
            rest.push(a.clone());
            i += 1;
            continue;
        }
        let (flag, inline) = if a.starts_with("--") {
            split_flag(a)
        } else {
            (a.as_str(), None)
        };
        match flag {
            "--db" => {
                let v = next_value(args, &mut i, inline, "--db")?;
                global.db = Some(PathBuf::from(v));
            }
            "--json" if inline.is_none() => global.json = true,
            "--quiet" if inline.is_none() => global.quiet = true,
            "--no-color" if inline.is_none() => global.no_color = true,
            _ => rest.push(a.clone()),
        }
        i += 1;
    }
    Ok(rest)
}

/// `std::env::args` panics on an argument that is not valid Unicode; report it as a usage error instead.
pub(crate) fn parse_os_args<I>(iter: I) -> ParseOutcome
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    let mut args = Vec::new();
    for arg in iter {
        match arg.into_string() {
            Ok(arg) => args.push(arg),
            Err(bad) => {
                return ParseOutcome::ExitUsage(format!(
                    "error: argument is not valid Unicode: {}",
                    crate::context::terminal_text(&bad.to_string_lossy())
                ));
            }
        }
    }
    parse_args(args)
}

pub(crate) fn parse_args<I, S>(iter: I) -> ParseOutcome
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let raw: Vec<String> = iter.into_iter().map(Into::into).collect();
    let tail = if raw.len() > 1 { &raw[1..] } else { &[] };
    let mut global = GlobalArgs {
        db: None,
        json: false,
        quiet: false,
        no_color: false,
    };
    let args = match extract_globals(tail, &mut global) {
        Ok(a) => a,
        Err(e) => return ParseOutcome::ExitUsage(format!("error: {e}")),
    };

    if args.is_empty() {
        return ParseOutcome::Run(Cli {
            global,
            command: None,
        });
    }

    let first = args[0].as_str();
    if first == "-V" || first == "--version" {
        return ParseOutcome::ExitZero(format!("fileid {}", env!("CARGO_PKG_VERSION")));
    }
    if first == "-h" || first == "--help" {
        return ParseOutcome::ExitZero(MAIN_HELP.to_string());
    }
    if first.starts_with('-') {
        return ParseOutcome::ExitUsage(format!(
            "error: unexpected argument '{first}' found\n\nUsage: fileid [OPTIONS] [COMMAND]"
        ));
    }

    let sub_args = &args[1..];
    if first == "help" {
        return match sub_args.first().map(String::as_str) {
            None => ParseOutcome::ExitZero(MAIN_HELP.to_string()),
            Some(name) if COMMANDS.contains(&name) => ParseOutcome::ExitZero(
                subcommand_help(name, sub_args.get(1).map(String::as_str)).to_string(),
            ),
            Some(other) => ParseOutcome::ExitUsage(format!(
                "error: unrecognized subcommand '{other}'\n\nUsage: fileid help [COMMAND]"
            )),
        };
    }
    match parse_command(first, sub_args) {
        Ok(Some(cmd)) => ParseOutcome::Run(Cli {
            global,
            command: Some(cmd),
        }),
        Ok(None) => ParseOutcome::ExitZero(
            subcommand_help(first, sub_args.first().map(String::as_str)).to_string(),
        ),
        Err(e) if COMMANDS.contains(&first) => ParseOutcome::ExitUsage(format!(
            "error: {e}\n\nFor more information, try 'fileid {first} --help'."
        )),
        Err(e) => ParseOutcome::ExitUsage(format!("error: {e}")),
    }
}

const COMMANDS: [&str; 8] = [
    "scan",
    "search",
    "snapshot",
    "info",
    "people",
    "dedupe",
    "restructure",
    "models",
];

fn parse_command(name: &str, args: &[String]) -> Result<Option<Command>, String> {
    match name {
        "scan" => parse_scan(args),
        "search" => parse_search(args),
        "snapshot" if has_help(args) => Ok(None),
        "snapshot" => {
            let (args, benchmark) = match args.last().map(String::as_str) {
                Some("--benchmark") => (&args[..args.len() - 1], true),
                _ => (args, false),
            };
            match args {
                [path] if !path.starts_with('-') && path.ends_with(".fidb") => {
                    Ok(Some(Command::Snapshot {
                        path: path.into(),
                        benchmark,
                    }))
                }
                _ => Err("expected <NEW.fidb> [--benchmark]".into()),
            }
        }
        "info" => parse_info(args),
        "people" => parse_people(args),
        "dedupe" => parse_dedupe(args),
        "restructure" => parse_restructure(args),
        "models" => parse_models(args),
        other => Err(format!(
            "unrecognized subcommand '{other}'\n\nUsage: fileid [OPTIONS] [COMMAND]"
        )),
    }
}

fn has_help(args: &[String]) -> bool {
    let mut after = false;
    for a in args {
        if a == "--" {
            after = true;
            continue;
        }
        if !after && (a == "-h" || a == "--help") {
            return true;
        }
    }
    false
}

fn parse_scan(args: &[String]) -> Result<Option<Command>, String> {
    if has_help(args) {
        return Ok(None);
    }
    let mut path: Option<PathBuf> = None;
    let mut rescan = false;
    let mut models = false;
    let mut after_dd = false;
    for a in args {
        if !after_dd && a == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            match a.as_str() {
                "--rescan" => rescan = true,
                "--models" => models = true,
                other => return Err(format!("unexpected argument '{other}' found")),
            }
        } else if path.is_none() {
            path = Some(PathBuf::from(a));
        } else {
            return Err(format!("unexpected argument '{a}' found"));
        }
    }
    let Some(path) = path else {
        return Err("the following required arguments were not provided:\n  <PATH>".to_string());
    };
    Ok(Some(Command::Scan {
        path,
        rescan,
        models,
    }))
}

fn parse_search(args: &[String]) -> Result<Option<Command>, String> {
    if has_help(args) {
        return Ok(None);
    }
    let mut query = Vec::new();
    let mut snapshot = None;
    let mut tags = Vec::new();
    let mut similar: Option<String> = None;
    let mut limit: usize = 50;
    let mut after_dd = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            let (flag, inline) = if a.starts_with("--") {
                split_flag(a)
            } else {
                (a.as_str(), None)
            };
            match flag {
                "--snapshot" => {
                    snapshot = Some(PathBuf::from(next_value(
                        args,
                        &mut i,
                        inline,
                        "--snapshot",
                    )?));
                }
                "--tag" => tags.push(next_value(args, &mut i, inline, "--tag")?),
                "--similar" => {
                    similar = Some(next_value(args, &mut i, inline, "--similar")?);
                }
                "--limit" => {
                    let raw = next_value(args, &mut i, inline, "--limit")?;
                    limit = parse_result_limit(&raw)?;
                }
                other => return Err(format!("unexpected argument '{other}' found")),
            }
        } else {
            query.push(a.clone());
        }
        i += 1;
    }
    if let Some(path) = snapshot {
        if similar.is_some() {
            return Err("--snapshot cannot be combined with --similar".into());
        }
        let contains = query.join(" ");
        if tags.is_empty() && contains.trim().is_empty() {
            return Err("provide a path fragment or --tag with --snapshot".into());
        }
        return Ok(Some(Command::SnapshotSearch {
            path,
            contains,
            tags,
            limit,
        }));
    }
    if !tags.is_empty() {
        return Err("--tag requires --snapshot".into());
    }
    if similar.is_some() && !query.is_empty() {
        return Err(
            "the argument '--similar <PATH-OR-ID>' cannot be used with '[QUERY]...'".to_string(),
        );
    }
    if similar.is_none() && query.iter().all(|word| word.trim().is_empty()) {
        return Err(
            "the following required arguments were not provided:\n  <QUERY>... (or --similar <PATH-OR-ID>)"
                .to_string(),
        );
    }
    Ok(Some(Command::Search {
        query,
        similar,
        limit,
    }))
}

fn parse_info(args: &[String]) -> Result<Option<Command>, String> {
    if has_help(args) {
        return Ok(None);
    }
    let mut target: Option<String> = None;
    let mut after_dd = false;
    for a in args {
        if !after_dd && a == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            return Err(format!("unexpected argument '{a}' found"));
        } else if target.is_none() {
            target = Some(a.clone());
        } else {
            return Err(format!("unexpected argument '{a}' found"));
        }
    }
    let Some(target) = target else {
        return Err(
            "the following required arguments were not provided:\n  <PATH-OR-ID>".to_string(),
        );
    };
    Ok(Some(Command::Info { target }))
}

fn parse_people(args: &[String]) -> Result<Option<Command>, String> {
    if has_help(args) {
        return Ok(None);
    }
    if let Some(first) = args.first() {
        return Err(format!("unexpected argument '{first}' found"));
    }
    Ok(Some(Command::People))
}

fn parse_dedupe(args: &[String]) -> Result<Option<Command>, String> {
    if has_help(args) {
        return Ok(None);
    }
    let mut exact = false;
    let mut similar = false;
    let mut threshold: Option<u32> = None;
    let mut apply = false;
    let mut dry_run = false;
    let mut delete = false;
    let mut yes = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let (flag, inline) = if a.starts_with("--") {
            split_flag(a)
        } else {
            (a.as_str(), None)
        };
        match flag {
            "--exact" if inline.is_none() => exact = true,
            "--similar" if inline.is_none() => similar = true,
            "--threshold" => {
                let raw = next_value(args, &mut i, inline, "--threshold")?;
                let v = raw
                    .parse::<u32>()
                    .ok()
                    .filter(|v| *v <= 16)
                    .ok_or_else(|| {
                        format!(
                            "invalid value '{raw}' for '--threshold <N>': expected a whole number from 0 to 16"
                        )
                    })?;
                threshold = Some(v);
            }
            "--apply" if inline.is_none() => apply = true,
            "--dry-run" if inline.is_none() => dry_run = true,
            "--delete" if inline.is_none() => delete = true,
            "--yes" if inline.is_none() => yes = true,
            other => return Err(format!("unexpected argument '{other}' found")),
        }
        i += 1;
    }
    if threshold.is_some() && !similar {
        return Err("the following required arguments were not provided:\n  --similar".to_string());
    }
    if (dry_run || delete || yes) && !apply {
        return Err("the following required arguments were not provided:\n  --apply".to_string());
    }
    Ok(Some(Command::Dedupe {
        exact,
        similar,
        threshold,
        apply,
        dry_run,
        delete,
        yes,
    }))
}

fn parse_restructure(args: &[String]) -> Result<Option<Command>, String> {
    if has_help(args) {
        return Ok(None);
    }
    let mut plan = false;
    let mut apply = false;
    let mut dry_run = false;
    let mut symlinks = false;
    let mut yes = false;
    let mut root: Option<PathBuf> = None;
    let mut after_dd = false;
    for a in args {
        if !after_dd && a == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            match a.as_str() {
                "--plan" => plan = true,
                "--apply" => apply = true,
                "--dry-run" => dry_run = true,
                "--symlinks" => symlinks = true,
                "--yes" => yes = true,
                other => return Err(format!("unexpected argument '{other}' found")),
            }
        } else if root.is_none() {
            root = Some(PathBuf::from(a));
        } else {
            return Err(format!("unexpected argument '{a}' found"));
        }
    }
    if (dry_run || symlinks || yes) && !apply {
        return Err("the following required arguments were not provided:\n  --apply".to_string());
    }
    Ok(Some(Command::Restructure {
        plan,
        apply,
        dry_run,
        symlinks,
        yes,
        root,
    }))
}

fn parse_models(args: &[String]) -> Result<Option<Command>, String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        return Ok(None);
    }
    match args[0].as_str() {
        "list" => {
            if has_help(&args[1..]) {
                return Ok(None);
            }
            if let Some(extra) = args.get(1) {
                return Err(format!("unexpected argument '{extra}' found"));
            }
            Ok(Some(Command::Models {
                cmd: ModelsCmd::List,
            }))
        }
        "download" => {
            let sub = &args[1..];
            if has_help(sub) {
                return Ok(None);
            }
            let mut all = false;
            let mut dry_run = false;
            let mut yes = false;
            let mut names = Vec::new();
            let mut after_dd = false;
            for a in sub {
                if !after_dd && a == "--" {
                    after_dd = true;
                    continue;
                }
                if !after_dd && a.starts_with('-') {
                    match a.as_str() {
                        "--all" => all = true,
                        "--dry-run" => dry_run = true,
                        "--yes" => yes = true,
                        other => return Err(format!("unexpected argument '{other}' found")),
                    }
                } else {
                    names.push(a.clone());
                }
            }
            if all && !names.is_empty() {
                return Err("the argument '--all' cannot be used with '[NAME]...'".to_string());
            }
            Ok(Some(Command::Models {
                cmd: ModelsCmd::Download {
                    all,
                    dry_run,
                    yes,
                    names,
                },
            }))
        }
        other if other.starts_with('-') => Err(format!("unexpected argument '{other}' found")),
        other => Err(format!("unrecognized subcommand '{other}'")),
    }
}

#[cfg(test)]
impl Cli {
    pub fn try_parse_from<I, S>(iter: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        match parse_args(iter.into_iter().map(|s| s.as_ref().to_string())) {
            ParseOutcome::Run(cli) => Ok(cli),
            ParseOutcome::ExitZero(s) | ParseOutcome::ExitUsage(s) => Err(s),
        }
    }
}
