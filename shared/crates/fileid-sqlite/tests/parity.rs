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

fn compared(text: &str) -> String {
    #[cfg(not(target_os = "macos"))]
    {
        text.lines()
            .filter(|line| !OS_DEPENDENT.iter().any(|prefix| line.starts_with(prefix)))
            .map(|line| format!("{line}\n"))
            .collect()
    }
    #[cfg(target_os = "macos")]
    {
        text.to_owned()
    }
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
