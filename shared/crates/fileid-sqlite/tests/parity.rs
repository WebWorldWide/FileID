//! The differential battery against rusqlite 0.43.0: the same source, compiled against rusqlite by
//! `shared/bench/old/src/bin/old_sqlite_parity.rs`, produced `golden/rusqlite-0.43.0.txt`.

mod sql {
    pub use fileid_sqlite::*;
}
mod battery;

#[test]
fn matches_rusqlite_golden() {
    let dir = std::env::temp_dir().join(format!("fileid-sqlite-parity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let got = battery::run(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    let want = include_str!("golden/rusqlite-0.43.0.txt");
    if got != want {
        let out = std::env::temp_dir().join("fileid-sqlite-parity.txt");
        std::fs::write(&out, &got).unwrap();
        let first = got.lines().zip(want.lines()).position(|(a, b)| a != b);
        panic!(
            "battery output differs from rusqlite (written to {}); first differing line: {first:?}",
            out.display()
        );
    }
}
