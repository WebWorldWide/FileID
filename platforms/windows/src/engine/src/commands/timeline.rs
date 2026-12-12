//! Portable timeline worker (the Linux/Windows counterpart of macOS `TimelineAnalysis`): decodes with the vetted FFmpeg
//! runtime, captions sampled frames and moment windows with the resident VLM, persists evidence, coverage and draft
//! chapters. Unexamined footage stays explicitly incomplete; nothing here claims an event did not happen.

use super::{timeline_media, video_export};
use crate::ipc::sink::Sink;
use crate::ipc::{CatalogChapter, CatalogRequest, CatalogResponse, EventPayload, IpcEvent, Wrap};
use crate::models::resident_service::{ResidentLease, ResidentService};
use crate::pipeline::timeline_analysis as analysis;
use crate::pipeline::video_scene_selection as scene_selection;
use crate::util::error::{bail, format_err, Context, Error, Result};
use crate::util::sync::Mutex;
use fileid_sqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub(crate) const JOB_KIND: &str = "timelineSample";
const INTERVAL_SECONDS: f64 = 10.0;
const SIGNAL_CHUNK_SECONDS: f64 = 60.0;
const FRAME_SIDE: u32 = 768;
const CAPTION_TOKENS: u32 = 80;
const MOMENT_TOKENS: u32 = 400;
const MAX_FILES: usize = 1_000;
const VLM_PREFERENCE: [&str; 5] = [
    "qwen3_vl_4b",
    "qwen3_vl_8b",
    "qwen2_5_vl_7b",
    "gemma_3_4b",
    "mistral_small_3_2",
];

#[derive(Debug, Clone, PartialEq)]
struct Recipe {
    model_kind: String,
    model_version: String,
    interval_seconds: f64,
    timeline_mode: Option<String>,
}

fileid_json::object!(Recipe {
    model_kind: "modelKind",
    model_version: "modelVersion",
    interval_seconds: "intervalSeconds",
    timeline_mode: "timelineMode" [opt],
});

#[derive(Debug)]
struct Interrupted;
impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Timeline job interrupted")
    }
}
impl std::error::Error for Interrupted {}

/// Tests substitute a scripted model to exercise the worker.
pub(crate) trait FrameModel: Sync {
    fn caption(
        &self,
        image: &Path,
        prompt: &str,
        tokens: u32,
        cancel: Arc<AtomicBool>,
    ) -> impl Future<Output = Result<String>> + Send;
    fn sequence(
        &self,
        images: &[&Path],
        prompt: &str,
        tokens: u32,
        cancel: Arc<AtomicBool>,
    ) -> impl Future<Output = Result<String>> + Send;
    /// `sequence` plus the frames' times, which the MLX path needs to label frames itself.
    fn moment(
        &self,
        images: &[&Path],
        _times: &[f64],
        prompt: &str,
        tokens: u32,
        cancel: Arc<AtomicBool>,
    ) -> impl Future<Output = Result<String>> + Send {
        self.sequence(images, prompt, tokens, cancel)
    }
}

/// MLX scene captions and moment sequences, which build their own prompts.
#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
pub(crate) struct MlxFrames(fileid_rt::sync::Mutex<crate::apple::vlm::MlxLease>);

#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
impl FrameModel for MlxFrames {
    fn caption(&self, image: &Path, _prompt: &str, _tokens: u32, cancel: Arc<AtomicBool>) -> impl Future<Output = Result<String>> + Send {
        let request = crate::apple::vlm::AnalyzeRequest {
            path: image.to_path_buf(),
            media_kind: "video".into(),
            scene_caption: true,
            ..Default::default()
        };
        async move {
            let reply = self.0.lock().await.analyze(&request, &cancel, |_| {}).await?;
            if reply.description_failed() {
                bail!(reply.description)
            }
            Ok(reply.description)
        }
    }
    fn sequence(&self, images: &[&Path], _prompt: &str, _tokens: u32, _cancel: Arc<AtomicBool>) -> impl Future<Output = Result<String>> + Send {
        let count = images.len();
        async move { bail!("MLX sequences need frame times ({count} frames)") }
    }
    fn moment(&self, images: &[&Path], times: &[f64], _prompt: &str, _tokens: u32, cancel: Arc<AtomicBool>) -> impl Future<Output = Result<String>> + Send {
        let frames: Vec<PathBuf> = images.iter().map(|path| path.to_path_buf()).collect();
        let times = times.to_vec();
        async move {
            let reply = self.0.lock().await.sequence(&frames, &times, None, &cancel).await?;
            if reply.starts_with("Inference failed") || reply == "Model not loaded." {
                bail!(reply)
            }
            Ok(reply)
        }
    }
}

impl FrameModel for ResidentLease {
    fn caption(
        &self,
        image: &Path,
        prompt: &str,
        tokens: u32,
        cancel: Arc<AtomicBool>,
    ) -> impl Future<Output = Result<String>> + Send {
        self.complete_with_cancel(image, prompt, tokens, cancel)
    }
    fn sequence(
        &self,
        images: &[&Path],
        prompt: &str,
        tokens: u32,
        cancel: Arc<AtomicBool>,
    ) -> impl Future<Output = Result<String>> + Send {
        self.complete_sequence_with_cancel(images, prompt, tokens, cancel)
    }
}

fn source_changed() -> Error {
    format_err!("The source changed during analysis. Rescan it before continuing.")
}

fn unreadable() -> Error {
    format_err!("A video frame could not be read or analyzed. Partial coverage remains explicitly incomplete.")
}

#[derive(Default)]
struct Worker {
    scheduled: Mutex<HashSet<String>>,
    running: Mutex<Option<(String, Arc<AtomicBool>)>>,
    gate: fileid_rt::sync::Mutex<()>,
}

fn worker() -> &'static Worker {
    static WORKER: OnceLock<Worker> = OnceLock::new();
    WORKER.get_or_init(Worker::default)
}

fn now() -> f64 {
    crate::util::civil_time::Timestamp::now().unix_millis() as f64 / 1000.0
}

/// Scoped by the state root so an engine opening another catalog (the app's engine beside a CLI run, or two test
/// engines) sweeps only its own frames at start, never a running job's.
fn frames_root() -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    crate::paths::root().ok().hash(&mut hasher);
    std::env::temp_dir().join("fileid-timeline-frames").join(format!("{:016x}", hasher.finish()))
}

pub(crate) fn installed_model() -> Option<&'static str> {
    VLM_PREFERENCE
        .into_iter()
        .find(|kind| crate::models::resident_model::installed(kind))
        .or_else(|| {
            if crate::models::resident_model::MLX {
                return ["qwen3_vl_2b", "qwen3_5_2b", "gemma_3_12b", "paligemma_3b"]
                    .into_iter()
                    .find(|kind| crate::models::resident_model::installed(kind));
            }
            let mut installed: Vec<&'static crate::models::catalog::CatalogEntry> = crate::models::catalog::entries()
                .iter()
                .filter(|e| {
                    crate::models::catalog::runnable_vision(&e.id).is_some()
                        && crate::models::vlm::find_weights(&e.id).is_some()
                })
                .collect();
            crate::util::sort::sort_by(&mut installed, |a, b| a.estimated_resident_gb.total_cmp(&b.estimated_resident_gb));
            installed.first().map(|e| e.id.as_str())
        })
}

const SPEECH_PREFERENCE: [&str; 2] = ["qwen3_asr_0_6b_gguf_q8_0", "qwen3_asr_1_7b_gguf_q8_0"];

pub(crate) fn installed_speech_model() -> Option<&'static str> {
    let installed = |id: &str| {
        crate::models::catalog::runnable_speech(id).is_some() && crate::models::vlm::find_weights(id).is_some()
    };
    SPEECH_PREFERENCE.into_iter().find(|id| installed(id)).or_else(|| {
        crate::models::catalog::entries()
            .iter()
            .find(|e| installed(&e.id))
            .map(|e| e.id.as_str())
    })
}

pub fn recover(conn: &Connection) -> Result<()> {
    let _ = std::fs::remove_dir_all(frames_root());
    conn.execute(
        "UPDATE catalog_jobs SET state='paused',error='Interrupted. Resume to continue from the last completed file.',updated_at=?1 WHERE kind=?2 AND state IN ('running','queued')",
        params![now(), JOB_KIND],
    )?;
    Ok(())
}

/// The Mac-hosted engine runs a scene-pool timeline (one caption per CLIP scene, versioned with the pinned model
/// revision); other builds sample a frame every interval.
const SCENE_PREFIX: &str = analysis::SCENE_VERSION_PREFIX;

fn frame_model_version(model: &str) -> String {
    if timeline_media::FRAME_POOL {
        let revision = crate::models::manifest::manifest()
            .vlm_repos
            .iter()
            .find(|repo| repo.kind == model && repo.platforms.iter().any(|platform| platform == "macos"))
            .map_or("unversioned", |repo| repo.revision.as_str());
        return format!("{SCENE_PREFIX}{model}@{revision}");
    }
    format!("timeline-frame-v2/{model}@portable")
}

#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
const NO_VISUAL_MODEL: &str =
    "Pick and load an AI model in Describe Files first. FileID won't download one by itself.";
#[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
const NO_VISUAL_MODEL: &str =
    "Install an AI model in Describe Files first. FileID won't download one by itself.";
pub(crate) fn enqueue(
    conn: &mut Connection,
    request: &CatalogRequest,
    model: Option<&str>,
    ffmpeg: bool,
) -> Result<(String, CatalogResponse)> {
    let ids = request.file_ids.as_deref().unwrap_or_default();
    if request.request_id.is_empty()
        || request.request_id.chars().count() > 200
        || ids.is_empty()
        || ids.len() > MAX_FILES
    {
        bail!("Invalid catalog request")
    }
    let mode = request.timeline_mode.as_deref();
    if mode.is_some_and(|mode| !["sampled", "moments"].contains(&mode)) {
        bail!("Invalid timeline analysis mode")
    }
    if !ffmpeg {
        bail!("Timeline analysis cannot decode video here. {}", super::media_native::frame_support().reason)
    }
    let Some(model) = model else {
        bail!(NO_VISUAL_MODEL)
    };
    let mut unique = ids.to_vec();
    unique.sort_unstable();
    unique.dedup();
    let tx = conn.transaction()?;
    for id in &unique {
        let kind: Option<String> = tx
            .query_row("SELECT kind FROM files WHERE id=?1", [id], |r| r.get(0))
            .optional()?;
        if kind.as_deref() != Some("video") {
            bail!("Timeline analysis accepts catalogued videos only")
        }
    }
    let job_id = crate::util::uuid::Uuid::new_v4().to_string();
    let recipe = Recipe {
        model_kind: model.to_owned(),
        model_version: frame_model_version(model),
        interval_seconds: INTERVAL_SECONDS,
        timeline_mode: mode.map(str::to_owned),
    };
    let stamp = now();
    tx.execute(
        "INSERT INTO catalog_jobs(id,kind,file_ids_json,recipe_json,state,created_at,updated_at) VALUES(?1,?2,?3,?4,'queued',?5,?5)",
        params![job_id, JOB_KIND, fileid_json::to_string(&unique)?, fileid_json::to_string(&recipe)?, stamp],
    )?;
    tx.commit()?;
    let speech = match installed_speech_model() {
        Some(_) => " What people say is added too, on this computer.",
        None => " To make what people say searchable, install a speech model.",
    };
    let message = if cfg!(all(target_os = "macos", feature = "apple-adapters")) {
        if mode == Some("moments") {
            "FileID will look through these videos for the moments that matter, using the picture and any speech. Check each suggestion: quick actions can be missed.".to_owned()
        } else {
            "FileID will look at one moment in every ten seconds of these videos, plus the start. Very quick events can be missed. If speech recognition is on, what people say is added too.".to_owned()
        }
    } else if mode == Some("moments") {
        format!("FileID will look through these videos for the moments that matter. Check each suggestion: quick actions can be missed.{speech}")
    } else {
        format!("FileID will look at one moment in every ten seconds of these videos, plus the start. Very quick events can be missed.{speech}")
    };
    let mut response = super::catalog::response(&request.request_id, "ok", Some(message));
    response.jobs = super::catalog::jobs(conn)?;
    Ok((job_id, response))
}

pub(crate) fn interrupt(job_id: &str) {
    if let Some((id, cancel)) = worker().running.lock().as_ref()
        && id == job_id {
            cancel.store(true, Ordering::Release);
        }
}

pub(crate) fn schedule(job_id: String, sink: Sink, database: Arc<Mutex<Connection>>) {
    if !worker().scheduled.lock().insert(job_id.clone()) {
        return;
    }
    fileid_rt::spawn(async move {
        let _turn = worker().gate.lock().await;
        let requeue = run(&job_id, &sink, &database).await;
        worker().scheduled.lock().remove(&job_id);
        if requeue {
            schedule(job_id, sink, database);
        }
    });
}

async fn publish(job_id: &str, sink: &Sink, database: &Arc<Mutex<Connection>>) {
    publish_with_note(job_id, sink, database, None).await;
}

async fn publish_with_note(job_id: &str, sink: &Sink, database: &Arc<Mutex<Connection>>, note: Option<String>) {
    let jobs = with_db(database, |conn| super::catalog::jobs(conn)).await;
    if let Ok(jobs) = jobs {
        let mut response = super::catalog::response(job_id, "ok", note);
        response.jobs = jobs;
        sink.send(IpcEvent::now(EventPayload::CatalogResponse(Wrap::new(response))))
            .await;
    }
}

struct Job {
    ids: Vec<i64>,
    recipe: Recipe,
    index: usize,
}

impl Job {
    fn model_candidates(&self) -> Vec<String> {
        let mut candidates = vec![self.recipe.model_kind.clone()];
        candidates.extend(crate::models::resident_model::smaller_installed(&self.recipe.model_kind));
        candidates
    }
}

#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
fn model_label(kind: &str) -> String {
    super::deep_analyze_mlx::display_name(kind)
}

#[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
fn model_label(kind: &str) -> String {
    kind.to_owned()
}

/// A model refused for memory gives way to a smaller installed one; the job keeps the model that actually ran so
/// evidence is versioned by it and a resume stays on it. Returns the sentence that says so.
fn adopt_smaller_model(conn: &Connection, id: &str, recipe: &mut Recipe, used: &str) -> Result<String> {
    let requested = std::mem::replace(&mut recipe.model_kind, used.to_owned());
    recipe.model_version = frame_model_version(used);
    conn.execute(
        "UPDATE catalog_jobs SET recipe_json=?1,updated_at=?2 WHERE id=?3",
        params![fileid_json::to_string(recipe)?, now(), id],
    )?;
    Ok(format!(
        "Not enough memory is free for {}, so FileID is looking for moments with {} instead.",
        model_label(&requested),
        model_label(used)
    ))
}

async fn use_loaded_model_if_smaller(id: &str, sink: &Sink, database: &Arc<Mutex<Connection>>, job: &mut Job, candidates: &[String], loaded: usize) -> Result<()> {
    if loaded == 0 {
        return Ok(());
    }
    let used = candidates[loaded].clone();
    let (owned, mut recipe) = (id.to_owned(), job.recipe.clone());
    let (note, recipe) = with_db(database, move |conn| {
        let note = adopt_smaller_model(conn, &owned, &mut recipe, &used)?;
        Ok((note, recipe))
    })
    .await?;
    job.recipe = recipe;
    fileid_log::warn!(%note, "timeline model refused for memory; running a smaller installed one");
    publish_with_note(id, sink, database, Some(note)).await;
    Ok(())
}

fn start(conn: &Connection, id: &str) -> Result<Option<Job>> {
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT file_ids_json,recipe_json,checkpoint_json FROM catalog_jobs WHERE id=?1 AND state='queued' AND kind=?2",
            params![id, JOB_KIND],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default())),
        )
        .optional()?;
    let Some((ids, recipe, checkpoint)) = row else {
        return Ok(None);
    };
    conn.execute(
        "UPDATE catalog_jobs SET state='running',error=NULL,updated_at=?1 WHERE id=?2",
        params![now(), id],
    )?;
    let recipe: Recipe = fileid_json::from_str(&recipe)?;
    if recipe
        .timeline_mode
        .as_deref()
        .is_some_and(|mode| !["sampled", "moments"].contains(&mode))
    {
        bail!("Invalid timeline analysis mode")
    }
    Ok(Some(Job {
        ids: fileid_json::from_str(&ids)?,
        recipe,
        index: checkpoint.parse().unwrap_or(0),
    }))
}

/// True when the job was re-queued (resumed) while finishing and must run again.
async fn run(id: &str, sink: &Sink, database: &Arc<Mutex<Connection>>) -> bool {
    let cancel = Arc::new(AtomicBool::new(false));
    *worker().running.lock() = Some((id.to_owned(), cancel.clone()));
    let frames = frames_root().join(id);
    let mut skipped_videos = 0usize;
    let mut speech_note = None;
    let outcome = async {
        let owned = id.to_owned();
        let Some(mut job) = with_db(database, move |conn| start(conn, &owned)).await? else {
            return Ok(());
        };
        publish(id, sink, database).await;
        #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
        if crate::apple::vlm::model_spec(&job.recipe.model_kind).is_ok() {
            // Speech on the Mac is Apple Speech, not the GGUF ASR model: visual pass then speech pass, with
            // the lease released before speech so other model users can run.
            let apple_speech = apple_speech::enabled();
            let visual_share = if apple_speech { 0.8 } else { 1.0 };
            let candidates = job.model_candidates();
            let (loaded, lease) = crate::models::resident_model::load_until_one_fits(
                &candidates,
                |kind| {
                    let cancel = cancel.clone();
                    async move { crate::apple::vlm::Resident::shared().acquire(&kind, &cancel, |_| {}).await }
                },
                |refused, next| async move { fileid_log::warn!(%refused, %next, "timeline model refused for memory; trying a smaller installed one") },
            )
            .await;
            let lease = lease?;
            use_loaded_model_if_smaller(id, sink, database, &mut job, &candidates, loaded).await?;
            let model = MlxFrames(fileid_rt::sync::Mutex::new(lease));
            skipped_videos = process(id, &job, &model, &frames, &cancel, sink, database, visual_share).await?;
            drop(model);
            if apple_speech {
                speech_note = apple_speech::transcribe(id, &job, &cancel, sink, database, visual_share).await?;
            }
            return Ok(());
        }
        let speech = installed_speech_model();
        let apple_speech = apple_speech::enabled();
        let visual_share = if speech.is_some() || apple_speech { 0.8 } else { 1.0 };
        let candidates = job.model_candidates();
        let (loaded, lease) = crate::models::resident_model::load_until_one_fits(
            &candidates,
            |kind| {
                let cancel = cancel.clone();
                async move { ResidentService::shared().acquire(&kind, cancel).await }
            },
            |refused, next| async move { fileid_log::warn!(%refused, %next, "timeline model refused for memory; trying a smaller installed one") },
        )
        .await;
        let lease = lease?;
        use_loaded_model_if_smaller(id, sink, database, &mut job, &candidates, loaded).await?;
        let result = process(id, &job, &lease, &frames, &cancel, sink, database, visual_share).await;
        let cleanup = lease.finish(result.is_ok()).await;
        skipped_videos = result?;
        cleanup?;
        if apple_speech {
            speech_note = apple_speech::transcribe(id, &job, &cancel, sink, database, visual_share).await?;
            return Ok(());
        }
        // Speech loads only after the visual model is released, so the two are never resident together.
        if let Some(speech) = speech {
            let lease = ResidentService::shared().acquire(speech, cancel.clone()).await?;
            let result = transcribe(id, &job, speech, &lease, &frames, &cancel, sink, database, visual_share).await;
            let cleanup = lease.finish(result.is_ok()).await;
            result.and(cleanup)?;
        }
        Ok::<(), Error>(())
    }
    .await;
    let _ = std::fs::remove_dir_all(&frames);
    *worker().running.lock() = None;
    let terminal = match outcome {
        Ok(()) => Some(None),
        Err(error) if error.is::<Interrupted>() || cancel.load(Ordering::Acquire) => None,
        Err(error) => Some(Some(crate::util::user_message::job_failure_text(&error))),
    };
    let owned = id.to_owned();
    let _ = with_db(database, move |conn| {
        match terminal {
            Some(None) => {
                conn.execute(
                    "UPDATE catalog_jobs SET state='completed',progress=1,error=?1,updated_at=?2 WHERE id=?3 AND state='running'",
                    params![speech_note, now(), owned],
                )?;
            }
            Some(Some(error)) => {
                conn.execute(
                    "UPDATE catalog_jobs SET state='failed',error=?1,updated_at=?2 WHERE id=?3 AND state='running'",
                    params![error, now(), owned],
                )?;
            }
            None => {}
        }
        Ok(())
    })
    .await;
    let skipped_note = (skipped_videos > 0).then(|| {
        let plural = if skipped_videos == 1 { "video" } else { "videos" };
        format!("{skipped_videos} {plural} couldn’t be read, so they stay incomplete. The rest were analysed.")
    });
    let note = match (skipped_note, speech_note) {
        (Some(skipped), Some(speech)) => Some(format!("{skipped} {speech}")),
        (skipped, speech) => skipped.or_else(|| speech.map(str::to_owned)),
    };
    publish_with_note(id, sink, database, note).await;
    let owned = id.to_owned();
    with_db(database, move |conn| {
        Ok(conn.query_row("SELECT state FROM catalog_jobs WHERE id=?1", [owned], |r| r.get::<_, String>(0))?)
    })
    .await
    .is_ok_and(|state| state == "queued")
}

async fn running_source(database: &Arc<Mutex<Connection>>, id: &str, file_id: i64) -> Result<Source> {
    let id = id.to_owned();
    with_db(database, move |conn| {
        require_running(conn, &id)?;
        let source = Source::load(conn, file_id)?;
        source.verify(conn, file_id)?;
        Ok(source)
    })
    .await
}

fn while_running<T: Send + 'static, F: FnOnce(&mut Connection) -> Result<T> + Send + 'static>(
    database: &Arc<Mutex<Connection>>,
    id: &str,
    query: F,
) -> impl Future<Output = Result<T>> + Send + use<T, F> {
    while_running_boxed(database.clone(), id.to_owned(), Box::new(query))
}

fn while_running_boxed<T: Send + 'static>(
    database: Arc<Mutex<Connection>>,
    id: String,
    query: Box<dyn FnOnce(&mut Connection) -> Result<T> + Send>,
) -> impl Future<Output = Result<T>> + Send {
    with_db_boxed(database, Box::new(move |conn| {
        require_running(conn, &id)?;
        query(conn)
    }))
}

fn require_running(conn: &Connection, id: &str) -> Result<()> {
    let state: Option<String> = conn
        .query_row("SELECT state FROM catalog_jobs WHERE id=?1", [id], |r| r.get(0))
        .optional()?;
    if state.as_deref() != Some("running") {
        return Err(Interrupted.into());
    }
    Ok(())
}

pub(crate) fn revision(conn: &Connection, file_id: i64) -> Result<String> {
    let (size, modified): (i64, Option<f64>) =
        conn.query_row("SELECT size_bytes,modified_at FROM files WHERE id=?1", [file_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    Ok(format!(
        "{}:{}",
        size,
        modified
            .map(|m| m.to_bits().to_string())
            .unwrap_or_else(|| "unknown".into())
    ))
}

fn on_disk_matches(path: &Path, size: i64, modified: Option<f64>) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    let disk = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64());
    metadata.len() as i64 == size && matches!((modified, disk), (Some(a), Some(b)) if (a - b).abs() < 0.000_001)
}

#[derive(Clone)]
struct Source {
    path: PathBuf,
    size: i64,
    modified: Option<f64>,
    revision: String,
}

impl Source {
    fn load(conn: &Connection, file_id: i64) -> Result<Self> {
        let (path, size, modified): (String, i64, Option<f64>) = conn
            .query_row(
                "SELECT path_text,size_bytes,modified_at FROM files WHERE id=?1",
                [file_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .context("The video is no longer in the catalog")?;
        Ok(Self {
            path: PathBuf::from(path),
            size,
            modified,
            revision: revision(conn, file_id)?,
        })
    }

    fn verify(&self, conn: &Connection, file_id: i64) -> Result<()> {
        if !on_disk_matches(&self.path, self.size, self.modified) || revision(conn, file_id)? != self.revision {
            return Err(source_changed());
        }
        Ok(())
    }
}

/// A scan flush or face clustering can hold the writer for seconds; locking it on an async worker would park a runtime
/// thread, and enough of those stall every command.
pub(crate) fn with_db<T: Send + 'static, F: FnOnce(&mut Connection) -> Result<T> + Send + 'static>(
    database: &Arc<Mutex<Connection>>,
    work: F,
) -> impl Future<Output = Result<T>> + Send + use<T, F> {
    with_db_boxed(database.clone(), Box::new(work))
}

fn with_db_boxed<T: Send + 'static>(
    database: Arc<Mutex<Connection>>,
    work: Box<dyn FnOnce(&mut Connection) -> Result<T> + Send>,
) -> impl Future<Output = Result<T>> + Send {
    blocking_boxed(Box::new(move || work(&mut database.lock())))
}

fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> impl Future<Output = Result<T>> + Send {
    blocking_boxed(Box::new(work))
}

pub(crate) async fn blocking_boxed<T: Send + 'static>(
    work: Box<dyn FnOnce() -> Result<T> + Send>,
) -> Result<T> {
    fileid_rt::task::spawn_blocking(work)
        .await
        .map_err(|error| format_err!(error))?
}

fn interrupted_or(cancel: &AtomicBool, error: Error) -> Error {
    if cancel.load(Ordering::Acquire) {
        Interrupted.into()
    } else {
        error
    }
}

fn upsert_coverage(
    conn: &Connection,
    id: &str,
    file_id: i64,
    start: f64,
    end: f64,
    status: &str,
    revision: &str,
    model: &str,
) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO catalog_coverage(id,file_id,start_seconds,end_seconds,status,source_revision,model_version) VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![id, file_id, start, end, status, revision, model],
    )?;
    Ok(())
}

pub(crate) fn upsert_chapter(conn: &Connection, chapter: &CatalogChapter) -> Result<()> {
    conn.execute(
        "INSERT INTO catalog_chapters(id,file_id,start_seconds,end_seconds,title,summary,source_revision,model_version,confidence,user_edited,stale) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) \
         ON CONFLICT(id) DO UPDATE SET start_seconds=excluded.start_seconds,end_seconds=excluded.end_seconds,title=excluded.title,summary=excluded.summary,source_revision=excluded.source_revision,model_version=excluded.model_version,confidence=excluded.confidence,user_edited=excluded.user_edited,stale=excluded.stale",
        params![
            chapter.id, chapter.file_id, chapter.start_seconds, chapter.end_seconds, chapter.title.chars().take(200).collect::<String>(),
            chapter.summary.chars().take(4_000).collect::<String>(), chapter.source_revision, chapter.model_version, chapter.confidence,
            chapter.user_edited, chapter.stale
        ],
    )?;
    Ok(())
}

fn user_edited(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn
        .query_row("SELECT user_edited FROM catalog_chapters WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .optional()?
        .unwrap_or(false))
}

fn set_progress(conn: &Connection, id: &str, progress: f64) -> Result<()> {
    conn.execute(
        "UPDATE catalog_jobs SET progress=MAX(progress,?1),updated_at=?2 WHERE id=?3 AND state='running'",
        params![progress.clamp(0.0, 1.0), now(), id],
    )?;
    Ok(())
}

#[cfg(test)]
fn write_jpeg(path: &Path, rgb: Vec<u8>, width: u32, height: u32) -> Result<()> {
    let image = fileid_image::Image::from_raw(width, height, fileid_image::Layout::Rgb, rgb)
        .context("Invalid decoded frame")?;
    image.save_with_format(path, fileid_image::Format::Jpeg)?;
    Ok(())
}

async fn decode_jpeg(
    source: &Path,
    seconds: f64,
    size: (u32, u32),
    output: PathBuf,
    cancel: &Arc<AtomicBool>,
) -> Result<PathBuf> {
    let (source, flag) = (source.to_owned(), cancel.clone());
    blocking(move || {
        timeline_media::frame_jpeg(&source, seconds, size, &output, &flag)?;
        Ok(output)
    })
    .await
    .map_err(|error| interrupted_or(cancel, error))
}

/// A caption the model could not produce, as opposed to a video that could not be read.
#[derive(Debug)]
struct ModelFailed;
impl std::fmt::Display for ModelFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The description model could not caption a frame")
    }
}
impl std::error::Error for ModelFailed {}

/// Consecutive videos that fail on the model before the job stops instead of grinding through the rest.
const MODEL_FAILURE_LIMIT: usize = 3;

fn model_stopped(error: &Error) -> Error {
    fileid_log::warn!(error = %format!("{error:#}"), "timeline stopped: the description model kept failing");
    format_err!("The description model failed on {MODEL_FAILURE_LIMIT} videos in a row, so the job stopped. Check the model in Deep Analyze, then resume.")
}

fn model_keeps_failing(streak: &mut usize, error: &Error) -> bool {
    *streak = if error.is::<ModelFailed>() { *streak + 1 } else { 0 };
    *streak >= MODEL_FAILURE_LIMIT
}

/// An empty caption is a valid answer only for a dark or flat frame, where there is nothing to describe: the result is then an empty string and the scene gets no passage. On any other frame it means the model failed.
async fn caption_frame<M: FrameModel>(model: &M, frame: &Path, prompt: &str, cancel: &Arc<AtomicBool>) -> Result<String> {
    let caption = model.caption(frame, prompt, CAPTION_TOKENS, cancel.clone()).await;
    let caption = caption.map_err(|error| interrupted_or(cancel, error.context(unreadable()).context(ModelFailed)))?;
    let caption = caption.trim();
    if caption.is_empty() && !frame_is_blank(frame) {
        return Err(unreadable().context(ModelFailed));
    }
    Ok(caption.to_owned())
}

/// Mean brightness at or below this (of 255) is a black frame; a spread below `BLANK_SPREAD` is a flat one.
const BLANK_MEAN: f64 = 16.0;
const BLANK_SPREAD: f64 = 6.0;

fn frame_is_blank(frame: &Path) -> bool {
    let Ok(image) = fileid_image::open(frame, &fileid_image::Limits::default()) else {
        return false;
    };
    let luma = image.into_layout(fileid_image::Layout::Gray);
    let count = f64::from(luma.width()) * f64::from(luma.height());
    if count == 0.0 {
        return false;
    }
    let data = luma.data();
    let mean = data.iter().map(|&p| f64::from(p)).sum::<f64>() / count;
    let variance = data.iter().map(|&p| (f64::from(p) - mean).powi(2)).sum::<f64>() / count;
    mean <= BLANK_MEAN || variance.sqrt() < BLANK_SPREAD
}

enum Failure {
    Stop(Error),
    Interrupted(Error),
    Skip(Error),
}

/// What the job does with a video's failure: interruptions pass through, a streak of model failures stops the job, anything else skips the video.
fn judge_failure(error: Error, cancelled: bool, streak: &mut usize) -> Failure {
    if error.is::<Interrupted>() || cancelled {
        return Failure::Interrupted(error);
    }
    if model_keeps_failing(streak, &error) {
        return Failure::Stop(model_stopped(&error));
    }
    Failure::Skip(error)
}

#[allow(clippy::too_many_arguments)]
async fn process<M: FrameModel>(
    id: &str,
    job: &Job,
    model: &M,
    frames: &Path,
    cancel: &Arc<AtomicBool>,
    sink: &Sink,
    database: &Arc<Mutex<Connection>>,
    share: f64,
) -> Result<usize> {
    std::fs::create_dir_all(frames)?;
    let total = job.ids.len().max(1);
    let mut next_pool: Option<(i64, PoolTask)> = None;
    let (mut attempted, mut skipped, mut last_error, mut model_failures) = (0usize, 0usize, None, 0usize);
    for (index, &file_id) in job.ids.iter().enumerate().skip(job.index) {
        attempted += 1;
        match process_video(id, job, model, frames, cancel, sink, database, share, (index, file_id, total), &mut next_pool).await {
            Ok(()) => model_failures = 0,
            Err(error) => {
                let error = match judge_failure(error, cancel.load(Ordering::Acquire), &mut model_failures) {
                    Failure::Interrupted(error) | Failure::Stop(error) => return Err(error),
                    Failure::Skip(error) => error,
                };
                fileid_log::warn!(file_id, error = %format!("{error:#}"), "timeline skipped a video it could not analyse");
                let _ = std::fs::remove_dir_all(frames.join(format!("pool-{file_id}")));
                skipped += 1;
                last_error = Some(error);
                let job_id = id.to_owned();
                while_running(database, id, move |conn| {
                    conn.execute(
                        "UPDATE catalog_jobs SET checkpoint_json=?1,progress=?2,updated_at=?3 WHERE id=?4 AND state='running'",
                        params![(index + 1).to_string(), share * (index + 1) as f64 / total as f64, now(), job_id],
                    )?;
                    Ok(())
                })
                .await?;
                publish(id, sink, database).await;
            }
        }
    }
    match last_error {
        Some(error) if skipped == attempted => Err(error),
        _ => Ok(skipped),
    }
}

#[allow(clippy::too_many_arguments)]
async fn process_video<M: FrameModel>(
    id: &str,
    job: &Job,
    model: &M,
    frames: &Path,
    cancel: &Arc<AtomicBool>,
    sink: &Sink,
    database: &Arc<Mutex<Connection>>,
    share: f64,
    (index, file_id, total): (usize, i64, usize),
    next_pool: &mut Option<(i64, PoolTask)>,
) -> Result<()> {
    let source = running_source(database, id, file_id).await?;
    let probe = {
        let (path, flag) = (source.path.clone(), cancel.clone());
        blocking(move || timeline_media::probe(&path, &flag))
            .await
            .map_err(|error| interrupted_or(cancel, error))?
    };
    let duration = probe.duration;
    let version = job.recipe.model_version.as_str();
    {
        let (coverage, revision, model_version) = (format!("{id}-{file_id}-coverage"), source.revision.clone(), version.to_owned());
        with_db(database, move |conn| {
            upsert_coverage(conn, &coverage, file_id, 0.0, duration, "incomplete", &revision, &model_version)
        })
        .await?;
    }

    let pool_folder = frames.join(format!("pool-{file_id}"));
    let scan = if timeline_media::FRAME_POOL {
        let prefetched = match next_pool.take() {
            Some((next, task)) if next == file_id => Some(task),
            Some((_, stale)) => {
                drop(stale);
                None
            }
            None => None,
        };
        let scan = pool_signals(id, file_id, &source, duration, &pool_folder, prefetched, cancel, database).await?;
        if let Some(&next) = job.ids.get(index + 1)
            && let Ok(next_source) = running_source(database, id, next).await
        {
            *next_pool = Some((next, spawn_pool(&next_source.path, &frames.join(format!("pool-{next}")), cancel)));
        }
        scan
    } else {
        scan_signals(id, file_id, &source, duration, cancel, database).await?
    };
    let signals = scan.signals;
    let size = video_export::fitted_size(probe.width, probe.height, FRAME_SIDE);
    let caption_prompt = crate::models::vlm::caption_prompt_with_faces(&[]);
    let scene_pool = scan.pool.clone().filter(|_| version.starts_with(SCENE_PREFIX));
    if let Some(pool) = &scene_pool {
        scene_captions(id, file_id, &source, duration, pool, version, model, &caption_prompt, cancel, database).await?;
    }
    let frame_times = if scene_pool.is_some() {
        Vec::new()
    } else {
        analysis::sample_times(duration, job.recipe.interval_seconds, &signals)
    };
    for seconds in frame_times {
        let evidence = format!(
            "frame:{file_id}:{}:{version}:{}",
            source.revision,
            analysis::millis(seconds)
        );
        let (lookup, revision) = (evidence.clone(), source.revision.clone());
        let exists: bool = while_running(database, id, move |conn| {
            Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM catalog_passages WHERE id=?1 AND source_revision=?2 AND stale=0)",
                params![lookup, revision],
                |r| r.get(0),
            )?)
        })
        .await?;
        if exists {
            continue;
        }
        let frame = decode_jpeg(
            &source.path,
            seconds.min((duration - 0.05).max(0.0)),
            size,
            frames.join(format!("{}.jpg", analysis::millis(seconds))),
            cancel,
        )
        .await?;
        let caption = model
            .caption(&frame, &caption_prompt, CAPTION_TOKENS, cancel.clone())
            .await;
        let _ = std::fs::remove_file(&frame);
        let caption = caption.map_err(|error| interrupted_or(cancel, error.context(unreadable())))?;
        let caption = caption.trim();
        if caption.is_empty() {
            return Err(unreadable());
        }
        let (caption, checked, model_version) = (caption.chars().take(4_000).collect::<String>(), source.clone(), version.to_owned());
        while_running(database, id, move |conn| {
            checked.verify(conn, file_id)?;
            conn.execute(
                "INSERT OR REPLACE INTO catalog_passages(id,file_id,start_seconds,end_seconds,text,source_revision,model_version,confidence) VALUES(?1,?2,?3,?3,?4,?5,?6,0)",
                params![evidence, file_id, seconds, caption, checked.revision, model_version],
            )?;
            upsert_coverage(
                conn,
                &evidence,
                file_id,
                seconds,
                duration.min(seconds + 0.001).max(seconds + 0.000_001),
                "sampled",
                &checked.revision,
                &model_version,
            )
        })
        .await?;
    }

    if job.recipe.timeline_mode.as_deref() == Some("moments") {
        let grid = match &scan.pool {
            Some(pool) => Some(pool.frames.iter().map(|(seconds, signature, _)| (*seconds, signature.clone())).collect()),
            None if scan.complete => activity_grid(&source, duration, scan.signatures, cancel).await?,
            None => None,
        };
        let moments = analyze_moments(
            id,
            file_id,
            &source,
            duration,
            (&signals, grid.as_deref()),
            size,
            version,
            (index, total, share),
            model,
            frames,
            cancel,
            sink,
            database,
            moment_decoder(scan.pool.clone()),
        )
        .await;
        let _ = std::fs::remove_dir_all(&pool_folder);
        moments?;
    }
    let _ = std::fs::remove_dir_all(&pool_folder);
    let (checked, model_version, job_id) = (source.clone(), version.to_owned(), id.to_owned());
    while_running(database, id, move |conn| {
        persist_chapter_suggestions(conn, file_id, &checked, &model_version, duration)?;
        conn.execute(
            "UPDATE catalog_jobs SET checkpoint_json=?1,progress=?2,updated_at=?3 WHERE id=?4 AND state='running'",
            params![
                (index + 1).to_string(),
                share * (index + 1) as f64 / total as f64,
                now(),
                job_id
            ],
        )?;
        Ok(())
    })
    .await?;
    publish(id, sink, database).await;
    Ok(())
}

struct TimingOnDrop<F: FnMut(u64)>(F, std::time::Instant);

impl<F: FnMut(u64)> Drop for TimingOnDrop<F> {
    fn drop(&mut self) {
        (self.0)(self.1.elapsed().as_millis() as u64);
    }
}

/// CLIP scenes over the frame pool, one caption of each scene's representative frame covering the scene.
#[allow(clippy::too_many_arguments)]
async fn scene_captions<M: FrameModel>(
    id: &str,
    file_id: i64,
    source: &Source,
    duration: f64,
    pool: &Arc<timeline_media::Pool>,
    version: &str,
    model: &M,
    prompt: &str,
    cancel: &Arc<AtomicBool>,
    database: &Arc<Mutex<Connection>>,
) -> Result<()> {
    let started = std::time::Instant::now();
    let frames = {
        let pool = pool.clone();
        blocking(move || Ok(timeline_media::scene_frames(&pool))).await?
    };
    let embed_ms = started.elapsed().as_millis() as u64;
    let scenes = crate::pipeline::video_scene_selection::scenes(&frames, duration);
    let (scene_count, frame_count) = (scenes.len(), frames.len());
    let _timing = TimingOnDrop(move |total: u64| {
        fileid_log::info!(file_id, frames = frame_count, scenes = scene_count, embed_ms, total_ms = total, "timeline_scene_timing");
    }, started);
    for scene in scenes {
        let evidence = format!("scene:{file_id}:{}:{version}:{}", source.revision, analysis::millis(scene.start));
        let (lookup, revision) = (evidence.clone(), source.revision.clone());
        let exists: bool = while_running(database, id, move |conn| {
            Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM catalog_passages WHERE id=?1 AND source_revision=?2 AND stale=0)",
                params![lookup, revision],
                |r| r.get(0),
            )?)
        })
        .await?;
        if exists {
            continue;
        }
        let frame = &pool.frames.get(scene.representative).context("Missing scene frame")?.2;
        let caption = caption_frame(model, frame, prompt, cancel).await?;
        if caption.is_empty() {
            continue;
        }
        let (caption, checked, model_version) = (caption.chars().take(4_000).collect::<String>(), source.clone(), version.to_owned());
        while_running(database, id, move |conn| {
            checked.verify(conn, file_id)?;
            conn.execute(
                "INSERT OR REPLACE INTO catalog_passages(id,file_id,start_seconds,end_seconds,text,source_revision,model_version,confidence) VALUES(?1,?2,?3,?4,?5,?6,?7,0)",
                params![evidence, file_id, scene.start, scene.end, caption, checked.revision, model_version],
            )?;
            upsert_coverage(conn, &evidence, file_id, scene.start, scene.end, "sampled", &checked.revision, &model_version)
        })
        .await?;
    }
    Ok(())
}

/// Decodes in the background for the job's next video so its hardware decode overlaps this video's captions.
struct PoolTask {
    handle: fileid_rt::task::JoinHandle<Result<timeline_media::Pool>>,
    stop: Arc<AtomicBool>,
}

impl PoolTask {
    async fn finish(mut self) -> Result<timeline_media::Pool> {
        (&mut self.handle).await.map_err(|error| format_err!(error)).and_then(|pool| pool)
    }
}

/// Dropping the task, on any exit from the job, stops the decode it started.
impl Drop for PoolTask {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn spawn_pool(source: &Path, folder: &Path, cancel: &Arc<AtomicBool>) -> PoolTask {
    let (path, directory) = (source.to_owned(), folder.to_owned());
    spawn_stoppable(cancel, move |stop| {
        let _ = std::fs::remove_dir_all(&directory);
        // The duration is only the worker's time limit. CLIP vectors are not computed here: they
        // would compete with this video's captions.
        timeline_media::pool(&path, 3_600.0, &directory, stop)
    })
}

/// The work sees one flag that is set by the job's cancel or by dropping the returned task.
fn spawn_stoppable(
    cancel: &Arc<AtomicBool>,
    work: impl FnOnce(&AtomicBool) -> Result<timeline_media::Pool> + Send + 'static,
) -> PoolTask {
    let stop = Arc::new(AtomicBool::new(false));
    let (flag, job_cancel) = (stop.clone(), cancel.clone());
    fileid_rt::spawn(async move {
        while !flag.load(Ordering::Acquire) {
            if job_cancel.load(Ordering::Acquire) {
                flag.store(true, Ordering::Release);
                break;
            }
            fileid_rt::time::sleep(Duration::from_millis(50)).await;
        }
    });
    let flag = stop.clone();
    let handle = fileid_rt::task::spawn_blocking(move || {
        let result = work(&flag);
        flag.store(true, Ordering::Release);
        result
    });
    PoolTask { handle, stop }
}

struct SignalScan {
    signals: Vec<analysis::Signal>,
    signatures: Vec<(f64, Vec<u8>)>,
    complete: bool,
    pool: Option<Arc<timeline_media::Pool>>,
}

/// Signal coverage keeps the chunked decoder's 60-second rows, all sampled by the one pass; if the pool fails, uniform
/// sampling still covers the file and the rows stay incomplete.
#[allow(clippy::too_many_arguments)]
async fn pool_signals(
    id: &str,
    file_id: i64,
    source: &Source,
    duration: f64,
    folder: &Path,
    prefetched: Option<PoolTask>,
    cancel: &Arc<AtomicBool>,
    database: &Arc<Mutex<Connection>>,
) -> Result<SignalScan> {
    let chunks = vec![(format!("visual-change:{file_id}:{}:signal-v1:0", source.revision), 0.0, duration)];
    let (pending, revision) = (chunks.clone(), source.revision.clone());
    while_running(database, id, move |conn| {
        for (coverage, start, end) in &pending {
            upsert_coverage(conn, coverage, file_id, *start, *end, "incomplete", &revision, analysis::SIGNAL_MODEL_VERSION)?;
        }
        Ok(())
    })
    .await?;
    let waited = std::time::Instant::now();
    let was_prefetched = prefetched.is_some();
    let decoded = match prefetched {
        Some(task) => task.finish().await,
        None => {
            let _ = std::fs::remove_dir_all(folder);
            let (path, directory, flag) = (source.path.clone(), folder.to_owned(), cancel.clone());
            blocking(move || timeline_media::pool(&path, duration, &directory, &flag)).await
        }
    };
    fileid_log::info!(file_id, prefetched = was_prefetched, wait_ms = waited.elapsed().as_millis() as u64, "timeline_pool_timing");
    let pool = match decoded {
        Ok(pool) => pool,
        Err(_) if cancel.load(Ordering::Acquire) => return Err(Interrupted.into()),
        Err(_) => return Ok(SignalScan { signals: Vec::new(), signatures: Vec::new(), complete: false, pool: None }),
    };
    let checked = source.clone();
    with_db(database, move |conn| {
        checked.verify(conn, file_id)?;
        for (coverage, start, end) in &chunks {
            upsert_coverage(conn, coverage, file_id, *start, *end, "sampled", &checked.revision, analysis::SIGNAL_MODEL_VERSION)?;
        }
        Ok(())
    })
    .await?;
    let signatures = timeline_media::whole_seconds(&pool);
    Ok(SignalScan { signals: analysis::signals_from_frames(&signatures, None), signatures, complete: true, pool: Some(Arc::new(pool)) })
}

async fn scan_signals(
    id: &str,
    file_id: i64,
    source: &Source,
    duration: f64,
    cancel: &Arc<AtomicBool>,
    database: &Arc<Mutex<Connection>>,
) -> Result<SignalScan> {
    let mut signals = Vec::new();
    let mut signatures = Vec::new();
    let mut complete = true;
    let mut previous: Option<Vec<u8>> = None;
    let mut start = 0.0;
    while start < duration {
        let end = duration.min(start + SIGNAL_CHUNK_SECONDS);
        let coverage = format!(
            "visual-change:{file_id}:{}:signal-v1:{}",
            source.revision,
            analysis::millis(start)
        );
        let (pending, revision) = (coverage.clone(), source.revision.clone());
        while_running(database, id, move |conn| {
            upsert_coverage(conn, &pending, file_id, start, end, "incomplete", &revision, analysis::SIGNAL_MODEL_VERSION)
        })
        .await?;
        let (path, flag) = (source.path.clone(), cancel.clone());
        let chunk = match blocking(move || video_export::signal_frames(&path, start, end, &flag)).await {
            Ok(chunk) => chunk,
            Err(_) if cancel.load(Ordering::Acquire) => return Err(Interrupted.into()),
            Err(_) => {
                // Uniform sampling still covers the file; the unscanned span stays recorded as incomplete signal coverage.
                complete = false;
                break;
            }
        };
        let checked = source.clone();
        with_db(database, move |conn| {
            checked.verify(conn, file_id)?;
            upsert_coverage(conn, &coverage, file_id, start, end, "sampled", &checked.revision, analysis::SIGNAL_MODEL_VERSION)
        })
        .await?;
        signals.extend(analysis::signals_from_frames(&chunk, previous.as_deref()));
        previous = chunk.last().map(|(_, pixels)| pixels.clone());
        signatures.extend(chunk);
        start = end;
    }
    Ok(SignalScan { signals, signatures, complete, pool: None })
}

/// The grid the Mac frame pool gives `VideoSceneSelection`: the 1 fps scan plus a second pass offset by half a second.
/// `None` when the offset pass fails.
async fn activity_grid(
    source: &Source,
    duration: f64,
    whole: Vec<(f64, Vec<u8>)>,
    cancel: &Arc<AtomicBool>,
) -> Result<Option<Vec<(f64, Vec<u8>)>>> {
    let mut offset = Vec::new();
    let mut start = 0.0;
    while start < duration {
        let end = duration.min(start + SIGNAL_CHUNK_SECONDS);
        let from = start + scene_selection::POOL_INTERVAL;
        if from < end {
            let (path, flag) = (source.path.clone(), cancel.clone());
            match blocking(move || video_export::signal_frames(&path, from, end, &flag)).await {
                Ok(chunk) => offset.extend(chunk),
                Err(_) if cancel.load(Ordering::Acquire) => return Err(Interrupted.into()),
                Err(_) => return Ok(None),
            }
        }
        start = end;
    }
    Ok(Some(merge_grid(whole, offset, duration)))
}

fn merge_grid(whole: Vec<(f64, Vec<u8>)>, offset: Vec<(f64, Vec<u8>)>, duration: f64) -> Vec<(f64, Vec<u8>)> {
    let mut grid: Vec<(f64, Vec<u8>)> =
        whole.into_iter().chain(offset).filter(|(seconds, _)| seconds.is_finite() && *seconds >= 0.0 && *seconds < duration).collect();
    crate::util::sort::sort_by(&mut grid, |a, b| a.0.total_cmp(&b.0));
    grid.dedup_by(|later, earlier| later.0 - earlier.0 < 0.1);
    grid
}

/// With a complete signature grid these are the macOS activity windows (motion only, at most `MAX_WINDOW_SECONDS`,
/// every grid frame); otherwise overlapping windows covering the whole file.
fn moment_plan(
    duration: f64,
    signals: &[analysis::Signal],
    grid: Option<&[(f64, Vec<u8>)]>,
) -> (Vec<analysis::Window>, Vec<(f64, f64)>) {
    let Some(grid) = grid.filter(|g| g.len() >= 2) else {
        return (analysis::windows(duration, signals), Vec::new());
    };
    let windows = scene_selection::activity_windows(&scene_selection::activity_frames(grid), duration);
    let still = scene_selection::still_spans(&windows, duration);
    let windows = windows
        .into_iter()
        .map(|w| analysis::Window { start: w.start, end: w.end, times: w.times })
        .collect();
    (windows, still)
}

#[allow(clippy::too_many_arguments)]
async fn analyze_moments<M: FrameModel>(
    id: &str,
    file_id: i64,
    source: &Source,
    duration: f64,
    (signals, grid): (&[analysis::Signal], Option<&[(f64, Vec<u8>)]>),
    size: (u32, u32),
    frame_version: &str,
    (file_index, total_files, share): (usize, usize, f64),
    model: &M,
    frames: &Path,
    cancel: &Arc<AtomicBool>,
    sink: &Sink,
    database: &Arc<Mutex<Connection>>,
    decoder: impl FrameDecoder,
) -> Result<()> {
    let (windows, still) = moment_plan(duration, signals, grid);
    if windows.is_empty() && still.is_empty() {
        return Err(unreadable());
    }
    if !still.is_empty() {
        let version = format!("timeline-moment-sequence-v1/{frame_version}");
        let checked = source.clone();
        while_running(database, id, move |conn| {
            checked.verify(conn, file_id)?;
            for (start, end) in still {
                let coverage = format!("moment-still:{file_id}:{}:{version}:{}", checked.revision, analysis::millis(start));
                upsert_coverage(conn, &coverage, file_id, start, end, "sampled", &checked.revision, &version)?;
            }
            Ok(())
        })
        .await?;
    }
    if windows.is_empty() {
        return Ok(());
    }
    let mut prefetched: Option<Prefetch> = None;
    let result = moment_windows(
        id,
        file_id,
        source,
        duration,
        &windows,
        size,
        frame_version,
        (file_index, total_files, share),
        model,
        frames,
        cancel,
        sink,
        database,
        decoder,
        &mut prefetched,
    )
    .await;
    if let Some(pending) = prefetched {
        pending.discard();
    }
    result
}

/// Frame extraction is CPU work while the model works on the previous window.
struct Prefetch {
    window: usize,
    stop: Arc<AtomicBool>,
    task: fileid_rt::task::JoinHandle<Result<Vec<PathBuf>>>,
}

impl Prefetch {
    fn spawn<D: FrameDecoder>(
        decoder: D,
        source: &Path,
        (window, plan): (usize, Vec<(f64, PathBuf)>),
        size: (u32, u32),
        cancel: &Arc<AtomicBool>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (source, cancel, flag) = (source.to_owned(), cancel.clone(), stop.clone());
        let task =
            fileid_rt::task::spawn_blocking(move || decode_window(&decoder, &source, &plan, size, &cancel, Some(&flag)));
        Self { window, stop, task }
    }

    fn discard(self) {
        self.stop.store(true, Ordering::Release);
        fileid_rt::spawn(async move {
            if let Ok(Ok(paths)) = self.task.await {
                remove_all(&paths);
            }
        });
    }
}

pub(crate) trait FrameDecoder: Fn(&Path, f64, (u32, u32), &Path, &AtomicBool) -> Result<()> + Clone + Send + Sync + 'static {}
impl<T: Fn(&Path, f64, (u32, u32), &Path, &AtomicBool) -> Result<()> + Clone + Send + Sync + 'static> FrameDecoder for T {}

fn decode_frame(source: &Path, seconds: f64, size: (u32, u32), output: &Path, cancel: &AtomicBool) -> Result<()> {
    timeline_media::frame_jpeg(source, seconds, size, output, cancel)
}

fn moment_decoder(pool: Option<Arc<timeline_media::Pool>>) -> impl FrameDecoder {
    move |source: &Path, seconds: f64, size: (u32, u32), output: &Path, cancel: &AtomicBool| -> Result<()> {
        let Some(pool) = &pool else { return decode_frame(source, seconds, size, output, cancel) };
        let frame = pool.nearest(seconds).context("The frame pool is empty")?;
        std::fs::copy(frame, output)?;
        Ok(())
    }
}

fn decode_window<D: FrameDecoder>(
    decoder: &D,
    source: &Path,
    plan: &[(f64, PathBuf)],
    size: (u32, u32),
    cancel: &AtomicBool,
    stop: Option<&AtomicBool>,
) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::with_capacity(plan.len());
    for (seconds, output) in plan {
        let decoded = if stop.is_some_and(|s| s.load(Ordering::Acquire)) {
            Err(format_err!("frame prefetch discarded"))
        } else {
            decoder(source, *seconds, size, output, cancel)
        };
        if let Err(error) = decoded {
            let _ = std::fs::remove_file(output);
            remove_all(&paths);
            return Err(error);
        }
        paths.push(output.clone());
    }
    Ok(paths)
}

fn window_plan(window: &analysis::Window, duration: f64, frames: &Path) -> Result<(Vec<f64>, Vec<(f64, PathBuf)>)> {
    // Requests past the last decodable frame resolve to that frame; the distinct-index pass collapses such repeats before inference.
    let times: Vec<f64> = window.times.iter().map(|t| t.min((duration - 0.05).max(0.0))).collect();
    let distinct = analysis::distinct_frame_indices(&times, window)?;
    let kept: Vec<f64> = distinct.iter().map(|&i| times[i]).collect();
    let plan = distinct
        .iter()
        .map(|&frame| {
            (times[frame], frames.join(format!("moment-{}-{frame}.jpg", analysis::millis(window.start))))
        })
        .collect();
    Ok((kept, plan))
}

#[allow(clippy::too_many_arguments)]
async fn moment_windows<M: FrameModel, D: FrameDecoder>(
    id: &str,
    file_id: i64,
    source: &Source,
    duration: f64,
    windows: &[analysis::Window],
    size: (u32, u32),
    frame_version: &str,
    (file_index, total_files, share): (usize, usize, f64),
    model: &M,
    frames: &Path,
    cancel: &Arc<AtomicBool>,
    sink: &Sink,
    database: &Arc<Mutex<Connection>>,
    decoder: D,
    prefetched: &mut Option<Prefetch>,
) -> Result<()> {
    let version = format!("timeline-moment-sequence-v1/{frame_version}");
    for (index, window) in windows.iter().enumerate() {
        let coverage = format!(
            "moment-window:{file_id}:{}:{version}:{}",
            source.revision,
            analysis::millis(window.start)
        );
        let (lookup, revision, model_version) = (coverage.clone(), source.revision.clone(), version.clone());
        let processed: bool = while_running(database, id, move |conn| {
            Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM catalog_coverage WHERE id=?1 AND status='sampled' AND source_revision=?2 AND model_version=?3)",
                params![lookup, revision, model_version],
                |r| r.get(0),
            )?)
        })
        .await?;
        if !processed {
            {
                let (pending, checked, model_version, (start, end)) = (coverage.clone(), source.clone(), version.clone(), (window.start, window.end));
                with_db(database, move |conn| {
                    checked.verify(conn, file_id)?;
                    upsert_coverage(conn, &pending, file_id, start, end, "incomplete", &checked.revision, &model_version)
                })
                .await?;
            }
            let (kept, plan) = window_plan(window, duration, frames)?;
            let pending = prefetched.take();
            let paths = match pending {
                Some(pending) if pending.window == index => {
                    pending.task.await.map_err(|error| format_err!(error)).and_then(|decoded| decoded)
                }
                other => {
                    if let Some(stale) = other {
                        stale.discard();
                    }
                    let (path, flag, decode) = (source.path.clone(), cancel.clone(), decoder.clone());
                    blocking(move || decode_window(&decode, &path, &plan, size, &flag, None)).await
                }
            }
            .map_err(|error| interrupted_or(cancel, error))?;
            if let Some(next) = windows.get(index + 1) {
                match window_plan(next, duration, frames) {
                    Ok((_, next_plan)) => {
                        *prefetched = Some(Prefetch::spawn(
                            decoder.clone(),
                            &source.path,
                            (index + 1, next_plan),
                            size,
                            cancel,
                        ));
                    }
                    Err(error) => fileid_log::debug!(?error, "next moment window has no usable frames"),
                }
            }
            let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
            let raw = model
                .moment(&refs, &kept, &analysis::moment_prompt(&kept), MOMENT_TOKENS, cancel.clone())
                .await;
            remove_all(&paths);
            let raw = raw.map_err(|error| interrupted_or(cancel, error.context(unreadable())))?;
            let Ok(moments) = analysis::parse_moments(&raw, &kept) else {
                fileid_log::info!(file_id, start = window.start, "moment reply unparsable; window left incomplete");
                continue;
            };
            let chapters = analysis::moment_chapters(&moments, &kept, window, file_id, &source.revision, &version);
            let prefix = analysis::moment_prefix(file_id, &source.revision, window.start);
            let (job_id, checked, model_version, (start, end)) = (id.to_owned(), source.clone(), version.clone(), (window.start, window.end));
            with_db(database, move |conn| {
                let tx = conn.transaction()?;
                require_running(&tx, &job_id)?;
                checked.verify(&tx, file_id)?;
                tx.execute(
                    "DELETE FROM catalog_chapters WHERE file_id=?1 AND user_edited=0 AND substr(id,1,?2)=?3",
                    params![file_id, prefix.chars().count() as i64, prefix],
                )?;
                for chapter in &chapters {
                    if !user_edited(&tx, &chapter.id)? {
                        upsert_chapter(&tx, chapter)?;
                    }
                }
                upsert_coverage(&tx, &coverage, file_id, start, end, "sampled", &checked.revision, &model_version)?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        }
        let progress =
            share * (file_index as f64 + 0.7 * (index + 1) as f64 / windows.len() as f64) / total_files as f64;
        let job_id = id.to_owned();
        with_db(database, move |conn| set_progress(conn, &job_id, progress)).await?;
        publish(id, sink, database).await;
    }
    Ok(())
}

/// 16 kHz chunks of each video's first audio track; every chunk's coverage is recorded so a resumed job skips verified
/// chunks and an unreadable one stays incomplete.
#[allow(clippy::too_many_arguments)]
async fn transcribe<M: FrameModel>(
    id: &str,
    job: &Job,
    speech_model: &str,
    model: &M,
    frames: &Path,
    cancel: &Arc<AtomicBool>,
    sink: &Sink,
    database: &Arc<Mutex<Connection>>,
    visual_share: f64,
) -> Result<()> {
    std::fs::create_dir_all(frames)?;
    let version = format!("timeline-speech-v1/{speech_model}");
    let total = job.ids.len().max(1);
    for (index, &file_id) in job.ids.iter().enumerate() {
        let source = running_source(database, id, file_id).await?;
        let probe = {
            let (path, flag) = (source.path.clone(), cancel.clone());
            blocking(move || timeline_media::probe(&path, &flag))
                .await
                .map_err(|error| interrupted_or(cancel, error))?
        };
        if !probe.has_audio {
            continue;
        }
        let coverage = format!("speech-coverage:{file_id}:{}:{version}", source.revision);
        {
            let (pending, revision, model_version, duration) = (coverage.clone(), source.revision.clone(), version.clone(), probe.duration);
            with_db(database, move |conn| conn_coverage_if_absent(conn, &pending, file_id, duration, &revision, &model_version)).await?;
        }
        let chunks = analysis::speech_chunks(probe.duration, analysis::SPEECH_CHUNK_SECONDS);
        let mut complete = true;
        for (chunk_index, &(start, end)) in chunks.iter().enumerate() {
            let chunk_id = format!("{coverage}:chunk:{chunk_index}");
            let (lookup, revision, model_version) = (chunk_id.clone(), source.revision.clone(), version.clone());
            let verified: bool = while_running(database, id, move |conn| {
                Ok(conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM catalog_coverage WHERE id=?1 AND status='verified' AND source_revision=?2 AND model_version=?3)",
                    params![lookup, revision, model_version],
                    |r| r.get(0),
                )?)
            })
            .await?;
            if !verified {
                let (path, flag) = (source.path.clone(), cancel.clone());
                let audio = blocking(move || video_export::audio_wav(&path, start, end - start, &flag)).await;
                let text = match audio {
                    Ok(audio) => {
                        let wav = frames.join(format!("speech-{file_id}-{chunk_index}.wav"));
                        std::fs::write(&wav, audio)?;
                        let reply = model.caption(&wav, analysis::SPEECH_PROMPT, 400, cancel.clone()).await;
                        let _ = std::fs::remove_file(&wav);
                        Some(analysis::transcript_text(
                            &reply.map_err(|error| interrupted_or(cancel, error))?,
                        ))
                    }
                    Err(_) if cancel.load(Ordering::Acquire) => return Err(Interrupted.into()),
                    Err(_) => None,
                };
                complete &= text.is_some();
                let (checked, model_version) = (source.clone(), version.clone());
                while_running(database, id, move |conn| {
                    checked.verify(conn, file_id)?;
                    let status = match text {
                        Some(text) => {
                            if !text.is_empty() {
                                conn.execute(
                                    "INSERT OR REPLACE INTO catalog_passages(id,file_id,start_seconds,end_seconds,text,source_revision,model_version,confidence) VALUES(?1,?2,?3,?4,?5,?6,?7,0.5)",
                                    params![format!("speech:{file_id}:{}:{model_version}:{}", checked.revision, analysis::millis(start)), file_id, start, end, text, checked.revision, model_version],
                                )?;
                            }
                            "verified"
                        }
                        None => "incomplete",
                    };
                    upsert_coverage(conn, &chunk_id, file_id, start, end, status, &checked.revision, &model_version)
                })
                .await?;
            }
            let progress = visual_share
                + (1.0 - visual_share) * (index as f64 + (chunk_index + 1) as f64 / chunks.len() as f64) / total as f64;
            let job_id = id.to_owned();
            with_db(database, move |conn| set_progress(conn, &job_id, progress)).await?;
            publish(id, sink, database).await;
        }
        let checked = source.clone();
        with_db(database, move |conn| {
            checked.verify(conn, file_id)?;
            conn.execute(
                "UPDATE catalog_coverage SET status=?1 WHERE id=?2",
                params![if complete { "verified" } else { "incomplete" }, coverage],
            )?;
            Ok(())
        })
        .await?;
    }
    Ok(())
}

fn conn_coverage_if_absent(
    conn: &Connection,
    id: &str,
    file_id: i64,
    duration: f64,
    revision: &str,
    version: &str,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO catalog_coverage(id,file_id,start_seconds,end_seconds,status,source_revision,model_version) VALUES(?1,?2,0,?3,'incomplete',?4,?5)",
        params![id, file_id, duration, revision, version],
    )?;
    Ok(())
}

fn remove_all(paths: &[PathBuf]) {
    for path in paths {
        let _ = std::fs::remove_file(path);
    }
}

fn persist_chapter_suggestions(
    conn: &Connection,
    file_id: i64,
    source: &Source,
    frame_version: &str,
    duration: f64,
) -> Result<()> {
    let mut statement = conn.prepare(
        "SELECT start_seconds,text FROM catalog_passages WHERE file_id=?1 AND source_revision=?2 AND model_version=?3 AND stale=0 AND start_seconds IS NOT NULL AND confidence=0 ORDER BY start_seconds,id",
    )?;
    let captions = statement
        .query_map(params![file_id, source.revision, frame_version], |r| {
            Ok(analysis::Caption {
                seconds: r.get(0)?,
                text: r.get(1)?,
            })
        })?
        .collect::<fileid_sqlite::Result<Vec<_>>>()?;
    let suggestions = analysis::chapter_suggestions(file_id, &source.revision, frame_version, duration, &captions);
    if suggestions.is_empty() {
        return Ok(());
    }
    source.verify(conn, file_id)?;
    conn.execute(
        "DELETE FROM catalog_chapters WHERE file_id=?1 AND user_edited=0 AND model_version LIKE ?2",
        params![file_id, format!("{}%", analysis::CHAPTER_SUGGESTION_PREFIX)],
    )?;
    for chapter in &suggestions {
        if !user_edited(conn, &chapter.id)? {
            upsert_chapter(conn, chapter)?;
        }
    }
    Ok(())
}

#[cfg_attr(not(all(target_os = "macos", feature = "apple-adapters")), allow(dead_code))]
#[path = "timeline_speech.rs"]
mod apple_speech;

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
