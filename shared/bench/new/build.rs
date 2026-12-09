//! Copies the `mem` module and the Unix `fill_random` out of the engine's platform.rs, and the UUID, BLAKE3, HNSW
//! wrapper and snapshot sources, into OUT_DIR,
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
    let engine = PathBuf::from("../../../platforms/windows/src/engine/src");
    println!("cargo:rerun-if-changed={}", engine.display());

    let platform = fs::read_to_string(engine.join("platform.rs")).expect("platform.rs");
    let start = platform.find("pub(crate) mod mem {").expect("mem module");
    let body = &platform[start..];
    let end = body.find("\n}\n").expect("end of mem module") + 3;
    fs::write(out.join("mem.rs"), &body[..end]).unwrap();

    let start = platform.find("#[cfg(unix)]\npub(crate) fn fill_random").expect("fill_random");
    let body = &platform[start..];
    let end = body.find("\n}\n").expect("end of fill_random") + 3;
    fs::write(out.join("fill_random.rs"), widen(&body[..end])).unwrap();

    for (source, target) in [
        ("util/uuid.rs", "uuid.rs"),
        ("util/blake3.rs", "blake3.rs"),
        ("util/hex.rs", "hex.rs"),
        ("util/sha256.rs", "sha256.rs"),
        ("util/hnsw_index.rs", "hnsw_index.rs"),
        ("util/vector_math.rs", "vector_math.rs"),
        ("catalog_index_snapshot.rs", "catalog_index_snapshot.rs"),
    ] {
        let text = fs::read_to_string(engine.join(source)).expect(source);
        fs::write(out.join(target), widen(&text)).unwrap();
    }
}
