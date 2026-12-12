//! DB read layer and background loader. Reads go through `fileid_engine::db::open_read`, the same surface the CLI uses, so schema and classification cannot drift. The loader streams [`LoadMsg`] values to the UI thread over an `mpsc` channel.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::SyncSender as Sender;

use fileid_engine::util::error::Result;
use fileid_sqlite::params;

use fileid_engine::pipeline::restructure_plan::{PlanFailure, plan_restructure};
pub use fileid_engine::read::people::Person;
use fileid_engine::read::people::active_people;
use fileid_engine::read::restructure::library_root;
use fileid_engine::read::text::{escape_like, fts_phrase_query};
use fileid_engine::read::{dupes, dupes::ExactCaps};

/// Max rows pulled into any one list — keeps the snapshot bounded on huge
/// libraries while staying well past what fits on screen.
const ROW_CAP: usize = 5_000;
const DUP_GROUP_CAP: usize = 1_000;
const DUP_MEMBER_CAP: usize = 100;
const DUP_CANDIDATE_CAP: usize = 5_000;
const DUP_READ_BUDGET_BYTES: u64 = 64 * 1024 * 1024 * 1024;
pub(crate) const PLAN_CAP: usize = 3_000;
static ACTIVE_DUPE_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct FileRow {
    pub id: i64,
    pub path: String,
    pub kind: String,
    pub extension: String,
    pub size: i64,
    pub modified: Option<f64>,
    pub has_text: bool,
    pub has_faces: bool,
}

#[derive(Clone)]
pub struct AnalyzeRow {
    pub path: String,
    pub description: String,
    pub proposed_name: Option<String>,
    pub model: Option<String>,
    pub analyzed_at: Option<f64>,
}

#[derive(Clone)]
pub struct DupGroup {
    pub size: i64,
    pub copies: i64,
    pub paths: Vec<String>,
}

/// The first [`PLAN_CAP`] moves of the plan the app's Organize Folders tab would show.
#[derive(Clone, Default)]
pub struct PlanPreview {
    pub plan: Vec<PlanRow>,
    pub plan_truncated: bool,
    pub plan_candidate_count: i64,
}

/// The result of the (potentially slow) live full-file duplicate verification,
/// delivered via [`LoadMsg::Dupes`] after the snapshot has already painted.
#[derive(Clone, Default)]
pub struct DupeReport {
    pub dupes: Vec<DupGroup>,
    pub dupes_truncated: bool,
    pub dupe_candidate_count: i64,
}

#[derive(Clone)]
pub struct PlanRow {
    pub source: String,
    /// Relative to the library root when it sits under it.
    pub destination: String,
    pub category: String,
    pub confidence: &'static str,
}

/// Everything the UI renders, loaded in one pass. `db_exists == false` means we
/// resolved a path but no library file is there yet (fresh install).
#[derive(Clone, Default)]
pub struct Snapshot {
    pub db_exists: bool,
    pub query: String,
    pub files: Vec<FileRow>,
    pub files_truncated: bool,
    pub people: Vec<Person>,
    pub analyses: Vec<AnalyzeRow>,
    pub analyses_truncated: bool,
    pub dupes: Vec<DupGroup>,
    pub dupes_truncated: bool,
    pub dupe_candidate_count: i64,
    /// True between `Done` and the deferred `Dupes` message: the snapshot has
    /// painted but duplicate verification is still reading files.
    pub dupes_pending: bool,
    pub plan: Vec<PlanRow>,
    /// More planned moves than the preview shows.
    pub plan_truncated: bool,
    /// Every planned move, shown or not.
    pub plan_candidate_count: i64,
    /// True between `Done` and the deferred `Plan` message.
    pub plan_pending: bool,
    pub tags: HashMap<i64, Vec<String>>,
    pub snippets: HashMap<i64, String>,
    pub total_files: i64,
    pub total_tags: i64,
    pub total_analyses: i64,
}

pub enum LoadMsg {
    Versioned {
        generation: u64,
        message: Box<LoadMsg>,
    },
    Status(String),
    ScanPartial(String),
    /// AI-model install progress from [`crate::models`]: `percent` is the 0–100
    /// overall figure, `label` a short human string like
    /// `arcface · 182/271 MB · 3.4 MB/s · model 2/4`. Drives the install gauge.
    DownloadProgress {
        percent: u16,
        label: String,
    },
    Done(Box<Snapshot>),
    /// The deferred duplicate verification result — arrives AFTER `Done` so
    /// the Library/People/Restructure tabs paint immediately instead of
    /// waiting out an up-to-64-GiB live full-file hash pass.
    Dupes(Box<DupeReport>),
    /// The deferred Organize Folders preview, sent after `Done` and before `Dupes`.
    Plan(Box<PlanPreview>),
    /// Rows for the text typed so far in the Library search box, found with the same search a committed query uses.
    LiveSearch {
        query: String,
        files: Vec<FileRow>,
        truncated: bool,
    },
    Error(String),
}

pub(crate) fn begin_generation(generation: u64) {
    ACTIVE_DUPE_GENERATION.fetch_max(generation, Ordering::AcqRel);
}

pub(crate) fn send_versioned(
    tx: &Sender<LoadMsg>,
    generation: u64,
    message: LoadMsg,
) -> Result<(), std::sync::mpsc::SendError<LoadMsg>> {
    tx.send(LoadMsg::Versioned {
        generation,
        message: Box::new(message),
    })
}

/// Spawn the loader on a worker thread. Non-blocking; the UI keeps drawing.
pub fn spawn_load(db: PathBuf, query: String, tx: Sender<LoadMsg>, generation: u64) {
    std::thread::spawn(move || {
        let _ = send_versioned(
            &tx,
            generation,
            LoadMsg::Status(format!("Opening {}…", short(&db.to_string_lossy()))),
        );
        match load(&db, &query, &tx, generation) {
            Ok(snap) => {
                let file_count = if snap.files_truncated {
                    format!("{}+", snap.files.len())
                } else {
                    snap.files.len().to_string()
                };
                let _ = send_versioned(
                    &tx,
                    generation,
                    LoadMsg::Status(format!(
                        "Loaded {} files · {} people · {} analyzed",
                        file_count,
                        snap.people.len(),
                        snap.total_analyses,
                    )),
                );
                let _ = send_versioned(&tx, generation, LoadMsg::Done(Box::new(snap)));
                run_deferred_dupes(&db, &tx, generation);
            }
            Err(e) => {
                let _ = send_versioned(
                    &tx,
                    generation,
                    LoadMsg::Error(format!("load failed: {e:#}")),
                );
            }
        }
    });
}

/// Searches on a worker thread so typing in the Library search box never waits on the database.
pub fn spawn_live_search(db: PathBuf, query: String, tx: Sender<LoadMsg>) {
    std::thread::spawn(move || {
        let Ok(conn) = fileid_engine::db::open_read(&db) else {
            return;
        };
        if let Ok((files, truncated)) = load_files(&conn, &query) {
            let _ = tx.send(LoadMsg::LiveSearch {
                query,
                files,
                truncated,
            });
        }
    });
}

pub(crate) fn load(
    db: &Path,
    query: &str,
    tx: &Sender<LoadMsg>,
    generation: u64,
) -> Result<Snapshot> {
    let query = query.trim().to_string();
    if !db.exists() {
        return Ok(Snapshot {
            db_exists: false,
            query,
            ..Snapshot::default()
        });
    }
    let conn = fileid_engine::db::open_read(db)?;

    let _ = send_versioned(tx, generation, LoadMsg::Status("Reading files…".into()));
    let (files, files_truncated) = load_files(&conn, &query)?;
    let total_files: i64 =
        conn.query_row("SELECT COUNT(*) FROM files WHERE failed = 0", [], |r| {
            r.get(0)
        })?;

    let _ = send_versioned(tx, generation, LoadMsg::Status("Reading tags…".into()));
    let file_ids: Vec<i64> = files.iter().map(|f| f.id).collect();
    let tags = load_tags(&conn, &file_ids)?;
    let snippets = load_snippets(&conn, &file_ids)?;
    let total_tags: i64 = conn.query_row(
        "SELECT COUNT(*) FROM tags t JOIN files f ON f.id = t.file_id WHERE f.failed = 0",
        [],
        |r| r.get(0),
    )?;

    let _ = send_versioned(tx, generation, LoadMsg::Status("Reading people…".into()));
    let people = active_people(&conn, Some(ROW_CAP))?;

    let _ = send_versioned(
        tx,
        generation,
        LoadMsg::Status("Reading Deep Analyze results…".into()),
    );
    let (analyses, analyses_truncated, total_analyses) = load_analyses(&conn)?;

    // Duplicate verification is DEFERRED to run_deferred_dupes / LoadMsg::Dupes:
    // it live-reads up to 64 GiB off disk, and gating the whole snapshot's
    // first paint behind it blanked every tab for minutes on a real corpus.
    Ok(Snapshot {
        db_exists: true,
        query,
        files,
        files_truncated,
        people,
        analyses,
        analyses_truncated,
        dupes: Vec::new(),
        dupes_truncated: false,
        dupe_candidate_count: 0,
        dupes_pending: true,
        plan: Vec::new(),
        plan_truncated: false,
        plan_candidate_count: 0,
        plan_pending: true,
        tags,
        snippets,
        total_files,
        total_tags,
        total_analyses,
    })
}

/// Plan the restructure preview, then run the bounded live duplicate
/// verification, AFTER the snapshot has painted; deliver them as
/// [`LoadMsg::Plan`] and [`LoadMsg::Dupes`]. Every caller that sends `Done`
/// from a [`load`] result must follow with this, or the Restructure and
/// Cleanup tabs stay pending.
pub(crate) fn run_deferred_dupes(db: &Path, tx: &Sender<LoadMsg>, generation: u64) {
    begin_generation(generation);
    if ACTIVE_DUPE_GENERATION.load(Ordering::Acquire) != generation {
        return;
    }
    if !db.exists() {
        let _ = send_versioned(tx, generation, LoadMsg::Plan(Box::default()));
        let _ = send_versioned(tx, generation, LoadMsg::Dupes(Box::default()));
        return;
    }
    let _ = send_versioned(
        tx,
        generation,
        LoadMsg::Status("Computing restructure plan…".into()),
    );
    let preview = compute_plan(db);
    if ACTIVE_DUPE_GENERATION.load(Ordering::Acquire) != generation {
        return;
    }
    match preview {
        Ok(preview) => {
            let _ = send_versioned(tx, generation, LoadMsg::Plan(Box::new(preview)));
        }
        Err(e) => {
            let _ = send_versioned(tx, generation, LoadMsg::Plan(Box::default()));
            let _ = send_versioned(
                tx,
                generation,
                LoadMsg::Error(format!("restructure plan failed: {e:#}")),
            );
        }
    }
    let _ = send_versioned(
        tx,
        generation,
        LoadMsg::Status("Verifying duplicates…".into()),
    );
    let cancelled = || ACTIVE_DUPE_GENERATION.load(Ordering::Acquire) != generation;
    let report = fileid_engine::db::open_read(db).and_then(|conn| {
        let (dupes, dupes_truncated, dupe_candidate_count) = load_dupes_until(&conn, cancelled)?;
        Ok(DupeReport {
            dupes,
            dupes_truncated,
            dupe_candidate_count,
        })
    });
    if cancelled() {
        return;
    }
    match report {
        Ok(report) => {
            let dupe_count = if report.dupes_truncated {
                format!("{} partial duplicate groups", report.dupes.len())
            } else {
                format!("{} duplicate groups", report.dupes.len())
            };
            let _ = send_versioned(
                tx,
                generation,
                LoadMsg::Status(format!("Duplicates verified · {dupe_count}")),
            );
            let _ = send_versioned(tx, generation, LoadMsg::Dupes(Box::new(report)));
        }
        Err(e) => {
            // Deliver an empty report so the Cleanup tab leaves its pending
            // state, then surface the failure on the status row.
            let _ = send_versioned(tx, generation, LoadMsg::Dupes(Box::default()));
            let _ = send_versioned(
                tx,
                generation,
                LoadMsg::Error(format!("duplicate verification failed: {e:#}")),
            );
        }
    }
}

fn load_files(conn: &fileid_sqlite::Connection, query: &str) -> Result<(Vec<FileRow>, bool)> {
    if !query.is_empty() {
        let mut ids = search_file_ids(conn, query, ROW_CAP + 1)?;
        let truncated = ids.len() > ROW_CAP;
        ids.truncate(ROW_CAP);
        return Ok((load_file_rows(conn, &ids)?, truncated));
    }

    let mut stmt = conn.prepare(
        "SELECT id, path_text, kind, extension, size_bytes, modified_at, has_text, has_faces \
         FROM files WHERE failed = 0 ORDER BY scanned_at DESC, id DESC LIMIT ?1",
    )?;
    let mut rows: Vec<FileRow> = stmt
        .query_map(params![(ROW_CAP + 1) as i64], file_row)?
        .collect::<fileid_sqlite::Result<Vec<_>>>()?;
    let truncated = rows.len() > ROW_CAP;
    rows.truncate(ROW_CAP);
    Ok((rows, truncated))
}

fn file_row(r: &fileid_sqlite::Row<'_>) -> fileid_sqlite::Result<FileRow> {
    Ok(FileRow {
        id: r.get(0)?,
        path: r.get(1)?,
        kind: r.get(2)?,
        extension: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
        size: r.get(4)?,
        modified: r.get(5)?,
        has_text: r.get::<_, Option<i64>>(6)?.unwrap_or(0) != 0,
        has_faces: r.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0,
    })
}

fn search_file_ids(conn: &fileid_sqlite::Connection, raw: &str, cap: usize) -> Result<Vec<i64>> {
    let mut ids = Vec::with_capacity(cap);
    let mut seen = HashSet::with_capacity(cap);
    let fts = fts_phrase_query(raw);

    for table in ["doc_fts", "ocr_fts"] {
        if fts.is_empty() || ids.len() >= cap {
            break;
        }
        let sql = format!(
            "SELECT {table}.rowid FROM {table} JOIN files f ON f.id = {table}.rowid \
             WHERE {table} MATCH ?1 AND f.failed = 0 ORDER BY rank LIMIT ?2"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![fts, cap as i64], |r| r.get::<_, i64>(0))?;
        for row in rows {
            let id = row?;
            if seen.insert(id) {
                ids.push(id);
                if ids.len() >= cap {
                    break;
                }
            }
        }
    }

    if ids.len() < cap {
        let like = format!("%{}%", escape_like(&raw.to_lowercase()));
        let mut stmt = conn.prepare(
            "SELECT id FROM files \
             WHERE failed = 0 AND lower(COALESCE(path_search, path_text)) LIKE ?1 ESCAPE '\\' \
             ORDER BY scanned_at DESC, id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![like, cap as i64], |r| r.get::<_, i64>(0))?;
        for row in rows {
            let id = row?;
            if seen.insert(id) {
                ids.push(id);
                if ids.len() >= cap {
                    break;
                }
            }
        }
    }
    Ok(ids)
}

fn load_file_rows(conn: &fileid_sqlite::Connection, ids: &[i64]) -> Result<Vec<FileRow>> {
    let mut by_id = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(500) {
        let placeholders = std::iter::repeat_n("?", chunk.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT id, path_text, kind, extension, size_bytes, modified_at, has_text, has_faces \
             FROM files WHERE failed = 0 AND id IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(fileid_sqlite::params_from_iter(chunk.iter()), file_row)?;
        for row in rows {
            let row = row?;
            by_id.insert(row.id, row);
        }
    }
    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

fn load_tags(
    conn: &fileid_sqlite::Connection,
    file_ids: &[i64],
) -> Result<HashMap<i64, Vec<String>>> {
    let mut out: HashMap<i64, Vec<String>> = HashMap::new();
    for chunk in file_ids.chunks(500) {
        let placeholders = std::iter::repeat_n("?", chunk.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT file_id, tag FROM tags WHERE file_id IN ({placeholders}) \
             ORDER BY file_id, source, score DESC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(fileid_sqlite::params_from_iter(chunk.iter()), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (id, tag) = row?;
            let tags = out.entry(id).or_default();
            if tags.len() < 8 && !tags.iter().any(|existing| existing == &tag) {
                tags.push(tag);
            }
        }
    }
    Ok(out)
}

fn load_snippets(
    conn: &fileid_sqlite::Connection,
    file_ids: &[i64],
) -> Result<HashMap<i64, String>> {
    let mut out = HashMap::new();
    for table in ["doc_text", "ocr_text"] {
        for chunk in file_ids.chunks(500) {
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT file_id, substr(text, 1, 200) FROM {table} \
                 WHERE file_id IN ({placeholders})"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(fileid_sqlite::params_from_iter(chunk.iter()), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, text) = row?;
                let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !one_line.is_empty() {
                    out.entry(id).or_insert(one_line);
                }
            }
        }
    }
    Ok(out)
}

fn load_analyses(conn: &fileid_sqlite::Connection) -> Result<(Vec<AnalyzeRow>, bool, i64)> {
    let filter = "failed = 0 AND (NULLIF(TRIM(vlm_description), '') IS NOT NULL OR NULLIF(TRIM(vlm_proposed_name), '') IS NOT NULL)";
    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM files WHERE {filter}"),
        [],
        |row| row.get(0),
    )?;
    let mut stmt = conn.prepare(&format!(
        "SELECT id, path_text, COALESCE(vlm_description, ''), \
                NULLIF(TRIM(vlm_proposed_name), ''), NULLIF(TRIM(vlm_model), ''), \
                vlm_analyzed_at \
         FROM files WHERE {filter} \
         ORDER BY vlm_analyzed_at DESC, id DESC LIMIT ?1"
    ))?;
    let mut rows = stmt
        .query_map(params![(ROW_CAP + 1) as i64], |row| {
            Ok(AnalyzeRow {
                path: row.get(1)?,
                description: row.get::<_, String>(2)?.trim().to_string(),
                proposed_name: row.get(3)?,
                model: row.get(4)?,
                analyzed_at: row.get(5)?,
            })
        })?
        .collect::<fileid_sqlite::Result<Vec<_>>>()?;
    let truncated = rows.len() > ROW_CAP;
    rows.truncate(ROW_CAP);
    Ok((rows, truncated, total))
}

#[cfg(test)]
fn load_dupes(conn: &fileid_sqlite::Connection) -> Result<(Vec<DupGroup>, bool, i64)> {
    load_dupes_until(conn, || false)
}

fn load_dupes_until(
    conn: &fileid_sqlite::Connection,
    should_cancel: impl Fn() -> bool,
) -> Result<(Vec<DupGroup>, bool, i64)> {
    let caps = ExactCaps {
        max_candidates: DUP_CANDIDATE_CAP as u64,
        max_bytes: DUP_READ_BUDGET_BYTES,
    };
    let mut listing = dupes::exact_groups(conn, caps, &should_cancel)?;
    dupes::put_originals_first(conn, &mut listing.groups)?;
    let candidate_count = (listing.admitted + listing.skipped_candidates) as i64;
    let partial = listing.is_partial() || listing.unreadable > 0;
    let mut groups: Vec<DupGroup> = listing
        .groups
        .into_iter()
        .map(|group| DupGroup {
            size: i64::try_from(group.size).unwrap_or(i64::MAX),
            copies: group.files.len() as i64,
            paths: group
                .files
                .into_iter()
                .take(DUP_MEMBER_CAP)
                .map(|file| file.path.to_string_lossy().into_owned())
                .collect(),
        })
        .collect();
    fileid_engine::util::sort::sort_by(&mut groups, |a, b| {
        b.copies.cmp(&a.copies).then_with(|| a.paths.cmp(&b.paths))
    });
    let group_truncated = groups.len() > DUP_GROUP_CAP;
    groups.truncate(DUP_GROUP_CAP);
    Ok((groups, partial || group_truncated, candidate_count))
}

/// The read-only restructure preview: the engine's `plan_restructure`, the planner behind the app's Organize Folders tab, run on the whole library. Nothing is moved.
fn compute_plan(db: &Path) -> Result<PlanPreview> {
    let conn = fileid_engine::db::open_read(db)?;
    let Some((root, _)) = library_root(&conn)? else {
        return Ok(PlanPreview::default());
    };
    let plans = PlanDir::create()?;
    let conn = std::sync::Arc::new(fileid_engine::util::sync::Mutex::new(conn));
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let planned = match plan_restructure(
        &conn,
        &root.to_string_lossy(),
        true,
        Some(&plans.0),
        &cancel,
    ) {
        Ok(planned) => planned,
        Err(PlanFailure::Root) => return Ok(PlanPreview::default()),
        Err(failure) => fileid_engine::util::error::bail!("{failure}"),
    };
    let total = planned.total_moves.unwrap_or(planned.moves.len() as u64);
    let plan = planned
        .moves
        .into_iter()
        .take(PLAN_CAP)
        .map(|m| PlanRow {
            destination: Path::new(&m.destination)
                .strip_prefix(&root)
                .unwrap_or(Path::new(&m.destination))
                .to_string_lossy()
                .into_owned(),
            source: m.source,
            category: m.category,
            confidence: match m.confidence.as_str() {
                "auto" => "auto",
                "ask" => "ask",
                _ => "review",
            },
        })
        .collect();
    Ok(PlanPreview {
        plan,
        plan_truncated: total > PLAN_CAP as u64,
        plan_candidate_count: i64::try_from(total).unwrap_or(i64::MAX),
    })
}

/// A private folder for a paged plan, removed afterwards, so the preview never replaces the app's saved plan.
struct PlanDir(PathBuf);

impl PlanDir {
    fn create() -> Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "fileid-tui-plan-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for PlanDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Trim a long absolute path for one-line display: keep the last few segments.
pub fn short(path: &str) -> String {
    let collapsed: String = crate::context::collapse_home(path)
        .chars()
        .map(|ch| {
            if matches!(ch, '\n' | '\r' | '\t') {
                ' '
            } else if ch.is_control() {
                '\u{fffd}'
            } else {
                ch
            }
        })
        .collect();
    const MAX: usize = 64;
    if collapsed.chars().count() <= MAX {
        return collapsed;
    }
    let tail: String = collapsed
        .chars()
        .rev()
        .take(MAX - 1)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "fileid-tui-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn insert_file(conn: &fileid_sqlite::Connection, path: &str, scanned_at: f64) -> i64 {
        conn.execute(
            "INSERT INTO files \
             (path_text, path_hash, size_bytes, modified_at, scanned_at, kind, extension, path_search) \
             VALUES (?1, ?2, 1, ?3, ?3, 'doc', 'txt', ?1)",
            params![path, scanned_at as i64, scanned_at],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    #[test]
    fn short_keeps_tail() {
        let s = short(&"/very/long/path/that/keeps/going/and/going/file.txt".repeat(3));
        assert!(s.starts_with('…'));
        assert!(s.chars().count() <= 64);
    }

    #[test]
    fn search_reaches_content_outside_the_recent_snapshot() {
        let mut conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        let target = insert_file(&conn, "/archive/old-report.txt", 0.0);
        conn.execute(
            "INSERT INTO doc_text (file_id, text) VALUES (?1, 'needle quarterly report')",
            params![target],
        )
        .unwrap();
        let tx = conn.transaction().unwrap();
        for i in 0..=ROW_CAP {
            insert_file(&tx, &format!("/recent/filler-{i}.txt"), (i + 1) as f64);
        }
        tx.commit().unwrap();

        let (recent, truncated) = load_files(&conn, "").unwrap();
        assert!(truncated);
        assert!(!recent.iter().any(|f| f.id == target));

        let (matches, truncated) = load_files(&conn, "needle").unwrap();
        assert!(!truncated);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].id, target);
    }

    #[test]
    fn deep_analyze_results_are_loaded_and_failed_rows_are_hidden() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        let active = insert_file(&conn, "/library/photo.jpg", 2.0);
        let failed = insert_file(&conn, "/library/failed.jpg", 1.0);
        conn.execute(
            "UPDATE files SET vlm_description = 'A quiet lake', \
                              vlm_proposed_name = 'quiet-lake.jpg', \
                              vlm_model = 'qwen', vlm_analyzed_at = 123 \
             WHERE id = ?1",
            params![active],
        )
        .unwrap();
        conn.execute(
            "UPDATE files SET failed = 1, vlm_description = 'must stay hidden' WHERE id = ?1",
            params![failed],
        )
        .unwrap();

        let (rows, truncated, total) = load_analyses(&conn).unwrap();
        assert!(!truncated);
        assert_eq!(total, 1);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path, "/library/photo.jpg");
        assert_eq!(rows[0].description, "A quiet lake");
        assert_eq!(rows[0].proposed_name.as_deref(), Some("quiet-lake.jpg"));
    }

    #[test]
    fn failed_rows_are_hidden_from_library_search_and_planning() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        let active = insert_file(&conn, "/library/active.txt", 2.0);
        let missing = insert_file(&conn, "/library/missing.txt", 1.0);
        conn.execute(
            "UPDATE files SET failed = 1, error_message = 'missing' WHERE id = ?1",
            params![missing],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO doc_text(file_id, text) VALUES (?1, 'hidden needle')",
            params![missing],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO persons (id, name, file_count, created_at) VALUES \
             (10, 'Visible', 99, 0), (20, 'Hidden', 99, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO face_prints (file_id, person_id, print_data, bbox) VALUES \
             (?1, 10, X'00', '0,0,1,1'), (?1, 10, X'00', '0,0,1,1'), \
             (?2, 10, X'00', '0,0,1,1'), (?2, 20, X'00', '0,0,1,1')",
            params![active, missing],
        )
        .unwrap();

        let (files, _) = load_files(&conn, "").unwrap();
        assert_eq!(
            files.iter().map(|file| file.id).collect::<Vec<_>>(),
            vec![active]
        );
        let (matches, _) = load_files(&conn, "needle").unwrap();
        assert!(matches.is_empty());
        let (_, count) = library_root(&conn).unwrap().unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn required_query_failure_propagates_from_load() {
        let path = std::env::temp_dir().join(format!(
            "fileid-tui-load-error-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let conn = fileid_sqlite::Connection::open(&path).unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        conn.execute_batch("DROP TABLE persons;").unwrap();
        drop(conn);

        let (tx, _rx) = std::sync::mpsc::sync_channel(1_024);
        let error = load(&path, "", &tx, 1)
            .err()
            .expect("missing table must fail load");
        assert!(error.to_string().contains("no such table"));
        let _ = std::fs::remove_file(path);
    }

    fn catalog_in(dir: &Path) -> (PathBuf, fileid_sqlite::Connection) {
        let db = dir.join("catalog.sqlite");
        let conn = fileid_sqlite::Connection::open(&db).unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        (db, conn)
    }

    #[test]
    fn restructure_preview_marks_cap_and_uses_full_library_root() {
        let dir = temp_dir("plan-cap");
        let library = dir.join("library");
        std::fs::create_dir_all(&library).unwrap();
        let (db, mut conn) = catalog_in(&dir);
        let tx = conn.transaction().unwrap();
        for i in 0..5 {
            insert_file(
                &tx,
                &library
                    .join("Downloads")
                    .join(format!("old-{i}.txt"))
                    .to_string_lossy(),
                (i + 1) as f64,
            );
        }
        for i in 0..PLAN_CAP {
            insert_file(
                &tx,
                &library
                    .join("misc")
                    .join(format!("recent-{i}.txt"))
                    .to_string_lossy(),
                (i + 100) as f64,
            );
        }
        tx.commit().unwrap();

        let (root, count) = library_root(&conn).unwrap().unwrap();
        assert_eq!(root, library);
        assert_eq!(count, (PLAN_CAP + 5) as i64);
        drop(conn);
        let preview = compute_plan(&db).unwrap();
        assert!(preview.plan_truncated);
        assert_eq!(preview.plan.len(), PLAN_CAP);
        assert_eq!(preview.plan_candidate_count, count);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restructure_preview_shows_full_relative_destinations_and_skips_files_already_in_place() {
        let dir = temp_dir("plan-relative");
        let library = dir.join("library");
        std::fs::create_dir_all(&library).unwrap();
        let (db, conn) = catalog_in(&dir);
        insert_file(
            &conn,
            &library.join("Downloads").join("x.txt").to_string_lossy(),
            1_700_000_000.0,
        );
        insert_file(
            &conn,
            &library.join("misc").join("y.txt").to_string_lossy(),
            1_700_000_001.0,
        );
        let preview = compute_plan(&db).unwrap();
        let destination = preview.plan[0].destination.clone();
        let relative = std::path::Path::new(&destination);
        assert!(relative.is_relative(), "{destination}");
        assert!(relative.components().count() >= 3, "{destination}");

        let in_place = library.join(relative).to_string_lossy().into_owned();
        insert_file(&conn, &in_place, 1_700_000_002.0);
        let preview = compute_plan(&db).unwrap();
        assert!(
            preview.plan.iter().all(|row| row.source != in_place),
            "a file already at its destination is not a move"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restructure_preview_of_a_library_already_organized_under_its_scanned_folder_is_empty() {
        let dir = temp_dir("plan-organized");
        let library = dir.join("library");
        std::fs::create_dir_all(&library).unwrap();
        let (db, conn) = catalog_in(&dir);
        let organized = library.join("Photos").join("2026").join("November");
        let november_2026 = 1_794_000_000.0;
        for name in ["a.jpg", "b.jpg"] {
            conn.execute(
                "INSERT INTO files \
                 (path_text, path_hash, size_bytes, modified_at, scanned_at, kind, extension) \
                 VALUES (?1, ?2, 1, ?3, ?3, 'image', 'jpg')",
                params![
                    organized.join(name).to_string_lossy(),
                    name.len(),
                    november_2026
                ],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO library_roots(path, display, added_at) VALUES (?1, ?1, 1)",
            params![library.to_string_lossy()],
        )
        .unwrap();
        let preview = compute_plan(&db).unwrap();
        assert!(
            preview.plan.is_empty(),
            "{:?}",
            preview
                .plan
                .iter()
                .map(|row| &row.source)
                .collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The preview is the app's plan: a folder the person named stays put, a dump folder is organized.
    #[test]
    fn restructure_preview_leaves_named_folders_alone() {
        let dir = temp_dir("plan-respect");
        let library = dir.join("library");
        std::fs::create_dir_all(&library).unwrap();
        let (db, conn) = catalog_in(&dir);
        insert_file(
            &conn,
            &library
                .join("Family Trip")
                .join("packing list.txt")
                .to_string_lossy(),
            1_700_000_000.0,
        );
        insert_file(
            &conn,
            &library
                .join("Taxes 2021")
                .join("receipt scan.txt")
                .to_string_lossy(),
            1_700_000_001.0,
        );
        insert_file(
            &conn,
            &library
                .join("Downloads")
                .join("report.txt")
                .to_string_lossy(),
            1_700_000_002.0,
        );
        let preview = compute_plan(&db).unwrap();
        let sources: Vec<&str> = preview.plan.iter().map(|row| row.source.as_str()).collect();
        assert_eq!(
            sources,
            [library
                .join("Downloads")
                .join("report.txt")
                .to_string_lossy()
                .into_owned()],
            "{sources:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_snapshot_caps_paths_but_keeps_the_real_copy_count() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        let dir = temp_dir("duplicate-cap");
        for i in 0..(DUP_MEMBER_CAP + 25) {
            let path = dir.join(format!("file-{i}.bin"));
            std::fs::write(&path, b"x").unwrap();
            let id = insert_file(&conn, &path.to_string_lossy(), i as f64);
            conn.execute(
                "UPDATE files SET content_hash = X'01020304' WHERE id = ?1",
                params![id],
            )
            .unwrap();
        }
        let (groups, truncated, candidates) = load_dupes(&conn).unwrap();
        assert!(!truncated);
        assert_eq!(candidates, (DUP_MEMBER_CAP + 25) as i64);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].copies, (DUP_MEMBER_CAP + 25) as i64);
        assert_eq!(groups[0].paths.len(), DUP_MEMBER_CAP);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn duplicate_snapshot_merges_different_stored_hash_recipes() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        let dir = temp_dir("mixed-recipes");
        for (i, stored) in [vec![1u8; 32], vec![2u8; 32]].into_iter().enumerate() {
            let path = dir.join(format!("copy-{i}.bin"));
            std::fs::write(&path, b"same").unwrap();
            let id = insert_file(&conn, &path.to_string_lossy(), i as f64);
            conn.execute(
                "UPDATE files SET size_bytes = 4, content_hash = ?2 WHERE id = ?1",
                params![id, stored],
            )
            .unwrap();
        }
        let (groups, truncated, candidates) = load_dupes(&conn).unwrap();
        assert!(!truncated);
        assert_eq!(candidates, 2);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].copies, 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn duplicate_snapshot_lists_the_original_first_as_the_cli_keeps_it() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        let dir = temp_dir("keeper-order");
        for (name, modified) in [
            ("newer.bin", 300.0),
            ("copy-of-it.bin", 50.0),
            ("oldest.bin", 100.0),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, b"same").unwrap();
            let id = insert_file(&conn, &path.to_string_lossy(), modified);
            conn.execute("UPDATE files SET size_bytes = 4 WHERE id = ?1", params![id])
                .unwrap();
        }
        let (groups, _, _) = load_dupes(&conn).unwrap();
        let names: Vec<&str> = groups[0]
            .paths
            .iter()
            .map(|path| {
                std::path::Path::new(path)
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
            })
            .collect();
        assert_eq!(names, ["oldest.bin", "newer.bin", "copy-of-it.bin"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn duplicate_snapshot_bounds_full_file_hash_candidates() {
        let mut conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        let tx = conn.transaction().unwrap();
        for i in 0..=DUP_CANDIDATE_CAP {
            let id = insert_file(&tx, &format!("/missing/copy-{i}.bin"), i as f64);
            tx.execute(
                "UPDATE files SET content_hash = X'01' WHERE id = ?1",
                params![id],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let (groups, truncated, candidates) = load_dupes(&conn).unwrap();
        assert!(groups.is_empty());
        assert!(truncated);
        assert_eq!(candidates, (DUP_CANDIDATE_CAP + 1) as i64);
    }

    #[test]
    fn duplicate_snapshot_bounds_full_file_hash_bytes() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        for id in [1i64, 2] {
            conn.execute(
                "INSERT INTO files \
                 (id, path_text, path_hash, size_bytes, modified_at, scanned_at, kind, extension, content_hash) \
                 VALUES (?1, printf('/huge-%d.bin', ?1), ?1, ?2, 0, 0, 'other', '', X'01')",
                params![id, DUP_READ_BUDGET_BYTES as i64 + 1],
            )
            .unwrap();
        }
        let (groups, truncated, candidates) = load_dupes(&conn).unwrap();
        assert!(groups.is_empty());
        assert!(truncated);
        assert_eq!(candidates, 2);
    }

    #[test]
    #[ignore = "million-row scale regression; run explicitly"]
    fn million_file_snapshot_is_bounded() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        conn.execute_batch(
            "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x + 1 FROM n WHERE x < 1000000) \
             INSERT INTO files \
             (path_text, path_hash, size_bytes, modified_at, scanned_at, kind, extension, path_search) \
             SELECT printf('/million/file-%07d.jpg', x), x, 1, x, x, 'image', 'jpg', \
                    printf('/million/file-%07d.jpg', x) FROM n;",
        )
        .unwrap();
        let started = std::time::Instant::now();
        let (files, truncated) = load_files(&conn, "").unwrap();
        assert_eq!(files.len(), ROW_CAP);
        assert!(truncated);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }
    /// The first paint must not wait on duplicate verification: load() returns
    /// a pending snapshot with no dupes, and the deferred pass delivers them
    /// via LoadMsg::Dupes afterward.
    #[test]
    fn snapshot_paints_before_deferred_duplicate_verification() {
        let dir = temp_dir("deferred-dupes");
        let db_path = dir.join("lib.sqlite");
        {
            let conn = fileid_engine::db::open_writer(&db_path).unwrap();
            let a = dir.join("a.bin");
            let b = dir.join("b.bin");
            std::fs::write(&a, b"same-bytes").unwrap();
            std::fs::write(&b, b"same-bytes").unwrap();
            for p in [&a, &b] {
                conn.execute(
                    "INSERT INTO files \
                     (path_text, path_hash, size_bytes, modified_at, scanned_at, kind, \
                      extension, path_search, content_hash) \
                     VALUES (?1, 1, 10, 1.0, 1.0, 'doc', 'bin', ?1, x'01')",
                    params![p.to_string_lossy()],
                )
                .unwrap();
            }
        }

        let (tx, rx) = std::sync::mpsc::sync_channel(1_024);
        let snap = load(&db_path, "", &tx, 1).unwrap();
        assert!(
            snap.dupes_pending,
            "snapshot must paint in the pending state"
        );
        assert!(snap.dupes.is_empty(), "no dupes before the deferred pass");

        run_deferred_dupes(&db_path, &tx, 1);
        let report = loop {
            match rx.try_recv().expect("deferred pass must send messages") {
                LoadMsg::Versioned {
                    generation: 1,
                    message,
                } => match *message {
                    LoadMsg::Dupes(report) => break report,
                    _ => continue,
                },
                _ => continue,
            }
        };
        assert_eq!(report.dupes.len(), 1, "the byte-identical pair groups");
        assert_eq!(report.dupes[0].copies, 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_load_reports_why_not_only_where() {
        let dir = std::env::temp_dir().join(format!("fileid-tui-notdb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("notes.txt");
        std::fs::write(&db_path, "this is a text file, not a SQLite library").unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(64);
        spawn_load(db_path, String::new(), tx, 1);
        let error = loop {
            let message = rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the loader must report the failure");
            if let LoadMsg::Versioned { message, .. } = message
                && let LoadMsg::Error(error) = *message
            {
                break error;
            }
        };
        assert!(error.contains("not a database"), "{error}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
