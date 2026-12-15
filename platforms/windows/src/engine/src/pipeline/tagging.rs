// Tagging workers run the per-file ML pipeline and emit TaggedFile rows for DBWriter; missing models degrade to None fields.

use crate::util::error::format_err;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::util::sync::Mutex;
use fileid_rt::sync::{mpsc, Semaphore};

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let digest = crate::util::sha256::Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn composite_hashes(file: &DiscoveredFile, legacy: bool) -> (Option<[u8; 32]>, Option<LegacyHashes>) {
    crate::util::content_hash::content_hashes(&file.path, file.size_bytes, legacy)
        .map_or((None, None), |(hash, legacy)| (Some(hash), legacy))
}

#[inline]
fn perf_trace(stage: &str, path: &std::path::Path, elapsed_ms: f64) {
    if perf_trace_enabled() {
        fileid_log::debug!(
            target: "FileIDEngine::perf",
            stage,
            path = %crate::platform::redact_path_for_log(path),
            elapsed_ms,
            "[PERF]"
        );
    }
}

use crate::coordinator::ScanCoordinator;
pub(crate) use super::tagged::{
    perf_trace_enabled, BUSY_MESSAGE, NO_RAW_PREVIEW_MESSAGE, TIMED_OUT_MESSAGE, UNDECODABLE_IMAGE_MESSAGE,
};
pub use super::tagged::{DetectedFace, TaggedFile, VisionFace};
use super::decode::{
    STATS_MPF_PREVIEWS, compute_dhash, crop_and_resize_face, decode_image_phash_with, decode_image_sync, decode_image_sync_with, decode_video_keyframe_sync,
    exif_of_head, heif_decode_reservation_for, open_image_file, per_file_capacity, raw_preview_reservation_for, raw_preview_reservation_with, probe_image_decode_reservation_bytes, read_image_head, read_primary_exif,
    resize_rgb_quality, scaled_jpeg_reservation_for, scaled_jpeg_reservation_of_head, video_capture_fields, ExifFields,
};
use crate::models::runtime::error_has_device_removed_marker;
use crate::models::{bge_text::BgeText, face_align, face_geometry, mobileclip::MobileClipImage, scene_vocab::SceneLabeler, sface::SFace, yunet::YuNet};
use crate::pipeline::batch_clip::ClipBatchCoordinator;
use crate::pipeline::discovery::{DiscoveredFile, FileKind};
use crate::pipeline::scan_models::ModelSource;
use crate::pipeline::twin_reuse::TwinClaim;

type TwinRegistry = crate::pipeline::twin_reuse::TwinRegistry<PreDecoded>;
use crate::shell;
use crate::util::content_hash::LegacyHashes;

static STATS_FILES: AtomicU64 = AtomicU64::new(0);
static STATS_DECODE_US: AtomicU64 = AtomicU64::new(0);
/// Files with an image/video decode step; the denominator for decode_us so non-image files don't understate per-image cost.
static STATS_DECODED_FILES: AtomicU64 = AtomicU64::new(0);
static STATS_EXIF_US: AtomicU64 = AtomicU64::new(0);
static STATS_DHASH_US: AtomicU64 = AtomicU64::new(0);
static STATS_VISION_US: AtomicU64 = AtomicU64::new(0);
static STATS_CLIP_US: AtomicU64 = AtomicU64::new(0);
static STATS_OCR_US: AtomicU64 = AtomicU64::new(0);
static STATS_OCR_RAN: AtomicU64 = AtomicU64::new(0);
static STATS_TOTAL_US: AtomicU64 = AtomicU64::new(0);
/// Time RAM++ runs inside the scan itself; 0 while it is deferred to the catch-up pass.
static STATS_RAMPLUS_US: AtomicU64 = AtomicU64::new(0);
static STATS_VISION_WAIT_US: AtomicU64 = AtomicU64::new(0);
pub static STATS_TWIN_REUSED: AtomicU64 = AtomicU64::new(0);
const STATS_PERIOD: u64 = 100;

fn record_stage(stage: &AtomicU64, started: Instant) {
    stage.fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
}

fn maybe_emit_stats() {
    let n = STATS_FILES.fetch_add(1, Ordering::Relaxed) + 1;
    if n % STATS_PERIOD != 0 {
        return;
    }
    let decoded_n = STATS_DECODED_FILES.load(Ordering::Relaxed);
    let decode = STATS_DECODE_US.load(Ordering::Relaxed).checked_div(decoded_n).unwrap_or(0);
    let exif = STATS_EXIF_US.load(Ordering::Relaxed) / n;
    let dhash = STATS_DHASH_US.load(Ordering::Relaxed) / n;
    let vision = STATS_VISION_US.load(Ordering::Relaxed) / n;
    let clip = STATS_CLIP_US.load(Ordering::Relaxed) / n;
    let total = STATS_TOTAL_US.load(Ordering::Relaxed) / n;
    let ramplus = STATS_RAMPLUS_US.load(Ordering::Relaxed) / n;
    let vision_wait = STATS_VISION_WAIT_US.load(Ordering::Relaxed) / n;
    let ocr_ran = STATS_OCR_RAN.load(Ordering::Relaxed);
    let ocr_avg = STATS_OCR_US
        .load(Ordering::Relaxed)
        .checked_div(ocr_ran)
        .unwrap_or(0);
    let batch_count = crate::pipeline::batch_clip::STATS_BATCH_COUNT.load(Ordering::Relaxed);
    let batch_sum = crate::pipeline::batch_clip::STATS_BATCH_SIZE_SUM.load(Ordering::Relaxed);
    // ×10 so we can see 4.2 as "42"
    let avg_batch = (batch_sum * 10).checked_div(batch_count).unwrap_or(0);
    fileid_log::info!(
        target: "FileIDEngine::stats",
        processed = n,
        decoded_files = decoded_n,
        decode_us = decode,
        exif_us = exif,
        dhash_us = dhash,
        vision_us = vision,
        clip_us = clip,
        ocr_us = ocr_avg,
        ocr_ran = ocr_ran,
        total_us = total,
        ramplus_us = ramplus,
        vision_wait_us = vision_wait,
        twin_reused = STATS_TWIN_REUSED.load(Ordering::Relaxed),
        mpf_previews = STATS_MPF_PREVIEWS.load(Ordering::Relaxed),
        clip_batches = batch_count,
        clip_avg_batch_x10 = avg_batch,
        "[STATS] per-file avg microseconds"
    );
}

/// One transaction worth plus slack so workers don't stall on a slow flush.
pub const TAGGING_CHANNEL_CAP: usize = 256;

const VISION_CONCURRENCY: usize = 4;

const CLIP_CONCURRENCY: usize = 2;


// Face-quality limits (pose in radians). No quality floor: `det.score * geom_conf` never drops below 0.045. FACE_MIN_BBOX_MIN_DIM_PX is the real size gate; the area fraction only backstops degenerate detections.
// The floor is in decode-space pixels and video keyframes decode ~3x smaller than stills; one shared constant is deliberate.
const FACE_MIN_BBOX_AREA_FRACTION: f32 = 0.0002;
const FACE_MIN_BBOX_MIN_DIM_PX: f32 = 40.0;
const FACE_MAX_YAW_RADIANS: f32 = 50.0 * std::f32::consts::PI / 180.0;
const FACE_MAX_PITCH_RADIANS: f32 = 30.0 * std::f32::consts::PI / 180.0;

/// True if the face should be excluded from clustering: tiny in pixels or relative to the image, or heavy profile/pitch (noisy embeddings that pollute clusters).
pub fn face_is_excluded(
    yaw: f32,
    pitch: f32,
    bbox_area_fraction: f32,
    bbox_min_dim_px: f32,
) -> bool {
    bbox_area_fraction < FACE_MIN_BBOX_AREA_FRACTION
        || bbox_min_dim_px < FACE_MIN_BBOX_MIN_DIM_PX
        || yaw.abs() > FACE_MAX_YAW_RADIANS
        || pitch.abs() > FACE_MAX_PITCH_RADIANS
}

/// Loaded ML weights shared across tagging workers. Each model is optional: missing weights make that stage no-op. Each is a pool of Sessions a worker checks out (`models::checkout`), capped at MODEL_POOL_SIZE.
pub struct ModelStack {
    // YuNet (detect, MIT) + SFace (embed, Apache, 128-d); the `scrfd`/`arcface` field names are legacy.
    pub arcface: Option<Vec<Mutex<SFace>>>,
    pub scrfd: Option<Vec<Mutex<YuNet>>>,
    /// MobileCLIP has two paths chosen in `load_default`: `mobileclip_batch` (default, one Session behind `ClipBatchCoordinator`) and this pool, used when `FILEID_CLIP_USE_BATCH=0`.
    pub mobileclip_pool: Option<Vec<Mutex<MobileClipImage>>>,
    pub mobileclip_batch: Option<Arc<ClipBatchCoordinator>>,
    /// CLIP zero-shot scene labeler, scored against the per-file MobileCLIP embedding; without the text model `tags` carries only enriched extras.
    pub scene_labeler: Option<Arc<SceneLabeler>>,
    /// Sessions share one compiled graph, so each extra one costs only its run state. The Mac scan loads several, the portable scan one.
    pub bge_text: Option<Vec<Mutex<BgeText>>>,
    /// RAM++ tagger pool, the primary in-scan tagger; when missing, tagging falls back to the CLIP `scene_labeler`.
    pub ram_plus: Option<Vec<Mutex<crate::models::ram_plus::RamPlusTagger>>>,
    /// RAM++ batch-coordinator path (one Session driven with batched (N,3,384,384) tensors); spawned only when `FILEID_RAMPLUS_BATCH_SIZE > 1` AND a dynamic-batch ONNX is installed. When `Some`, `ram_plus` is `None`.
    pub ram_plus_batch: Option<Arc<crate::models::ram_plus_batch::RamPlusBatchCoordinator>>,
    /// Pool size the Sessions were loaded with. Concurrency caps must derive from this, not a fresh `resolve_pool_size`: its live memory-tier probe can flip after loading and silently serialize a 4-session pool to one permit (an overnight regression).
    pub pool_size: usize,
    /// The Mac adapters run this scan: unloaded face and RAM++ pools are expected, not load failures.
    pub apple_scan: bool,
    pub apple_clip: bool,
    /// The Mac adapters store the faces Vision finds only while face grouping is installed.
    pub faces_enabled: bool,
    /// Keeps the Mac adapter's CLIP and RAM++ loaded; the last drop frees them.
    pub adapter_hold: Option<crate::pipeline::scan_models::AdapterHold>,
}

/// Sessions per pooled model. Sessions of one model share a compiled graph, so a pool costs scratch buffers (~1.5 GB for RAM++), not weights; two keep a second worker busy during a forward pass (DECISIONS 2026-11-18). `FILEID_MODEL_POOL_SIZE` overrides it.
const MODEL_POOL_SIZE: usize = 2;

/// Ceiling on the read-buffer pre-allocation hint: a bogus `file.size_bytes` (sparse file, corrupt metadata) would make `Vec::with_capacity` abort the whole process. `read_to_end` still grows to the true length.
const MAX_PREALLOC_BYTES: usize = 64 * 1024 * 1024;

/// Per-image ceiling on persisted faces (top-K by quality); caps crowd photos whose 37 KB crops would amplify through the channel and DBWriter batch. The environment override may lower, never raise it.
const FACE_MAX_PER_IMAGE: usize = 32;

fn parse_face_max_per_image(raw: Option<&str>) -> usize {
    raw.and_then(|s| s.trim().parse::<usize>().ok())
        .map(|v| v.clamp(1, FACE_MAX_PER_IMAGE))
        .unwrap_or(FACE_MAX_PER_IMAGE)
}

fn face_max_per_image() -> usize {
    let raw = std::env::var("FILEID_FACE_MAX_PER_IMAGE").ok();
    parse_face_max_per_image(raw.as_deref())
}

struct FaceCandidate {
    ordinal: usize,
    detection: face_geometry::Detection,
    bbox_xywh: [f32; 4],
    quality: f32,
}

fn prioritize_face_candidates(candidates: &mut [FaceCandidate], cap: usize) -> bool {
    if candidates.len() <= cap {
        return false;
    }
    candidates.sort_by(|a, b| {
        b.quality
            .total_cmp(&a.quality)
            .then_with(|| a.ordinal.cmp(&b.ordinal))
    });
    true
}

fn resolve_pool_size(worker_count: usize) -> usize {
    let env_override = std::env::var("FILEID_MODEL_POOL_SIZE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok());
    let mut cap = env_override.unwrap_or(MODEL_POOL_SIZE);
    // Session activations live in system RAM: on a low-memory box one session is all that fits beside the scan's own buffers.
    if env_override.is_none() && crate::platform::memory_tier() == crate::platform::MemoryTier::Low {
        cap = cap.min(1);
    }
    cap.max(1).min(worker_count.max(1))
}

impl ModelStack {
    pub fn load_default(worker_count: usize) -> Self {
        let pool_size = resolve_pool_size(worker_count);
        let arcface = load_pool("SFace", pool_size, crate::models::sface::default_weights_path(), SFace::load);
        let scrfd = load_pool("YuNet", pool_size, crate::models::yunet::default_weights_path(), YuNet::load);

        // FILEID_CLIP_USE_BATCH=0/false selects the session pool; any other value the batch coordinator.
        let use_batch = std::env::var("FILEID_CLIP_USE_BATCH")
            .ok()
            .is_none_or(|value| !(value == "0" || value.eq_ignore_ascii_case("false")));
        fileid_log::info!(model = "MobileCLIP", use_batch, "dispatch mode selected");

        let scene_labeler = Some(crate::models::scene_vocab::shared_scene_labeler());

        let (mobileclip_pool, mobileclip_batch) = if use_batch {
            let coord = match crate::models::mobileclip::default_weights_path() {
                Ok(p) if p.exists() => match MobileClipImage::load(p.clone()) {
                    Ok(model) => {
                        fileid_log::info!(model = "MobileCLIP", path = %crate::platform::redact_path_for_log(&p), "model loaded (batch-coordinator mode)");
                        Some(ClipBatchCoordinator::spawn(model))
                    }
                    Err(err) => {
                        fileid_log::warn!(model = "MobileCLIP", ?err, "model load failed; stage will skip");
                        None
                    }
                },
                Ok(p) => {
                    fileid_log::info!(model = "MobileCLIP", path = %crate::platform::redact_path_for_log(&p), "model not installed; stage will skip");
                    None
                }
                Err(err) => {
                    fileid_log::warn!(model = "MobileCLIP", ?err, "model path unresolved");
                    None
                }
            };
            (None, coord)
        } else {
            let pool = load_pool(
                "MobileCLIP",
                pool_size,
                crate::models::mobileclip::default_weights_path(),
                |p| MobileClipImage::load(p),
            );
            (pool, None)
        };

        // The tag list is captured into the loader closure: `load_pool` passes only the resolved ONNX path.
        let ram_batch_size =
            crate::models::ram_plus_batch::RamPlusBatchCoordinator::configured_batch_size();
        let load_ram_plus_pool = |
            tags_path: PathBuf,
            seed: Option<crate::models::ram_plus::RamPlusTagger>,
        | {
            load_pool_with_seed(
                "RAM++",
                pool_size,
                crate::models::ram_plus::default_onnx_path(),
                move |p| crate::models::ram_plus::RamPlusTagger::load(p, tags_path.clone()),
                seed,
            )
        };
        let installed_gb = crate::platform::physical_memory_gb();
        let ram_plus_fits = crate::platform::ram_plus_fits_in_memory(installed_gb);
        let (ram_plus, ram_plus_batch) = match crate::models::ram_plus::default_tags_path() {
            Ok(_) if !ram_plus_fits => {
                fileid_log::warn!(
                    model = "RAM++",
                    installed_gb = format!("{installed_gb:.1}"),
                    min_gb = crate::platform::RAM_PLUS_MIN_TOTAL_GB,
                    "not enough installed memory for RAM++; tagging falls back to CLIP scene-tags"
                );
                (None, None)
            }
            Ok(tags_path) if ram_batch_size > 1 => {
                match crate::models::ram_plus::default_onnx_path() {
                    Ok(p) if p.exists() => {
                        match crate::models::ram_plus::RamPlusTagger::load(p.clone(), tags_path.clone()) {
                            Ok(tagger) => {
                                if tagger.supports_dynamic_batch() {
                                    fileid_log::info!(model = "RAM++", path = %crate::platform::redact_path_for_log(&p), batch_size = ram_batch_size, "model loaded (batch-coordinator mode)");
                                    let coord = crate::models::ram_plus_batch::RamPlusBatchCoordinator::spawn(tagger);
                                    (None, coord)
                                } else {
                                    fileid_log::warn!(
                                        model = "RAM++",
                                        path = %crate::platform::redact_path_for_log(&p),
                                        batch_size = ram_batch_size,
                                        "FILEID_RAMPLUS_BATCH_SIZE requested but installed ONNX does not expose a dynamic batch axis; using single-image pool"
                                    );
                                    (load_ram_plus_pool(tags_path, Some(tagger)), None)
                                }
                            }
                            Err(err) => {
                                fileid_log::warn!(model = "RAM++", ?err, "batch load failed; tagging falls back to CLIP scene-tags");
                                (None, None)
                            }
                        }
                    }
                    _ => {
                        fileid_log::info!(model = "RAM++", "ONNX not installed; tagging falls back to CLIP scene-tags");
                        (None, None)
                    }
                }
            }
            Ok(tags_path) => {
                (load_ram_plus_pool(tags_path, None), None)
            }
            Err(err) => {
                fileid_log::warn!(model = "RAM++", ?err, "tag-list path unresolved; tagging falls back to CLIP scene-tags");
                (None, None)
            }
        };

        Self {
            arcface,
            scrfd,
            mobileclip_pool,
            mobileclip_batch,
            scene_labeler,
            bge_text: load_bge_text(1),
            ram_plus,
            ram_plus_batch,
            pool_size,
            apple_scan: false,
            apple_clip: false,
            faces_enabled: false,
            adapter_hold: None,
        }
    }

    pub fn load_for_scan(worker_count: usize) -> Self {
        #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
        if mac::enabled() {
            return mac::model_stack(worker_count);
        }
        Self::load_default(worker_count)
    }

    /// RAM++ runs on fileid-nn (the Mac adapters' MLX copy fills neither field), the slowest stage of a CPU scan.
    fn ram_plus_on_cpu(&self) -> bool {
        self.ram_plus.is_some() || self.ram_plus_batch.is_some()
    }

    /// Whether any model of the stack reads an image's pixels. Without one, a scan uses a decoded frame only for its
    /// size, its perceptual hash and the OCR.
    fn reads_frames(&self) -> bool {
        self.apple_scan
            || self.scrfd.is_some() && self.arcface.is_some()
            || self.mobileclip_pool.is_some()
            || self.mobileclip_batch.is_some()
            || self.ram_plus.is_some()
            || self.ram_plus_batch.is_some()
    }

    pub fn empty() -> Self {
        Self {
            arcface: None,
            scrfd: None,
            mobileclip_pool: None,
            mobileclip_batch: None,
            scene_labeler: None,
            bge_text: None,
            ram_plus: None,
            ram_plus_batch: None,
            pool_size: 1,
            apple_scan: false,
            apple_clip: false,
            faces_enabled: false,
            adapter_hold: None,
        }
    }
}

fn load_bge_text(sessions: usize) -> Option<Vec<Mutex<BgeText>>> {
    match (
        crate::models::bge_text::default_weights_path(),
        crate::models::bge_text::default_vocab_path(),
    ) {
        (Ok(wp), Ok(vp)) if wp.exists() && vp.exists() => {
            let mut pool = Vec::with_capacity(sessions);
            for slot in 0..sessions.max(1) {
                match BgeText::load(wp.clone(), vp.clone()) {
                    Ok(m) => pool.push(Mutex::new(m)),
                    Err(err) => {
                        fileid_log::warn!(model = "BGE-small", slot, ?err, "model load failed; stage will skip if no session loaded");
                        break;
                    }
                }
            }
            if pool.is_empty() {
                return None;
            }
            fileid_log::info!(model = "BGE-small", sessions = pool.len(), path = %crate::platform::redact_path_for_log(&wp), "model loaded");
            Some(pool)
        }
        (Ok(wp), _) => {
            fileid_log::info!(model = "BGE-small", path = %crate::platform::redact_path_for_log(&wp), "model not installed; stage will skip");
            None
        }
        (Err(err), _) => {
            fileid_log::warn!(model = "BGE-small", ?err, "model path unresolved");
            None
        }
    }
}

fn load_pool<T, F>(label: &str, pool_size: usize, path: crate::util::error::Result<PathBuf>, loader: F) -> Option<Vec<Mutex<T>>>
where
    F: Fn(PathBuf) -> crate::util::error::Result<T>,
{
    load_pool_with_seed(label, pool_size, path, loader, None)
}

fn load_pool_with_seed<T, F>(label: &str, pool_size: usize, path: crate::util::error::Result<PathBuf>, loader: F, seed: Option<T>) -> Option<Vec<Mutex<T>>>
where
    F: Fn(PathBuf) -> crate::util::error::Result<T>,
{
    let p = match path {
        Ok(p) => p,
        Err(err) => {
            fileid_log::warn!(model = label, ?err, "model path unresolved");
            return None;
        }
    };
    if !p.exists() {
        fileid_log::info!(model = label, path = %crate::platform::redact_path_for_log(&p), "model not installed; stage will skip");
        return None;
    }
    let mut pool = Vec::with_capacity(pool_size);
    if let Some(model) = seed {
        pool.push(Mutex::new(model));
    }
    for idx in pool.len()..pool_size {
        match loader(p.clone()) {
            Ok(model) => pool.push(Mutex::new(model)),
            Err(err) => {
                fileid_log::warn!(model = label, slot = idx, ?err, "model pool load failed; stage will skip if pool empty");
                break;
            }
        }
    }
    if pool.is_empty() {
        None
    } else {
        fileid_log::info!(model = label, path = %crate::platform::redact_path_for_log(&p), pool_size = pool.len(), "model pool loaded");
        Some(pool)
    }
}

static ACTIVE_DECODER_THREADS: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn active_decoder_threads() -> usize {
    ACTIVE_DECODER_THREADS.load(Ordering::Acquire)
}

struct DecoderThreadGuard;

impl DecoderThreadGuard {
    fn enter() -> Self {
        ACTIVE_DECODER_THREADS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for DecoderThreadGuard {
    fn drop(&mut self) {
        ACTIVE_DECODER_THREADS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct Tagger {
    coordinator: ScanCoordinator,
    worker_count: usize,
    models: Arc<ModelSource>,
    scan_root: Option<std::path::PathBuf>,
    legacy_hashes: bool,
    scheduler: Arc<crate::resource_scheduler::ResourceScheduler>,
    twins: Arc<TwinRegistry>,
    retrying_failures: bool,
}

pub(crate) fn apple_scan_enabled() -> bool {
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    {
        mac::enabled()
    }
    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    {
        false
    }
}

/// The Mac's careful text reader stopped answering and is paused; the fast read still ran.
pub(crate) fn careful_reading_paused() -> bool {
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    {
        crate::apple::scan::ocr_paused()
    }
    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    {
        false
    }
}

/// `FILEID_TWIN_REUSE=0` analyzes every copy itself (the A/B control).
fn twin_reuse_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("FILEID_TWIN_REUSE").map_or(true, |v| v.trim() != "0"))
}

const PER_FILE_TIMEOUT: Duration = Duration::from_secs(60);
/// The first file through the models waits for their one-time compile on the accelerator, which can outlast a normal file's whole budget.
const COLD_START_TIMEOUT: Duration = Duration::from_secs(300);
/// Most a busy machine stretches the per-file budget: a read slows with the load, so a loaded machine gets more time, not failed files.
const MAX_LOAD_STRETCH: f64 = 20.0;
static STACK_WARM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How long one file may take once its analysis has started.
fn file_time_limit(load_per_core: f64, stack_warm: bool) -> Duration {
    let limit = PER_FILE_TIMEOUT.mul_f64(load_per_core.clamp(1.0, MAX_LOAD_STRETCH));
    if stack_warm { limit } else { limit.max(COLD_START_TIMEOUT) }
}

/// Wait for the first copy's analysis before analyzing itself; shorter than `PER_FILE_TIMEOUT` and spent before that timer starts, so waiting never fails the copy.
const TWIN_WAIT_PATIENCE: Duration = Duration::from_secs(45);

/// Times a copy re-claims the hash after its owner failed before analyzing unshared.
const TWIN_RECLAIM_LIMIT: u32 = 2;

/// At most pool-1 workers may wait for a twin: a copy can reach a worker before its owner (still decoding), and with every worker waiting nothing would pick the owner up until the waits ran out.
struct TwinWaiters {
    waiting: AtomicUsize,
    limit: usize,
}

struct TwinWaiting(Arc<TwinWaiters>);

impl TwinWaiters {
    fn new(workers: usize) -> Arc<Self> {
        Arc::new(Self { waiting: AtomicUsize::new(0), limit: workers.saturating_sub(1) })
    }

    fn enter(self: &Arc<Self>) -> Option<TwinWaiting> {
        use std::sync::atomic::Ordering::SeqCst;
        self.waiting
            .try_update(SeqCst, SeqCst, |waiting| (waiting < self.limit).then_some(waiting + 1))
            .ok()
            .map(|_| TwinWaiting(self.clone()))
    }
}

impl Drop for TwinWaiting {
    fn drop(&mut self) {
        self.0.waiting.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Max wait for CPU/memory admission before a file is recorded as failed; the wait ends at once on cancel.
const SCAN_ADMISSION_PATIENCE: Duration = Duration::from_secs(600);

fn scan_working_mb(predecoded: &PreDecoded) -> u64 {
    predecoded
        .decoded
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .map(|(rgb, _, _)| (rgb.len() as u64).saturating_mul(4).div_ceil(1_048_576))
        .unwrap_or(0)
        + 32
}

/// A USB or network volume gets 4 readers: on the owner's USB exFAT SSD, 1/2/4/10 threads read 101/136/151/135 files/s, so more than 4 only adds contention (and thrashes a spinning disk).
fn decoder_count_for_storage(count: usize, storage: Option<crate::platform::StorageType>) -> usize {
    match storage {
        Some(
            crate::platform::StorageType::Hdd
            | crate::platform::StorageType::Removable
            | crate::platform::StorageType::Network,
        ) => count.min(4),
        _ => count,
    }
}

/// A solid-state USB volume has no seek penalty to thrash: 4 → 8 readers raised a JPEG-and-RAW scan of the owner's USB exFAT SSD from about 80 to 90 files/s on a 10-core Mac (4 JPEG-only decode threads read 55 files/s, 8 read 94).
const SOLID_STATE_DECODERS: usize = 8;

fn decoder_count_for_volume(count: usize, storage: Option<crate::platform::StorageType>, solid_state: impl FnOnce() -> bool) -> usize {
    let narrowed = decoder_count_for_storage(count, storage);
    if narrowed < count && matches!(storage, Some(crate::platform::StorageType::Removable)) && solid_state() {
        return count.min(SOLID_STATE_DECODERS);
    }
    narrowed
}

impl Tagger {
    pub fn new(coordinator: ScanCoordinator, worker_count: usize, models: Arc<ModelStack>) -> Self {
        Self::with_model_source(coordinator, worker_count, ModelSource::ready(models))
    }

    pub fn with_model_source(coordinator: ScanCoordinator, worker_count: usize, models: Arc<ModelSource>) -> Self {
        Self {
            coordinator,
            worker_count: worker_count.max(1),
            models,
            scan_root: None,
            legacy_hashes: false,
            scheduler: crate::resource_scheduler::ResourceScheduler::shared(),
            twins: TwinRegistry::new(),
            retrying_failures: false,
        }
    }

    /// The pass that retries what failed earlier in the same scan: a failure here is not remembered as another attempt, so one busy moment cannot use up a file's retries.
    pub fn with_retrying_failures(mut self, retrying: bool) -> Self {
        self.retrying_failures = retrying;
        self
    }

    pub fn with_known_twins(self, hashes: impl IntoIterator<Item = [u8; 32]>) -> Self {
        let seeded = self.twins.seed(hashes);
        if seeded > 0 {
            fileid_log::info!(seeded, "[TWIN] known image hashes loaded for analysis reuse");
        }
        self
    }

    #[cfg(test)]
    fn with_scheduler(mut self, scheduler: Arc<crate::resource_scheduler::ResourceScheduler>) -> Self {
        self.scheduler = scheduler;
        self
    }

    /// Also compute the legacy BLAKE3 digests for the dbwriter's rename-heal probes (only useful on a non-empty catalog).
    pub fn with_legacy_hashes(mut self, enabled: bool) -> Self {
        self.legacy_hashes = enabled;
        self
    }

    /// Lets the decoder pool clamp to the scan root's storage type.
    pub fn with_scan_root(mut self, root: std::path::PathBuf) -> Self {
        self.scan_root = Some(root);
        self
    }

    /// Wires Discovery → decoder pool (OS threads, blocking decode) → N inference workers (async tasks, semaphore-bounded face/CLIP/OCR) → DBWriter.
    pub fn spawn(
        self,
        mut input: mpsc::Receiver<DiscoveredFile>,
    ) -> (mpsc::Receiver<TaggedFile>, fileid_rt::task::JoinHandle<()>) {
        // Reset per-scan so the [STATS] log reflects only this session; STATS_* are process-global.
        for counter in &[
            &STATS_FILES as &AtomicU64,
            &STATS_DECODE_US,
            &STATS_DECODED_FILES,
            &STATS_EXIF_US,
            &STATS_DHASH_US,
            &STATS_VISION_US,
            &STATS_CLIP_US,
            &STATS_OCR_US,
            &STATS_OCR_RAN,
            &STATS_TOTAL_US,
            &STATS_RAMPLUS_US,
            &STATS_VISION_WAIT_US,
        ] {
            counter.store(0, Ordering::Relaxed);
        }
        crate::pipeline::batch_clip::STATS_BATCH_COUNT.store(0, Ordering::Relaxed);
        crate::pipeline::batch_clip::STATS_BATCH_SIZE_SUM.store(0, Ordering::Relaxed);

        let (out_tx, out_rx) = mpsc::channel(TAGGING_CHANNEL_CAP);

        let (raw_tx, raw_rx) = crate::util::mpmc::bounded::<DiscoveredFile>(TAGGING_CHANNEL_CAP);
        let coordinator_pump = self.coordinator.clone();
        let models_for_pump = self.models.clone();
        fileid_rt::spawn(async move {
            let mut models_requested = false;
            loop {
                let file = fileid_rt::select! {
                    value = input.recv() => match value {
                        Some(value) => value,
                        None => break,
                    },
                    _ = coordinator_pump.wait_cancelled() => break,
                };
                // The first file with work starts the model load, overlapping the walk and first decodes.
                if !models_requested && !file.moved_from_known_row {
                    models_requested = true;
                    let models = models_for_pump.clone();
                    fileid_rt::spawn(async move {
                        models.get().await;
                    });
                }
                fileid_rt::select! {
                    result = raw_tx.send(file) => {
                        if result.is_err() {
                            break;
                        }
                    }
                    _ = coordinator_pump.wait_cancelled() => break,
                }
            }
        });

        // Decoder pool: sync OS threads sized by physical CPU topology, clamped to [2, 12] so the GPU side and the WinUI app aren't starved; more than 12 only adds per-decode latency (large-JPEG decode is memory-bandwidth-bound).
        let topo = crate::platform::cpu_topology();
        let decoder_count = ((topo.p_cores + topo.e_cores) as usize).clamp(2, 12);
        // Low tier: each blocked decoder still owns one decoded frame (~150 MB at MAX_DECODED_PIXELS), so cap the pool, not just the channel, on the 4 GB target.
        let decoder_count = match crate::platform::memory_tier() {
            crate::platform::MemoryTier::Low => decoder_count.min(4),
            _ => decoder_count,
        };
        // Seek-penalty media (USB HDD, network share): a 12-deep read pool thrashes and runs slower; 4 keeps the drive busy while threads overlap CPU decode (discovery's stat walk uses 2).
        let decoder_count = {
            let storage = self.scan_root.as_deref().map(crate::platform::storage_type_for_path);
            let clamped = decoder_count_for_volume(decoder_count, storage, || self.scan_root.as_deref().is_some_and(crate::platform::volume_is_solid_state));
            if clamped != decoder_count {
                fileid_log::info!(
                    storage = storage.map_or("unknown", crate::platform::StorageType::as_str),
                    decoders = clamped,
                    "decode pool clamped for seek-penalty storage"
                );
            }
            std::env::var("FILEID_DECODE_THREADS").ok().and_then(|value| value.parse::<usize>().ok()).filter(|n| (1..=16).contains(n)).unwrap_or(clamped)
        };
        // Slot bound only (floor = one frame per worker). The real memory bound is the byte-weighted budget below: MAX_DECODED_PIXELS admits ~150 MB frames, far above TYPICAL_FRAME_MB per slot.
        const TYPICAL_FRAME_MB: usize = 24; // ~8 MP RGB8
        let predecode_budget_mb = match crate::platform::memory_tier() {
            crate::platform::MemoryTier::Low => 192,
            _ => 768,
        };
        let budget_cap = predecode_budget_mb / TYPICAL_FRAME_MB;
        let predecoded_cap = match crate::platform::memory_tier() {
            crate::platform::MemoryTier::Low => budget_cap.max(1),
            _ => budget_cap.max(self.worker_count),
        };
        let (predecoded_tx, predecoded_rx) =
            crate::util::mpmc::bounded::<PreDecoded>(predecoded_cap);
        let byte_budget = PredecodeBudget::new(predecode_budget_mb * 1024 * 1024);
        let mut decoder_handles = Vec::with_capacity(decoder_count);
        for decoder_idx in 0..decoder_count {
            let rx = raw_rx.clone();
            let tx = predecoded_tx.clone();
            let coord = self.coordinator.clone();
            let budget = byte_budget.clone();
            let twins = self.twins.clone();
            let legacy = self.legacy_hashes;
            let spawn_result = std::thread::Builder::new()
                .name(format!("fileid-decode-{decoder_idx}"))
                .spawn(move || run_decoder_thread(rx, tx, coord, budget, legacy, twins));
            match spawn_result {
                Ok(handle) => decoder_handles.push(handle),
                Err(e) => {
                    fileid_log::warn!(
                        "fileid-decode-{decoder_idx} failed to spawn ({e}); continuing with fewer decode threads"
                    );
                }
            }
        }
        drop(raw_rx);
        drop(predecoded_tx);
        let decoder_join = fileid_rt::task::spawn_blocking(move || {
            for handle in decoder_handles {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
            }
        });

        let loaded_models: Arc<fileid_rt::sync::OnceCell<Option<WorkerModels>>> = Arc::new(fileid_rt::sync::OnceCell::new());

        let runtime = fileid_rt::runtime::Handle::current();
        let mut workers_started = 0usize;
        let twin_waiters = TwinWaiters::new(self.worker_count);
        for worker_idx in 0..self.worker_count {
            let twin_waiters = twin_waiters.clone();
            let rx = predecoded_rx.clone();
            let tx = out_tx.clone();
            let coord = self.coordinator.clone();
            let source = self.models.clone();
            let worker_models_cell = loaded_models.clone();
            let scheduler = self.scheduler.clone();
            let twins = self.twins.clone();
            let budget = byte_budget.clone();
            let legacy = self.legacy_hashes;
            let retrying = self.retrying_failures;

            let worker = async move {
                // Sleep briefly every YIELD_AFTER files to give foreground apps and DWM breathing room (<1 % cost).
                const YIELD_AFTER: u64 = 500;
                let mut files_done: u64 = 0;
                loop {
                    let predecoded = fileid_rt::select! {
                        received = rx.recv() => match received {
                            Ok(value) => value,
                            Err(_) => break,
                        },
                        _ = coord.wait_cancelled() => break,
                    };
                    if coord.check().await.is_err() {
                        break;
                    }
                    if predecoded.file.moved_from_known_row {
                        let moved = TaggedFile { heal_only: true, ..TaggedFile::bare(&predecoded.file) };
                        if tx.send(moved).await.is_err() {
                            break;
                        }
                        continue;
                    }
                    // Models load on the first file that needs them; if they can't, no file is written as analysed: the scan stops and reports why.
                    let loaded = worker_models_cell
                        .get_or_init(|| async {
                            let models = source.get().await?;
                            if models.ram_plus_on_cpu() {
                                budget.limit(CPU_RAM_PLUS_PREDECODE_BYTES);
                            }
                            if !models.reads_frames() {
                                budget.frames_unread();
                            }
                            Some(worker_models(models))
                        })
                        .await
                        .clone();
                    let Some(WorkerModels { models, vision_sem, clip_sem }) = loaded else {
                        coord.request_cancel();
                        break;
                    };
                    // A copy of an image another worker is analyzing waits here, holding no frame, admission or per-file timer.
                    let Some(predecoded) =
                        settle_twin(predecoded, &twins, &twin_waiters, &coord, &budget, legacy, TWIN_WAIT_PATIENCE)
                            .await
                    else {
                        break;
                    };
                    let file_for_failure = predecoded.file.clone();
                    let path_for_timeout = &file_for_failure.path;
                    let twin_hash = predecoded
                        .content_hash
                        .filter(|_| !matches!(predecoded.twin, TwinClaim::None));
                    // Admission waits outside the per-file timeout, so a busy machine delays a file but never fails it.
                    let demand = crate::resource_scheduler::Demand { memory_mb: scan_working_mb(&predecoded), cpu: 1, io: 0 };
                    let admission = scheduler.reserve_patient(
                        demand,
                        crate::resource_scheduler::Priority::Background,
                        || coord.is_cancelled(),
                        SCAN_ADMISSION_PATIENCE,
                    );
                    let (_lease, refused) = match admission {
                        Ok(lease) => (Some(lease), None),
                        Err(_) if coord.is_cancelled() => break,
                        Err(error) => {
                            fileid_log::warn!(%error, "scan admission refused a file");
                            (None, Some(BUSY_MESSAGE.to_string()))
                        }
                    };
                    // Bounds async inference after decoding (platform decoders enforce their own limits). A panic on one file becomes that file's failure so the worker keeps draining.
                    let transient = refused.is_some();
                    let outcome = if let Some(message) = refused {
                        Err((message, 0.0))
                    } else {
                        let fut = crate::util::panic_guard::catch_panic(
                            process_file_predecoded(predecoded, &models, &vision_sem, &clip_sem, worker_idx, &coord),
                        );
                        let limit = file_time_limit(crate::platform::load_per_core(), STACK_WARM.load(Ordering::Relaxed));
                        match fileid_rt::time::timeout(limit, fut).await {
                            Ok(Ok(mut t)) => {
                                if !t.failed {
                                    STACK_WARM.store(true, Ordering::Relaxed);
                                    use_takeout_capture_date(&mut t);
                                }
                                Ok(t)
                            }
                            Ok(Err(_panic)) => {
                                fileid_log::error!(
                                    path = %crate::platform::redact_path_for_log(path_for_timeout),
                                    "per-file processing panicked; marking failed and continuing"
                                );
                                Err(("the file could not be analyzed (internal error)".to_string(), 0.0))
                            }
                            Err(_elapsed) => {
                                fileid_log::warn!(
                                    path = %crate::platform::redact_path_for_log(path_for_timeout),
                                    limit_seconds = limit.as_secs(),
                                    "per-file timeout; marking failed and continuing"
                                );
                                Err((TIMED_OUT_MESSAGE.to_string(), limit.as_secs_f64() * 1000.0))
                            }
                        }
                    };
                    let tagged = match outcome {
                        Ok(t) => t,
                        Err((message, total_ms)) => {
                            TaggedFile {
                                total_ms,
                                failed: true,
                                error_message: Some(message),
                                file_ref: None,
                                ..TaggedFile::bare(&file_for_failure)
                            }
                        }
                    };
                    let mut tagged = tagged;
                    #[cfg(test)]
                    if tagged.path.file_name().is_some_and(|name| name == "fileid-test-worker-thread.txt") {
                        tagged.camera_model = std::thread::current().name().map(str::to_owned);
                    }
                    if tagged.failed && !tagged.failure_is_transient {
                        tagged.failure_is_transient = transient
                            || retrying
                            || coord.is_cancelled()
                            || coord.is_gpu_dead()
                            || !crate::pipeline::catch_up::failure_is_about_the_file(&tagged.path);
                    }
                    let publish = twin_hash.filter(|_| !tagged.reuse_twin).map(|hash| {
                        (hash, !tagged.failed && tagged.tags_evaluated)
                    });
                    if tx.send(tagged).await.is_err() {
                        break;
                    }
                    if let Some((hash, ok)) = publish {
                        twins.publish(hash, ok);
                    }
                    files_done += 1;
                    if files_done % YIELD_AFTER == 0 {
                        fileid_rt::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                }
            };
            // Workers run on their own thread: CPU/GPU work on the runtime's threads stalled IPC, cancel and progress on low-core machines.
            let runtime = runtime.clone();
            let spawned = std::thread::Builder::new().name(format!("fileid-tag-{worker_idx}")).spawn(move || {
                crate::platform::set_worker_background_priority();
                runtime.block_on(worker);
            });
            match spawned {
                Ok(_) => workers_started += 1,
                Err(error) => fileid_log::warn!("fileid-tag-{worker_idx} failed to spawn ({error}); continuing with fewer workers"),
            }
        }
        if workers_started == 0 {
            fileid_log::error!("[TAGGING] no analysis worker could start; stopping the scan");
            self.coordinator.request_cancel();
        }

        drop(out_tx);
        (out_rx, decoder_join)
    }
}

#[derive(Clone)]
struct WorkerModels {
    models: Arc<ModelStack>,
    vision_sem: Arc<Semaphore>,
    clip_sem: Arc<Semaphore>,
}

fn worker_models(models: Arc<ModelStack>) -> WorkerModels {
    // Caps come from the pool size the models were loaded with, never a fresh resolve_pool_size call: its live memory probe can flip after loading and silently issue 1 permit against a 4-session pool.
    let pool_size = models.pool_size.max(1);
    // One permit per session lets excess workers await the async semaphore instead of blocking on a session's mutex.
    let vision_cap = pool_size.min(VISION_CONCURRENCY);
    let clip_cap = CLIP_CONCURRENCY;
    fileid_log::info!(
        backend = if models.apple_scan { "apple-adapters (MLX, Vision) with fileid-nn fallbacks" } else { crate::models::runtime::inference_backend() },
        pool_size,
        vision_cap,
        clip_cap,
        "[TAGGING] inference concurrency caps"
    );
    WorkerModels {
        models,
        vision_sem: Arc::new(Semaphore::new(vision_cap)),
        clip_sem: Arc::new(Semaphore::new(clip_cap)),
    }
}

/// Settles a copy waiting on its image's first copy: `Ready` when the owner's analysis can be copied, otherwise reads and decodes the copy now. `None` means the scan was cancelled.
async fn settle_twin(
    mut predecoded: PreDecoded,
    twins: &Arc<TwinRegistry>,
    waiters: &Arc<TwinWaiters>,
    coord: &ScanCoordinator,
    budget: &Arc<PredecodeBudget>,
    legacy: bool,
    patience: Duration,
) -> Option<PreDecoded> {
    let mut reclaims = 0;
    loop {
        let TwinClaim::Pending(notify) = &predecoded.twin else {
            return Some(predecoded);
        };
        let hash = predecoded.content_hash.expect("a pending twin claim carries a hash");
        let outcome = match twins.settled(&hash, notify) {
            Some(ok) => Some(ok),
            None => match waiters.enter() {
                Some(_waiting) => fileid_rt::select! {
                    ok = twins.wait(&hash, notify) => Some(ok),
                    _ = fileid_rt::time::sleep(patience) => None,
                    _ = coord.wait_cancelled() => return None,
                },
                // Every other worker is waiting already: analyze unshared and
                // stay free for the owner.
                None => None,
            },
        };
        if outcome == Some(true) {
            predecoded.twin = TwinClaim::Ready;
            return Some(predecoded);
        }
        // The owner failed: claim again, so one of the remaining copies
        // becomes the owner. The owner is only slow: analyze unshared.
        reclaims += 1;
        let share = (outcome.is_some() && reclaims <= TWIN_RECLAIM_LIMIT).then(|| twins.clone());
        let file = predecoded.file;
        let fallback = file.clone();
        let (coord, budget) = (coord.clone(), budget.clone());
        let decoded = fileid_rt::task::spawn_blocking(move || {
            let _thread_guard = DecoderThreadGuard::enter();
            predecode_one(file, &coord, &budget, legacy, share.as_deref(), false)
        })
        .await;
        predecoded = match decoded {
            Ok(Some(item)) => item,
            Ok(None) => return None,
            Err(_) => PreDecoded::failed(fallback, "the file could not be read (decoder error)"),
        };
    }
}

/// One unit of work between the decoder pool and the workers. `decoded` is `Err(_)` when the file couldn't be opened or decoded (the worker emits a failed row so the DB records the file); `None` for kinds that are not decoded.
pub struct PreDecoded {
    pub file: DiscoveredFile,
    pub decoded: Option<crate::util::error::Result<(Vec<u8>, u32, u32)>>,
    /// `None` on non-doc kinds, online-only files and extraction failures.
    pub doc_text: Option<String>,
    /// Empty for non-audio kinds, online-only files and extraction failures.
    pub audio_tags: Vec<(String, Option<f32>)>,
    pub content_hash: Option<[u8; 32]>,
    pub legacy_hashes: Option<LegacyHashes>,
    pub exif: Option<ExifFields>,
    pub twin: TwinClaim,
    /// The frame's perceptual hash, when the decoder kept only that and `decoded` holds an empty frame of its size.
    pub phash: Option<i64>,
    budget: Option<PredecodeBudgetGuard>,
    #[cfg_attr(not(all(target_os = "macos", feature = "apple-adapters")), allow(dead_code))]
    mac: Option<MacFrame>,
}

#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
#[path = "tagging_mac.rs"]
mod mac;
#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
type MacFrame = mac::Frame;
#[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
enum MacFrame {}

impl PreDecoded {
    fn unread(file: DiscoveredFile) -> Self {
        Self { decoded: None, ..Self::failed(file, "") }
    }

    fn failed(file: DiscoveredFile, message: &str) -> Self {
        Self {
            file,
            decoded: Some(Err(format_err!(message.to_string()))),
            doc_text: None,
            audio_tags: Vec::new(),
            content_hash: None,
            legacy_hashes: None,
            exif: None,
            twin: TwinClaim::None,
            phash: None,
            budget: None,
            mac: None,
        }
    }
}

/// Read-ahead once RAM++ runs on fileid-nn, the scan's slowest stage: the decoders keep any budget full, so 768 MB of
/// frames waited for a session and set the peak footprint. 512 MB cut the peak 500–700 MB at the same wall time; 384 MB
/// was 0.3–1.3 s slower and 192 MB 4–6 s (DECISIONS 2026-12-10).
const CPU_RAM_PLUS_PREDECODE_BYTES: usize = 512 * 1024 * 1024;

/// Only Windows has an inline OCR that reads a scan's frame (`shell::ocr`); elsewhere it returns empty text.
const OCR_READS_PIXELS: bool = cfg!(windows);

/// Byte-weighted read-ahead budget: decoders reserve their heap peak (the full capacity for an uncertain codec) before any full-frame allocation, then shrink to retained RGB bytes.
struct PredecodeBudget {
    capacity: AtomicUsize,
    used: Mutex<usize>,
    freed: crate::util::sync::Condvar,
    /// Set once the workers' models are loaded and none of them reads pixels: decoders then keep a JPEG's perceptual
    /// hash instead of its frame.
    frames_unread: AtomicBool,
}

impl PredecodeBudget {
    fn new(capacity: usize) -> Arc<Self> {
        Arc::new(Self {
            capacity: AtomicUsize::new(capacity),
            used: Mutex::new(0),
            freed: crate::util::sync::Condvar::new(),
            frames_unread: AtomicBool::new(false),
        })
    }

    fn frames_unread(&self) {
        self.frames_unread.store(true, Ordering::Release);
    }

    fn only_phash_wanted(&self) -> bool {
        self.frames_unread.load(Ordering::Acquire)
    }

    /// Lowers the capacity to at most `bytes`; frames already reserved keep theirs, and new reservations wait until
    /// the total fits again.
    fn limit(&self, bytes: usize) {
        self.capacity.fetch_min(bytes, Ordering::AcqRel);
    }

    /// Blocks the decoder thread until `bytes` fit; a frame larger than the budget clamps to capacity so it is admitted alone instead of deadlocking. `None` if the scan is cancelled.
    fn acquire(
        self: &Arc<Self>,
        bytes: usize,
        coord: &ScanCoordinator,
    ) -> Option<PredecodeBudgetGuard> {
        let mut used = self.used.lock();
        // Clamped on every pass: a limit set while this decoder waits (RAM++ loading on the CPU) would otherwise leave a
        // whole-budget request above the capacity forever and hang the scan.
        let bytes = loop {
            if coord.is_cancelled() {
                return None;
            }
            let capacity = self.capacity();
            let bytes = bytes.min(capacity);
            if used.checked_add(bytes).is_some_and(|total| total <= capacity) {
                break bytes;
            }
            used = self.freed.wait_timeout(used, std::time::Duration::from_millis(100)).0;
        };
        if coord.is_cancelled() {
            return None;
        }
        *used += bytes;
        Some(PredecodeBudgetGuard {
            budget: self.clone(),
            bytes,
        })
    }

    fn capacity(&self) -> usize {
        self.capacity.load(Ordering::Acquire)
    }

    fn release(&self, bytes: usize) {
        let mut used = self.used.lock();
        *used = used.saturating_sub(bytes);
        self.freed.notify_all();
    }
}

struct PredecodeBudgetGuard {
    budget: Arc<PredecodeBudget>,
    bytes: usize,
}

impl PredecodeBudgetGuard {
    fn shrink_to(&mut self, bytes: usize) -> bool {
        let bytes = bytes.min(self.budget.capacity());
        if bytes > self.bytes {
            return false;
        }
        let released = self.bytes - bytes;
        self.bytes = bytes;
        self.budget.release(released);
        true
    }
}

impl Drop for PredecodeBudgetGuard {
    fn drop(&mut self) {
        self.budget.release(self.bytes);
    }
}

fn decode_reserved<T>(
    budget: &Arc<PredecodeBudget>,
    bytes: usize,
    coord: &ScanCoordinator,
    decode: impl FnOnce() -> crate::util::error::Result<T>,
) -> Option<(crate::util::error::Result<T>, PredecodeBudgetGuard)> {
    let guard = budget.acquire(bytes, coord)?;
    Some((decode(), guard))
}

/// Runs `future` on the calling thread until it finishes or the scan is cancelled (`None`); needs no runtime.
fn wait_unless_cancelled<T>(coord: &ScanCoordinator, future: impl std::future::Future<Output = T>) -> Option<T> {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::task::Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = std::task::Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    let mut cancelled = std::pin::pin!(coord.wait_cancelled());
    loop {
        if cancelled.as_mut().poll(&mut context).is_ready() {
            return None;
        }
        if let std::task::Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return Some(value);
        }
        std::thread::park();
    }
}

/// Decoder-pool worker: a sync OS thread so blocking decode doesn't tie up the runtime threads.
fn run_decoder_thread(
    rx: crate::util::mpmc::Receiver<DiscoveredFile>,
    tx: crate::util::mpmc::Sender<PreDecoded>,
    coord: ScanCoordinator,
    budget: Arc<PredecodeBudget>,
    legacy: bool,
    twins: Arc<TwinRegistry>,
) {
    let _thread_guard = DecoderThreadGuard::enter();
    loop {
        if coord.is_cancelled() {
            return;
        }
        let Some(Ok(file)) = wait_unless_cancelled(&coord, rx.recv()) else {
            return;
        };
        // Trace-gated forensics: a native crash never reaches the log as a Rust panic, so the last "decode start" lines name the in-flight victims.
        fileid_log::trace!(
            path = %crate::platform::redact_path_for_log(&file.path),
            kind = ?file.kind,
            size = file.size_bytes,
            "decode start"
        );
        let fallback = file.clone();
        let item = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            predecode_one(file, &coord, &budget, legacy, Some(&twins), true)
        })) {
            Ok(Some(item)) => item,
            Ok(None) => return,
            Err(_) => {
                fileid_log::error!(
                    path = %crate::platform::redact_path_for_log(&fallback.path),
                    "decoder panicked on a file; recording it as failed and continuing"
                );
                PreDecoded::failed(fallback, "the file could not be read (decoder error)")
            }
        };
        // A copy waits behind an owner still decoding on another thread; the owner brings its copies once queued. An owner whose decode panicked lets go, so its copies analyse themselves.
        let owned = OWNED_TWIN.take();
        if let Some(hash) = owned.filter(|_| !matches!(item.twin, TwinClaim::Owner)) {
            twins.publish(hash, false);
        }
        let item = match (&item.twin, item.content_hash) {
            (TwinClaim::Pending(_), Some(hash)) => twins.hold(&hash, item),
            _ => Some(item),
        };
        if let Some(item) = item {
            let Some(Ok(())) = wait_unless_cancelled(&coord, tx.send(item)) else {
                return;
            };
        }
        for follower in owned.map(|hash| twins.owner_queued(&hash)).unwrap_or_default() {
            let Some(Ok(())) = wait_unless_cancelled(&coord, tx.send(follower)) else {
                return;
            };
        }
    }
}

thread_local! {
    static OWNED_TWIN: std::cell::Cell<Option<[u8; 32]>> = const { std::cell::Cell::new(None) };
}

/// A decoder's owner collects its copies until queued; a worker's owner is already running.
fn claim_twin(twins: &TwinRegistry, hash: [u8; 32], from_decoder: bool) -> TwinClaim {
    if !from_decoder {
        return twins.claim(hash);
    }
    let claim = twins.claim_queued(hash);
    if matches!(claim, TwinClaim::Owner) {
        OWNED_TWIN.set(Some(hash));
    }
    claim
}

/// `None` means the scan was cancelled while waiting for decode budget.
fn predecode_one(
    file: DiscoveredFile,
    coord: &ScanCoordinator,
    budget: &Arc<PredecodeBudget>,
    legacy: bool,
    twins: Option<&TwinRegistry>,
    from_decoder: bool,
) -> Option<PreDecoded> {
    #[cfg(test)]
    assert!(
        file.path.file_name().is_none_or(|name| name != "fileid-test-decoder-panic"),
        "injected decoder panic"
    );
    if file.moved_from_known_row {
        return Some(PreDecoded::unread(file));
    }
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    if mac::enabled() {
        let _ = (coord, budget);
        return Some(mac::predecode(file, legacy, twins, from_decoder));
    }
    {
        let decode_started = Instant::now();

        let mut file_bytes = None;
        let mut content_hash = None;
        let mut legacy_hashes = None;
        let mut exif_data = None;
        // EXIF block read once here for camera, place and date, then handed to the decoder for orientation and colour space.
        let mut primary_exif = None;
        // Front of a file too large to pre-read: its EXIF, then its decode reservation, from one read.
        let mut image_head = None;

        if !file.online_only {
            match file.kind {
                FileKind::Image
                    if file.size_bytes <= crate::util::content_hash::FULL_HASH_MAX_BYTES =>
                {
                    if let Ok(mut f) = open_image_file(&file.path) {
                        // Bounded pre-read: capacity is capped at the 16 MB full-hash window and try_reserve_exact turns a rare allocation failure into a per-file skip instead of an abort() that would kill the whole engine.
                        let cap = (file.size_bytes as usize)
                            .min(crate::util::content_hash::FULL_HASH_MAX_BYTES as usize);
                        let mut bytes = Vec::new();
                        if bytes.try_reserve_exact(per_file_capacity(cap)).is_ok()
                            && std::io::Read::read_to_end(&mut f, &mut bytes).is_ok()
                        {
                            // A successful read always yields Some(_), so non-EXIF formats record an explicit no-EXIF result.
                            let read = read_primary_exif(&bytes);
                            exif_data = Some(read.fields.clone().unwrap_or((None, None, None, None)));
                            primary_exif = Some(read);
                            content_hash = Some(sha256_bytes(&bytes));
                            legacy_hashes = legacy.then(|| LegacyHashes::of_full_bytes(&bytes));
                            file_bytes = Some(bytes);
                        }
                    }
                }
                FileKind::Image => {
                    // Over-cap image (huge RAW/TIFF/PSD or a crafted/sparse file): never read into a Vec (12 decoder threads would OOM, and a bogus size aborts). Hash via the bounded composite and leave file_bytes = None so decode_image_sync mmaps it. EXIF parses from a bounded head read since there is no later fallback.
                    (content_hash, legacy_hashes) = composite_hashes(&file, legacy);
                    image_head = read_image_head(&file.path).ok();
                    exif_data = image_head.as_deref().map(exif_of_head);
                }
                // Doc / PDF / Audio share the single-read pattern when the file fits the 16 MB full-hash window: one buffer feeds SHA-256 and the extractor. Larger files use the composite hash + path-based extractor, bounding peak memory at one file.
                FileKind::Doc | FileKind::Pdf | FileKind::Audio
                    if file.size_bytes <= crate::util::content_hash::FULL_HASH_MAX_BYTES =>
                {
                    if let Ok(mut f) = open_image_file(&file.path) {
                        let mut bytes = Vec::with_capacity((file.size_bytes as usize).min(MAX_PREALLOC_BYTES));
                        if std::io::Read::read_to_end(&mut f, &mut bytes).is_ok() {
                            content_hash = Some(sha256_bytes(&bytes));
                            legacy_hashes = legacy.then(|| LegacyHashes::of_full_bytes(&bytes));
                            file_bytes = Some(bytes);
                        }
                    }
                }
                FileKind::Video => {
                    (content_hash, legacy_hashes) = composite_hashes(&file, legacy);
                    exif_data = video_capture_fields(&file.path);
                }
                // Over-cap Doc/Pdf/Audio and Other: compute the rename-heal hash here via the bounded composite so the async worker never re-opens the file as blocking IO.
                _ => (content_hash, legacy_hashes) = composite_hashes(&file, legacy),
            }
        }

        let mut phash = None;
        // Reserve before every full-frame allocation. Header-probeable images charge source buffer plus final RGB and HEIC/HEIF its `ispe` extent times the OS fallback's peak; large/path-backed or unsupported images (incl. HEIC without a readable `ispe`) and videos take the whole budget exclusively, bounding the unaccounted BGRA/RGB peak to one decoder. The guard shrinks to retained RGB after success.
        let mut budget_guard = None;

        // Only a full SHA-256 of an image is a shareable identity; a ready twin needs no frame.
        let twin = match (content_hash, file.kind, twins) {
            (Some(hash), FileKind::Image, Some(twins))
                if twin_reuse_enabled()
                    && !file.online_only
                    && file.size_bytes <= crate::util::content_hash::FULL_HASH_MAX_BYTES =>
            {
                claim_twin(twins, hash, from_decoder)
            }
            _ => TwinClaim::None,
        };
        // A copy of an image being analyzed right now isn't decoded either; the worker waits for the owner and decodes only on failure.
        let awaits_twin = matches!(twin, TwinClaim::Ready | TwinClaim::Pending(_));

        // Cloud placeholders: never read content (reading hydrates the file, a surprise network download); emit a metadata-only row like an unsupported kind.
        let mut decoded = if file.online_only || awaits_twin {
            None
        } else {
            match file.kind {
                FileKind::Image => {
                    let only_phash = budget.only_phash_wanted();
                    let reservation = raw_preview_reservation_with(&file.path, file_bytes.as_deref(), only_phash)
                        .or_else(|| match (&file_bytes, &image_head) {
                            (None, Some(head)) => scaled_jpeg_reservation_of_head(head),
                            _ => scaled_jpeg_reservation_for(&file.path, file_bytes.as_deref()),
                        })
                        .or_else(|| file_bytes.as_deref().and_then(probe_image_decode_reservation_bytes))
                        .or_else(|| heif_decode_reservation_for(&file.path, file_bytes.as_deref().or(image_head.as_deref())))
                        .unwrap_or_else(|| budget.capacity());
                    drop(image_head.take());
                    let has_camera = exif_data.as_ref().is_some_and(|(camera, ..)| camera.is_some());
                    let decode = || decode_image_sync_with(&file.path, file_bytes.as_deref(), primary_exif.as_ref());
                    let (result, guard) = if only_phash {
                        let guard = budget.acquire(reservation, coord)?;
                        let (decoded, hashed) = decode_image_phash_with(&file.path, file_bytes.as_deref(), primary_exif.as_ref());
                        // The worker's OCR gate with no tags (no model makes any): a frame it would read is decoded whole.
                        match (decoded, hashed) {
                            (Ok((_, w, h)), Some(_)) if shell::ocr::READS_PIXELS && ocr_gate(&file.path, &[], w, h, has_camera) => {
                                drop(guard);
                                let full_reservation = raw_preview_reservation_for(&file.path, file_bytes.as_deref())
                                    .unwrap_or(reservation);
                                decode_reserved(budget, full_reservation, coord, decode)?
                            }
                            (decoded, hashed) => {
                                phash = hashed;
                                (decoded, guard)
                            }
                        }
                    } else {
                        decode_reserved(budget, reservation, coord, decode)?
                    };
                    budget_guard = Some(guard);
                    Some(result)
                }
                FileKind::Video => {
                    // Media Foundation negotiates a <=1280px RGB32 working frame; the bounded fallback rejects native BGRA + RGB peaks above this shared reservation before allocating.
                    let (result, guard) = decode_reserved(
                        budget,
                        crate::shell::video::VIDEO_DECODE_RESERVATION_BYTES,
                        coord,
                        || decode_video_keyframe_sync(&file.path),
                    )?;
                    // Without a frame decoder the video is still catalogued; the skip-set video gate backfills it later.
                    if result.is_err() && !video_frames_available() {
                        None
                    } else {
                        budget_guard = Some(guard);
                        Some(result)
                    }
                }
                // A 3D `.obj` renders to RGB for CLIP. A render failure is not a file failure (the model still groups under 3D Models/), so Err maps to None; non-obj 3D formats produce no frame.
                FileKind::Model => {
                    let is_obj = file
                        .path
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("obj"));
                    if is_obj {
                        let (result, guard) = decode_reserved(
                            budget,
                            budget.capacity(),
                            coord,
                            || crate::pipeline::obj_render::render_obj_to_rgb(&file.path),
                        )?;
                        match result {
                            Ok(frame) => {
                                budget_guard = Some(guard);
                                Some(Ok(frame))
                            }
                            Err(_) => None,
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            }
        };
        if decoded.is_some() {
            STATS_DECODE_US.fetch_add(decode_started.elapsed().as_micros() as u64, Ordering::Relaxed);
            STATS_DECODED_FILES.fetch_add(1, Ordering::Relaxed);
        }
        // Doc text is extracted on the decoder thread (cheap I/O), reusing file_bytes (≤ 16 MB) when pre-read, else the extractor opens the path.
        let doc_text = if file.online_only {
            None
        } else {
            match file.kind {
                FileKind::Doc | FileKind::Pdf => {
                    crate::pipeline::doc_extract::extract_owned(&file.path, file_bytes.take())
                        .ok()
                        .flatten()
                }
                FileKind::Other => crate::pipeline::archive_names::list(&file.path),
                _ => None,
            }
        };
        // Audio container metadata via fileid-audio; reuses file_bytes when present.
        let audio_tags = if file.online_only {
            Vec::new()
        } else {
            match file.kind {
                FileKind::Audio => {
                    crate::pipeline::audio_meta::extract(&file.path, file_bytes.as_deref())
                }
                _ => Vec::new(),
            }
        };
        // Video, WIC and OBJ frames come from decoders without a pixel check of
        // their own; every consumer downstream indexes by w*h*3.
        if let Some(Ok((rgb, w, h))) = &decoded {
            let expected = (*w as usize).checked_mul(*h as usize).and_then(|p| p.checked_mul(3));
            if *w == 0 || *h == 0 || phash.is_none() && expected != Some(rgb.len()) {
                decoded = Some(Err(format_err!("decoder returned a {w}x{h} frame of {} bytes", rgb.len())));
            }
        }
        let frame_bytes = match &decoded {
            Some(Ok((rgb, _, _))) => rgb.len(),
            _ => 0,
        };
        if frame_bytes > 0 {
            let covered = budget_guard
                .as_mut()
                .is_some_and(|guard| guard.shrink_to(frame_bytes));
            if !covered {
                decoded = Some(Err(format_err!(
                    "decoded frame exceeded its pre-allocation reservation"
                )));
                budget_guard = None;
            }
        } else {
            // Decode failed or produced no frame: release any pre-decode reservation immediately.
            budget_guard = None;
        }
        Some(PreDecoded {
            file,
            decoded,
            doc_text,
            audio_tags,
            content_hash,
            legacy_hashes,
            exif: exif_data,
            twin,
            phash,
            budget: budget_guard,
            mac: None,
        })
    }
}

/// macOS gets video frames only from AVFoundation in the Mac app's engine or FileID's optional FFmpeg runtime; Windows (Media Foundation) always has a decoder.
#[cfg(all(not(windows), not(target_os = "linux")))]
pub(crate) fn video_frames_available() -> bool {
    cfg!(all(target_os = "macos", feature = "apple-adapters")) || crate::commands::ffmpeg_runtime_available() || crate::commands::media_frames_available()
}
#[cfg(windows)]
pub(crate) fn video_frames_available() -> bool {
    true
}
/// Linux decodes through the bundled FFmpeg runtime or a system `ffmpeg`; with neither, videos are catalogued without a frame instead of stored as failed rows.
#[cfg(target_os = "linux")]
pub(crate) fn video_frames_available() -> bool {
    crate::commands::ffmpeg_runtime_available() || executable_on_path("ffmpeg") || crate::commands::media_frames_available()
}
#[cfg(target_os = "linux")]
fn executable_on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
}

/// A photo or video with no embedded capture date takes the one in its Google Takeout sidecar.
fn use_takeout_capture_date(tagged: &mut TaggedFile) {
    if tagged.captured_from_exif || !matches!(tagged.kind, FileKind::Image | FileKind::Video) {
        return;
    }
    if let Some(captured) = crate::util::takeout_sidecar::capture_unix(&tagged.path) {
        tagged.created_unix = Some(captured);
        tagged.captured_from_exif = true;
    }
}

/// Per-file ML body over a pre-decoded image or keyframe: face detect → embed, CLIP embed, dHash, EXIF, each gated on its semaphore and the model being installed. A failing stage is non-fatal (field = None, `failed=0`); only image decode failure marks the row failed.
async fn process_file_predecoded(
    predecoded: PreDecoded,
    models: &Arc<ModelStack>,
    vision_sem: &Arc<Semaphore>,
    clip_sem: &Arc<Semaphore>,
    worker_idx: usize,
    coord: &ScanCoordinator,
) -> TaggedFile {
    // `_budget` keeps the byte-budget reservation alive until this function returns.
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    if predecoded.mac.is_some() {
        let _ = (vision_sem, clip_sem, coord);
        return mac::process(predecoded, models, worker_idx).await;
    }
    let PreDecoded { file, decoded, doc_text, audio_tags, content_hash, legacy_hashes, exif, twin, phash, budget: _budget, mac: _ } =
        predecoded;
    let file = &file;
    let started = Instant::now();
    let mut tagged = TaggedFile::bare(file);

    // Content identity for rename/move heal comes from the decoder, so this async worker never re-opens the file; cloud placeholders stay None so an online-only file is never hydrated.
    if !file.online_only {
        tagged.content_hash = content_hash;
        tagged.legacy_hashes = legacy_hashes;
    }

    // Doc text was pulled on the decoder thread; a RAKE-style keyword extractor yields auto tag chips and the text is stashed for doc_text/doc_fts.
    // The doc stage "ran" iff extraction was attempted (a non-placeholder doc-kind input); the dbwriter keys its stale doc_text/doc_fts DELETE on it so empty re-extractions clear phantom FTS hits.
    tagged.doc_stage_ran = (matches!(file.kind, FileKind::Doc | FileKind::Pdf)
        || (file.kind == FileKind::Other
            && file.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))))
        && !file.online_only;
    // The content-derivation stage ran iff doc-text extraction was attempted or a model render; persisted to text_stage_done so the BGE and model-CLIP carve-outs stop re-walking files that can never embed.
    tagged.text_stage_done =
        tagged.doc_stage_ran || (matches!(file.kind, FileKind::Model) && !file.online_only);
    if let Some(text) = doc_text
        && !text.trim().is_empty() {
            let keywords = if file.kind == FileKind::Other { Vec::new() } else { crate::util::keywords::extract(&text) };
            for (label, score) in keywords {
                tagged.tags.push((label, Some(score)));
            }
            // BGE-small embedding is sync inference on a session pool, so it runs on the blocking pool: on an async worker each waiting doc would pin a runtime thread and starve IPC. Skipped when BGE isn't installed.
            if !coord.is_gpu_dead() && models.bge_text.is_some() && file.kind != FileKind::Other {
                let (embed_models, embed_text) = (models.clone(), text.clone());
                let embedded = fileid_rt::task::spawn_blocking(move || {
                    embed_models.bge_text.as_ref().map(|bge| crate::models::checkout(bge, worker_idx).embed(&embed_text))
                })
                .await
                .unwrap_or_else(|join| Some(Err(format_err!("BGE embedding task failed: {join}"))));
                if let Some(result) = embedded {
                    match result {
                        Ok(emb) => tagged.text_embedding = Some(emb),
                        Err(err) => {
                            if error_has_device_removed_marker(&err) {
                                if coord.mark_gpu_dead() {
                                    fileid_log::error!(?err, "[GPU-TDR] BGE device-removed; cancelling scan");
                                }
                            } else {
                                fileid_log::warn!(?err, "BGE embed failed");
                            }
                        }
                    }
                }
            }
            tagged.doc_text = Some(text);
        }

    // Audio metadata becomes tag chips; score=None since these are facts, not model probabilities.
    tagged.tags.extend(audio_tags);

    if file.kind == FileKind::Video
        && let Some(captured) = exif.as_ref().and_then(|fields| fields.3)
    {
        tagged.created_unix = Some(captured);
        tagged.captured_from_exif = true;
    }

    // A byte-identical image already analyzed: keep the file's own EXIF, year and camera chips and let the writer copy the twin's rows.
    let reuse = matches!(twin, TwinClaim::Ready);
    if reuse && matches!(file.kind, FileKind::Image) {
        if let Some((cam, lat, lon, captured)) = exif {
            tagged.camera_model = cam;
            tagged.location_lat = lat;
            tagged.location_lon = lon;
            if let Some(captured) = captured {
                tagged.created_unix = Some(captured);
                tagged.captured_from_exif = true;
            }
        }
        push_enriched_extras(&mut tagged);
        tagged.reuse_twin = true;
        tagged.total_ms = started.elapsed().as_secs_f64() * 1000.0;
        STATS_TWIN_REUSED.fetch_add(1, Ordering::Relaxed);
        record_stage(&STATS_TOTAL_US, started);
        maybe_emit_stats();
        return tagged;
    }

    // Once the GPU is marked dead (TDR or device removed), the ML pipeline is skipped for the rest of the process.
    // failed=true: the file never reached the ML stages and the skip-set only skips failed=0 rows, so the next scan re-processes it.
    if coord.is_gpu_dead() {
        // Only files that need the skipped GPU stages (images, videos, .obj models) are marked failed for retry; Doc/Pdf/Audio already finished CPU-only extraction.
        let needed_gpu = matches!(file.kind, FileKind::Image | FileKind::Video | FileKind::Model);
        tagged.failed = needed_gpu;
        if needed_gpu {
            tagged.error_message = Some(
                "GPU device removed mid-scan; file not processed (will retry next scan)".into(),
            );
        } else {
            // Doc/Audio finished CPU-only extraction before the GPU died: mark the set authoritative, else the dbwriter drops the tags and failed=false strands the row in the skip-set.
            tagged.tags_evaluated = true;
        }
        tagged.total_ms = started.elapsed().as_secs_f64() * 1000.0;
        return tagged;
    }

    // Decode happened upstream; an image-decode failure emits a failed row so the DB records the file and the next scan retries it.
    perf_trace("image_decode_start", &file.path, 0.0);
    let image_source: Option<(Vec<u8>, u32, u32)> = match decoded {
        Some(Ok(t)) => Some(t),
        Some(Err(err)) => {
            fileid_log::warn!(?err, path = %crate::platform::redact_path_for_log(&file.path), "image decode failed");
            tagged.failed = true;
            tagged.error_message = Some(decode_failure_message(&err).to_string());
            None
        }
        None => None,
    };
    perf_trace("image_decode_done", &file.path, started.elapsed().as_secs_f64() * 1000.0);

    let mut ram_plus_ran = false;
    let mut defer_ram = false;
    if let Some((rgb, w, h)) = image_source {
        tagged.image_width = w;
        tagged.image_height = h;
        {
            let megapixels = (w as f64 * h as f64) / 1_000_000.0;
            let res_score = (megapixels / 50.0).min(1.0);
            let size_score = (file.size_bytes as f64 / (100.0 * 1024.0 * 1024.0)).min(1.0);
            tagged.aesthetic = Some(size_score * 0.5 + res_score * 0.5);
        }
            if matches!(file.kind, FileKind::Image) {
                let exif_started = Instant::now();
                if let Some((cam, lat, lon, captured)) = exif {
                    tagged.camera_model = cam;
                    tagged.location_lat = lat;
                    tagged.location_lon = lon;
                    if let Some(captured) = captured {
                        tagged.created_unix = Some(captured);
                        tagged.captured_from_exif = true;
                    }
                }
                record_stage(&STATS_EXIF_US, exif_started);
                perf_trace("exif_done", &file.path, exif_started.elapsed().as_secs_f64() * 1000.0);
            }

                let dhash_started = Instant::now();
                tagged.phash = Some(phash.unwrap_or_else(|| compute_dhash(&rgb, w as usize, h as usize)));
                record_stage(&STATS_DHASH_US, dhash_started);
                perf_trace("dhash_done", &file.path, dhash_started.elapsed().as_secs_f64() * 1000.0);

                // Short-circuit GPU stages after a device-removed: new work against a dead GPU wedges the system when TDR fires.
                let face_cap = face_max_per_image();
                let gpu_alive = !coord.is_gpu_dead();
                if gpu_alive
                && let (Some(scrfd_pool), Some(arcface_pool)) = (&models.scrfd, &models.arcface) {
                    let vwait = Instant::now();
                    let permit = vision_sem.acquire().await;
                    STATS_VISION_WAIT_US.fetch_add(vwait.elapsed().as_micros() as u64, Ordering::Relaxed);
                    let vision_started = Instant::now();
                    if permit.is_ok() && !coord.is_gpu_dead() {
                        let scrfd_started = Instant::now();
                        let detections = YuNet::detect_shared(scrfd_pool, worker_idx, &rgb, w, h);
                        perf_trace("scrfd_done", &file.path, scrfd_started.elapsed().as_secs_f64() * 1000.0);
                        let arcface_started = Instant::now();
                        match detections {
                            Ok(dets) => {
                                let mut candidates: Vec<FaceCandidate> = dets
                                    .into_iter()
                                    .enumerate()
                                    .filter_map(|(ordinal, detection)| {
                                        let quality = face_geometry::validate_face_geometry(&detection, w, h)?;
                                        let bbox_xywh = [
                                            detection.bbox[0],
                                            detection.bbox[1],
                                            (detection.bbox[2] - detection.bbox[0]).max(0.0),
                                            (detection.bbox[3] - detection.bbox[1]).max(0.0),
                                        ];
                                        Some(FaceCandidate {
                                            ordinal,
                                            detection,
                                            bbox_xywh,
                                            quality,
                                        })
                                    })
                                    .collect();
                                prioritize_face_candidates(&mut candidates, face_cap);

                                for candidate in candidates {
                                    if coord.is_gpu_dead() || tagged.faces.len() >= face_cap {
                                        break;
                                    }
                                    let FaceCandidate {
                                        detection,
                                        bbox_xywh,
                                        quality,
                                        ..
                                    } = candidate;
                                    // Aligned 112×112 (5-pt similarity to the ArcFace template) for SFace; plain bbox crop if the landmark fit is degenerate.
                                    let crop = face_align::align_112(
                                        &rgb,
                                        w,
                                        h,
                                        &detection.landmarks,
                                    )
                                    .or_else(|| crop_and_resize_face(&rgb, w, h, &bbox_xywh));
                                    if let Some(crop) = crop {
                                        let embed_result = {
                                            let mut a = crate::models::checkout(arcface_pool, worker_idx);
                                            a.embed(&crop).map(|embedding| (embedding, a.model_version().to_owned()))
                                        };
                                        match embed_result {
                                            Ok((emb, embedding_model)) => {
                                                let pose = face_geometry::estimate_pose(&detection.landmarks);
                                                let img_area = (w as f32) * (h as f32);
                                                let area_fraction = if img_area > 0.0 {
                                                    (bbox_xywh[2] * bbox_xywh[3]) / img_area
                                                } else {
                                                    0.0
                                                };
                                                let min_dim_px = bbox_xywh[2].min(bbox_xywh[3]);
                                                tagged.faces.push(DetectedFace {
                                                    bbox: bbox_xywh,
                                                    embedding: emb,
                                                    embedding_model: Some(embedding_model),
                                                    roll: pose.roll,
                                                    yaw: pose.yaw,
                                                    pitch: pose.pitch,
                                                    quality,
                                                    excluded: face_is_excluded(
                                                        pose.yaw,
                                                        pose.pitch,
                                                        area_fraction,
                                                        min_dim_px,
                                                    ),
                                                    crop_rgb_112: Some(crop),
                                                });
                                            }
                                            Err(err) => {
                                                if error_has_device_removed_marker(&err) {
                                                    if coord.mark_gpu_dead() {
                                                        fileid_log::error!(?err, "[GPU-TDR] SFace device-removed; cancelling scan");
                                                    }
                                                    break;
                                                }
                                                fileid_log::warn!(?err, "SFace embed failed");
                                            }
                                        }
                                    }
                                }
                            }
                            Err(err) => {
                                if error_has_device_removed_marker(&err) {
                                    if coord.mark_gpu_dead() {
                                        fileid_log::error!(?err, "[GPU-TDR] SCRFD device-removed; cancelling scan");
                                    }
                                } else {
                                    fileid_log::warn!(?err, "SCRFD detect failed");
                                }
                            }
                        }
                        perf_trace("arcface_done", &file.path, arcface_started.elapsed().as_secs_f64() * 1000.0);
                    }
                    tagged.vision_ms = vision_started.elapsed().as_secs_f64() * 1000.0;
                    STATS_VISION_US.fetch_add(vision_started.elapsed().as_micros() as u64, Ordering::Relaxed);
                }
                // The face stage ran iff the GPU was alive at entry, the models were loaded and the GPU did not die mid-pass; the dbwriter's stale-face DELETE keys on it (see `faces_evaluated`).
                tagged.faces_evaluated =
                    gpu_alive && models.scrfd.is_some() && models.arcface.is_some() && !coord.is_gpu_dead();
                tagged.has_faces = !tagged.faces.is_empty();

                // Deferred mode leaves RAM++ (and the text read its tags decide) to the catch-up pass; the row gets the scene labels now.
                defer_ram = matches!(file.kind, FileKind::Image)
                    && crate::pipeline::catch_up::ram_plus_deferred(false)
                    && (models.ram_plus.is_some() || models.ram_plus_batch.is_some());
                // The faces were the last stage to need the whole frame: the CLIP and RAM++ inputs are cut from it now and,
                // unless the OCR may still read it, it is freed before their waits (several frames sat there at a scan's peak).
                let clip_input = (!coord.is_gpu_dead() && (models.mobileclip_pool.is_some() || models.mobileclip_batch.is_some()))
                    .then(|| resize_rgb_quality(&rgb, w as usize, h as usize, 224, 224));
                let ram_input = (!coord.is_gpu_dead() && !defer_ram).then(|| {
                    if models.ram_plus_batch.is_some() {
                        Some(crate::models::ram_plus::RamPlusTagger::resize_to_input(&rgb, w, h))
                    } else {
                        models.ram_plus.as_ref().map(|_| crate::models::ram_plus::RamPlusTagger::checked_input(&rgb, w, h))
                    }
                }).flatten();
                let ocr_frame = (OCR_READS_PIXELS && matches!(file.kind, FileKind::Image) && !defer_ram).then_some(rgb);

                if !coord.is_gpu_dead()
                    && let Some(resized) = clip_input {
                if let Some(clip_pool) = &models.mobileclip_pool {
                    let permit = clip_sem.acquire().await;
                    let clip_started = Instant::now();
                    if permit.is_ok() && !coord.is_gpu_dead() {
                        let embed_result = {
                            let mut c = crate::models::checkout(clip_pool, worker_idx);
                            c.embed(&resized)
                        };
                        match embed_result {
                            Ok(emb) => tagged.clip_embedding = Some(emb),
                            Err(err) => {
                                if error_has_device_removed_marker(&err) {
                                    if coord.mark_gpu_dead() {
                                        fileid_log::error!(?err, "[GPU-TDR] MobileCLIP device-removed; cancelling scan");
                                    }
                                } else {
                                    fileid_log::warn!(?err, "MobileCLIP embed failed");
                                }
                            }
                        }
                    }
                    tagged.clip_ms = clip_started.elapsed().as_secs_f64() * 1000.0;
                    STATS_CLIP_US.fetch_add(clip_started.elapsed().as_micros() as u64, Ordering::Relaxed);
                    perf_trace("clip_done", &file.path, clip_started.elapsed().as_secs_f64() * 1000.0);
                } else if let Some(clip_coord) = &models.mobileclip_batch {
                    let clip_started = Instant::now();
                    match clip_coord.embed(resized).await {
                        Ok(emb) => tagged.clip_embedding = Some(emb),
                        Err(err) => {
                            if error_has_device_removed_marker(&err) {
                                if coord.mark_gpu_dead() {
                                    fileid_log::error!(?err, "[GPU-TDR] MobileCLIP (batch) device-removed; cancelling scan");
                                }
                            } else {
                                fileid_log::warn!(?err, "MobileCLIP embed (batched) failed");
                            }
                        }
                    }
                    tagged.clip_ms = clip_started.elapsed().as_secs_f64() * 1000.0;
                    STATS_CLIP_US.fetch_add(clip_started.elapsed().as_micros() as u64, Ordering::Relaxed);
                    perf_trace("clip_done", &file.path, clip_started.elapsed().as_secs_f64() * 1000.0);
                }
                }

                // RAM++ is the primary in-scan tagger (4585-tag vocabulary); it supersedes the CLIP zero-shot labeler (gated on !ram_plus_ran) and runs after the MobileCLIP embed so semantic-search embeddings are always computed.
                // `vision_sem` GPU budget; device-removed → cancel the scan.
                ram_plus_ran = false;
                if !coord.is_gpu_dead()
                    && let Some(ram_input) = ram_input {
                    // The batch coordinator and the per-worker pool yield the same Result; the batch path needs no vision_sem since the coordinator serializes batches.
                    let ram_started = Instant::now();
                    let tag_result: Option<crate::util::error::Result<Vec<(String, f32)>>> =
                        if let Some(ram_coord) = &models.ram_plus_batch {
                            let side = crate::models::ram_plus::INPUT_SIZE;
                            match ram_input {
                                Ok(input) => Some(ram_coord.tag(input, side, side).await),
                                Err(e) => Some(Err(e)),
                            }
                        } else if let Some(ram_pool) = &models.ram_plus {
                            // The ImageNet normalization runs BEFORE acquiring the GPU permit and session Mutex so it overlaps other workers' forwards; the lock and permit wrap only the forward pass.
                            match ram_input.map(|input| crate::models::ram_plus::RamPlusTagger::tensor_of_input(&input)) {
                                Ok(chw) => {
                                    let rwait = Instant::now();
                                    let permit = vision_sem.acquire().await;
                                    STATS_VISION_WAIT_US.fetch_add(
                                        rwait.elapsed().as_micros() as u64,
                                        Ordering::Relaxed,
                                    );
                                    if permit.is_ok() && !coord.is_gpu_dead() {
                                        let mut g = crate::models::checkout(ram_pool, worker_idx);
                                        Some(g.tag_prepared(chw))
                                    } else {
                                        None
                                    }
                                }
                                Err(e) => Some(Err(e)),
                            }
                        } else {
                            None
                        };
                    if let Some(tag_result) = tag_result {
                        STATS_RAMPLUS_US
                            .fetch_add(ram_started.elapsed().as_micros() as u64, Ordering::Relaxed);
                        match tag_result {
                            Ok(tags) => {
                                let redacted = crate::platform::redact_path_for_log(&file.path);
                                let tags = without_people_words(tags, tagged.faces_evaluated && tagged.faces.is_empty());
                                let ram_emit_count = tags.len();
                                let max_score = tags.first().map(|(_, s)| *s).unwrap_or(0.0);
                                for (label, score) in tags {
                                    fileid_log::debug!(
                                        target: "FileIDEngine::tagging",
                                        path = %redacted,
                                        label,
                                        score,
                                        "[TAGGING] ram_plus"
                                    );
                                    tagged.tags.push((label, Some(score)));
                                }
                                fileid_log::debug!(
                                    target: "FileIDEngine::tagging",
                                    path = %redacted,
                                    ram_emit_count,
                                    max_score,
                                    "[TAGGING] ram_plus_summary"
                                );
                                // RAM++ counts as satisfying the tagger contract only if it emitted content tags: a zero-tag success must not suppress the CLIP scene-tag fallback, or the file gets only Year/camera chips.
                                ram_plus_ran = ram_emit_count > 0;
                            }
                            Err(err) => {
                                if error_has_device_removed_marker(&err) {
                                    if coord.mark_gpu_dead() {
                                        fileid_log::error!(?err, "[GPU-TDR] RAM++ device-removed; cancelling scan");
                                    }
                                } else {
                                    fileid_log::warn!(?err, "RAM++ tag failed");
                                }
                            }
                        }
                        perf_trace("ram_plus_done", &file.path, ram_started.elapsed().as_secs_f64() * 1000.0);
                    }
                }

                // Scene tags: CLIP zero-shot (CPU mat-vec + softmax, so no semaphore or GPU-dead guard), each label keeping its softmax probability.
                // Fallback only when RAM++ did not tag, so a RAM++-tagged file isn't double-tagged with noisier CLIP guesses.
                if !ram_plus_ran {
                    let redacted = crate::platform::redact_path_for_log(&file.path);
                    if let (Some(labeler), Some(emb)) = (&models.scene_labeler, &tagged.clip_embedding) {
                        let scene_started = Instant::now();
                        let scored = labeler.score(
                            emb,
                            crate::models::scene_vocab::SCENE_COSINE_THRESHOLD,
                            crate::models::scene_vocab::SCENE_TOP_K,
                        );
                        let scene_emit_count = scored.len();
                        let max_score = scored.first().map(|(_, s)| *s).unwrap_or(0.0);
                        for (idx, score) in scored {
                            let label = labeler.label(idx);
                            fileid_log::debug!(
                                target: "FileIDEngine::tagging",
                                path = %redacted,
                                label,
                                score,
                                "[TAGGING] zero_shot"
                            );
                            tagged.tags.push((label.to_string(), Some(score)));
                        }
                        // One-line per-file summary at info level so "only year" chips can be traced to scene tags emitted vs gated out.
                        fileid_log::info!(
                            target: "FileIDEngine::tagging",
                            path = %redacted,
                            scene_emit_count,
                            max_score,
                            "[TAGGING] scene_summary"
                        );
                        perf_trace("scene_tags_done", &file.path, scene_started.elapsed().as_secs_f64() * 1000.0);
                    } else if matches!(file.kind, FileKind::Image | FileKind::Video) {
                        // Embedding or labeler missing: logged so the cause is visible; skipped for non-visual kinds that have no CLIP path.
                        fileid_log::info!(
                            target: "FileIDEngine::tagging",
                            path = %redacted,
                            has_embedding = tagged.clip_embedding.is_some(),
                            has_labeler = models.scene_labeler.is_some(),
                            "[TAGGING] scene_skipped"
                        );
                    }
                }

                // OCR is the biggest CPU per file (~30-50 ms) and finds nothing useful on camera photos (EXIF camera_model present), so skip those; documents/screenshots still run it. Also skipped when the GPU is known dead to avoid device re-init after a TDR.
                if matches!(file.kind, FileKind::Image) && !coord.is_gpu_dead() && !defer_ram && should_run_ocr(&file.path, &tagged, file.size_bytes) {
                    // Stage ran whether or not text came back, so the dbwriter can clear stale ocr_text/ocr_fts on a re-process that yields nothing.
                    tagged.ocr_stage_ran = true;
                    let ocr_started = Instant::now();
                    if let Ok(Some(text)) = run_ocr_blocking(ocr_frame.unwrap_or_default(), w, h).await
                        && !text.trim().is_empty() {
                            tagged.has_text = true;
                            tagged.ocr_text = Some(text);
                        }
                    STATS_OCR_RAN.fetch_add(1, Ordering::Relaxed);
                    record_stage(&STATS_OCR_US, ocr_started);
                    perf_trace("ocr_done", &file.path, ocr_started.elapsed().as_secs_f64() * 1000.0);
                }
    }

    // Enriched extras: Year + camera family from existing signals (no inference), filling the chip row when scene tags missed the threshold. Year and camera belong to images only; every other kind starts with its kind tag.
    let extras = if file.kind == FileKind::Image {
        enriched_extras(tagged.created_unix, tagged.modified_unix, tagged.camera_model.as_deref())
    } else {
        Vec::new()
    };
    if let Some(label) = kind_tag(file.kind) {
        tagged.tags.insert(0, (label.to_string(), None));
    }
    let stored_in_place: Vec<String> = tagged.tags.iter().map(|(tag, _)| tag.clone()).collect();
    // Dedupe case-insensitively keeping the first occurrence (classifier confidence order) and cap at 16 so noisy output can't explode the tags table. The catch-up pass uses the same function.
    tagged.tags = crate::pipeline::catch_up::assemble_tags(
        Vec::new(),
        std::mem::take(&mut tagged.tags),
        extras.clone(),
        stored_tag_cap(),
        crate::pipeline::catch_up::ascii_fold,
    );

    tagged.total_ms = started.elapsed().as_secs_f64() * 1000.0;
    record_stage(&STATS_TOTAL_US, started);
    if perf_trace_enabled() {
        let total_ms = tagged.total_ms;
        let files_per_sec = if total_ms > 0.0 { 1000.0 / total_ms } else { 0.0 };
        fileid_log::debug!(
            target: "FileIDEngine::perf",
            stage = "total",
            path = %crate::platform::redact_path_for_log(&file.path),
            elapsed_ms = total_ms,
            files_per_sec,
            "[PERF]"
        );
    }
    maybe_emit_stats();
    // Mark the tag set authoritative only if the GPU survived the pass AND a decode happened; otherwise `tags` is partial/empty and must not replace persisted auto-tags (timeout and GPU-dead-bail rows never reach here).
    // If the GPU died during this file's ML stages, an image/video got neither complete face detect nor embed: mark it failed so the skip-set re-processes it next scan.
    if coord.is_gpu_dead()
        && matches!(file.kind, FileKind::Image | FileKind::Video)
        && !tagged.failed
    {
        tagged.failed = true;
        tagged.error_message.get_or_insert_with(|| {
            "GPU device removed mid-scan; file not fully processed (will retry next scan)".into()
        });
    }
    // A visual file's tag set is authoritative only when a tagger was available to evaluate it: with RAM++ absent and no usable CLIP scene path, `tags` holds only Year/camera extras, and tags_evaluated would make the dbwriter wipe persisted content tags.
    let visual_tagger_ran = ram_plus_ran
        || (models.scene_labeler.is_some() && tagged.clip_embedding.is_some());
    tagged.tags_evaluated = !coord.is_gpu_dead()
        && !tagged.failed
        && !file.online_only
        && (!matches!(file.kind, FileKind::Image | FileKind::Video) || visual_tagger_ran);
    if defer_ram && !tagged.failed && !coord.is_gpu_dead() {
        // RAM++ will supply the tags, so the stored set stands in for it and is authoritative.
        tagged.tags_evaluated = true;
        tagged.catch_up = Some(crate::pipeline::catch_up::Marker {
            stages: crate::pipeline::catch_up::TAGS_OWED,
            vision: crate::pipeline::catch_up::Context {
                k: stored_in_place,
                f: Some(tagged.faces_evaluated),
                m: Some(tagged.camera_model.is_some()),
                x: Some(extras),
                ..Default::default()
            }
            .encoded(),
            face_count: tagged.faces.len() as i64,
        });
    }
    tagged
}

fn without_people_words(tags: Vec<(String, f32)>, no_face_found: bool) -> Vec<(String, f32)> {
    if !no_face_found {
        return tags;
    }
    tags.into_iter()
        .filter(|(label, _)| !crate::models::ram_plus::PEOPLE_WORDS.contains(&label.to_ascii_lowercase().as_str()))
        .collect()
}

struct PortableCatchUp {
    models: Arc<ModelStack>,
    runtime: fileid_rt::runtime::Handle,
    coord: ScanCoordinator,
}

impl PortableCatchUp {
    fn ram_plus(&self, rgb: &[u8], w: u32, h: u32, preferred: usize) -> Option<crate::util::error::Result<Vec<(String, f32)>>> {
        use crate::models::ram_plus::RamPlusTagger;
        if let Some(batch) = &self.models.ram_plus_batch {
            let side = crate::models::ram_plus::INPUT_SIZE;
            Some(RamPlusTagger::resize_to_input(rgb, w, h).and_then(|input| self.runtime.block_on(batch.tag(input, side, side))))
        } else {
            let pool = self.models.ram_plus.as_ref()?;
            Some(RamPlusTagger::preprocess_tensor(rgb, w, h).and_then(|chw| crate::models::checkout(pool, preferred).tag_prepared(chw)))
        }
    }
}

impl crate::pipeline::catch_up::Analyzer for PortableCatchUp {
    fn ready(&self, phase: crate::pipeline::catch_up::Phase) -> bool {
        phase == crate::pipeline::catch_up::Phase::Tags
            && (self.models.ram_plus.is_some() || self.models.ram_plus_batch.is_some())
            && !self.coord.is_gpu_dead()
    }

    fn parallelism(&self) -> usize {
        if self.models.ram_plus_batch.is_some() { 8 } else { self.models.pool_size.max(1) }
    }

    fn analyse(
        &self,
        file: &crate::pipeline::catch_up::Pending,
        phase: crate::pipeline::catch_up::Phase,
        context: Option<&crate::pipeline::catch_up::Context>,
    ) -> crate::pipeline::catch_up::Outcome {
        use crate::pipeline::catch_up::{Outcome, Phase};
        let (Some(context), Phase::Tags) = (context, phase) else {
            return Outcome::Stale;
        };
        if self.coord.is_gpu_dead() {
            return Outcome::Leave;
        }
        let Ok((rgb, w, h)) = decode_image_sync(&file.path, None) else {
            return Outcome::Failed;
        };
        let ram = match self.ram_plus(&rgb, w, h, file.file_id as usize) {
            Some(Ok(tags)) => tags,
            Some(Err(err)) if error_has_device_removed_marker(&err) => {
                if self.coord.mark_gpu_dead() {
                    fileid_log::error!(?err, "[GPU-TDR] RAM++ device-removed during catch-up");
                }
                return Outcome::Leave;
            }
            Some(Err(err)) => {
                fileid_log::warn!(?err, "RAM++ tag failed during catch-up");
                return Outcome::Failed;
            }
            None => return Outcome::Leave,
        };
        let ram = without_people_words(ram, context.f == Some(true) && file.face_count == 0);
        let has_camera = context.m.unwrap_or(file.camera_model.is_some());
        let extras = context.x.clone().unwrap_or_else(|| {
            enriched_extras(file.created_at, file.modified_at.unwrap_or(0.0), file.camera_model.as_deref())
        });
        Outcome::Done(crate::pipeline::catch_up::portable_update(
            file,
            context,
            ram,
            extras,
            stored_tag_cap(),
            |names| ocr_gate(&file.path, names, w, h, has_camera),
            || match shell::ocr::recognize(&rgb, w, h) {
                Ok(text) => Some(text),
                Err(err) => {
                    fileid_log::warn!(?err, "OCR failed");
                    None
                }
            },
        ))
    }
}

#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
pub(crate) fn mac_unload_adapters() {
    mac::unload_adapters();
}

pub(crate) fn catch_up_analyzer(
    models: Arc<ModelStack>,
    coord: ScanCoordinator,
) -> Box<dyn crate::pipeline::catch_up::Analyzer + Send> {
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    if models.apple_scan {
        return Box::new(mac::CatchUp { models });
    }
    Box::new(PortableCatchUp { models, runtime: fileid_rt::runtime::Handle::current(), coord })
}

/// Persisted tags per file (16 on both engines); `FILEID_TAG_CAP` widens it
/// for threshold sweeps that need every candidate stored.
fn stored_tag_cap() -> usize {
    static CAP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("FILEID_TAG_CAP")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| (1..=512).contains(n))
            .unwrap_or(16)
    })
}

/// Heuristic OCR gate: photo libraries are 99% camera snapshots where OCR is wasted CPU; documents/screenshots still run it.
fn should_run_ocr(path: &std::path::Path, tagged: &TaggedFile, _size_bytes: u64) -> bool {
    let tag_names: Vec<&str> = tagged.tags.iter().map(|(tag, _)| tag.as_str()).collect();
    ocr_gate(path, &tag_names, tagged.image_width, tagged.image_height, tagged.camera_model.is_some())
}

fn ocr_gate(path: &std::path::Path, tag_names: &[&str], width: u32, height: u32, has_camera: bool) -> bool {
    // Paper, whiteboard and handwriting tags read even on camera photos; the
    // OCR has no handwriting tier, so Deep Analyze's transcription picks up what
    // it mangles (text_reading::needs_transcription).
    if super::text_reading::is_text_bearing(tag_names)
        || super::text_reading::is_document_shape(width, height, has_camera)
    {
        return true;
    }
    if has_camera {
        return false;
    }
    super::text_reading::path_suggests_text(path, false)
}

/// Year + camera-family chips from signals already on hand (no inference, no I/O).
/// `Year_2024` keeps the underscore (the Library formatter strips it). Orientation and capability tags (Has Faces/Text/Location) are deliberately not emitted: they read as noise.
fn push_enriched_extras(tagged: &mut TaggedFile) {
    let extras = enriched_extras(tagged.created_unix, tagged.modified_unix, tagged.camera_model.as_deref());
    tagged.tags.extend(extras.into_iter().map(|tag| (tag, None)));
}

/// The tag every non-image file starts with (`Doc`, `PDF`, `Audio`, `Video`, `3D Model`, `Other`).
fn kind_tag(kind: FileKind) -> Option<&'static str> {
    match kind {
        FileKind::Image => None,
        FileKind::Video => Some("Video"),
        FileKind::Pdf => Some("PDF"),
        FileKind::Doc => Some("Doc"),
        FileKind::Audio => Some("Audio"),
        FileKind::Model => Some("3D Model"),
        FileKind::Other => Some("Other"),
    }
}

fn enriched_extras(created_unix: Option<f64>, modified_unix: f64, camera_model: Option<&str>) -> Vec<String> {
    let mut extras = Vec::new();
    // Order matters: the Library card's `TopTwoTags` takes the first two tags, so the most informative signals go first.
    // Year_: creation date when present, else modification date; local timezone; strictly inside (1990, 2100). Camera family follows.
    let now = crate::util::unix_now();
    let year_source = created_unix.filter(|&c| c > 0.0).and_then(|c| crate::util::not_in_the_future(c, now));
    let year_source = year_source.or_else(|| crate::util::not_in_the_future(modified_unix, now)).unwrap_or(0.0);
    if year_source > 0.0
        && let Some(year) = local_unix_seconds_to_year(year_source)
            && year > 1990 && year < 2100 {
                extras.push(format!("Year_{year}"));
            }
    if let Some(cm) = camera_model {
        let lower = cm.to_ascii_lowercase();
        let family = if lower.contains("iphone") { Some("iPhone") }
            else if lower.contains("ipad") { Some("iPad") }
            else if lower.contains("canon") { Some("Canon") }
            else if lower.contains("nikon") { Some("Nikon") }
            else if lower.contains("sony") { Some("Sony") }
            else if lower.contains("fuji") { Some("Fuji") }
            else if lower.contains("leica") { Some("Leica") }
            else if lower.contains("gopro") { Some("GoPro") }
            else if lower.contains("samsung") { Some("Samsung") }
            else if lower.contains("pixel") { Some("Pixel") }
            else { None };
        if let Some(f) = family {
            extras.push(f.to_string());
        }
    }
    extras
}

/// Unix seconds → calendar year in the machine's local timezone, matching macOS's local gregorianCalendar so a New Year's-Eve photo lands in the same year on both platforms.
fn local_unix_seconds_to_year(unix: f64) -> Option<i32> {
    crate::util::civil_time::wall_time(&crate::util::civil_time::Local, unix as i64).map(|time| time.date().year())
}

async fn run_ocr_blocking(rgb: Vec<u8>, w: u32, h: u32) -> crate::util::error::Result<Option<String>> {
    fileid_rt::task::spawn_blocking(move || -> crate::util::error::Result<Option<String>> {
        match shell::ocr::recognize(&rgb, w, h) {
            Ok(r) => Ok(Some(r)),
            Err(err) => {
                // warn!, not debug!: a non-functional OCR engine (COM not initialized, missing language pack) must be visible.
                fileid_log::warn!(?err, "OCR failed");
                Ok(None)
            }
        }
    })
    .await?
}

/// The row message for an image the scan could not decode.
fn decode_failure_message(error: &crate::util::error::Error) -> &'static str {
    if error.is::<super::decode::NoRawPreview>() { NO_RAW_PREVIEW_MESSAGE } else { UNDECODABLE_IMAGE_MESSAGE }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_busy_machine_gets_more_time_per_file_and_a_quiet_one_the_normal_budget() {
        assert_eq!(file_time_limit(0.2, true), PER_FILE_TIMEOUT);
        assert_eq!(file_time_limit(10.0, true), PER_FILE_TIMEOUT * 10);
        assert_eq!(file_time_limit(500.0, true), PER_FILE_TIMEOUT.mul_f64(MAX_LOAD_STRETCH));
    }

    #[test]
    fn the_first_files_through_the_models_get_the_cold_start_allowance() {
        assert!(file_time_limit(0.0, false) >= COLD_START_TIMEOUT);
        assert!(file_time_limit(0.0, false) > file_time_limit(0.0, true));
        assert_eq!(file_time_limit(10.0, false), PER_FILE_TIMEOUT * 10);
    }

    #[test]
    fn a_raw_without_a_preview_is_not_called_unreadable() {
        let no_preview = crate::util::error::Error::msg(super::super::decode::NoRawPreview);
        assert_eq!(decode_failure_message(&no_preview), NO_RAW_PREVIEW_MESSAGE);
        assert_eq!(decode_failure_message(&crate::util::error::Error::msg("truncated")), UNDECODABLE_IMAGE_MESSAGE);
    }

    #[test]
    fn stored_failure_messages_never_carry_scheduler_or_codec_wording() {
        let production = production_source();
        assert!(!production.contains("Some(error.to_string())"), "a scheduler refusal is stored verbatim");
        assert!(!production.contains("format!(\"image decode: {err"), "a codec error is stored verbatim");
        for message in [BUSY_MESSAGE, UNDECODABLE_IMAGE_MESSAGE, NO_RAW_PREVIEW_MESSAGE] {
            assert!(!message.contains("Resource") && !message.contains("decode:"));
        }
    }

    fn production_source() -> &'static str {
        production_part(include_str!("tagging.rs"))
    }

    // Windows checks sources out with CRLF, so the test module marker is found in either form.
    fn production_part(source: &str) -> &str {
        let end = source
            .find("#[cfg(test)]\nmod tests {")
            .or_else(|| source.find("#[cfg(test)]\r\nmod tests {"))
            .unwrap_or(source.len());
        &source[..end]
    }

    #[test]
    fn image_files_are_read_into_memory_never_mapped() {
        for (name, source) in [
            ("tagging.rs", include_str!("tagging.rs")),
            ("decode.rs", include_str!("decode.rs")),
            ("shell/mod.rs", include_str!("../shell/mod.rs")),
        ] {
            let production = production_part(source);
            assert!(!production.contains("Mmap::map"), "{name} maps a file; a pulled drive would SIGBUS the engine");
        }
    }

    #[test]
    fn a_usb_or_network_volume_narrows_the_decode_pool_to_four() {
        use crate::platform::StorageType::{Hdd, Network, Nvme, Removable, Unknown};
        assert_eq!(decoder_count_for_storage(10, Some(Removable)), 4);
        assert_eq!(decoder_count_for_storage(10, Some(Network)), 4);
        assert_eq!(decoder_count_for_storage(10, Some(Hdd)), 4);
        assert_eq!(decoder_count_for_storage(2, Some(Removable)), 2);
        assert_eq!(decoder_count_for_storage(10, Some(Nvme)), 10);
        assert_eq!(decoder_count_for_storage(10, Some(Unknown)), 10);
        assert_eq!(decoder_count_for_storage(10, None), 10);
    }

    #[test]
    fn a_solid_state_usb_volume_gets_eight_readers_and_a_spinning_one_four() {
        use crate::platform::StorageType::{Hdd, Network, Removable, Unknown};
        assert_eq!(decoder_count_for_volume(10, Some(Removable), || true), 8);
        assert_eq!(decoder_count_for_volume(10, Some(Removable), || false), 4);
        assert_eq!(decoder_count_for_volume(6, Some(Removable), || true), 6);
        assert_eq!(decoder_count_for_volume(2, Some(Removable), || true), 2);
        assert_eq!(decoder_count_for_volume(10, Some(Network), || panic!("a network share is never probed")), 4);
        assert_eq!(decoder_count_for_volume(10, Some(Hdd), || panic!("a spinning disk is never probed")), 4);
        assert_eq!(decoder_count_for_volume(10, Some(Unknown), || panic!("an unclassified volume is never probed")), 10);
    }

    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    #[test]
    fn face_is_excluded_gates_on_absolute_size_not_just_area_fraction() {
        // A 30x36px face in 1280x720: its area fraction (~0.00117) clears the backstop, so only the absolute-pixel floor can reject it.
        let area_fraction = (30.0_f32 * 36.0) / (1280.0 * 720.0);
        assert!(
            area_fraction > FACE_MIN_BBOX_AREA_FRACTION,
            "sanity: the area backstop must not be what rejects this"
        );
        assert!(face_is_excluded(0.0, 0.0, area_fraction, 30.0_f32.min(36.0)));
    }

    #[test]
    fn face_is_excluded_keeps_typical_video_keyframe_faces() {
        // Video keyframes decode at a 1280px long-edge cap, so a normal video face is ~52px min-dimension (p50 on the Adlon catalog); guards the regression where a 64px floor dropped every face in 30% of face-bearing videos.
        let area_fraction = (52.0_f32 * 64.0) / (1280.0 * 720.0);
        assert!(!face_is_excluded(0.0, 0.0, area_fraction, 52.0));
    }

    #[test]
    fn face_is_excluded_keeps_well_resolved_faces() {
        let area_fraction = (400.0_f32 * 400.0) / (8000.0 * 6000.0);
        assert!(!face_is_excluded(0.0, 0.0, area_fraction, 400.0));
    }

    #[test]
    fn face_is_excluded_still_gates_on_pose() {
        assert!(face_is_excluded(60.0_f32.to_radians(), 0.0, 1.0, 200.0));
        assert!(face_is_excluded(0.0, 40.0_f32.to_radians(), 1.0, 200.0));
    }

    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_photo_without_an_embedded_date_takes_its_takeout_sidecar_date() {
        let dir = std::env::temp_dir().join(format!("fileid-takeout-scan-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("IMG_1.png");
        let bytes = crate::pipeline::decode::tests::tiny_png();
        std::fs::write(&path, &bytes).unwrap();
        std::fs::write(dir.join("IMG_1.png.supplemental-metadata.json"), r#"{"photoTakenTime":{"timestamp":"1546300800"}}"#).unwrap();
        let (tx, rx) = mpsc::channel(4);
        let tagger = Tagger::new(ScanCoordinator::new(), 2, Arc::new(ModelStack::empty()));
        let (mut out, decoder_join) = tagger.spawn(rx);
        tx.send(DiscoveredFile {
            path,
            kind: FileKind::Image,
            size_bytes: bytes.len() as u64,
            modified_unix: 1.0,
            created_unix: Some(1_700_000_000.0),
            online_only: false,
            moved_from_known_row: false,
            file_ref: None,
        })
        .await
        .unwrap();
        drop(tx);
        let tagged = fileid_rt::time::timeout(Duration::from_secs(30), out.recv()).await.expect("the file is emitted").expect("channel open");
        drop(out);
        decoder_join.await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!tagged.failed, "{:?}", tagged.error_message);
        assert_eq!(tagged.created_unix, Some(1_546_300_800.0));
        assert!(tagged.captured_from_exif);
    }

    /// A catalog search holds an interactive lease for the whole scan and free
    /// memory dips at the start: every file must still be catalogued, not
    /// marked failed as "deferred" or "memory too low".
    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn scan_files_wait_for_admission_instead_of_failing() {
        use crate::resource_scheduler::{Demand, Priority, ResourceScheduler};
        use std::sync::atomic::AtomicU64;
        let dir = std::env::temp_dir().join(format!("fileid-scan-admission-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let free = Arc::new(AtomicU64::new(12_000));
        let reading = free.clone();
        let scheduler = ResourceScheduler::new(move || (16_384, reading.load(Ordering::Relaxed)), 2, 2);
        let search = scheduler
            .reserve(Demand { memory_mb: 32, cpu: 1, io: 1 }, Priority::Interactive, || false)
            .unwrap();
        free.store(600, Ordering::Relaxed);
        let restore = free.clone();
        let recovery = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            restore.store(12_000, Ordering::Relaxed);
        });

        let coord = ScanCoordinator::new();
        let (tx, rx) = mpsc::channel(32);
        let tagger = Tagger::new(coord, 4, Arc::new(ModelStack::empty())).with_scheduler(scheduler.clone());
        let (mut out, decoder_join) = tagger.spawn(rx);
        let total = 12;
        for i in 0..total {
            let path = dir.join(format!("note{i}.txt"));
            std::fs::write(&path, format!("garden notes number {i}")).unwrap();
            tx.send(DiscoveredFile {
                path,
                kind: FileKind::Doc,
                size_bytes: 20,
                modified_unix: 1.0,
                created_unix: None,
                online_only: false,
                moved_from_known_row: false,
                file_ref: None,
            })
            .await
            .unwrap();
        }
        drop(tx);
        let mut failed = Vec::new();
        for _ in 0..total {
            let file = fileid_rt::time::timeout(Duration::from_secs(30), out.recv())
                .await
                .expect("every file is emitted")
                .expect("channel open");
            if file.failed {
                failed.push(file.error_message);
            }
        }
        drop(out);
        decoder_join.await.unwrap();
        recovery.join().unwrap();
        drop(search);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(failed.is_empty(), "files failed during a search: {failed:?}");
    }

    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    fn twin_image(dir: &std::path::Path, name: &str, bytes: &[u8]) -> DiscoveredFile {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        DiscoveredFile {
            path,
            kind: FileKind::Image,
            size_bytes: bytes.len() as u64,
            modified_unix: 1.0,
            created_unix: None,
            online_only: false,
            moved_from_known_row: false,
            file_ref: None,
        }
    }

    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    #[test]
    fn a_copy_of_an_image_in_flight_is_hashed_but_not_decoded() {
        let dir = std::env::temp_dir().join(format!("fileid-twin-pending-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = crate::pipeline::decode::tests::tiny_png();
        let (coord, budget, twins) = (ScanCoordinator::new(), PredecodeBudget::new(64 << 20), TwinRegistry::new());
        let owner = predecode_one(twin_image(&dir, "a.png", &png), &coord, &budget, false, Some(&twins), false).unwrap();
        assert!(matches!(owner.twin, TwinClaim::Owner));
        assert!(matches!(owner.decoded, Some(Ok(_))));
        let copy = predecode_one(twin_image(&dir, "b.png", &png), &coord, &budget, false, Some(&twins), false).unwrap();
        assert!(matches!(copy.twin, TwinClaim::Pending(_)));
        assert!(copy.decoded.is_none() && copy.budget.is_none(), "the waiting copy holds no frame");
        assert_eq!(copy.content_hash, owner.content_hash);
        let unshared = predecode_one(twin_image(&dir, "c.png", &png), &coord, &budget, false, None, false).unwrap();
        assert!(matches!(unshared.twin, TwinClaim::None));
        assert!(matches!(unshared.decoded, Some(Ok(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    #[fileid_rt::test]
    async fn a_waiting_copy_reuses_a_finished_owner_and_decodes_only_when_it_failed() {
        let dir = std::env::temp_dir().join(format!("fileid-twin-settle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = crate::pipeline::decode::tests::tiny_png();
        let (coord, budget) = (ScanCoordinator::new(), PredecodeBudget::new(64 << 20));
        let pending = |twins: &Arc<TwinRegistry>, name: &str| {
            let item = predecode_one(twin_image(&dir, name, &png), &coord, &budget, false, Some(twins), false).unwrap();
            assert!(matches!(item.twin, TwinClaim::Pending(_)));
            item
        };
        let patience = Duration::from_secs(30);
        let waiters = TwinWaiters::new(3);

        let twins = TwinRegistry::new();
        let owner = predecode_one(twin_image(&dir, "a.png", &png), &coord, &budget, false, Some(&twins), false).unwrap();
        let hash = owner.content_hash.unwrap();
        let copy = pending(&twins, "b.png");
        let publisher = {
            let twins = twins.clone();
            fileid_rt::spawn(async move {
                fileid_rt::time::sleep(Duration::from_millis(30)).await;
                twins.publish(hash, true);
            })
        };
        let settled = settle_twin(copy, &twins, &waiters, &coord, &budget, false, patience).await.unwrap();
        publisher.await.unwrap();
        assert!(matches!(settled.twin, TwinClaim::Ready));
        assert!(settled.decoded.is_none());

        // The owner fails: the copy claims the image, is decoded now, and the
        // copies behind it wait on it instead of on the failed owner.
        let twins = TwinRegistry::new();
        let _owner = predecode_one(twin_image(&dir, "a.png", &png), &coord, &budget, false, Some(&twins), false).unwrap();
        let copy = pending(&twins, "b.png");
        twins.publish(hash, false);
        let settled = settle_twin(copy, &twins, &waiters, &coord, &budget, false, patience).await.unwrap();
        assert!(matches!(settled.twin, TwinClaim::Owner));
        assert!(matches!(settled.decoded, Some(Ok(_))));
        assert!(matches!(twins.claim(hash), TwinClaim::Pending(_)));

        // The owner is only slow: the copy is analyzed on its own, unshared.
        let twins = TwinRegistry::new();
        let _owner = predecode_one(twin_image(&dir, "a.png", &png), &coord, &budget, false, Some(&twins), false).unwrap();
        let copy = pending(&twins, "b.png");
        let settled = settle_twin(copy, &twins, &waiters, &coord, &budget, false, Duration::from_millis(20)).await.unwrap();
        assert!(matches!(settled.twin, TwinClaim::None));
        assert!(matches!(settled.decoded, Some(Ok(_))));

        // The last free worker does not wait: it analyzes the copy unshared,
        // even though the owner never finishes.
        let twins = TwinRegistry::new();
        let _owner = predecode_one(twin_image(&dir, "a.png", &png), &coord, &budget, false, Some(&twins), false).unwrap();
        let copy = pending(&twins, "b.png");
        let lone = TwinWaiters::new(2);
        let _other_worker = lone.enter().expect("the first waiter is admitted");
        let settled = settle_twin(copy, &twins, &lone, &coord, &budget, false, patience).await.unwrap();
        assert!(matches!(settled.twin, TwinClaim::None));
        assert!(matches!(settled.decoded, Some(Ok(_))));
        let twins = TwinRegistry::new();
        let _owner = predecode_one(twin_image(&dir, "a.png", &png), &coord, &budget, false, Some(&twins), false).unwrap();
        let copy = pending(&twins, "b.png");
        twins.publish(hash, true);
        let settled = settle_twin(copy, &twins, &lone, &coord, &budget, false, patience).await.unwrap();
        assert!(matches!(settled.twin, TwinClaim::Ready));
        assert!(TwinWaiters::new(1).enter().is_none(), "a lone worker never waits");

        let twins = TwinRegistry::new();
        let _owner = predecode_one(twin_image(&dir, "a.png", &png), &coord, &budget, false, Some(&twins), false).unwrap();
        let copy = pending(&twins, "b.png");
        coord.request_cancel();
        let cancelled = fileid_rt::time::timeout(Duration::from_secs(5), settle_twin(copy, &twins, &waiters, &coord, &budget, false, patience));
        assert!(cancelled.await.expect("a cancelled wait returns at once, not after its patience").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Copies only hash, so they are ready before the owner that is still
    /// decoding. Queued ahead of it they would occupy every worker, each
    /// waiting for an owner no worker is free to analyse.
    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    #[test]
    fn decoders_queue_an_owner_before_the_copies_that_wait_for_it() {
        let dir = std::env::temp_dir().join(format!("fileid-twin-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = crate::pipeline::decode::tests::tiny_png();
        let (coord, budget, twins) = (ScanCoordinator::new(), PredecodeBudget::new(64 << 20), TwinRegistry::new());
        let owner = predecode_one(twin_image(&dir, "owner.png", &png), &coord, &budget, false, Some(&twins), true).unwrap();
        assert_eq!(OWNED_TWIN.take(), owner.content_hash);
        let hash = owner.content_hash.unwrap();

        let (raw_tx, raw_rx) = crate::util::mpmc::bounded::<DiscoveredFile>(4);
        let (predecoded_tx, predecoded_rx) = crate::util::mpmc::bounded::<PreDecoded>(8);
        raw_tx.send_blocking(twin_image(&dir, "copy1.png", &png)).unwrap();
        raw_tx.send_blocking(twin_image(&dir, "copy2.png", &png)).unwrap();
        drop(raw_tx);
        run_decoder_thread(raw_rx, predecoded_tx.clone(), coord.clone(), budget.clone(), false, twins.clone());
        assert!(predecoded_rx.is_empty(), "the copies are held back");

        predecoded_tx.send_blocking(owner).unwrap();
        for follower in twins.owner_queued(&hash) {
            predecoded_tx.send_blocking(follower).unwrap();
        }
        drop(predecoded_tx);
        let order: Vec<String> = std::iter::from_fn(|| predecoded_rx.recv_blocking().ok())
            .map(|item| item.file.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(order, ["owner.png", "copy1.png", "copy2.png"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_waiting_copy_gives_up_before_the_per_file_timeout() {
        assert!(TWIN_WAIT_PATIENCE < PER_FILE_TIMEOUT);
    }

    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    #[fileid_rt::test]
    async fn identical_images_all_complete_when_no_analysis_can_be_shared() {
        let dir = std::env::temp_dir().join(format!("fileid-twin-e2e-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = crate::pipeline::decode::tests::tiny_png();
        let (tx, rx) = mpsc::channel(16);
        // No models: every analysis publishes "not reusable", so each copy in
        // turn claims the image and analyzes itself.
        let tagger = Tagger::new(ScanCoordinator::new(), 3, Arc::new(ModelStack::empty()));
        let (mut out, decoder_join) = tagger.spawn(rx);
        for i in 0..6 {
            tx.send(twin_image(&dir, &format!("copy{i}.png"), &png)).await.unwrap();
        }
        drop(tx);
        let mut rows = Vec::new();
        while let Some(row) = fileid_rt::time::timeout(Duration::from_secs(20), out.recv()).await.expect("no copy hangs") {
            rows.push(row);
        }
        decoder_join.await.unwrap();
        assert_eq!(rows.len(), 6);
        assert!(rows.iter().all(|row| !row.failed && !row.reuse_twin && row.phash.is_some()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn counting_source(loads: Arc<AtomicUsize>, fail: bool) -> Arc<ModelSource> {
        ModelSource::lazy(move || {
            Box::pin(async move {
                loads.fetch_add(1, Ordering::SeqCst);
                if fail {
                    Err(crate::pipeline::scan_models::ModelLoadFailure::new("model_load_failed", "broken weights"))
                } else {
                    Ok(Arc::new(ModelStack::empty()))
                }
            })
        })
    }

    fn text_file(dir: &std::path::Path, name: &str) -> DiscoveredFile {
        let path = dir.join(name);
        std::fs::write(&path, "garden notes").unwrap();
        DiscoveredFile {
            path,
            kind: FileKind::Doc,
            size_bytes: 12,
            modified_unix: 1.0,
            created_unix: None,
            online_only: false,
            moved_from_known_row: false,
            file_ref: None,
        }
    }

    fn wav_with_info(entries: &[(&[u8; 4], &str)]) -> Vec<u8> {
        let mut info = b"INFO".to_vec();
        for (id, value) in entries {
            let mut text = value.as_bytes().to_vec();
            text.push(0);
            if text.len() % 2 == 1 {
                text.push(0);
            }
            info.extend_from_slice(*id);
            info.extend_from_slice(&(text.len() as u32).to_le_bytes());
            info.extend_from_slice(&text);
        }
        let mut body = b"WAVEfmt ".to_vec();
        body.extend_from_slice(&16u32.to_le_bytes());
        for field in [1u16, 1] {
            body.extend_from_slice(&field.to_le_bytes());
        }
        body.extend_from_slice(&8000u32.to_le_bytes());
        body.extend_from_slice(&16000u32.to_le_bytes());
        for field in [2u16, 16] {
            body.extend_from_slice(&field.to_le_bytes());
        }
        body.extend_from_slice(b"LIST");
        body.extend_from_slice(&(info.len() as u32).to_le_bytes());
        body.extend_from_slice(&info);
        body.extend_from_slice(b"data");
        body.extend_from_slice(&8u32.to_le_bytes());
        body.extend_from_slice(&[0; 8]);
        let mut wav = b"RIFF".to_vec();
        wav.extend_from_slice(&(body.len() as u32).to_le_bytes());
        wav.extend_from_slice(&body);
        wav
    }

    #[fileid_rt::test]
    async fn a_file_that_is_not_an_image_stores_its_kind_tag_and_no_year() {
        let dir = std::env::temp_dir().join(format!("fileid-kind-tags-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut note = text_file(&dir, "note.txt");
        note.created_unix = Some(1_500_000_000.0);
        note.modified_unix = 1_500_000_000.0;
        let blob = dir.join("blob.bin");
        std::fs::write(&blob, vec![7u8; 64]).unwrap();
        let song = dir.join("song.wav");
        std::fs::write(&song, wav_with_info(&[(b"IART", "The Band"), (b"INAM", "Song One"), (b"IGNR", "Rock"), (b"ICRD", "2009")])).unwrap();
        let file = |path: std::path::PathBuf, kind, size| DiscoveredFile {
            path,
            kind,
            size_bytes: size,
            modified_unix: 1_500_000_000.0,
            created_unix: Some(1_500_000_000.0),
            online_only: false,
            moved_from_known_row: false,
            file_ref: None,
        };
        let song_size = std::fs::metadata(&song).unwrap().len();
        let (tx, rx) = mpsc::channel(8);
        let tagger = Tagger::with_model_source(ScanCoordinator::new(), 2, counting_source(Arc::new(AtomicUsize::new(0)), false));
        let (mut out, decoder_join) = tagger.spawn(rx);
        for item in [note, file(blob, FileKind::Other, 64), file(song, FileKind::Audio, song_size)] {
            tx.send(item).await.unwrap();
        }
        drop(tx);
        let mut stored = std::collections::BTreeMap::new();
        while let Some(row) = fileid_rt::time::timeout(Duration::from_secs(10), out.recv()).await.unwrap() {
            assert!(!row.failed && row.tags_evaluated);
            let name = row.path.file_name().unwrap().to_string_lossy().to_string();
            let mut tags: Vec<String> = row.tags.iter().map(|(tag, _)| tag.clone()).collect();
            tags.sort();
            stored.insert(name, tags);
        }
        decoder_join.await.unwrap();
        assert_eq!(stored["note.txt"], ["Doc", "garden notes"]);
        assert_eq!(stored["blob.bin"], ["Other"]);
        assert_eq!(stored["song.wav"], ["Audio", "Song One", "The Band"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[fileid_rt::test]
    async fn models_load_only_when_a_file_needs_analysing() {
        let dir = std::env::temp_dir().join(format!("fileid-lazy-models-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let loads = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel(8);
        let tagger = Tagger::with_model_source(ScanCoordinator::new(), 3, counting_source(loads.clone(), false));
        let (mut out, decoder_join) = tagger.spawn(rx);
        let mut moved = text_file(&dir, "moved.txt");
        moved.moved_from_known_row = true;
        moved.file_ref = Some(3);
        tx.send(moved).await.unwrap();
        drop(tx);
        let row = fileid_rt::time::timeout(Duration::from_secs(5), out.recv()).await.unwrap().unwrap();
        assert!(row.heal_only);
        assert!(fileid_rt::time::timeout(Duration::from_secs(5), out.recv()).await.unwrap().is_none());
        decoder_join.await.unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 0);

        let (tx, rx) = mpsc::channel(8);
        let tagger = Tagger::with_model_source(ScanCoordinator::new(), 3, counting_source(loads.clone(), false));
        let (mut out, decoder_join) = tagger.spawn(rx);
        for i in 0..5 {
            tx.send(text_file(&dir, &format!("note{i}.txt"))).await.unwrap();
        }
        drop(tx);
        let mut rows = 0;
        while let Some(row) = fileid_rt::time::timeout(Duration::from_secs(10), out.recv()).await.unwrap() {
            assert!(!row.failed);
            rows += 1;
        }
        decoder_join.await.unwrap();
        assert_eq!((rows, loads.load(Ordering::SeqCst)), (5, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[fileid_rt::test]
    async fn a_failed_model_load_stops_the_scan_without_writing_any_file() {
        let dir = std::env::temp_dir().join(format!("fileid-lazy-models-fail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let loads = Arc::new(AtomicUsize::new(0));
        let source = counting_source(loads.clone(), true);
        let coord = ScanCoordinator::new();
        let (tx, rx) = mpsc::channel(8);
        let (mut out, decoder_join) = Tagger::with_model_source(coord.clone(), 2, source.clone()).spawn(rx);
        for i in 0..4 {
            tx.send(text_file(&dir, &format!("note{i}.txt"))).await.unwrap();
        }
        assert!(fileid_rt::time::timeout(Duration::from_secs(10), out.recv()).await.unwrap().is_none());
        drop(tx);
        decoder_join.await.unwrap();
        assert!(coord.is_cancelled());
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert_eq!(source.failure().map(|failure| failure.kind), Some("model_load_failed"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The runtime here has one thread, and it is the test's: analysis that
    /// ran on runtime threads would have to run on it.
    #[fileid_rt::test]
    async fn files_are_analysed_on_dedicated_threads_not_on_the_runtime() {
        let dir = std::env::temp_dir().join(format!("fileid-worker-thread-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = mpsc::channel(8);
        let (mut out, decoder_join) = Tagger::new(ScanCoordinator::new(), 2, Arc::new(ModelStack::empty())).spawn(rx);
        tx.send(text_file(&dir, "fileid-test-worker-thread.txt")).await.unwrap();
        drop(tx);
        let row = fileid_rt::time::timeout(Duration::from_secs(10), out.recv()).await.unwrap().unwrap();
        let thread = row.camera_model.expect("the worker reports its thread");
        assert!(thread.starts_with("fileid-tag-"), "analysed on {thread}");
        assert_ne!(Some(thread.as_str()), std::thread::current().name());
        drop(out);
        decoder_join.await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[fileid_rt::test]
    async fn a_moved_file_reaches_the_writer_unread() {
        let (tx, rx) = mpsc::channel(8);
        let tagger = Tagger::new(ScanCoordinator::new(), 2, Arc::new(ModelStack::empty()));
        let (mut out, decoder_join) = tagger.spawn(rx);
        tx.send(DiscoveredFile {
            path: PathBuf::from("/fileid-missing/moved.jpg"),
            kind: FileKind::Image,
            size_bytes: 1024,
            modified_unix: 1.0,
            created_unix: None,
            online_only: false,
            moved_from_known_row: true,
            file_ref: Some(7),
        })
        .await
        .unwrap();
        drop(tx);
        let got = fileid_rt::time::timeout(Duration::from_secs(2), out.recv()).await.unwrap().unwrap();
        assert!(got.heal_only);
        assert!(!got.failed, "the missing file was never opened");
        assert_eq!(got.file_ref, Some(7));
        assert!(got.content_hash.is_none() && !got.tags_evaluated && !got.faces_evaluated);
        drop(out);
        decoder_join.await.unwrap();
    }

    #[fileid_rt::test]
    async fn tagger_passes_discovered_through_to_tagged() {
        let coord = ScanCoordinator::new();
        let (tx, rx) = mpsc::channel(8);
        let models = Arc::new(ModelStack::empty());
        let tagger = Tagger::new(coord, 2, models);
        let (mut out, decoder_join) = tagger.spawn(rx);

        tx.send(DiscoveredFile {
            path: PathBuf::from("C:/tmp/a.jpg"),
            kind: FileKind::Image,
            size_bytes: 1024,
            modified_unix: 1.0,
            created_unix: None,
            online_only: false,
            moved_from_known_row: false,
            file_ref: None,
        })
        .await
        .unwrap();
        drop(tx);

        let got = fileid_rt::time::timeout(Duration::from_secs(2), out.recv())
            .await
            .expect("worker emitted")
            .expect("channel not closed");
        assert_eq!(got.size_bytes, 1024);
        assert_eq!(got.kind, FileKind::Image);
        assert!(got.failed);
        drop(out);
        decoder_join.await.unwrap();
    }

    #[test]
    fn detected_face_has_crop_field() {
        let f = DetectedFace {
            bbox: [0.0; 4],
            embedding: vec![0.0; 512],
            embedding_model: None,
            roll: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            quality: 0.0,
            excluded: false,
            crop_rgb_112: None,
        };
        assert!(f.crop_rgb_112.is_none());
    }

    #[test]
    fn model_pool_never_exceeds_the_default_or_the_worker_count() {
        assert_eq!(resolve_pool_size(1), 1);
        assert!((1..=MODEL_POOL_SIZE).contains(&resolve_pool_size(16)));
    }

    /// A third frame that would overflow the byte-weighted budget must wait until an earlier reservation drops.
    #[test]
    fn predecode_budget_weighs_frames_by_actual_bytes() {
        let coord = ScanCoordinator::new();
        let budget = PredecodeBudget::new(100);
        let g1 = budget.acquire(60, &coord).expect("first frame fits");
        let _g2 = budget.acquire(40, &coord).expect("second frame fits");
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(g1);
        });
        let started = std::time::Instant::now();
        let _g3 = budget
            .acquire(30, &coord)
            .expect("third frame admitted once g1 releases");
        assert!(
            started.elapsed() >= Duration::from_millis(100),
            "third acquire must have blocked on the full budget"
        );
        releaser.join().unwrap();
    }

    #[test]
    fn a_limited_budget_admits_new_frames_only_once_held_ones_fit_under_it() {
        let coord = ScanCoordinator::new();
        let budget = PredecodeBudget::new(100);
        let held = budget.acquire(80, &coord).expect("fits the full budget");
        budget.limit(50);
        budget.limit(90);
        assert_eq!(budget.capacity(), 50, "a limit never raises the capacity");
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        let started = std::time::Instant::now();
        let whole = budget.acquire(100, &coord).expect("clamped to the new capacity once the held frame is gone");
        assert!(started.elapsed() >= Duration::from_millis(100), "waited for the held frame");
        assert_eq!(whole.bytes, 50);
        releaser.join().unwrap();
    }

    #[test]
    fn a_whole_budget_request_waiting_when_the_capacity_drops_is_admitted_at_the_new_capacity() {
        let coord = ScanCoordinator::new();
        let budget = PredecodeBudget::new(100);
        let held = budget.acquire(30, &coord).expect("fits the full budget");
        let (sender, receiver) = std::sync::mpsc::channel();
        let waiter = {
            let (budget, coord) = (budget.clone(), coord.clone());
            std::thread::spawn(move || {
                sender.send(budget.acquire(100, &coord).map(|whole| whole.bytes)).unwrap();
            })
        };
        std::thread::sleep(Duration::from_millis(150));
        budget.limit(50);
        drop(held);
        let admitted = receiver.recv_timeout(Duration::from_secs(5));
        if admitted.is_err() {
            coord.request_cancel();
        }
        waiter.join().unwrap();
        assert_eq!(admitted, Ok(Some(50)), "a request made before the limit must not wait forever");
    }

    #[test]
    fn decode_callback_waits_for_preallocation_reservation() {
        let coord = ScanCoordinator::new();
        let budget = PredecodeBudget::new(100);
        let held = budget.acquire(100, &coord).unwrap();
        let entered = Arc::new(AtomicBool::new(false));
        let entered_thread = entered.clone();
        let budget_thread = budget.clone();
        let coord_thread = coord.clone();
        let worker = std::thread::spawn(move || {
            decode_reserved(&budget_thread, 100, &coord_thread, || {
                entered_thread.store(true, Ordering::Release);
                Ok(())
            })
            .unwrap()
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(!entered.load(Ordering::Acquire));
        drop(held);
        let (result, _guard) = worker.join().unwrap();
        result.unwrap();
        assert!(entered.load(Ordering::Acquire));
    }

    #[test]
    fn predecode_guard_shrinks_to_retained_frame_bytes() {
        let coord = ScanCoordinator::new();
        let budget = PredecodeBudget::new(100);
        let mut guard = budget.acquire(100, &coord).unwrap();
        assert!(guard.shrink_to(40));
        let _remaining = budget.acquire(60, &coord).expect("released peak bytes");
    }

    #[test]
    fn predecode_budget_clamps_oversize_frame_to_capacity() {
        let coord = ScanCoordinator::new();
        let budget = PredecodeBudget::new(100);
        let g = budget
            .acquire(10_000, &coord)
            .expect("a frame larger than the budget must still be admitted alone");
        drop(g);
        assert!(budget.acquire(100, &coord).is_some());
    }

    #[test]
    fn predecode_budget_rejects_cancel_even_when_capacity_is_free() {
        let coord = ScanCoordinator::new();
        coord.request_cancel();
        let budget = PredecodeBudget::new(100);
        assert!(budget.acquire(50, &coord).is_none());
    }

    #[test]
    fn decoder_blocked_on_full_output_exits_on_cancel() {
        let (raw_tx, raw_rx) = crate::util::mpmc::bounded(2);
        let (predecoded_tx, _predecoded_rx) = crate::util::mpmc::bounded(1);
        let coord = ScanCoordinator::new();
        let worker_coord = coord.clone();
        let budget = PredecodeBudget::new(1024);
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            run_decoder_thread(raw_rx, predecoded_tx, worker_coord, budget, false, TwinRegistry::new());
            let _ = done_tx.send(());
        });
        for index in 0..2 {
            raw_tx
                .send_blocking(DiscoveredFile {
                    path: PathBuf::from(format!("missing-{index}.bin")),
                    kind: FileKind::Other,
                    size_bytes: 0,
                    modified_unix: 0.0,
                    created_unix: None,
                    online_only: true,
                    moved_from_known_row: false,
                    file_ref: None,
                })
                .unwrap();
        }

        std::thread::sleep(Duration::from_millis(30));
        coord.request_cancel();
        done_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("full decoder output queue must remain cancellation-aware");
        worker.join().unwrap();
    }

    #[test]
    fn decoder_panic_on_one_file_fails_that_file_and_keeps_decoding() {
        let dir = std::env::temp_dir().join(format!("fileid-decoder-panic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let names = ["fileid-test-decoder-panic", "after.txt"];
        for name in names {
            std::fs::write(dir.join(name), b"text").unwrap();
        }
        let (raw_tx, raw_rx) = crate::util::mpmc::bounded(names.len());
        let (predecoded_tx, predecoded_rx) = crate::util::mpmc::bounded(names.len());
        for name in names {
            raw_tx
                .send_blocking(DiscoveredFile {
                    path: dir.join(name),
                    kind: FileKind::Doc,
                    size_bytes: 4,
                    modified_unix: 0.0,
                    created_unix: None,
                    online_only: false,
                    moved_from_known_row: false,
                    file_ref: None,
                })
                .unwrap();
        }
        drop(raw_tx);
        run_decoder_thread(raw_rx, predecoded_tx, ScanCoordinator::new(), PredecodeBudget::new(1 << 20), false, TwinRegistry::new());
        let failed = predecoded_rx.try_recv().expect("panicking file still reported");
        assert!(matches!(failed.decoded, Some(Err(_))));
        let next = predecoded_rx.try_recv().expect("decoder kept running");
        assert_eq!(next.file.path, dir.join("after.txt"));
        assert!(next.content_hash.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decoder_computes_legacy_digests_from_its_single_read_only_when_asked() {
        let dir = std::env::temp_dir().join(format!("fileid-decoder-legacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = [("note.txt", FileKind::Doc), ("clip.bin", FileKind::Other)];
        for (name, _) in files {
            std::fs::write(dir.join(name), name.repeat(5000)).unwrap();
        }
        for legacy in [true, false] {
            let (raw_tx, raw_rx) = crate::util::mpmc::bounded(files.len());
            let (predecoded_tx, predecoded_rx) = crate::util::mpmc::bounded(files.len());
            for (name, kind) in files {
                raw_tx
                    .send_blocking(DiscoveredFile {
                        path: dir.join(name),
                        kind,
                        size_bytes: (name.len() * 5000) as u64,
                        modified_unix: 0.0,
                        created_unix: None,
                        online_only: false,
                        moved_from_known_row: false,
                        file_ref: None,
                    })
                    .unwrap();
            }
            drop(raw_tx);
            run_decoder_thread(raw_rx, predecoded_tx, ScanCoordinator::new(), PredecodeBudget::new(1 << 20), legacy, TwinRegistry::new());
            assert_eq!(predecoded_rx.len(), files.len());
            while let Ok(item) = predecoded_rx.try_recv() {
                let size = item.file.size_bytes;
                let expected = crate::util::content_hash::content_hashes(&item.file.path, size, true).unwrap();
                assert_eq!(item.content_hash, Some(expected.0));
                assert_eq!(item.legacy_hashes.map(|h| h.v2), legacy.then(|| expected.1.unwrap().v2));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn idle_decoder_exits_on_cancel_while_discovery_sender_stays_open() {
        let (_raw_tx, raw_rx) = crate::util::mpmc::bounded(1);
        let (predecoded_tx, _predecoded_rx) = crate::util::mpmc::bounded(1);
        let coord = ScanCoordinator::new();
        let worker_coord = coord.clone();
        let budget = PredecodeBudget::new(1024);
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            run_decoder_thread(raw_rx, predecoded_tx, worker_coord, budget, false, TwinRegistry::new());
            let _ = done_tx.send(());
        });

        std::thread::sleep(Duration::from_millis(20));
        coord.request_cancel();
        done_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("idle decoder must observe cancellation without channel closure");
        worker.join().unwrap();
    }

    #[test]
    fn predecode_budget_acquire_unblocks_on_cancel() {
        let coord = ScanCoordinator::new();
        let budget = PredecodeBudget::new(100);
        let _held = budget.acquire(100, &coord).unwrap();
        coord.request_cancel();
        assert!(budget.acquire(50, &coord).is_none());
    }


    fn synthetic_candidate(ordinal: usize, quality: f32) -> FaceCandidate {
        FaceCandidate {
            ordinal,
            detection: face_geometry::Detection {
                bbox: [ordinal as f32, 0.0, 1.0, 1.0],
                landmarks: [[0.0; 2]; 5],
                score: quality,
            },
            bbox_xywh: [ordinal as f32, 0.0, 1.0, 1.0],
            quality,
        }
    }

    #[test]
    fn crowded_face_candidates_rank_by_quality_then_detector_order() {
        let mut candidates = vec![
            synthetic_candidate(0, 0.5),
            synthetic_candidate(1, 0.9),
            synthetic_candidate(2, 0.9),
            synthetic_candidate(3, 0.8),
        ];
        assert!(prioritize_face_candidates(&mut candidates, 2));
        assert_eq!(
            candidates.iter().map(|candidate| candidate.ordinal).collect::<Vec<_>>(),
            [1, 2, 3, 0]
        );
    }

    #[test]
    fn ordinary_face_candidates_keep_detector_order() {
        let mut candidates = vec![
            synthetic_candidate(0, 0.2),
            synthetic_candidate(1, 0.9),
        ];
        assert!(!prioritize_face_candidates(&mut candidates, 2));
        assert_eq!(
            candidates.iter().map(|candidate| candidate.ordinal).collect::<Vec<_>>(),
            [0, 1]
        );
    }

    #[test]
    fn ranked_candidates_continue_past_failures_until_the_cap_is_full() {
        let mut candidates: Vec<_> = (0..1024)
            .map(|ordinal| synthetic_candidate(ordinal, ordinal as f32 / 1024.0))
            .collect();
        prioritize_face_candidates(&mut candidates, FACE_MAX_PER_IMAGE);
        let successful: Vec<_> = candidates
            .iter()
            .filter(|candidate| candidate.ordinal != 1023)
            .take(FACE_MAX_PER_IMAGE)
            .map(|candidate| candidate.ordinal)
            .collect();
        assert_eq!(successful.len(), FACE_MAX_PER_IMAGE);
        assert_eq!(successful[0], 1022);
        assert_eq!(successful[FACE_MAX_PER_IMAGE - 1], 991);
    }

    #[test]
    fn face_cap_override_can_only_lower_the_production_bound() {
        assert_eq!(parse_face_max_per_image(None), FACE_MAX_PER_IMAGE);
        assert_eq!(parse_face_max_per_image(Some("0")), 1);
        assert_eq!(parse_face_max_per_image(Some("8")), 8);
        assert_eq!(parse_face_max_per_image(Some("512")), FACE_MAX_PER_IMAGE);
        assert_eq!(parse_face_max_per_image(Some("invalid")), FACE_MAX_PER_IMAGE);
    }

    fn stub_tagged(w: u32, h: u32, size_bytes: u64) -> TaggedFile {
        TaggedFile {
            path: PathBuf::from("test.jpg"),
            kind: FileKind::Image,
            size_bytes,
            modified_unix: 1_710_504_000.0,
            created_unix: None,
            captured_from_exif: false,
            scanned_unix: 1_710_504_001.0,
            has_faces: false,
            faces: Vec::new(),
            vision_faces: None,
            has_text: false,
            ocr_text: None,
            ocr_handwritten: false,
            phash: None,
            aesthetic: None,
            image_width: w,
            image_height: h,
            clip_embedding: None,
            camera_model: None,
            location_lat: None,
            location_lon: None,
            vision_ms: 0.0,
            clip_ms: 0.0,
            total_ms: 0.0,
            failed: false,
            error_message: None,
            file_ref: None,
            content_hash: None,
            legacy_hashes: None,
            text_embedding: None,
            doc_text: None,
            tags: Vec::new(),
            faces_evaluated: false,
            ocr_stage_ran: false,
            doc_stage_ran: false,
            text_stage_done: false,
            tags_evaluated: true,
            reuse_twin: false,
            heal_only: false,
            failure_is_transient: false,
            catch_up: None,
        }
    }

    // Aspect tags are not emitted: they dominated `TopTwoTags` on files without classifier output.
    #[test]
    fn enriched_does_not_emit_wide() {
        let mut t = stub_tagged(1920, 1080, 5_000_000);
        push_enriched_extras(&mut t);
        assert!(!t.tags.iter().any(|(s, _)| s == "Wide"),
            "Wide tag was dropped — too noisy, hid semantic tags");
    }

    #[test]
    fn enriched_does_not_emit_tall() {
        let mut t = stub_tagged(1080, 1920, 5_000_000);
        push_enriched_extras(&mut t);
        assert!(!t.tags.iter().any(|(s, _)| s == "Tall"),
            "Tall tag was dropped — too noisy, hid semantic tags");
    }

    #[test]
    fn enriched_does_not_emit_square() {
        let mut t = stub_tagged(1080, 1080, 5_000_000);
        push_enriched_extras(&mut t);
        assert!(!t.tags.iter().any(|(s, _)| s == "Square"),
            "Square tag was dropped — too noisy, hid semantic tags");
    }

    #[test]
    fn enriched_does_not_emit_aspect_at_boundary() {
        let mut t = stub_tagged(1300, 1000, 5_000_000);
        push_enriched_extras(&mut t);
        assert!(!t.tags.iter().any(|(s, _)| s == "Square"));
        assert!(!t.tags.iter().any(|(s, _)| s == "Wide"));
        assert!(!t.tags.iter().any(|(s, _)| s == "Tall"));
    }

    // Year_ is pinned to the macOS `extraTags` rule; mid-year noon-UTC timestamps resolve to the same calendar year in every timezone, keeping the test deterministic across CI hosts.

    const TS_2021_MIDYEAR: f64 = 1_625_140_800.0;
    const TS_2018_MIDYEAR: f64 = 1_530_446_400.0;
    // Exactly on the 1990 boundary: the rule is strictly `> 1990`, so no tag.
    const TS_1990_MIDYEAR: f64 = 646_833_600.0;

    fn year_tag(t: &TaggedFile) -> Option<i32> {
        t.tags.iter().find_map(|(s, _)| {
            s.strip_prefix("Year_").and_then(|y| y.parse::<i32>().ok())
        })
    }

    #[test]
    fn year_tag_prefers_creation_date_over_modified() {
        let mut t = stub_tagged(800, 600, 1_000);
        // Creation date wins over a later modification date.
        t.modified_unix = TS_2021_MIDYEAR;
        t.created_unix = Some(TS_2018_MIDYEAR);
        push_enriched_extras(&mut t);
        assert_eq!(year_tag(&t), Some(2018),
            "Year_ tag must derive from creation date, not modified");
    }

    #[test]
    fn year_tag_falls_back_to_modified_when_no_creation() {
        let mut t = stub_tagged(800, 600, 1_000);
        t.modified_unix = TS_2021_MIDYEAR;
        t.created_unix = None;
        push_enriched_extras(&mut t);
        assert_eq!(year_tag(&t), Some(2021),
            "no birth time → fall back to modified date");
    }

    #[test]
    fn year_tag_respects_strict_1990_lower_bound() {
        let mut t = stub_tagged(800, 600, 1_000);
        t.created_unix = Some(TS_1990_MIDYEAR);
        t.modified_unix = TS_1990_MIDYEAR;
        push_enriched_extras(&mut t);
        assert_eq!(year_tag(&t), None,
            "year == 1990 must not emit a Year_ tag (macOS uses strict > 1990)");
    }

    #[test]
    fn aesthetic_score_computed() {
        let megapixels: f64 = (1920.0 * 1080.0) / 1_000_000.0;
        let res_score: f64 = (megapixels / 50.0).min(1.0);
        let size_score: f64 = (5_000_000.0_f64 / (100.0 * 1024.0 * 1024.0)).min(1.0);
        let expected = size_score * 0.5 + res_score * 0.5;
        assert!(expected > 0.0 && expected < 1.0, "score should be in (0, 1)");
    }

    #[cfg(all(not(windows), not(target_os = "linux")))]
    #[test]
    fn video_is_catalogued_without_a_frame_when_the_ffmpeg_runtime_is_absent() {
        if std::env::var_os("FILEID_FFMPEG_DIR").is_some() || video_frames_available() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("fileid-decoder-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.mov");
        std::fs::write(&path, vec![7u8; 4096]).unwrap();
        let item = predecode_one(
            DiscoveredFile {
                path: path.clone(),
                kind: FileKind::Video,
                size_bytes: 4096,
                modified_unix: 0.0,
                created_unix: None,
                online_only: false,
                moved_from_known_row: false,
                file_ref: None,
            },
            &ScanCoordinator::new(),
            &PredecodeBudget::new(256 << 20),
            false,
            Some(&TwinRegistry::new()),
            true,
        )
        .expect("not cancelled");
        assert!(item.decoded.is_none(), "a missing frame runtime must not mark the video failed");
        assert!(item.content_hash.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
