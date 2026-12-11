//! What a scan produces for one file, and the messages stored on rows that failed, shared by the catalog writer and
//! the tagging workers.

use std::path::PathBuf;
use std::sync::OnceLock;

use crate::pipeline::discovery::{DiscoveredFile, FileKind};
use crate::util::content_hash::LegacyHashes;

/// Embeddings are L2-normalized float32 vectors stored as raw little-endian bytes.
#[derive(Debug, Clone)]
pub struct TaggedFile {
    pub path: PathBuf,
    pub kind: FileKind,
    pub size_bytes: u64,
    pub modified_unix: f64,
    /// Unix seconds from `DiscoveredFile.created_unix`; excluded from the INSERT's ON CONFLICT DO UPDATE so a rescan never clobbers it.
    pub created_unix: Option<f64>,
    /// `created_unix` is the EXIF capture time, so a rescan replaces the stored value (a filesystem birth time never does).
    pub captured_from_exif: bool,
    pub scanned_unix: f64,

    pub has_faces: bool,
    pub faces: Vec<DetectedFace>,
    /// Vision boxes without vectors; `Some` only on the Mac adapters path, which leaves the file revision to the Mac face pipeline.
    pub vision_faces: Option<Vec<VisionFace>>,

    pub has_text: bool,
    pub ocr_text: Option<String>,
    pub ocr_handwritten: bool,

    pub phash: Option<i64>,
    pub aesthetic: Option<f64>,
    pub image_width: u32,
    pub image_height: u32,
    pub clip_embedding: Option<Vec<f32>>,

    pub camera_model: Option<String>,
    pub location_lat: Option<f64>,
    pub location_lon: Option<f64>,

    pub vision_ms: f64,
    pub clip_ms: f64,
    pub total_ms: f64,

    pub failed: bool,
    pub error_message: Option<String>,

    /// Volume-local identity (`DiscoveredFile.file_ref`) and SHA-256 content identity. The dbwriter re-binds a moved file matching either to its existing row instead of orphaning its tags, embeddings and faces. Both nullable.
    pub file_ref: Option<u64>,
    pub content_hash: Option<[u8; 32]>,
    /// Frozen pre-SHA-256 BLAKE3 digests, computed only when the catalog may hold rows they could heal.
    pub legacy_hashes: Option<LegacyHashes>,

    /// 384-d L2-normalized BGE-small vector of the doc text, persisted to `text_embeddings`; `None` when BGE isn't installed or no doc text.
    pub text_embedding: Option<Vec<f32>>,

    /// Extracted doc text, persisted to `doc_text` + `doc_fts`; capped at `doc_extract::MAX_TEXT_BYTES` upstream.
    pub doc_text: Option<String>,

    /// `(label, score)` pairs: CLIP scene labels (softmax probability) plus enriched extras (Year, camera family) with a `None` score. Persisted as `source='auto'`; VLM tags come from Deep Analyze.
    pub tags: Vec<(String, Option<f32>)>,

    /// True iff face detect/embed actually ran this scan. The dbwriter's stale-`face_prints` DELETE keys on this, not `faces.is_empty()`: a zero-face re-process must clear orphaned faces, but a face-disabled or GPU-dead session must not wipe valid rows.
    pub faces_evaluated: bool,

    /// True iff OCR / doc-text extraction ran this scan; same contract as `faces_evaluated` for the `ocr_*` / `doc_*` delete-then-reinsert.
    pub ocr_stage_ran: bool,
    pub doc_stage_ran: bool,
    /// Doc/pdf extraction ran (whether or not text was found); persisted as `files.text_stage_done` so the BGE backfill stops re-walking docs with no embeddable text.
    pub text_stage_done: bool,

    /// True iff tagging actually produced this file's tag set; same contract as `faces_evaluated` for the `source='auto'` delete-then-reinsert, so timeout and GPU-dead rows (empty `tags`) never wipe prior auto-tags. Left false on those rows.
    pub tags_evaluated: bool,
    /// A byte-identical image was already analyzed: the writer copies that row's tags, embedding, faces and text. Stage flags stay false so nothing from a prior scan at this path is deleted before the copy.
    pub reuse_twin: bool,
    /// Known row that moved (same id, size and date, old path gone): nothing was read; the writer re-binds the row to this path or writes nothing.
    pub heal_only: bool,
    /// `failed` came from machine state (cancelled, admission refused, GPU lost), not the file; not counted toward the stop-retrying memory.
    pub failure_is_transient: bool,
    pub catch_up: Option<crate::pipeline::catch_up::Marker>,
}

impl TaggedFile {
    pub(crate) fn bare(file: &DiscoveredFile) -> Self {
        Self {
            path: file.path.clone(),
            kind: file.kind,
            size_bytes: file.size_bytes,
            modified_unix: file.modified_unix,
            created_unix: file.created_unix,
            captured_from_exif: false,
            scanned_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64(),
            has_faces: false,
            faces: Vec::new(),
            vision_faces: None,
            has_text: false,
            ocr_text: None,
            ocr_handwritten: false,
            phash: None,
            aesthetic: None,
            image_width: 0,
            image_height: 0,
            clip_embedding: None,
            camera_model: None,
            location_lat: None,
            location_lon: None,
            vision_ms: 0.0,
            clip_ms: 0.0,
            total_ms: 0.0,
            failed: false,
            error_message: None,
            file_ref: file.file_ref,
            content_hash: None,
            legacy_hashes: None,
            text_embedding: None,
            doc_text: None,
            tags: Vec::new(),
            faces_evaluated: false,
            ocr_stage_ran: false,
            doc_stage_ran: false,
            text_stage_done: false,
            tags_evaluated: false,
            reuse_twin: false,
            heal_only: false,
            failure_is_transient: false,
            catch_up: None,
        }
    }
}

/// A face from Apple Vision's primary pass: normalized "x,y,w,h" box (lower-left origin), capture quality and the clustering hold; the vector comes later.
#[derive(Debug, Clone, PartialEq)]
pub struct VisionFace {
    pub bbox: String,
    pub quality: Option<f64>,
    pub excluded: bool,
}

#[derive(Debug, Clone)]
pub struct DetectedFace {
    pub bbox: [f32; 4],          // x, y, w, h in image pixels
    pub embedding: Vec<f32>,
    pub embedding_model: Option<String>,
    pub roll: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub quality: f32,
    /// True when the face should not anchor clustering; the row + crop still persist so the user can attach it to a person later.
    pub excluded: bool,
    /// Tightly-packed RGB8 112×112 ArcFace crop, written by the dbwriter to face_crops/<face_id>.jpg; cleared after persist to avoid holding ~37 KB per face.
    pub crop_rgb_112: Option<Vec<u8>>,
}

/// What a row says when a read timed out: the file is fine, the machine was too busy, and the engine reads it again.
pub(crate) const TIMED_OUT_MESSAGE: &str = "FileID ran out of time reading this file; it will try again";
/// What a row says when the scheduler refused the file for lack of time or memory; the row is transient, so the next scan reads it again.
pub(crate) const BUSY_MESSAGE: &str = "FileID was too busy or low on memory to read this file; it will try again";
/// What a row says when a decoder rejected the image; the codec's own text goes to the log only.
pub(crate) const UNDECODABLE_IMAGE_MESSAGE: &str = "FileID couldn't read this image; the file may be damaged or in a format it doesn't support";
pub(crate) const NO_RAW_PREVIEW_MESSAGE: &str = "This RAW photo holds only sensor data and no preview FileID can read; open it in a RAW editor to see it";
/// The wording earlier builds stored for the same failure; catalogs written by them still hold it.
const LEGACY_TIMEOUT_MESSAGES: [&str; 2] = ["per-file timeout after 60s", "Vision pass timed out"];
/// Stored `error_message` of a row that failed only because the machine was too busy, so a retry may succeed.
pub(crate) const TIMEOUT_MESSAGES: [&str; 3] = [TIMED_OUT_MESSAGE, LEGACY_TIMEOUT_MESSAGES[0], LEGACY_TIMEOUT_MESSAGES[1]];

/// Per-stage `[PERF]` tracing for perf investigations; off unless `FILEID_PERF_TRACE=1`.
pub(crate) fn perf_trace_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| {
        std::env::var("FILEID_PERF_TRACE")
            .map(|s| !s.is_empty() && s != "0")
            .unwrap_or(false)
    })
}

pub(crate) fn apple_scan_enabled() -> bool {
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    {
        super::tagging::apple_scan_enabled()
    }
    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    {
        false
    }
}
