//! Model-free, isolated end-to-end smoke test.
//!
//! Builds a tiny text corpus in a tempdir, points the CLI at an ISOLATED
//! SQLite library (via `--db`, so it never touches the real
//! ~/.local/share/FileID or %LOCALAPPDATA%), then exercises
//! scan → search → info entirely with FTS (no ML models). Must run green on
//! any host with the engine's bundled SQLite (FTS5).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_fileid")
}

fn unique_dir(tag: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    p.push(format!("fileid-cli-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn shared_state() -> &'static std::path::Path {
    static STATE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    STATE.get_or_init(|| unique_dir("state"))
}

/// App state (the undo journal, plans, logs) lives beside each test's own library, so tests that
/// apply a restructure in parallel never see each other's journal.
fn state_for(args: &[&str]) -> PathBuf {
    args.windows(2)
        .find(|pair| pair[0] == "--db")
        .and_then(|pair| Path::new(pair[1]).parent())
        .map(|dir| dir.join("state"))
        .unwrap_or_else(|| shared_state().to_path_buf())
}

fn command(args: &[&str]) -> Command {
    let state = state_for(args);
    std::fs::create_dir_all(&state).unwrap();
    let mut cmd = Command::new(bin());
    cmd.env("XDG_DATA_HOME", &state)
        .env("LOCALAPPDATA", &state)
        .args(args);
    cmd
}

fn run(args: &[&str]) -> Output {
    command(args).output().expect("spawn fileid binary")
}

fn run_env(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = command(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn fileid binary")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn json(out: &Output) -> fileid_json::Value {
    fileid_json::from_str(&stdout(out)).expect("parse json stdout")
}

#[test]
fn models_download_without_a_selection_is_a_failure() {
    let out = run(&["--json", "models", "download"]);
    assert!(!out.status.success());
    assert!(
        out.stdout.is_empty(),
        "failure must not emit a success payload"
    );
    let error: fileid_json::Value = fileid_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["level"], "error");
    assert!(
        error["message"]
            .as_str()
            .is_some_and(|message| message.contains("no models selected"))
    );
}

#[test]
fn duplicate_model_names_are_planned_once() {
    let models = unique_dir("duplicate-model-selection").join("Models");
    let out = command(&[
        "--json",
        "models",
        "download",
        "arcface",
        "arcface",
        "--dry-run",
    ])
    .env("FILEID_MODELS_DIR", &models)
    .output()
    .expect("spawn duplicate model dry-run");
    assert!(out.status.success());
    let body = json(&out);
    assert_eq!(body["models"].as_array().map(Vec::len), Some(1));
}

#[test]
fn restricted_model_json_mode_is_single_result_and_noninteractive() {
    let models = unique_dir("restricted-json").join("Models");
    let out = command(&["--json", "models", "download", "gemma_3_4b", "--yes"])
        .env("FILEID_MODELS_DIR", &models)
        .output()
        .expect("spawn restricted model command");

    assert!(!out.status.success());
    let value = json(&out);
    assert_eq!(value["error"], "license_acceptance_required");
    assert_eq!(value["policy"], "Gemma");
    assert!(
        !models
            .parent()
            .unwrap()
            .join("model-licenses.json")
            .exists()
    );
    let _ = std::fs::remove_dir_all(models.parent().unwrap());
}

#[test]
fn scan_then_search_then_info_model_free() {
    let corpus = unique_dir("corpus");
    let dbdir = unique_dir("db");
    let db = dbdir.join("lib.sqlite");
    let db_s = db.to_str().unwrap();

    std::fs::write(
        corpus.join("alpha.txt"),
        "the quick brown fox aardvark jumps over",
    )
    .unwrap();
    std::fs::write(
        corpus.join("notes.md"),
        "# Notes\nquarterly revenue report here\n",
    )
    .unwrap();
    std::fs::write(corpus.join("hello.txt"), "hello world greetings everyone").unwrap();

    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "scan",
        corpus.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "scan failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(db.exists(), "scan did not create the library db");
    let v: fileid_json::Value = fileid_json::from_str(&stdout(&out)).expect("scan json");
    assert_eq!(
        v["discovered"].as_u64(),
        Some(3),
        "expected 3 files discovered"
    );
    assert_eq!(v["indexed"].as_u64(), Some(3), "expected 3 files indexed");
    assert_eq!(
        v["skipped"].as_u64(),
        Some(0),
        "first scan should skip nothing"
    );
    assert!(
        v["textIndexed"].as_u64().unwrap_or(0) >= 2,
        "expected text-indexed files"
    );

    let out = run(&["--db", db_s, "--json", "scan", corpus.to_str().unwrap()]);
    assert!(out.status.success());
    let v: fileid_json::Value = fileid_json::from_str(&stdout(&out)).expect("rescan json");
    assert_eq!(v["discovered"].as_u64(), Some(3));
    assert_eq!(
        v["skipped"].as_u64(),
        Some(3),
        "expected 3 files skipped on re-scan"
    );
    assert_eq!(
        v["indexed"].as_u64(),
        Some(0),
        "re-scan should index nothing"
    );

    let out = run(&["--db", db_s, "--json", "search", "aardvark"]);
    assert!(out.status.success());
    let v: fileid_json::Value = fileid_json::from_str(&stdout(&out)).expect("search json");
    assert!(
        v["count"].as_u64().unwrap_or(0) >= 1,
        "search returned no results"
    );
    let hit_alpha = v["results"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| ends_with(r["path"].as_str().unwrap_or(""), "alpha.txt"));
    assert!(hit_alpha, "search for 'aardvark' did not return alpha.txt");

    let out = run(&["--db", db_s, "--json", "search", "revenue"]);
    let v: fileid_json::Value = fileid_json::from_str(&stdout(&out)).unwrap();
    assert!(
        v["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| ends_with(r["path"].as_str().unwrap_or(""), "notes.md")),
        "search for 'revenue' did not return notes.md"
    );

    let out = run(&["--db", db_s, "--json", "search", "zzzznotpresent"]);
    assert!(out.status.success());
    let v: fileid_json::Value = fileid_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(v["count"].as_u64(), Some(0), "miss should return 0 results");

    let alpha = corpus.join("alpha.txt");
    let out = run(&["--db", db_s, "--json", "info", alpha.to_str().unwrap()]);
    assert!(out.status.success());
    let v: fileid_json::Value = fileid_json::from_str(&stdout(&out)).expect("info json");
    assert!(ends_with(v["path"].as_str().unwrap_or(""), "alpha.txt"));
    assert_eq!(v["hasText"].as_bool(), Some(true));
    assert!(v["sizeBytes"].as_i64().unwrap_or(0) > 0);
    let id = v["id"].as_i64().expect("info id");

    let out = run(&["--db", db_s, "--json", "info", &id.to_string()]);
    assert!(out.status.success());
    let v: fileid_json::Value = fileid_json::from_str(&stdout(&out)).unwrap();
    assert!(ends_with(v["path"].as_str().unwrap_or(""), "alpha.txt"));

    {
        let conn = fileid_sqlite::Connection::open(&db).unwrap();
        conn.execute(
            "UPDATE files SET scanned_at = 999999999999.0 WHERE id = ?1",
            [id],
        )
        .unwrap();
    }
    std::fs::write(&alpha, "   ").unwrap();
    let out = run(&["--db", db_s, "--json", "scan", corpus.to_str().unwrap()]);
    assert!(out.status.success(), "replacement rescan failed");
    let scan = json(&out);
    assert_eq!(scan["indexed"].as_u64(), Some(1));
    {
        let conn = fileid_sqlite::Connection::open(&db).unwrap();
        let (has_text, docs): (i64, i64) = conn
            .query_row(
                "SELECT has_text, (SELECT COUNT(*) FROM doc_text WHERE file_id = files.id) \
                 FROM files WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            has_text, 0,
            "authoritative plaintext rescan must clear has_text"
        );
        assert_eq!(
            docs, 0,
            "authoritative plaintext rescan must clear doc_text"
        );
    }

    let out = run(&["--db", db_s, "--json", "restructure", "--plan"]);
    assert!(out.status.success(), "restructure --plan failed");
    let v: fileid_json::Value = fileid_json::from_str(&stdout(&out)).expect("plan json");
    assert_eq!(v["fileCount"].as_u64(), Some(3));
    assert!(v["moveCount"].as_u64().unwrap_or(0) >= 1);

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

fn ends_with(path: &str, name: &str) -> bool {
    Path::new(path)
        .file_name()
        .map(|n| n == name)
        .unwrap_or(false)
}

/// `fileid models list` + `models download --all --dry-run` need NO network and
/// must report the pinned commercial-clean set + installed state + sizes without
/// fetching anything. Fully isolated via `FILEID_MODELS_DIR` → an empty temp dir
/// (so nothing is "installed" and the real models dir is never touched).
#[test]
fn models_list_and_dry_run_need_no_network() {
    let models = unique_dir("models");
    let md = models.to_str().unwrap();

    let out = run_env(
        &["--no-color", "--json", "models", "list"],
        &[("FILEID_MODELS_DIR", md)],
    );
    assert!(
        out.status.success(),
        "models list failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = json(&out);
    let arr = v["models"].as_array().expect("models array");
    assert!(
        arr.len() >= 6,
        "expected the engine model set, got {}",
        arr.len()
    );

    let names: Vec<&str> = arr.iter().filter_map(|m| m["name"].as_str()).collect();
    assert!(
        names.contains(&"arcface"),
        "arcface must be listed: {names:?}"
    );
    assert!(
        names.contains(&"mobileclip_s2"),
        "mobileclip_s2 must be listed: {names:?}"
    );
    assert!(
        arr.iter().all(|m| m["installed"].as_bool() == Some(false)),
        "an empty models dir must report nothing installed"
    );

    // The scan-gate models are flagged required, sized, pinned to their HF repo.
    let arcface = arr
        .iter()
        .find(|m| m["name"] == "arcface")
        .expect("arcface entry");
    assert_eq!(
        arcface["required"].as_bool(),
        Some(false),
        "face grouping is opt-in, not a scan-gate model"
    );
    assert!(
        arcface["sizeBytes"].as_u64().unwrap_or(0) > 0,
        "arcface must carry a size"
    );
    assert!(
        arcface["repo"].as_str().unwrap_or("").contains("opencv"),
        "arcface repo should be the opencv HF mirror: {:?}",
        arcface["repo"]
    );
    // Every artifact carries a SHA256 pin + an HF URL (privacy posture).
    for f in arcface["files"].as_array().expect("arcface files") {
        assert_eq!(
            f["sha256"].as_str().map(|s| s.len()),
            Some(64),
            "each file is sha256-pinned"
        );
        assert!(
            f["url"]
                .as_str()
                .unwrap_or("")
                .starts_with("https://huggingface.co/"),
            "model URLs must be on huggingface.co"
        );
    }

    let out = run_env(
        &[
            "--no-color",
            "--json",
            "models",
            "download",
            "--all",
            "--dry-run",
        ],
        &[("FILEID_MODELS_DIR", md)],
    );
    assert!(
        out.status.success(),
        "dry-run failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = json(&out);
    assert_eq!(
        v["dryRun"].as_bool(),
        Some(true),
        "dry-run must self-identify"
    );
    assert!(
        v["totalBytes"].as_u64().unwrap_or(0) > 0,
        "dry-run must total the pending bytes"
    );
    assert!(
        v["models"]
            .as_array()
            .map(|a| !a.is_empty())
            .unwrap_or(false),
        "dry-run must enumerate the models"
    );

    // No network + no writes: the dry-run created neither sentinels nor weights.
    assert!(
        !models.join(".sentinels").exists(),
        "dry-run must not write install sentinels"
    );

    let out = run_env(
        &["--no-color", "models", "download", "definitely-not-a-model"],
        &[("FILEID_MODELS_DIR", md)],
    );
    assert!(!out.status.success(), "an unknown model name must error");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("unknown model"),
        "error should name the unknown model"
    );

    let _ = std::fs::remove_dir_all(&models);
}

/// `models download --all --json`, run non-interactively without `--yes`, trips
/// the large-set confirmation gate — `confirm` returns false on a piped stdin, so
/// nothing downloads. The abort must still honor `--json`: a machine caller doing
/// `json.loads(stdout)` gets a JSON object (`aborted: true`), never the bare human
/// "Aborted." line. No network; fully isolated via an empty `FILEID_MODELS_DIR`.
#[test]
fn models_download_json_abort_emits_json_not_human_text() {
    let models = unique_dir("models-abort");
    let md = models.to_str().unwrap();

    let out = run_env(
        &["--no-color", "--json", "models", "download", "--all"],
        &[("FILEID_MODELS_DIR", md)],
    );

    // A non-interactive large-set abort is a clean exit (exit 0).
    assert!(
        out.status.success(),
        "non-interactive --all abort must exit 0: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Under --json, stdout must be a JSON object, never the human "Aborted." line.
    let v = json(&out);
    assert_eq!(
        v["command"].as_str(),
        Some("models"),
        "json must carry the command tag"
    );
    assert_eq!(
        v["action"].as_str(),
        Some("download"),
        "json must carry the action tag"
    );
    assert_eq!(
        v["aborted"].as_bool(),
        Some(true),
        "the abort must self-identify in json"
    );
    assert!(
        v["installed"]
            .as_array()
            .map(|a| a.is_empty())
            .unwrap_or(false),
        "an aborted download installs nothing"
    );
    assert!(
        !stdout(&out).contains("Aborted. (nothing downloaded)"),
        "the human abort line must not leak onto --json stdout"
    );

    // Nothing was fetched: no install sentinels written into the isolated dir.
    assert!(
        !models.join(".sentinels").exists(),
        "an aborted download must not write sentinels"
    );

    let _ = std::fs::remove_dir_all(&models);
}

/// Covers the follow-on surfaces WITHOUT any ML models, fully isolated:
/// `search --similar <file>` with no embeddings; `dedupe --apply --dry-run`
/// (the no-signal message and a seeded group); `restructure --apply --dry-run`
/// plus a SAFE non-interactive abort; and `scan --models` messaging when models
/// aren't installed. Every assertion verifies nothing on disk or in the DB was
/// mutated.
#[test]
fn apply_dryrun_models_and_similar_model_free() {
    let corpus = unique_dir("corpus2");
    let dbdir = unique_dir("db2");
    let db = dbdir.join("lib.sqlite");
    let db_s = db.to_str().unwrap();

    // A byte-identical pair (exact-duplicate group) + a unique file.
    std::fs::write(
        corpus.join("dup1.txt"),
        "identical duplicate body for dedupe",
    )
    .unwrap();
    std::fs::write(
        corpus.join("dup2.txt"),
        "identical duplicate body for dedupe",
    )
    .unwrap();
    std::fs::write(corpus.join("solo.md"), "# Solo\nunique content here\n").unwrap();

    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "scan",
        corpus.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "scan failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let dup1 = corpus.join("dup1.txt");
    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "search",
        "--similar",
        dup1.to_str().unwrap(),
    ]);
    assert!(
        !out.status.success(),
        "search --similar must fail when the library has no embeddings"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("no CLIP embeddings in this library"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        json(&out)["error"].as_str(),
        Some("no_embeddings"),
        "model-free library has no CLIP embeddings"
    );

    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "dedupe",
        "--apply",
        "--dry-run",
    ]);
    assert!(out.status.success());
    let v = json(&out);
    assert_eq!(v["available"].as_bool(), Some(true));
    assert_eq!(
        v["removeCount"].as_u64(),
        Some(1),
        "the byte-identical pair is found on a model-free library"
    );

    // Seed identical content hashes on the pair (simulating a full engine scan).
    seed_content_hash(&db, "dup1.txt", "dup2.txt");

    let out = run(&["--db", db_s, "--no-color", "--json", "dedupe", "--exact"]);
    assert!(out.status.success());
    assert_eq!(
        json(&out)["groups"]["exact"]["count"].as_u64(),
        Some(1),
        "expected one exact-duplicate group"
    );

    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "dedupe",
        "--apply",
        "--dry-run",
    ]);
    assert!(out.status.success());
    let v = json(&out);
    assert_eq!(v["dryRun"].as_bool(), Some(true));
    assert_eq!(
        v["removeCount"].as_u64(),
        Some(1),
        "keep one, remove the other"
    );
    assert!(
        corpus.join("dup1.txt").exists() && corpus.join("dup2.txt").exists(),
        "dry-run must not delete files"
    );
    assert_eq!(file_count(&db), 3, "dry-run must not drop DB rows");

    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "restructure",
        "--apply",
        "--dry-run",
    ]);
    assert!(
        out.status.success(),
        "restructure --apply --dry-run failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = json(&out);
    assert_eq!(v["mode"].as_str(), Some("apply"));
    assert_eq!(v["dryRun"].as_bool(), Some(true));
    assert!(
        v["moveCount"].as_u64().unwrap_or(0) >= 1,
        "expected at least one proposed move"
    );
    assert!(
        corpus.join("solo.md").exists() && corpus.join("dup1.txt").exists(),
        "dry-run must not move files"
    );

    let out = run(&["--db", db_s, "--no-color", "restructure", "--apply"]);
    assert!(out.status.success());
    assert!(
        stdout(&out).contains("Aborted"),
        "non-interactive apply without --yes must abort"
    );
    assert!(
        corpus.join("solo.md").exists(),
        "an aborted apply must not move files"
    );

    let state = unique_dir("state"); // empty FileID data root → no model sentinels
    let out = run_env(
        &[
            "--db",
            db_s,
            "--no-color",
            "--json",
            "scan",
            "--models",
            corpus.to_str().unwrap(),
        ],
        &[
            ("XDG_DATA_HOME", state.to_str().unwrap()),
            ("LOCALAPPDATA", state.to_str().unwrap()),
        ],
    );
    // "did not scan" → non-zero exit (so `scan --models && next` can't proceed),
    // but the actionable JSON payload is still on stdout.
    assert!(
        !out.status.success(),
        "scan --models without models must exit non-zero so callers don't chain past it"
    );
    let v = json(&out);
    assert_eq!(v["error"].as_str(), Some("models_not_installed"));
    let missing: Vec<String> = v["missing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["kind"].as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        missing.iter().any(|k| k == "mobileclip_s2"),
        "report mobileclip_s2 missing"
    );
    assert!(
        missing.iter().all(|k| k != "arcface"),
        "face grouping is opt-in, so it is never reported as a missing scan model"
    );
    assert_eq!(
        file_count(&db),
        3,
        "scan --models must not write when models are missing"
    );

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
    let _ = std::fs::remove_dir_all(&state);
}

/// Regression: a REAL `restructure --apply --json --yes` must print a single JSON object and nothing else. `json()` parses all of stdout, so any leaked human preview line panics.
#[test]
fn restructure_apply_json_real_emits_pure_json() {
    let corpus = unique_dir("corpus-rapj");
    let dbdir = unique_dir("db-rapj");
    let db = dbdir.join("lib.sqlite");
    let db_s = db.to_str().unwrap();

    // Plain text/markdown the model-free cascade relocates into category
    // subfolders, so the plan yields ≥1 move (the bug needs a non-empty plan).
    std::fs::write(
        corpus.join("report.md"),
        "# Q3\nquarterly revenue figures\n",
    )
    .unwrap();
    std::fs::write(corpus.join("notes.txt"), "meeting notes and action items\n").unwrap();
    std::fs::write(corpus.join("readme.md"), "# Readme\nproject overview\n").unwrap();

    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "scan",
        corpus.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "scan failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Precondition: the plan proposes at least one move (else the bug can't fire).
    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "restructure",
        "--apply",
        "--dry-run",
    ]);
    assert!(out.status.success());
    assert!(
        json(&out)["moveCount"].as_u64().unwrap_or(0) >= 1,
        "expected ≥1 proposed move so the real apply has work to do"
    );

    // REAL apply in --json mode: stdout must be one parseable JSON object.
    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "restructure",
        "--apply",
        "--yes",
    ]);
    assert!(
        out.status.success(),
        "real apply failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = json(&out);
    assert_eq!(v["command"].as_str(), Some("restructure"));
    assert_eq!(v["mode"].as_str(), Some("apply"));
    assert_eq!(v["dryRun"].as_bool(), Some(false));
    assert!(
        v["applied"].as_u64().unwrap_or(0) >= 1,
        "a real apply with a non-empty plan should move ≥1 file"
    );

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

/// Regression: a REAL `dedupe --apply` (no `--dry-run`) in `--json` mode must emit exactly one JSON value on stdout; the human preview must not leak. `--delete` gives a deterministic, cross-platform removal.
#[test]
fn dedupe_apply_json_real_emits_pure_json() {
    let corpus = unique_dir("corpus-dapj");
    let dbdir = unique_dir("db-dapj");
    let db = dbdir.join("lib.sqlite");
    let db_s = db.to_str().unwrap();

    // Two byte-identical files (one exact-duplicate group) + a unique file.
    std::fs::write(
        corpus.join("dup1.txt"),
        "identical apply body for dedupe json",
    )
    .unwrap();
    std::fs::write(
        corpus.join("dup2.txt"),
        "identical apply body for dedupe json",
    )
    .unwrap();
    std::fs::write(corpus.join("solo.md"), "# Solo\nunique\n").unwrap();

    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "scan",
        corpus.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "scan failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Simulate a full engine scan's content hashes so the exact path has a group.
    seed_content_hash(&db, "dup1.txt", "dup2.txt");

    // REAL apply (no --dry-run) in --json with --yes — the reported trigger.
    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "dedupe",
        "--exact",
        "--apply",
        "--delete",
        "--yes",
    ]);
    assert!(
        out.status.success(),
        "real apply failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // The entire stdout must parse as one JSON value.
    let v = json(&out);
    assert_eq!(v["command"].as_str(), Some("dedupe"));
    assert_eq!(v["mode"].as_str(), Some("apply"));
    assert_eq!(v["dryRun"].as_bool(), Some(false));
    assert_eq!(v["method"].as_str(), Some("delete"));
    assert_eq!(
        v["removed"].as_u64(),
        Some(1),
        "kept one, removed the other"
    );
    assert!(
        v["reclaimBytes"].as_u64().unwrap_or(0) > 0,
        "reclaimed the victim's bytes"
    );

    // Belt-and-suspenders: no human preview text leaked onto stdout.
    let s = stdout(&out);
    assert!(
        !s.contains("file(s) would") && !s.contains("reclaimable"),
        "human preview text leaked into --json stdout: {s}"
    );

    // The file op still executes correctly (the fix is output-only): exactly one
    // of the pair survives, the unique file is untouched, one DB row is dropped.
    let survivors = [corpus.join("dup1.txt"), corpus.join("dup2.txt")]
        .iter()
        .filter(|p| p.exists())
        .count();
    assert_eq!(
        survivors, 1,
        "exactly one of the duplicate pair must remain on disk"
    );
    assert!(
        corpus.join("solo.md").exists(),
        "the unique file must be untouched"
    );
    assert_eq!(
        file_count(&db),
        2,
        "apply must drop exactly the one victim row"
    );

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

/// Stamp identical `content_hash` blobs on two files so the exact-dedupe path
/// (which the model-free CLI scan never populates) has a group to act on.
fn seed_content_hash(db: &Path, a: &str, b: &str) {
    let conn = fileid_sqlite::Connection::open(db).expect("open db for seeding");
    let path: String = conn
        .query_row(
            "SELECT path_text FROM files WHERE path_text LIKE ?1",
            [format!("%{a}")],
            |row| row.get(0),
        )
        .expect("find first duplicate path");
    let blob =
        fileid_engine::util::sha256::Sha256::digest(std::fs::read(path).expect("read duplicate"))
            .to_vec();
    for name in [a, b] {
        conn.execute(
            "UPDATE files SET content_hash = ?1 WHERE path_text LIKE ?2",
            fileid_sqlite::params![blob, format!("%{name}")],
        )
        .expect("seed content_hash");
    }
}

fn file_count(db: &Path) -> i64 {
    let conn = fileid_sqlite::Connection::open(db).expect("open db for count");
    conn.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
        .expect("count files")
}

/// Stamp an identical `phash` on the named files so the near-duplicate path
/// (which the model-free CLI scan never populates) has a group to act on.
fn seed_phash(db: &Path, names: &[&str]) {
    let conn = fileid_sqlite::Connection::open(db).expect("open db for seeding");
    let phash: i64 = 0x0F0F_0F0F_0F0F_0F0F;
    for name in names {
        conn.execute(
            "UPDATE files SET phash = ?1 WHERE path_text LIKE ?2",
            fileid_sqlite::params![phash, format!("%{name}")],
        )
        .expect("seed phash");
    }
}

/// `dedupe --similar --apply` is gated: transitively-chained perceptual groups
/// can over-delete, so it demands an explicit `--yes`. With a non-interactive
/// stdin and no `--yes`, the command must print the over-delete WARNING and
/// refuse, removing nothing. (The byte-identical `--exact` path is unaffected.)
#[test]
fn similar_apply_requires_explicit_yes() {
    let corpus = unique_dir("corpus_sim");
    let dbdir = unique_dir("db_sim");
    let db = dbdir.join("lib.sqlite");
    let db_s = db.to_str().unwrap();

    std::fs::write(corpus.join("a.txt"), "near duplicate alpha body one").unwrap();
    std::fs::write(corpus.join("b.txt"), "near duplicate beta body two").unwrap();
    std::fs::write(corpus.join("c.md"), "# C\nunrelated content\n").unwrap();

    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "--json",
        "scan",
        corpus.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "scan failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Seed an identical perceptual hash on the pair → one near-duplicate group.
    seed_phash(&db, &["a.txt", "b.txt"]);

    // Read-only listing sees the group (the dry/read path is intentionally fine).
    let out = run(&["--db", db_s, "--no-color", "--json", "dedupe", "--similar"]);
    assert!(out.status.success());
    assert_eq!(
        json(&out)["groups"]["similar"]["count"].as_u64(),
        Some(1),
        "expected one near-duplicate group"
    );

    // `--similar --apply`, no --yes, non-interactive stdin → WARN + refuse.
    let out = run(&["--db", db_s, "--no-color", "dedupe", "--similar", "--apply"]);
    assert!(out.status.success());
    let so = stdout(&out);
    assert!(
        so.contains("WARNING: --similar --apply can over-delete"),
        "missing over-delete warning: {so}"
    );
    assert!(
        so.contains("Refusing without --yes"),
        "must refuse without --yes: {so}"
    );
    assert!(
        corpus.join("a.txt").exists() && corpus.join("b.txt").exists(),
        "a refused similar-apply must not delete files"
    );
    assert_eq!(
        file_count(&db),
        3,
        "a refused similar-apply must not drop DB rows"
    );

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

/// Like `run_env`, but first scrubs the library-locating env vars so default
/// resolution is deterministic regardless of the host shell. (macOS-only test
/// helper — gated to keep `-D warnings` happy on other platforms.)
#[cfg(target_os = "macos")]
fn run_env_clean(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(bin());
    cmd.args(args);
    cmd.env_remove("FILEID_DB");
    cmd.env_remove("CFFIXED_USER_HOME");
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn fileid binary")
}

/// On macOS, with no `--db`/env override, the CLI must resolve the macOS Swift
/// app's library (`~/Library/Application Support/FileID/fileid.sqlite`) when it
/// exists — so `fileid` "just works" against the desktop app. We point `HOME`
/// at a temp dir, seed a library at that exact sub-path with an explicit
/// `--db`, then confirm a no-`--db` `search` resolves to it.
#[cfg(target_os = "macos")]
#[test]
fn macos_default_resolves_swift_app_library() {
    let home = unique_dir("home_mac");
    let corpus = unique_dir("corpus_mac");
    let app_dir = home.join("Library/Application Support/FileID");
    std::fs::create_dir_all(&app_dir).unwrap();
    let swift_db = app_dir.join("fileid.sqlite");
    let swift_db_s = swift_db.to_str().unwrap();
    let home_s = home.to_str().unwrap();

    std::fs::write(
        corpus.join("kiwi.txt"),
        "macos default path probe token kiwi",
    )
    .unwrap();

    // Seed the Swift-location library explicitly (HOME pinned so we never touch
    // the real ~/Library).
    let out = run_env_clean(
        &[
            "--db",
            swift_db_s,
            "--no-color",
            "--json",
            "scan",
            corpus.to_str().unwrap(),
        ],
        &[("HOME", home_s)],
    );
    assert!(
        out.status.success(),
        "seed scan failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        swift_db.exists(),
        "seed did not create the Swift-location library"
    );

    // No --db: the macOS default must resolve to the Swift-app library.
    let out = run_env_clean(
        &["--no-color", "--json", "search", "kiwi"],
        &[("HOME", home_s)],
    );
    assert!(
        out.status.success(),
        "default-path search failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        json(&out)["count"].as_u64().unwrap_or(0) >= 1,
        "macOS default did not resolve to the Swift app library"
    );

    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&corpus);
}

/// A bare `fileid` (no subcommand) prints the friendly getting-started
/// intro to stdout and exits 0, instead of clap's terse usage error. It must
/// touch no library (it returns before resolving a DB), and `--help` /
/// `--version` must still work. Fully isolated: no `--db`, no env, no writes.
#[test]
fn no_subcommand_prints_friendly_intro() {
    let out = run(&[]);
    assert!(
        out.status.success(),
        "bare `fileid` should exit 0, got {:?}",
        out.status
    );
    let s = stdout(&out);
    assert!(
        s.contains("FileID — on-device AI file organizer"),
        "intro headline missing: {s}"
    );
    // The primary getting-started actions: scan, search, install models.
    assert!(
        s.contains("fileid scan ~/Pictures"),
        "intro should lead with a scan example: {s}"
    );
    assert!(
        s.contains("fileid search"),
        "intro should list the search example: {s}"
    );
    assert!(
        s.contains("fileid models download"),
        "intro should list the model install: {s}"
    );
    // The two scan-gate models are named, and the model-free fallback is explained.
    assert!(
        s.contains("mobileclip_s2") && s.contains("arcface") && s.contains("opt-in"),
        "intro should name the gate model and say faces are opt-in: {s}"
    );
    assert!(
        s.contains("fileid restructure --plan"),
        "intro should list the restructure example: {s}"
    );
    assert!(s.contains("--help"), "intro should point at --help: {s}");

    // --version and --help still function with the subcommand now optional.
    let out = run(&["--version"]);
    assert!(out.status.success(), "--version should exit 0");
    assert!(
        stdout(&out).contains("fileid"),
        "version output missing program name"
    );

    let out = run(&["--help"]);
    assert!(out.status.success(), "--help should exit 0");

    // An *unknown* subcommand must still be a hard usage error (exit != 0),
    // never the friendly intro.
    let out = run(&["definitely-not-a-command"]);
    assert!(
        !out.status.success(),
        "an unknown subcommand must still error"
    );
}

/// A scan that hits an unreadable file must still commit everything readable
/// and exit with the dedicated partial code (3) — not silent success, and not
/// hard failure (which wrappers read as "results unusable").
#[test]
fn partial_scan_commits_results_and_exits_with_code_3() {
    // Root can read 0o000 files, which would turn the partial scan clean.
    #[cfg(unix)]
    if std::env::var("USER").as_deref() == Ok("root") {
        return;
    }
    let base = std::env::temp_dir().join(format!("fileid-smoke-partial-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let corpus = base.join("corpus");
    std::fs::create_dir_all(&corpus).unwrap();
    let db = base.join("lib.sqlite");
    std::fs::write(corpus.join("good.txt"), "readable text file contents").unwrap();
    let locked = corpus.join("locked.txt");
    std::fs::write(&locked, "unreadable contents").unwrap();

    #[cfg(windows)]
    let _guard = {
        use std::os::windows::fs::OpenOptionsExt;
        // share_mode(0): no sharing — the child process's read fails with a
        // sharing violation while directory metadata stays readable.
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&locked)
            .unwrap()
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    }

    let out = run(&[
        "--db",
        db.to_str().unwrap(),
        "--no-color",
        "scan",
        corpus.to_str().unwrap(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(3),
        "partial scan must exit 3; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("partially"),
        "stderr must explain the partial result"
    );
    assert!(
        db.exists(),
        "partial scan must still create + commit the db"
    );
    assert!(
        stdout(&out).contains("partial"),
        "stdout header must not claim a clean completion: {}",
        stdout(&out)
    );
    #[cfg(unix)]
    assert!(
        stdout(&out).contains("Permission denied"),
        "the warning must say why the file was skipped: {}",
        stdout(&out)
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644));
    }
    #[cfg(windows)]
    drop(_guard);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_closed_stdout_ends_quietly_instead_of_panicking() {
    let corpus = unique_dir("corpus-epipe");
    let dbdir = unique_dir("db-epipe");
    let db = dbdir.join("lib.sqlite");
    for index in 0..5 {
        std::fs::write(corpus.join(format!("note{index}.txt")), "text").unwrap();
    }
    let scan = run(&[
        "--db",
        db.to_str().unwrap(),
        "scan",
        corpus.to_str().unwrap(),
    ]);
    assert!(scan.status.success());

    let mut child = command(&["--db", db.to_str().unwrap(), "restructure", "--plan"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn fileid binary");
    drop(child.stdout.take());
    let out = child.wait_with_output().expect("wait for fileid");

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert_ne!(out.status.code(), Some(101), "{stderr}");

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

fn scanned_text_library(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let corpus = unique_dir(&format!("corpus-{tag}"));
    let dbdir = unique_dir(&format!("db-{tag}"));
    let db = dbdir.join("lib.sqlite");
    std::fs::write(
        corpus.join("report.md"),
        "# Q3\nquarterly revenue figures\n",
    )
    .unwrap();
    std::fs::write(corpus.join("notes.txt"), "meeting notes and action items\n").unwrap();
    let scan = run(&[
        "--db",
        db.to_str().unwrap(),
        "scan",
        corpus.to_str().unwrap(),
    ]);
    assert!(scan.status.success());
    (corpus, dbdir, db)
}

#[test]
fn replanning_an_organized_library_proposes_no_moves() {
    let (corpus, dbdir, db) = scanned_text_library("organized");
    let db_s = db.to_str().unwrap();
    let root = corpus.to_str().unwrap();

    let applied = run(&["--db", db_s, "restructure", "--apply", "--yes", root]);
    assert!(applied.status.success());

    let plan = run(&["--db", db_s, "--json", "restructure", "--plan", root]);
    assert!(plan.status.success());
    assert_eq!(
        json(&plan)["moveCount"].as_u64(),
        Some(0),
        "{}",
        stdout(&plan)
    );

    let text = run(&["--db", db_s, "--no-color", "restructure", "--plan", root]);
    assert!(
        stdout(&text).contains("already organized"),
        "{}",
        stdout(&text)
    );

    let again = run(&[
        "--db",
        db_s,
        "--no-color",
        "restructure",
        "--apply",
        "--yes",
        root,
    ]);
    assert!(
        stdout(&again).contains("already organized"),
        "{}",
        stdout(&again)
    );

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

#[test]
fn a_dry_run_names_its_verb() {
    let (corpus, dbdir, db) = scanned_text_library("verb");
    let db_s = db.to_str().unwrap();
    let root = corpus.to_str().unwrap();

    let moves = run(&[
        "--db",
        db_s,
        "--no-color",
        "restructure",
        "--apply",
        "--dry-run",
        root,
    ]);
    assert!(
        stdout(&moves).contains("DRY RUN — would move 2 file(s) into"),
        "{}",
        stdout(&moves)
    );
    let links = run(&[
        "--db",
        db_s,
        "--no-color",
        "restructure",
        "--apply",
        "--dry-run",
        "--symlinks",
        root,
    ]);
    assert!(
        stdout(&links).contains("DRY RUN — would symlink 2 file(s) into"),
        "{}",
        stdout(&links)
    );

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

#[test]
fn restructuring_a_folder_plans_only_files_inside_it() {
    let (corpus, dbdir, db) = scanned_text_library("scoped-plan");
    let db_s = db.to_str().unwrap();
    let elsewhere = unique_dir("corpus-scoped-elsewhere");
    std::fs::write(
        elsewhere.join("stray.txt"),
        "a file in another library folder\n",
    )
    .unwrap();
    let scan = run(&["--db", db_s, "scan", elsewhere.to_str().unwrap()]);
    assert!(scan.status.success());
    let root = corpus.to_str().unwrap();

    let plan = run(&["--db", db_s, "--json", "restructure", "--plan", root]);
    assert!(plan.status.success(), "{}", stdout(&plan));
    let plan = json(&plan);
    let canonical_root = std::fs::canonicalize(&corpus).unwrap();
    for planned in plan["moves"].as_array().unwrap() {
        let source = planned["source"].as_str().unwrap();
        let canonical_source = std::fs::canonicalize(source).unwrap();
        assert!(
            canonical_source.starts_with(&canonical_root),
            "{source} is outside {root}"
        );
    }
    assert_eq!(plan["fileCount"].as_u64(), Some(2));

    let applied = run(&["--db", db_s, "restructure", "--apply", "--yes", root]);
    assert!(
        applied.status.success(),
        "{} {}",
        stdout(&applied),
        String::from_utf8_lossy(&applied.stderr)
    );
    assert!(elsewhere.join("stray.txt").exists());

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&elsewhere);
    let _ = std::fs::remove_dir_all(&dbdir);
}

/// The CLI plans through the app's planner, respect stage included: files in folders the person named stay put, a dump folder and loose files are still organized.
#[test]
fn named_folders_stay_put_and_messy_ones_are_planned() {
    let corpus = unique_dir("corpus-respect");
    let dbdir = unique_dir("db-respect");
    let db = dbdir.join("lib.sqlite");
    let db_s = db.to_str().unwrap();
    for relative in [
        "Family Trip/day one notes.txt",
        "Family Trip/packing list.txt",
        "Taxes 2021/receipt scan.txt",
        "Downloads/report.md",
        "Downloads/notes.txt",
        "loose.md",
    ] {
        let path = corpus.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("content of {relative}\n")).unwrap();
    }
    let scan = run(&["--db", db_s, "scan", corpus.to_str().unwrap()]);
    assert!(scan.status.success());
    let root = corpus.to_str().unwrap();

    let plan = run(&["--db", db_s, "--json", "restructure", "--plan", root]);
    assert!(plan.status.success(), "{}", stdout(&plan));
    let plan = json(&plan);
    let mut sources: Vec<String> = plan["moves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|planned| {
            let source = Path::new(planned["source"].as_str().unwrap());
            let relative = source
                .strip_prefix(plain_path(std::fs::canonicalize(&corpus).unwrap()))
                .or_else(|_| source.strip_prefix(&corpus))
                .unwrap();
            relative.to_string_lossy().replace('\\', "/")
        })
        .collect();
    sources.sort();
    assert_eq!(
        sources,
        ["Downloads/notes.txt", "Downloads/report.md", "loose.md"],
        "{plan:?}"
    );
    assert_eq!(plan["moveCount"].as_u64(), Some(3));

    let applied = run(&["--db", db_s, "restructure", "--apply", "--yes", root]);
    assert!(applied.status.success(), "{}", stdout(&applied));
    assert!(corpus.join("Family Trip/day one notes.txt").exists());
    assert!(corpus.join("Taxes 2021/receipt scan.txt").exists());
    assert!(!corpus.join("Downloads/report.md").exists());

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

#[test]
fn restructuring_a_folder_with_no_scanned_files_says_so() {
    let (corpus, dbdir, db) = scanned_text_library("unscanned-root");
    let db_s = db.to_str().unwrap();
    let unscanned = unique_dir("corpus-unscanned-root");

    let out = run(&[
        "--db",
        db_s,
        "restructure",
        "--plan",
        unscanned.to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    let shown = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(shown.contains("no scanned files are under"), "{shown}");

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&unscanned);
    let _ = std::fs::remove_dir_all(&dbdir);
}

#[test]
fn applying_on_a_read_only_drive_refuses_before_listing_any_move() {
    let (corpus, dbdir, db) = scanned_text_library("readonly-apply");
    let db_s = db.to_str().unwrap();
    let conn = fileid_sqlite::Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE files SET path_text = '/Volumes/Adlon/' || replace(path_text, '/', '_')",
        [],
    )
    .unwrap();
    drop(conn);

    let out = run(&[
        "--db",
        db_s,
        "--no-color",
        "restructure",
        "--apply",
        "--yes",
        "/Volumes/Adlon",
    ]);
    let shown = stdout(&out);
    let refusal = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success());
    assert!(!shown.contains("Will move"), "{shown}");
    assert!(refusal.contains("read-only drive"), "{refusal}");

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

#[test]
fn a_dry_run_on_a_read_only_drive_says_apply_would_be_refused() {
    let (corpus, dbdir, db) = scanned_text_library("readonly-preview");
    let db_s = db.to_str().unwrap();
    let conn = fileid_sqlite::Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE files SET path_text = '/Volumes/Adlon/' || replace(path_text, '/', '_')",
        [],
    )
    .unwrap();
    drop(conn);
    let root = "/Volumes/Adlon";

    let text = run(&[
        "--db",
        db_s,
        "--no-color",
        "restructure",
        "--apply",
        "--dry-run",
        root,
    ]);
    let shown = stdout(&text);
    assert!(
        shown.contains("read-only drive") && shown.contains("Apply would be refused."),
        "{shown}"
    );

    let machine = run(&[
        "--db",
        db_s,
        "--json",
        "restructure",
        "--apply",
        "--dry-run",
        root,
    ]);
    let refused = json(&machine)["applyRefused"].as_str().map(str::to_owned);
    assert!(refused.is_some_and(|text| text.contains("Apply would be refused.")));

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

#[test]
fn dedupe_apply_keeps_the_original_not_the_copy_that_sorts_first() {
    let corpus = unique_dir("corpus-keeper");
    let dbdir = unique_dir("db-keeper");
    let db = dbdir.join("lib.sqlite");
    std::fs::write(corpus.join("DSC01691.txt"), "the camera original").unwrap();
    std::fs::write(corpus.join("A dupe-copy-2.txt"), "the camera original").unwrap();
    let db_s = db.to_str().unwrap();
    let scan = run(&["--db", db_s, "scan", corpus.to_str().unwrap()]);
    assert!(scan.status.success());
    seed_content_hash(&db, "DSC01691.txt", "A dupe-copy-2.txt");

    let applied = run(&[
        "--db", db_s, "--json", "dedupe", "--exact", "--apply", "--delete", "--yes",
    ]);
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );

    assert!(corpus.join("DSC01691.txt").exists());
    assert!(!corpus.join("A dupe-copy-2.txt").exists());

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

#[cfg(not(any(windows, target_os = "linux")))]
mod without_recoverable_trash {
    use super::*;

    fn duplicate_pair(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let corpus = unique_dir(&format!("corpus-{tag}"));
        let dbdir = unique_dir(&format!("db-{tag}"));
        let db = dbdir.join("lib.sqlite");
        std::fs::write(corpus.join("one.txt"), "identical body").unwrap();
        std::fs::write(corpus.join("two.txt"), "identical body").unwrap();
        let scan = run(&[
            "--db",
            db.to_str().unwrap(),
            "scan",
            corpus.to_str().unwrap(),
        ]);
        assert!(scan.status.success());
        seed_content_hash(&db, "one.txt", "two.txt");
        (corpus, dbdir, db)
    }

    #[test]
    fn a_refused_apply_exits_non_zero_and_removes_nothing() {
        let (corpus, dbdir, db) = duplicate_pair("no-trash-apply");
        let db_s = db.to_str().unwrap();

        let out = run(&[
            "--db",
            db_s,
            "--no-color",
            "dedupe",
            "--exact",
            "--apply",
            "--yes",
        ]);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("Trash is unavailable"));
        assert!(corpus.join("one.txt").exists() && corpus.join("two.txt").exists());

        let machine = run(&[
            "--db", db_s, "--json", "dedupe", "--exact", "--apply", "--yes",
        ]);
        assert!(!machine.status.success());
        assert_eq!(json(&machine)["reason"], "trash_unavailable_on_platform");

        let _ = std::fs::remove_dir_all(&corpus);
        let _ = std::fs::remove_dir_all(&dbdir);
    }

    #[test]
    fn a_dry_run_says_the_apply_would_be_refused() {
        let (corpus, dbdir, db) = duplicate_pair("no-trash-preview");
        let db_s = db.to_str().unwrap();

        let out = run(&[
            "--db",
            db_s,
            "--no-color",
            "dedupe",
            "--exact",
            "--apply",
            "--dry-run",
        ]);
        assert!(out.status.success());
        let shown = stdout(&out);
        assert!(shown.contains("Apply would be refused"), "{shown}");
        assert!(!shown.contains("Trash/Recycle Bin"), "{shown}");

        let machine = run(&[
            "--db",
            db_s,
            "--json",
            "dedupe",
            "--exact",
            "--apply",
            "--dry-run",
        ]);
        assert!(json(&machine)["applyRefused"].is_string());

        let _ = std::fs::remove_dir_all(&corpus);
        let _ = std::fs::remove_dir_all(&dbdir);
    }
}

#[test]
fn info_on_an_unknown_path_fails() {
    let (corpus, dbdir, db) = scanned_text_library("info-unknown");
    let db_s = db.to_str().unwrap();

    let out = run(&["--db", db_s, "--no-color", "info", "/nonexistent/file.txt"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no indexed file matches"));

    let machine = run(&["--db", db_s, "--json", "info", "/nonexistent/file.txt"]);
    assert_eq!(machine.status.code(), Some(1));
    assert_eq!(json(&machine)["error"], "not_found");

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

#[test]
fn a_rescan_reports_progress_once_per_milestone_and_keeps_its_summary_honest() {
    let corpus = unique_dir("corpus-rescan");
    let dbdir = unique_dir("db-rescan");
    let db = dbdir.join("lib.sqlite");
    for index in 0..2_001 {
        std::fs::write(corpus.join(format!("n{index}.txt")), "text").unwrap();
    }
    let args = [
        "--db",
        db.to_str().unwrap(),
        "--no-color",
        "scan",
        corpus.to_str().unwrap(),
    ];
    assert!(run(&args).status.success());
    let rescan = run(&args);
    assert!(rescan.status.success());
    let stderr = String::from_utf8_lossy(&rescan.stderr);
    assert_eq!(
        stderr.matches("processed 2000 files").count(),
        1,
        "unchanged files must count once: {stderr}"
    );
    assert!(
        !stderr.contains("processed 4000"),
        "progress cannot pass the file count: {stderr}"
    );
    let summary = stdout(&rescan);
    assert!(summary.contains("2001 unchanged"), "{summary}");
    assert!(
        !summary.contains("no plain-text files here"),
        "an unchanged text library still has text: {summary}"
    );
    assert!(!summary.contains(" 0 files/s"), "{summary}");

    let json_scan = run(&[
        "--db",
        db.to_str().unwrap(),
        "--json",
        "scan",
        corpus.to_str().unwrap(),
    ]);
    let root = json(&json_scan)["root"].as_str().unwrap().to_owned();
    assert!(!root.starts_with(r"\\?\"), "{root}");
    assert!(Path::new(&root).is_absolute(), "{root}");

    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

#[test]
fn info_lists_flags_or_says_none() {
    let corpus = unique_dir("corpus-flags");
    let dbdir = unique_dir("db-flags");
    let db = dbdir.join("lib.sqlite");
    std::fs::write(corpus.join("note.txt"), "words").unwrap();
    std::fs::write(corpus.join("photo.jpg"), [0xFF, 0xD8, 0xFF, 0xD9]).unwrap();
    let db_s = db.to_str().unwrap();
    assert!(
        run(&["--db", db_s, "scan", corpus.to_str().unwrap()])
            .status
            .success()
    );
    let flags = |name: &str| {
        let out = run(&["--db", db_s, "--no-color", "info", name]);
        stdout(&out)
            .lines()
            .find(|line| line.trim_start().starts_with("flags:"))
            .map(str::to_owned)
            .unwrap()
    };
    assert_eq!(flags("note.txt"), "  flags:     text");
    assert_eq!(flags("photo.jpg"), "  flags:     none");
    let _ = std::fs::remove_dir_all(&corpus);
    let _ = std::fs::remove_dir_all(&dbdir);
}

/// The engine stores paths without Windows' `\\?\` prefix, which `canonicalize` adds.
fn plain_path(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(rest) => PathBuf::from(rest),
        None => path,
    }
}

#[test]
fn snapshot_search_stays_offline_and_never_clobbers() {
    let (corpus, dbdir, db) = scanned_text_library("snapshot");
    let dest = dbdir.join("library.fidb");
    let dest = dest.to_str().unwrap();
    let args = [
        "--db",
        db.to_str().unwrap(),
        "--json",
        "snapshot",
        dest,
        "--benchmark",
    ];
    let result = run(&args);
    assert!(result.status.success(), "{}", stdout(&result));
    assert_eq!(json(&result)["files"].as_u64(), Some(2));
    let original = std::fs::read(dest).unwrap();
    assert!(!run(&args).status.success());
    assert_eq!(std::fs::read(dest).unwrap(), original);
    let missing = dbdir.join("never-created.sqlite");
    let find = run(&[
        "--db",
        missing.to_str().unwrap(),
        "--json",
        "search",
        "--snapshot",
        dest,
        "report.md",
    ]);
    assert!(find.status.success(), "{}", stdout(&find));
    assert_eq!(json(&find)["count"].as_u64(), Some(1));
    assert!(!missing.exists());
    assert!(!run(&["search", "--tag", "sample"]).status.success());
    assert!(
        !run(&["search", "--snapshot", dest, "--similar", "123"])
            .status
            .success()
    );
    let _ = std::fs::remove_dir_all(corpus);
    let _ = std::fs::remove_dir_all(dbdir);
}
