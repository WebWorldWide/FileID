//! Model-free library indexer: writes `files` rows and plain-text `doc_text` so FTS works with no ML models. ML columns (tags, CLIP, faces, hashes) are never cleared, so a prior full engine scan's data survives.

use std::io::{IsTerminal, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use fileid_engine::db::zero_byte::{
    ZeroByteObservation, apply_validated_zero_byte_files, finish_zero_byte_mutation,
    validate_zero_byte_files,
};
use fileid_engine::pipeline::discovery::FileKind;
use fileid_engine::util::error::{Context as _, Result, bail};
use fileid_sqlite::{OptionalExtension as _, params};

use fileid_engine::db::name_sort::name_sort_key;
use fileid_engine::pipeline::dbwriter::nfc_path_search;
use fileid_engine::util::path_safety::{stable_path_hash, strip_extended_length};

use crate::context::{Ctx, display_path, print_json, terminal_text};

const TEXT_CAP_BYTES: u64 = 4 * 1024 * 1024;
const DB_BATCH_SIZE: usize = 500;
const MTIME_TOLERANCE_SECS: f64 = 1e-6;

const PRIOR_ROW_SQL: &str = "\
SELECT scanned_at, size_bytes, modified_at, path_hash, path_search, name_sort \
FROM files WHERE path_text = ?1";

const UPSERT_SQL: &str = "\
INSERT INTO files (
    path_text, path_hash, size_bytes, created_at, modified_at, scanned_at,
    kind, extension, has_text, file_ref, path_search, name_sort
)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?12, ?13)
ON CONFLICT(path_text) DO UPDATE SET
    path_hash    = excluded.path_hash,
    path_search  = excluded.path_search,
    name_sort    = excluded.name_sort,
    size_bytes   = excluded.size_bytes,
    created_at   = COALESCE(excluded.created_at, files.created_at),
    modified_at  = excluded.modified_at,
    scanned_at   = excluded.scanned_at,
    kind         = excluded.kind,
    extension    = excluded.extension,
    file_ref     = COALESCE(excluded.file_ref, files.file_ref),
    failed       = 0,
    error_message = NULL,
    has_text     = CASE
                     WHEN ?11 = 1 THEN excluded.has_text
                     WHEN ?9 = 1 THEN 1
                     ELSE files.has_text
                   END
RETURNING id";

struct PriorRow {
    scanned_at: f64,
    size_bytes: i64,
    modified_at: Option<f64>,
    path_hash: i64,
    path_search: Option<String>,
    name_sort: String,
}

enum ScanRecord {
    Zero(ZeroByteObservation),
    Seen {
        path_text: String,
        file_ref: Option<u64>,
        /// Present only when a legacy row has stale or missing `path_hash`, `path_search`, or `name_sort`.
        /// Keeping `path_search` out of the hot `mark_seen` UPDATE avoids firing `files_search_fts_update`
        /// on every unchanged file.
        heal_keys: Option<(i64, String, String)>,
    },
    Changed {
        path_text: String,
        path_hash: i64,
        path_search: String,
        name_sort: String,
        size: u64,
        created: Option<f64>,
        modified: f64,
        kind: &'static str,
        extension: String,
        authoritative_text: bool,
        text: Option<String>,
        file_ref: Option<u64>,
        invalidate_derived: bool,
    },
}

/// The stored `path_text` for a walked path. The walk starts at a canonical
/// root and never follows links, so only the Windows `\\?\` prefix needs
/// removing — no per-file `realpath`.
fn stored_path(path: &Path) -> String {
    strip_extended_length(path).to_string_lossy().into_owned()
}

fn prefix_upper_bound(prefix: &str) -> Option<String> {
    let mut bytes = prefix.as_bytes().to_vec();
    for index in (0..bytes.len()).rev() {
        if bytes[index] != u8::MAX {
            bytes[index] += 1;
            bytes.truncate(index + 1);
            return String::from_utf8(bytes).ok();
        }
    }
    None
}

/// The regular files under `root`, depth first, without following symbolic links below it. Directories
/// `keep_walk_entry` rejects are not entered; a directory or entry that cannot be read comes back as an error
/// with its path.
struct Files {
    pending: Vec<PathBuf>,
    open: Option<(PathBuf, std::fs::ReadDir)>,
}

impl Files {
    fn new(root: &Path) -> Self {
        Self {
            pending: vec![root.to_path_buf()],
            open: None,
        }
    }
}

impl Iterator for Files {
    type Item = Result<PathBuf, (PathBuf, std::io::Error)>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((dir, entries)) = &mut self.open {
                match entries.next() {
                    Some(Ok(entry)) => {
                        let path = entry.path();
                        let file_type = match entry.file_type() {
                            Ok(file_type) => file_type,
                            Err(error) => return Some(Err((path, error))),
                        };
                        if !keep_walk_entry(&path, &entry.file_name().to_string_lossy(), file_type)
                        {
                            continue;
                        }
                        if file_type.is_dir() {
                            self.pending.push(path);
                        } else if file_type.is_file() {
                            return Some(Ok(path));
                        }
                    }
                    Some(Err(error)) => return Some(Err((dir.clone(), error))),
                    None => self.open = None,
                }
                continue;
            }
            let dir = self.pending.pop()?;
            match std::fs::read_dir(&dir) {
                Ok(entries) => self.open = Some((dir, entries)),
                Err(error) => return Some(Err((dir, error))),
            }
        }
    }
}

fn keep_walk_entry(path: &Path, name: &str, file_type: std::fs::FileType) -> bool {
    use fileid_engine::pipeline::discovery::{
        is_ambiguous_build_directory, is_build_marker, is_noise_directory, is_noise_file,
    };
    if file_type.is_dir() {
        if is_noise_directory(name) {
            return false;
        }
        if is_ambiguous_build_directory(name) {
            let has_marker = path.parent().is_some_and(|parent| {
                std::fs::read_dir(parent).is_ok_and(|entries| {
                    entries.flatten().any(|sibling| {
                        sibling.file_type().is_ok_and(|t| t.is_file())
                            && is_build_marker(&sibling.file_name().to_string_lossy())
                    })
                })
            });
            return !has_marker;
        }
        true
    } else if file_type.is_file() {
        !is_noise_file(name)
    } else {
        true
    }
}

fn mark_existing_row_failed(
    conn: &fileid_sqlite::Connection,
    path: &Path,
    message: &str,
) -> Result<usize> {
    let path_text = stored_path(path);
    conn.execute(
        "UPDATE files SET failed = 1, error_message = ?2 WHERE path_text = ?1",
        params![path_text, message],
    )
    .context("mark unreadable existing file as failed")
}

fn soft_hide_missing_rows(
    conn: &fileid_sqlite::Connection,
    root: &Path,
    scan_marker: f64,
) -> Result<u64> {
    let mut lower = stored_path(root).trim_end_matches(['/', '\\']).to_string();
    lower.push(std::path::MAIN_SEPARATOR);
    let Some(upper) = prefix_upper_bound(&lower) else {
        return Ok(0);
    };
    let changed = conn
        .execute(
            "UPDATE files SET failed = 1, \
             error_message = 'File is no longer present under the completed scan root.' \
             WHERE path_text >= ?1 AND path_text < ?2 AND failed = 0 AND scanned_at != ?3",
            params![lower, upper, scan_marker],
        )
        .context("mark missing files after completed scan")?;
    Ok(changed as u64)
}

fn commit_batch(
    conn: &mut fileid_sqlite::Connection,
    batch: &mut Vec<ScanRecord>,
    scan_marker: f64,
) -> Result<(u64, u64, u64)> {
    if batch.is_empty() {
        return Ok((0, 0, 0));
    }
    let mut zero_byte_observations = Vec::new();
    let mut regular_records = Vec::with_capacity(batch.len());
    for record in batch.drain(..) {
        match record {
            ScanRecord::Zero(observation) => zero_byte_observations.push(observation),
            record => regular_records.push(record),
        }
    }
    let zero_byte_validation = validate_zero_byte_files(&zero_byte_observations);
    let rejected_zero_bytes = zero_byte_validation.changed_since_observation;
    let tx = conn.transaction().context("begin scan batch")?;
    let zero_byte_mutation =
        apply_validated_zero_byte_files(&tx, &zero_byte_validation.observations)
            .context("transition observed zero-byte files")?;
    let mut indexed = 0;
    let mut text_indexed = 0;
    let mut dropped_face_persons: Vec<i64> = Vec::new();
    {
        let mut mark_seen = tx
            .prepare(
                "UPDATE files SET scanned_at = ?1, file_ref = COALESCE(?2, file_ref), \
                 failed = 0, error_message = NULL WHERE path_text = ?3",
            )
            .context("prepare unchanged-row update")?;
        let mut mark_seen_heal_keys = tx
            .prepare(
                "UPDATE files SET scanned_at = ?1, file_ref = COALESCE(?2, file_ref), \
                 failed = 0, error_message = NULL, path_hash = ?4, path_search = ?5, \
                 name_sort = ?6 WHERE path_text = ?3",
            )
            .context("prepare unchanged-row key-heal update")?;
        let mut upsert = tx.prepare(UPSERT_SQL).context("prepare files upsert")?;
        let mut del_doc = tx
            .prepare("DELETE FROM doc_text WHERE file_id = ?1")
            .context("prepare doc_text delete")?;
        let mut ins_doc = tx
            .prepare("INSERT INTO doc_text (file_id, text) VALUES (?1, ?2)")
            .context("prepare doc_text insert")?;
        let mut invalidate_file = tx
            .prepare(
                "UPDATE files SET phash = NULL, aesthetic = NULL, has_faces = 0, \
                 has_text = ?2, camera_model = NULL, location_lat = NULL, location_lon = NULL, \
                 content_hash = NULL, vlm_description = NULL, vlm_proposed_name = NULL, \
                 vlm_model = NULL, vlm_analyzed_at = NULL WHERE id = ?1",
            )
            .context("prepare derived-metadata invalidation")?;
        let mut delete_auto_tags = tx
            .prepare("DELETE FROM tags WHERE file_id = ?1 AND source = 'auto'")
            .context("prepare auto-tag invalidation")?;
        let mut delete_faces = tx
            .prepare("DELETE FROM face_prints WHERE file_id = ?1")
            .context("prepare face invalidation")?;
        let mut delete_ocr = tx
            .prepare("DELETE FROM ocr_text WHERE file_id = ?1")
            .context("prepare OCR invalidation")?;
        let mut delete_clip = tx
            .prepare("DELETE FROM clip_embeddings WHERE file_id = ?1")
            .context("prepare CLIP invalidation")?;
        let mut delete_text_embedding = tx
            .prepare("DELETE FROM text_embeddings WHERE file_id = ?1")
            .context("prepare text-embedding invalidation")?;

        for record in regular_records {
            match record {
                ScanRecord::Zero(_) => {
                    unreachable!("zero-byte records were partitioned before the transaction")
                }
                ScanRecord::Seen {
                    path_text,
                    file_ref,
                    heal_keys,
                } => {
                    if let Some((path_hash, path_search, name_sort)) = heal_keys {
                        mark_seen_heal_keys
                            .execute(params![
                                scan_marker,
                                file_ref.map(|value| value as i64),
                                path_text,
                                path_hash,
                                path_search,
                                name_sort,
                            ])
                            .context("mark unchanged file as seen and heal keys")?;
                    } else {
                        mark_seen
                            .execute(params![
                                scan_marker,
                                file_ref.map(|value| value as i64),
                                path_text,
                            ])
                            .context("mark unchanged file as seen")?;
                    }
                }
                ScanRecord::Changed {
                    path_text,
                    path_hash,
                    path_search,
                    name_sort,
                    size,
                    created,
                    modified,
                    kind,
                    extension,
                    authoritative_text,
                    text,
                    file_ref,
                    invalidate_derived,
                } => {
                    let file_id: i64 = upsert
                        .query_row(
                            params![
                                path_text,
                                path_hash,
                                size as i64,
                                created,
                                modified,
                                scan_marker,
                                kind,
                                extension,
                                i64::from(text.is_some()),
                                file_ref.map(|value| value as i64),
                                i64::from(authoritative_text),
                                path_search,
                                name_sort,
                            ],
                            |row| row.get(0),
                        )
                        .context("upsert scanned file")?;
                    if invalidate_derived {
                        invalidate_file
                            .execute(params![file_id, i64::from(text.is_some())])
                            .context("invalidate stale derived file metadata")?;
                        // Only automatic tags are cleared on re-index, never user tags, even when the inode changes at the same path (atomic-save editors); mirrors the engine's source='auto' delete.
                        delete_auto_tags
                            .execute(params![file_id])
                            .context("clear stale automatic tags")?;
                        dropped_face_persons.extend(
                            fileid_engine::db::person_counts::persons_of_files(&tx, &[file_id])?,
                        );
                        delete_faces.execute(params![file_id])?;
                        delete_ocr.execute(params![file_id])?;
                        delete_clip.execute(params![file_id])?;
                        delete_text_embedding.execute(params![file_id])?;
                    }
                    if authoritative_text || invalidate_derived {
                        del_doc
                            .execute(params![file_id])
                            .context("clear prior document text")?;
                    }
                    if let Some(text) = text {
                        ins_doc
                            .execute(params![file_id, text])
                            .context("insert document text")?;
                        text_indexed += 1;
                    }
                    indexed += 1;
                }
            }
        }
    }
    fileid_engine::util::sort::sort(&mut dropped_face_persons);
    dropped_face_persons.dedup();
    fileid_engine::db::person_counts::reconcile(&tx, &dropped_face_persons)?;
    tx.commit().context("commit scan batch")?;
    finish_zero_byte_mutation(zero_byte_mutation);
    Ok((indexed, text_indexed, rejected_zero_bytes))
}

pub fn run(ctx: &Ctx, root: &Path, rescan: bool) -> Result<()> {
    let outcome = scan_folder(ctx, root, rescan);
    if outcome.is_err()
        && let Ok(root_abs) = canonical_root(root)
        && let Ok(conn) = fileid_engine::db::open_writer(&ctx.db)
    {
        let _ = fileid_engine::scan_roots::record_library_root_finished(
            &conn,
            &root_abs,
            now_unix(),
            "failed",
        );
    }
    outcome
}

/// The absolute scan root in the form the engine stores (`C:\…`, never `\\?\C:\…`): a verbatim prefix would be
/// recorded as a separate, network-kind library location and shown to the user.
pub(crate) fn canonical_root(root: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(root).map(|path| strip_extended_length(&path))
}

fn scan_folder(ctx: &Ctx, root: &Path, rescan: bool) -> Result<()> {
    let root_abs =
        canonical_root(root).with_context(|| format!("resolving scan root {}", root.display()))?;
    if !root_abs.is_dir() {
        bail!("scan root is not a directory: {}", root_abs.display());
    }

    let mut conn = fileid_engine::db::open_writer(&ctx.db)
        .with_context(|| format!("opening library db at {}", ctx.db.display()))?;
    let now = now_unix();
    let started = Instant::now();
    fileid_engine::scan_roots::record_library_root_started(&conn, &root_abs, now, None)
        .context("recording the scanned folder")?;

    // Live carriage-return progress only when stderr is a TTY (and not
    // --quiet/--json); otherwise fall back to coarse, non-spammy lines.
    let live = !ctx.quiet && !ctx.json && std::io::stderr().is_terminal();
    if !ctx.quiet && !ctx.json {
        ctx.progress(&format!(
            "{} {}",
            ctx.bold("Scanning"),
            display_path(&root_abs.to_string_lossy())
        ));
    }

    let mut discovered: u64 = 0;
    let mut indexed: u64 = 0;
    let mut skipped: u64 = 0;
    let mut text_indexed: u64 = 0;
    let mut failed: u64 = 0;
    let mut warnings = Vec::new();

    let mut batch = Vec::with_capacity(DB_BATCH_SIZE);
    let mut sel = conn
        .prepare(PRIOR_ROW_SQL)
        .context("prepare existing-row probe")?;

    let mut non_unicode_skipped: u64 = 0;
    let mut text_candidates: u64 = 0;
    for entry in Files::new(&root_abs) {
        let path = match entry {
            Ok(path) => path,
            Err((path, error)) => {
                failed += 1;
                mark_existing_row_failed(
                    &conn,
                    &path,
                    "Model-free scan could not observe this file.",
                )?;
                if warnings.len() < 5 {
                    warnings.push(format!("walk: {}: {error}", path.display()));
                }
                continue;
            }
        };
        let path = path.as_path();
        if fileid_engine::pipeline::discovery::is_non_unicode_path(path) {
            non_unicode_skipped += 1;
            continue;
        }
        let meta = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => {
                failed += 1;
                mark_existing_row_failed(
                    &conn,
                    path,
                    "Model-free scan could not read current file metadata.",
                )?;
                if warnings.len() < 5 {
                    warnings.push(format!("metadata {}: {error}", path.display()));
                }
                continue;
            }
        };
        let size = meta.len();
        if size == 0 {
            // New empty files remain unindexed. An exact-path existing row is
            // transitioned to an inactive zero state by the shared engine helper,
            // preserving its ID and user tags while clearing stale content facts.
            batch.push(ScanRecord::Zero(ZeroByteObservation {
                // The engine keys the row by `observation.path.to_string_lossy()`
                // verbatim, so this must be the SAME stripped form we store as
                // `path_text` (stored_path) — not the raw `\\?\` walk
                // path, which would miss the existing row and leave stale content.
                path: std::path::PathBuf::from(stored_path(path)),
            }));
            // Respect the same batch-flush bound as the main path so a tree of
            // mostly-empty files can't grow the batch without limit.
            if batch.len() >= DB_BATCH_SIZE {
                drop(sel);
                let (batch_indexed, batch_text_indexed, batch_raced) =
                    commit_batch(&mut conn, &mut batch, now)?;
                indexed += batch_indexed;
                text_indexed += batch_text_indexed;
                failed += batch_raced;
                if batch_raced > 0 && warnings.len() < 5 {
                    warnings.push(format!(
                        "{batch_raced} empty file(s) changed while FileID was reading the folder. Scan again to pick them up."
                    ));
                }
                sel = conn
                    .prepare(PRIOR_ROW_SQL)
                    .context("re-prepare existing-row probe")?;
            }
            continue;
        }
        discovered += 1;

        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let kind = FileKind::from_extension(&extension);
        if is_plaintext_ext(&extension) {
            text_candidates += 1;
        }
        let path_text = stored_path(path);
        let path_hash = stable_path_hash(&path_text);
        let path_search = nfc_path_search(&path_text);
        let name_sort = name_sort_key(&path_text);
        let modified = system_time_to_unix(meta.modified().ok());
        let created = system_time_to_unix(meta.created().ok());
        let file_ref = fileid_engine::platform::file_ref_from_metadata(path, &meta);

        let prior: Option<PriorRow> = sel
            .query_row(params![path_text], |row| {
                Ok(PriorRow {
                    scanned_at: row.get(0)?,
                    size_bytes: row.get(1)?,
                    modified_at: row.get(2)?,
                    path_hash: row.get(3)?,
                    path_search: row.get(4)?,
                    name_sort: row.get(5)?,
                })
            })
            .optional()
            .context("query existing file identity")?;
        // Match `discovery.rs`: compare `(size, mtime)` with 1 µs (`1e-6`) tolerance rather than
        // `f64::EPSILON` (smaller than 1 ULP at Unix epoch `1.7e9`). Do not compare `file_ref`
        // here — exFAT/FSKit and SMB synthesize new inodes across remounts, so treating a changed
        // `file_ref` with identical `(size, mtime)` as a content change would wipe derived AI
        // tags, faces, OCR, and embeddings on remount.
        let metadata_matches = prior.as_ref().is_some_and(|prior| {
            prior.size_bytes == size as i64
                && matches!(
                    (prior.modified_at, modified),
                    (Some(prior_mod), Some(current_mod))
                        if (prior_mod - current_mod).abs() < MTIME_TOLERANCE_SECS
                )
        });
        let unchanged = !rescan
            && prior.as_ref().is_some_and(|prior| {
                metadata_matches && modified.is_some_and(|current| prior.scanned_at >= current)
            });
        let invalidate_derived = prior.is_some() && !metadata_matches;

        if unchanged {
            skipped += 1;
            let needs_key_heal = prior.as_ref().is_some_and(|prior| {
                prior.path_hash != path_hash
                    || prior.path_search.as_deref() != Some(path_search.as_ref())
                    || prior.name_sort != name_sort
            });
            let heal_keys =
                needs_key_heal.then(|| (path_hash, path_search.into_owned(), name_sort));
            batch.push(ScanRecord::Seen {
                path_text,
                file_ref,
                heal_keys,
            });
        } else {
            let authoritative_text = is_plaintext_ext(&extension);
            let text = match extract_plaintext(&extension, size, path) {
                Ok(text) => text,
                Err(error) => {
                    failed += 1;
                    if prior.is_some() {
                        conn.execute(
                            "UPDATE files SET failed = 1, error_message = ?2 WHERE path_text = ?1",
                            params![
                                path_text,
                                "Model-free scan could not read current file content."
                            ],
                        )
                        .context("mark unreadable existing file content as failed")?;
                    }
                    if warnings.len() < 5 {
                        warnings.push(format!("{error:#}"));
                    }
                    continue;
                }
            };
            let stored_modified = if metadata_matches {
                prior
                    .as_ref()
                    .and_then(|p| p.modified_at)
                    .or(modified)
                    .unwrap_or(now)
            } else {
                modified.unwrap_or(now)
            };
            let path_search = path_search.into_owned();
            batch.push(ScanRecord::Changed {
                path_text,
                path_hash,
                path_search,
                name_sort,
                size,
                created,
                modified: stored_modified,
                kind: kind.as_str(),
                extension,
                authoritative_text,
                text,
                file_ref,
                invalidate_derived,
            });
        }

        if batch.len() >= DB_BATCH_SIZE {
            drop(sel);
            let (batch_indexed, batch_text_indexed, batch_raced) =
                commit_batch(&mut conn, &mut batch, now)?;
            indexed += batch_indexed;
            text_indexed += batch_text_indexed;
            failed += batch_raced;
            if batch_raced > 0 && warnings.len() < 5 {
                warnings.push(format!(
                    "{batch_raced} empty file(s) changed while FileID was reading the folder. Scan again to pick them up."
                ));
            }
            sel = conn
                .prepare(PRIOR_ROW_SQL)
                .context("re-prepare existing-row probe")?;
        }

        let processed = discovered;
        if live && processed.is_multiple_of(32) {
            let mut err = std::io::stderr();
            let _ = write!(
                err,
                "\r  {} {indexed} indexed · {text_indexed} text · {skipped} unchanged\x1b[K",
                ctx.dim("scanning…")
            );
            let _ = err.flush();
        } else if !live && !ctx.quiet && !ctx.json && processed.is_multiple_of(2000) {
            ctx.progress(&format!("  processed {processed} files…"));
        }
    }
    drop(sel);
    let (batch_indexed, batch_text_indexed, batch_raced) =
        commit_batch(&mut conn, &mut batch, now)?;
    indexed += batch_indexed;
    text_indexed += batch_text_indexed;
    failed += batch_raced;
    if batch_raced > 0 && warnings.len() < 5 {
        warnings.push(format!(
            "{batch_raced} empty file(s) changed while FileID was reading the folder. Scan again to pick them up."
        ));
    }
    if non_unicode_skipped > 0 && warnings.len() < 5 {
        warnings.push(format!(
            "{non_unicode_skipped} file(s) with names that are not valid Unicode were skipped."
        ));
    }
    if failed == 0 {
        if fileid_engine::scan_roots::scan_root_reachable(&root_abs) {
            soft_hide_missing_rows(&conn, &root_abs, now)?;
        } else if warnings.len() < 5 {
            warnings.push(
                "The scan root is empty or not mounted, so indexed files under it were kept."
                    .to_string(),
            );
        }
    }

    fileid_engine::scan_roots::record_library_root_finished(
        &conn,
        &root_abs,
        now_unix(),
        if failed == 0 { "completed" } else { "failed" },
    )
    .context("recording the scan result")?;

    if live {
        let _ = write!(std::io::stderr(), "\r\x1b[K");
        let _ = std::io::stderr().flush();
    }

    let elapsed = started.elapsed();
    if ctx.json {
        print_json(&fileid_json::json!({
            "command": "scan",
            "root": root_abs.to_string_lossy(),
            "discovered": discovered,
            "indexed": indexed,
            "skipped": skipped,
            "textIndexed": text_indexed,
            "failed": failed,
            "warnings": warnings,
            "durationMs": elapsed.as_millis() as u64,
        }));
    } else {
        let secs = elapsed.as_secs_f64();
        let rate = if secs > 0.0 {
            format!("  ·  {:.0} files/s", discovered as f64 / secs)
        } else {
            String::new()
        };
        if failed > 0 {
            println!(
                "{}",
                ctx.bold("Scan complete (partial — some files were unreadable).")
            );
        } else {
            println!("{}", ctx.bold("Scan complete."));
        }
        println!(
            "  Root:         {}",
            display_path(root_abs.to_string_lossy().as_ref())
        );
        println!(
            "  Indexed:      {indexed}  {}",
            ctx.dim(&format!("({discovered} found, {skipped} unchanged)"))
        );
        println!(
            "  Text-indexed: {text_indexed} {}",
            ctx.dim("(full-text search)")
        );
        println!("  Duration:     {secs:.2}s{rate}");
        if failed > 0 {
            println!("  Failed:       {failed}");
        }
        for warning in &warnings {
            println!("  Note:         {}", terminal_text(warning));
        }
        if indexed > 0 {
            println!("  Search it:    {}", ctx.bold("fileid search \"<words>\""));
        }
        println!(
            "  Add AI tags · faces · visual search: {}",
            ctx.bold("fileid scan --models")
        );
        if text_candidates == 0 {
            println!(
                "  {}",
                ctx.dim(
                    "note: no plain-text files here; image tags/faces need an AI scan (`--models`)"
                )
            );
        }
    }
    if failed > 0 {
        return Err(PartialScan { failed }.into());
    }
    Ok(())
}

/// Committed scan that skipped unreadable files or directories. `main` maps it to exit code 3 (rsync-style) so scripts can tell a usable partial index from a failed scan.
#[derive(Debug)]
pub struct PartialScan {
    pub failed: u64,
}

impl std::fmt::Display for PartialScan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "scan completed partially: {} file or traversal error(s); indexed results were committed",
            self.failed
        )
    }
}

impl std::error::Error for PartialScan {}

fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn system_time_to_unix(t: Option<SystemTime>) -> Option<f64> {
    t.and_then(|st| st.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
}

/// Read a small plain-text file as lossy UTF-8 for FTS indexing. Binary
/// documents (docx/pdf/…) return None — their extractors live in the engine.
fn extract_plaintext(ext: &str, size: u64, path: &Path) -> Result<Option<String>> {
    if size > TEXT_CAP_BYTES || !is_plaintext_ext(ext) {
        return Ok(None);
    }
    let bytes =
        std::fs::read(path).with_context(|| format!("read plaintext {}", path.display()))?;
    let text = fileid_engine::pipeline::doc_extract::decode_text(&bytes);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_string()))
    }
}

fn is_plaintext_ext(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "md" | "markdown" | "rst" | "org" | "adoc" | "tex" | "bib"
            | "log" | "csv" | "tsv" | "json" | "yaml" | "yml" | "toml" | "ini"
            | "cfg" | "conf" | "xml" | "html" | "htm" | "css" | "svg"
            // source code (mirrors the engine's FileKind::Doc code set)
            | "swift" | "py" | "rb" | "js" | "jsx" | "ts" | "tsx" | "java" | "kt"
            | "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "cs" | "go" | "rs"
            | "php" | "sh" | "bash" | "zsh" | "sql" | "scala" | "m" | "mm" | "r"
            | "jl" | "lua" | "dart" | "vue" | "pl" | "pm" | "ps1"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    type DerivedState = (
        i64,
        Option<i64>,
        Option<Vec<u8>>,
        Option<String>,
        i64,
        i64,
        i64,
        i64,
        i64,
    );
    type ZeroDormantState = (i64, i64, i64, Option<i64>, Option<Vec<u8>>, Option<String>);

    /// `path_text` the scan stores for a test path under the (symlinked on
    /// macOS) temp dir.
    fn stored_path(path: &Path) -> String {
        super::stored_path(&std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
    }

    fn test_layout(name: &str) -> (PathBuf, PathBuf, Ctx) {
        let temp = std::env::temp_dir().join(format!(
            "fileid-cli-scan-{name}-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let root = temp.join("root");
        std::fs::create_dir_all(&root).unwrap();
        let db = temp.join("fileid.sqlite");
        let ctx = Ctx {
            json: true,
            quiet: true,
            color: false,
            color_allowed: false,
            db: db.clone(),
            db_explicit: true,
        };
        (temp, root, ctx)
    }

    /// A CLI scan must key rows exactly like the engine: an app rescan after a
    /// CLI scan otherwise misses every row whose `path_hash` differs (on Linux,
    /// any path with an uppercase letter) and marks it failed. `path_search`
    /// must carry the NFC form the app's search queries.
    #[test]
    fn scan_keys_rows_like_the_engine_and_heals_older_rows() {
        let (temp, root, ctx) = test_layout("engine-keys");
        let path = root.join("Mixed CASE Cafe\u{301}.TXT");
        std::fs::write(&path, "hello").unwrap();
        let read = || {
            let conn = fileid_engine::db::open_read(&ctx.db).unwrap();
            conn.query_row(
                "SELECT path_text, path_hash, path_search FROM files",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .unwrap()
        };
        let expect_engine_keys = |(text, hash, search): (String, i64, Option<String>)| {
            assert_eq!(text, stored_path(&path));
            assert_eq!(hash, stable_path_hash(&text));
            assert_eq!(search.as_deref(), Some(nfc_path_search(&text).as_ref()));
            assert!(search.unwrap().contains("Caf\u{e9}"));
            if cfg!(target_os = "linux") {
                assert_ne!(hash, stable_path_hash(&text.to_ascii_lowercase()));
            }
        };

        run(&ctx, &root, false).unwrap();
        expect_engine_keys(read());

        fileid_engine::db::open_writer(&ctx.db)
            .unwrap()
            .execute("UPDATE files SET path_hash = 0, path_search = NULL", [])
            .unwrap();
        run(&ctx, &root, false).unwrap();
        expect_engine_keys(read());
        std::fs::remove_dir_all(temp).ok();
    }

    #[test]
    fn changed_file_invalidates_derived_data_while_preserving_user_tags() {
        let (temp, root, ctx) = test_layout("changed-invalidates");
        let path = root.join("same.txt");
        std::fs::write(&path, "old!").unwrap();
        run(&ctx, &root, false).unwrap();

        let old_ref = fileid_engine::platform::file_ref(&path).unwrap_or(0);
        std::fs::rename(&path, temp.join("held.txt")).unwrap();
        std::fs::write(&path, "new!").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        let modified = system_time_to_unix(meta.modified().ok()).unwrap();
        {
            let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
            // Simulate a file whose mtime changed (5 seconds older in the DB).
            conn.execute(
                "UPDATE files SET size_bytes = ?1, modified_at = ?2, scanned_at = ?3, file_ref = ?4, \
                 failed = 1, error_message = 'missing', phash = 123, has_faces = 1, \
                 content_hash = x'0102', vlm_description = 'old caption' WHERE path_text = ?5",
                params![
                    meta.len() as i64,
                    modified - 5.0,
                    modified + 100.0,
                    old_ref as i64,
                    stored_path(&path)
                ],
            )
            .unwrap();
            let file_id: i64 = conn
                .query_row(
                    "SELECT id FROM files WHERE path_text = ?1",
                    params![stored_path(&path)],
                    |row| row.get(0),
                )
                .unwrap();
            conn.execute(
                "INSERT INTO tags(file_id, tag, source) VALUES (?1, 'old-auto', 'auto'), (?1, 'old-user', 'user')",
                params![file_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO persons(name, file_count, created_at) VALUES ('Old person', 1, 1)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO face_prints(file_id, person_id, print_data, bbox) VALUES (?1, 1, x'00', '0,0,1,1')",
                params![file_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO ocr_text(file_id, text) VALUES (?1, 'old OCR')",
                params![file_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO clip_embeddings(file_id, embedding, model) VALUES (?1, x'00', 'old')",
                params![file_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO text_embeddings(file_id, embedding, model) VALUES (?1, x'00', 'old')",
                params![file_id],
            )
            .unwrap();
        }

        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let (new_ref, text): (i64, String) = conn
            .query_row(
                "SELECT f.file_ref, d.text FROM files f \
                 JOIN doc_text d ON d.file_id = f.id WHERE f.path_text = ?1",
                params![stored_path(&path)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_ne!(new_ref, old_ref as i64);
        assert_eq!(text, "new!");
        let state: DerivedState = conn
            .query_row(
                "SELECT failed, phash, content_hash, vlm_description, \
                 (SELECT COUNT(*) FROM tags WHERE file_id = files.id), \
                 (SELECT COUNT(*) FROM face_prints WHERE file_id = files.id), \
                 (SELECT COUNT(*) FROM ocr_text WHERE file_id = files.id), \
                 (SELECT COUNT(*) FROM clip_embeddings WHERE file_id = files.id), \
                 (SELECT COUNT(*) FROM text_embeddings WHERE file_id = files.id) \
                 FROM files WHERE path_text = ?1",
                params![stored_path(&path)],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                    ))
                },
            )
            .unwrap();
        // One tag survives (the user tag); only the auto tag is cleared.
        assert_eq!(state, (0, None, None, None, 1, 0, 0, 0, 0));
        let surviving: Vec<(String, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT t.tag, t.source FROM tags t \
                     JOIN files f ON f.id = t.file_id WHERE f.path_text = ?1 ORDER BY t.tag",
                )
                .unwrap();
            stmt.query_map(params![stored_path(&path)], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
        };
        assert_eq!(
            surviving,
            vec![("old-user".to_string(), "user".to_string())]
        );
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn remount_file_ref_change_with_same_metadata_preserves_derived_ai_data() {
        let (temp, root, ctx) = test_layout("exfat-remount");
        let path = root.join("photo.jpg");
        std::fs::write(&path, b"photo-bytes").unwrap();
        run(&ctx, &root, false).unwrap();

        let meta = std::fs::metadata(&path).unwrap();
        let current_ref =
            fileid_engine::platform::file_ref_from_metadata(&path, &meta).unwrap_or(0);
        let synthetic_prior_ref = (current_ref ^ 0x55aa_55aa) as i64;
        let modified = system_time_to_unix(meta.modified().ok()).unwrap();
        {
            let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
            conn.execute(
                "UPDATE files SET size_bytes = ?1, modified_at = ?2, scanned_at = ?3, file_ref = ?4, \
                 phash = 123, has_faces = 1, content_hash = x'0102', vlm_description = 'sunset' \
                 WHERE path_text = ?5",
                params![
                    meta.len() as i64,
                    modified,
                    modified + 100.0,
                    synthetic_prior_ref,
                    stored_path(&path)
                ],
            )
            .unwrap();
            let file_id: i64 = conn
                .query_row(
                    "SELECT id FROM files WHERE path_text = ?1",
                    params![stored_path(&path)],
                    |row| row.get(0),
                )
                .unwrap();
            conn.execute(
                "INSERT INTO tags(file_id, tag, source) VALUES (?1, 'beach', 'auto'), (?1, 'favorite', 'user')",
                params![file_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO persons(name, file_count, created_at) VALUES ('Alice', 1, 1)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO face_prints(file_id, person_id, print_data, bbox) VALUES (?1, 1, x'00', '0,0,1,1')",
                params![file_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO ocr_text(file_id, text) VALUES (?1, 'sign text')",
                params![file_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO clip_embeddings(file_id, embedding, model) VALUES (?1, x'00', 'clip')",
                params![file_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO text_embeddings(file_id, embedding, model) VALUES (?1, x'00', 'text')",
                params![file_id],
            )
            .unwrap();
        }

        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let refreshed_ref: Option<i64> = conn
            .query_row(
                "SELECT file_ref FROM files WHERE path_text = ?1",
                params![stored_path(&path)],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(refreshed_ref, Some(current_ref as i64));
        let state: DerivedState = conn
            .query_row(
                "SELECT failed, phash, content_hash, vlm_description, \
                 (SELECT COUNT(*) FROM tags WHERE file_id = files.id), \
                 (SELECT COUNT(*) FROM face_prints WHERE file_id = files.id), \
                 (SELECT COUNT(*) FROM ocr_text WHERE file_id = files.id), \
                 (SELECT COUNT(*) FROM clip_embeddings WHERE file_id = files.id), \
                 (SELECT COUNT(*) FROM text_embeddings WHERE file_id = files.id) \
                 FROM files WHERE path_text = ?1",
                params![stored_path(&path)],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(
            state,
            (
                0,
                Some(123),
                Some(vec![1u8, 2u8]),
                Some("sunset".to_string()),
                2,
                1,
                1,
                1,
                1,
            )
        );
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn one_ulp_timestamp_drift_is_treated_as_unchanged_and_preserves_derived_data() {
        let (temp, root, ctx) = test_layout("ulp-tolerance");
        let path = root.join("photo.jpg");
        std::fs::write(&path, b"photo-bytes").unwrap();
        run(&ctx, &root, false).unwrap();

        let meta = std::fs::metadata(&path).unwrap();
        let modified = system_time_to_unix(meta.modified().ok()).unwrap();
        // 5e-7s is ~2 ULPs at Unix epoch 1.7e9 (far larger than f64::EPSILON = 2.2e-16)
        // yet well within the engine's 1e-6s tolerance.
        let drifted = modified + 5e-7;
        assert!((drifted - modified).abs() > f64::EPSILON);
        assert!((drifted - modified).abs() < MTIME_TOLERANCE_SECS);
        {
            let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
            // Update `modified_at` first so `catalog_invalidate` fires during fixture setup,
            // then populate derived AI fields to verify the subsequent scan preserves them.
            conn.execute(
                "UPDATE files SET modified_at = ?1, scanned_at = ?2 WHERE path_text = ?3",
                params![drifted, modified + 100.0, stored_path(&path)],
            )
            .unwrap();
            conn.execute(
                "UPDATE files SET phash = 777, content_hash = x'aabb', vlm_description = 'kept' \
                 WHERE path_text = ?1",
                params![stored_path(&path)],
            )
            .unwrap();
            let file_id: i64 = conn
                .query_row(
                    "SELECT id FROM files WHERE path_text = ?1",
                    params![stored_path(&path)],
                    |row| row.get(0),
                )
                .unwrap();
            conn.execute(
                "INSERT INTO clip_embeddings(file_id, embedding, model) VALUES (?1, x'00', 'clip')",
                params![file_id],
            )
            .unwrap();
        }

        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let preserved: (Option<i64>, Option<Vec<u8>>, Option<String>, i64) = conn
            .query_row(
                "SELECT phash, content_hash, vlm_description, \
                 (SELECT COUNT(*) FROM clip_embeddings WHERE file_id = files.id) \
                 FROM files WHERE path_text = ?1",
                params![stored_path(&path)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(
            preserved,
            (
                Some(777),
                Some(vec![0xaa, 0xbb]),
                Some("kept".to_string()),
                1,
            )
        );
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn unchanged_rescan_skips_fts_update_trigger_and_populates_name_sort() {
        let (temp, root, ctx) = test_layout("fts-churn-and-name-sort");
        let path = root.join("IMG_0010.txt");
        std::fs::write(&path, "hello").unwrap();
        run(&ctx, &root, false).unwrap();

        let stored = stored_path(&path);
        let expected_sort = name_sort_key(&stored);
        {
            let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
            let actual_sort: String = conn
                .query_row(
                    "SELECT name_sort FROM files WHERE path_text = ?1",
                    params![stored],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(actual_sort, expected_sort);
            conn.execute_batch(
                "CREATE TABLE path_search_updates (id INTEGER PRIMARY KEY AUTOINCREMENT, file_id INTEGER); \
                 CREATE TRIGGER count_path_search_updates AFTER UPDATE OF path_search ON files BEGIN \
                   INSERT INTO path_search_updates (file_id) VALUES (new.id); \
                 END;",
            )
            .unwrap();
        }

        // Unchanged rescan must NOT touch `path_search` (zero FTS5 trigger churn).
        run(&ctx, &root, false).unwrap();
        {
            let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
            let updates: i64 = conn
                .query_row("SELECT COUNT(*) FROM path_search_updates", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(
                updates, 0,
                "unchanged rescan must not fire path_search UPDATE trigger"
            );

            // Legacy row with missing name_sort gets healed once.
            conn.execute("UPDATE files SET name_sort = ''", []).unwrap();
        }
        run(&ctx, &root, false).unwrap();
        {
            let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
            let healed_sort: String = conn
                .query_row(
                    "SELECT name_sort FROM files WHERE path_text = ?1",
                    params![stored],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(healed_sort, expected_sort);
        }
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn zero_byte_rescan_dormants_then_restores_same_row_without_stale_content() {
        let (temp, root, ctx) = test_layout("zero-byte-lifecycle");
        let path = root.join("report.txt");
        std::fs::write(&path, "original report").unwrap();
        let original_modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        run(&ctx, &root, false).unwrap();

        let original_id;
        {
            let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
            original_id = conn
                .query_row(
                    "SELECT id FROM files WHERE path_text = ?1",
                    params![stored_path(&path)],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap();
            conn.execute(
                "UPDATE files SET phash = 9, aesthetic = 0.5, has_faces = 1, has_text = 1, \
                 camera_model = 'camera', location_lat = 1, location_lon = 2, content_hash = x'01', \
                 vlm_description = 'stale caption', vlm_proposed_name = 'stale name', \
                 vlm_model = 'stale model', vlm_analyzed_at = 4 WHERE id = ?1",
                params![original_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO tags(file_id, tag, source) VALUES \
                 (?1, 'auto-tag', 'auto'), (?1, 'vlm-tag', 'vlm'), (?1, 'user-tag', 'user')",
                params![original_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO persons(id, name, file_count, created_at) VALUES (8, 'Person', 1, 1)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO face_prints(id, file_id, person_id, print_data, bbox, face_quality) \
                 VALUES (12, ?1, 8, x'00', '0,0,1,1', 0.8)",
                params![original_id],
            )
            .unwrap();
            conn.execute(
                "UPDATE persons SET representative_face_id = 12 WHERE id = 8",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO ocr_text(file_id, text) VALUES (?1, 'stale OCR')",
                params![original_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO clip_embeddings(file_id, embedding, model) VALUES (?1, x'00', 'clip')",
                params![original_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO text_embeddings(file_id, embedding, model) VALUES (?1, x'00', 'text')",
                params![original_id],
            )
            .unwrap();
        }

        std::fs::write(&path, b"").unwrap();
        run(&ctx, &root, false).unwrap();
        {
            let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
            let state: ZeroDormantState = conn
                .query_row(
                    "SELECT id, size_bytes, failed, phash, content_hash, vlm_description \
                     FROM files WHERE path_text = ?1",
                    params![stored_path(&path)],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ))
                    },
                )
                .unwrap();
            assert_eq!(state, (original_id, 0, 1, None, None, None));
            let tags: Vec<(String, String)> = conn
                .prepare("SELECT tag, source FROM tags WHERE file_id = ?1 ORDER BY tag")
                .unwrap()
                .query_map(params![original_id], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(tags, vec![("user-tag".to_string(), "user".to_string())]);
            for table in [
                "face_prints",
                "ocr_text",
                "doc_text",
                "clip_embeddings",
                "text_embeddings",
            ] {
                let count: i64 = conn
                    .query_row(
                        &format!("SELECT COUNT(*) FROM {table} WHERE file_id = ?1"),
                        params![original_id],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(count, 0, "{table}");
            }
            for (fts, term) in [("ocr_fts", "stale"), ("doc_fts", "original")] {
                let hits: i64 = conn
                    .query_row(
                        &format!("SELECT COUNT(*) FROM {fts} WHERE {fts} MATCH ?1"),
                        [term],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(hits, 0, "{fts}");
            }
            let person: (i64, Option<i64>) = conn
                .query_row(
                    "SELECT file_count, representative_face_id FROM persons WHERE id = 8",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(person, (0, None));
        }

        std::fs::write(&path, "restored report").unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(original_modified))
            .unwrap();
        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let restored: (i64, i64, i64, String) = conn
            .query_row(
                "SELECT f.id, f.size_bytes, f.failed, d.text FROM files f \
                 JOIN doc_text d ON d.file_id = f.id WHERE f.path_text = ?1",
                params![stored_path(&path)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(
            restored,
            (original_id, 15, 0, "restored report".to_string())
        );
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn zero_byte_growth_race_is_partial_and_preserves_the_active_row() {
        let (temp, root, ctx) = test_layout("zero-byte-race");
        let path = root.join("race.txt");
        std::fs::write(&path, b"").unwrap();
        let mut conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        conn.execute(
            "INSERT INTO files(path_text, path_hash, size_bytes, scanned_at, kind, extension) \
             VALUES (?1, 1, 20, 1, 'doc', 'txt')",
            params![stored_path(&path)],
        )
        .unwrap();
        std::fs::write(&path, "grew after discovery").unwrap();
        let mut batch = vec![ScanRecord::Zero(ZeroByteObservation { path: path.clone() })];
        let result = commit_batch(&mut conn, &mut batch, 2.0).unwrap();
        assert_eq!(result, (0, 0, 1));
        let state: (i64, i64, f64) = conn
            .query_row(
                "SELECT size_bytes, failed, scanned_at FROM files",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(state, (20, 0, 1.0));
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn a_changed_file_drops_its_faces_and_recounts_its_people() {
        let (temp, root, ctx) = test_layout("changed-faces");
        let photo = root.join("photo.jpg");
        std::fs::write(&photo, b"edited photo").unwrap();
        let mut conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        conn.execute(
            "INSERT INTO files(id, path_text, path_hash, size_bytes, scanned_at, kind, extension) \
             VALUES (1, ?1, 1, 5, 1, 'image', 'jpg'), (2, '/elsewhere/other.jpg', 2, 5, 1, 'image', 'jpg')",
            params![stored_path(&photo)],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO persons(id,created_at,representative_face_id,file_count) VALUES(1,0,1,2),(2,0,3,1);
             INSERT INTO face_prints(id,file_id,person_id,print_data,bbox) VALUES(1,1,1,X'00','[]'),(2,2,1,X'00','[]'),(3,1,2,X'00','[]');",
        )
        .unwrap();
        let path_text = stored_path(&photo);
        let path_search = nfc_path_search(&path_text).into_owned();
        let name_sort = name_sort_key(&path_text);
        let mut batch = vec![ScanRecord::Changed {
            path_hash: stable_path_hash(&path_text),
            path_text,
            path_search,
            name_sort,
            size: 12,
            created: None,
            modified: 3.0,
            kind: "image",
            extension: "jpg".into(),
            authoritative_text: false,
            text: None,
            file_ref: fileid_engine::platform::file_ref(&photo),
            invalidate_derived: true,
        }];

        commit_batch(&mut conn, &mut batch, 2.0).unwrap();

        let mut stmt = conn
            .prepare("SELECT id, file_count, representative_face_id FROM persons ORDER BY id")
            .unwrap();
        let persons: Vec<(i64, i64, Option<i64>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(persons, vec![(1, 1, Some(2)), (2, 0, None)]);
        drop(stmt);
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn zero_and_regular_records_share_one_transaction() {
        let (temp, root, ctx) = test_layout("zero-byte-atomic");
        let zero = root.join("zero.txt");
        let regular = root.join("regular.txt");
        std::fs::write(&zero, b"").unwrap();
        std::fs::write(&regular, "regular").unwrap();
        let mut conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        conn.execute(
            "INSERT INTO files(id, path_text, path_hash, size_bytes, scanned_at, kind, extension) \
             VALUES (1, ?1, 1, 20, 1, 'doc', 'txt'), (2, ?2, 2, 7, 1, 'doc', 'txt')",
            params![stored_path(&zero), stored_path(&regular)],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tags(file_id, tag, source) VALUES (1, 'old-auto', 'auto')",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "CREATE TRIGGER reject_regular_update BEFORE UPDATE ON files \
             WHEN old.id = 2 BEGIN SELECT RAISE(ABORT, 'injected regular failure'); END;",
        )
        .unwrap();
        let mut batch = vec![
            ScanRecord::Zero(ZeroByteObservation { path: zero.clone() }),
            ScanRecord::Seen {
                path_text: stored_path(&regular),
                file_ref: fileid_engine::platform::file_ref(&regular),
                heal_keys: None,
            },
        ];
        assert!(commit_batch(&mut conn, &mut batch, 2.0).is_err());
        let zero_state: (i64, i64, i64) = conn
            .query_row(
                "SELECT size_bytes, failed, (SELECT COUNT(*) FROM tags WHERE file_id = 1) \
                 FROM files WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(zero_state, (20, 0, 1));
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn zero_byte_observations_remain_bounded_across_batch_boundary() {
        let (temp, root, ctx) = test_layout("zero-byte-batches");
        for index in 0..=DB_BATCH_SIZE {
            std::fs::write(root.join(format!("{index}.txt")), "content").unwrap();
        }
        run(&ctx, &root, false).unwrap();
        for index in 0..=DB_BATCH_SIZE {
            std::fs::write(root.join(format!("{index}.txt")), b"").unwrap();
        }
        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let state: (i64, i64, i64) = conn
            .query_row(
                "SELECT COUNT(*), SUM(CASE WHEN failed = 1 AND size_bytes = 0 THEN 1 ELSE 0 END), \
                 SUM(CASE WHEN failed = 0 THEN 1 ELSE 0 END) FROM files",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(state, (501, 501, 0));
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn completed_rescan_soft_hides_disappeared_rows() {
        let (temp, root, ctx) = test_layout("missing");
        let kept = root.join("kept.txt");
        let removed = root.join("removed.txt");
        std::fs::write(&kept, "kept").unwrap();
        std::fs::write(&removed, "removed").unwrap();
        let removed_key = stored_path(&removed);
        run(&ctx, &root, false).unwrap();
        std::fs::remove_file(&removed).unwrap();
        run(&ctx, &root, false).unwrap();

        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let missing: i64 = conn
            .query_row(
                "SELECT failed FROM files WHERE path_text = ?1",
                params![removed_key],
                |row| row.get(0),
            )
            .unwrap();
        let active: i64 = conn
            .query_row(
                "SELECT failed FROM files WHERE path_text = ?1",
                params![stored_path(&kept)],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!((missing, active), (1, 0));
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn scan_skips_noise_directories_and_dotfiles_like_the_engine() {
        let (temp, root, ctx) = test_layout("noise");
        std::fs::create_dir_all(root.join("node_modules")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join("node_modules/dup.txt"), "same").unwrap();
        std::fs::write(root.join(".git/dup.txt"), "same").unwrap();
        std::fs::write(root.join(".hidden.txt"), "same").unwrap();
        std::fs::write(root.join("real.txt"), "same").unwrap();
        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let paths: Vec<String> = conn
            .prepare("SELECT path_text FROM files")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(paths, vec![stored_path(&root.join("real.txt"))]);
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn utf16_and_bom_text_files_are_indexed_as_text() {
        let (temp, root, ctx) = test_layout("bom");
        let words = "quarterly invoice 東京";
        let mut utf8 = vec![0xEF, 0xBB, 0xBF];
        utf8.extend(words.as_bytes());
        std::fs::write(root.join("bom.txt"), utf8).unwrap();
        let mut le = vec![0xFF, 0xFE];
        le.extend(words.encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(root.join("le.txt"), le).unwrap();
        let mut be = vec![0xFE, 0xFF];
        be.extend(words.encode_utf16().flat_map(u16::to_be_bytes));
        std::fs::write(root.join("be.txt"), be).unwrap();
        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let texts: Vec<String> = conn
            .prepare("SELECT text FROM doc_text ORDER BY file_id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(texts, vec![words; 3]);
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn scan_lists_the_folder_as_a_library_location_and_stamps_its_result() {
        let (temp, root, ctx) = test_layout("location");
        std::fs::write(root.join("note.txt"), "text").unwrap();
        run(&ctx, &root, false).unwrap();
        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let rows: Vec<(String, Option<f64>, Option<String>, String)> = conn
            .prepare("SELECT path, last_scan_at, last_status, kind FROM library_roots")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let canonical = strip_extended_length(&std::fs::canonicalize(&root).unwrap());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, canonical.to_string_lossy());
        assert!(
            !rows[0].0.starts_with(r"\\?\"),
            "a verbatim root is a second, network-kind location: {}",
            rows[0].0
        );
        assert_ne!(rows[0].3, "network");
        assert!(rows[0].1.is_some());
        assert_eq!(rows[0].2.as_deref(), Some("completed"));
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn a_location_left_running_by_a_killed_scan_is_marked_failed_by_the_next_scan() {
        let (temp, root, ctx) = test_layout("interrupted");
        std::fs::write(root.join("note.txt"), "text").unwrap();
        let other = temp.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let other_abs = canonical_root(&other).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        fileid_engine::scan_roots::record_library_root_started(&conn, &other_abs, 1.0, None)
            .unwrap();
        drop(conn);
        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let status = |path: &Path| -> (Option<String>, Option<f64>) {
            conn.query_row(
                "SELECT last_status, last_scan_at FROM library_roots WHERE path = ?1",
                [path.to_string_lossy()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(status(&other_abs), (Some("failed".to_string()), None));
        assert_eq!(
            status(&canonical_root(&root).unwrap()).0.as_deref(),
            Some("completed")
        );
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn a_scan_that_errors_marks_the_location_failed() {
        let (temp, root, ctx) = test_layout("errored");
        std::fs::write(root.join("note.txt"), "text").unwrap();
        run(&ctx, &root, false).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::write(&root, "now a file").unwrap();
        assert!(run(&ctx, &root, false).is_err());
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let status: String = conn
            .query_row("SELECT last_status FROM library_roots", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(status, "failed");
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn scan_of_an_emptied_root_keeps_the_indexed_rows() {
        let (temp, root, ctx) = test_layout("emptied");
        let file = root.join("kept.txt");
        std::fs::write(&file, "kept").unwrap();
        let key = stored_path(&file);
        run(&ctx, &root, false).unwrap();
        std::fs::remove_file(&file).unwrap();
        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let failed: i64 = conn
            .query_row(
                "SELECT failed FROM files WHERE path_text = ?1",
                params![key],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(failed, 0);
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn unchanged_successful_observation_rehabilitates_failed_row() {
        let (temp, root, ctx) = test_layout("rehabilitate");
        let path = root.join("file.txt");
        std::fs::write(&path, "text").unwrap();
        run(&ctx, &root, false).unwrap();
        {
            let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
            conn.execute(
                "UPDATE files SET failed = 1, error_message = 'missing' WHERE path_text = ?1",
                params![stored_path(&path)],
            )
            .unwrap();
        }
        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let state: (i64, Option<String>) = conn
            .query_row(
                "SELECT failed, error_message FROM files WHERE path_text = ?1",
                params![stored_path(&path)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(state, (0, None));
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn scan_commits_every_record_across_batch_boundaries() {
        let (temp, root, ctx) = test_layout("batches");
        for index in 0..=DB_BATCH_SIZE {
            std::fs::write(root.join(format!("{index}.txt")), "text").unwrap();
        }
        run(&ctx, &root, false).unwrap();
        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM files", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, (DB_BATCH_SIZE + 1) as i64);
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_existing_file_is_soft_hidden_without_erasing_prior_text() {
        use std::os::unix::fs::PermissionsExt;

        let (temp, root, ctx) = test_layout("unreadable-existing");
        let path = root.join("report.txt");
        std::fs::write(&path, "secret-old").unwrap();
        run(&ctx, &root, false).unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o000);
        std::fs::set_permissions(&path, permissions).unwrap();
        if std::fs::read(&path).is_ok() {
            let mut permissions = std::fs::metadata(&path).unwrap().permissions();
            permissions.set_mode(0o600);
            std::fs::set_permissions(&path, permissions).unwrap();
            std::fs::remove_dir_all(temp).unwrap();
            return;
        }

        let scan = run(&ctx, &root, true);
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o600);
        std::fs::set_permissions(&path, permissions).unwrap();
        assert!(scan.is_err());

        let conn = fileid_engine::db::open_writer(&ctx.db).unwrap();
        let (failed, text): (i64, String) = conn
            .query_row(
                "SELECT files.failed, doc_text.text FROM files \
                 JOIN doc_text ON doc_text.file_id = files.id WHERE files.path_text = ?1",
                params![stored_path(&path)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(failed, 1);
        assert_eq!(text, "secret-old");
        drop(conn);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn plaintext_read_failure_is_not_silently_treated_as_empty_text() {
        let missing = std::env::temp_dir().join(format!(
            "fileid-missing-text-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(extract_plaintext("txt", 10, &missing).is_err());
    }
}
