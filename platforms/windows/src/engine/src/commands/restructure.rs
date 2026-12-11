//! Restructure tab handlers: plan (classify + propose moves) and apply (execute on disk + update DB). The move machinery lives in `pipeline::restructure_apply` and classification in `pipeline::restructure`; these handlers wire app payloads through to them.

use std::path::{Path, PathBuf};

use crate::util::error::{ensure, Context};

use crate::ipc::{self, sink::Sink, EngineError, EventPayload, IpcEvent, RestructureMove as IpcMove, Wrap};
use crate::pipeline::restructure_apply::{RestructureApply, UnusableNames};
use crate::pipeline::restructure_plan::{
    open_stored_plan_in, plan_restructure, PlanFailure, StoredPlanMoveIter, StoredPlanTiers,
};
#[cfg(test)]
#[allow(clippy::wildcard_imports)]
use crate::pipeline::restructure_plan::*;
#[cfg(test)]
use crate::db::read::restructure::{
    plan_root_bounds, plan_row_to_file, unambiguous_person_name, PLAN_FILES_PAGE_SQL, PLAN_FILES_SQL,
};

fn inspect_stored_plan(
    mut moves: impl Iterator<Item = crate::util::error::Result<IpcMove>>,
    preflight: &mut crate::pipeline::restructure_apply::ForwardBatchPreflight<'_>,
) -> crate::util::error::Result<Option<StoredPlanTiers>> {
    let mut tiers = StoredPlanTiers::default();
    let mut index = 0usize;
    loop {
        if preflight.is_cancelled() {
            return Ok(None);
        }
        let Some(move_) = moves.next() else {
            break;
        };
        let move_ = move_?;
        if preflight.is_cancelled() {
            return Ok(None);
        }
        tiers.observe(&move_.confidence);
        if move_.confidence.eq_ignore_ascii_case("auto") {
            match preflight.validate(&move_).with_context(|| {
                format!(
                    "eligible stored restructure plan move {} failed preflight",
                    index + 1
                )
            })? {
                crate::pipeline::restructure_apply::PreflightOutcome::Applicable => {}
                // Stale rows describe the live corpus changing since planning (deleted/renamed/re-identified source, a destination that collided meanwhile); apply_iter_with re-checks and skips these per move, so one stale row must not abort every other move.
                crate::pipeline::restructure_apply::PreflightOutcome::Stale(reason) => {
                    fileid_log::warn!(
                        file_id = move_.file_id,
                        move_index = index + 1,
                        reason,
                        "stored restructure plan move is stale during preflight; will be skipped at apply time"
                    );
                }
            }
        }
        index += 1;
    }
    Ok(Some(tiers))
}

/// The terminal reply for an apply or undo that stopped before moving anything, sent ahead of its error so clients waiting on a result (the Mac app's Restructure tab) release.
fn refused_apply_result(failed: usize) -> ipc::RestructureApplyResult {
    ipc::RestructureApplyResult {
        applied: 0,
        failed: u32::try_from(failed.max(1)).unwrap_or(u32::MAX),
        privilege_error: None,
        cancelled: false,
        planned: None,
        remaining: None,
        shortcut_undo_token: None,
    }
}

fn cancelled_apply_result() -> ipc::RestructureApplyResult {
    ipc::RestructureApplyResult {
        applied: 0,
        failed: 0,
        privilege_error: None,
        cancelled: true,
        planned: None,
        remaining: None,
        shortcut_undo_token: None,
    }
}

fn auto_tier_only(
    moves: impl Iterator<Item = crate::util::error::Result<IpcMove>>,
) -> impl Iterator<Item = crate::util::error::Result<IpcMove>> {
    moves.filter(|entry| match entry {
        Ok(move_) if move_.confidence.eq_ignore_ascii_case("auto") => true,
        Ok(_) => false,
        Err(_) => true,
    })
}

fn apply_stored_plan(
    plan_id: &str,
    expected_root: &str,
    apply: &RestructureApply,
) -> crate::util::error::Result<(ipc::RestructureApplyResult, StoredPlanTiers, usize)> {
    let dir = crate::paths::restructure_plans_dir()?;
    apply_stored_plan_in(&dir, plan_id, expected_root, apply)
}

fn validate_stored_plan_in(
    dir: &Path,
    plan_id: &str,
    expected_root: &str,
    apply: &RestructureApply,
) -> crate::util::error::Result<(Option<StoredPlanMoveIter>, StoredPlanTiers, usize)> {
    let (mut stored_moves, total) = open_stored_plan_in(dir, plan_id, expected_root)?;
    let mut preflight = apply.begin_forward_preflight()?;
    let Some(tiers) = inspect_stored_plan(stored_moves.by_ref(), &mut preflight)? else {
        return Ok((None, StoredPlanTiers::default(), total));
    };
    ensure!(
        tiers.total() == total,
        "stored restructure plan tier count does not match its declared total"
    );
    stored_moves.rewind()?;
    Ok((Some(stored_moves), tiers, total))
}

fn apply_stored_plan_in(
    dir: &Path,
    plan_id: &str,
    expected_root: &str,
    apply: &RestructureApply,
) -> crate::util::error::Result<(ipc::RestructureApplyResult, StoredPlanTiers, usize)> {
    let (stored_moves, tiers, total) =
        validate_stored_plan_in(dir, plan_id, expected_root, apply)?;
    let Some(stored_moves) = stored_moves else {
        return Ok((cancelled_apply_result(), tiers, total));
    };
    let result = apply.apply_iter(auto_tier_only(stored_moves), Some(tiers.auto))?;
    Ok((result, tiers, total))
}

fn apply_inline_plan(
    apply: &RestructureApply,
    moves: Vec<IpcMove>,
) -> crate::util::error::Result<ipc::RestructureApplyResult> {
    let mut preflight = apply.begin_forward_preflight()?;
    for (index, move_) in moves.iter().enumerate() {
        if preflight.is_cancelled() {
            return Ok(cancelled_apply_result());
        }
        match preflight
            .validate(move_)
            .with_context(|| format!("inline restructure move {} failed preflight", index + 1))?
        {
            crate::pipeline::restructure_apply::PreflightOutcome::Applicable => {}
            // See inspect_stored_plan: apply_iter_with skips stale rows at apply time.
            crate::pipeline::restructure_apply::PreflightOutcome::Stale(reason) => {
                fileid_log::warn!(
                    file_id = move_.file_id,
                    move_index = index + 1,
                    reason,
                    "inline restructure move is stale during preflight; will be skipped at apply time"
                );
            }
        }
    }
    let total = moves.len();
    apply.apply_iter(moves.into_iter().map(Ok), Some(total))
}

/// Plans the picked library root through [`plan_restructure`] and emits a `restructurePlan` event with the proposed moves and per-category counts for the Restructure tab's Sankey + tree-diff.
pub(crate) async fn handle_plan_restructure(
    sink: Sink,
    db: std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>>,
    payload: ipc::PlanRestructurePayload,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let planned = fileid_rt::task::spawn_blocking(move || {
        plan_restructure(
            &db,
            &payload.library_root,
            payload.supports_paged_plans,
            None,
            &cancel,
        )
    })
    .await;
    let (code, message) = match planned {
        Ok(Ok(plan)) => {
            sink.send(IpcEvent::now(EventPayload::RestructurePlan(Wrap::new(plan))))
                .await;
            return;
        }
        Ok(Err(PlanFailure::Root)) => (
            "plan_restructure_root",
            "Organize Folders can't find that folder. Choose the folder again.",
        ),
        Ok(Err(PlanFailure::Cancelled)) => (
            "plan_restructure_cancelled",
            "Organize Folders stopped making its plan.",
        ),
        Ok(Err(PlanFailure::Db(err))) => {
            fileid_log::warn!(?err, "planRestructure query failed");
            (
                "plan_restructure_db",
                "Organize Folders couldn't read your library. Try again.",
            )
        }
        Ok(Err(PlanFailure::Store(err))) => {
            fileid_log::warn!(?err, "persisting paged restructure plan failed");
            (
                "plan_restructure_store",
                "Organize Folders couldn't save its plan. Try again.",
            )
        }
        Ok(Err(PlanFailure::Failed(err))) => {
            fileid_log::warn!(?err, "restructure planning failed");
            (
                "plan_restructure_failed",
                "Organize Folders couldn't finish its plan. Try again.",
            )
        }
        // JoinError = the planning task panicked / was aborted. Emit a terminal error so the "Computing plan…" status recovers instead of awaiting forever.
        Err(err) => {
            fileid_log::warn!(?err, "planRestructure task failed");
            (
                "plan_restructure_failed",
                "Organize Folders couldn't finish its plan. Try again.",
            )
        }
    };
    sink.send(EngineError::event(code, message)).await;
}

/// Applies a previously-planned set of moves on disk and updates DB rows. Path-traversal safe (every destination must canonicalize inside the library root); supports symlink mode for non-destructive preview.
pub(crate) async fn handle_undo_restructure(
    sink: Sink,
    db: std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>>,
    payload: ipc::UndoRestructurePayload,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let result = fileid_rt::task::spawn_blocking(
        move || -> crate::util::error::Result<ipc::RestructureApplyResult> {
            let apply = RestructureApply::new(
                db,
                PathBuf::from(payload.library_root),
                false,
            )
                .with_cancel(cancel);
            match payload.shortcut_undo_token {
                Some(token) => apply.undo_shortcuts(&token),
                None => apply.undo_last(),
            }
        },
    )
    .await;

    match result {
        Ok(Ok(r)) => {
            sink.send(IpcEvent::now(EventPayload::RestructureApplyResult(Wrap::new(r))))
                .await;
        }
        Ok(Err(err)) if crate::util::user_message::read_only_sentence(&err).is_some() => {
            send_read_only_apply_refusal(&sink, &err, 1).await;
        }
        Ok(Err(err)) => {
            fileid_log::warn!(?err, "undoRestructure failed");
            sink.send(IpcEvent::now(EventPayload::RestructureApplyResult(Wrap::new(
                refused_apply_result(1),
            ))))
            .await;
            sink.send(EngineError::event(
                "undo_restructure",
                "Organize Folders couldn't undo the move. Check that the folder is still connected and try again.",
            ))
            .await;
        }
        Err(err) => {
            fileid_log::warn!(?err, "undoRestructure spawn_blocking failed");
            sink.send(IpcEvent::now(EventPayload::RestructureApplyResult(Wrap::new(
                refused_apply_result(1),
            ))))
            .await;
            sink.send(EngineError::event(
                "undo_restructure",
                "Organize Folders couldn't undo the move. Check that the folder is still connected and try again.",
            ))
            .await;
        }
    }
}

/// The plain reason a file was left in place; one odd name never refuses the rest of the plan.
fn unusable_names_notice(unusable: &UnusableNames) -> Option<String> {
    let first = unusable.first.as_deref()?;
    let shown: String = first.chars().take(60).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let tail = if first.chars().count() > 60 { "…" } else { "" };
    let (what, them) = if unusable.count == 1 {
        ("1 file stayed".to_string(), "its name")
    } else {
        (format!("{} files stayed", unusable.count), "their names")
    };
    Some(format!(
        "{what} where {} because FileID can't use {them} in a new folder, for example \"{shown}{tail}\". Rename {}, then organize again. The other files were handled as usual.",
        if unusable.count == 1 { "it is" } else { "they are" },
        if unusable.count == 1 { "it" } else { "them" },
    ))
}

/// A move leaving or entering a read-only drive refuses the whole plan, counted per move.
fn read_only_moves(moves: &[ipc::RestructureMove]) -> Option<crate::util::read_only::BatchRefusal> {
    let on_drive = |path: &str| crate::util::read_only::read_only_location(std::path::Path::new(path));
    let mut first = None;
    let mut count = 0;
    for planned in moves {
        if let Some(name) = on_drive(&planned.source).or_else(|| on_drive(&planned.destination)) {
            count += 1;
            first.get_or_insert(name);
        }
    }
    first.map(|name| crate::util::read_only::BatchRefusal { name, read_only: count, total: moves.len() })
}

async fn send_read_only_apply_refusal(sink: &Sink, error: &crate::util::error::Error, requested: usize) {
    let sentence = crate::util::user_message::read_only_sentence(error).unwrap_or_default();
    sink.send(IpcEvent::now(EventPayload::RestructureApplyResult(Wrap::new(refused_apply_result(requested))))).await;
    sink.send(EngineError::event("location_read_only", format!("{sentence} Nothing was moved."))).await;
}

pub(crate) async fn handle_apply_restructure(
    sink: Sink,
    db: std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>>,
    payload: ipc::ApplyRestructurePayload,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let requested = payload.moves.len();
    if let Err(error) = crate::util::read_only::require_writable(std::path::Path::new(&payload.library_root)) {
        send_read_only_apply_refusal(&sink, &crate::util::error::Error::from(error), requested).await;
        return;
    }
    let (payload, refusal) = match fileid_rt::task::spawn_blocking(move || {
        let refusal = read_only_moves(&payload.moves);
        (payload, refusal)
    })
    .await
    {
        Ok(checked) => checked,
        Err(error) => {
            fileid_log::warn!(?error, "applyRestructure read-only check failed");
            sink.send(IpcEvent::now(EventPayload::RestructureApplyResult(Wrap::new(refused_apply_result(requested))))).await;
            sink.send(EngineError::event("apply_restructure", "Organize Folders couldn't move the files. Check that the folder is still connected and try again.")).await;
            return;
        }
    };
    if let Some(refusal) = refusal {
        sink.send(IpcEvent::now(EventPayload::RestructureApplyResult(Wrap::new(refused_apply_result(requested))))).await;
        sink.send(EngineError::event("location_read_only", format!("{} Nothing was moved.", refusal.sentence()))).await;
        return;
    }
    let result = fileid_rt::task::spawn_blocking(
        move || -> crate::util::error::Result<(ipc::RestructureApplyResult, UnusableNames)> {
            // Inject the operation token the CancelRestructure dispatch arm sets so a long apply is actually stoppable (the flag is reset to false in the ApplyRestructure arm so a stale cancel can't pre-stop a fresh apply).
            let ipc::ApplyRestructurePayload {
                library_root,
                plan_id,
                moves,
                use_symlinks,
            } = payload;
            // A stored plan was approved name-by-name, so a destination that became occupied fails the move; inline moves get a ` (2)` sibling like the macOS reference.
            let apply = RestructureApply::new(
                db,
                PathBuf::from(&library_root),
                use_symlinks,
            )
            .with_cancel(cancel);
            if let Some(plan_id) = plan_id {
                let apply = apply.with_strict_destinations();
                ensure!(moves.is_empty(), "paged plan apply must not also include moves");
                let (result, tiers, total) =
                    apply_stored_plan(&plan_id, &library_root, &apply)?;
                if result.cancelled {
                    fileid_log::info!(
                        total,
                        "[RESTRUCTURE] stored-plan validation cancelled before apply"
                    );
                } else {
                    fileid_log::info!(
                        eligible_auto = tiers.auto,
                        held_review = tiers.review,
                        held_ask = tiers.ask,
                        held_unknown = tiers.unknown,
                        total,
                        "[RESTRUCTURE] validated stored-plan bulk eligibility"
                    );
                }
                Ok((result, apply.take_unusable_names()))
            } else {
                // Inline moves are exactly the rows the user reviewed and kept selected in WinUI, so an Ask-tier row carries explicit consent. Only stored/truncated plans need the server-side Ask exclusion, since most of those rows were never displayed.
                let result = apply_inline_plan(&apply, moves)?;
                Ok((result, apply.take_unusable_names()))
            }
        },
    )
    .await;

    match result {
        Ok(Ok((r, unusable))) => {
            sink.send(IpcEvent::now(EventPayload::RestructureApplyResult(
                Wrap::new(r),
            )))
            .await;
            if let Some(message) = unusable_names_notice(&unusable) {
                sink.send(EngineError::event("apply_restructure_skipped", message)).await;
            }
        }
        Ok(Err(err)) if crate::util::user_message::read_only_sentence(&err).is_some() => {
            send_read_only_apply_refusal(&sink, &err, requested).await;
        }
        Ok(Err(err)) => {
            fileid_log::warn!(?err, "applyRestructure failed");
            sink.send(IpcEvent::now(EventPayload::RestructureApplyResult(Wrap::new(
                refused_apply_result(requested),
            ))))
            .await;
            sink.send(EngineError::event(
                "apply_restructure",
                "Organize Folders couldn't finish moving files. Check that the folder is still connected, then make a new plan and try again.",
            ))
            .await;
        }
        Err(err) => {
            // JoinError = the apply task panicked / was aborted. Emit a terminal error so "Moving N files…" recovers (ApplyRestructureAsync has no app-side timeout).
            fileid_log::warn!(?err, "applyRestructure spawn_blocking failed");
            sink.send(IpcEvent::now(EventPayload::RestructureApplyResult(Wrap::new(
                refused_apply_result(requested),
            ))))
            .await;
            sink.send(EngineError::event(
                "apply_restructure",
                "Organize Folders couldn't finish moving files. Check that the folder is still connected, then make a new plan and try again.",
            ))
            .await;
        }
    }
}

#[cfg(test)]
#[path = "restructure_order_tests.rs"]
mod order_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use fileid_sqlite::Connection;

    /// A Windows drive-root library ("C:\") must produce a backslash-based range that brackets backslash-stored paths; trimming the trailing '\' first left "C:" with no separator, chose '/', and matched ZERO files.
    #[test]
    fn plan_root_bounds_handles_drive_root_backslash() {
        let (root, prefix, upper) = plan_root_bounds("C:\\");
        assert_eq!(root, "C:");
        assert_eq!(prefix, "C:\\", "prefix must use the backslash separator");
        let sample = "C:\\Users\\me\\a.jpg";
        assert!(
            sample.starts_with(&prefix) && sample < upper.as_str(),
            "drive-root range must bracket backslash paths: prefix={prefix} upper={upper}"
        );
        let (_, p2, u2) = plan_root_bounds("D:\\Photos\\");
        assert_eq!(p2, "D:\\Photos\\");
        assert!("D:\\Photos\\2020\\x.jpg" >= p2.as_str() && "D:\\Photos\\2020\\x.jpg" < u2.as_str());
    }

    /// The planner SQL must prepare AND run (`GROUP_CONCAT(DISTINCT name, char(31))` prepared but failed at run). Also pins the dedup, char(31) separator, failed-row exclusion and NULL-when-no-faces behavior the row reader depends on.
    #[test]
    fn plan_files_sql_runs_and_dedupes_person_names() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files(
                 id INTEGER PRIMARY KEY, path_text TEXT, kind TEXT,
                 modified_at REAL, created_at REAL,
                 location_lat REAL, location_lon REAL,
                 has_text INTEGER, vlm_proposed_name TEXT, failed INTEGER DEFAULT 0,
                 content_hash BLOB, size_bytes INTEGER, file_ref INTEGER);
             CREATE TABLE persons(id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE face_prints(file_id INTEGER, person_id INTEGER, excluded INTEGER DEFAULT 0);
             INSERT INTO files(id,path_text,kind,failed) VALUES
                 (1,'/a.jpg','image',0),(2,'/b.jpg','image',0),(3,'/c.jpg','image',1);
             UPDATE files SET vlm_proposed_name='sunset-over-the-bay', content_hash=X'686173682d61', size_bytes=4, file_ref=42 WHERE id=1;
             INSERT INTO persons(id,name) VALUES (1,'Bob'),(2,'Alice');
             INSERT INTO face_prints(file_id,person_id) VALUES (1,1),(1,1),(1,2);",
        )
        .unwrap();

        let mut stmt = conn.prepare(PLAN_FILES_SQL).expect("planner SQL prepares");
        let mut rows: Vec<(i64, Option<String>, Option<String>)> = stmt
            .query_map(fileid_sqlite::params!["", "", ""], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(8)?, r.get::<_, Option<String>>(12)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows.sort_by_key(|(id, _, _)| *id);

        // failed=1 (file 3) is excluded; file 1 dedupes Bob+Bob+Alice into two names joined by char(31); file 2 has no faces → NULL. Compared as a set (SQLite doesn't guarantee aggregate order).
        assert_eq!(rows.len(), 2);
        let mut names: Vec<&str> = rows[0].1.as_deref().unwrap().split('\u{1f}').collect();
        names.sort_unstable();
        assert_eq!(names, ["Alice", "Bob"]);
        assert_eq!(rows[1].1, None);
        // The smart-rename column (12) must be readable by the row reader so Windows and macOS lay out the same filenames.
        assert_eq!(rows[0].2.as_deref(), Some("sunset-over-the-bay"));
        assert_eq!(rows[1].2, None);
    }

    #[test]
    fn plan_files_sql_is_scoped_to_the_selected_library_root() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files(
                 id INTEGER PRIMARY KEY, path_text TEXT, kind TEXT,
                 modified_at REAL, created_at REAL,
                 location_lat REAL, location_lon REAL,
                 has_text INTEGER, vlm_proposed_name TEXT, failed INTEGER DEFAULT 0,
                 content_hash BLOB, size_bytes INTEGER, file_ref INTEGER);
             CREATE TABLE persons(id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE face_prints(file_id INTEGER, person_id INTEGER, excluded INTEGER DEFAULT 0);
             INSERT INTO files(id,path_text,kind,failed) VALUES
                 (1,'/library/a.jpg','image',0),
                 (2,'/library/nested/b.jpg','image',0),
                 (3,'/library-old/not-ours.jpg','image',0),
                 (4,'/other/c.jpg','image',0);",
        )
        .unwrap();
        let (root, prefix, upper) = plan_root_bounds("/library/");
        let ids: Vec<i64> = conn
            .prepare(PLAN_FILES_SQL)
            .unwrap()
            .query_map(fileid_sqlite::params![root, prefix, upper], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(ids, [1, 2]);
    }

    #[test]
    fn planner_scope_is_case_insensitive_and_sibling_prefix_safe() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files(
                 id INTEGER PRIMARY KEY, path_text TEXT, kind TEXT,
                 modified_at REAL, created_at REAL,
                 location_lat REAL, location_lon REAL,
                 has_text INTEGER, vlm_proposed_name TEXT, failed INTEGER DEFAULT 0,
                 content_hash BLOB, size_bytes INTEGER, file_ref INTEGER);
             CREATE TABLE persons(id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE face_prints(file_id INTEGER, person_id INTEGER, excluded INTEGER DEFAULT 0);
             INSERT INTO files(id,path_text,kind,failed) VALUES
                 (1,'c:\\library\\a.jpg','image',0),
                 (2,'c:\\library\\nested\\b.jpg','image',0),
                 (3,'c:\\library-old\\not-ours.jpg','image',0),
                 (4,'c:\\other\\c.jpg','image',0);",
        )
        .unwrap();
        let (root, prefix, upper) = plan_root_bounds("C:\\LIBRARY\\");
        let ids: Vec<i64> = conn
            .prepare(PLAN_FILES_SQL)
            .unwrap()
            .query_map(
                fileid_sqlite::params![root.clone(), prefix.clone(), upper.clone()],
                |row| row.get(0),
            )
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let paged_ids: Vec<i64> = conn
            .prepare(PLAN_FILES_PAGE_SQL)
            .unwrap()
            .query_map(
                fileid_sqlite::params![root, prefix, upper, i64::MIN, 10],
                |row| row.get(0),
            )
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        assert_eq!(ids, [1, 2]);
        assert_eq!(paged_ids, ids);
    }

    /// Every tier must cap the resident map; larger machines get a larger quality sample, never an unbounded full-table allocation.
    #[test]
    fn embedding_load_cap_is_bounded_on_every_tier() {
        use crate::platform::MemoryTier;
        let low = embedding_load_cap(MemoryTier::Low);
        let balanced = embedding_load_cap(MemoryTier::Balanced);
        let high = embedding_load_cap(MemoryTier::High);
        assert!(low < balanced && balanced < high);
        assert!(high < usize::MAX);
    }

    /// The load streams and stops at the cap, so a large corpus never materializes a full-table HashMap under memory pressure.
    #[test]
    fn capped_embedding_load_bounds_the_resident_map() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files(id INTEGER PRIMARY KEY, path_text TEXT, kind TEXT, failed INTEGER DEFAULT 0);
             CREATE TABLE clip_embeddings(file_id INTEGER PRIMARY KEY, embedding BLOB);",
        )
        .unwrap();
        let blob: Vec<u8> = (0..4)
            .flat_map(|i| (i as f32).to_le_bytes())
            .collect();
        for id in 1..=100i64 {
            conn.execute(
                "INSERT INTO files(id,path_text,kind,failed) VALUES (?1,?2,'image',0)",
                fileid_sqlite::params![id, format!("/library/{id}.jpg")],
            )
                .unwrap();
            conn.execute(
                "INSERT INTO clip_embeddings(file_id,embedding) VALUES (?1,?2)",
                fileid_sqlite::params![id, blob],
            )
            .unwrap();
        }

        let bounds = plan_root_bounds("");
        let capped = load_capped_embeddings(&conn, 10, &bounds).unwrap();
        assert_eq!(capped.len(), 10, "cap must bound the resident map");

        let full = load_capped_embeddings(&conn, usize::MAX, &bounds).unwrap();
        assert_eq!(full.len(), 100, "uncapped load returns every qualifying row");
    }

    #[test]
    fn signal_queries_use_the_same_case_insensitive_scope_as_planning() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files(
                 id INTEGER PRIMARY KEY, path_text TEXT, kind TEXT, failed INTEGER DEFAULT 0);
             CREATE TABLE clip_embeddings(file_id INTEGER PRIMARY KEY, embedding BLOB);
             CREATE TABLE text_embeddings(file_id INTEGER PRIMARY KEY, embedding BLOB);
             INSERT INTO files(id,path_text,kind,failed) VALUES
                 (1,'c:\\library\\photo.jpg','image',0),
                 (2,'c:\\library-old\\photo.jpg','image',0),
                 (3,'c:\\library\\report.pdf','pdf',0),
                 (4,'c:\\library-old\\report.pdf','pdf',0);
             INSERT INTO clip_embeddings(file_id,embedding) VALUES
                 (1,x'00000000'),(2,x'00000000');
             INSERT INTO text_embeddings(file_id,embedding) VALUES
                 (3,x'00000000'),(4,x'00000000');",
        )
        .unwrap();
        let bounds = plan_root_bounds("C:\\LIBRARY");

        let image = load_capped_embeddings(&conn, 10, &bounds).unwrap();
        let text = load_text_embeddings(&conn, 10, &bounds).unwrap();

        assert_eq!(image.keys().copied().collect::<Vec<_>>(), [1]);
        assert_eq!(text.keys().copied().collect::<Vec<_>>(), [3]);
    }

    #[test]
    fn stored_plan_preview_is_bounded_and_root_bound() {
        let dir = std::env::temp_dir().join(format!(
            "fileid-plan-spool-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let root = "/library";
        let total = RESTRUCTURE_PREVIEW_CAP + 37;
        let moves = (0..total).map(|index| IpcMove {
            file_id: index as i64,
            source: format!("{root}/incoming/{index}.jpg"),
            destination: format!("{root}/Photos/2024/{index}.jpg"),
            category: "photo".into(),
            tier: Some("Mixed".into()),
            confidence: "review".into(),
            reason: Some("Photo from 2024".into()),
            ..Default::default()
        });

        let (plan_id, preview) =
            write_stored_plan_in(&dir, root, moves.map(Ok), total).unwrap();
        assert_eq!(preview.len(), RESTRUCTURE_PREVIEW_CAP);
        assert!(plan_path_in(&dir, &plan_id).unwrap().is_file());

        let (stream, stored_total) = open_stored_plan_in(&dir, &plan_id, root).unwrap();
        assert_eq!(stored_total, total);
        assert_eq!(stream.collect::<crate::util::error::Result<Vec<_>>>().unwrap().len(), total);
        assert!(
            open_stored_plan_in(&dir, &plan_id, "/different-library").is_err(),
            "an opaque plan cannot be replayed under a broader or different root"
        );
        assert!(plan_path_in(&dir, "../escape").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stored_plan_reader_rejects_legacy_v1_with_replan_guidance() {
        let dir = std::env::temp_dir().join(format!(
            "fileid-plan-version-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let root = dir.join("library").to_string_lossy().into_owned();
        let (plan_id, _) = write_stored_plan_in(
            &dir,
            &root,
            std::iter::empty::<crate::util::error::Result<IpcMove>>(),
            0,
        )
        .unwrap();
        let path = plan_path_in(&dir, &plan_id).unwrap();
        let legacy_header = StoredPlanHeader {
            version: 1,
            library_root: root.clone(),
            total_moves: 0,
        };
        std::fs::write(
            &path,
            format!("{}\n", fileid_json::to_string(&legacy_header).unwrap()),
        )
        .unwrap();

        let error = open_stored_plan_in(&dir, &plan_id, &root)
            .err()
            .expect("legacy plan must be rejected before any moves are read");
        let message = error.to_string();
        assert!(message.contains("plan version 1"));
        assert!(message.contains(&format!("engine version {STORED_PLAN_VERSION}")));
        assert!(message.contains("re-plan before applying"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Full paged-plan loop: spool a plan over real files, reopen by planID, and stream through `apply_iter`, the path a truncated GUI plan takes when the app applies with planID + empty moves. Review/Ask rows beyond the bounded preview have no per-file consent, so an engine-owned stored plan may bulk-apply Auto rows only.
    #[test]
    fn stored_plan_bulk_apply_is_auto_only() {
        let root = std::env::temp_dir().join(format!(
            "fileid-spool-ask-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let incoming = root.join("incoming");
        std::fs::create_dir_all(&incoming).unwrap();

        let conn = crate::db::test_support::memory_db();
        let mut moves = Vec::new();
        for (index, confidence) in ["auto", "ask", "review"].iter().enumerate() {
            let source = incoming.join(format!("{index}.jpg"));
            std::fs::write(&source, format!("payload-{index}")).unwrap();
            let source_text = source.to_string_lossy().into_owned();
            let file_ref = crate::platform::file_ref(&source).unwrap() as i64;
            conn.execute(
                "INSERT INTO files
                    (id,path_text,path_hash,size_bytes,scanned_at,kind,extension,failed,file_ref)
                 VALUES (?1,?2,?3,10,1.0,'image','jpg',0,?4)",
                fileid_sqlite::params![index as i64 + 1, source_text, index as i64 + 1, file_ref],
            )
            .unwrap();
            moves.push(IpcMove {
                file_id: index as i64 + 1,
                source: source_text,
                destination: root
                    .join("Sorted")
                    .join(format!("{index}.jpg"))
                    .to_string_lossy()
                    .into_owned(),
                category: "photo".into(),
                tier: Some("Mixed".into()),
                confidence: (*confidence).into(),
                reason: None,
                ..Default::default()
            });
        }

        let spool_dir = root.join("plans");
        let root_text = root.to_string_lossy().into_owned();
        let (plan_id, _preview) =
            write_stored_plan_in(&spool_dir, &root_text, moves.into_iter().map(Ok), 3).unwrap();
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(conn));
        let apply =
            crate::pipeline::restructure_apply::RestructureApply::new(db, root.clone(), false);
        let (stream, tiers, stored_total) =
            validate_stored_plan_in(&spool_dir, &plan_id, &root_text, &apply).unwrap();
        let gated = auto_tier_only(stream.expect("validation completed"));
        assert_eq!(stored_total, 3);
        let result = apply.apply_iter(gated, Some(tiers.auto)).unwrap();

        assert_eq!(result.applied, 1, "only Auto rows may bulk-apply");
        assert_eq!(result.failed, 0);
        assert_eq!(tiers.auto, 1);
        assert_eq!(tiers.review, 1);
        assert_eq!(tiers.ask, 1);
        assert_eq!(tiers.unknown, 0);
        assert!(
            incoming.join("1.jpg").exists(),
            "ask-tier file must remain untouched"
        );
        assert!(
            incoming.join("2.jpg").exists(),
            "review-tier file must remain untouched"
        );
        assert!(root.join("Sorted").join("0.jpg").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stored_plan_applies_end_to_end_by_plan_id() {
        let root = std::env::temp_dir().join(format!(
            "fileid-spool-apply-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let incoming = root.join("incoming");
        std::fs::create_dir_all(&incoming).unwrap();

        let conn = crate::db::test_support::memory_db();
        let total = 10usize;
        let mut moves = Vec::with_capacity(total);
        for index in 0..total {
            let source = incoming.join(format!("{index}.jpg"));
            std::fs::write(&source, format!("payload-{index}")).unwrap();
            let source_text = source.to_string_lossy().into_owned();
            let file_ref = crate::platform::file_ref(&source).unwrap() as i64;
            conn.execute(
                "INSERT INTO files
                    (id,path_text,path_hash,size_bytes,scanned_at,kind,extension,failed,file_ref)
                 VALUES (?1,?2,?3,10,1.0,'image','jpg',0,?4)",
                fileid_sqlite::params![index as i64 + 1, source_text, index as i64 + 1, file_ref],
            )
            .unwrap();
            moves.push(IpcMove {
                file_id: index as i64 + 1,
                source: source_text,
                destination: root
                    .join("Photos")
                    .join("2024")
                    .join(format!("{index}.jpg"))
                    .to_string_lossy()
                    .into_owned(),
                category: "photo".into(),
                tier: Some("Mixed".into()),
                confidence: "review".into(),
                reason: None,
                ..Default::default()
            });
        }

        let spool_dir = root.join("plans");
        let root_text = root.to_string_lossy().into_owned();
        let (plan_id, _preview) =
            write_stored_plan_in(&spool_dir, &root_text, moves.into_iter().map(Ok), total)
                .unwrap();

        let (stream, stored_total) =
            open_stored_plan_in(&spool_dir, &plan_id, &root_text).unwrap();
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(conn));
        let apply = crate::pipeline::restructure_apply::RestructureApply::new(
            db,
            root.clone(),
            false,
        );
        let result = apply.apply_iter(stream, Some(stored_total)).unwrap();

        assert_eq!(result.applied, total as u32, "every spooled move applied");
        assert_eq!(result.failed, 0);
        for index in 0..total {
            let dest = root.join("Photos").join("2024").join(format!("{index}.jpg"));
            assert_eq!(
                std::fs::read_to_string(&dest).unwrap(),
                format!("payload-{index}"),
                "payload moved intact"
            );
            assert!(
                !incoming.join(format!("{index}.jpg")).exists(),
                "source removed after move"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_190k_library_keeps_the_semantic_planner_and_respect_stage_except_on_low_memory() {
        use crate::platform::MemoryTier;
        let adlon = 188_881;
        assert!(adlon <= large_plan_stream_threshold_for(MemoryTier::Balanced));
        assert!(adlon <= large_plan_stream_threshold_for(MemoryTier::High));
        assert_eq!(large_plan_stream_threshold_for(MemoryTier::Low), 150_000);
        assert!(
            large_plan_stream_threshold_for(MemoryTier::Balanced) < 1_000_000,
            "a million files still stream through the disk-backed path"
        );
    }

    #[test]
    #[ignore = "explicit million-file disk-backed planner regression"]
    fn million_file_large_plan_is_disk_backed_and_preview_bounded() {
        let conn = crate::db::test_support::memory_db();
        for start in (1..=1_000_000_i64).step_by(10_000) {
            let end = (start + 9_999).min(1_000_000);
            conn.execute(
                "WITH RECURSIVE ids(x) AS (
                     SELECT ?1 UNION ALL SELECT x+1 FROM ids WHERE x < ?2
                 )
                 INSERT INTO files
                    (id,path_text,path_hash,size_bytes,scanned_at,kind,extension,failed)
                 SELECT x, printf('/library/downloads/%d.jpg',x), x, 1, 1.0,
                        'image','jpg',0 FROM ids",
                fileid_sqlite::params![start, end],
            )
            .unwrap();
        }
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(conn));
        let dir = std::env::temp_dir().join(format!(
            "fileid-million-plan-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let started = std::time::Instant::now();
        let plan = plan_large_library_in(&db, "/library", &dir).unwrap();
        assert!(plan.truncated);
        assert_eq!(plan.total_moves, Some(1_000_000));
        assert_eq!(plan.moves.len(), RESTRUCTURE_PREVIEW_CAP);
        assert!(started.elapsed() < std::time::Duration::from_secs(60));
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .all(|entry| !entry.path().to_string_lossy().contains("planning.sqlite")),
            "temporary planning database must be removed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An engine kill mid-plan leaves `{uuid}.planning.sqlite` behind; the next large plan must sweep the orphans or they accumulate without bound.
    #[test]
    fn large_plan_sweeps_stale_planning_scratch() {
        let conn = crate::db::test_support::memory_db();
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(conn));
        let dir = std::env::temp_dir().join(format!(
            "fileid-stale-scratch-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let stale = dir.join(format!("{}.planning.sqlite", crate::util::uuid::Uuid::new_v4()));
        std::fs::write(&stale, b"orphaned by an engine kill mid-plan").unwrap();

        plan_large_library_in(&db, "/library", &dir).unwrap();

        assert!(
            !stale.exists(),
            "stale planning scratch swept before a new plan"
        );
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .all(|entry| !entry.path().to_string_lossy().contains("planning.sqlite")),
            "no planning scratch left behind after planning"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The stored-plan apply compares each move with the file the plan was built from, so a streamed plan must carry it.
    #[test]
    fn a_streamed_plan_keeps_each_files_identity() {
        let conn = crate::db::test_support::memory_db();
        conn.execute(
            "INSERT INTO files(id,path_text,path_hash,size_bytes,scanned_at,kind,extension,failed,file_ref,content_hash,modified_at)
             VALUES (7,'/library/downloads/a.jpg',7,1234,1.0,'image','jpg',0,99,x'0a0b0c',555.0)",
            [],
        )
        .unwrap();
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(conn));
        let dir = std::env::temp_dir().join(format!("fileid-large-identity-{}", crate::util::uuid::Uuid::new_v4()));
        let plan = plan_large_library_in(&db, "/library", &dir).unwrap();
        let moved = plan.moves.iter().find(|m| m.file_id == 7).expect("the file is planned");
        assert_eq!(moved.size_bytes, Some(1234));
        assert_eq!(moved.file_ref, Some(99));
        assert_eq!(moved.content_hash.as_deref(), Some("0a0b0c"));
        assert_eq!(moved.modified_at, Some(555.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelled_large_plan_removes_its_planning_scratch() {
        use std::sync::atomic::AtomicBool;

        let conn = Connection::open_in_memory().unwrap();
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(conn));
        let dir = std::env::temp_dir().join(format!(
            "fileid-cancelled-plan-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let cancel = AtomicBool::new(true);

        let error = plan_large_library_in_with_cancel(&db, "/library", &dir, &cancel)
            .expect_err("a pre-cancelled large plan must stop before reading the library");
        assert!(error.to_string().contains("planning cancelled"));
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .all(|entry| !entry.path().to_string_lossy().contains("planning.sqlite")),
            "cancelled planning must remove its scratch database"
        );
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .all(|entry| entry.path().extension().and_then(|ext| ext.to_str()) != Some("ndjson")),
            "cancelled planning must not publish an applyable plan"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `handle_apply_restructure` must honor the cancel flag the CancelScan arm sets; calls the dispatch entry with a pre-set flag and asserts NOTHING moves.
    #[fileid_rt::test]
    async fn apply_dispatch_honors_preset_cancel() {
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;
        let root =
            std::env::temp_dir().join(format!("fileid-dispatch-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let src = root.join("a.jpg");
        std::fs::write(&src, b"data").unwrap();

        let conn = crate::db::test_support::memory_db();
        conn.execute(
            "INSERT INTO files (id, path_text, path_hash, size_bytes, scanned_at, kind, extension, failed) \
             VALUES (1, ?1, 0, 4, 0.0, 'image', 'jpg', 0)",
            fileid_sqlite::params![src.to_string_lossy()],
        )
        .unwrap();
        let db = Arc::new(crate::util::sync::Mutex::new(conn));

        let dest = root.join("Sorted").join("a.jpg").to_string_lossy().into_owned();
        let payload = ipc::ApplyRestructurePayload {
            library_root: root.to_string_lossy().into_owned(),
            plan_id: None,
            moves: vec![ipc::RestructureMove {
                file_id: 1,
                source: src.to_string_lossy().into_owned(),
                destination: dest,
                category: "Sorted".into(),
                tier: None,
                confidence: String::new(),
                reason: None,
                content_hash: None,
                size_bytes: None,
                file_ref: None,
                modified_at: None,
            }],
            use_symlinks: false,
        };

        let cancel = Arc::new(AtomicBool::new(true));
        let (sink, _rx) = Sink::channel_for_test(4);
        handle_apply_restructure(sink, db, payload, cancel).await;

        assert!(src.exists(), "source untouched when apply is cancelled at the dispatch");
        assert!(
            !root.join("Sorted").join("a.jpg").exists(),
            "no move performed under a pre-set cancel"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[fileid_rt::test]
    async fn apply_refuses_the_whole_plan_when_a_move_leaves_a_read_only_drive() {
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;
        let base = std::env::temp_dir().join(format!("fileid-apply-ro-{}", crate::util::uuid::Uuid::new_v4()));
        let (library, vault) = (base.join("library"), base.join("vault"));
        std::fs::create_dir_all(&library).unwrap();
        std::fs::create_dir_all(&vault).unwrap();
        crate::util::read_only::mark_read_only_for_tests(&vault, "Vault");
        let conn = crate::db::test_support::memory_db();
        let mut moves = Vec::new();
        for (id, folder) in [(1, &library), (2, &vault)] {
            let source = folder.join(format!("{id}.jpg"));
            std::fs::write(&source, b"data").unwrap();
            conn.execute(
                "INSERT INTO files (id, path_text, path_hash, size_bytes, scanned_at, kind, extension, failed) VALUES (?1, ?2, 0, 4, 0.0, 'image', 'jpg', 0)",
                fileid_sqlite::params![id, source.to_string_lossy()],
            )
            .unwrap();
            moves.push(ipc::RestructureMove {
                file_id: id,
                source: source.to_string_lossy().into_owned(),
                destination: library.join("Sorted").join(format!("{id}.jpg")).to_string_lossy().into_owned(),
                category: "Sorted".into(),
                tier: None,
                confidence: String::new(),
                reason: None,
                content_hash: None,
                size_bytes: None,
                file_ref: None,
                modified_at: None,
            });
        }
        let payload = ipc::ApplyRestructurePayload { library_root: library.to_string_lossy().into_owned(), plan_id: None, moves, use_symlinks: false };
        let (sink, mut rx) = Sink::channel_for_test(8);
        handle_apply_restructure(sink, Arc::new(crate::util::sync::Mutex::new(conn)), payload, Arc::new(AtomicBool::new(false))).await;

        let (mut counts, mut refusal) = (None, None);
        while let Ok(event) = rx.try_recv() {
            match event.payload {
                EventPayload::RestructureApplyResult(result) => counts = Some((result.inner.applied, result.inner.failed)),
                EventPayload::Error(error) => refusal = Some((error.inner.kind, error.inner.message)),
                _ => {}
            }
        }
        assert_eq!(counts, Some((0, 2)));
        let (kind, message) = refusal.expect("a refusal");
        assert_eq!(kind, "location_read_only");
        assert!(message.contains("\u{201c}Vault\u{201d} is a read-only drive") && message.contains("1 of 2 files are on it") && message.ends_with("Nothing was moved."), "{message}");
        assert!(library.join("1.jpg").exists() && vault.join("2.jpg").exists(), "nothing moved");
        assert!(!library.join("Sorted").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// One file with a name FileID can't use must not refuse the whole inline plan: the rest move, the odd one stays, and a plain notice says why.
    // Windows cannot create a file whose name holds a newline, so the fixture exists only on Unix.
    #[cfg(unix)]
    #[fileid_rt::test]
    async fn apply_dispatch_skips_one_unusable_name_and_says_why() {
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;
        let root = std::env::temp_dir().join(format!("fileid-dispatch-badname-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let conn = crate::db::test_support::memory_db();
        let mut moves = Vec::new();
        for (index, name) in ["one.jpg", "bad\nname.jpg", "two.jpg"].iter().enumerate() {
            let source = root.join(name);
            std::fs::write(&source, b"data").unwrap();
            let file_id = index as i64 + 1;
            conn.execute(
                "INSERT INTO files (id, path_text, path_hash, size_bytes, scanned_at, kind, extension, failed, file_ref) \
                 VALUES (?1, ?2, 0, 4, 0.0, 'image', 'jpg', 0, ?3)",
                fileid_sqlite::params![file_id, source.to_string_lossy(), crate::platform::file_ref(&source).map(|v| v as i64)],
            )
            .unwrap();
            moves.push(ipc::RestructureMove {
                file_id,
                source: source.to_string_lossy().into_owned(),
                destination: root.join("Sorted").join(name).to_string_lossy().into_owned(),
                category: "Sorted".into(),
                tier: None,
                confidence: String::new(),
                reason: None,
                content_hash: None,
                size_bytes: None,
                file_ref: None,
                modified_at: None,
            });
        }
        let payload = ipc::ApplyRestructurePayload {
            library_root: root.to_string_lossy().into_owned(),
            plan_id: None,
            moves,
            use_symlinks: false,
        };
        let (sink, mut rx) = Sink::channel_for_test(8);
        handle_apply_restructure(sink, Arc::new(crate::util::sync::Mutex::new(conn)), payload, Arc::new(AtomicBool::new(false))).await;

        let mut counts = None;
        let mut notice = None;
        while let Ok(event) = rx.try_recv() {
            match event.payload {
                EventPayload::RestructureApplyResult(result) => counts = Some((result.inner.applied, result.inner.failed)),
                EventPayload::Error(error) => notice = Some((error.inner.kind, error.inner.message)),
                _ => {}
            }
        }
        assert_eq!(counts, Some((2, 1)));
        let (kind, message) = notice.expect("a notice names the skipped file");
        assert_eq!(kind, "apply_restructure_skipped");
        assert!(message.starts_with("1 file stayed where it is"), "{message}");
        assert!(message.contains("\"bad name.jpg\""), "a control character in the name is shown as a space: {message}");
        assert!(root.join("bad\nname.jpg").exists());
        assert!(root.join("Sorted/one.jpg").exists() && root.join("Sorted/two.jpg").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unusable_name_notice_counts_files() {
        assert_eq!(unusable_names_notice(&UnusableNames::default()), None);
        let many = UnusableNames { count: 3, first: Some("a\tb.jpg".into()) };
        let message = unusable_names_notice(&many).unwrap();
        assert!(message.starts_with("3 files stayed where they are"), "{message}");
        assert!(message.contains("Rename them"), "{message}");
    }

    #[test]
    fn invalid_held_row_does_not_poison_a_valid_auto_apply() {
        let root = std::env::temp_dir().join(format!(
            "fileid-spool-held-poison-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let incoming = root.join("incoming");
        std::fs::create_dir_all(&incoming).unwrap();
        let source = incoming.join("auto.jpg");
        std::fs::write(&source, b"auto").unwrap();
        let source_text = source.to_string_lossy().into_owned();

        let conn = crate::db::test_support::memory_db();
        conn.execute(
            "INSERT INTO files
                (id,path_text,path_hash,size_bytes,scanned_at,kind,extension,failed,file_ref)
             VALUES (1,?1,1,4,1.0,'image','jpg',0,?2)",
            fileid_sqlite::params![
                source_text,
                crate::platform::file_ref(&source).unwrap() as i64
            ],
        )
        .unwrap();
        let destination = root.join("Sorted").join("auto.jpg");
        let held = IpcMove {
            file_id: 999,
            source: root
                .join("incoming")
                .join("missing.jpg")
                .to_string_lossy()
                .into_owned(),
            destination: root
                .join("Sorted")
                .join("missing.jpg")
                .to_string_lossy()
                .into_owned(),
            category: "photo".into(),
            tier: Some("Mixed".into()),
            confidence: "review".into(),
            reason: None,
            ..Default::default()
        };
        let auto = IpcMove {
            file_id: 1,
            source: source.to_string_lossy().into_owned(),
            destination: destination.to_string_lossy().into_owned(),
            category: "photo".into(),
            tier: Some("Mixed".into()),
            confidence: "auto".into(),
            reason: None,
            ..Default::default()
        };
        let root_text = root.to_string_lossy().into_owned();
        let plan_dir = root.join("plans");
        let (plan_id, _) = write_stored_plan_in(
            &plan_dir,
            &root_text,
            [Ok(held), Ok(auto)],
            2,
        )
        .unwrap();
        let apply = RestructureApply::new(
            std::sync::Arc::new(crate::util::sync::Mutex::new(conn)),
            root.clone(),
            false,
        )
        .with_undo_journal_path(root.join("undo.ndjson"));

        let (result, tiers, total) =
            apply_stored_plan_in(&plan_dir, &plan_id, &root_text, &apply).unwrap();

        assert_eq!((result.applied, result.failed), (1, 0));
        assert_eq!(total, 2);
        assert_eq!((tiers.auto, tiers.review), (1, 1));
        assert!(!source.exists());
        assert_eq!(std::fs::read(&destination).unwrap(), b"auto");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stale_auto_tier_row_is_skipped_not_batch_fatal() {
        // Two Auto-tier moves where one source file was deleted after planning (a live-corpus race, not plan corruption). With ANY preflight failure aborting via `?`, zero files moved, even the healthy sibling; it must apply the healthy row and report exactly the stale one as failed.
        let root = std::env::temp_dir().join(format!(
            "fileid-stale-auto-row-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let incoming = root.join("incoming");
        std::fs::create_dir_all(&incoming).unwrap();

        let healthy_source = incoming.join("healthy.jpg");
        std::fs::write(&healthy_source, b"healthy").unwrap();
        let vanished_source = incoming.join("vanished.jpg");
        std::fs::write(&vanished_source, b"vanished").unwrap();

        let conn = crate::db::test_support::memory_db();
        for (id, path) in [(1, &healthy_source), (2, &vanished_source)] {
            conn.execute(
                "INSERT INTO files
                    (id,path_text,path_hash,size_bytes,scanned_at,kind,extension,failed,file_ref)
                 VALUES (?1,?2,?1,7,1.0,'image','jpg',0,?3)",
                fileid_sqlite::params![id, path.to_string_lossy(), crate::platform::file_ref(path).unwrap() as i64],
            )
            .unwrap();
        }

        let healthy_dest = root.join("Sorted").join("healthy.jpg");
        let vanished_dest = root.join("Sorted").join("vanished.jpg");
        let moves = [
            IpcMove {
                file_id: 1,
                source: healthy_source.to_string_lossy().into_owned(),
                destination: healthy_dest.to_string_lossy().into_owned(),
                category: "photo".into(),
                tier: Some("Mixed".into()),
                confidence: "auto".into(),
                reason: None,
                ..Default::default()
            },
            IpcMove {
                file_id: 2,
                source: vanished_source.to_string_lossy().into_owned(),
                destination: vanished_dest.to_string_lossy().into_owned(),
                category: "photo".into(),
                tier: Some("Mixed".into()),
                confidence: "auto".into(),
                reason: None,
                ..Default::default()
            },
        ];
        let root_text = root.to_string_lossy().into_owned();
        let plan_dir = root.join("plans");
        let (plan_id, _) =
            write_stored_plan_in(&plan_dir, &root_text, moves.into_iter().map(Ok), 2).unwrap();

        std::fs::remove_file(&vanished_source).unwrap();

        let apply = RestructureApply::new(
            std::sync::Arc::new(crate::util::sync::Mutex::new(conn)),
            root.clone(),
            false,
        )
        .with_undo_journal_path(root.join("undo.ndjson"));

        let (result, tiers, total) =
            apply_stored_plan_in(&plan_dir, &plan_id, &root_text, &apply)
                .expect("a stale row must not abort the whole apply");

        assert_eq!(total, 2);
        assert_eq!(tiers.auto, 2);
        assert_eq!(
            (result.applied, result.failed),
            (1, 1),
            "the healthy row must apply; only the vanished-source row is skipped"
        );
        assert!(!healthy_source.exists(), "the healthy source must have moved");
        assert_eq!(std::fs::read(&healthy_dest).unwrap(), b"healthy");
        assert!(
            !vanished_dest.exists(),
            "no file must appear at the stale row's destination"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stored_plan_preflight_cancellation_is_truthful_and_retryable() {
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;

        let root = std::env::temp_dir().join(format!(
            "fileid-spool-preflight-cancel-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let incoming = root.join("incoming");
        std::fs::create_dir_all(&incoming).unwrap();
        let source = incoming.join("a.jpg");
        std::fs::write(&source, b"payload").unwrap();
        let destination = root.join("Sorted").join("a.jpg");
        let root_text = root.to_string_lossy().into_owned();
        let plan_dir = root.join("plans");
        let (plan_id, _) = write_stored_plan_in(
            &plan_dir,
            &root_text,
            std::iter::once(Ok(IpcMove {
                file_id: 1,
                source: source.to_string_lossy().into_owned(),
                destination: destination.to_string_lossy().into_owned(),
                category: "photo".into(),
                tier: Some("Mixed".into()),
                confidence: "auto".into(),
                reason: None,
                ..Default::default()
            })),
            1,
        )
        .unwrap();
        let conn = crate::db::test_support::memory_db();
        let cancel = Arc::new(AtomicBool::new(true));
        let apply = RestructureApply::new(
            Arc::new(crate::util::sync::Mutex::new(conn)),
            root.clone(),
            false,
        )
        .with_cancel(cancel);

        let (result, tiers, total) =
            apply_stored_plan_in(&plan_dir, &plan_id, &root_text, &apply).unwrap();

        assert!(result.cancelled);
        assert_eq!((result.applied, result.failed), (0, 0));
        assert_eq!((result.planned, result.remaining), (None, None));
        assert_eq!(tiers.total(), 0);
        assert_eq!(total, 1);
        assert!(source.exists());
        assert!(!destination.exists());
        assert!(
            plan_path_in(&plan_dir, &plan_id).unwrap().exists(),
            "cancellation keeps the plan available for a retry"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn person_routing_requires_every_face_to_share_one_named_identity() {
        assert_eq!(
            unambiguous_person_name(Some("Alice"), 1, 1, 1),
            Some("Alice".to_string())
        );
        assert_eq!(
            unambiguous_person_name(Some("Alice"), 2, 2, 1),
            Some("Alice".to_string()),
            "multiple faces assigned to the same person remain unambiguous"
        );
        assert_eq!(
            unambiguous_person_name(Some("Alice"), 2, 1, 1),
            None,
            "a named plus unassigned face must not auto-file under the named person"
        );
        assert_eq!(
            unambiguous_person_name(Some("Alice"), 2, 2, 2),
            None,
            "different person IDs sharing one display name remain ambiguous"
        );
        assert_eq!(
            unambiguous_person_name(Some(" Alice \u{1f} Bob "), 2, 2, 2),
            None
        );
        assert_eq!(unambiguous_person_name(Some("\u{1f}  "), 1, 0, 0), None);
    }

    #[test]
    fn plan_query_rejects_named_unknown_and_same_name_identity_ambiguity() {
        let conn = crate::db::test_support::memory_db();
        conn.execute_batch(
            "INSERT INTO files
                (id,path_text,path_hash,size_bytes,scanned_at,kind,extension,failed)
             VALUES
                (1,'/library/one.jpg',1,1,1.0,'image','jpg',0),
                (2,'/library/two.jpg',2,1,1.0,'image','jpg',0),
                (3,'/library/three.jpg',3,1,1.0,'image','jpg',0);
             INSERT INTO persons(id,name,file_count,created_at) VALUES
                (1,'Alice',0,1.0),
                (2,'Alice',0,1.0);
             INSERT INTO face_prints(id,file_id,person_id,print_data,bbox) VALUES
                (1,1,1,x'00','{}'),
                (2,1,NULL,x'00','{}'),
                (3,2,1,x'00','{}'),
                (4,2,2,x'00','{}'),
                (5,3,1,x'00','{}'),
                (6,3,1,x'00','{}');",
        )
        .unwrap();

        let mut stmt = conn.prepare(PLAN_FILES_SQL).unwrap();
        let files = stmt
            .query_map(fileid_sqlite::params!["", "", ""], plan_row_to_file)
            .unwrap()
            .collect::<fileid_sqlite::Result<Vec<_>>>()
            .unwrap();

        assert_eq!(files.len(), 3);
        assert_eq!(files[0].person_name, None);
        assert_eq!(files[1].person_name, None);
        assert_eq!(files[2].person_name.as_deref(), Some("Alice"));
    }

    #[test]
    fn selected_library_root_is_never_a_large_plan_anchor() {
        let root = std::env::temp_dir().join(format!(
            "fileid-root-tier-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let child = root.join("Existing Album");
        std::fs::create_dir_all(&child).unwrap();
        let root_text = root.to_string_lossy();
        let child_text = child.to_string_lossy();

        assert_eq!(folder_tier(&root_text, &root_text, 100, 100), "Mixed");
        assert_eq!(
            folder_tier(&child_text, &root_text, 100, 100),
            "Anchor"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn desktop_unsorted_and_inbox_are_junk_in_large_plan_tiering() {
        // Build paths with the NATIVE separator: hardcoded "C:\Library\Desktop" mistests on Linux (backslash is a legal filename character, so `file_name()` yields the whole string and the junk basename is never seen). The engine is cross-platform and this suite runs on Linux CI.
        let root = if cfg!(windows) {
            std::path::PathBuf::from(r"C:\Library")
        } else {
            std::path::PathBuf::from("/Library")
        };
        let root_text = root.to_string_lossy();
        for name in ["Desktop", "Unsorted", "Inbox", "lib", "Photo Library", "100APPLE", "Screenshots"] {
            let folder = root.join(name);
            assert_eq!(
                folder_tier(&folder.to_string_lossy(), &root_text, 100, 100),
                "Junk",
                "{name} must tier as Junk"
            );
        }
    }

    #[test]
    fn large_plan_counts_and_spool_exclude_in_place_intents() {
        let root = std::env::temp_dir().join(format!(
            "fileid-large-plan-noops-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let canonical = root
            .join("Photos")
            .join("2024")
            .join("March")
            .join("a.jpg");
        let actionable = root.join("Inbox").join("b.jpg");
        let conn = crate::db::test_support::memory_db();
        for (id, path) in [(1_i64, canonical), (2_i64, actionable)] {
            conn.execute(
                "INSERT INTO files
                    (id,path_text,path_hash,size_bytes,modified_at,scanned_at,kind,extension,failed)
                 VALUES (?1,?2,?3,1,1710504000.0,1.0,'image','jpg',0)",
                fileid_sqlite::params![id, path.to_string_lossy(), id],
            )
            .unwrap();
        }
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(conn));
        let plan_dir = root.join("plans");

        let plan =
            plan_large_library_in(&db, &root.to_string_lossy(), &plan_dir).unwrap();

        assert_eq!(plan.moves.len(), 1);
        assert!(
            plan.moves
                .iter()
                .all(|move_| !ipc_move_is_noop(move_))
        );
        assert_eq!(
            plan.category_counts
                .iter()
                .map(|count| count.count as u64)
                .sum::<u64>(),
            1
        );
        let confidence = plan.confidence_counts.unwrap();
        assert_eq!(
            confidence
                .auto
                .saturating_add(confidence.review)
                .saturating_add(confidence.ask)
                .saturating_add(confidence.unknown),
            1
        );
        assert_eq!(plan.total_moves, None);
        assert_eq!(plan.plan_id, None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn stored_plan_destinations_are_collision_free_before_preview_and_apply() {
        let root = std::env::temp_dir().join(format!(
            "fileid-plan-collisions-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let plan_dir = root.join("plans");
        std::fs::create_dir_all(root.join("Sorted")).unwrap();
        let target = root.join("Sorted").join("UserManual.pdf");
        std::fs::write(&target, b"pre-existing").unwrap();
        let total = 33usize;
        let moves = (0..total).map(|index| IpcMove {
            file_id: index as i64,
            source: root
                .join("incoming")
                .join(format!("{index}.pdf"))
                .to_string_lossy()
                .into_owned(),
            destination: target.to_string_lossy().into_owned(),
            category: "document".into(),
            tier: Some("Mixed".into()),
            confidence: "auto".into(),
            reason: None,
            ..Default::default()
        });
        let root_text = root.to_string_lossy().into_owned();

        let (plan_id, preview) =
            write_stored_plan_in(&plan_dir, &root_text, moves.map(Ok), total).unwrap();

        assert_eq!(
            preview[0].destination,
            root.join("Sorted")
                .join("UserManual (2).pdf")
                .to_string_lossy()
        );
        assert_eq!(
            preview[total - 1].destination,
            root.join("Sorted")
                .join("UserManual (34).pdf")
                .to_string_lossy()
        );
        let (stream, total) =
            open_stored_plan_in(&plan_dir, &plan_id, &root_text).unwrap();
        let stored = stream.collect::<crate::util::error::Result<Vec<_>>>().unwrap();
        assert_eq!(total, 33);
        let unique: std::collections::HashSet<_> = stored
            .iter()
            .map(|move_| move_.destination.to_lowercase())
            .collect();
        assert_eq!(unique.len(), stored.len());
        assert!(
            stored
                .iter()
                .all(|move_| Path::new(&move_.destination) != target),
            "the pre-existing destination must never be claimed"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn stored_plan_late_row_tampering_fails_before_any_move_or_journal() {
        let root = std::env::temp_dir().join(format!(
            "fileid-plan-preflight-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let incoming = root.join("incoming");
        let plan_dir = root.join("plans");
        std::fs::create_dir_all(&incoming).unwrap();
        let conn = crate::db::test_support::memory_db();
        let mut moves = Vec::new();
        for index in 0..4 {
            let source = incoming.join(format!("{index}.jpg"));
            std::fs::write(&source, format!("payload-{index}")).unwrap();
            let source_text = source.to_string_lossy().into_owned();
            let file_ref = crate::platform::file_ref(&source).unwrap() as i64;
            conn.execute(
                "INSERT INTO files
                    (id,path_text,path_hash,size_bytes,scanned_at,kind,extension,failed,file_ref)
                 VALUES (?1,?2,?3,10,1.0,'image','jpg',0,?4)",
                fileid_sqlite::params![index + 1, source_text, index + 1, file_ref],
            )
            .unwrap();
            moves.push(IpcMove {
                file_id: index + 1,
                source: source_text,
                destination: root
                    .join("Sorted")
                    .join(format!("{index}.jpg"))
                    .to_string_lossy()
                    .into_owned(),
                category: "photo".into(),
                tier: Some("Mixed".into()),
                confidence: "auto".into(),
                reason: None,
                ..Default::default()
            });
        }
        let root_text = root.to_string_lossy().into_owned();
        let (plan_id, _) = write_stored_plan_in(
            &plan_dir,
            &root_text,
            moves.iter().cloned().map(Ok),
            moves.len(),
        )
        .unwrap();
        let plan_path = plan_path_in(&plan_dir, &plan_id).unwrap();
        let original = std::fs::read_to_string(&plan_path).unwrap();
        let original_lines: Vec<String> = original.lines().map(str::to_string).collect();
        let original_last: IpcMove =
            fileid_json::from_str(original_lines.last().unwrap()).unwrap();
        let write_last = |move_: &IpcMove| {
            let mut lines = original_lines.clone();
            *lines.last_mut().unwrap() = fileid_json::to_string(move_).unwrap();
            std::fs::write(&plan_path, format!("{}\n", lines.join("\n"))).unwrap();
        };

        let journal_path = root.join("undo.json");
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(conn));
        let apply = RestructureApply::new(db, root.clone(), false)
            .with_strict_destinations()
            .with_undo_journal_path(journal_path.clone());
        let assert_rejected = |expected: &str| {
            let error = apply_stored_plan_in(&plan_dir, &plan_id, &root_text, &apply)
                .expect_err("tampered plan must fail before apply");
            let detail = format!("{error:#}");
            assert!(
                detail.contains(expected),
                "unexpected preflight error: {detail}"
            );
            for index in 0..4 {
                assert_eq!(
                    std::fs::read_to_string(incoming.join(format!("{index}.jpg"))).unwrap(),
                    format!("payload-{index}")
                );
                let destination = root.join("Sorted").join(format!("{index}.jpg"));
                if destination.exists() {
                    assert_eq!(
                        std::fs::read(&destination).unwrap(),
                        b"appeared after planning",
                        "preflight must not create or replace a destination"
                    );
                }
            }
            assert!(
                !journal_path.exists(),
                "preflight failure must not create or replace an undo journal"
            );
        };

        let mut tampered = original_last.clone();
        tampered.file_id = moves[0].file_id;
        write_last(&tampered);
        assert_rejected("duplicate file ID");

        tampered = original_last.clone();
        tampered.source = moves[0].source.clone();
        write_last(&tampered);
        assert_rejected("duplicate source");

        tampered = original_last.clone();
        tampered.destination = root
            .parent()
            .unwrap()
            .join("outside.jpg")
            .to_string_lossy()
            .into_owned();
        write_last(&tampered);
        assert_rejected("outside the selected library root");

        tampered = original_last.clone();
        tampered.destination = Path::new(&moves[0].destination)
            .parent()
            .unwrap()
            .join("0.JPG")
            .to_string_lossy()
            .into_owned();
        write_last(&tampered);
        assert_rejected("duplicate destination");

        // A destination collision that appears after planning is a row's relationship to the live corpus changing, not a corrupt plan (unlike the structural "duplicate destination" case above), so preflight must not abort every other move over it; apply_iter_with's strict-destinations skip handles it.
        tampered = original_last.clone();
        std::fs::create_dir_all(root.join("Sorted")).unwrap();
        std::fs::write(&tampered.destination, b"appeared after planning").unwrap();
        write_last(&tampered);
        let (result, _, _) = apply_stored_plan_in(&plan_dir, &plan_id, &root_text, &apply)
            .expect("a stale destination collision must not abort the whole apply");
        assert_eq!(
            (result.applied, result.failed),
            (3, 1),
            "the 3 untampered moves must apply; only the collided row is skipped"
        );
        assert_eq!(
            std::fs::read(&tampered.destination).unwrap(),
            b"appeared after planning",
            "the file that raced into the destination must not be overwritten"
        );
        for index in 0..3 {
            assert!(
                !incoming.join(format!("{index}.jpg")).exists(),
                "untampered source {index} must have moved"
            );
        }

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn stored_plan_writer_rejects_a_declared_count_mismatch() {
        let root = std::env::temp_dir().join(format!(
            "fileid-plan-count-write-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let move_ = IpcMove {
            file_id: 1,
            source: root.join("a.jpg").to_string_lossy().into_owned(),
            destination: root.join("Sorted/a.jpg").to_string_lossy().into_owned(),
            category: "photo".into(),
            tier: None,
            confidence: "auto".into(),
            reason: None,
            ..Default::default()
        };

        let error = write_stored_plan_in(
            &root,
            &root.to_string_lossy(),
            std::iter::once(Ok(move_)),
            2,
        )
        .unwrap_err();

        assert!(
            format!("{error:#}").contains("declared 2 moves but produced 1")
        );
        assert!(
            std::fs::read_dir(&root)
                .unwrap()
                .flatten()
                .all(|entry| entry.path().extension().and_then(|ext| ext.to_str()) != Some("ndjson"))
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn stored_plan_writer_never_previews_or_persists_noops() {
        let root = std::env::temp_dir().join(format!(
            "fileid-plan-noop-write-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let root_text = root.to_string_lossy().into_owned();
        let no_op_path = root.join("Photos").join("a.jpg").to_string_lossy().into_owned();
        let no_op = IpcMove {
            file_id: 1,
            source: no_op_path.clone(),
            destination: no_op_path,
            category: "photo".into(),
            tier: Some("Anchor".into()),
            confidence: "auto".into(),
            reason: None,
            ..Default::default()
        };
        let actionable = IpcMove {
            file_id: 2,
            source: root.join("Inbox").join("b.jpg").to_string_lossy().into_owned(),
            destination: root.join("Photos").join("b.jpg").to_string_lossy().into_owned(),
            category: "photo".into(),
            tier: Some("Junk".into()),
            confidence: "review".into(),
            reason: None,
            ..Default::default()
        };

        let (plan_id, preview) = write_stored_plan_in(
            &root,
            &root_text,
            [Ok(no_op), Ok(actionable.clone())],
            1,
        )
        .unwrap();
        let (stored, total) = open_stored_plan_in(&root, &plan_id, &root_text).unwrap();
        let stored = stored.collect::<crate::util::error::Result<Vec<_>>>().unwrap();

        assert_eq!(total, 1);
        assert_eq!(preview.len(), 1);
        assert_eq!(preview[0].file_id, actionable.file_id);
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].file_id, actionable.file_id);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn stored_plan_reader_rejects_clean_truncation_and_extra_rows() {
        let root = std::env::temp_dir().join(format!(
            "fileid-plan-count-read-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let root_text = root.to_string_lossy().into_owned();
        let make_move = |id| IpcMove {
            file_id: id,
            source: root.join(format!("{id}.jpg")).to_string_lossy().into_owned(),
            destination: root
                .join("Sorted")
                .join(format!("{id}.jpg"))
                .to_string_lossy()
                .into_owned(),
            category: "photo".into(),
            tier: None,
            confidence: "auto".into(),
            reason: None,
            ..Default::default()
        };
        let (plan_id, preview) = write_stored_plan_in(
            &root,
            &root_text,
            [Ok(make_move(1)), Ok(make_move(2))],
            2,
        )
        .unwrap();
        let path = plan_path_in(&root, &plan_id).unwrap();
        let original = std::fs::read_to_string(&path).unwrap();
        let mut lines: Vec<_> = original.lines().collect();
        lines.pop();
        std::fs::write(&path, format!("{}\n", lines.join("\n"))).unwrap();

        let (stream, _) = open_stored_plan_in(&root, &plan_id, &root_text).unwrap();
        let results: Vec<_> = stream.collect();
        assert_eq!(results.len(), 2);
        assert!(results[1]
            .as_ref()
            .unwrap_err()
            .to_string()
            .contains("ended early"));

        std::fs::write(
            &path,
            format!(
                "{original}{}\n",
                fileid_json::to_string(&preview[0]).unwrap()
            ),
        )
        .unwrap();
        let (stream, _) = open_stored_plan_in(&root, &plan_id, &root_text).unwrap();
        let results: Vec<_> = stream.collect();
        assert_eq!(results.len(), 3);
        assert!(results[2]
            .as_ref()
            .unwrap_err()
            .to_string()
            .contains("more moves than declared"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[fileid_rt::test]
    async fn respect_moves_survive_the_plan_and_their_folders_are_not_kept() {
        let root = std::env::temp_dir().join(format!("fileid-respect-plan-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let conn = crate::db::test_support::memory_db();
        let sep19 = 1_789_840_800.0;
        let mar1 = 1_772_388_000.0;
        let mut rows: Vec<(String, f64)> = (0..5)
            .map(|i| (format!("DCIM/100MSDCF/DSC0000{i}.JPG"), sep19 + f64::from(i) * 600.0))
            .collect();
        rows.extend((0..3).map(|i| (format!("Event/Photos/JPEGs/D{i}.ARW"), mar1 + f64::from(i) * 60.0)));
        rows.extend((0..2).map(|i| (format!("Event/Photos/JPEGs/D{i}.JPG"), mar1 + f64::from(i) * 60.0)));
        rows.extend((0..2).map(|i| (format!("Event/Photos/RAWs/R{i}.ARW"), mar1 + f64::from(i) * 60.0)));
        for (index, (relative, time)) in rows.iter().enumerate() {
            let path = root.join(relative);
            let extension = path.extension().unwrap().to_string_lossy().to_lowercase();
            conn.execute(
                "INSERT INTO files(id, path_text, path_hash, size_bytes, created_at, modified_at,
                                   scanned_at, kind, extension)
                 VALUES (?1, ?2, ?1, 1000, ?3, ?3, ?3, 'image', ?4)",
                fileid_sqlite::params![index as i64 + 1, path.to_string_lossy(), time, extension],
            )
            .unwrap();
        }
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(conn));
        let (sink, mut events) = Sink::channel_for_test(8);
        let payload = ipc::PlanRestructurePayload {
            library_root: root.to_string_lossy().into_owned(),
            supports_paged_plans: false,
        };
        handle_plan_restructure(sink, db, payload, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false))).await;
        let plan = loop {
            match events.recv().await.expect("plan event").payload {
                EventPayload::RestructurePlan(plan) => break plan.inner,
                EventPayload::Error(err) => panic!("planning failed: {}", err.inner.message),
                _ => {}
            }
        };
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(plan.moves.len(), 8, "{:?}", plan.moves);
        let dcim: Vec<_> = plan.moves.iter().filter(|m| m.source.contains("100MSDCF")).collect();
        assert_eq!(dcim.len(), 5);
        let day = Path::new(&dcim[0].destination).parent().unwrap().to_path_buf();
        assert_eq!(day.parent().unwrap(), root.join("Photos").join("2026"));
        assert!(dcim.iter().all(|m| Path::new(&m.destination).parent() == Some(day.as_path())));
        let corrections: Vec<_> = plan.moves.iter().filter(|m| m.source.contains("JPEGs")).collect();
        assert_eq!(corrections.len(), 3);
        for m in &corrections {
            let name = Path::new(&m.source).file_name().unwrap();
            assert_eq!(Path::new(&m.destination), root.join("Event/Photos/RAWs").join(name));
        }
        assert!(plan.moves.iter().all(|m| m.tier.as_deref() != Some("Anchor")), "{:?}", plan.moves);
        let tiles = plan.folder_classifications.expect("folder tiles");
        assert_eq!(tiles.anchor_folders, 1, "only Event/Photos/RAWs stays as kept");
    }

    // On a case-insensitive volume `misc/` and `Misc/` are one folder, so the
    // move is a no-op; on a case-sensitive one they are two and the move is real.
    #[fileid_rt::test]
    async fn both_planners_follow_the_volumes_case_rules_for_a_case_only_destination() {
        let root = std::env::temp_dir().join(format!("fileid-case-planner-{}", crate::util::uuid::Uuid::new_v4()));
        let source = root.join("misc").join("a.bin");
        let destination = root.join("Misc").join("a.bin");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, b"image").unwrap();
        let case_insensitive = destination.exists();
        let conn = crate::db::test_support::memory_db();
        conn.execute(
            "INSERT INTO files (id, path_text, path_hash, size_bytes, created_at, modified_at, scanned_at, kind, extension, failed)
             VALUES (1, ?1, 1, 5, 1710504000.0, 1710504000.0, 1710504000.0, 'other', 'bin', 0)",
            fileid_sqlite::params![source.to_string_lossy()],
        )
        .unwrap();
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(conn));
        let root_text = root.to_string_lossy().into_owned();

        let large = plan_large_library_in(&db, &root_text, &root.join("plans")).unwrap();
        let (sink, mut events) = Sink::channel_for_test(8);
        let payload = ipc::PlanRestructurePayload { library_root: root_text.clone(), supports_paged_plans: false };
        handle_plan_restructure(sink, db, payload, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false))).await;
        let small = loop {
            match events.recv().await.expect("plan event").payload {
                EventPayload::RestructurePlan(plan) => break plan.inner,
                EventPayload::Error(err) => panic!("planning failed: {}", err.inner.message),
                _ => {}
            }
        };
        let _ = std::fs::remove_dir_all(&root);

        let destinations = |moves: &[IpcMove]| moves.iter().map(|m| m.destination.clone()).collect::<Vec<_>>();
        let expected = if case_insensitive { Vec::new() } else { vec![destination.to_string_lossy().into_owned()] };
        assert_eq!(destinations(&small.moves), expected, "small planner, case-insensitive volume: {case_insensitive}");
        assert_eq!(destinations(&large.moves), expected, "stored planner, case-insensitive volume: {case_insensitive}");
    }
}
