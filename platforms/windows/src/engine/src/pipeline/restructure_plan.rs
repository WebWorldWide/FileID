//! Organize Folders planning shared by the engine's `planRestructure` handler, the CLI and the TUI: one planner, so no front end can plan differently from the app.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::util::error::{bail, ensure, format_err, Context};

use crate::db::read::restructure::{
    into_path_order, plan_files_page_sql, plan_files_sql, plan_root_bounds, plan_row_to_file,
};
use crate::ipc::{
    FolderClassificationCounts, RestructureCategoryCount, RestructureConfidenceCounts,
    RestructureMove as IpcMove, RestructurePlan,
};
use crate::pipeline::discovery::FileKind;
use crate::pipeline::restructure::{self, classify, FileForClassify, FolderClassification};
use crate::pipeline::restructure_feedback;
use crate::pipeline::restructure_semantic;

pub(crate) const RESTRUCTURE_PREVIEW_CAP: usize = 5_000;
pub(crate) const LARGE_PLAN_CHUNK: usize = 4_096;

/// Above this scoped-file count, planning streams through the scratch-SQLite rule-cascade path instead of the in-memory semantic (butler) path, which also drops the respect-organized-folders stage. The ceiling follows the memory tier (Low 150,000, Balanced 400,000, High 750,000) because the semantic path costs about 7 KB a file resident. `FILEID_RESTRUCTURE_LARGE_PLAN_THRESHOLD` overrides it for benchmarking.
pub(crate) fn large_plan_stream_threshold_for(tier: crate::platform::MemoryTier) -> i64 {
    match tier {
        crate::platform::MemoryTier::Low => 150_000,
        crate::platform::MemoryTier::Balanced => 400_000,
        crate::platform::MemoryTier::High => 750_000,
    }
}

pub(crate) fn large_plan_stream_threshold() -> i64 {
    std::env::var("FILEID_RESTRUCTURE_LARGE_PLAN_THRESHOLD")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| large_plan_stream_threshold_for(crate::platform::memory_tier()))
}
pub(crate) const STORED_PLAN_VERSION: u8 = 2;

pub(crate) struct StoredPlanHeader {
    pub(crate) version: u8,
    pub(crate) library_root: String,
    pub(crate) total_moves: usize,
}

fileid_json::object!(StoredPlanHeader {
    version: "version",
    library_root: "libraryRoot",
    total_moves: "totalMoves",
});

pub(crate) struct StoredPlanMoveIter {
    reader: BufReader<File>,
    moves_offset: u64,
    total_moves: usize,
    remaining: usize,
    finished: bool,
}

impl StoredPlanMoveIter {
    pub(crate) fn rewind(&mut self) -> crate::util::error::Result<()> {
        self.reader
            .seek(SeekFrom::Start(self.moves_offset))
            .context("rewinding validated restructure plan")?;
        self.remaining = self.total_moves;
        self.finished = false;
        Ok(())
    }
}

impl Iterator for StoredPlanMoveIter {
    type Item = crate::util::error::Result<IpcMove>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }
        let mut line = String::new();
        if self.remaining == 0 {
            self.finished = true;
            return match self.reader.read_line(&mut line) {
                Ok(0) => None,
                Ok(_) => Some(Err(format_err!(
                    "persisted restructure plan contains more moves than declared"
                ))),
                Err(error) => Some(Err(error).context("reading persisted restructure plan")),
            };
        }
        match self.reader.read_line(&mut line) {
            Ok(0) => {
                let missing = self.remaining;
                self.remaining = 0;
                self.finished = true;
                Some(Err(format_err!(
                    "persisted restructure plan ended early ({missing} moves missing)"
                )))
            }
            Ok(_) => {
                self.remaining -= 1;
                Some(
                    fileid_json::from_str(&line).context("decoding persisted restructure move"),
                )
            }
            Err(error) => {
                self.remaining = 0;
                self.finished = true;
                Some(Err(error).context("reading persisted restructure plan"))
            }
        }
    }
}

pub(crate) fn plan_path_in(dir: &std::path::Path, plan_id: &str) -> crate::util::error::Result<PathBuf> {
    let parsed = crate::util::uuid::Uuid::parse_str(plan_id).context("invalid restructure plan ID")?;
    Ok(dir.join(format!("{parsed}.ndjson")))
}

pub(crate) fn reserve_collision_free_destination(
    move_: &mut IpcMove,
    claims: &mut crate::pipeline::restructure_apply::DestinationClaims,
) -> crate::util::error::Result<bool> {
    if ipc_move_is_noop(move_) {
        return Ok(false);
    }
    let reserved = claims.reserve(Path::new(&move_.destination))?;
    if reserved == Path::new(&move_.destination) {
        return Ok(false);
    }
    move_.destination = reserved.to_string_lossy().into_owned();
    Ok(true)
}

pub(crate) fn ipc_move_is_noop(move_: &IpcMove) -> bool {
    restructure::names_the_same_file(Path::new(&move_.source), Path::new(&move_.destination))
}

#[cfg(test)]
pub(crate) fn write_stored_plan_in(
    dir: &std::path::Path,
    library_root: &str,
    moves: impl IntoIterator<Item = crate::util::error::Result<IpcMove>>,
    total_moves: usize,
) -> crate::util::error::Result<(String, Vec<IpcMove>)> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    write_stored_plan_in_with_cancel(dir, library_root, &mut moves.into_iter(), total_moves, &cancel)
}

pub(crate) fn write_stored_plan_in_with_cancel(
    dir: &std::path::Path,
    library_root: &str,
    moves: &mut dyn Iterator<Item = crate::util::error::Result<IpcMove>>,
    total_moves: usize,
    cancel: &std::sync::atomic::AtomicBool,
) -> crate::util::error::Result<(String, Vec<IpcMove>)> {
    ensure!(
        !cancel.load(std::sync::atomic::Ordering::Relaxed),
        "restructure planning cancelled"
    );
    std::fs::create_dir_all(dir)
        .with_context(|| format!("creating restructure plan directory {}", dir.display()))?;
    // Only one plan is actionable in the UI at a time; remove stale spools so repeated planning can't grow engine state without bound.
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if matches!(path.extension().and_then(|e| e.to_str()), Some("ndjson" | "tmp")) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    let plan_id = crate::util::uuid::Uuid::new_v4().to_string();
    let final_path = plan_path_in(dir, &plan_id)?;
    let tmp_path = dir.join(format!("{plan_id}.tmp"));
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp_path)
        .with_context(|| format!("creating restructure plan {}", tmp_path.display()))?;
    let mut writer = BufWriter::new(file);
    fileid_json::to_writer(
        &mut writer,
        &StoredPlanHeader {
            version: STORED_PLAN_VERSION,
            library_root: library_root.to_string(),
            total_moves,
        },
    )?;
    writer.write_all(b"\n")?;
    let mut preview = Vec::with_capacity(RESTRUCTURE_PREVIEW_CAP);
    let write_result = (|| -> crate::util::error::Result<()> {
        let mut written = 0usize;
        let mut destination_claims =
            crate::pipeline::restructure_apply::DestinationClaims::default();
        let mut adjusted_destinations = 0usize;
        for move_ in moves {
            ensure!(
                !cancel.load(std::sync::atomic::Ordering::Relaxed),
                "restructure planning cancelled"
            );
            let mut move_ = move_?;
            if ipc_move_is_noop(&move_) {
                continue;
            }
            if reserve_collision_free_destination(&mut move_, &mut destination_claims)? {
                adjusted_destinations += 1;
            }
            if preview.len() < RESTRUCTURE_PREVIEW_CAP {
                preview.push(move_.clone());
            }
            fileid_json::to_writer(&mut writer, &move_)?;
            writer.write_all(b"\n")?;
            written += 1;
        }
        ensure!(
            written == total_moves,
            "persisted restructure plan declared {total_moves} moves but produced {written}"
        );
        ensure!(
            !cancel.load(std::sync::atomic::Ordering::Relaxed),
            "restructure planning cancelled"
        );
        writer.flush()?;
        writer.get_ref().sync_all()?;
        if adjusted_destinations > 0 {
            fileid_log::info!(
                adjusted_destinations,
                total_moves,
                "[RESTRUCTURE] made planned destinations collision-free"
            );
        }
        Ok(())
    })();
    if let Err(error) = write_result {
        drop(writer);
        let _ = std::fs::remove_file(&tmp_path);
        return Err(error.context("persisting restructure plan"));
    }
    drop(writer);
    std::fs::rename(&tmp_path, &final_path).with_context(|| {
        format!(
            "publishing restructure plan {} -> {}",
            tmp_path.display(),
            final_path.display()
        )
    })?;
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        let _ = std::fs::remove_file(&final_path);
        bail!("restructure planning cancelled");
    }
    Ok((plan_id, preview))
}

#[derive(Debug, Default)]
pub(crate) struct StoredPlanTiers {
    pub(crate) auto: usize,
    pub(crate) review: usize,
    pub(crate) ask: usize,
    pub(crate) unknown: usize,
}

impl StoredPlanTiers {
    pub(crate) fn observe(&mut self, confidence: &str) {
        if confidence.eq_ignore_ascii_case("auto") {
            self.auto += 1;
        } else if confidence.eq_ignore_ascii_case("review") {
            self.review += 1;
        } else if confidence.eq_ignore_ascii_case("ask") {
            self.ask += 1;
        } else {
            self.unknown += 1;
        }
    }

    pub(crate) fn total(&self) -> usize {
        self.auto
            .saturating_add(self.review)
            .saturating_add(self.ask)
            .saturating_add(self.unknown)
    }

    pub(crate) fn as_ipc(&self) -> RestructureConfidenceCounts {
        RestructureConfidenceCounts {
            auto: self.auto as u64,
            review: self.review as u64,
            ask: self.ask as u64,
            unknown: self.unknown as u64,
        }
    }
}


pub(crate) fn open_stored_plan_in(
    dir: &std::path::Path,
    plan_id: &str,
    expected_root: &str,
) -> crate::util::error::Result<(StoredPlanMoveIter, usize)> {
    let path = plan_path_in(dir, plan_id)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x1;
        options.share_mode(FILE_SHARE_READ);
    }
    let file = options
        .open(&path)
        .with_context(|| format!("opening restructure plan {}", path.display()))?;
    let mut reader = BufReader::new(file);
    let mut header_line = String::new();
    ensure!(
        reader
            .read_line(&mut header_line)
            .context("reading persisted restructure plan header")?
            > 0,
        "persisted restructure plan is empty"
    );
    let header: StoredPlanHeader =
        fileid_json::from_str(&header_line).context("decoding restructure plan header")?;
    ensure!(
        header.version == STORED_PLAN_VERSION,
        "stored restructure plan version {} cannot be applied safely by engine version {}; re-plan before applying",
        header.version,
        STORED_PLAN_VERSION
    );
    ensure!(
        roots_equal(&header.library_root, expected_root),
        "restructure plan belongs to a different library root"
    );
    let moves_offset = reader
        .stream_position()
        .context("locating persisted restructure plan moves")?;
    Ok((
        StoredPlanMoveIter {
            reader,
            moves_offset,
            total_moves: header.total_moves,
            remaining: header.total_moves,
            finished: false,
        },
        header.total_moves,
    ))
}


pub(crate) fn roots_equal(left: &str, right: &str) -> bool {
    if left.eq_ignore_ascii_case(right) {
        return true;
    }
    match (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

pub(crate) fn folder_tier(
    folder: &str,
    library_root: &str,
    total: i64,
    top: i64,
) -> &'static str {
    let generic = Path::new(folder)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| !name.is_empty() && crate::pipeline::restructure_respect::is_generic_folder_name(name));
    if generic || total <= 2 {
        "Junk"
    } else if roots_equal(folder, library_root) {
        "Mixed"
    } else if top.saturating_mul(100) >= total.saturating_mul(80) {
        "Anchor"
    } else {
        "Mixed"
    }
}

pub(crate) fn persist_rule_chunk(
    tx: &fileid_sqlite::Transaction<'_>,
    chunk: &mut Vec<FileForClassify>,
    library_root: &Path,
    sequence: &mut i64,
) -> crate::util::error::Result<()> {
    if chunk.is_empty() {
        return Ok(());
    }
    let mut insert_move = tx.prepare_cached(
        "INSERT INTO raw_moves
         (seq,file_id,source,source_folder,destination,category,confidence,reason,content_hash,size_bytes,file_ref,modified_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
    )?;
    let mut insert_stat = tx.prepare_cached(
        "INSERT INTO folder_stats(folder,category,count) VALUES (?1,?2,1)
         ON CONFLICT(folder,category) DO UPDATE SET count=count+1",
    )?;
    let identities: std::collections::HashMap<i64, usize> = chunk
        .iter()
        .enumerate()
        .filter_map(|(idx, file)| file.identity.is_some().then_some((file.file_id, idx)))
        .collect();
    for move_ in classify(chunk, library_root) {
        let identity = identities.get(&move_.file_id).and_then(|&idx| chunk[idx].identity.as_ref());
        let source_folder = move_
            .source
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .to_string_lossy()
            .into_owned();
        insert_stat.execute(fileid_sqlite::params![source_folder, move_.category])?;
        if move_.is_noop() {
            continue;
        }
        insert_move.execute(fileid_sqlite::params![
            *sequence,
            move_.file_id,
            move_.source.to_string_lossy(),
            source_folder,
            move_.destination.to_string_lossy(),
            move_.category,
            move_.confidence.as_str(),
            move_.reason,
            identity.and_then(|identity| identity.content_hash.clone()),
            identity.map(|identity| identity.size_bytes as i64),
            identity.and_then(|identity| identity.file_ref).map(|file_ref| file_ref as i64),
            identity.map(|identity| identity.modified_at),
        ])?;
        *sequence += 1;
    }
    chunk.clear();
    Ok(())
}

// An engine kill mid-plan orphans the `{uuid}.planning.sqlite` scratch DB (the end-of-plan `remove_file` never runs). The sweep in `write_stored_plan_in` runs while the live scratch is open, so stale scratch files are swept here, before a new one exists.
pub(crate) fn sweep_stale_planning_scratch(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".planning.sqlite"))
            {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn plan_large_library_in(
    db: &std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>>,
    library_root: &str,
    dir: &Path,
) -> crate::util::error::Result<RestructurePlan> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    plan_large_library_in_with_cancel(db, library_root, dir, &cancel)
}

pub(crate) fn plan_large_library_in_with_cancel(
    db: &std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>>,
    library_root: &str,
    dir: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> crate::util::error::Result<RestructurePlan> {
    std::fs::create_dir_all(dir)?;
    sweep_stale_planning_scratch(dir);
    let planning_path = dir.join(format!("{}.planning.sqlite", crate::util::uuid::Uuid::new_v4()));
    let result = (|| -> crate::util::error::Result<RestructurePlan> {
        let mut plan_db = fileid_sqlite::Connection::open(&planning_path)?;
        plan_db.execute_batch(
            "PRAGMA journal_mode=OFF;
             PRAGMA synchronous=OFF;
             PRAGMA temp_store=FILE;
             CREATE TABLE raw_moves(
                 seq INTEGER PRIMARY KEY,
                 file_id INTEGER NOT NULL,
                 source TEXT NOT NULL,
                 source_folder TEXT NOT NULL,
                 destination TEXT NOT NULL,
                 category TEXT NOT NULL,
                 confidence TEXT NOT NULL,
                 reason TEXT,
                 content_hash TEXT,
                 size_bytes INTEGER,
                 file_ref INTEGER,
                 modified_at REAL);
             CREATE TABLE folder_stats(
                 folder TEXT NOT NULL,
                 category TEXT NOT NULL,
                 count INTEGER NOT NULL,
                 PRIMARY KEY(folder,category));
             CREATE TABLE folder_tiers(
                 folder TEXT PRIMARY KEY,
                 tier TEXT NOT NULL);",
        )?;

        let page_sql = {
            let source = db.lock();
            plan_files_page_sql(&source)
        };
        let tx = plan_db.transaction()?;
        let bounds = plan_root_bounds(library_root);
        let mut sequence = 0_i64;
        let mut last_id = i64::MIN;
        loop {
            ensure!(
                !cancel.load(std::sync::atomic::Ordering::Relaxed),
                "restructure planning cancelled"
            );
            // Keyset-page the shared connection so a million-file plan doesn't monopolize the single SQLite mutex; each lock holds only while 4,096 compact metadata rows are copied.
            let mut chunk = {
                let source = db.lock();
                let mut stmt = source.prepare_cached(page_sql)?;
                let rows = stmt.query_map(
                    fileid_sqlite::params![
                        &bounds.0,
                        &bounds.1,
                        &bounds.2,
                        last_id,
                        LARGE_PLAN_CHUNK as i64
                    ],
                    plan_row_to_file,
                )?;
                let mut chunk = rows.collect::<fileid_sqlite::Result<Vec<_>>>()?;
                crate::pipeline::naming_context::apply_reviewed_names(&source, &mut chunk);
                chunk
            };
            if chunk.is_empty() {
                break;
            }
            last_id = chunk.last().map_or(last_id, |file| file.file_id);
            let page_was_full = chunk.len() == LARGE_PLAN_CHUNK;
            persist_rule_chunk(
                &tx,
                &mut chunk,
                Path::new(library_root),
                &mut sequence,
            )?;
            if !page_was_full {
                break;
            }
        }
        ensure!(
            !cancel.load(std::sync::atomic::Ordering::Relaxed),
            "restructure planning cancelled"
        );
        tx.commit()?;

        let mut anchor = 0_u32;
        let mut mixed = 0_u32;
        let mut junk = 0_u32;
        {
            let tier_tx = plan_db.transaction()?;
            {
                let mut stats = tier_tx.prepare(
                    "SELECT folder, SUM(count), MAX(count)
                     FROM folder_stats GROUP BY folder ORDER BY folder",
                )?;
                let mut rows = stats.query([])?;
                let mut insert = tier_tx.prepare_cached(
                    "INSERT INTO folder_tiers(folder,tier) VALUES (?1,?2)",
                )?;
                while let Some(row) = rows.next()? {
                    let folder: String = row.get(0)?;
                    let total: i64 = row.get(1)?;
                    let top: i64 = row.get(2)?;
                    let tier = folder_tier(&folder, library_root, total, top);
                    match tier {
                        "Anchor" => anchor = anchor.saturating_add(1),
                        "Mixed" => mixed = mixed.saturating_add(1),
                        _ => junk = junk.saturating_add(1),
                    }
                    insert.execute(fileid_sqlite::params![folder, tier])?;
                }
            }
            tier_tx.commit()?;
        }

        let category_counts = {
            let mut stmt = plan_db.prepare(
                "SELECT r.category, COUNT(*) AS n
                  FROM raw_moves r JOIN folder_tiers t ON t.folder=r.source_folder
                  WHERE t.tier <> 'Anchor'
                  GROUP BY r.category ORDER BY n DESC, r.category ASC",
            )?;
            
            stmt.query_map([], |row| {
                let count: i64 = row.get(1)?;
                Ok(RestructureCategoryCount {
                    category: row.get(0)?,
                    count: count.clamp(0, u32::MAX as i64) as u32,
                })
            })?
            .collect::<fileid_sqlite::Result<Vec<_>>>()?
        };
        let total_moves: i64 = plan_db.query_row(
            "SELECT COUNT(*) FROM raw_moves r
              JOIN folder_tiers t ON t.folder=r.source_folder
              WHERE t.tier <> 'Anchor'",
            [],
            |row| row.get(0),
        )?;
        let confidence_counts = plan_db.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN LOWER(r.confidence)='auto' THEN 1 ELSE 0 END),0),
                COALESCE(SUM(CASE WHEN LOWER(r.confidence)='review' THEN 1 ELSE 0 END),0),
                COALESCE(SUM(CASE WHEN LOWER(r.confidence)='ask' THEN 1 ELSE 0 END),0),
                COALESCE(SUM(CASE WHEN LOWER(r.confidence) NOT IN ('auto','review','ask')
                                  THEN 1 ELSE 0 END),0)
             FROM raw_moves r
             JOIN folder_tiers t ON t.folder=r.source_folder
             WHERE t.tier <> 'Anchor'",
            [],
            |row| {
                Ok(RestructureConfidenceCounts {
                    auto: row.get::<_, i64>(0)?.max(0) as u64,
                    review: row.get::<_, i64>(1)?.max(0) as u64,
                    ask: row.get::<_, i64>(2)?.max(0) as u64,
                    unknown: row.get::<_, i64>(3)?.max(0) as u64,
                })
            },
        )?;
        ensure!(
            confidence_counts
                .auto
                .saturating_add(confidence_counts.review)
                .saturating_add(confidence_counts.ask)
                .saturating_add(confidence_counts.unknown)
                == total_moves.max(0) as u64,
            "large restructure confidence totals do not match the plan"
        );

        let (plan_id, preview) = {
            ensure!(
                !cancel.load(std::sync::atomic::Ordering::Relaxed),
                "restructure planning cancelled"
            );
            let mut stmt = plan_db.prepare(
                "SELECT r.file_id,r.source,r.destination,r.category,t.tier,
                        r.confidence,r.reason,r.content_hash,r.size_bytes,r.file_ref,r.modified_at
                 FROM raw_moves r JOIN folder_tiers t ON t.folder=r.source_folder
                 WHERE t.tier <> 'Anchor'
                 ORDER BY r.source",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(IpcMove {
                    file_id: row.get(0)?,
                    source: row.get(1)?,
                    destination: row.get(2)?,
                    category: row.get(3)?,
                    tier: Some(row.get(4)?),
                    confidence: row.get(5)?,
                    reason: row.get(6)?,
                    content_hash: row.get(7)?,
                    size_bytes: row.get::<_, Option<i64>>(8)?.map(|size| size as u64),
                    file_ref: row.get::<_, Option<i64>>(9)?.map(|file_ref| file_ref as u64),
                    modified_at: row.get(10)?,
                })
            })?;
            write_stored_plan_in_with_cancel(
                dir,
                library_root,
                &mut rows.map(|row| row.map_err(crate::util::error::Error::from)),
                total_moves.max(0) as usize,
                cancel,
            )?
        };

        let truncated = total_moves as usize > RESTRUCTURE_PREVIEW_CAP;
        if !truncated
            && let Ok(path) = plan_path_in(dir, &plan_id) {
                let _ = std::fs::remove_file(path);
            }
        Ok(RestructurePlan {
            library_root: library_root.to_string(),
            plan_id: truncated.then_some(plan_id),
            total_moves: truncated.then_some(total_moves.max(0) as u64),
            truncated,
            moves: preview,
            category_counts,
            confidence_counts: Some(confidence_counts),
            folder_classifications: Some(FolderClassificationCounts {
                anchor_folders: anchor,
                mixed_folders: mixed,
                junk_folders: junk,
            }),
        })
    })();
    let _ = std::fs::remove_file(&planning_path);
    result
}

/// Max embeddings of each modality retained for one restructure plan; every tier is bounded, since "high memory" can't mean unbounded with millions of 2 KiB vectors.
pub(crate) fn embedding_load_cap(tier: crate::platform::MemoryTier) -> usize {
    match tier {
        crate::platform::MemoryTier::Low => 20_000,
        crate::platform::MemoryTier::Balanced => 50_000,
        crate::platform::MemoryTier::High => 100_000,
    }
}

fn load_embeddings_query(
    conn: &fileid_sqlite::Connection,
    sql: &str,
    cap: usize,
    bounds: &(String, String, String),
) -> fileid_sqlite::Result<std::collections::HashMap<i64, Vec<f32>>> {
    let mut out = std::collections::HashMap::new();
    if cap == 0 {
        return Ok(out);
    }
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(fileid_sqlite::params![bounds.0, bounds.1, bounds.2], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
    })?;
    for r in rows {
        if out.len() >= cap {
            break;
        }
        let (id, blob) = r?;
        if !blob.is_empty() && blob.len() % 4 == 0 {
            let v = blob
                .as_chunks::<4>().0.iter()
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            out.insert(id, v);
        }
    }
    Ok(out)
}

/// Streams the image CLIP embeddings into a map, stopping at `cap` so the heavy blob transient never exceeds the memory-tier budget (row-by-row, so at most `cap` decoded vectors are resident).
pub(crate) fn load_capped_embeddings(
    conn: &fileid_sqlite::Connection,
    cap: usize,
    bounds: &(String, String, String),
) -> fileid_sqlite::Result<std::collections::HashMap<i64, Vec<f32>>> {
    load_embeddings_query(
        conn,
        "SELECT ce.file_id, ce.embedding FROM clip_embeddings ce
         JOIN files f ON f.id = ce.file_id
         WHERE f.failed = 0 AND f.kind IN ('image', 'video', 'model')
           AND (?1 = '' OR f.path_text COLLATE NOCASE = ?1
                OR (f.path_text COLLATE NOCASE >= ?2
                    AND f.path_text COLLATE NOCASE < ?3))",
        cap,
        bounds,
    )
}

/// Loads BGE document text embeddings (file_id → 384-d vector) for the doc-content pass; uncapped since documents are a small fraction and the vectors are small.
pub(crate) fn load_text_embeddings(
    conn: &fileid_sqlite::Connection,
    cap: usize,
    bounds: &(String, String, String),
) -> fileid_sqlite::Result<std::collections::HashMap<i64, Vec<f32>>> {
    load_embeddings_query(
        conn,
        "SELECT te.file_id, te.embedding FROM text_embeddings te
         JOIN files f ON f.id = te.file_id
         WHERE f.failed = 0 AND f.kind IN ('doc', 'pdf')
           AND (?1 = '' OR f.path_text COLLATE NOCASE = ?1
                OR (f.path_text COLLATE NOCASE >= ?2
                    AND f.path_text COLLATE NOCASE < ?3))",
        cap,
        bounds,
    )
}

pub(crate) fn absorb_semantic_moves(
    moves: Vec<restructure::ProposedMove>,
    moved: &mut std::collections::HashSet<i64>,
    proposed: &mut Vec<restructure::ProposedMove>,
) {
    for m in &moves {
        moved.insert(m.file_id);
    }
    proposed.extend(moves);
}

/// Why a plan stopped without a result. Each maps to the error event the app shows.
#[derive(Debug)]
pub enum PlanFailure {
    /// The library root is not an absolute path to an existing folder.
    Root,
    Cancelled,
    /// The catalog could not be read.
    Db(crate::util::error::Error),
    /// A paged plan could not be saved.
    Store(crate::util::error::Error),
    Failed(crate::util::error::Error),
}

impl std::fmt::Display for PlanFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanFailure::Root => f.write_str("the library root is not a folder"),
            PlanFailure::Cancelled => f.write_str("restructure planning cancelled"),
            PlanFailure::Db(err) => write!(f, "reading the library failed: {err:#}"),
            PlanFailure::Store(err) => write!(f, "saving the plan failed: {err:#}"),
            PlanFailure::Failed(err) => write!(f, "planning failed: {err:#}"),
        }
    }
}

/// The plan the Organize Folders tab gets for `library_root`: respect stage, semantic passes, rule cascade, learned corrections and folder tiers. The CLI and TUI call this too, so they can never plan differently from the app. A paged plan (`supports_paged_plans` and more than the preview cap) is saved under `plans_dir`, or the engine's state folder when `None`; read it back with [`stored_plan_moves`].
pub fn plan_restructure(
    db: &std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>>,
    library_root: &str,
    supports_paged_plans: bool,
    plans_dir: Option<&Path>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<RestructurePlan, PlanFailure> {
    let cancelled = || cancel.load(std::sync::atomic::Ordering::Relaxed);
    let library_root_path = Path::new(library_root);
    if !library_root_path.is_absolute() || !library_root_path.is_dir() {
        return Err(PlanFailure::Root);
    }
    if cancelled() {
        return Err(PlanFailure::Cancelled);
    }
    let plans_dir = || match plans_dir {
        Some(dir) => Ok(dir.to_path_buf()),
        None => crate::paths::restructure_plans_dir(),
    };
    let remove_stored = |plan_id: Option<&str>| {
        if let Some(plan_id) = plan_id
            && let Ok(dir) = plans_dir()
            && let Ok(path) = plan_path_in(&dir, plan_id)
        {
            let _ = std::fs::remove_file(path);
        }
    };
    if supports_paged_plans {
        let scoped_count = (|| -> crate::util::error::Result<i64> {
            ensure!(!cancelled(), "restructure planning cancelled");
            let conn = db.lock();
            let bounds = plan_root_bounds(library_root);
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM files f WHERE f.failed=0
                 AND (?1='' OR f.path_text COLLATE NOCASE=?1
                      OR (f.path_text COLLATE NOCASE>=?2
                          AND f.path_text COLLATE NOCASE<?3))",
                fileid_sqlite::params![bounds.0, bounds.1, bounds.2],
                |row| row.get(0),
            )?)
        })();
        match scoped_count {
            Ok(count) if count > large_plan_stream_threshold() => {
                let planned = plans_dir()
                    .and_then(|dir| plan_large_library_in_with_cancel(db, library_root, &dir, cancel));
                if cancelled() {
                    if let Ok(plan) = &planned {
                        remove_stored(plan.plan_id.as_deref());
                    }
                    return Err(PlanFailure::Cancelled);
                }
                return planned.map_err(PlanFailure::Failed);
            }
            Ok(_) => {}
            Err(err) => {
                fileid_log::warn!(?err, "counting restructure scope failed");
            }
        }
        if cancelled() {
            return Err(PlanFailure::Cancelled);
        }
    }
    let files = (|| -> crate::util::error::Result<Vec<FileForClassify>> {
        let conn = db.lock();
        let mut stmt = conn.prepare(plan_files_sql(&conn))?;
        let (root, prefix, upper) = plan_root_bounds(library_root);
        let rows = stmt.query_map(fileid_sqlite::params![root, prefix, upper], plan_row_to_file)?;
        let mut files = Vec::new();
        for (index, row) in rows.enumerate() {
            if index % LARGE_PLAN_CHUNK == 0 {
                ensure!(!cancelled(), "restructure planning cancelled");
            }
            files.push(row?);
        }
        into_path_order(&mut files);
        crate::pipeline::naming_context::apply_reviewed_names(&conn, &mut files);
        Ok(files)
    })();
    let files = match files {
        Ok(files) => files,
        Err(_) if cancelled() => return Err(PlanFailure::Cancelled),
        Err(err) => return Err(PlanFailure::Db(err)),
    };

    // Semantic and learn-your-style classification for images with a CLIP embedding (pipeline/restructure_semantic.rs); everything else (and density-clustering noise) falls back to the rule cascade. CLIP embeddings are the heavy transient (~2 KiB each), so the load is capped by memory tier; files past the cap fall through to the rule cascade. Tags are loaded only for the ids kept.
    let embedding_cap = embedding_load_cap(crate::platform::memory_tier());
    let signal_bounds = plan_root_bounds(library_root);
    let signals = (|| -> crate::util::error::Result<(
        std::collections::HashMap<i64, Vec<f32>>,
        std::collections::HashMap<i64, Vec<String>>,
        std::collections::HashMap<i64, Vec<f32>>,
    )> {
        ensure!(!cancelled(), "restructure planning cancelled");
        let conn = db.lock();
        let embeddings = load_capped_embeddings(&conn, embedding_cap, &signal_bounds)?;
        let text_embeddings = load_text_embeddings(&conn, embedding_cap, &signal_bounds)?;
        let mut tags: std::collections::HashMap<i64, Vec<String>> =
            std::collections::HashMap::new();
        // DISTINCT so a tag carried under multiple sources for one file counts ONCE; otherwise c-TF-IDF tf/df double-counts it and skews distinctive_terms group naming.
        let mut tstmt = conn.prepare(
            "SELECT DISTINCT t.file_id, t.tag FROM tags t
             JOIN files f ON f.id = t.file_id
             WHERE t.source IN ('auto','vlm','user') AND f.failed = 0
               AND (?1 = '' OR f.path_text COLLATE NOCASE = ?1
                    OR (f.path_text COLLATE NOCASE >= ?2
                        AND f.path_text COLLATE NOCASE < ?3))
             LIMIT ?4",
        )?;
        let tag_cap = embedding_cap.saturating_mul(8).min(i64::MAX as usize) as i64;
        let trows = tstmt.query_map(
            fileid_sqlite::params![signal_bounds.0, signal_bounds.1, signal_bounds.2, tag_cap],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )?;
        for (index, r) in trows.enumerate() {
            if index % LARGE_PLAN_CHUNK == 0 {
                ensure!(!cancelled(), "restructure planning cancelled");
            }
            let (id, tag) = r?;
            // Load tags for ALL files, not just embedded images: the non-image semantic pass uses them for documents/video/audio too. Tags are short, so this stays cheap.
            tags.entry(id).or_default().push(tag);
        }
        Ok((embeddings, tags, text_embeddings))
    })();
    if cancelled() {
        return Err(PlanFailure::Cancelled);
    }
    let (mut embeddings, mut tags_map, mut text_embeddings) = match signals {
        Ok(v) => v,
        Err(err) => {
            fileid_log::warn!(?err, "signals load failed; proceeding with empty maps");
            (
                std::collections::HashMap::new(),
                std::collections::HashMap::new(),
                std::collections::HashMap::new(),
            )
        }
    };

    // Drain (remove) instead of clone: each file_id is a PK consumed once and both maps are dead afterward, so moving avoids doubling ~100 MB of CLIP blobs on a low-RAM box.
    let identities: std::collections::HashMap<i64, usize> = files
        .iter()
        .enumerate()
        .filter_map(|(idx, f)| f.identity.is_some().then_some((f.file_id, idx)))
        .collect();
    let semantic_files: Vec<restructure_semantic::SemanticFile> = files
        .iter()
        .filter(|f| matches!(f.kind, FileKind::Image | FileKind::Video | FileKind::Model))
        .filter_map(|f| {
            embeddings.remove(&f.file_id).map(|clip| restructure_semantic::SemanticFile {
                file_id: f.file_id,
                source: f.source.clone(),
                clip,
                // Read tags non-destructively: an image the CLIP pass examined but didn't cluster (a density-noise singleton) falls through to the non-image pass, which must still see its tags. Only the heavy CLIP blob is drained.
                tags: tags_map.get(&f.file_id).cloned().unwrap_or_default(),
                time_unix: f.created_unix.unwrap_or(f.modified_unix),
            })
        })
        .collect();

    let mut proposed = Vec::new();
    let mut moved: std::collections::HashSet<i64> = std::collections::HashSet::new();
    // Files a semantic pass examined and deliberately left in place (already home, or well-placed per the stay-put guard), claimed like moved files so the rule cascade doesn't re-propose date-tree moves for content the butler judged organized.
    let mut settled: std::collections::HashSet<i64> = std::collections::HashSet::new();
    // One new-folder-name registry shared across the three semantic passes (image, document, non-image); they target the same library_root, so a shared registry stops two passes minting the same folder and merging unrelated content.
    let mut used_group_names = restructure_semantic::existing_group_names(library_root_path);

    if semantic_files.len() >= 2 {
        // Junk-folder filter mirrors the doc/non-image passes: a Downloads/Desktop/temp dump (or all-digit export artifact) is a place to organize photos OUT of, never a learn-your-style routing target.
        let protos: Vec<_> = restructure_semantic::folder_prototypes(&semantic_files, 4)
            .into_iter()
            .filter(|p| !restructure_semantic::is_junk_prototype_folder(&p.path))
            .collect();
        let moves = restructure_semantic::semantic_classify(&semantic_files, &protos, library_root_path, &mut used_group_names, &mut settled);
        absorb_semantic_moves(moves, &mut moved, &mut proposed);
    }
    if cancelled() {
        return Err(PlanFailure::Cancelled);
    }

    // Document-content pass: cluster documents by their BGE text embedding from `text_embeddings`, far stronger than the filename-token fallback. Docs without an embedding fall through to the bag-of-words pass below; this runs first so it claims the text-bearing docs.
    if restructure_semantic::non_image_enabled() {
        let doc_files: Vec<restructure_semantic::SemanticFile> = files
            .iter()
            .filter(|f| !moved.contains(&f.file_id))
            .filter(|f| matches!(f.kind, FileKind::Doc | FileKind::Pdf))
            .filter_map(|f| {
                text_embeddings.remove(&f.file_id).map(|emb| restructure_semantic::SemanticFile {
                    file_id: f.file_id,
                    source: f.source.clone(),
                    clip: emb,
                    tags: tags_map.get(&f.file_id).cloned().unwrap_or_default(),
                    time_unix: f.created_unix.unwrap_or(f.modified_unix),
                })
            })
            .collect();
        let doc_moves =
            restructure_semantic::classify_documents(&doc_files, library_root_path, &mut used_group_names, &mut settled);
        absorb_semantic_moves(doc_moves, &mut moved, &mut proposed);
    }
    if cancelled() {
        return Err(PlanFailure::Cancelled);
    }

    // Non-image semantic pass: clusters everything the doc and image passes didn't claim (video, audio, docs without an embedding) by a filename+tag bag-of-words signature, so a mixed library groups by content instead of dumping into <Year>. Separately tuned (non_image_profile); the rule cascade catches the remainder. FILEID_RESTRUCTURE_NONIMAGE=0 turns it off.
    if restructure_semantic::non_image_enabled() {
        let non_image_files: Vec<restructure_semantic::SemanticFile> = files
            .iter()
            .filter(|f| !moved.contains(&f.file_id) && !settled.contains(&f.file_id))
            .map(|f| restructure_semantic::SemanticFile {
                file_id: f.file_id,
                source: f.source.clone(),
                clip: Vec::new(),
                tags: tags_map.remove(&f.file_id).unwrap_or_default(),
                time_unix: f.created_unix.unwrap_or(f.modified_unix),
            })
            .collect();
        let ni_moves =
            restructure_semantic::classify_non_image(&non_image_files, library_root_path, &mut used_group_names, &mut settled);
        absorb_semantic_moves(ni_moves, &mut moved, &mut proposed);
    }
    if cancelled() {
        return Err(PlanFailure::Cancelled);
    }

    let rule_files: Vec<FileForClassify> = files
        .iter()
        .filter(|f| !moved.contains(&f.file_id) && !settled.contains(&f.file_id))
        .cloned()
        .collect();
    proposed.extend(classify(&rule_files, library_root_path));
    if cancelled() {
        return Err(PlanFailure::Cancelled);
    }

    // Learn-from-corrections: upgrade planned moves toward a folder the user previously filed similar files into (restructure_feedback, written on each apply). Only raises confidence on moves the planner already produced, never re-routes; runs before the anchor strip so the upgraded confidence reaches the emitted plan.
    restructure_feedback::boost(db, &mut proposed);

    let mut kept_organized_folders = std::collections::HashSet::new();
    let respect_on = !crate::pipeline::restructure_respect::kill_switch_off();
    if respect_on {
        let (kept, untouched) =
            crate::pipeline::restructure_respect::apply(proposed, &files, library_root_path);
        proposed = kept;
        kept_organized_folders = untouched;
    }

    let folder_class = restructure::classify_folders(&proposed, library_root_path);
    // With the respect stage on, every surviving move is one it intends (a format correction or loose-file move), so none of their folders is wholly kept.
    let semantic_action_folders: std::collections::HashSet<PathBuf> = proposed
        .iter()
        .filter(|move_| (respect_on || moved.contains(&move_.file_id)) && !move_.is_noop())
        .filter_map(|move_| move_.source.parent().map(Path::to_path_buf))
        .collect();
    let mut anchor = 0u32;
    let mut mixed = 0u32;
    let mut junk = 0u32;
    let mut tier_by_folder: std::collections::HashMap<PathBuf, &'static str> =
        std::collections::HashMap::with_capacity(folder_class.len());
    for f in &folder_class {
        // A folder with an actionable semantic relocation is not wholly kept in place, even if its proposal histogram classifies Anchor.
        let classification = if matches!(f.classification, FolderClassification::Anchor)
            && semantic_action_folders.contains(&f.source_folder)
        {
            &FolderClassification::Mixed
        } else {
            &f.classification
        };
        let tier_label = match classification {
            FolderClassification::Anchor => {
                anchor += 1;
                "Anchor"
            }
            FolderClassification::Mixed => {
                mixed += 1;
                "Mixed"
            }
            FolderClassification::Junk => {
                junk += 1;
                "Junk"
            }
        };
        tier_by_folder.insert(f.source_folder.clone(), tier_label);
    }
    for folder in kept_organized_folders {
        if let std::collections::hash_map::Entry::Vacant(slot) = tier_by_folder.entry(folder) {
            slot.insert("Anchor");
            anchor += 1;
        }
    }

    // Anchor folders are well-organized with clear names; the macOS reference emits NO proposals for them, and the Keep tile tells the user they're untouched. Drop their moves so the applied plan can never silently relocate a file the UI promised would stay put. Only exact semantic proposals are exempt (exempting their whole source folder also relocated unrelated rule-cascade siblings). The respect stage already drops every move out of an organized folder except format corrections, so the strip only runs when it is off.
    let proposed = if respect_on {
        proposed
    } else {
        restructure::strip_anchor_folder_moves_except(proposed, &folder_class, &moved)
    };
    let proposed: Vec<_> = proposed
        .into_iter()
        .filter(|move_| !move_.is_noop())
        .collect();
    let category_summary = restructure::category_counts(&proposed);
    let mut confidence_tiers = StoredPlanTiers::default();
    for move_ in &proposed {
        confidence_tiers.observe(move_.confidence.as_str());
    }
    let confidence_counts = confidence_tiers.as_ipc();

    let total_moves = proposed.len();
    let moves = proposed.into_iter().map(|m| {
        let tier = m
            .source
            .parent()
            .and_then(|p| tier_by_folder.get(p))
            .map(|s| (*s).to_string());
        let id = identities.get(&m.file_id).and_then(|&idx| files[idx].identity.as_ref());
        IpcMove {
            file_id: m.file_id,
            source: m.source.to_string_lossy().to_string(),
            destination: m.destination.to_string_lossy().to_string(),
            category: m.category,
            tier,
            confidence: m.confidence.as_str().to_string(),
            reason: m.reason,
            content_hash: id.and_then(|i| i.content_hash.clone()),
            size_bytes: id.map(|i| i.size_bytes),
            file_ref: id.and_then(|i| i.file_ref),
            modified_at: id.map(|i| i.modified_at),
        }
    });
    let encoded = if supports_paged_plans && total_moves > RESTRUCTURE_PREVIEW_CAP {
        plans_dir()
            .and_then(|dir| {
                write_stored_plan_in_with_cancel(&dir, library_root, &mut moves.map(Ok), total_moves, cancel)
            })
            .map(|(plan_id, preview)| (Some(plan_id), preview, Some(total_moves as u64), true))
    } else {
        let mut claims = crate::pipeline::restructure_apply::DestinationClaims::default();
        let mut adjusted_destinations = 0usize;
        moves
            .map(|mut move_| -> crate::util::error::Result<IpcMove> {
                ensure!(!cancelled(), "restructure planning cancelled");
                if reserve_collision_free_destination(&mut move_, &mut claims)? {
                    adjusted_destinations += 1;
                }
                Ok(move_)
            })
            .collect::<crate::util::error::Result<Vec<_>>>()
            .map(|moves| {
                if adjusted_destinations > 0 {
                    fileid_log::info!(
                        adjusted_destinations,
                        total_moves,
                        "[RESTRUCTURE] made planned destinations collision-free"
                    );
                }
                (None, moves, None, false)
            })
    };
    let (plan_id, moves, total_moves, truncated) = match encoded {
        Ok(encoded) => encoded,
        Err(_) if cancelled() => return Err(PlanFailure::Cancelled),
        Err(err) => return Err(PlanFailure::Store(err)),
    };
    if cancelled() {
        remove_stored(plan_id.as_deref());
        return Err(PlanFailure::Cancelled);
    }

    Ok(RestructurePlan {
        library_root: library_root.to_string(),
        plan_id,
        total_moves,
        truncated,
        moves,
        category_counts: category_summary
            .into_iter()
            .map(|c| RestructureCategoryCount {
                category: c.category,
                count: c.count,
            })
            .collect(),
        confidence_counts: Some(confidence_counts),
        folder_classifications: Some(FolderClassificationCounts {
            anchor_folders: anchor,
            mixed_folders: mixed,
            junk_folders: junk,
        }),
    })
}

/// Every move of a paged plan [`plan_restructure`] saved under `plans_dir`, in plan order.
pub fn stored_plan_moves(
    plans_dir: &Path,
    plan_id: &str,
    library_root: &str,
) -> crate::util::error::Result<impl Iterator<Item = crate::util::error::Result<IpcMove>>> {
    Ok(open_stored_plan_in(plans_dir, plan_id, library_root)?.0)
}

