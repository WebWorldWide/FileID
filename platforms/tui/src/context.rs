//! Library path resolution and a hand-rolled argv parser, so the TUI adds no CLI-parsing dependency.

use std::path::PathBuf;

use fileid_engine::util::error::{Context as _, Result};

/// Resolved run context threaded into the app.
pub struct Ctx {
    /// Absolute path to the library SQLite file the TUI reads.
    pub db: PathBuf,
    /// Scratch mode only: the data home handed to the spawned engine as `XDG_DATA_HOME` / `%LOCALAPPDATA%`, so a scan writes the library the TUI reads. `None` for an explicit library, which reaches the engine via `FILEID_DB`.
    pub engine_data_home: Option<PathBuf>,
}

impl Ctx {
    /// Resolve the library: `--db`, `$FILEID_DB`, `$CFFIXED_USER_HOME/fileid.sqlite`, else a persistent scratch library, so the TUI never opens the desktop app's library. Only the scratch arm sets `engine_data_home`.
    pub fn resolve(db_flag: Option<PathBuf>) -> Result<Self> {
        let t = resolve_target(
            db_flag,
            std::env::var("FILEID_DB").ok(),
            std::env::var("CFFIXED_USER_HOME").ok(),
            default_scratch_home,
        )?;
        Ok(Self {
            db: t.db,
            engine_data_home: t.engine_data_home,
        })
    }

    /// True when running against the default scratch library (no explicit `--db`
    /// / env). Drives the friendly empty-screen + Settings copy.
    pub fn scratch(&self) -> bool {
        self.engine_data_home.is_some()
    }

    /// Collapse `$HOME` to `~` for compact display in the Settings/status line.
    pub fn db_label(&self) -> String {
        collapse_home(&self.db.to_string_lossy())
    }
}

/// Resolution outcome: the library path the TUI reads, plus (scratch mode only)
/// the data-dir base to hand the spawned engine so scans land in that same file.
struct Target {
    db: PathBuf,
    engine_data_home: Option<PathBuf>,
}

/// Pure precedence resolver (env + scratch base injected) so it can be
/// unit-tested without touching the process environment.
fn resolve_target(
    db_flag: Option<PathBuf>,
    fileid_db: Option<String>,
    cffixed_home: Option<String>,
    scratch_home: impl FnOnce() -> Result<PathBuf>,
) -> Result<Target> {
    if let Some(p) = db_flag {
        return Ok(Target {
            db: p,
            engine_data_home: None,
        });
    }
    if let Some(s) = fileid_db
        && !s.is_empty()
    {
        return Ok(Target {
            db: PathBuf::from(s),
            engine_data_home: None,
        });
    }
    if let Some(home) = cffixed_home
        && !home.is_empty()
    {
        return Ok(Target {
            db: PathBuf::from(home).join("fileid.sqlite"),
            engine_data_home: None,
        });
    }
    // No explicit library → SCRATCH. The engine appends `FileID/` to whatever
    // we hand it as its data home, so the scratch library is at
    // `<base>/FileID/fileid.sqlite`; pointing the engine at the same `<base>`
    // makes a scan write exactly the file the TUI reads.
    let base = scratch_home().context("resolving scratch library location")?;
    let db = base.join("FileID").join("fileid.sqlite");
    Ok(Target {
        db,
        engine_data_home: Some(base),
    })
}

/// Scratch data-dir base when no `--db`/env is given: a sibling of the desktop FileID dir so the two libraries never collide. Falls back to a temp dir when the platform data dir is unresolvable.
fn default_scratch_home() -> Result<PathBuf> {
    if let Ok(root) = fileid_engine::paths::root() {
        if let Some(parent) = root.parent() {
            return Ok(parent.join("FileID-TUI-Scratch"));
        }
        return Ok(root.join("tui-scratch"));
    }
    Ok(std::env::temp_dir().join("FileID-TUI-Scratch"))
}

/// Replace a leading `$HOME` / `%USERPROFILE%` with `~`.
pub fn collapse_home(p: &str) -> String {
    for name in ["HOME", "USERPROFILE"] {
        if let Some(home) = std::env::var_os(name).filter(|value| !value.is_empty()) {
            let home = home.to_string_lossy();
            if let Some(rest) = p.strip_prefix(home.as_ref()) {
                // Collapse only at a path boundary: `/home/alice` must not turn `/home/alice2` into `~2`.
                if rest.is_empty() || rest.starts_with(['/', '\\']) {
                    return format!("~{rest}");
                }
            }
        }
    }
    p.to_string()
}

pub fn terminal_text(s: &str) -> String {
    s.chars()
        .map(|ch| {
            if matches!(ch, '\n' | '\r' | '\t') {
                ' '
            } else if ch.is_control() {
                '\u{fffd}'
            } else {
                ch
            }
        })
        .collect()
}

/// What `parse_args` decided the process should do.
pub enum Invocation {
    /// Launch the TUI against this optional `--db` override.
    Run { db: Option<PathBuf> },
    /// Print help/version text and exit 0.
    Print(String),
    /// Bad usage; print to stderr and exit 2.
    Error(String),
}

/// [`parse_args`] over raw OS arguments: one that is not valid Unicode is a usage error, not the
/// panic `std::env::args` raises.
pub fn parse_os_args<I: IntoIterator<Item = std::ffi::OsString>>(args: I) -> Invocation {
    let mut checked = Vec::new();
    for arg in args {
        match arg.into_string() {
            Ok(arg) => checked.push(arg),
            Err(bad) => {
                return Invocation::Error(format!(
                    "argument is not valid Unicode: {}",
                    bad.to_string_lossy()
                ));
            }
        }
    }
    parse_args(checked)
}

/// Parse `argv[1..]`. Supports `--db <path>` / `--db=<path>`, `-h`/`--help`,
/// `-V`/`--version`. Anything else is an error.
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Invocation {
    let mut db: Option<PathBuf> = None;
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => return Invocation::Print(help_text()),
            "-V" | "--version" => {
                return Invocation::Print(format!("fileid-tui {}", env!("CARGO_PKG_VERSION")));
            }
            "--db" => match it.next() {
                Some(v) if v.is_empty() => {
                    return Invocation::Error("--db requires a non-empty PATH".into());
                }
                Some(_) if db.is_some() => {
                    return Invocation::Error("--db may only be specified once".into());
                }
                Some(v) => db = Some(PathBuf::from(v)),
                None => return Invocation::Error("--db requires a PATH argument".into()),
            },
            other if other.starts_with("--db=") => {
                let value = &other["--db=".len()..];
                if value.is_empty() {
                    return Invocation::Error("--db requires a non-empty PATH".into());
                }
                if db.is_some() {
                    return Invocation::Error("--db may only be specified once".into());
                }
                db = Some(PathBuf::from(value));
            }
            other => {
                return Invocation::Error(format!("unexpected argument: {other}"));
            }
        }
    }
    Invocation::Run { db }
}

fn help_text() -> String {
    format!(
        "fileid-tui {ver} — FileID terminal UI over the shared Rust engine\n\
         \n\
         USAGE:\n    fileid-tui [--db <PATH>]\n\
         \n\
         By default the TUI opens an empty scratch library; press s to scan a\n\
         folder and its files accumulate there. Pass --db to open an existing\n\
         library instead (e.g. your desktop app's).\n\
         \n\
         OPTIONS:\n    \
         --db <PATH>    Open a specific library (SQLite path) instead of the\n                   \
         empty scratch default. Also honors $FILEID_DB /\n                   \
         $CFFIXED_USER_HOME.\n    \
         -h, --help     Print this help.\n    \
         -V, --version  Print version.\n\
         \n\
         KEYS (in-app):\n    \
         Tab / Shift-Tab   switch tab        1-6   jump to tab\n    \
         Up/Down or j/k    move selection    PgUp/PgDn  move ten rows\n    \
         Home/End or g/G   first/last row    s     scan a folder (engine)\n    \
         /                 search (Library)  r     reload from DB\n    \
         ?                 toggle help       q     quit\n    \
         D                 download the scan/search AI models from huggingface.co\n    \
         Ctrl-C            quit from anywhere\n",
        ver = env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_flag_wins() {
        let got = resolve_target(
            Some(PathBuf::from("/tmp/explicit.sqlite")),
            Some("/env/fileid.sqlite".into()),
            Some("/sandbox".into()),
            || Ok(PathBuf::from("/scratch")),
        )
        .unwrap();
        assert_eq!(got.db, PathBuf::from("/tmp/explicit.sqlite"));
        assert_eq!(got.engine_data_home, None, "explicit --db is not scratch");
    }

    #[test]
    fn fileid_db_env_beats_cffixed_and_scratch() {
        let got = resolve_target(
            None,
            Some("/env/fileid.sqlite".into()),
            Some("/sandbox".into()),
            || Ok(PathBuf::from("/scratch")),
        )
        .unwrap();
        assert_eq!(got.db, PathBuf::from("/env/fileid.sqlite"));
        assert_eq!(got.engine_data_home, None);
    }

    #[test]
    fn cffixed_home_joins_fileid_sqlite() {
        let got = resolve_target(None, None, Some("/sandbox/home".into()), || {
            Ok(PathBuf::from("/scratch"))
        })
        .unwrap();
        assert_eq!(got.db, PathBuf::from("/sandbox/home/fileid.sqlite"));
        assert_eq!(got.engine_data_home, None);
    }

    #[test]
    fn empty_env_overrides_fall_through_to_scratch() {
        let got = resolve_target(None, Some(String::new()), Some(String::new()), || {
            Ok(PathBuf::from("/scratch"))
        })
        .unwrap();
        assert_eq!(got.db, PathBuf::from("/scratch/FileID/fileid.sqlite"));
        assert_eq!(got.engine_data_home, Some(PathBuf::from("/scratch")));
    }

    /// With no `--db`/env, the default is a scratch library (the TUI
    /// opens EMPTY), and the engine is pointed at the same base so a scan writes
    /// the exact file the TUI reads: `<base>/FileID/fileid.sqlite`.
    #[test]
    fn defaults_to_empty_scratch_not_the_app_library() {
        let got = resolve_target(None, None, None, || Ok(PathBuf::from("/scratch"))).unwrap();
        assert_eq!(got.db, PathBuf::from("/scratch/FileID/fileid.sqlite"));
        assert_eq!(got.engine_data_home, Some(PathBuf::from("/scratch")));
    }

    #[test]
    fn parse_db_long_and_eq_forms() {
        match parse_args(["--db".to_string(), "/a/b.sqlite".to_string()]) {
            Invocation::Run { db } => assert_eq!(db, Some(PathBuf::from("/a/b.sqlite"))),
            _ => panic!("expected Run"),
        }
        match parse_args(["--db=/c/d.sqlite".to_string()]) {
            Invocation::Run { db } => assert_eq!(db, Some(PathBuf::from("/c/d.sqlite"))),
            _ => panic!("expected Run"),
        }
    }

    #[test]
    fn a_non_unicode_argument_is_a_usage_error() {
        #[cfg(unix)]
        let bad = {
            use std::os::unix::ffi::OsStringExt;
            std::ffi::OsString::from_vec(b"/tmp/caf\xff.sqlite".to_vec())
        };
        #[cfg(windows)]
        let bad = {
            use std::os::windows::ffi::OsStringExt;
            std::ffi::OsString::from_wide(&[0x43, 0x3A, 0xD800])
        };
        let Invocation::Error(message) = parse_os_args(["--db".into(), bad]) else {
            panic!("expected a usage error");
        };
        assert!(message.contains("not valid Unicode"), "{message}");
        assert!(matches!(
            parse_os_args(["--db".into(), "/a.sqlite".into()]),
            Invocation::Run { .. }
        ));
    }

    #[test]
    fn parse_help_and_unknown() {
        assert!(matches!(
            parse_args(["--help".to_string()]),
            Invocation::Print(_)
        ));
        assert!(matches!(
            parse_args(["--bogus".to_string()]),
            Invocation::Error(_)
        ));
        assert!(matches!(
            parse_args(["--db".to_string()]),
            Invocation::Error(_)
        ));
        assert!(matches!(
            parse_args(["--db=".to_string()]),
            Invocation::Error(_)
        ));
        assert!(matches!(
            parse_args(["--db=/a.sqlite".to_string(), "--db=/b.sqlite".to_string()]),
            Invocation::Error(_)
        ));
        let Invocation::Error(message) = parse_args(["--bad\x1b[2J".to_string()]) else {
            panic!("expected Error");
        };
        assert_eq!(terminal_text(&message), "unexpected argument: --bad�[2J");
    }
}
