//! Compiles the bundled SQLite amalgamation. The options are rusqlite 0.43's `bundled` set (libsqlite3-sys 0.40.0)
//! less the features nothing in FileID uses (FTS3/4, R*Tree, dbstat, soundex, column metadata, extension loading),
//! with memory statistics off (`DECISIONS.md` 2026-12-09). The Windows app's `e_sqlite3.dll` is built with the same list
//! (`platforms/windows/src/FileID.Sqlite/FileID.Sqlite.Native.targets`).

fn main() {
    println!("cargo:rerun-if-changed=sqlite3/sqlite3.c");
    println!("cargo:rerun-if-changed=sqlite3/sqlite3.h");
    let target = std::env::var("TARGET").unwrap_or_default();
    let mut cfg = cc::Build::new();
    cfg.file("sqlite3/sqlite3.c")
        .flag("-DSQLITE_CORE")
        .flag("-DSQLITE_DEFAULT_FOREIGN_KEYS=1")
        .flag("-DSQLITE_DEFAULT_MEMSTATUS=0")
        .flag("-DSQLITE_ENABLE_API_ARMOR")
        .flag("-DSQLITE_ENABLE_FTS5")
        .flag("-DSQLITE_ENABLE_JSON1")
        .flag("-DSQLITE_ENABLE_STAT4")
        .flag("-DSQLITE_THREADSAFE=1")
        .flag("-DSQLITE_USE_URI")
        .flag("-DHAVE_USLEEP=1")
        .flag("-DHAVE_ISNAN")
        .flag("-D_POSIX_THREAD_SAFE_FUNCTIONS")
        .warnings(false);
    if !target.contains("windows") {
        cfg.flag("-DHAVE_LOCALTIME_R");
    }
    if target.contains("android") {
        cfg.flag("-DSQLITE_TEMP_STORE=3");
    }
    let crt_static = std::env::var("CARGO_CFG_TARGET_FEATURE").is_ok_and(|v| v.split(',').any(|f| f == "crt-static"));
    if crt_static && target.contains("msvc") {
        cfg.static_crt(true);
    }
    cfg.compile("sqlite3");
    println!(
        "cargo:lib_dir={}",
        std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")
    );
}
