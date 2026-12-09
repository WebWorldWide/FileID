//! Deep Analyze in the Mac-hosted engine: the batch loop of `run_deep_analyze_batch` with the MLX analysis
//! (`crate::apple::vlm`) as the only backend. Events: loading, per-file progress with the live caption, one
//! `deepAnalyzeFileDone` per file and a single terminal complete.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::util::sync::Mutex;

use super::deep_analyze::{append_caption_chunk, batch_eta_seconds, emit_scope_failure, fetch_naming, same_people, SOURCE_CHANGED, scoped_catalog_path, ScopeFailure};
use super::deep_scope::{DeepScope, ScopeError};
use crate::apple::vlm::{self, Event, MlxLease, Resident};
use crate::ipc::{
    sink::Sink, DeepAnalyzeComplete, DeepAnalyzeFileDone, DeepAnalyzeProgress, DeepAnalyzeStarting, DeepAnalyzeStartingPhase,
    EngineError, EventPayload, IpcEvent, ModelDownloadProgress, Wrap,
};
use crate::pipeline::deep_analyze::{analyze_file_via_mlx, AnalyzeMode};

fn complete(model_kind: &str, processed: u64, failed: u64, started: Instant, cancelled: bool) -> DeepAnalyzeComplete {
    DeepAnalyzeComplete { processed, failed, total_seconds: started.elapsed().as_secs_f64(), model_kind: model_kind.to_owned(), cancelled }
}

async fn send_complete(sink: &Sink, complete: DeepAnalyzeComplete) {
    sink.send(IpcEvent::now(EventPayload::DeepAnalyzeComplete(Wrap::new(complete)))).await;
}

fn load_progress(sink: &Sink, model_kind: &str) -> impl FnMut(Event) + use<> {
    let sink = sink.clone();
    let model_kind = model_kind.to_owned();
    move |event| {
        if let Event::Progress(value) = event {
            let bytes = |key: &str| value[key].as_u64().filter(|bytes| *bytes > 0);
            let _ = sink.try_send(IpcEvent::now(EventPayload::ModelDownloadProgress(Wrap::new(ModelDownloadProgress {
                model_kind: model_kind.clone(),
                fraction: value["fraction"].as_f64().unwrap_or(0.0),
                message: value["message"].as_str().unwrap_or_default().to_owned(),
                bytes_done: bytes("bytesDone"),
                total_bytes: bytes("totalBytes"),
            }))));
        }
    }
}

/// `AIModelKind(rawValue:)` refuses a kind outside the favourites and catalog: one failure, true when refused.
async fn refuse_unknown_kind(sink: &Sink, model_kind: &str) -> bool {
    if crate::models::mlx::repo(model_kind).is_some() {
        return false;
    }
    sink.send(
        EngineError::new("unknown_model", "This copy of FileID doesn't have that AI model. Pick another one in Settings.")
            .with_model(model_kind.to_owned())
            .into_event(),
    )
    .await;
    send_complete(sink, DeepAnalyzeComplete { total_seconds: 0.0, ..complete(model_kind, 0, 1, Instant::now(), false) }).await;
    true
}

/// What is sent before resolving targets: the refusal of an unknown kind, or "Queued" then "Finding files to
/// analyze…". False when refused (terminal event sent).
pub(crate) async fn announce(sink: &Sink, model_kind: &str) -> bool {
    if refuse_unknown_kind(sink, model_kind).await {
        return false;
    }
    for (phase, message) in [
        (DeepAnalyzeStartingPhase::Queued, "Queued"),
        (DeepAnalyzeStartingPhase::ResolvingTargets, "Finding files to analyze…"),
    ] {
        sink.send(IpcEvent::now(EventPayload::DeepAnalyzeStarting(Wrap::new(DeepAnalyzeStarting {
            model_kind: model_kind.to_owned(),
            phase,
            message: message.to_owned(),
        }))))
        .await;
    }
    true
}

pub(crate) fn display_name(kind: &str) -> String {
    vlm::model_spec(kind).ok().and_then(|spec| spec["displayName"].as_str().map(str::to_owned)).unwrap_or_else(|| kind.to_owned())
}

/// Emits the failure and terminal complete itself and returns `None` when the batch can't start. A model refused for memory alone gives way to the largest smaller installed one, so a busy Mac runs the batch with what fits.
async fn start(sink: &Sink, model_kind: &str, cancel: &Arc<AtomicBool>, started: Instant) -> Option<MlxLease> {
    if !vlm::installed(model_kind) {
        sink.send(
            EngineError::new(
                "vlm_model_missing",
                format!("The {} model isn't installed yet. Install it from the Deep Analyze tab, then try again.", display_name(model_kind)),
            )
            .with_model(model_kind.to_owned())
            .into_event(),
        )
        .await;
        send_complete(sink, complete(model_kind, 0, 0, started, false)).await;
        return None;
    }
    let mut candidates = vec![model_kind.to_owned()];
    candidates.extend(crate::models::resident_model::smaller_installed(model_kind));
    for (index, kind) in candidates.iter().enumerate() {
        let display = display_name(kind);
        let message = match index {
            0 => format!("Loading {display}…"),
            _ => format!("Not enough memory is free for {}; loading {display} instead…", display_name(&candidates[index - 1])),
        };
        sink.send(IpcEvent::now(EventPayload::DeepAnalyzeStarting(Wrap::new(DeepAnalyzeStarting {
            model_kind: kind.clone(),
            phase: DeepAnalyzeStartingPhase::LoadingModel,
            message,
        }))))
        .await;
        match Resident::shared().acquire(kind, cancel, load_progress(sink, kind)).await {
            Ok(lease) => return Some(lease),
            Err(_) if cancel.load(Ordering::Relaxed) => {
                send_complete(sink, complete(model_kind, 0, 0, started, true)).await;
                return None;
            }
            Err(error) if index + 1 < candidates.len() && error.downcast_ref::<crate::util::model_memory::MemoryShortfall>().is_some() => {}
            Err(error) => {
                fileid_log::warn!(error = %format!("{error:#}"), model = %kind, "the description model could not be loaded");
                sink.send(EngineError::new("deep_load_failed", load_failure_message(&display, &error)).into_event()).await;
                send_complete(sink, complete(model_kind, 0, 0, started, false)).await;
                return None;
            }
        }
    }
    None
}

/// A memory shortfall already carries a plain sentence; anything else stays in the log.
fn load_failure_message(display: &str, error: &crate::util::error::Error) -> String {
    match error.chain().find_map(|cause| cause.downcast_ref::<crate::util::model_memory::MemoryShortfall>()) {
        Some(shortfall) => shortfall.to_string(),
        None => format!("FileID couldn’t load {display}. Try again, or choose a smaller model in Settings."),
    }
}

fn already_done(db: &Mutex<fileid_sqlite::Connection>, file_id: i64, model_kind: &str, tags_only: bool) -> bool {
    let sql = if tags_only {
        "SELECT EXISTS(SELECT 1 FROM files WHERE id=?1 AND vlm_model=?2)"
    } else {
        "SELECT EXISTS(SELECT 1 FROM files WHERE id=?1 AND vlm_full_model=?2)"
    };
    db.lock().query_row(sql, fileid_sqlite::params![file_id, model_kind], |row| row.get::<_, bool>(0)).unwrap_or(false)
}

/// Drops what `model_kind` already described, in a few queries, so a finished library neither loads the model nor
/// walks every file.
fn not_yet_described(db: &Mutex<fileid_sqlite::Connection>, file_ids: Vec<i64>, model_kind: &str, tags_only: bool) -> Vec<i64> {
    let column = if tags_only { "vlm_model" } else { "vlm_full_model" };
    let mut done = std::collections::HashSet::new();
    for chunk in file_ids.chunks(500) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!("SELECT id FROM files WHERE {column} = ? AND id IN ({marks})");
        let conn = db.lock();
        let Ok(mut statement) = conn.prepare(&sql) else { continue };
        let params = std::iter::once(fileid_sqlite::types::Value::Text(model_kind.to_owned()))
            .chain(chunk.iter().map(|id| fileid_sqlite::types::Value::Integer(*id)));
        if let Ok(rows) = statement.query_map(fileid_sqlite::params_from_iter(params), |row| row.get::<_, i64>(0)) {
            done.extend(rows.flatten());
        }
    }
    file_ids.into_iter().filter(|id| !done.contains(id)).collect()
}

fn image_path(db: &Mutex<fileid_sqlite::Connection>, file_id: i64) -> Option<std::path::PathBuf> {
    db.lock()
        .query_row("SELECT path_text FROM files WHERE id=?1 AND kind='image'", [file_id], |row| row.get::<_, String>(0))
        .ok()
        .map(std::path::PathBuf::from)
}

fn caption_stream(sink: &Sink, model_kind: &str, processed: u64, total: u64, eta: Option<f64>, path: Option<String>) -> impl FnMut(&str) + use<> {
    let sink = sink.clone();
    let model_kind = model_kind.to_owned();
    let buffer = Arc::new(Mutex::new(String::new()));
    let mut last = Instant::now().checked_sub(Duration::from_millis(500)).unwrap_or_else(Instant::now);
    move |chunk: &str| {
        append_caption_chunk(&buffer, chunk);
        let now = Instant::now();
        if now.duration_since(last) < Duration::from_millis(250) {
            return;
        }
        last = now;
        let _ = sink.try_send(IpcEvent::now(EventPayload::DeepAnalyzeProgress(Wrap::new(DeepAnalyzeProgress {
            processed,
            total,
            eta_seconds: eta,
            current_path: path.clone(),
            model_kind: model_kind.clone(),
            current_caption: Some(buffer.lock().clone()),
        }))));
    }
}

/// Keeps proposed names unique per folder.
fn reserve_name(
    db: &Arc<Mutex<fileid_sqlite::Connection>>,
    file_id: i64,
    name: Option<String>,
    reserved: &mut std::collections::HashSet<String>,
) -> Option<String> {
    use crate::pipeline::deep_analyze_naming::{reserve_proposed_name, RESERVES_PROPOSED_NAMES};
    if !RESERVES_PROPOSED_NAMES || name.is_none() {
        return name;
    }
    let conn = db.lock();
    let path: String = conn.query_row("SELECT path_text FROM files WHERE id=?1", [file_id], |row| row.get(0)).unwrap_or_default();
    let unique = reserve_proposed_name(name.clone(), &path, reserved);
    if unique != name
        && let Err(error) = conn.execute("UPDATE files SET vlm_proposed_name=?1 WHERE id=?2", fileid_sqlite::params![unique, file_id])
    {
        fileid_log::warn!(?error, file_id, "storing the reserved proposed name failed");
        return name;
    }
    unique
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_batch(
    sink: Sink,
    db: Arc<Mutex<fileid_sqlite::Connection>>,
    model_kind: &str,
    mut file_ids: Vec<i64>,
    cancel: Arc<AtomicBool>,
    skip_existing: bool,
    tags_only: bool,
    propose_renames: bool,
    scope: Option<DeepScope>,
) {
    let started = Instant::now();
    if refuse_unknown_kind(&sink, model_kind).await {
        return;
    }
    if cancel.load(Ordering::Relaxed) {
        send_complete(&sink, complete(model_kind, 0, 0, started, true)).await;
        return;
    }
    if file_ids.is_empty() {
        send_complete(&sink, complete(model_kind, 0, 0, started, false)).await;
        return;
    }
    if let Some(scope) = &scope
        && let Err(error) = scope.validate_current_roots()
    {
        emit_scope_failure(&sink, complete(model_kind, 0, 1, started, cancel.load(Ordering::Relaxed)), &ScopeFailure::from_error(&error.into())).await;
        return;
    }
    if skip_existing {
        file_ids = not_yet_described(&db, file_ids, model_kind, tags_only);
        if file_ids.is_empty() {
            send_complete(&sink, complete(model_kind, 0, 0, started, false)).await;
            return;
        }
    }
    let mode = if tags_only {
        AnalyzeMode::TagsOnly
    } else if propose_renames {
        AnalyzeMode::Both
    } else {
        AnalyzeMode::CaptionAndTags
    };
    let Some(mut lease) = start(&sink, model_kind, &cancel, started).await else { return };
    let running = lease.kind().to_owned();
    let model_kind = running.as_str();

    let total = file_ids.len() as u64;
    let grouping = crate::pipeline::near_duplicate_grouping::plan(&db.lock(), &file_ids);
    let ordered = grouping.ordered.clone();
    let mut shared: std::collections::HashMap<usize, (i64, Vec<String>, Option<String>)> = std::collections::HashMap::new();
    let mut reserved = std::collections::HashSet::new();
    let (mut processed, mut failed) = (0u64, 0u64);
    let batch_started = Instant::now();
    let mut rolling_fps = 0.0f64;

    for (index, file_id) in ordered.iter().copied().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            send_complete(&sink, complete(model_kind, processed, failed, started, true)).await;
            return;
        }
        if let Some(scope) = &scope
            && let Err(error) = scoped_catalog_path(&db, scope, file_id)
        {
            if super::deep_analyze::file_left_the_scope(&error) {
                failed += 1;
                continue;
            }
            emit_scope_failure(&sink, complete(model_kind, processed, failed + 1, started, cancel.load(Ordering::Relaxed)), &ScopeFailure::from_error(&error)).await;
            return;
        }
        if skip_existing && already_done(&db, file_id, model_kind, tags_only) {
            continue;
        }
        let group = grouping.group_of.get(&file_id).copied();
        let suffix = grouping.suffixes.get(&file_id).cloned().unwrap_or_default();
        if let Some((from_id, from_faces, base_name)) = group.and_then(|g| shared.get(&g)).cloned() {
            let inherited = {
                let conn = db.lock();
                fetch_naming(&conn, file_id).ok().filter(|context| from_id != file_id && same_people(&context.subjects, &from_faces)).map(|context| {
                    let name = base_name.as_deref().map(|name| crate::pipeline::near_duplicate_grouping::appending_sequence(name, &suffix));
                    crate::pipeline::deep_analyze::inherit_vlm_results(&conn, file_id, from_id, model_kind, mode, name.as_deref(), &context)
                })
            };
            match inherited {
                Some(Ok(mut out)) => {
                    out.proposed_name = reserve_name(&db, file_id, out.proposed_name, &mut reserved);
                    processed += 1;
                    sink.send(IpcEvent::now(EventPayload::DeepAnalyzeFileDone(Wrap::new(DeepAnalyzeFileDone {
                        file_id: out.file_id,
                        description: out.description.unwrap_or_default(),
                        proposed_name: out.proposed_name,
                        model_kind: model_kind.to_owned(),
                        inherited_from_file_id: Some(from_id),
                    }))))
                    .await;
                    continue;
                }
                Some(Err(error)) => fileid_log::warn!(?error, file_id, "inherit near-duplicate caption failed"),
                None => {}
            }
        }

        let current_path: Option<String> =
            db.lock().query_row("SELECT path_text FROM files WHERE id = ?1", [file_id], |row| row.get(0)).ok();
        let eta = batch_eta_seconds(rolling_fps, index as u64, total);
        sink.send(IpcEvent::now(EventPayload::DeepAnalyzeProgress(Wrap::new(DeepAnalyzeProgress {
            processed: index as u64,
            total,
            eta_seconds: eta,
            current_path: current_path.clone(),
            model_kind: model_kind.to_owned(),
            current_caption: None,
        }))))
        .await;

        // A queued Chat answer gets the model between files; weights stay loaded.
        if Resident::shared().has_waiters() {
            drop(lease);
            fileid_rt::task::yield_now().await;
            match Resident::shared().acquire(model_kind, &cancel, load_progress(&sink, model_kind)).await {
                Ok(again) => lease = again,
                Err(error) => {
                    let cancelled = cancel.load(Ordering::Relaxed);
                    if cancelled {
                        send_complete(&sink, complete(model_kind, processed, failed, started, true)).await;
                    } else {
                        emit_scope_failure(&sink, complete(model_kind, processed, failed, started, false), &ScopeFailure { message: load_failure_message(&display_name(model_kind), &error), detail: format!("{error:#}") }).await;
                    }
                    return;
                }
            }
        }
        if let Some(next) = ordered[index + 1..]
            .iter()
            .find(|next| group.is_none() || grouping.group_of.get(next).copied() != group)
            .and_then(|next| image_path(&db, *next))
        {
            lease.prefetch(&next).await;
        }

        let file_started = Instant::now();
        let loaded = fetch_naming(&db.lock(), file_id);
        let context = match loaded {
            Ok(context) => context,
            Err(error) => {
                failed += 1;
                fileid_log::warn!(%error, file_id, "naming evidence unavailable");
                sink.send(EngineError::new("deep_source_changed", SOURCE_CHANGED).into_event()).await;
                continue;
            }
        };
        let on_token = caption_stream(&sink, model_kind, index as u64, total, eta, current_path);
        let outcome =
            analyze_file_via_mlx(db.clone(), &mut lease, file_id, model_kind, mode, cancel.clone(), &context, on_token, scope.as_ref()).await;
        let seconds = file_started.elapsed().as_secs_f64();
        if seconds > 0.0 {
            rolling_fps = if rolling_fps <= 0.0 { 1.0 / seconds } else { 0.7 * rolling_fps + 0.3 / seconds };
        }
        if cancel.load(Ordering::Relaxed) {
            send_complete(&sink, complete(model_kind, processed, failed, started, true)).await;
            return;
        }
        let outcome = match (outcome, group) {
            (Ok(mut out), Some(g)) if !shared.contains_key(&g) => {
                let base_name = out.proposed_name.clone();
                if let Some(name) = base_name.as_deref().filter(|_| !suffix.is_empty()) {
                    let named = crate::pipeline::near_duplicate_grouping::appending_sequence(name, &suffix);
                    if db.lock().execute("UPDATE files SET vlm_proposed_name=?1 WHERE id=?2", fileid_sqlite::params![named, file_id]).is_ok() {
                        out.proposed_name = Some(named);
                    }
                }
                shared.insert(g, (file_id, context.subjects.clone(), base_name));
                Ok(out)
            }
            (other, _) => other,
        };
        match outcome {
            Ok(mut out) => {
                out.proposed_name = reserve_name(&db, file_id, out.proposed_name, &mut reserved);
                processed += 1;
                sink.send(IpcEvent::now(EventPayload::DeepAnalyzeFileDone(Wrap::new(DeepAnalyzeFileDone {
                    file_id: out.file_id,
                    description: out.description.unwrap_or_default(),
                    proposed_name: out.proposed_name,
                    model_kind: model_kind.to_owned(),
                    inherited_from_file_id: None,
                }))))
                .await;
            }
            Err(error) if error.downcast_ref::<ScopeError>().is_some() => {
                emit_scope_failure(&sink, complete(model_kind, processed, failed + 1, started, false), &ScopeFailure::from_error(&error)).await;
                return;
            }
            Err(error) => {
                failed += 1;
                fileid_log::warn!(?error, file_id, "deep analyze file failed");
            }
        }
    }
    fileid_log::info!(processed, failed, seconds = batch_started.elapsed().as_secs_f64(), "[DEEP] MLX batch done");
    send_complete(&sink, complete(model_kind, processed, failed, started, false)).await;
}

#[cfg(test)]
mod tests {
    use crate::util::error::format_err;
    use super::*;

    fn library_with(rows: &[(&str, &str, i64, Option<&str>)]) -> Arc<Mutex<fileid_sqlite::Connection>> {
        let db = Arc::new(Mutex::new(crate::db::test_support::memory_db()));
        for (path, kind, failed, full_model) in rows {
            db.lock()
                .execute(
                    "INSERT INTO files (path_text, path_hash, size_bytes, scanned_at, kind, extension, failed, vlm_full_model) VALUES (?1, 0, 1, 0.0, ?2, '', ?3, ?4)",
                    fileid_sqlite::params![path, kind, failed, full_model],
                )
                .unwrap();
        }
        db
    }

    fn drain(mut rx: fileid_rt::sync::mpsc::Receiver<IpcEvent>) -> Vec<EventPayload> {
        let mut out = Vec::new();
        while let Ok(event) = rx.try_recv() {
            out.push(event.payload);
        }
        out
    }

    #[fileid_rt::test]
    async fn a_fully_described_library_finishes_without_loading_the_model() {
        let db = library_with(&[("/lib/a.jpg", "image", 0, Some("qwen3_vl_2b")), ("/lib/b.jpg", "image", 0, Some("qwen3_vl_2b"))]);
        let (sink, rx) = Sink::channel_for_test(64);
        run_batch(sink, db, "qwen3_vl_2b", vec![1, 2], Arc::new(AtomicBool::new(false)), true, false, true, None).await;
        let events = drain(rx);
        assert_eq!(events.len(), 1, "only the terminal event: {}", events.len());
        assert!(matches!(&events[0], EventPayload::DeepAnalyzeComplete(done) if done.inner.processed == 0 && done.inner.failed == 0 && !done.inner.cancelled));
    }

    #[test]
    fn only_files_the_model_has_not_described_are_kept() {
        let db = library_with(&[("/lib/a.jpg", "image", 0, Some("qwen3_vl_2b")), ("/lib/b.jpg", "image", 0, Some("gemma_3_4b")), ("/lib/c.jpg", "image", 0, None)]);
        assert_eq!(not_yet_described(&db, vec![1, 2, 3], "qwen3_vl_2b", false), vec![2, 3]);
    }

    #[test]
    fn a_load_failure_shows_a_plain_sentence_not_the_error_chain() {
        let error = format_err!("mlx: weights.safetensors: Os {{ code: 2 }}").context("loading qwen3_vl_2b");
        let message = load_failure_message("Qwen3-VL 2B", &error);
        assert_eq!(message, "FileID couldn’t load Qwen3-VL 2B. Try again, or choose a smaller model in Settings.");
        let shortfall: crate::util::error::Error = crate::util::model_memory::MemoryShortfall("Not enough memory is free.".into()).into();
        assert_eq!(load_failure_message("Qwen3-VL 2B", &shortfall.context("admission")), "Not enough memory is free.");
    }

    #[fileid_rt::test]
    async fn describing_a_file_that_cannot_be_described_says_so() {
        let db = library_with(&[("/lib/gone.jpg", "image", 1, None)]);
        let (sink, rx) = Sink::channel_for_test(64);
        let payload = crate::ipc::DeepAnalyzeFilePayload { file_id: 1, model_kind: "qwen3_vl_2b".into() };
        crate::commands::deep_analyze::handle_deep_analyze_file(sink, db, payload, Arc::new(AtomicBool::new(false))).await;
        let events = drain(rx);
        assert!(events.iter().any(|event| matches!(event, EventPayload::Error(error) if error.inner.kind == "deep_analyze_failed")));
        assert!(events.iter().any(|event| matches!(event, EventPayload::DeepAnalyzeComplete(done) if done.inner.failed == 1 && done.inner.processed == 0)));
    }
}
