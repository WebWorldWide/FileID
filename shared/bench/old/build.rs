//! Copies the frozen agent/modernize HNSW wrapper and snapshot sources into OUT_DIR,
//! widening `pub(crate)`/`pub(super)` to `pub` so the benchmark binaries can call them. Nothing else is changed.
use std::{env, fs, path::PathBuf};

fn widen(text: &str) -> String {
    text.lines()
        .filter(|line| !line.starts_with("//!"))
        .map(|line| line.replace("pub(crate)", "pub").replace("pub(super)", "pub"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=src/frozen");
    for name in ["hnsw_index.rs", "vector_math.rs", "catalog_index_snapshot.rs"] {
        let text = fs::read_to_string(PathBuf::from("src/frozen").join(name)).expect(name);
        fs::write(out.join(name), widen(&text)).unwrap();
    }
}
