//! Records the fileid-sqlite parity golden from rusqlite: runs the shared battery and prints its output.
//! usage: old_sqlite_parity <empty scratch dir>  >  shared/crates/fileid-sqlite/tests/golden/rusqlite-0.43.0.txt
mod sql {
    pub use rusqlite::*;
}

#[path = "../../../../crates/fileid-sqlite/tests/battery/mod.rs"]
mod battery;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("usage: old_sqlite_parity <empty dir>"));
    std::fs::create_dir_all(&dir).unwrap();
    print!("{}", battery::run(&dir));
}
