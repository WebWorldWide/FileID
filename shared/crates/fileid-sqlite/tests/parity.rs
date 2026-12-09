//! The differential battery against rusqlite 0.43.0: the same source, compiled against rusqlite by
//! `shared/bench/sqlite-old/src/bin/old_sqlite_parity.rs`, produced `golden/rusqlite-0.43.0.txt` on macOS.

mod sql {
    pub use fileid_sqlite::*;
}
mod battery;

/// Sections whose results depend on the OS's file permissions, locking and error text, which the macOS golden
/// cannot speak for elsewhere.
#[cfg(not(target_os = "macos"))]
const OS_DEPENDENT: &[&str] = &[
    "open.",
    "corrupt.",
    "truncated.",
    "damaged.",
    "empty_file.",
    "readonly_file.",
    "ro_flags.",
    "busy.",
    "wal.",
    "uri.",
    "path.",
];

/// Options that differ from rusqlite's build on purpose (`build.rs`): features FileID does not compile in, and
/// memory statistics turned off. The golden still has rusqlite's set.
const DROPPED: &[&str] = &[
    "ENABLE_COLUMN_METADATA",
    "ENABLE_DBSTAT_VTAB",
    "ENABLE_FTS3",
    "ENABLE_FTS3_PARENTHESIS",
    "ENABLE_LOAD_EXTENSION",
    "ENABLE_RTREE",
    "SOUNDEX",
    "DEFAULT_MEMSTATUS=0",
];

/// SQLite's compile options include three it derives from the platform rather than from our `-D` flags: the C
/// compiler, whether it has GCC-style atomic builtins (MSVC does not), and the OS mutex implementation. Those are
/// reduced to their names so only the build flags are compared, and the `DROPPED` ones are left out on both sides.
fn platform_neutral(line: &str) -> String {
    if !line.starts_with("compile_options: ") {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('"') {
        out.push_str(&rest[..=open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('"') else {
            out.push_str(after);
            return out;
        };
        let option = &after[..close];
        let neutral = if option.starts_with("COMPILER=") {
            "COMPILER"
        } else if option.starts_with("ATOMIC_INTRINSICS=") {
            "ATOMIC_INTRINSICS"
        } else if option.starts_with("MUTEX_") {
            "MUTEX"
        } else {
            option
        };
        rest = &after[close + 1..];
        if DROPPED.contains(&neutral) {
            out.pop();
            rest = rest.strip_prefix(", ").unwrap_or(rest);
            continue;
        }
        out.push_str(neutral);
        out.push('"');
    }
    out.push_str(rest);
    out
}

fn compared(text: &str) -> String {
    text.lines()
        .filter(|line| {
            #[cfg(not(target_os = "macos"))]
            {
                !OS_DEPENDENT.iter().any(|prefix| line.starts_with(prefix))
            }
            #[cfg(target_os = "macos")]
            {
                let _ = line;
                true
            }
        })
        .map(|line| format!("{}\n", platform_neutral(line)))
        .collect()
}

#[test]
fn matches_rusqlite_golden() {
    let dir = std::env::temp_dir().join(format!("fileid-sqlite-parity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let got = compared(&battery::run(&dir));
    let _ = std::fs::remove_dir_all(&dir);
    let want = compared(include_str!("golden/rusqlite-0.43.0.txt"));
    if got != want {
        let out = std::env::temp_dir().join("fileid-sqlite-parity.txt");
        std::fs::write(&out, &got).unwrap();
        let first = got.lines().zip(want.lines()).find(|(a, b)| a != b);
        panic!(
            "battery output differs from rusqlite (written to {}); first difference: {first:?}",
            out.display()
        );
    }
}
